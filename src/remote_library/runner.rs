//! Carries out what the "From a server" screen and the Wi-Fi page ask for:
//! reads the saved servers, lists libraries and folders, searches, reads an
//! item's details and cover, and downloads onto the card.
//!
//! The remote service ([`super::service`]) runs one [`RemoteRunner`] per
//! worker thread and hands it each request together with a [`Transport`]
//! for the server. Tested on the host with a scripted transport and a
//! temporary card.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use super::{
    config::{ServerConfig, ServerKind, ServersConfig},
    destination::{free_file_path, free_folder_path, is_on_card, library_folder, safe_name},
    download_files,
    jellyfin::JellyfinSession,
    model::{EntryKind, RemoteDetails, RemotePage},
    DownloadItem, DownloadProgress, RemoteError, Transport,
};
use crate::{
    app::remote::{DownloadChoice, DownloadedInto, RemoteRow, RemoteServerRow, RemoteUiState},
    sd_layout::AUDIOBOOKS_FOLDER,
};

/// What a finished download did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Downloaded {
    pub into: DownloadedInto,
    pub paths: Vec<PathBuf>,
    /// For a book with a cover on the server: the item's id and cover tag,
    /// so the caller can store the cover as the book's Library thumbnail.
    pub book_cover: Option<(String, String)>,
}

/// Rows of a list with whether each is already on the card.
pub type RemoteRows = (RemotePage, Vec<RemoteRow>);

/// One login-session save at a time: the browse and download workers each
/// hold a runner, and both may log in.
static SESSION_SAVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct RemoteRunner {
    config_path: PathBuf,
    card_root: PathBuf,
    device_id: String,
    version: String,
    config: ServersConfig,
}

impl RemoteRunner {
    #[must_use]
    pub fn new(
        config_path: impl Into<PathBuf>,
        card_root: impl Into<PathBuf>,
        device_id: &str,
        version: &str,
    ) -> Self {
        Self {
            config_path: config_path.into(),
            card_root: card_root.into(),
            device_id: device_id.to_string(),
            version: version.to_string(),
            config: ServersConfig::default(),
        }
    }

    /// The server being browsed, for the caller to build its transport.
    #[must_use]
    pub fn server(&self, index: usize) -> Option<&ServerConfig> {
        self.config.servers.get(index)
    }

    /// Read the saved servers again. Only the kinds this firmware can talk
    /// to are kept.
    pub fn reload(&mut self) -> Result<Vec<RemoteServerRow>, RemoteError> {
        match ServersConfig::load_from_path(&self.config_path) {
            Ok(config) => {
                self.config = config;
                self.config
                    .servers
                    .retain(|server| server.kind.is_supported());
                Ok(self
                    .config
                    .servers
                    .iter()
                    .map(|server| RemoteServerRow {
                        name: server.name.clone(),
                        kind: server.kind,
                    })
                    .collect())
            }
            Err(error) => {
                self.config = ServersConfig::default();
                Err(RemoteError::Parse(format!("{error:#}")))
            }
        }
    }

    /// The position of the server called `name`, after [`Self::reload`].
    #[must_use]
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.config
            .servers
            .iter()
            .position(|server| server.name == name)
    }

    /// Read the saved servers and show them.
    pub fn load_servers(&mut self, ui: &mut RemoteUiState, online: bool) {
        match self.reload() {
            Ok(rows) => ui.show_servers(rows, online),
            Err(error) => ui.show_error(error),
        }
    }

    /// Run `call` with a session on server `index`, saving the server's
    /// new login session afterwards if it changed.
    fn with_session<T>(
        &mut self,
        index: usize,
        transport: &mut dyn Transport,
        call: impl FnOnce(&mut JellyfinSession<'_>, &mut dyn Transport) -> Result<T, RemoteError>,
    ) -> Result<T, RemoteError> {
        let (device_id, version) = (self.device_id.clone(), self.version.clone());
        let server = self
            .config
            .servers
            .get_mut(index)
            .ok_or(RemoteError::NotFound)?;
        let (result, changed) = match server.kind {
            ServerKind::Jellyfin => {
                let mut session = JellyfinSession::new(server, &device_id, &version);
                let result = call(&mut session, transport);
                (result, session.config_changed())
            }
            _ => return Err(RemoteError::Parse("server kind not supported yet".into())),
        };
        if changed {
            let _one_at_a_time = SESSION_SAVE.lock();
            self.save_sessions();
        }
        result
    }

    /// Write the login sessions back, merged into the file as it is now
    /// (the Wi-Fi page may have changed other servers meanwhile).
    fn save_sessions(&self) {
        let Ok(mut saved) = ServersConfig::load_from_path(&self.config_path) else {
            return;
        };
        for server in &self.config.servers {
            if let Some(stored) = saved.find_mut(&server.name) {
                if stored.url == server.url && stored.user == server.user {
                    stored.token.clone_from(&server.token);
                    stored.user_id.clone_from(&server.user_id);
                }
            }
        }
        if let Err(error) = saved.save_to_path(&self.config_path) {
            log::warn!("rustmix-wave=remote-library status=session-save-failed error={error:#}");
        }
    }

    fn rows(&self, page: &RemotePage) -> Vec<RemoteRow> {
        page.entries
            .iter()
            .map(|entry| RemoteRow {
                on_card: is_on_card(&self.card_root, entry),
                entry: entry.clone(),
            })
            .collect()
    }

    /// The book libraries of server `index`.
    pub fn libraries(
        &mut self,
        index: usize,
        transport: &mut dyn Transport,
    ) -> Result<RemoteRows, RemoteError> {
        let page = self.with_session(index, transport, |session, transport| {
            session.libraries(transport)
        })?;
        let rows = self.rows(&page);
        Ok((page, rows))
    }

    /// One page of folder `id` on server `index`.
    pub fn folder(
        &mut self,
        index: usize,
        id: &str,
        start: usize,
        transport: &mut dyn Transport,
    ) -> Result<RemoteRows, RemoteError> {
        let page = self.with_session(index, transport, |session, transport| {
            session.folder(transport, id, start)
        })?;
        let rows = self.rows(&page);
        Ok((page, rows))
    }

    /// One page of what matches `query` in library `library` of server
    /// `index`.
    pub fn search(
        &mut self,
        index: usize,
        library: &str,
        query: &str,
        start: usize,
        transport: &mut dyn Transport,
    ) -> Result<RemoteRows, RemoteError> {
        let page = self.with_session(index, transport, |session, transport| {
            session.search(transport, library, query, start)
        })?;
        let rows = self.rows(&page);
        Ok((page, rows))
    }

    /// Item `id`'s details, and whether it is on the card.
    pub fn details(
        &mut self,
        index: usize,
        id: &str,
        transport: &mut dyn Transport,
    ) -> Result<(RemoteDetails, bool), RemoteError> {
        let details = self.with_session(index, transport, |session, transport| {
            session.details(transport, id)
        })?;
        let on_card = is_on_card(&self.card_root, &details.entry);
        Ok((details, on_card))
    }

    /// Item `id`'s cover picture, as the server resized it to fill
    /// `width` x `height`.
    pub fn cover(
        &mut self,
        index: usize,
        id: &str,
        tag: &str,
        (width, height): (u16, u16),
        transport: &mut dyn Transport,
    ) -> Result<Vec<u8>, RemoteError> {
        let request = self.with_session(index, transport, |session, _| {
            Ok(session.cover_request(id, tag, width, height))
        })?;
        let response = transport.send(&request)?;
        if response.status != 200 {
            return Err(RemoteError::from_status(response.status));
        }
        Ok(response.body)
    }

    pub fn open_server(
        &mut self,
        ui: &mut RemoteUiState,
        index: usize,
        transport: &mut dyn Transport,
    ) {
        match self.libraries(index, transport) {
            Ok((page, rows)) => ui.show_libraries(index, page, rows),
            Err(error) => ui.show_error(error),
        }
    }

    pub fn open_folder(
        &mut self,
        ui: &mut RemoteUiState,
        id: String,
        title: String,
        transport: &mut dyn Transport,
    ) {
        let Some(server) = ui.server else {
            return;
        };
        match self.folder(server, &id, 0, transport) {
            Ok((page, rows)) => ui.show_folder(id, title, page, rows),
            Err(error) => ui.show_error(error),
        }
    }

    pub fn load_more(&mut self, ui: &mut RemoteUiState, transport: &mut dyn Transport) {
        let (Some(server), Some(level)) = (ui.server, ui.current_level()) else {
            return;
        };
        let (Some(id), Some(start)) = (level.id.clone(), level.next_start) else {
            return;
        };
        match self.folder(server, &id, start, transport) {
            Ok((page, rows)) => ui.show_more(page, rows),
            Err(error) => ui.show_error(error),
        }
    }

    /// Download `choice` from server `server`. `progress` redraws the
    /// screen and returns `false` when the user cancels.
    pub fn download(
        &mut self,
        server: usize,
        choice: &DownloadChoice,
        transport: &mut dyn Transport,
        free_space: &dyn Fn() -> Option<u64>,
        progress: &mut dyn FnMut(DownloadProgress) -> bool,
    ) -> Result<Downloaded, RemoteError> {
        let card_root = self.card_root.clone();
        let book_cover = match choice {
            DownloadChoice::Entry(entry)
                if entry.kind == EntryKind::Book && !entry.cover.is_empty() =>
            {
                Some((entry.id.clone(), entry.cover.clone()))
            }
            _ => None,
        };
        let (items, created_folder, into) = match choice {
            DownloadChoice::Entry(entry) => {
                let dir = library_folder(&card_root, entry.kind);
                fs::create_dir_all(&dir).map_err(|error| RemoteError::Card(error.to_string()))?;
                let target = free_file_path(&dir, &safe_name(&entry.file_name))
                    .ok_or_else(|| RemoteError::Card("no free name".into()))?;
                let request = self.with_session(server, transport, |session, _| {
                    Ok(session.download_request(&entry.id))
                })?;
                let into = if entry.kind == EntryKind::Audio {
                    DownloadedInto::Audiobooks
                } else {
                    DownloadedInto::Books
                };
                (vec![DownloadItem { request, target }], None, into)
            }
            DownloadChoice::Folder { id, title } => {
                let tracks = self.with_session(server, transport, |session, transport| {
                    session.folder_tracks(transport, id)
                })?;
                if tracks.is_empty() {
                    return Err(RemoteError::NotFound);
                }
                let audiobooks = card_root.join(AUDIOBOOKS_FOLDER);
                fs::create_dir_all(&audiobooks)
                    .map_err(|error| RemoteError::Card(error.to_string()))?;
                let folder = free_folder_path(&audiobooks, &safe_name(title))
                    .ok_or_else(|| RemoteError::Card("no free name".into()))?;
                let names = unique_names(tracks.iter().map(|track| safe_name(&track.file_name)));
                let mut items = Vec::with_capacity(tracks.len());
                for (track, name) in tracks.iter().zip(names) {
                    let request = self.with_session(server, transport, |session, _| {
                        Ok(session.download_request(&track.id))
                    })?;
                    items.push(DownloadItem {
                        request,
                        target: folder.join(name),
                    });
                }
                (items, Some(folder), DownloadedInto::Audiobooks)
            }
        };
        let paths = download_files(
            transport,
            &items,
            created_folder.as_deref(),
            free_space,
            progress,
        )?;
        Ok(Downloaded {
            into,
            paths,
            book_cover,
        })
    }

    /// Whether an entry of the list is on the card, after a download.
    #[must_use]
    pub fn card_root(&self) -> &Path {
        &self.card_root
    }
}

/// The names given, with `name (2).ext`... for repeats: two tracks called
/// alike must not overwrite each other in the new folder.
fn unique_names(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut taken = HashSet::new();
    names
        .map(|name| {
            if taken.insert(name.to_lowercase()) {
                return name;
            }
            let (stem, extension) = match name.rsplit_once('.') {
                Some((stem, extension)) if !stem.is_empty() => {
                    (stem.to_string(), format!(".{extension}"))
                }
                _ => (name.clone(), String::new()),
            };
            (2..)
                .map(|number| format!("{stem} ({number}){extension}"))
                .find(|candidate| taken.insert(candidate.to_lowercase()))
                .unwrap_or(name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{
        app::remote::{RemoteRequest, RemoteView},
        remote_library::{
            tests::{temp_dir, FakeTransport},
            HttpResponse,
        },
    };

    const SERVERS: &str = "kind1=jellyfin\nname1=Casa\nurl1=192.168.1.10:8096\napikey1=KEY\nkind2=plex\nname2=Plex\nurl2=192.168.1.11:32400\n";

    fn runner(root: &Path) -> RemoteRunner {
        let system = root.join("System");
        fs::create_dir_all(&system).unwrap();
        fs::write(system.join("SERVERS.TXT"), SERVERS).unwrap();
        RemoteRunner::new(system.join("SERVERS.TXT"), root, "dev", "1.6.0")
    }

    #[test]
    fn unsupported_kinds_are_not_offered_and_one_server_opens() {
        let root = temp_dir("runner-servers");
        let mut runner = runner(&root);
        let mut ui = RemoteUiState::default();
        runner.load_servers(&mut ui, true);
        assert_eq!(ui.servers.len(), 1);
        assert_eq!(
            ui.take_request(),
            Some(RemoteRequest::OpenServer { server: 0 })
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn browse_then_download_a_book_into_books() {
        let root = temp_dir("runner-book");
        fs::create_dir_all(root.join("Books")).unwrap();
        fs::write(root.join("Books/Dune.epub"), "older copy").unwrap();
        let mut runner = runner(&root);
        let mut ui = RemoteUiState::default();
        runner.load_servers(&mut ui, true);
        ui.take_request();
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(
                200,
                r#"{"Items":[{"Name":"Libri","Id":"b1","CollectionType":"books"}]}"#,
            ),
            HttpResponse::json(
                200,
                r#"{"Items":[{"Name":"Dune","Id":"e1","Type":"Book","IsFolder":false,"Path":"/l/Dune.epub"}],"TotalRecordCount":1}"#,
            ),
            HttpResponse::json(200, "new epub"),
        ]);
        runner.open_server(&mut ui, 0, &mut transport);
        assert_eq!(ui.view, RemoteView::Browse);
        runner.open_folder(&mut ui, "b1".into(), "Libri".into(), &mut transport);
        let row = ui.current_level().unwrap().rows[0].clone();
        assert!(row.on_card);
        let done = runner
            .download(
                0,
                &DownloadChoice::Entry(row.entry),
                &mut transport,
                &|| None,
                &mut |_| true,
            )
            .unwrap();
        assert_eq!(done.into, DownloadedInto::Books);
        assert_eq!(done.paths, [root.join("Books/Dune (2).epub")]);
        assert_eq!(
            fs::read_to_string(root.join("Books/Dune.epub")).unwrap(),
            "older copy"
        );
        assert_eq!(fs::read_to_string(&done.paths[0]).unwrap(), "new epub");
        assert!(transport.sent[2].url.ends_with("/Items/e1/Download"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_of_tracks_becomes_one_audiobook_folder() {
        let root = temp_dir("runner-folder");
        let mut runner = runner(&root);
        let mut ui = RemoteUiState::default();
        runner.load_servers(&mut ui, true);
        ui.server = Some(0);
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(
                200,
                r#"{"Items":[
                    {"Name":"1","Id":"t1","Type":"Audio","IsFolder":false,"Path":"/a/Dune/01.mp3"},
                    {"Name":"1b","Id":"t2","Type":"Audio","IsFolder":false,"Path":"/a/Dune/CD2/01.mp3"}
                ],"TotalRecordCount":2}"#,
            ),
            HttpResponse::json(200, "track one"),
            HttpResponse::json(200, "track two"),
        ]);
        let done = runner
            .download(
                0,
                &DownloadChoice::Folder {
                    id: "dune".into(),
                    title: "Dune: Parte 1".into(),
                },
                &mut transport,
                &|| Some(u64::MAX),
                &mut |_| true,
            )
            .unwrap();
        let folder = root.join("Audiobooks/Dune_ Parte 1");
        assert_eq!(
            done.paths,
            [folder.join("01.mp3"), folder.join("01 (2).mp3")]
        );
        assert_eq!(
            fs::read_to_string(folder.join("01 (2).mp3")).unwrap(),
            "track two"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_login_is_saved_without_touching_other_servers() {
        let root = temp_dir("runner-login");
        let system = root.join("System");
        fs::create_dir_all(&system).unwrap();
        fs::write(
            system.join("SERVERS.TXT"),
            "kind1=jellyfin\nname1=Casa\nurl1=nas:8096\nuser1=anna\npassword1=pw\n",
        )
        .unwrap();
        let mut runner = RemoteRunner::new(system.join("SERVERS.TXT"), &root, "dev", "1");
        let mut ui = RemoteUiState::default();
        runner.load_servers(&mut ui, true);
        // Meanwhile the Wi-Fi page adds a second server.
        fs::write(
            system.join("SERVERS.TXT"),
            "kind1=jellyfin\nname1=Casa\nurl1=nas:8096\nuser1=anna\npassword1=pw\nkind2=jellyfin\nname2=Altro\nurl2=nas2:8096\n",
        )
        .unwrap();
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(200, r#"{"AccessToken":"tok","User":{"Id":"u1"}}"#),
            HttpResponse::json(200, r#"{"Items":[]}"#),
        ]);
        runner.open_server(&mut ui, 0, &mut transport);
        let saved = ServersConfig::load_from_path(system.join("SERVERS.TXT")).unwrap();
        assert_eq!(saved.servers.len(), 2);
        assert_eq!(saved.find("Casa").unwrap().token, "tok");
        assert_eq!(saved.find("Casa").unwrap().password, "pw");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repeated_names_are_numbered() {
        let names = unique_names(
            ["01.mp3", "02.mp3", "01.MP3", "01.mp3"]
                .into_iter()
                .map(String::from),
        );
        assert_eq!(names, ["01.mp3", "02.mp3", "01 (2).MP3", "01 (3).mp3"]);
    }
}
