//! The remote service: two worker threads that talk to the home servers,
//! so neither the screen nor the Wi-Fi page waits on the network.
//!
//! - **browse**: lists, searches, details and covers, one at a time, each
//!   answered on its own channel. It keeps one connection open per server
//!   (see [`EspTransport`]), so a page of covers costs one handshake.
//! - **download**: one download at a time, reported through a shared
//!   [`DownloadStatus`] that the main loop and the Wi-Fi page both read,
//!   and cancelled through a flag. A finished book's cover from the server
//!   becomes its Library thumbnail here, on the worker, never inside an HTTP
//!   handler.
//!
//! Each worker holds its own [`RemoteRunner`] and reads `SERVERS.TXT` again
//! for every request, so a server added on the Wi-Fi page is there at once.
//! Servers are named, not numbered, for the same reason. Both stacks are in
//! PSRAM, like every network worker of this firmware; mbedTLS allocates
//! there too (`CONFIG_MBEDTLS_EXTERNAL_MEM_ALLOC`), so two TLS sessions at
//! once do not press on internal RAM.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, MutexGuard, OnceLock,
    },
    time::{Duration, Instant},
};

use super::{
    config::ServerConfig,
    espidf::{card_free_bytes, EspTransport},
    model::{RemoteDetails, RemoteEntry},
    runner::{RemoteRows, RemoteRunner},
    DownloadProgress, RemoteError,
};
use crate::{
    app::remote::{DownloadChoice, DownloadedInto, RemoteServerRow},
    cover_cache::{thumbnail_from_image, CachedThumbnail, CoverCache, THUMB_HEIGHT, THUMB_WIDTH},
    reader::{reader_book_for_file, READER_CACHE_DIRECTORY, READER_STATE_DIRECTORY},
    runtime_worker::spawn_named_worker_in_psram,
};

/// The service the firmware started, for the Wi-Fi page's handlers.
static SERVICE: OnceLock<RemoteService> = OnceLock::new();

/// Make `service` the one the Wi-Fi page uses. Once, at boot.
pub fn install(service: RemoteService) {
    let _ = SERVICE.set(service);
}

/// The service started at boot.
#[must_use]
pub fn installed() -> Option<&'static RemoteService> {
    SERVICE.get()
}

/// Stack of each worker: TLS, JSON and the cover decoder.
const WORKER_STACK_BYTES: usize = 64 * 1024;
/// How long the Wi-Fi page waits for an answer.
pub const BROWSE_TIMEOUT: Duration = Duration::from_secs(25);

/// What the browse worker is asked.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BrowseOp {
    Servers,
    Libraries {
        server: String,
    },
    Folder {
        server: String,
        id: String,
        start: usize,
    },
    Search {
        server: String,
        library: String,
        query: String,
        start: usize,
    },
    Details {
        server: String,
        id: String,
    },
    /// The cover picture as the server sends it (JPEG), for the Wi-Fi page.
    Cover {
        server: String,
        id: String,
        tag: String,
        size: (u16, u16),
    },
    /// The cover as a Library-sized 1-bit thumbnail, for the screen.
    Thumbnail {
        server: String,
        id: String,
        tag: String,
    },
}

/// The browse worker's answer.
#[derive(Debug)]
pub enum BrowseAnswer {
    Servers(Vec<RemoteServerRow>),
    Rows(RemoteRows),
    Details(Box<RemoteDetails>, bool),
    Image(Vec<u8>),
    Thumbnail(CachedThumbnail),
}

pub type BrowseResult = Result<BrowseAnswer, RemoteError>;

struct BrowseJob {
    op: BrowseOp,
    reply: Sender<BrowseResult>,
}

/// What to download.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DownloadTarget {
    /// An entry the screen already has.
    Choice(DownloadChoice),
    /// An item by id, as the Wi-Fi page names it: its details are read
    /// first.
    Item(String),
}

struct DownloadJob {
    server: String,
    target: DownloadTarget,
    title: String,
}

/// Where the download worker is.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum DownloadPhase {
    #[default]
    Idle,
    Running,
    Done {
        into: DownloadedInto,
        files: usize,
    },
    Failed(RemoteError),
}

/// The download worker's state, as the screen and the page show it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DownloadStatus {
    /// Counts downloads started: the main loop reacts once to each end.
    pub generation: u32,
    pub phase: DownloadPhase,
    pub server: String,
    pub title: String,
    pub progress: DownloadProgress,
    /// Average speed of this download so far, in KB/s.
    pub kbps: u32,
}

impl DownloadStatus {
    #[must_use]
    pub fn running(&self) -> bool {
        self.phase == DownloadPhase::Running
    }
}

/// Handle to both workers, cheap to clone.
#[derive(Clone)]
pub struct RemoteService {
    browse: Sender<BrowseJob>,
    download: Sender<DownloadJob>,
    status: Arc<Mutex<DownloadStatus>>,
    cancel: Arc<AtomicBool>,
}

fn lock(status: &Mutex<DownloadStatus>) -> MutexGuard<'_, DownloadStatus> {
    status
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What [`RemoteService::start`] needs, in one argument.
///
/// Not four: with the hidden pointer for the returned value, four `&str`
/// and `&Path` arguments overflow the six argument registers of the Xtensa
/// ABI, and the last ones travel on the stack. `start` builds the channels'
/// 64-byte-aligned state on its own stack, so LLVM's Xtensa backend
/// realigns the stack pointer in the prologue -- and then reads the stack
/// arguments relative to the *realigned* pointer, up to 64 bytes off. On
/// the device `device_id` came back with a length of 0xA5A5A5A5 (FreeRTOS's
/// stack fill) and every boot of 1.6.0-beta.2 to beta.4 aborted on a
/// 2.7 GB allocation. A single reference stays in a register.
/// `scripts/check_stack_realign_args.py` looks for the pattern in a build.
#[derive(Clone, Copy)]
pub struct ServiceSetup<'a> {
    pub config_path: &'a Path,
    pub card_root: &'a Path,
    pub device_id: &'a str,
    pub version: &'a str,
}

impl RemoteService {
    /// Start both workers.
    pub fn start(setup: &ServiceSetup<'_>) -> Self {
        let ServiceSetup {
            config_path,
            card_root,
            device_id,
            version,
        } = *setup;
        let (browse, browse_jobs) = mpsc::channel::<BrowseJob>();
        let (download, download_jobs) = mpsc::channel::<DownloadJob>();
        let status = Arc::new(Mutex::new(DownloadStatus::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let runner = |config: &Path, card: &Path| {
            RemoteRunner::new(config.to_path_buf(), card.to_path_buf(), device_id, version)
        };
        let browse_runner = runner(config_path, card_root);
        if let Err(error) =
            spawn_named_worker_in_psram("remote-browse", WORKER_STACK_BYTES, move || {
                browse_worker(browse_runner, &browse_jobs);
                Ok::<(), ()>(())
            })
        {
            log::warn!("rustmix-wave=remote-service status=browse-start-failed error={error}");
        }
        let download_runner = runner(config_path, card_root);
        let (worker_status, worker_cancel) = (Arc::clone(&status), Arc::clone(&cancel));
        if let Err(error) =
            spawn_named_worker_in_psram("remote-download", WORKER_STACK_BYTES, move || {
                download_worker(
                    download_runner,
                    &download_jobs,
                    &worker_status,
                    &worker_cancel,
                );
                Ok::<(), ()>(())
            })
        {
            log::warn!("rustmix-wave=remote-service status=download-start-failed error={error}");
        }
        Self {
            browse,
            download,
            status,
            cancel,
        }
    }

    /// Ask the browse worker; the answer comes on the returned channel.
    pub fn browse(&self, op: BrowseOp) -> Receiver<BrowseResult> {
        let (reply, answer) = mpsc::channel();
        if let Err(mpsc::SendError(job)) = self.browse.send(BrowseJob { op, reply }) {
            let _ = job.reply.send(Err(RemoteError::Network(
                "remote service not running".into(),
            )));
        }
        answer
    }

    /// Ask the browse worker and wait for the answer, for an HTTP handler.
    pub fn browse_blocking(&self, op: BrowseOp) -> BrowseResult {
        match self.browse(op).recv_timeout(BROWSE_TIMEOUT) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err(RemoteError::Network(
                "the server did not answer in time".into(),
            )),
            Err(RecvTimeoutError::Disconnected) => {
                Err(RemoteError::Network("remote service not running".into()))
            }
        }
    }

    /// Start a download, unless one is running: then `false`.
    pub fn start_download(&self, server: &str, target: DownloadTarget, title: &str) -> bool {
        {
            let mut status = lock(&self.status);
            if status.running() {
                return false;
            }
            *status = DownloadStatus {
                generation: status.generation.wrapping_add(1),
                phase: DownloadPhase::Running,
                server: server.to_string(),
                title: title.to_string(),
                progress: DownloadProgress::default(),
                kbps: 0,
            };
        }
        self.cancel.store(false, Ordering::SeqCst);
        let job = DownloadJob {
            server: server.to_string(),
            target,
            title: title.to_string(),
        };
        if self.download.send(job).is_err() {
            lock(&self.status).phase =
                DownloadPhase::Failed(RemoteError::Network("remote service not running".into()));
        }
        true
    }

    /// Stop the running download.
    pub fn cancel_download(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn status(&self) -> DownloadStatus {
        lock(&self.status).clone()
    }

    #[must_use]
    pub fn download_running(&self) -> bool {
        lock(&self.status).running()
    }
}

/// One transport per server, kept between requests.
struct Transports(HashMap<String, EspTransport>);

impl Transports {
    fn for_server(&mut self, server: &ServerConfig) -> &mut EspTransport {
        let transport = self
            .0
            .entry(server.name.clone())
            .or_insert_with(|| EspTransport::new(None));
        transport.set_pin(server.pinned_certificate());
        transport
    }
}

/// Server `name`'s position and a transport for it, after reading the
/// saved servers again.
fn resolve<'t>(
    runner: &mut RemoteRunner,
    transports: &'t mut Transports,
    name: &str,
) -> Result<(usize, &'t mut EspTransport), RemoteError> {
    runner.reload()?;
    let index = runner.index_of(name).ok_or(RemoteError::NotFound)?;
    let server = runner.server(index).ok_or(RemoteError::NotFound)?;
    Ok((index, transports.for_server(server)))
}

fn browse_worker(mut runner: RemoteRunner, jobs: &Receiver<BrowseJob>) {
    let mut transports = Transports(HashMap::new());
    while let Ok(job) = jobs.recv() {
        let result = browse_one(&mut runner, &mut transports, job.op);
        // The asker may have given up (a page closed): nothing to do then.
        let _ = job.reply.send(result);
    }
}

fn browse_one(
    runner: &mut RemoteRunner,
    transports: &mut Transports,
    op: BrowseOp,
) -> BrowseResult {
    match op {
        BrowseOp::Servers => runner.reload().map(BrowseAnswer::Servers),
        BrowseOp::Libraries { server } => {
            let (index, transport) = resolve(runner, transports, &server)?;
            runner.libraries(index, transport).map(BrowseAnswer::Rows)
        }
        BrowseOp::Folder { server, id, start } => {
            let (index, transport) = resolve(runner, transports, &server)?;
            runner
                .folder(index, &id, start, transport)
                .map(BrowseAnswer::Rows)
        }
        BrowseOp::Search {
            server,
            library,
            query,
            start,
        } => {
            let (index, transport) = resolve(runner, transports, &server)?;
            runner
                .search(index, &library, &query, start, transport)
                .map(BrowseAnswer::Rows)
        }
        BrowseOp::Details { server, id } => {
            let (index, transport) = resolve(runner, transports, &server)?;
            runner
                .details(index, &id, transport)
                .map(|(details, on_card)| BrowseAnswer::Details(Box::new(details), on_card))
        }
        BrowseOp::Cover {
            server,
            id,
            tag,
            size,
        } => {
            let (index, transport) = resolve(runner, transports, &server)?;
            runner
                .cover(index, &id, &tag, size, transport)
                .map(BrowseAnswer::Image)
        }
        BrowseOp::Thumbnail { server, id, tag } => {
            let (index, transport) = resolve(runner, transports, &server)?;
            let image = runner.cover(index, &id, &tag, (THUMB_WIDTH, THUMB_HEIGHT), transport)?;
            thumbnail_from_image(&image)
                .map(BrowseAnswer::Thumbnail)
                .map_err(RemoteError::Parse)
        }
    }
}

/// Where the Library keeps its thumbnails.
fn library_cover_cache() -> CoverCache {
    CoverCache::new(Path::new(READER_STATE_DIRECTORY).join(READER_CACHE_DIRECTORY))
}

fn download_worker(
    mut runner: RemoteRunner,
    jobs: &Receiver<DownloadJob>,
    status: &Mutex<DownloadStatus>,
    cancel: &AtomicBool,
) {
    let mut transports = Transports(HashMap::new());
    while let Ok(job) = jobs.recv() {
        let result = download_one(&mut runner, &mut transports, &job, status, cancel);
        // A download over minutes outlives any keep-alive: start the next
        // one on a new connection.
        transports.0.clear();
        let mut status = lock(status);
        status.phase = match result {
            Ok((into, files)) => {
                log::info!("rustmix-wave=remote-library status=downloaded files={files}");
                DownloadPhase::Done { into, files }
            }
            Err(error) => {
                log::warn!("rustmix-wave=remote-library status=download-failed error={error}");
                DownloadPhase::Failed(error)
            }
        };
    }
}

fn download_one(
    runner: &mut RemoteRunner,
    transports: &mut Transports,
    job: &DownloadJob,
    status: &Mutex<DownloadStatus>,
    cancel: &AtomicBool,
) -> Result<(DownloadedInto, usize), RemoteError> {
    let (index, transport) = resolve(runner, transports, &job.server)?;
    let choice = match &job.target {
        DownloadTarget::Choice(choice) => choice.clone(),
        DownloadTarget::Item(id) => {
            let (details, _) = runner.details(index, id, transport)?;
            let entry: RemoteEntry = details.entry;
            if !entry.is_supported() {
                return Err(RemoteError::Parse(format!(
                    "format not supported: {}",
                    entry.format
                )));
            }
            lock(status).title.clone_from(&entry.title);
            DownloadChoice::Entry(entry)
        }
    };
    log::info!(
        "rustmix-wave=remote-library status=download-start title-chars={}",
        job.title.chars().count()
    );
    let started = Instant::now();
    // Bytes of the files already finished, for the average speed.
    let mut finished_bytes = 0_u64;
    let mut current = (0_usize, 0_u64);
    let mut on_progress = |progress: DownloadProgress| {
        if progress.file != current.0 {
            finished_bytes += current.1;
        }
        current = (progress.file, progress.received);
        let elapsed_ms = started.elapsed().as_millis().max(1);
        let bytes = finished_bytes + progress.received;
        let mut status = lock(status);
        status.progress = progress;
        status.kbps =
            u32::try_from(u128::from(bytes) * 1000 / 1024 / elapsed_ms).unwrap_or(u32::MAX);
        !cancel.load(Ordering::SeqCst)
    };
    let done = runner.download(
        index,
        &choice,
        transport,
        &card_free_bytes,
        &mut on_progress,
    )?;
    if let (Some((id, tag)), Some(path)) = (&done.book_cover, done.paths.first()) {
        store_book_cover(runner, transport, index, id, tag, path);
    }
    Ok((done.into, done.paths.len()))
}

/// The server's cover of a book just downloaded, as its Library thumbnail.
/// A failure only means the Library makes one from the book later.
fn store_book_cover(
    runner: &mut RemoteRunner,
    transport: &mut EspTransport,
    index: usize,
    id: &str,
    tag: &str,
    path: &PathBuf,
) {
    let result = runner
        .cover(index, id, tag, (THUMB_WIDTH, THUMB_HEIGHT), transport)
        .map_err(|error| error.to_string())
        .and_then(|image| {
            let book = reader_book_for_file(path).map_err(|error| error.to_string())?;
            library_cover_cache().store_thumbnail_from_image(&book, &image)
        });
    if let Err(error) = result {
        log::warn!("rustmix-wave=remote-library status=cover-store-failed error={error}");
    }
}
