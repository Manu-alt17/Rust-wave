//! A server address as the user types it in the Wi-Fi page, checked once.
//!
//! The reader only talks to a server through a [`ServerUrl`]: scheme, host,
//! port and the path the server lives under (a reverse proxy often puts
//! Jellyfin at `/jellyfin`). Plain `http://` is accepted only towards the
//! home network, where a NAS or a media server usually has no certificate:
//! over the internet it would send the password in clear.

use core::fmt;
use std::net::Ipv4Addr;

/// Longest address accepted, scheme and path included.
const MAX_URL_LENGTH: usize = 200;

/// A checked server address. `base_path` is empty or starts with `/` and
/// never ends with one, so `base_path + "/Items"` is always well formed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServerUrl {
    pub https: bool,
    pub host: String,
    pub port: Option<u16>,
    pub base_path: String,
}

/// Why an address was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UrlError {
    Empty,
    TooLong,
    /// Neither `http://` nor `https://`.
    Scheme,
    /// No host, or one with characters a host cannot hold.
    Host,
    Port,
    /// `http://` towards an address outside the home network.
    InsecureOutsideHome,
}

impl fmt::Display for UrlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "empty address",
            Self::TooLong => "address too long",
            Self::Scheme => "address must start with http:// or https://",
            Self::Host => "invalid host",
            Self::Port => "invalid port",
            Self::InsecureOutsideHome => "http:// only works on the home network: use https://",
        })
    }
}

impl ServerUrl {
    /// Parse and check an address typed by the user. A missing scheme means
    /// `http://` on the home network and `https://` elsewhere, which is what
    /// someone typing `192.168.1.10:8096` or `media.example.org` means.
    pub fn parse(text: &str) -> Result<Self, UrlError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(UrlError::Empty);
        }
        if text.len() > MAX_URL_LENGTH {
            return Err(UrlError::TooLong);
        }
        let (explicit_https, rest) = if let Some(rest) = strip_prefix_ignore_case(text, "https://")
        {
            (Some(true), rest)
        } else if let Some(rest) = strip_prefix_ignore_case(text, "http://") {
            (Some(false), rest)
        } else if text.contains("://") {
            return Err(UrlError::Scheme);
        } else {
            (None, text)
        };
        let (authority, path) = match rest.find(['/', '?', '#']) {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        if authority.contains('@') {
            // Credentials belong in their own fields, never in the address.
            return Err(UrlError::Host);
        }
        let (host, port) = split_host_port(authority)?;
        let host = host.to_ascii_lowercase();
        if !is_valid_host(&host) {
            return Err(UrlError::Host);
        }
        let local = is_home_network_host(&host);
        let https = explicit_https.unwrap_or(!local);
        if !https && !local {
            return Err(UrlError::InsecureOutsideHome);
        }
        let path = path.split(['?', '#']).next().unwrap_or("");
        let base_path = path.trim_end_matches('/').to_string();
        if base_path
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(UrlError::Host);
        }
        Ok(Self {
            https,
            host,
            port,
            base_path,
        })
    }

    /// `scheme://host[:port]`, without the base path.
    #[must_use]
    pub fn origin(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        match self.port {
            Some(port) => format!("{scheme}://{}:{port}", self.host),
            None => format!("{scheme}://{}", self.host),
        }
    }

    /// The full URL of `path` (which starts with `/`) on this server.
    #[must_use]
    pub fn join(&self, path: &str) -> String {
        format!("{}{}{}", self.origin(), self.base_path, path)
    }

    /// The address as it is saved and shown back.
    #[must_use]
    pub fn display(&self) -> String {
        format!("{}{}", self.origin(), self.base_path)
    }
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    (text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &text[prefix.len()..])
}

fn split_host_port(authority: &str) -> Result<(&str, Option<u16>), UrlError> {
    if authority.starts_with('[') {
        // IPv6 literals: not worth the parsing for a home server.
        return Err(UrlError::Host);
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => {
            let port: u16 = port.parse().map_err(|_| UrlError::Port)?;
            if port == 0 {
                return Err(UrlError::Port);
            }
            Ok((host, Some(port)))
        }
        None => Ok((authority, None)),
    }
}

fn is_valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['.', '-'])
        && !host.ends_with('-')
        && host.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_')
        })
}

/// Whether `host` is on the home network: a private or link-local IPv4
/// address, a name the router resolves (`.local`, `.lan`, `.home`,
/// `.home.arpa`, `.internal`) or a bare name without dots (`nas`).
#[must_use]
pub fn is_home_network_host(host: &str) -> bool {
    if let Ok(address) = host.parse::<Ipv4Addr>() {
        return address.is_private() || address.is_link_local();
    }
    if host
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        // Looks like an address but is not a valid one.
        return false;
    }
    !host.contains('.')
        || [".local", ".lan", ".home", ".home.arpa", ".internal"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
}

/// Percent-encode one query value or path segment.
#[must_use]
pub fn encode_component(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Undo percent-encoding (WebDAV hrefs). Invalid escapes are kept as typed.
#[must_use]
pub fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            let hex = core::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(value) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                decoded.push(value);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_addresses_default_to_http_and_others_to_https() {
        let local = ServerUrl::parse("192.168.1.10:8096").unwrap();
        assert!(!local.https);
        assert_eq!(local.display(), "http://192.168.1.10:8096");
        let public = ServerUrl::parse("media.example.org").unwrap();
        assert!(public.https);
        assert_eq!(public.join("/Items"), "https://media.example.org/Items");
    }

    #[test]
    fn plain_http_is_refused_outside_the_home_network() {
        assert_eq!(
            ServerUrl::parse("http://media.example.org"),
            Err(UrlError::InsecureOutsideHome)
        );
        assert_eq!(
            ServerUrl::parse("http://8.8.8.8:8096"),
            Err(UrlError::InsecureOutsideHome)
        );
        for home in [
            "http://10.0.0.2",
            "http://172.20.1.1:5005",
            "http://192.168.0.5/jellyfin/",
            "http://169.254.3.4",
            "http://nas:5005",
            "http://diskstation.local:5005",
            "http://jellyfin.home.arpa",
            "HTTP://NAS.LAN",
        ] {
            assert!(ServerUrl::parse(home).is_ok(), "{home}");
        }
        assert_eq!(
            ServerUrl::parse("http://172.32.0.1"),
            Err(UrlError::InsecureOutsideHome)
        );
    }

    #[test]
    fn base_path_is_kept_without_trailing_slash_or_query() {
        let url = ServerUrl::parse("https://example.org:8920/jellyfin/?x=1").unwrap();
        assert_eq!(url.port, Some(8920));
        assert_eq!(url.base_path, "/jellyfin");
        assert_eq!(
            url.join("/Users/AuthenticateByName"),
            "https://example.org:8920/jellyfin/Users/AuthenticateByName"
        );
    }

    #[test]
    fn malformed_addresses_are_refused() {
        assert_eq!(ServerUrl::parse("  "), Err(UrlError::Empty));
        assert_eq!(ServerUrl::parse("ftp://nas"), Err(UrlError::Scheme));
        assert_eq!(ServerUrl::parse("http://nas:0"), Err(UrlError::Port));
        assert_eq!(ServerUrl::parse("http://nas:99999"), Err(UrlError::Port));
        assert_eq!(ServerUrl::parse("http://user:pw@nas"), Err(UrlError::Host));
        assert_eq!(ServerUrl::parse("http://na s"), Err(UrlError::Host));
        assert_eq!(ServerUrl::parse("http://[fd00::1]"), Err(UrlError::Host));
        assert_eq!(
            ServerUrl::parse("http://999.1.1.1"),
            Err(UrlError::InsecureOutsideHome)
        );
    }

    #[test]
    fn components_round_trip() {
        let original = "Il nome della rosa (2).epub";
        let encoded = encode_component(original);
        assert_eq!(encoded, "Il%20nome%20della%20rosa%20%282%29.epub");
        assert_eq!(decode_component(&encoded), original);
        assert_eq!(decode_component("100%"), "100%");
        assert_eq!(decode_component("%C3%A0"), "\u{e0}");
    }
}
