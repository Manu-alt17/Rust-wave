//! Upload > From a server: what the screen shows and what the keys do.
//!
//! The screen never touches the network itself. Each step that needs the
//! server (reading the saved servers, a list, a download) is left as a
//! [`RemoteRequest`] for the runtime owner in main.rs, which carries it out
//! and hands the result back through the `show_*` methods. Meanwhile the
//! screen reads "Loading...".
//!
//! The list is a grid of covers like the Library's. The covers arrive one
//! at a time after the list ([`RemoteUiState::next_missing_cover`], asked
//! by the runtime owner whenever the network is free), so the list never
//! waits for them.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::{
    buttons::ButtonEvent,
    cover_cache::CachedThumbnail,
    remote_library::{
        config::ServerKind,
        model::{EntryKind, RemoteDetails, RemoteEntry, RemotePage},
        DownloadProgress, RemoteError,
    },
};

/// Cells of the cover grid shown at a time: two rows of two.
pub const REMOTE_ROWS_PER_PAGE: usize = 4;
/// Covers kept in memory: about 6.5 KB each.
const MAX_COVERS: usize = 60;

/// The key of an entry's cover: its id and the server's tag for the
/// picture.
#[must_use]
pub fn cover_key(entry: &RemoteEntry) -> String {
    format!("{}/{}", entry.id, entry.cover)
}

/// One saved server, as the list of servers shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteServerRow {
    pub name: String,
    pub kind: ServerKind,
}

/// One row of a server's list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteRow {
    pub entry: RemoteEntry,
    /// A file by this name is already in the card's library.
    pub on_card: bool,
}

/// One level of the browse: the libraries, or a folder inside one.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteLevel {
    /// The folder's id; `None` for the list of libraries.
    pub id: Option<String>,
    pub title: String,
    pub rows: Vec<RemoteRow>,
    pub next_start: Option<usize>,
    pub selected: usize,
}

impl RemoteLevel {
    /// Supported MP3 tracks among the loaded rows: two or more make the
    /// folder downloadable as one audiobook.
    #[must_use]
    pub fn track_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.entry.kind == EntryKind::Audio && row.entry.is_supported())
            .count()
    }

    /// Whether the first row is "Download as an audiobook".
    #[must_use]
    pub fn offers_whole_folder(&self) -> bool {
        self.id.is_some() && self.track_count() >= 2
    }

    /// Rows on screen: the entries, after the whole-folder row if any.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.rows.len() + usize::from(self.offers_whole_folder())
    }

    /// The entry at screen row `index`, `None` for the whole-folder row.
    #[must_use]
    pub fn row(&self, index: usize) -> Option<&RemoteRow> {
        let offset = usize::from(self.offers_whole_folder());
        index
            .checked_sub(offset)
            .and_then(|index| self.rows.get(index))
    }
}

/// What gets downloaded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DownloadChoice {
    /// One book or one audio file.
    Entry(RemoteEntry),
    /// Every MP3 of a folder, as one audiobook named after the folder.
    Folder { id: String, title: String },
}

impl DownloadChoice {
    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::Entry(entry) => &entry.title,
            Self::Folder { title, .. } => title,
        }
    }
}

/// What the runtime owner is asked to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoteRequest {
    /// Read the saved servers.
    LoadServers,
    /// Connect to server `server` and list its libraries.
    OpenServer {
        server: usize,
    },
    /// List a folder of the open server.
    OpenFolder {
        id: String,
        title: String,
    },
    /// The next page of the folder on screen.
    LoadMore,
    Download(DownloadChoice),
    /// The details of the entry being confirmed: description, narrator.
    /// Asked without leaving the confirmation.
    Details {
        id: String,
    },
}

/// Where a finished download went.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DownloadedInto {
    Books,
    Audiobooks,
}

/// The screen's state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoteView {
    /// Waiting for the runtime owner.
    Loading,
    /// No server saved, or no Wi-Fi: the screen says what to do.
    NoServers,
    Offline,
    /// The saved servers, when there is more than one.
    Servers,
    Browse,
    /// SELECT downloads, BOOT goes back to the list.
    Confirm(DownloadChoice),
    Downloading {
        title: String,
        progress: DownloadProgress,
        /// Average speed so far, KB/s.
        kbps: u32,
    },
    Done {
        title: String,
        into: DownloadedInto,
        files: usize,
    },
    /// What went wrong; SELECT or BOOT goes back.
    Failed(RemoteError),
    /// The row is a format the firmware cannot open.
    Unsupported(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteUiState {
    pub view: RemoteView,
    pub servers: Vec<RemoteServerRow>,
    pub server_selected: usize,
    /// The server being browsed.
    pub server: Option<usize>,
    /// From the libraries down to the folder on screen.
    pub levels: Vec<RemoteLevel>,
    /// The details of the entry being confirmed, once they arrive.
    pub details: Option<RemoteDetails>,
    /// Covers already made, by [`cover_key`], and the order they came in.
    pub covers: HashMap<String, CachedThumbnail>,
    cover_order: VecDeque<String>,
    /// Covers the server could not give: not asked again.
    covers_failed: HashSet<String>,
    /// BOOT on the download screen: the runtime owner stops the download.
    cancel_requested: bool,
    /// A download running in the background, as the Wi-Fi screen shows it:
    /// one started from the page.
    pub background_download: Option<String>,
    request: Option<RemoteRequest>,
}

impl Default for RemoteUiState {
    fn default() -> Self {
        Self {
            view: RemoteView::Loading,
            servers: Vec::new(),
            server_selected: 0,
            server: None,
            levels: Vec::new(),
            details: None,
            covers: HashMap::new(),
            cover_order: VecDeque::new(),
            covers_failed: HashSet::new(),
            cancel_requested: false,
            background_download: None,
            request: None,
        }
    }
}

/// What BOOT did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteBack {
    /// Handled inside the screen.
    Stayed,
    /// The screen is done: go to the previous one.
    Leave,
}

impl RemoteUiState {
    /// Entering the screen: start from the saved servers.
    pub fn open(&mut self) {
        let background_download = self.background_download.take();
        *self = Self::default();
        self.background_download = background_download;
        self.request = Some(RemoteRequest::LoadServers);
    }

    pub fn take_request(&mut self) -> Option<RemoteRequest> {
        self.request.take()
    }

    #[must_use]
    pub fn has_request(&self) -> bool {
        self.request.is_some()
    }

    fn ask(&mut self, request: RemoteRequest) {
        self.view = RemoteView::Loading;
        self.request = Some(request);
    }

    /// The saved servers arrived. With one only, it opens right away.
    pub fn show_servers(&mut self, servers: Vec<RemoteServerRow>, online: bool) {
        self.servers = servers;
        self.server_selected = 0;
        self.levels.clear();
        self.server = None;
        if self.servers.is_empty() {
            self.view = RemoteView::NoServers;
        } else if !online {
            self.view = RemoteView::Offline;
        } else if self.servers.len() == 1 {
            self.ask(RemoteRequest::OpenServer { server: 0 });
        } else {
            self.view = RemoteView::Servers;
        }
    }

    /// The libraries of the server just opened.
    pub fn show_libraries(&mut self, server: usize, page: RemotePage, rows: Vec<RemoteRow>) {
        self.server = Some(server);
        self.levels = vec![RemoteLevel {
            id: None,
            title: self
                .servers
                .get(server)
                .map(|row| row.name.clone())
                .unwrap_or_default(),
            rows,
            next_start: page.next_start,
            selected: 0,
        }];
        self.view = RemoteView::Browse;
    }

    /// A folder just opened.
    pub fn show_folder(
        &mut self,
        id: String,
        title: String,
        page: RemotePage,
        rows: Vec<RemoteRow>,
    ) {
        self.levels.push(RemoteLevel {
            id: Some(id),
            title,
            rows,
            next_start: page.next_start,
            selected: 0,
        });
        self.view = RemoteView::Browse;
    }

    /// The next page of the folder on screen.
    pub fn show_more(&mut self, page: RemotePage, rows: Vec<RemoteRow>) {
        if let Some(level) = self.levels.last_mut() {
            level.rows.extend(rows);
            level.next_start = page.next_start;
            // The row past the old end, which the user was moving to.
            level.selected = (level.selected + 1).min(level.row_count().saturating_sub(1));
        }
        self.view = RemoteView::Browse;
    }

    pub fn show_progress(&mut self, title: &str, progress: DownloadProgress, kbps: u32) {
        self.view = RemoteView::Downloading {
            title: title.to_string(),
            progress,
            kbps,
        };
    }

    pub fn show_done(&mut self, title: &str, into: DownloadedInto, files: usize) {
        self.view = RemoteView::Done {
            title: title.to_string(),
            into,
            files,
        };
    }

    pub fn show_error(&mut self, error: RemoteError) {
        self.view = RemoteView::Failed(error);
    }

    /// A download ended without finishing: cancelled goes back to the
    /// list, anything else is explained.
    pub fn show_download_failed(&mut self, error: RemoteError) {
        if error == RemoteError::Cancelled {
            self.view = RemoteView::Browse;
        } else {
            self.show_error(error);
        }
    }

    /// Details arrived; kept only if the same entry is still being
    /// confirmed.
    pub fn show_details(&mut self, details: RemoteDetails) {
        if let RemoteView::Confirm(DownloadChoice::Entry(entry)) = &self.view {
            if entry.id == details.entry.id {
                self.details = Some(details);
            }
        }
    }

    /// BOOT pressed while downloading: taken once by the runtime owner.
    pub fn take_cancel(&mut self) -> bool {
        std::mem::take(&mut self.cancel_requested)
    }

    /// The entries in the cells on screen, in order.
    #[must_use]
    pub fn visible_entries(&self) -> Vec<&RemoteEntry> {
        let Some(level) = self.current_level() else {
            return Vec::new();
        };
        let count = level.row_count();
        if count == 0 {
            return Vec::new();
        }
        let first = level.selected / REMOTE_ROWS_PER_PAGE * REMOTE_ROWS_PER_PAGE;
        let end = (first + REMOTE_ROWS_PER_PAGE).min(count);
        (first..end)
            .filter_map(|index| level.row(index))
            .map(|row| &row.entry)
            .collect()
    }

    /// The first cell on screen whose cover the server has and the reader
    /// has not made yet; `None` when the list is not on screen.
    #[must_use]
    pub fn next_missing_cover(&self) -> Option<RemoteEntry> {
        if self.view != RemoteView::Browse {
            return None;
        }
        self.visible_entries()
            .into_iter()
            .filter(|entry| !entry.cover.is_empty())
            .find(|entry| {
                let key = cover_key(entry);
                !self.covers.contains_key(&key) && !self.covers_failed.contains(&key)
            })
            .cloned()
    }

    /// A cover arrived, or could not be had (`None`).
    pub fn store_cover(&mut self, entry: &RemoteEntry, cover: Option<CachedThumbnail>) {
        let key = cover_key(entry);
        let Some(cover) = cover else {
            self.covers_failed.insert(key);
            return;
        };
        if self.covers.insert(key.clone(), cover).is_none() {
            self.cover_order.push_back(key);
        }
        while self.cover_order.len() > MAX_COVERS {
            if let Some(oldest) = self.cover_order.pop_front() {
                self.covers.remove(&oldest);
            }
        }
    }

    /// The cover of `entry`, when made.
    #[must_use]
    pub fn cover(&self, entry: &RemoteEntry) -> Option<&CachedThumbnail> {
        if entry.cover.is_empty() {
            return None;
        }
        self.covers.get(&cover_key(entry))
    }

    /// Mark rows as on the card after a download, without reloading.
    pub fn refresh_on_card(&mut self, mut is_on_card: impl FnMut(&RemoteEntry) -> bool) {
        for level in &mut self.levels {
            for row in &mut level.rows {
                row.on_card = is_on_card(&row.entry);
            }
        }
    }

    #[must_use]
    pub fn current_level(&self) -> Option<&RemoteLevel> {
        self.levels.last()
    }

    /// Up, Down, SELECT.
    pub fn apply(&mut self, event: ButtonEvent) {
        match self.view.clone() {
            RemoteView::Servers => match event {
                ButtonEvent::Up => {
                    self.server_selected = self
                        .server_selected
                        .checked_sub(1)
                        .unwrap_or(self.servers.len().saturating_sub(1));
                }
                ButtonEvent::Down => {
                    self.server_selected = (self.server_selected + 1) % self.servers.len().max(1);
                }
                ButtonEvent::Select => {
                    let server = self.server_selected;
                    self.ask(RemoteRequest::OpenServer { server });
                }
            },
            RemoteView::Browse => self.apply_browse(event),
            RemoteView::Confirm(choice) => {
                if event == ButtonEvent::Select {
                    self.ask(RemoteRequest::Download(choice));
                }
            }
            RemoteView::Done { .. } | RemoteView::Unsupported(_) => {
                if event == ButtonEvent::Select {
                    self.view = RemoteView::Browse;
                }
            }
            // SELECT on a failure is BOOT, which may leave the screen: the
            // caller handles it (`AppState::apply_remote`).
            RemoteView::Failed(_)
            | RemoteView::Loading
            | RemoteView::NoServers
            | RemoteView::Offline
            | RemoteView::Downloading { .. } => {}
        }
    }

    fn apply_browse(&mut self, event: ButtonEvent) {
        let Some(level) = self.levels.last_mut() else {
            return;
        };
        let count = level.row_count();
        match event {
            ButtonEvent::Up => {
                if count > 0 {
                    level.selected = level.selected.checked_sub(1).unwrap_or(count - 1);
                }
            }
            ButtonEvent::Down => {
                if level.selected + 1 < count {
                    level.selected += 1;
                } else if level.next_start.is_some() {
                    self.ask(RemoteRequest::LoadMore);
                } else if count > 0 {
                    level.selected = 0;
                }
            }
            ButtonEvent::Select => {
                let selected = level.selected;
                if level.offers_whole_folder() && selected == 0 {
                    let choice = DownloadChoice::Folder {
                        id: level.id.clone().unwrap_or_default(),
                        title: level.title.clone(),
                    };
                    self.view = RemoteView::Confirm(choice);
                    return;
                }
                let Some(row) = level.row(selected).cloned() else {
                    return;
                };
                let entry = row.entry;
                if entry.kind == EntryKind::Folder {
                    self.ask(RemoteRequest::OpenFolder {
                        id: entry.id,
                        title: entry.title,
                    });
                } else if entry.is_supported() {
                    self.details = None;
                    self.request = Some(RemoteRequest::Details {
                        id: entry.id.clone(),
                    });
                    self.view = RemoteView::Confirm(DownloadChoice::Entry(entry));
                } else {
                    self.view = RemoteView::Unsupported(entry.format_label());
                }
            }
        }
    }

    /// BOOT: one step up, and out of the screen from its top.
    pub fn back(&mut self) -> RemoteBack {
        match self.view {
            RemoteView::Confirm(_) | RemoteView::Done { .. } | RemoteView::Unsupported(_) => {
                self.view = RemoteView::Browse;
                RemoteBack::Stayed
            }
            // The download screen's BOOT cancels, in the runtime owner.
            RemoteView::Downloading { .. } => {
                self.cancel_requested = true;
                RemoteBack::Stayed
            }
            RemoteView::Browse | RemoteView::Failed(_) => {
                if matches!(self.view, RemoteView::Failed(_)) && !self.levels.is_empty() {
                    // A failed step leaves the list it started from.
                    self.view = RemoteView::Browse;
                    return RemoteBack::Stayed;
                }
                if self.levels.len() > 1 {
                    self.levels.pop();
                    self.view = RemoteView::Browse;
                    RemoteBack::Stayed
                } else if self.servers.len() > 1 && self.server.is_some() {
                    self.levels.clear();
                    self.server = None;
                    self.view = RemoteView::Servers;
                    RemoteBack::Stayed
                } else {
                    RemoteBack::Leave
                }
            }
            RemoteView::Loading
            | RemoteView::NoServers
            | RemoteView::Offline
            | RemoteView::Servers => RemoteBack::Leave,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: EntryKind, format: &str) -> RemoteRow {
        RemoteRow {
            entry: RemoteEntry {
                id: id.into(),
                title: format!("Title {id}"),
                author: String::new(),
                kind,
                file_name: format!("{id}.{format}"),
                format: format.into(),
                ..RemoteEntry::default()
            },
            on_card: false,
        }
    }

    fn page(next_start: Option<usize>) -> RemotePage {
        RemotePage {
            entries: Vec::new(),
            next_start,
        }
    }

    fn servers(count: usize) -> Vec<RemoteServerRow> {
        (0..count)
            .map(|index| RemoteServerRow {
                name: format!("S{index}"),
                kind: ServerKind::Jellyfin,
            })
            .collect()
    }

    #[test]
    fn one_server_opens_by_itself_and_several_are_listed() {
        let mut state = RemoteUiState::default();
        state.open();
        assert_eq!(state.take_request(), Some(RemoteRequest::LoadServers));
        state.show_servers(servers(1), true);
        assert_eq!(
            state.take_request(),
            Some(RemoteRequest::OpenServer { server: 0 })
        );

        let mut state = RemoteUiState::default();
        state.show_servers(servers(2), true);
        assert_eq!(state.view, RemoteView::Servers);
        state.apply(ButtonEvent::Down);
        state.apply(ButtonEvent::Select);
        assert_eq!(
            state.take_request(),
            Some(RemoteRequest::OpenServer { server: 1 })
        );

        let mut state = RemoteUiState::default();
        state.show_servers(Vec::new(), true);
        assert_eq!(state.view, RemoteView::NoServers);
        state.show_servers(servers(1), false);
        assert_eq!(state.view, RemoteView::Offline);
        assert_eq!(state.back(), RemoteBack::Leave);
    }

    #[test]
    fn folders_open_books_ask_first_and_unsupported_formats_explain() {
        let mut state = RemoteUiState::default();
        state.show_servers(servers(1), true);
        state.take_request();
        state.show_libraries(0, page(None), vec![entry("lib", EntryKind::Folder, "")]);
        state.apply(ButtonEvent::Select);
        assert_eq!(
            state.take_request(),
            Some(RemoteRequest::OpenFolder {
                id: "lib".into(),
                title: "Title lib".into()
            })
        );
        state.show_folder(
            "lib".into(),
            "Libri".into(),
            page(None),
            vec![
                entry("a", EntryKind::Book, "epub"),
                entry("b", EntryKind::Book, "pdf"),
            ],
        );
        state.apply(ButtonEvent::Select);
        let RemoteView::Confirm(DownloadChoice::Entry(chosen)) = state.view.clone() else {
            panic!("expected a confirmation, got {:?}", state.view);
        };
        assert_eq!(chosen.id, "a");
        // The details are asked without leaving the confirmation.
        assert_eq!(
            state.take_request(),
            Some(RemoteRequest::Details { id: "a".into() })
        );
        state.show_details(RemoteDetails {
            entry: chosen.clone(),
            overview: "Trama".into(),
            ..RemoteDetails::default()
        });
        assert_eq!(state.details.as_ref().unwrap().overview, "Trama");
        state.apply(ButtonEvent::Select);
        assert!(matches!(
            state.take_request(),
            Some(RemoteRequest::Download(DownloadChoice::Entry(_)))
        ));
        state.show_done("Title a", DownloadedInto::Books, 1);
        state.apply(ButtonEvent::Select);
        state.apply(ButtonEvent::Down);
        state.apply(ButtonEvent::Select);
        assert_eq!(state.view, RemoteView::Unsupported("PDF".into()));
        assert_eq!(state.back(), RemoteBack::Stayed);
        assert_eq!(state.back(), RemoteBack::Stayed);
        assert_eq!(state.levels.len(), 1);
        assert_eq!(state.back(), RemoteBack::Leave);
    }

    #[test]
    fn a_folder_of_tracks_offers_the_whole_audiobook_first() {
        let mut state = RemoteUiState::default();
        state.show_servers(servers(1), true);
        state.show_libraries(0, page(None), Vec::new());
        state.show_folder(
            "dune".into(),
            "Dune".into(),
            page(None),
            vec![
                entry("1", EntryKind::Audio, "mp3"),
                entry("2", EntryKind::Audio, "mp3"),
                entry("c", EntryKind::Book, "jpg"),
            ],
        );
        let level = state.current_level().unwrap();
        assert!(level.offers_whole_folder());
        assert_eq!(level.row_count(), 4);
        state.apply(ButtonEvent::Select);
        assert_eq!(
            state.view,
            RemoteView::Confirm(DownloadChoice::Folder {
                id: "dune".into(),
                title: "Dune".into()
            })
        );
    }

    #[test]
    fn moving_past_the_last_row_loads_the_next_page() {
        let mut state = RemoteUiState::default();
        state.show_servers(servers(1), true);
        assert_eq!(
            state.take_request(),
            Some(RemoteRequest::OpenServer { server: 0 })
        );
        state.show_libraries(0, page(None), Vec::new());
        state.show_folder(
            "lib".into(),
            "Libri".into(),
            page(Some(2)),
            vec![
                entry("a", EntryKind::Book, "epub"),
                entry("b", EntryKind::Book, "epub"),
            ],
        );
        state.apply(ButtonEvent::Down);
        assert!(state.take_request().is_none());
        state.apply(ButtonEvent::Down);
        assert_eq!(state.take_request(), Some(RemoteRequest::LoadMore));
        state.show_more(page(None), vec![entry("c", EntryKind::Book, "epub")]);
        assert_eq!(state.current_level().unwrap().selected, 2);
        state.apply(ButtonEvent::Down);
        assert_eq!(state.current_level().unwrap().selected, 0);
    }

    #[test]
    fn covers_are_asked_for_the_cells_on_screen_once() {
        let mut state = RemoteUiState::default();
        state.show_servers(servers(1), true);
        state.take_request();
        let mut rows: Vec<RemoteRow> = (0..6)
            .map(|index| entry(&index.to_string(), EntryKind::Book, "epub"))
            .collect();
        for row in &mut rows[1..] {
            row.entry.cover = "tag".into();
        }
        state.show_libraries(0, page(None), rows);
        let first = state.next_missing_cover().unwrap();
        assert_eq!(first.id, "1");
        state.store_cover(&first, None);
        let second = state.next_missing_cover().unwrap();
        assert_eq!(second.id, "2");
        let thumbnail = CachedThumbnail {
            width: 1,
            height: 1,
            bits: vec![0],
            placeholder: false,
        };
        state.store_cover(&second, Some(thumbnail.clone()));
        assert!(state.cover(&second).is_some());
        state.store_cover(&state.next_missing_cover().unwrap(), Some(thumbnail));
        // Cells 4 and 5 are on the next page.
        assert_eq!(state.next_missing_cover(), None);
        for _ in 0..4 {
            state.apply(ButtonEvent::Down);
        }
        assert_eq!(state.next_missing_cover().unwrap().id, "4");
        state.view = RemoteView::Loading;
        assert_eq!(state.next_missing_cover(), None);
    }

    #[test]
    fn boot_while_downloading_asks_to_cancel_once() {
        let mut state = RemoteUiState::default();
        state.show_progress("Dune", DownloadProgress::default(), 0);
        assert_eq!(state.back(), RemoteBack::Stayed);
        assert!(state.take_cancel());
        assert!(!state.take_cancel());
        state.show_download_failed(RemoteError::Cancelled);
        assert_eq!(state.view, RemoteView::Browse);
    }

    #[test]
    fn boot_from_a_library_of_one_of_several_servers_returns_to_the_servers() {
        let mut state = RemoteUiState::default();
        state.show_servers(servers(2), true);
        state.show_libraries(1, page(None), Vec::new());
        assert_eq!(state.back(), RemoteBack::Stayed);
        assert_eq!(state.view, RemoteView::Servers);
        assert_eq!(state.back(), RemoteBack::Leave);
    }

    #[test]
    fn a_failure_goes_back_to_the_list_it_came_from() {
        let mut state = RemoteUiState::default();
        state.show_servers(servers(1), true);
        state.show_libraries(0, page(None), vec![entry("lib", EntryKind::Folder, "")]);
        state.show_error(RemoteError::Forbidden);
        assert_eq!(state.back(), RemoteBack::Stayed);
        assert_eq!(state.view, RemoteView::Browse);
        // Failing to open the server at all leaves the screen.
        let mut state = RemoteUiState::default();
        state.show_servers(servers(1), true);
        state.show_error(RemoteError::Unauthorized);
        assert_eq!(state.back(), RemoteBack::Leave);
    }
}
