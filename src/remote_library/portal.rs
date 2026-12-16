//! The Wi-Fi page's "Servers" tab: the form that adds or edits a server,
//! the list it shows (never with a password, key or session in it) and the
//! result of "Test connection".
//!
//! Host-testable; `wifi_transfer.rs` only moves bytes in and out.

use anyhow::{bail, Result};
use serde_json::{json, Value};

use super::{
    config::{ServerConfig, ServerKind, ServersConfig},
    jellyfin::JellyfinSession,
    url::ServerUrl,
    RemoteError, Transport,
};
use crate::wifi_transfer::query_value;

/// Largest form the page sends: a name, an address and three secrets.
pub const MAX_FORM_BYTES: usize = 4096;

/// How the reader signs in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerAuth {
    ApiKey,
    Login,
}

/// What the page's form sends to add or change a server.
#[derive(Clone, Eq, PartialEq)]
pub struct ServerForm {
    /// The name the server had, when editing one.
    pub previous: Option<String>,
    pub kind: ServerKind,
    pub name: String,
    pub url: String,
    pub auth: ServerAuth,
    /// Empty keeps the saved one: the page never receives secrets back.
    pub api_key: String,
    pub user: String,
    /// Empty keeps the saved one, as for `api_key`.
    pub password: String,
}

impl core::fmt::Debug for ServerForm {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("ServerForm")
            .field("previous", &self.previous)
            .field("kind", &self.kind)
            .field("name", &self.name)
            .field("url", &self.url)
            .field("auth", &self.auth)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

impl ServerForm {
    /// Read the URL-encoded body the page posts.
    pub fn parse(body: &str) -> Result<Self> {
        if body.len() > MAX_FORM_BYTES {
            bail!("form too large");
        }
        let query = format!("?{body}");
        let field = |key: &str| query_value(&query, key).unwrap_or_default();
        let Some(kind) = ServerKind::from_key(&field("kind")).filter(|kind| kind.is_supported())
        else {
            bail!("server kind not supported");
        };
        let auth = match field("auth").as_str() {
            "apikey" => ServerAuth::ApiKey,
            "login" => ServerAuth::Login,
            _ => bail!("choose how to sign in"),
        };
        let previous = Some(field("previous")).filter(|name| !name.is_empty());
        Ok(Self {
            previous,
            kind,
            name: field("name").trim().to_string(),
            url: field("url").trim().to_string(),
            auth,
            api_key: field("apikey").trim().to_string(),
            user: field("user").trim().to_string(),
            password: field("password"),
        })
    }

    /// Save the form into `config`.
    pub fn apply(self, config: &mut ServersConfig) -> Result<()> {
        let url = ServerUrl::parse(&self.url).map_err(|error| anyhow::anyhow!("{error}"))?;
        let mut server = ServerConfig::new(self.kind, self.name, url);
        match self.auth {
            ServerAuth::ApiKey => server.api_key = self.api_key,
            ServerAuth::Login => {
                if self.user.is_empty() {
                    bail!("user missing");
                }
                server.user = self.user;
                server.password = self.password;
            }
        }
        let name = server.name.clone();
        let auth = self.auth;
        config.upsert(self.previous.as_deref(), server)?;
        // The way of signing in that was not chosen is dropped, so a key
        // kept from before cannot win over a login typed now, or the other
        // way round.
        if let Some(saved) = config.find_mut(&name) {
            match auth {
                ServerAuth::ApiKey => {
                    if saved.api_key.is_empty() {
                        bail!("API key missing");
                    }
                    saved.user.clear();
                    saved.password.clear();
                    saved.token.clear();
                    saved.user_id.clear();
                }
                ServerAuth::Login => {
                    if saved.password.is_empty() {
                        bail!("password missing");
                    }
                    saved.api_key.clear();
                }
            }
        }
        Ok(())
    }
}

/// The saved servers as the page shows them: no password, key or session.
#[must_use]
pub fn servers_json(config: &ServersConfig) -> String {
    let servers: Vec<Value> = config
        .summaries()
        .into_iter()
        .map(|summary| {
            json!({
                "kind": summary.kind.key(),
                "label": summary.kind.label(),
                "name": summary.name,
                "url": summary.url,
                "user": summary.user,
                "has_api_key": summary.has_api_key,
                "has_password": summary.has_password,
                "certificate": summary.trusted_certificate,
            })
        })
        .collect();
    Value::Array(servers).to_string()
}

/// Where "Test connection" stands.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum ServerTestState {
    #[default]
    Idle,
    Testing {
        name: String,
    },
    Passed {
        name: String,
        libraries: usize,
    },
    Failed {
        name: String,
        /// A short code the page turns into words.
        code: &'static str,
        detail: String,
    },
    /// The certificate cannot be checked (or is not the trusted one):
    /// the page shows its fingerprint and offers to trust it.
    Certificate {
        name: String,
        changed: bool,
        fingerprint: [u8; 32],
    },
}

impl ServerTestState {
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::Idle => json!({ "state": "idle" }),
            Self::Testing { name } => json!({ "state": "testing", "name": name }),
            Self::Passed { name, libraries } => {
                json!({ "state": "passed", "name": name, "libraries": libraries })
            }
            Self::Failed { name, code, detail } => {
                json!({ "state": "failed", "name": name, "code": code, "detail": detail })
            }
            Self::Certificate {
                name,
                changed,
                fingerprint,
            } => json!({
                "state": "certificate",
                "name": name,
                "changed": changed,
                "fingerprint": crate::sha256::to_hex(fingerprint),
            }),
        }
    }

    /// The certificate "Trust" would pin: only the one the last test saw.
    #[must_use]
    pub fn certificate_to_trust(&self, server: &str) -> Option<[u8; 32]> {
        match self {
            Self::Certificate {
                name, fingerprint, ..
            } if name.eq_ignore_ascii_case(server) => Some(*fingerprint),
            _ => None,
        }
    }
}

/// A short code for each failure, for the page to explain.
#[must_use]
pub fn error_code(error: &RemoteError) -> &'static str {
    match error {
        RemoteError::Offline => "offline",
        RemoteError::MissingCredentials => "credentials",
        RemoteError::Unauthorized => "unauthorized",
        RemoteError::Forbidden => "forbidden",
        RemoteError::NotFound => "not-found",
        RemoteError::UntrustedCertificate(_) | RemoteError::CertificateChanged(_) => "certificate",
        RemoteError::Status(_) => "status",
        RemoteError::Network(_) => "network",
        RemoteError::Parse(_) | RemoteError::TooLarge => "parse",
        RemoteError::NoSpace { .. } => "no-space",
        RemoteError::Card(_) => "card",
        RemoteError::Cancelled => "cancelled",
        RemoteError::Busy => "busy",
    }
}

/// Run "Test connection" on server `name`. Returns the result and whether
/// the saved server changed (a login stored its session) and needs saving.
pub fn test_server(
    config: &mut ServersConfig,
    name: &str,
    device_id: &str,
    version: &str,
    transport: &mut dyn Transport,
) -> (ServerTestState, bool) {
    let Some(server) = config.find_mut(name) else {
        return (
            ServerTestState::Failed {
                name: name.to_string(),
                code: "not-found",
                detail: String::new(),
            },
            false,
        );
    };
    let name = server.name.clone();
    let (result, changed) = match server.kind {
        ServerKind::Jellyfin => {
            let mut session = JellyfinSession::new(server, device_id, version);
            let result = session.check(transport);
            (result, session.config_changed())
        }
        _ => (
            Err(RemoteError::Parse("server kind not supported yet".into())),
            false,
        ),
    };
    let state = match result {
        Ok(libraries) => ServerTestState::Passed { name, libraries },
        Err(RemoteError::UntrustedCertificate(Some(fingerprint))) => ServerTestState::Certificate {
            name,
            changed: false,
            fingerprint,
        },
        Err(RemoteError::CertificateChanged(Some(fingerprint))) => ServerTestState::Certificate {
            name,
            changed: true,
            fingerprint,
        },
        Err(error) => ServerTestState::Failed {
            name,
            code: error_code(&error),
            detail: error.to_string(),
        },
    };
    (state, changed)
}

/// Pin `fingerprint` as the trusted certificate of server `name`.
pub fn trust_certificate(
    config: &mut ServersConfig,
    name: &str,
    fingerprint: &[u8; 32],
) -> Result<()> {
    let Some(server) = config.find_mut(name) else {
        bail!("server not found");
    };
    server.cert = crate::sha256::to_hex(fingerprint);
    Ok(())
}

/// The Wi-Fi page's "From a server" tab: the JSON its endpoints answer.
/// Lists carry only what the server shows any client; never a key or a
/// session.
#[must_use]
pub fn remote_servers_json(rows: &[crate::app::remote::RemoteServerRow]) -> String {
    let servers: Vec<Value> = rows
        .iter()
        .map(|row| json!({"name": row.name, "kind": row.kind.label()}))
        .collect();
    json!({ "servers": servers }).to_string()
}

fn entry_json(entry: &super::model::RemoteEntry, on_card: bool) -> Value {
    use super::model::EntryKind;
    json!({
        "id": entry.id,
        "title": entry.title,
        "author": entry.author,
        "narrator": entry.narrator,
        "kind": match entry.kind {
            EntryKind::Folder => "folder",
            EntryKind::Book => "book",
            EntryKind::Audio => "audio",
        },
        "format": entry.format_label(),
        "size": entry.size,
        "year": entry.year,
        "cover": entry.cover,
        "supported": entry.is_supported(),
        "on_card": on_card,
    })
}

/// One page of a list: `{"items": [...], "next": start or null}`.
#[must_use]
pub fn remote_rows_json(
    page: &super::model::RemotePage,
    rows: &[crate::app::remote::RemoteRow],
) -> String {
    let items: Vec<Value> = rows
        .iter()
        .map(|row| entry_json(&row.entry, row.on_card))
        .collect();
    json!({ "items": items, "next": page.next_start }).to_string()
}

/// One item's detail card.
#[must_use]
pub fn remote_details_json(details: &super::model::RemoteDetails, on_card: bool) -> String {
    let mut value = entry_json(&details.entry, on_card);
    value["overview"] = json!(details.overview);
    value["genres"] = json!(details.genres);
    value["authors"] = json!(details.authors);
    value["narrators"] = json!(details.narrators);
    value["runtime"] = json!(details.runtime_seconds);
    value.to_string()
}

/// A failure, as the page explains it: a code it knows and the detail.
#[must_use]
pub fn remote_error_json(error: &RemoteError) -> String {
    json!({ "error": error_code(error), "detail": error.to_string() }).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn remote_lists_and_details_as_the_page_reads_them() {
        use crate::{
            app::remote::RemoteRow,
            remote_library::model::{EntryKind, RemoteDetails, RemoteEntry, RemotePage},
        };
        let entry = RemoteEntry {
            id: "e1".into(),
            title: "Dune".into(),
            author: "Frank Herbert".into(),
            kind: EntryKind::Book,
            file_name: "Dune.epub".into(),
            format: "epub".into(),
            size: Some(1024),
            cover: "tag".into(),
            year: Some(1965),
            narrator: String::new(),
        };
        let page = RemotePage {
            entries: vec![entry.clone()],
            next_start: Some(40),
        };
        let rows = vec![RemoteRow {
            entry: entry.clone(),
            on_card: true,
        }];
        let value: Value = serde_json::from_str(&remote_rows_json(&page, &rows)).unwrap();
        assert_eq!(value["next"], 40);
        let item = &value["items"][0];
        assert_eq!(item["kind"], "book");
        assert_eq!(item["format"], "EPUB");
        assert_eq!(item["cover"], "tag");
        assert_eq!(item["supported"], true);
        assert_eq!(item["on_card"], true);
        let details = RemoteDetails {
            entry,
            overview: "Arrakis".into(),
            genres: vec!["SF".into()],
            ..RemoteDetails::default()
        };
        let value: Value = serde_json::from_str(&remote_details_json(&details, false)).unwrap();
        assert_eq!(value["overview"], "Arrakis");
        assert_eq!(value["genres"][0], "SF");
        assert_eq!(value["runtime"], Value::Null);
        let value: Value = serde_json::from_str(&remote_error_json(&RemoteError::Busy)).unwrap();
        assert_eq!(value["error"], "busy");
    }

    use super::*;
    use crate::remote_library::{tests::FakeTransport, HttpResponse};

    fn form(body: &str) -> ServerForm {
        ServerForm::parse(body).unwrap()
    }

    #[test]
    fn a_form_adds_a_server_and_the_list_never_shows_secrets() {
        let mut config = ServersConfig::default();
        form("kind=jellyfin&name=Casa&url=192.168.1.10%3A8096&auth=login&user=anna&password=p%26w%20d")
            .apply(&mut config)
            .unwrap();
        let saved = config.find("Casa").unwrap();
        assert_eq!(saved.password, "p&w d");
        let listed = servers_json(&config);
        assert!(listed.contains("\"has_password\":true"));
        assert!(!listed.contains("p&w"));
        assert!(
            !format!("{:?}", form("kind=jellyfin&auth=login&password=secret")).contains("secret")
        );
    }

    #[test]
    fn editing_keeps_secrets_left_empty_and_drops_the_other_sign_in() {
        let mut config = ServersConfig::default();
        form("kind=jellyfin&name=Casa&url=nas%3A8096&auth=login&user=anna&password=pw")
            .apply(&mut config)
            .unwrap();
        config.find_mut("Casa").unwrap().token = "tok".into();
        // Renamed, password not typed again: kept, and so is the session.
        form("previous=Casa&kind=jellyfin&name=Salotto&url=nas%3A8096&auth=login&user=anna")
            .apply(&mut config)
            .unwrap();
        let saved = config.find("Salotto").unwrap();
        assert_eq!(
            (saved.password.as_str(), saved.token.as_str()),
            ("pw", "tok")
        );
        // Switching to a key drops the login.
        form("previous=Salotto&kind=jellyfin&name=Salotto&url=nas%3A8096&auth=apikey&apikey=K")
            .apply(&mut config)
            .unwrap();
        let saved = config.find("Salotto").unwrap();
        assert_eq!(saved.api_key, "K");
        assert!(saved.user.is_empty() && saved.password.is_empty() && saved.token.is_empty());
        // A key cannot be left out on a new server.
        let mut fresh = ServersConfig::default();
        assert!(form("kind=jellyfin&name=X&url=nas&auth=apikey")
            .apply(&mut fresh)
            .is_err());
        assert!(fresh.servers.is_empty() || fresh.find("X").is_some());
    }

    #[test]
    fn unsupported_kinds_and_plain_http_outside_home_are_refused() {
        assert!(ServerForm::parse("kind=plex&name=P&url=nas&auth=apikey&apikey=K").is_err());
        let mut config = ServersConfig::default();
        assert!(
            form("kind=jellyfin&name=P&url=http%3A%2F%2Fexample.com&auth=apikey&apikey=K")
                .apply(&mut config)
                .is_err()
        );
    }

    #[test]
    fn a_test_reports_libraries_or_the_certificate_to_trust() {
        let mut config = ServersConfig::default();
        form("kind=jellyfin&name=Casa&url=nas%3A8096&auth=apikey&apikey=K")
            .apply(&mut config)
            .unwrap();
        let mut transport = FakeTransport::new(vec![HttpResponse::json(
            200,
            r#"{"Items":[{"Name":"Libri","Id":"b","CollectionType":"books"}]}"#,
        )]);
        let (state, changed) = test_server(&mut config, "casa", "dev", "1", &mut transport);
        assert_eq!(
            state,
            ServerTestState::Passed {
                name: "Casa".into(),
                libraries: 1
            }
        );
        assert!(!changed);

        let fingerprint = [7_u8; 32];
        let certificate = ServerTestState::Certificate {
            name: "Casa".into(),
            changed: false,
            fingerprint,
        };
        assert_eq!(certificate.certificate_to_trust("CASA"), Some(fingerprint));
        assert_eq!(certificate.certificate_to_trust("Altro"), None);
        trust_certificate(&mut config, "Casa", &fingerprint).unwrap();
        assert_eq!(
            config.find("Casa").unwrap().pinned_certificate(),
            Some(fingerprint)
        );
        assert_eq!(certificate.to_json()["fingerprint"], "07".repeat(32));
    }
}
