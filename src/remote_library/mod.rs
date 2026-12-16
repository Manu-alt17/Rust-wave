//! Books and audiobooks from a home server: Upload > From a server.
//!
//! The reader lists what a server holds and copies the chosen file onto the
//! card, into `Books` or `Audiobooks`, where the libraries find it like a
//! file copied from a computer. Everything that can be checked without the
//! network lives here and is tested on the host: the saved servers
//! ([`config`]), the addresses ([`url`]), what each kind of server answers
//! ([`jellyfin`]), where a file goes on the card ([`destination`]) and the
//! download itself ([`download_files`]), written against [`Transport`]. The
//! firmware's transport, on ESP-IDF's HTTP client, is in [`espidf`].

pub mod config;
pub mod destination;
pub mod jellyfin;
pub mod model;
pub mod portal;
pub mod runner;
pub mod url;

#[cfg(target_os = "espidf")]
pub mod espidf;
#[cfg(target_os = "espidf")]
pub mod service;

use core::fmt;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// HTTP methods the servers need.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HttpMethod {
    Get,
    Post,
}

/// One request, already resolved to a full URL.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// Largest response body accepted by [`Transport::send`]; downloads
    /// ignore it.
    pub limit: usize,
}

impl HttpRequest {
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// A response read whole.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpResponse {
    #[must_use]
    pub fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.as_bytes().to_vec(),
        }
    }
}

/// What went wrong, in terms the screen can explain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoteError {
    /// No Wi-Fi connection.
    Offline,
    /// The server needs a user or a key and none is saved.
    MissingCredentials,
    /// Wrong user, password or key.
    Unauthorized,
    /// The account may not do this: on Jellyfin, downloading is off.
    Forbidden,
    NotFound,
    /// The server's certificate is not one a browser would accept, and the
    /// user has not chosen to trust it. Carries its fingerprint when known.
    UntrustedCertificate(Option<[u8; 32]>),
    /// The server shows a different certificate from the one trusted.
    CertificateChanged(Option<[u8; 32]>),
    /// Any other HTTP status.
    Status(u16),
    /// Could not connect, or the connection broke.
    Network(String),
    /// The answer was not what this kind of server sends.
    Parse(String),
    /// More than the reader can hold.
    TooLarge,
    /// The card has `free` bytes and the file needs `needed`.
    NoSpace {
        needed: u64,
        free: u64,
    },
    /// Writing to the card failed.
    Card(String),
    /// The user pressed BOOT, or Cancel on the Wi-Fi page.
    Cancelled,
    /// Another download is running: one at a time.
    Busy,
}

impl RemoteError {
    /// The error for an HTTP status other than 200.
    #[must_use]
    pub fn from_status(status: u16) -> Self {
        match status {
            401 => Self::Unauthorized,
            403 => Self::Forbidden,
            404 => Self::NotFound,
            status => Self::Status(status),
        }
    }
}

impl fmt::Display for RemoteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => formatter.write_str("no Wi-Fi connection"),
            Self::MissingCredentials => formatter.write_str("no user or API key saved"),
            Self::Unauthorized => formatter.write_str("wrong user, password or key"),
            Self::Forbidden => formatter.write_str("not allowed for this account"),
            Self::NotFound => formatter.write_str("not found on the server"),
            Self::UntrustedCertificate(_) => formatter.write_str("untrusted certificate"),
            Self::CertificateChanged(_) => formatter.write_str("certificate changed"),
            Self::Status(status) => write!(formatter, "HTTP status {status}"),
            Self::Network(error) => write!(formatter, "connection failed: {error}"),
            Self::Parse(error) => write!(formatter, "unexpected answer: {error}"),
            Self::TooLarge => formatter.write_str("too large"),
            Self::NoSpace { needed, free } => {
                write!(
                    formatter,
                    "not enough space: needs {needed} bytes, {free} free"
                )
            }
            Self::Card(error) => write!(formatter, "card write failed: {error}"),
            Self::Cancelled => formatter.write_str("cancelled"),
            Self::Busy => formatter.write_str("another download is running"),
        }
    }
}

/// How the reader reaches a server: ESP-IDF's HTTP client on the device, a
/// scripted fake in the tests.
pub trait Transport {
    /// Send `request` and read the whole answer, up to `request.limit`
    /// bytes.
    fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, RemoteError>;

    /// Send `request` and copy a `200` answer into `sink`. `progress` is
    /// called with `(received, total)` once as soon as the headers arrive
    /// (`received` 0) and then as data comes; returning `false` stops the
    /// download with [`RemoteError::Cancelled`]. Any other status is
    /// returned as [`RemoteError::from_status`] without touching `sink`.
    fn download(
        &mut self,
        request: &HttpRequest,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<u64, RemoteError>;
}

/// One file to fetch and where it goes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DownloadItem {
    pub request: HttpRequest,
    pub target: PathBuf,
}

/// How far a download got, for the progress screen.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DownloadProgress {
    /// The file being fetched, from 0.
    pub file: usize,
    pub files: usize,
    pub received: u64,
    pub total: Option<u64>,
}

impl DownloadProgress {
    /// Percent of the current file, when its size is known.
    #[must_use]
    pub fn percent(&self) -> Option<u8> {
        self.total
            .filter(|total| *total > 0)
            .map(|total| (self.received.min(total) * 100 / total) as u8)
    }
}

/// Space left on the card beside what a file needs: directory entries,
/// cluster rounding, the Reader's own caches.
pub const CARD_SPACE_MARGIN: u64 = 4 * 1024 * 1024;

/// Fetch `items` in order. Each file is written as `<target>.part` and
/// renamed when complete, so a library scan never meets half a book.
/// `created_folder` is the folder made for these files (an audiobook of
/// several tracks): on failure or cancel it is removed with everything in
/// it, since half an audiobook is not one. `free_space` answers how many
/// bytes the card has left. `progress` returns `false` to cancel.
pub fn download_files(
    transport: &mut dyn Transport,
    items: &[DownloadItem],
    created_folder: Option<&Path>,
    free_space: &dyn Fn() -> Option<u64>,
    progress: &mut dyn FnMut(DownloadProgress) -> bool,
) -> Result<Vec<PathBuf>, RemoteError> {
    let mut done = Vec::new();
    let result = (|| {
        if let Some(folder) = created_folder {
            fs::create_dir_all(folder).map_err(|error| RemoteError::Card(error.to_string()))?;
            // Taken away only once every track is in: a folder found with
            // it at boot is an audiobook cut short (see
            // `remove_interrupted_downloads`).
            fs::write(folder.join(INCOMPLETE_MARKER), b"")
                .map_err(|error| RemoteError::Card(error.to_string()))?;
        }
        for (index, item) in items.iter().enumerate() {
            let part = part_path(&item.target);
            let mut file =
                fs::File::create(&part).map_err(|error| RemoteError::Card(error.to_string()))?;
            let mut no_space = None;
            let fetched = {
                let mut on_progress = |received: u64, total: Option<u64>| {
                    if received == 0 {
                        if let (Some(total), Some(free)) = (total, free_space()) {
                            if total.saturating_add(CARD_SPACE_MARGIN) > free {
                                no_space = Some(RemoteError::NoSpace {
                                    needed: total,
                                    free,
                                });
                                return false;
                            }
                        }
                    }
                    progress(DownloadProgress {
                        file: index,
                        files: items.len(),
                        received,
                        total,
                    })
                };
                transport.download(&item.request, &mut file, &mut on_progress)
            };
            let synced = file
                .sync_all()
                .map_err(|error| RemoteError::Card(error.to_string()));
            drop(file);
            if let Err(error) = fetched.and_then(|_| synced) {
                let _ = fs::remove_file(&part);
                return Err(no_space.unwrap_or(error));
            }
            if let Err(error) = fs::rename(&part, &item.target) {
                let _ = fs::remove_file(&part);
                return Err(RemoteError::Card(error.to_string()));
            }
            done.push(item.target.clone());
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            if let Some(folder) = created_folder {
                let _ = fs::remove_file(folder.join(INCOMPLETE_MARKER));
            }
            Ok(done)
        }
        Err(error) => {
            match created_folder {
                Some(folder) => {
                    let _ = fs::remove_dir_all(folder);
                }
                None => {
                    for path in &done {
                        let _ = fs::remove_file(path);
                    }
                }
            }
            Err(error)
        }
    }
}

/// Left in a folder of tracks while it is being downloaded.
pub const INCOMPLETE_MARKER: &str = ".download-incomplete";

/// What a download cut short by a reboot, a standby or a flat battery left
/// behind, removed at boot: `.part` files in `Books` and `Audiobooks` and
/// in the folders one level down, and every folder of tracks still holding
/// [`INCOMPLETE_MARKER`] (half an audiobook would otherwise be listed as a
/// whole one). Returns how many files and folders went.
pub fn remove_interrupted_downloads(card_root: &Path) -> usize {
    fn is_part(path: &Path) -> bool {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
    }
    fn remove_parts(folder: &Path) -> usize {
        let Ok(entries) = fs::read_dir(folder) else {
            return 0;
        };
        entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && is_part(path))
            .filter(|path| fs::remove_file(path).is_ok())
            .count()
    }
    let mut removed = 0;
    for library in [
        crate::sd_layout::BOOKS_FOLDER,
        crate::sd_layout::AUDIOBOOKS_FOLDER,
    ] {
        let library = card_root.join(library);
        removed += remove_parts(&library);
        let Ok(entries) = fs::read_dir(&library) else {
            continue;
        };
        for folder in entries.flatten().map(|entry| entry.path()) {
            if !folder.is_dir() {
                continue;
            }
            if folder.join(INCOMPLETE_MARKER).is_file() {
                if fs::remove_dir_all(&folder).is_ok() {
                    removed += 1;
                }
            } else {
                removed += remove_parts(&folder);
            }
        }
    }
    removed
}

/// `Dune.epub` -> `Dune.epub.part`: an extension no library lists.
#[must_use]
pub fn part_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    target.with_file_name(name)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        collections::VecDeque,
        fs,
        io::Write,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::*;

    /// Answers requests from a script, and records them.
    pub struct FakeTransport {
        pub responses: VecDeque<HttpResponse>,
        pub sent: Vec<HttpRequest>,
        /// Bytes each download delivers per call to the sink.
        pub chunk: usize,
    }

    impl FakeTransport {
        pub fn new(responses: Vec<HttpResponse>) -> Self {
            Self {
                responses: responses.into(),
                sent: Vec::new(),
                chunk: 4,
            }
        }
    }

    impl Transport for FakeTransport {
        fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, RemoteError> {
            self.sent.push(request.clone());
            self.responses
                .pop_front()
                .ok_or_else(|| RemoteError::Network("no scripted response".into()))
        }

        fn download(
            &mut self,
            request: &HttpRequest,
            sink: &mut dyn Write,
            progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
        ) -> Result<u64, RemoteError> {
            let response = self.send(request)?;
            if response.status != 200 {
                return Err(RemoteError::from_status(response.status));
            }
            let total = response.body.len() as u64;
            if !progress(0, Some(total)) {
                return Err(RemoteError::Cancelled);
            }
            let mut received = 0;
            for chunk in response.body.chunks(self.chunk) {
                sink.write_all(chunk)
                    .map_err(|error| RemoteError::Card(error.to_string()))?;
                received += chunk.len() as u64;
                if !progress(received, Some(total)) {
                    return Err(RemoteError::Cancelled);
                }
            }
            Ok(received)
        }
    }

    pub fn temp_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rustmix-remote-{name}-{nonce}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn item(url: &str, target: PathBuf) -> DownloadItem {
        DownloadItem {
            request: HttpRequest {
                method: HttpMethod::Get,
                url: url.into(),
                headers: Vec::new(),
                body: Vec::new(),
                limit: 0,
            },
            target,
        }
    }

    #[test]
    fn a_finished_download_has_its_name_and_no_part_file() {
        let dir = temp_dir("one");
        let target = dir.join("Dune.epub");
        let mut transport = FakeTransport::new(vec![HttpResponse::json(200, "epub bytes here")]);
        let mut seen = Vec::new();
        let done = download_files(
            &mut transport,
            &[item("http://nas/1", target.clone())],
            None,
            &|| Some(u64::MAX),
            &mut |progress| {
                seen.push(progress);
                true
            },
        )
        .unwrap();
        assert_eq!(done, [target.clone()]);
        assert_eq!(fs::read_to_string(&target).unwrap(), "epub bytes here");
        assert!(!part_path(&target).exists());
        assert_eq!(seen.first().unwrap().received, 0);
        assert_eq!(seen.last().unwrap().percent(), Some(100));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_cancelled_audiobook_leaves_nothing_behind() {
        let dir = temp_dir("cancel");
        let folder = dir.join("Dune");
        let items = [
            item("http://nas/1", folder.join("01.mp3")),
            item("http://nas/2", folder.join("02.mp3")),
        ];
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(200, "first track"),
            HttpResponse::json(200, "second track"),
        ]);
        let result = download_files(
            &mut transport,
            &items,
            Some(&folder),
            &|| Some(u64::MAX),
            &mut |progress| progress.file == 0 || progress.received < 8,
        );
        assert_eq!(result, Err(RemoteError::Cancelled));
        assert!(!folder.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_full_card_is_reported_before_writing() {
        let dir = temp_dir("space");
        let target = dir.join("Big.epub");
        let mut transport = FakeTransport::new(vec![HttpResponse::json(200, "0123456789")]);
        let result = download_files(
            &mut transport,
            &[item("http://nas/1", target.clone())],
            None,
            &|| Some(CARD_SPACE_MARGIN + 5),
            &mut |_| true,
        );
        assert_eq!(
            result,
            Err(RemoteError::NoSpace {
                needed: 10,
                free: CARD_SPACE_MARGIN + 5
            })
        );
        assert!(!target.exists());
        assert!(!part_path(&target).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_second_book_removes_the_first_of_the_same_batch() {
        let dir = temp_dir("status");
        let items = [
            item("http://nas/1", dir.join("a.epub")),
            item("http://nas/2", dir.join("b.epub")),
        ];
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(200, "a"),
            HttpResponse::json(403, ""),
        ]);
        let result = download_files(&mut transport, &items, None, &|| None, &mut |_| true);
        assert_eq!(result, Err(RemoteError::Forbidden));
        assert!(!dir.join("a.epub").exists());
        assert!(!dir.join("b.epub.part").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_downloads_are_cleared_at_boot() {
        let root = std::env::temp_dir().join(format!("rustmix-interrupted-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let books = root.join("Books");
        let audio = root.join("Audiobooks");
        let half = audio.join("Dune");
        let whole = audio.join("Emma");
        for folder in [&books, &half, &whole] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(books.join("Dune.epub.part"), b"x").unwrap();
        fs::write(books.join("Emma.epub"), b"x").unwrap();
        fs::write(half.join("01.mp3"), b"x").unwrap();
        fs::write(half.join("02.mp3.part"), b"x").unwrap();
        fs::write(half.join(INCOMPLETE_MARKER), b"").unwrap();
        fs::write(whole.join("01.mp3"), b"x").unwrap();
        fs::write(whole.join("02.mp3.PART"), b"x").unwrap();

        assert_eq!(remove_interrupted_downloads(&root), 3);
        assert!(!books.join("Dune.epub.part").exists());
        assert!(books.join("Emma.epub").exists());
        assert!(!half.exists());
        assert!(whole.join("01.mp3").exists());
        assert!(!whole.join("02.mp3.PART").exists());
        assert_eq!(remove_interrupted_downloads(&root), 0);
        // Nothing to do on a card without the libraries.
        assert_eq!(remove_interrupted_downloads(&root.join("missing")), 0);
        fs::remove_dir_all(root).unwrap();
    }
}
