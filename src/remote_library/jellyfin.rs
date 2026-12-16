//! Jellyfin and Emby: the libraries of type "books", browsed folder by
//! folder, and the original files downloaded as they are.
//!
//! Endpoints and fields as in Jellyfin's own controllers (`UserController`,
//! `UserViewsController`, `ItemsController`, `LibraryController`):
//!
//! - log in: `POST /Users/AuthenticateByName` `{"Username","Pw"}` gives
//!   `AccessToken` and `User.Id`; or an API key from the dashboard;
//! - every request carries `Authorization: MediaBrowser Client=...,
//!   Device=..., DeviceId=..., Version=..., Token=...`;
//! - libraries: `GET /UserViews?userId=` for an account, or
//!   `GET /Library/MediaFolders` with an API key, which has no user;
//! - a folder: `GET /Items?parentId=&startIndex=&limit=`, not recursive, so
//!   any folder layout works;
//! - a file: `GET /Items/{id}/Download`, which needs the account's "Allow
//!   media downloading" permission;
//! - a search: the same `GET /Items`, recursive, with `searchTerm`;
//! - one item's details: `GET /Items?ids=`, which every version and an API
//!   key both accept;
//! - a cover: `GET /Items/{id}/Images/Primary`, resized by the server.
//!
//! Book authors are `People` of kind `Author` (the Bookshelf plugin reads
//! them from the OPF's `dc:creator`); audio files carry theirs as
//! `AlbumArtist` or `Artists`.
//!
//! Jellyfin does not gather an audiobook of several files into one item: a
//! folder of MP3 tracks lists as a folder, which the reader downloads whole.

use serde_json::Value;

use super::{
    config::ServerConfig,
    model::{
        extension_of, file_name_of, plain_text, EntryKind, RemoteDetails, RemoteEntry, RemotePage,
    },
    url::encode_component,
    HttpMethod, HttpRequest, RemoteError, Transport,
};

/// Rows asked for at a time while browsing.
pub const PAGE_SIZE: usize = 40;
/// Rows asked for at a time when collecting a folder's tracks.
const TRACKS_PAGE_SIZE: usize = 200;
/// Most tracks one audiobook download takes.
const MAX_TRACKS: usize = 1000;
/// Largest list response read, in bytes.
const MAX_LIST_BYTES: usize = 256 * 1024;
/// Largest cover picture read, in bytes: the server resizes it first.
const MAX_COVER_BYTES: usize = 512 * 1024;
/// Fields every list asks for: the file's path (its name and format),
/// year, people (authors, narrators) and media sources (the size).
const LIST_FIELDS: &str = "Path,ProductionYear,People,MediaSources";
/// Item types a search returns: what the reader can list.
const SEARCH_TYPES: &str = "Book,AudioBook,Audio,Folder,MusicAlbum";
/// The client name the server's dashboard shows for this device.
const CLIENT_NAME: &str = "Rustmix Wave";
const DEVICE_NAME: &str = "Rustmix Wave e-reader";

/// Talks to one Jellyfin or Emby server. Logging in fills `server.token`
/// and `server.user_id`; [`Self::config_changed`] tells the caller to save
/// them, so the next connection skips the login.
pub struct JellyfinSession<'a> {
    server: &'a mut ServerConfig,
    device_id: String,
    version: String,
    config_changed: bool,
}

impl<'a> JellyfinSession<'a> {
    pub fn new(server: &'a mut ServerConfig, device_id: &str, version: &str) -> Self {
        Self {
            server,
            device_id: sanitize_header_value(device_id),
            version: sanitize_header_value(version),
            config_changed: false,
        }
    }

    /// Whether a login changed the saved session.
    #[must_use]
    pub fn config_changed(&self) -> bool {
        self.config_changed
    }

    fn uses_api_key(&self) -> bool {
        !self.server.api_key.is_empty()
    }

    fn token(&self) -> &str {
        if self.uses_api_key() {
            &self.server.api_key
        } else {
            &self.server.token
        }
    }

    /// The `Authorization` header: who the client is, and the token once
    /// there is one.
    #[must_use]
    pub fn authorization(&self) -> String {
        let mut header = format!(
            "MediaBrowser Client=\"{CLIENT_NAME}\", Device=\"{DEVICE_NAME}\", DeviceId=\"{}\", Version=\"{}\"",
            self.device_id, self.version
        );
        let token = self.token();
        if !token.is_empty() {
            header.push_str(&format!(", Token=\"{}\"", sanitize_header_value(token)));
        }
        header
    }

    fn request(&self, method: HttpMethod, path: &str, body: Vec<u8>, limit: usize) -> HttpRequest {
        let mut headers = vec![
            ("Authorization", self.authorization()),
            ("Accept", "application/json".to_string()),
        ];
        if !body.is_empty() {
            headers.push(("Content-Type", "application/json".to_string()));
        }
        HttpRequest {
            method,
            url: self.server.url.join(path),
            headers,
            body,
            limit,
        }
    }

    /// Log in with user and password, keeping the session in the config.
    fn login(&mut self, transport: &mut dyn Transport) -> Result<(), RemoteError> {
        if self.server.user.is_empty() {
            return Err(RemoteError::MissingCredentials);
        }
        self.server.token.clear();
        let body = serde_json::json!({
            "Username": self.server.user,
            "Pw": self.server.password,
        })
        .to_string()
        .into_bytes();
        let request = self.request(
            HttpMethod::Post,
            "/Users/AuthenticateByName",
            body,
            MAX_LIST_BYTES,
        );
        let response = transport.send(&request)?;
        match response.status {
            200 => {}
            400 | 401 | 403 => return Err(RemoteError::Unauthorized),
            status => return Err(RemoteError::Status(status)),
        }
        let (token, user_id) = parse_login(&response.body)?;
        self.server.token = token;
        self.server.user_id = user_id;
        self.config_changed = true;
        Ok(())
    }

    /// A GET returning JSON, logging in first or again when needed.
    fn get_json(
        &mut self,
        transport: &mut dyn Transport,
        path_for: &dyn Fn(&str) -> String,
    ) -> Result<Value, RemoteError> {
        if !self.uses_api_key() && (self.server.token.is_empty() || self.server.user_id.is_empty())
        {
            self.login(transport)?;
        }
        let mut retried = false;
        loop {
            let path = path_for(&self.server.user_id);
            let request = self.request(HttpMethod::Get, &path, Vec::new(), MAX_LIST_BYTES);
            let response = transport.send(&request)?;
            match response.status {
                200 => {
                    return serde_json::from_slice(&response.body)
                        .map_err(|error| RemoteError::Parse(error.to_string()))
                }
                // A saved session the server forgot: log in once more.
                401 if !self.uses_api_key() && !retried => {
                    retried = true;
                    self.login(transport)?;
                }
                401 => return Err(RemoteError::Unauthorized),
                403 => return Err(RemoteError::Forbidden),
                404 => return Err(RemoteError::NotFound),
                status => return Err(RemoteError::Status(status)),
            }
        }
    }

    /// The book libraries.
    pub fn libraries(&mut self, transport: &mut dyn Transport) -> Result<RemotePage, RemoteError> {
        let api_key = self.uses_api_key();
        let value = self.get_json(transport, &|user_id: &str| {
            if api_key {
                "/Library/MediaFolders".to_string()
            } else {
                format!("/UserViews?userId={}", encode_component(user_id))
            }
        })?;
        Ok(parse_libraries(&value))
    }

    /// One page of a library or folder.
    pub fn folder(
        &mut self,
        transport: &mut dyn Transport,
        folder_id: &str,
        start: usize,
    ) -> Result<RemotePage, RemoteError> {
        self.folder_page(transport, folder_id, start, PAGE_SIZE)
    }

    fn folder_page(
        &mut self,
        transport: &mut dyn Transport,
        folder_id: &str,
        start: usize,
        limit: usize,
    ) -> Result<RemotePage, RemoteError> {
        let api_key = self.uses_api_key();
        let folder_id = folder_id.to_string();
        let value = self.get_json(transport, &|user_id: &str| {
            items_path(
                if api_key { None } else { Some(user_id) },
                &folder_id,
                start,
                limit,
            )
        })?;
        Ok(parse_items(&value, start))
    }

    /// Every MP3 track directly in a folder, for downloading it as one
    /// audiobook.
    pub fn folder_tracks(
        &mut self,
        transport: &mut dyn Transport,
        folder_id: &str,
    ) -> Result<Vec<RemoteEntry>, RemoteError> {
        let mut tracks = Vec::new();
        let mut start = Some(0);
        while let Some(at) = start {
            let page = self.folder_page(transport, folder_id, at, TRACKS_PAGE_SIZE)?;
            tracks.extend(
                page.entries
                    .into_iter()
                    .filter(|entry| entry.kind == EntryKind::Audio && entry.is_supported()),
            );
            if tracks.len() > MAX_TRACKS {
                return Err(RemoteError::TooLarge);
            }
            start = page.next_start;
        }
        Ok(tracks)
    }

    /// One page of the items under `library_id`, at any depth, whose name
    /// matches `query`.
    pub fn search(
        &mut self,
        transport: &mut dyn Transport,
        library_id: &str,
        query: &str,
        start: usize,
    ) -> Result<RemotePage, RemoteError> {
        let api_key = self.uses_api_key();
        let (library_id, query) = (library_id.to_string(), query.to_string());
        let value = self.get_json(transport, &|user_id: &str| {
            let mut path = format!(
                "/Items?parentId={}&recursive=true&searchTerm={}&includeItemTypes={SEARCH_TYPES}&startIndex={start}&limit={PAGE_SIZE}&sortBy=SortName&fields={LIST_FIELDS}&enableImageTypes=Primary&imageTypeLimit=1&enableUserData=false",
                encode_component(&library_id),
                encode_component(&query),
            );
            if !api_key {
                path.push_str(&format!("&userId={}", encode_component(user_id)));
            }
            path
        })?;
        Ok(parse_items(&value, start))
    }

    /// Everything the server says about one item.
    pub fn details(
        &mut self,
        transport: &mut dyn Transport,
        item_id: &str,
    ) -> Result<RemoteDetails, RemoteError> {
        let api_key = self.uses_api_key();
        let item_id = item_id.to_string();
        let value = self.get_json(transport, &|user_id: &str| {
            let mut path = format!(
                "/Items?ids={}&fields={LIST_FIELDS},Overview,Genres&enableImageTypes=Primary&imageTypeLimit=1&enableUserData=false",
                encode_component(&item_id)
            );
            if !api_key {
                path.push_str(&format!("&userId={}", encode_component(user_id)));
            }
            path
        })?;
        value["Items"]
            .get(0)
            .and_then(parse_details)
            .ok_or(RemoteError::NotFound)
    }

    /// The request for an item's cover, resized by the server to fill
    /// `width` x `height` and sent as JPEG. `tag` is the entry's
    /// [`RemoteEntry::cover`]: the server caches by it.
    #[must_use]
    pub fn cover_request(&self, item_id: &str, tag: &str, width: u16, height: u16) -> HttpRequest {
        let mut request = self.request(
            HttpMethod::Get,
            &format!(
                "/Items/{}/Images/Primary?fillWidth={width}&fillHeight={height}&quality=80&format=Jpg&tag={}",
                encode_component(item_id),
                encode_component(tag)
            ),
            Vec::new(),
            MAX_COVER_BYTES,
        );
        request.headers.retain(|(name, _)| *name != "Accept");
        request
    }

    /// The request that downloads an item's original file.
    #[must_use]
    pub fn download_request(&self, item_id: &str) -> HttpRequest {
        self.request(
            HttpMethod::Get,
            &format!("/Items/{}/Download", encode_component(item_id)),
            Vec::new(),
            0,
        )
    }

    /// Check the address and the credentials, logging in if needed: what
    /// the Wi-Fi page's "Test connection" does.
    pub fn check(&mut self, transport: &mut dyn Transport) -> Result<usize, RemoteError> {
        Ok(self.libraries(transport)?.entries.len())
    }
}

/// `Token="..."` and the other quoted values cannot hold a quote, a
/// backslash or a line break.
fn sanitize_header_value(value: &str) -> String {
    value
        .chars()
        .filter(|character| !matches!(character, '"' | '\\') && !character.is_control())
        .collect()
}

fn items_path(user_id: Option<&str>, folder_id: &str, start: usize, limit: usize) -> String {
    let mut path = format!(
        "/Items?parentId={}&startIndex={start}&limit={limit}&sortBy=IsFolder,SortName&sortOrder=Descending,Ascending&fields={LIST_FIELDS}&enableImageTypes=Primary&imageTypeLimit=1&enableUserData=false",
        encode_component(folder_id)
    );
    if let Some(user_id) = user_id {
        path.push_str(&format!("&userId={}", encode_component(user_id)));
    }
    path
}

/// `(AccessToken, User.Id)` from a login response.
pub fn parse_login(body: &[u8]) -> Result<(String, String), RemoteError> {
    let value: Value =
        serde_json::from_slice(body).map_err(|error| RemoteError::Parse(error.to_string()))?;
    let token = value["AccessToken"].as_str().unwrap_or_default();
    let user_id = value["User"]["Id"].as_str().unwrap_or_default();
    if token.is_empty() || user_id.is_empty() {
        return Err(RemoteError::Parse("login response without a token".into()));
    }
    Ok((token.to_string(), user_id.to_string()))
}

/// The libraries holding books: Jellyfin calls their type `books`, Emby
/// also has `audiobooks`.
#[must_use]
pub fn parse_libraries(value: &Value) -> RemotePage {
    let entries = value["Items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|item| {
            matches!(
                item["CollectionType"]
                    .as_str()
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("books" | "audiobooks")
            )
        })
        .filter_map(|item| {
            Some(RemoteEntry {
                id: item["Id"].as_str()?.to_string(),
                title: item["Name"].as_str().unwrap_or_default().to_string(),
                author: String::new(),
                kind: EntryKind::Folder,
                cover: primary_image_tag(item),
                ..RemoteEntry::default()
            })
        })
        .collect();
    RemotePage {
        entries,
        next_start: None,
    }
}

/// One page of `/Items`. Rows of other media (films, photos) are left out.
#[must_use]
pub fn parse_items(value: &Value, start: usize) -> RemotePage {
    let items = value["Items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let entries = items.iter().filter_map(parse_item).collect();
    let total = value["TotalRecordCount"]
        .as_u64()
        .map_or(start + items.len(), |total| total as usize);
    let end = start + items.len();
    RemotePage {
        entries,
        next_start: (!items.is_empty() && end < total).then_some(end),
    }
}

/// The names of the item's `People` of the given kinds, in order.
fn people(item: &Value, kinds: &[&str]) -> Vec<String> {
    item["People"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|person| {
            person["Type"]
                .as_str()
                .is_some_and(|kind| kinds.iter().any(|wanted| kind.eq_ignore_ascii_case(wanted)))
        })
        .filter_map(|person| person["Name"].as_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

/// Authors: `People` for books, the artists for audio files.
fn authors(item: &Value) -> Vec<String> {
    let mut names = people(item, &["Author", "Writer"]);
    if names.is_empty() {
        if let Some(artist) = item["AlbumArtist"].as_str().filter(|name| !name.is_empty()) {
            names.push(artist.to_string());
        } else {
            names.extend(
                item["Artists"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string),
            );
        }
    }
    names
}

/// The tag of the item's own cover, or empty.
fn primary_image_tag(item: &Value) -> String {
    item["ImageTags"]["Primary"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// "A, B" for one or two names, "A et al." past that: the list has one
/// line for them.
fn names_line(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one}, {two}"),
        [one, ..] => format!("{one} et al."),
    }
}

fn parse_item(item: &Value) -> Option<RemoteEntry> {
    let id = item["Id"].as_str()?.to_string();
    let title = item["Name"].as_str().unwrap_or_default().to_string();
    let item_type = item["Type"].as_str().unwrap_or_default();
    let kind = if item["IsFolder"].as_bool().unwrap_or(false) {
        EntryKind::Folder
    } else {
        match item_type {
            "Book" => EntryKind::Book,
            "AudioBook" | "Audio" => EntryKind::Audio,
            _ => return None,
        }
    };
    let author = names_line(&authors(item));
    let narrator = names_line(&people(item, &["Narrator"]));
    let size = item["MediaSources"]
        .get(0)
        .and_then(|source| source["Size"].as_u64())
        .filter(|size| *size > 0);
    let year = item["ProductionYear"]
        .as_u64()
        .and_then(|year| u32::try_from(year).ok())
        .filter(|year| *year > 0);
    let (file_name, format) = if kind == EntryKind::Folder {
        (String::new(), String::new())
    } else {
        let path = item["Path"].as_str().unwrap_or_default();
        let mut format = extension_of(path);
        if format.is_empty() {
            format = item["Container"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
        }
        let mut file_name = file_name_of(path).to_string();
        if file_name.is_empty() || extension_of(&file_name).is_empty() {
            file_name = format!("{title}.{format}");
        }
        (file_name, format)
    };
    Some(RemoteEntry {
        id,
        title,
        author,
        kind,
        file_name,
        format,
        size,
        cover: primary_image_tag(item),
        year,
        narrator,
    })
}

/// One item of `/Items?ids=` with its description and genres.
fn parse_details(item: &Value) -> Option<RemoteDetails> {
    let entry = parse_item(item)?;
    let ticks = item["RunTimeTicks"].as_u64().filter(|ticks| *ticks > 0);
    Some(RemoteDetails {
        overview: plain_text(item["Overview"].as_str().unwrap_or_default()),
        genres: item["Genres"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        authors: authors(item),
        narrators: people(item, &["Narrator"]),
        // A tick is 100 ns.
        runtime_seconds: ticks.map(|ticks| ticks / 10_000_000),
        entry,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_library::{
        config::ServerKind, tests::FakeTransport, url::ServerUrl, HttpResponse,
    };

    fn server() -> ServerConfig {
        let mut server = ServerConfig::new(
            ServerKind::Jellyfin,
            "Casa".into(),
            ServerUrl::parse("192.168.1.10:8096/jf").unwrap(),
        );
        server.user = "anna".into();
        server.password = "pa\"ss".into();
        server
    }

    const VIEWS: &str = r#"{"Items":[
        {"Name":"Film","Id":"m1","CollectionType":"movies","IsFolder":true},
        {"Name":"Libri","Id":"b1","CollectionType":"books","IsFolder":true},
        {"Name":"Audiolibri Emby","Id":"a1","CollectionType":"audiobooks","IsFolder":true}
    ],"TotalRecordCount":3}"#;

    const ITEMS: &str = r#"{"Items":[
        {"Name":"Calvino","Id":"f1","Type":"Folder","IsFolder":true},
        {"Name":"Il barone rampante","Id":"e1","Type":"Book","IsFolder":false,"Path":"/media/libri/Il barone rampante.epub","ProductionYear":1957,"ImageTags":{"Primary":"tag1"},"People":[{"Name":"Italo Calvino","Type":"Author"},{"Name":"Ann Translator","Type":"Translator"}],"MediaSources":[{"Size":483211}]},
        {"Name":"Manuale","Id":"p1","Type":"Book","IsFolder":false,"Path":"D:\\Libri\\Manuale.PDF"},
        {"Name":"Capitolo 1","Id":"t1","Type":"AudioBook","IsFolder":false,"Path":"/media/audio/Dune/01 - Capitolo 1.mp3","AlbumArtist":"Frank Herbert"},
        {"Name":"Dune","Id":"t2","Type":"AudioBook","IsFolder":false,"Path":"/media/audio/Dune.m4b","Artists":["F. Herbert"]},
        {"Name":"Trailer","Id":"v1","Type":"Video","IsFolder":false}
    ],"TotalRecordCount":46,"StartIndex":0}"#;

    #[test]
    fn only_book_libraries_are_listed() {
        let page = parse_libraries(&serde_json::from_str(VIEWS).unwrap());
        let names: Vec<_> = page
            .entries
            .iter()
            .map(|entry| entry.title.as_str())
            .collect();
        assert_eq!(names, ["Libri", "Audiolibri Emby"]);
        assert!(page
            .entries
            .iter()
            .all(|entry| entry.kind == EntryKind::Folder));
    }

    #[test]
    fn items_become_folders_books_and_audio_with_their_formats() {
        let page = parse_items(&serde_json::from_str(ITEMS).unwrap(), 0);
        assert_eq!(page.entries.len(), 5);
        assert_eq!(page.next_start, Some(6));
        let book = &page.entries[1];
        assert_eq!((book.kind, book.format.as_str()), (EntryKind::Book, "epub"));
        assert_eq!(book.file_name, "Il barone rampante.epub");
        assert!(book.is_supported());
        let pdf = &page.entries[2];
        assert_eq!(pdf.file_name, "Manuale.PDF");
        assert!(!pdf.is_supported());
        let track = &page.entries[3];
        assert_eq!(track.kind, EntryKind::Audio);
        assert_eq!(track.author, "Frank Herbert");
        assert!(track.is_supported());
        let m4b = &page.entries[4];
        assert_eq!(m4b.author, "F. Herbert");
        assert!(!m4b.is_supported());
        let last = parse_items(
            &serde_json::from_str(r#"{"Items":[],"TotalRecordCount":46}"#).unwrap(),
            46,
        );
        assert_eq!(last.next_start, None);
    }

    #[test]
    fn list_rows_carry_cover_year_size_and_people() {
        let page = parse_items(&serde_json::from_str(ITEMS).unwrap(), 0);
        let book = &page.entries[1];
        assert_eq!(book.author, "Italo Calvino");
        assert_eq!(book.cover, "tag1");
        assert_eq!(book.year, Some(1957));
        assert_eq!(book.size, Some(483_211));
        let folder = &page.entries[0];
        assert!(folder.cover.is_empty());
        assert_eq!(folder.size, None);
    }

    #[test]
    fn details_read_description_genres_and_people() {
        let item = serde_json::json!({
            "Name":"Dune","Id":"d1","Type":"AudioBook","IsFolder":false,"Path":"/a/Dune.mp3",
            "Overview":"<p>Il pianeta <b>Arrakis</b>.</p>","Genres":["Fantascienza"],
            "RunTimeTicks": 36_000_000_000_u64,
            "People":[{"Name":"Frank Herbert","Type":"Author"},{"Name":"Luca Voce","Type":"Narrator"}]
        });
        let details = parse_details(&item).unwrap();
        assert_eq!(details.overview, "Il pianeta Arrakis.");
        assert_eq!(details.genres, ["Fantascienza"]);
        assert_eq!(details.authors, ["Frank Herbert"]);
        assert_eq!(details.narrators, ["Luca Voce"]);
        assert_eq!(details.runtime_seconds, Some(3600));
        assert_eq!(details.entry.narrator, "Luca Voce");
        assert_eq!(
            names_line(&["a".into(), "b".into(), "c".into()]),
            "a et al."
        );
    }

    #[test]
    fn search_details_and_cover_requests() {
        let mut server = server();
        server.api_key = "KEY".into();
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(200, ITEMS),
            HttpResponse::json(
                200,
                r#"{"Items":[{"Name":"X","Id":"e 1","Type":"Book","IsFolder":false,"Path":"/x.epub"}]}"#,
            ),
            HttpResponse::json(200, r#"{"Items":[]}"#),
        ]);
        let mut session = JellyfinSession::new(&mut server, "id", "1");
        session.search(&mut transport, "b1", "il bar", 0).unwrap();
        let search = &transport.sent[0].url;
        assert!(search.contains("parentId=b1&recursive=true&searchTerm=il%20bar&"));
        assert!(search.contains("includeItemTypes=Book,AudioBook,Audio,Folder"));
        let details = session.details(&mut transport, "e 1").unwrap();
        assert_eq!(details.entry.title, "X");
        assert!(transport.sent[1].url.contains("/Items?ids=e%201&fields="));
        assert_eq!(
            session.details(&mut transport, "zz"),
            Err(RemoteError::NotFound)
        );
        let cover = session.cover_request("e1", "t/1", 208, 252);
        assert_eq!(
            cover.url,
            "http://192.168.1.10:8096/jf/Items/e1/Images/Primary?fillWidth=208&fillHeight=252&quality=80&format=Jpg&tag=t%2F1"
        );
        assert!(cover.header("Authorization").is_some());
    }

    #[test]
    fn logs_in_once_then_reuses_the_session() {
        let mut server = server();
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(200, r#"{"AccessToken":"tok","User":{"Id":"u9"}}"#),
            HttpResponse::json(200, VIEWS),
        ]);
        let mut session = JellyfinSession::new(&mut server, "aa:bb", "1.6.0");
        let page = session.libraries(&mut transport).unwrap();
        assert_eq!(page.entries.len(), 2);
        assert!(session.config_changed());
        let login = &transport.sent[0];
        assert_eq!(
            login.url,
            "http://192.168.1.10:8096/jf/Users/AuthenticateByName"
        );
        assert_eq!(login.method, HttpMethod::Post);
        let body: Value = serde_json::from_slice(&login.body).unwrap();
        assert_eq!(body["Pw"], "pa\"ss");
        assert!(!login.header("Authorization").unwrap().contains("Token="));
        let views = &transport.sent[1];
        assert_eq!(views.url, "http://192.168.1.10:8096/jf/UserViews?userId=u9");
        assert!(views
            .header("Authorization")
            .unwrap()
            .ends_with("Token=\"tok\""));
        assert_eq!(server.token, "tok");
        assert_eq!(server.user_id, "u9");
    }

    #[test]
    fn an_expired_session_logs_in_again_once() {
        let mut server = server();
        server.token = "old".into();
        server.user_id = "u9".into();
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(401, ""),
            HttpResponse::json(200, r#"{"AccessToken":"new","User":{"Id":"u9"}}"#),
            HttpResponse::json(200, ITEMS),
        ]);
        let mut session = JellyfinSession::new(&mut server, "id", "1");
        let page = session.folder(&mut transport, "b1", 0).unwrap();
        assert_eq!(page.entries.len(), 5);
        assert!(transport.sent[2]
            .url
            .contains("parentId=b1&startIndex=0&limit=40"));
        assert!(transport.sent[2].url.ends_with("&userId=u9"));
        assert_eq!(server.token, "new");
    }

    #[test]
    fn wrong_password_is_reported_as_such() {
        let mut server = server();
        let mut transport = FakeTransport::new(vec![HttpResponse::json(401, "")]);
        let mut session = JellyfinSession::new(&mut server, "id", "1");
        assert_eq!(
            session.libraries(&mut transport),
            Err(RemoteError::Unauthorized)
        );
        assert_eq!(transport.sent.len(), 1);
    }

    #[test]
    fn api_keys_skip_the_login_and_the_user() {
        let mut server = server();
        server.api_key = "KEY".into();
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(200, VIEWS),
            HttpResponse::json(200, ITEMS),
        ]);
        let mut session = JellyfinSession::new(&mut server, "id", "1");
        session.libraries(&mut transport).unwrap();
        session.folder(&mut transport, "b1", 40).unwrap();
        assert!(!session.config_changed());
        assert!(transport.sent[0].url.ends_with("/Library/MediaFolders"));
        assert!(transport.sent[0]
            .header("Authorization")
            .unwrap()
            .contains("Token=\"KEY\""));
        assert!(!transport.sent[1].url.contains("userId"));
        let download = session.download_request("e 1");
        assert_eq!(
            download.url,
            "http://192.168.1.10:8096/jf/Items/e%201/Download"
        );
    }

    #[test]
    fn folder_tracks_collects_every_page_of_mp3s() {
        let mut server = server();
        server.api_key = "KEY".into();
        let first = r#"{"Items":[
            {"Name":"1","Id":"t1","Type":"Audio","IsFolder":false,"Path":"/a/01.mp3"},
            {"Name":"cover","Id":"c1","Type":"Photo","IsFolder":false,"Path":"/a/cover.jpg"}
        ],"TotalRecordCount":3}"#;
        let second = r#"{"Items":[
            {"Name":"2","Id":"t2","Type":"Audio","IsFolder":false,"Path":"/a/02.mp3"}
        ],"TotalRecordCount":3}"#;
        let mut transport = FakeTransport::new(vec![
            HttpResponse::json(200, first),
            HttpResponse::json(200, second),
        ]);
        let mut session = JellyfinSession::new(&mut server, "id", "1");
        let tracks = session.folder_tracks(&mut transport, "f1").unwrap();
        let names: Vec<_> = tracks
            .iter()
            .map(|track| track.file_name.as_str())
            .collect();
        assert_eq!(names, ["01.mp3", "02.mp3"]);
        assert!(transport.sent[1].url.contains("startIndex=2&limit=200"));
    }
}
