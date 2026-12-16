//! The servers the reader can download books from, in
//! `System/SERVERS.TXT`.
//!
//! Same small `key=value` format as `WIFI.TXT`, numbered per server
//! (`kind1=`, `name1=`, `url1=`, ...). The file is written by the Wi-Fi
//! page, where the phone has a keyboard, and holds secrets: API keys,
//! passwords and the session token a login returns. They never reach a log
//! line ([`ServerConfig`]'s `Debug` hides them) nor the Wi-Fi page, which
//! only learns whether each one is set.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::Path,
};

use anyhow::{bail, Context, Result};

use super::url::ServerUrl;

/// Where the servers are saved.
pub const SERVERS_CONFIG_PATH: &str = "/sdcard/System/SERVERS.TXT";
/// Upper bound on saved servers: one screen of rows.
pub const MAX_SERVERS: usize = 6;
/// Longest server name, in characters.
pub const MAX_SERVER_NAME_CHARS: usize = 32;
/// Longest secret or user name accepted, in bytes.
const MAX_SECRET_BYTES: usize = 512;

/// The kind of server, which decides how the reader talks to it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerKind {
    /// Jellyfin or Emby: same API.
    Jellyfin,
    /// A NAS or cloud folder over WebDAV.
    WebDav,
    /// Plex: audiobooks in a music library.
    Plex,
    Audiobookshelf,
    Opds,
}

impl ServerKind {
    /// Every kind the firmware can talk to today, in the Wi-Fi page's order.
    pub const SUPPORTED: [Self; 1] = [Self::Jellyfin];

    /// The value saved in the file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Jellyfin => "jellyfin",
            Self::WebDav => "webdav",
            Self::Plex => "plex",
            Self::Audiobookshelf => "audiobookshelf",
            Self::Opds => "opds",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        [
            Self::Jellyfin,
            Self::WebDav,
            Self::Plex,
            Self::Audiobookshelf,
            Self::Opds,
        ]
        .into_iter()
        .find(|kind| kind.key().eq_ignore_ascii_case(key.trim()))
    }

    /// The name shown on the device and in the Wi-Fi page.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Jellyfin => "Jellyfin / Emby",
            Self::WebDav => "WebDAV",
            Self::Plex => "Plex",
            Self::Audiobookshelf => "Audiobookshelf",
            Self::Opds => "OPDS",
        }
    }

    #[must_use]
    pub fn is_supported(self) -> bool {
        Self::SUPPORTED.contains(&self)
    }
}

/// One saved server.
#[derive(Clone, Eq, PartialEq)]
pub struct ServerConfig {
    pub kind: ServerKind,
    /// The name the user gave it; also its key in the file.
    pub name: String,
    pub url: ServerUrl,
    /// An API key: used instead of user and password when set.
    pub api_key: String,
    pub user: String,
    pub password: String,
    /// The session a login returned, kept so the reader does not log in at
    /// every connection.
    pub token: String,
    /// The account the session belongs to (Jellyfin's user id).
    pub user_id: String,
    /// SHA-256 of the certificate the user chose to trust, in hex; empty
    /// when the server has a certificate any browser accepts, or none.
    pub cert: String,
}

impl core::fmt::Debug for ServerConfig {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let hidden = |value: &str| if value.is_empty() { "" } else { "<redacted>" };
        formatter
            .debug_struct("ServerConfig")
            .field("kind", &self.kind)
            .field("name", &self.name)
            .field("url", &self.url.display())
            .field("api_key", &hidden(&self.api_key))
            .field("user", &self.user)
            .field("password", &hidden(&self.password))
            .field("token", &hidden(&self.token))
            .field("user_id", &self.user_id)
            .field("cert", &self.cert)
            .finish()
    }
}

impl ServerConfig {
    /// A server with only the fields the user types; the rest empty.
    #[must_use]
    pub fn new(kind: ServerKind, name: String, url: ServerUrl) -> Self {
        Self {
            kind,
            name,
            url,
            api_key: String::new(),
            user: String::new(),
            password: String::new(),
            token: String::new(),
            user_id: String::new(),
            cert: String::new(),
        }
    }

    /// Whether the reader has a way to authenticate.
    #[must_use]
    pub fn has_credentials(&self) -> bool {
        !self.api_key.is_empty() || !self.user.is_empty()
    }

    /// The pinned certificate fingerprint, if any.
    #[must_use]
    pub fn pinned_certificate(&self) -> Option<[u8; 32]> {
        crate::sha256::from_hex(&self.cert)
    }

    fn validate(&self) -> Result<()> {
        let name_chars = self.name.chars().count();
        if name_chars == 0 || name_chars > MAX_SERVER_NAME_CHARS {
            bail!("server name must be 1 to {MAX_SERVER_NAME_CHARS} characters");
        }
        for (field, value) in [
            ("name", &self.name),
            ("api key", &self.api_key),
            ("user", &self.user),
            ("password", &self.password),
            ("token", &self.token),
            ("user id", &self.user_id),
        ] {
            if value.len() > MAX_SECRET_BYTES {
                bail!("{field} too long");
            }
            if value.chars().any(char::is_control) {
                bail!("{field} cannot contain line breaks or control characters");
            }
            if value != value.trim() {
                bail!("{field} cannot start or end with spaces");
            }
        }
        if !self.cert.is_empty() && self.pinned_certificate().is_none() {
            bail!("certificate fingerprint must be 64 hex digits");
        }
        Ok(())
    }
}

/// What the Wi-Fi page may know about a server: no secret, only whether
/// each one is set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServerSummary {
    pub kind: ServerKind,
    pub name: String,
    pub url: String,
    pub user: String,
    pub has_api_key: bool,
    pub has_password: bool,
    pub trusted_certificate: String,
}

/// Every saved server, in the order the user added them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ServersConfig {
    pub servers: Vec<ServerConfig>,
}

impl ServersConfig {
    /// The saved servers, or none when the file does not exist yet.
    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        match fs::read_to_string(path) {
            Ok(contents) => Self::parse(&contents)
                .with_context(|| format!("invalid server list in {}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("unable to read {}", path.display())),
        }
    }

    /// Parse the file. A numbered block without `kind` or `url` is an
    /// error; a kind this firmware does not know (saved by a newer one) is
    /// skipped, so going back one version does not lose the other servers.
    pub fn parse(contents: &str) -> Result<Self> {
        let mut values = BTreeMap::<String, String>::new();
        for (line_number, raw_line) in contents.lines().enumerate() {
            let line = raw_line.trim_end_matches('\r');
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| anyhow::anyhow!("line {} must use key=value", line_number + 1))?;
            let key = key.trim().to_ascii_lowercase();
            if values.insert(key.clone(), value.trim().into()).is_some() {
                bail!("line {} repeats key {key:?}", line_number + 1);
            }
        }
        let mut servers = Vec::new();
        for index in 1..=MAX_SERVERS {
            let field = |name: &str| values.get(&format!("{name}{index}")).cloned();
            let Some(kind_key) = field("kind") else {
                continue;
            };
            let Some(kind) = ServerKind::from_key(&kind_key) else {
                continue;
            };
            let url_text = field("url").with_context(|| format!("server {index} has no url"))?;
            let url = ServerUrl::parse(&url_text)
                .map_err(|error| anyhow::anyhow!("server {index}: {error}"))?;
            let name = field("name").unwrap_or_else(|| url.host.clone());
            let mut server = ServerConfig::new(kind, name, url);
            server.api_key = field("apikey").unwrap_or_default();
            server.user = field("user").unwrap_or_default();
            server.password = field("password").unwrap_or_default();
            server.token = field("token").unwrap_or_default();
            server.user_id = field("userid").unwrap_or_default();
            server.cert = field("cert").unwrap_or_default().to_ascii_lowercase();
            servers.push(server);
        }
        let config = Self { servers };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        if self.servers.len() > MAX_SERVERS {
            bail!("at most {MAX_SERVERS} servers are supported");
        }
        let mut seen = std::collections::BTreeSet::new();
        for server in &self.servers {
            server.validate()?;
            if !seen.insert(server.name.to_lowercase()) {
                bail!("two servers are called {:?}", server.name);
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn find(&self, name: &str) -> Option<&ServerConfig> {
        self.servers
            .iter()
            .find(|server| server.name.eq_ignore_ascii_case(name))
    }

    pub fn find_mut(&mut self, name: &str) -> Option<&mut ServerConfig> {
        self.servers
            .iter_mut()
            .find(|server| server.name.eq_ignore_ascii_case(name))
    }

    /// Add a server, or replace the one saved as `previous_name` (the
    /// page's "edit"). A secret left empty in `server` keeps the saved one,
    /// because the page never shows secrets back and cannot send them again;
    /// a changed address or account drops the saved session and the trusted
    /// certificate, which belonged to the old one.
    pub fn upsert(&mut self, previous_name: Option<&str>, mut server: ServerConfig) -> Result<()> {
        let existing_index = previous_name.and_then(|name| {
            self.servers
                .iter()
                .position(|saved| saved.name.eq_ignore_ascii_case(name))
        });
        if let Some(index) = existing_index {
            let saved = &self.servers[index];
            let same_place = saved.url == server.url && saved.kind == server.kind;
            let same_account = same_place && saved.user == server.user;
            if server.api_key.is_empty() && same_place {
                server.api_key.clone_from(&saved.api_key);
            }
            if server.password.is_empty() && same_account {
                server.password.clone_from(&saved.password);
            }
            if same_account && server.api_key == saved.api_key && server.password == saved.password
            {
                server.token.clone_from(&saved.token);
                server.user_id.clone_from(&saved.user_id);
            }
            if server.cert.is_empty() && same_place {
                server.cert.clone_from(&saved.cert);
            }
        }
        let mut updated = self.clone();
        match existing_index {
            Some(index) => updated.servers[index] = server,
            None => {
                if updated.servers.len() >= MAX_SERVERS {
                    bail!("at most {MAX_SERVERS} servers are supported");
                }
                updated.servers.push(server);
            }
        }
        updated.validate()?;
        *self = updated;
        Ok(())
    }

    /// Forget a server. `false` when there was none by that name.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.servers.len();
        self.servers
            .retain(|server| !server.name.eq_ignore_ascii_case(name));
        self.servers.len() != before
    }

    /// What the Wi-Fi page may show.
    #[must_use]
    pub fn summaries(&self) -> Vec<ServerSummary> {
        self.servers
            .iter()
            .map(|server| ServerSummary {
                kind: server.kind,
                name: server.name.clone(),
                url: server.url.display(),
                user: server.user.clone(),
                has_api_key: !server.api_key.is_empty(),
                has_password: !server.password.is_empty(),
                trusted_certificate: server.cert.clone(),
            })
            .collect()
    }

    /// The file contents [`Self::parse`] reads back.
    #[must_use]
    pub fn serialized(&self) -> String {
        let mut contents = String::from(
            "# Servers for Upload > From a server. Written by the Wi-Fi page:\n# contains passwords, keep this file private.\n",
        );
        for (index, server) in self.servers.iter().enumerate() {
            let number = index + 1;
            let mut line = |key: &str, value: &str| {
                if !value.is_empty() {
                    contents.push_str(&format!("{key}{number}={value}\n"));
                }
            };
            line("kind", server.kind.key());
            line("name", &server.name);
            line("url", &server.url.display());
            line("apikey", &server.api_key);
            line("user", &server.user);
            line("password", &server.password);
            line("token", &server.token);
            line("userid", &server.user_id);
            line("cert", &server.cert);
        }
        contents
    }

    /// Replace the file at `path` without ever leaving it half written.
    pub fn save_to_path(&self, path: impl AsRef<Path>) -> Result<()> {
        write_replacing(path.as_ref(), self.serialized().as_bytes())
    }
}

/// Write `contents` to `path` through a temporary file and a backup, the
/// way `NetworkConfig::save_to_path` does: FAT's rename does not replace an
/// existing file, and a power cut must leave either the old file or the
/// new one.
fn write_replacing(path: &Path, contents: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .context("configuration path has no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .context("configuration path has no file name")?;
    let temp_path = parent.join(format!("{stem}.TMP"));
    let backup_path = parent.join(format!("{stem}.BAK"));
    let _ = fs::remove_file(&temp_path);
    let _ = fs::remove_file(&backup_path);
    {
        let mut file =
            File::create(&temp_path).with_context(|| format!("create {}", temp_path.display()))?;
        file.write_all(contents)
            .with_context(|| format!("write {}", temp_path.display()))?;
        file.sync_all()
            .with_context(|| format!("sync {}", temp_path.display()))?;
    }
    if path.exists() {
        fs::rename(path, &backup_path).with_context(|| format!("back up {}", path.display()))?;
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        if backup_path.exists() {
            let _ = fs::rename(&backup_path, path);
        }
        return Err(error).with_context(|| format!("replace {}", path.display()));
    }
    let _ = fs::remove_file(&backup_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jellyfin(name: &str) -> ServerConfig {
        let mut server = ServerConfig::new(
            ServerKind::Jellyfin,
            name.into(),
            ServerUrl::parse("192.168.1.10:8096").unwrap(),
        );
        server.user = "anna".into();
        server.password = "segreta =1".into();
        server
    }

    #[test]
    fn saved_servers_read_back_unchanged() {
        let mut config = ServersConfig::default();
        let mut first = jellyfin("Casa");
        first.token = "abc123".into();
        first.user_id = "u1".into();
        config.upsert(None, first).unwrap();
        let mut second = ServerConfig::new(
            ServerKind::Jellyfin,
            "Fuori".into(),
            ServerUrl::parse("https://media.example.org/jf").unwrap(),
        );
        second.api_key = "k".repeat(32);
        second.cert = "ab".repeat(32);
        config.upsert(None, second).unwrap();
        let parsed = ServersConfig::parse(&config.serialized()).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn secrets_never_reach_debug_output() {
        let mut server = jellyfin("Casa");
        server.api_key = "TOPSECRETKEY".into();
        server.token = "TOPSECRETTOKEN".into();
        let printed = format!("{server:?}");
        assert!(!printed.contains("TOPSECRET"));
        assert!(!printed.contains("segreta"));
        assert!(printed.contains("anna"));
    }

    #[test]
    fn unknown_kinds_are_skipped_and_broken_blocks_refused() {
        let parsed =
            ServersConfig::parse("kind1=futuro\nurl1=nas\nkind2=jellyfin\nurl2=nas:8096\n")
                .unwrap();
        assert_eq!(parsed.servers.len(), 1);
        assert_eq!(parsed.servers[0].name, "nas");
        assert!(ServersConfig::parse("kind1=jellyfin\n").is_err());
        assert!(ServersConfig::parse("kind1=jellyfin\nurl1=http://example.org\n").is_err());
        assert!(ServersConfig::parse("kind1=jellyfin\nurl1=nas\nkind1=jellyfin\n").is_err());
    }

    #[test]
    fn editing_keeps_secrets_the_page_cannot_send_back() {
        let mut config = ServersConfig::default();
        let mut saved = jellyfin("Casa");
        saved.token = "session".into();
        saved.user_id = "u1".into();
        saved.cert = "cd".repeat(32);
        config.upsert(None, saved).unwrap();

        // Renamed only: password, session and certificate stay.
        let mut renamed = jellyfin("Salotto");
        renamed.password.clear();
        config.upsert(Some("Casa"), renamed).unwrap();
        let server = config.find("salotto").unwrap();
        assert_eq!(server.password, "segreta =1");
        assert_eq!(server.token, "session");
        assert_eq!(server.cert, "cd".repeat(32));

        // Another account: the old password and session do not carry over.
        let mut other = jellyfin("Salotto");
        other.user = "marco".into();
        other.password.clear();
        config.upsert(Some("Salotto"), other).unwrap();
        let server = config.find("Salotto").unwrap();
        assert!(server.password.is_empty());
        assert!(server.token.is_empty());
        assert_eq!(server.cert, "cd".repeat(32));

        // Another address: the trusted certificate goes too.
        let mut moved = jellyfin("Salotto");
        moved.url = ServerUrl::parse("192.168.1.11:8096").unwrap();
        config.upsert(Some("Salotto"), moved).unwrap();
        assert!(config.find("Salotto").unwrap().cert.is_empty());
    }

    #[test]
    fn names_are_unique_and_the_list_is_bounded() {
        let mut config = ServersConfig::default();
        config.upsert(None, jellyfin("Casa")).unwrap();
        assert!(config.upsert(None, jellyfin("CASA")).is_err());
        for index in 1..MAX_SERVERS {
            config.upsert(None, jellyfin(&format!("S{index}"))).unwrap();
        }
        assert!(config.upsert(None, jellyfin("Troppi")).is_err());
        assert!(config.remove("s1"));
        assert!(!config.remove("s1"));
    }

    #[test]
    fn values_with_line_breaks_are_refused() {
        let mut config = ServersConfig::default();
        let mut server = jellyfin("Casa");
        server.password = "a\nkind2=jellyfin".into();
        assert!(config.upsert(None, server).is_err());
        assert!(config.servers.is_empty());
    }
}
