//! The transport on the device: ESP-IDF's HTTP client, and the certificate
//! check chosen for each server.
//!
//! A server with a certificate any browser accepts is checked against
//! ESP-IDF's certificate bundle, as GitHub is for updates. A home server
//! usually has a self-signed one, or one from its own private authority
//! (Synology's "Synology Inc. CA"): the user can trust that one certificate
//! from the Wi-Fi page, and from then on the reader accepts the server only
//! if it shows a certificate with that exact SHA-256 fingerprint, whatever
//! name or authority it carries.
//!
//! The check goes through `crt_bundle_attach`, the hook ESP-TLS calls with
//! the connection's mbedtls configuration: [`pinned_attach`] puts our own
//! verify callback there, the same way the certificate bundle installs its
//! own. Nothing in ESP-IDF's configuration changes. The handshake runs in
//! the task that makes the request, so what the callback checks is kept per
//! thread: the browse and download workers can talk to two servers at once.
//!
//! A transport keeps its connection open between requests to the same
//! server (HTTP keep-alive): a page of covers is twenty small requests, and
//! a TLS handshake each would cost more than the pictures.

use core::{
    cell::{RefCell, UnsafeCell},
    ffi::{c_int, c_void},
    ptr,
};
use std::{
    io::Write,
    sync::Once,
    time::{Duration, Instant},
};

use embedded_svc::{
    http::{client::Client as HttpClient, Method},
    io::Write as _,
    utils::io,
};
use esp_idf_svc::{
    http::client::{Configuration as HttpConfiguration, EspHttpConnection, FollowRedirectsPolicy},
    sys,
};

use super::{HttpMethod, HttpRequest, HttpResponse, RemoteError, Transport};

/// Long enough for a NAS waking its disks.
const HTTP_TIMEOUT_SECONDS: u64 = 30;
/// Bytes read from the network, and written to the card, per step of a
/// download: large writes keep FAT's bookkeeping per byte low.
const DOWNLOAD_CHUNK_BYTES: usize = 32 * 1024;
/// How an error from before the response starts: only then can it be the
/// TLS check that refused the server.
const CONNECT_FAILED: &str = "connect failed: ";
/// Request and header buffers: Jellyfin's `Authorization` header alone is
/// a few hundred bytes, and redirects can carry long signed URLs.
const HTTP_BUFFER_BYTES: usize = 4096;

/// What [`pinned_verify`] checks, and what it saw.
struct TlsCheck {
    /// The fingerprint to accept; `None` accepts nothing and only records.
    pin: Option<[u8; 32]>,
    /// The fingerprint of the last server certificate met.
    seen: Option<[u8; 32]>,
}

std::thread_local! {
    static TLS_CHECK: RefCell<TlsCheck> = const {
        RefCell::new(TlsCheck {
            pin: None,
            seen: None,
        })
    };
}

/// The empty trust list mbedtls needs to run the verification at all (it
/// refuses to verify without one); the callback does the real check. The
/// certificate bundle uses the same trick.
struct EmptyTrustList(UnsafeCell<core::mem::MaybeUninit<sys::mbedtls_x509_crt>>);
// Only ever handed to mbedtls, which reads it; initialised once.
unsafe impl Sync for EmptyTrustList {}
static EMPTY_TRUST_LIST: EmptyTrustList =
    EmptyTrustList(UnsafeCell::new(core::mem::MaybeUninit::uninit()));
static EMPTY_TRUST_LIST_INIT: Once = Once::new();

unsafe extern "C" fn pinned_attach(conf: *mut c_void) -> sys::esp_err_t {
    let conf = conf.cast::<sys::mbedtls_ssl_config>();
    let trust = (*EMPTY_TRUST_LIST.0.get()).as_mut_ptr();
    EMPTY_TRUST_LIST_INIT.call_once(|| sys::mbedtls_x509_crt_init(trust));
    sys::mbedtls_ssl_conf_ca_chain(conf, trust, ptr::null_mut());
    sys::mbedtls_ssl_conf_authmode(conf, sys::MBEDTLS_SSL_VERIFY_REQUIRED as c_int);
    sys::mbedtls_ssl_conf_verify(conf, Some(pinned_verify), ptr::null_mut());
    sys::ESP_OK
}

unsafe extern "C" fn pinned_verify(
    _context: *mut c_void,
    certificate: *mut sys::mbedtls_x509_crt,
    depth: c_int,
    flags: *mut u32,
) -> c_int {
    if depth > 0 {
        // Only the server's own certificate counts: the authorities above
        // it are whatever the user's server uses.
        *flags = 0;
        return 0;
    }
    let raw = (*certificate).raw;
    if raw.p.is_null() || raw.len == 0 {
        return 0;
    }
    let der = core::slice::from_raw_parts(raw.p, raw.len);
    let fingerprint = crate::sha256::sha256(der);
    TLS_CHECK.with_borrow_mut(|check| {
        check.seen = Some(fingerprint);
        if check.pin == Some(fingerprint) {
            *flags = 0;
        } else {
            *flags |= sys::MBEDTLS_X509_BADCERT_NOT_TRUSTED;
        }
    });
    0
}

/// The fingerprint this thread's next connections accept, or `None` to
/// only record the certificate met.
fn set_tls_check(pin: Option<[u8; 32]>) {
    TLS_CHECK.with_borrow_mut(|check| {
        check.pin = pin;
        check.seen = None;
    });
}

fn seen_certificate() -> Option<[u8; 32]> {
    TLS_CHECK.with_borrow(|check| check.seen)
}

/// `scheme://host:port` of a URL: what one open connection can serve.
fn origin(url: &str) -> &str {
    let after_scheme = url.find("://").map_or(0, |at| at + 3);
    let end = url[after_scheme..]
        .find('/')
        .map_or(url.len(), |at| after_scheme + at);
    &url[..end]
}

/// HTTP over ESP-IDF, for one server.
pub struct EspTransport {
    /// The certificate the user trusted, if the server has a private one.
    pin: Option<[u8; 32]>,
    /// The connection left open by the last request, and its origin.
    open: Option<(String, HttpClient<EspHttpConnection>)>,
}

impl EspTransport {
    #[must_use]
    pub fn new(pin: Option<[u8; 32]>) -> Self {
        Self { pin, open: None }
    }

    /// Use `pin` from now on, closing the open connection if it changes.
    pub fn set_pin(&mut self, pin: Option<[u8; 32]>) {
        if self.pin != pin {
            self.pin = pin;
            self.open = None;
        }
    }

    /// Close the connection kept open.
    pub fn close(&mut self) {
        self.open = None;
    }

    fn connection(&self, url: &str, pinned: bool) -> Result<EspHttpConnection, RemoteError> {
        let https = url.starts_with("https://");
        let attach: Option<unsafe extern "C" fn(*mut c_void) -> sys::esp_err_t> =
            match (https, pinned) {
                (false, _) => None,
                (true, true) => Some(pinned_attach),
                (true, false) => Some(sys::esp_crt_bundle_attach),
            };
        if pinned {
            set_tls_check(self.pin);
        }
        let config = HttpConfiguration {
            timeout: Some(Duration::from_secs(HTTP_TIMEOUT_SECONDS)),
            buffer_size: Some(HTTP_BUFFER_BYTES),
            buffer_size_tx: Some(HTTP_BUFFER_BYTES),
            follow_redirects_policy: FollowRedirectsPolicy::FollowGetHead,
            crt_bundle_attach: attach,
            ..Default::default()
        };
        EspHttpConnection::new(&config)
            .map_err(|error| RemoteError::Network(format!("HTTP client init failed: {error}")))
    }

    /// Run `exchange` on a fresh connection, and turn a failed TLS check
    /// into an error that says so. Without a trusted certificate the server
    /// is first tried against the public authorities; if that connection
    /// fails, one more handshake records the certificate it shows, which is
    /// what the Wi-Fi page offers to trust.
    fn with_connection<T>(
        &mut self,
        request: &HttpRequest,
        exchange: &mut dyn FnMut(&mut HttpClient<EspHttpConnection>) -> Result<T, RemoteError>,
    ) -> Result<T, RemoteError> {
        let https = request.url.starts_with("https://");
        let pinned = https && self.pin.is_some();
        let here = origin(&request.url).to_string();
        // The connection left open, if it goes to the same server. A server
        // may have closed it meanwhile: then the request fails before any
        // answer, and is sent once more on a new connection.
        if let Some((open_origin, mut client)) = self.open.take() {
            if open_origin == here {
                if pinned {
                    set_tls_check(self.pin);
                }
                match exchange(&mut client) {
                    Err(RemoteError::Network(error)) if error.starts_with(CONNECT_FAILED) => {}
                    result => {
                        if result.is_ok() {
                            self.open = Some((open_origin, client));
                        }
                        return result;
                    }
                }
            }
        }
        let mut client = HttpClient::wrap(self.connection(&request.url, pinned)?);
        let result = exchange(&mut client);
        if result.is_ok() {
            self.open = Some((here, client));
        } else {
            drop(client);
        }
        let Err(RemoteError::Network(error)) = result else {
            return result;
        };
        // A connection that broke after the server answered is not about
        // its certificate.
        if !https || !error.starts_with(CONNECT_FAILED) {
            return Err(RemoteError::Network(error));
        }
        if pinned {
            return match seen_certificate() {
                Some(seen) if Some(seen) != self.pin => {
                    Err(RemoteError::CertificateChanged(Some(seen)))
                }
                _ => Err(RemoteError::Network(error)),
            };
        }
        // Did the TLS check fail, or the connection? Shake hands once more,
        // accepting nothing, to learn the certificate.
        let mut probe = HttpClient::wrap(self.connection(&request.url, true)?);
        set_tls_check(None);
        let _ = probe.request(Method::Get, &request.url, &[]);
        drop(probe);
        match seen_certificate() {
            Some(seen) => Err(RemoteError::UntrustedCertificate(Some(seen))),
            None => Err(RemoteError::Network(error)),
        }
    }
}

fn method(method: HttpMethod) -> Method {
    match method {
        HttpMethod::Get => Method::Get,
        HttpMethod::Post => Method::Post,
    }
}

/// The response being read, as [`exchange`] hands it over.
type Incoming<'c> = embedded_svc::http::client::Response<&'c mut EspHttpConnection>;

/// Send `request` on `client` and hand the response to `read`.
fn exchange<T>(
    client: &mut HttpClient<EspHttpConnection>,
    request: &HttpRequest,
    read: &mut dyn FnMut(&mut Incoming<'_>) -> Result<T, RemoteError>,
) -> Result<T, RemoteError> {
    let length = request.body.len().to_string();
    let mut headers: Vec<(&str, &str)> = request
        .headers
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    headers.push(("User-Agent", "RustmixWave"));
    if !request.body.is_empty() {
        headers.push(("Content-Length", &length));
    }
    let connect_failed =
        |error: &dyn core::fmt::Display| RemoteError::Network(format!("{CONNECT_FAILED}{error}"));
    let mut outgoing = client
        .request(method(request.method), &request.url, &headers)
        .map_err(|error| connect_failed(&error))?;
    if !request.body.is_empty() {
        outgoing
            .write_all(&request.body)
            .map_err(|error| connect_failed(&error))?;
    }
    let mut response = outgoing.submit().map_err(|error| connect_failed(&error))?;
    read(&mut response)
}

impl Transport for EspTransport {
    fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, RemoteError> {
        self.with_connection(request, &mut |client| {
            exchange(client, request, &mut |response| {
                let status = response.status();
                let mut body = vec![0_u8; request.limit + 1];
                let read = io::try_read_full(&mut *response, &mut body)
                    .map_err(|error| RemoteError::Network(format!("read failed: {:?}", error.0)))?;
                if read > request.limit {
                    return Err(RemoteError::TooLarge);
                }
                body.truncate(read);
                Ok(HttpResponse { status, body })
            })
        })
    }

    fn download(
        &mut self,
        request: &HttpRequest,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<u64, RemoteError> {
        self.with_connection(request, &mut |client| {
            exchange(client, request, &mut |response| {
                let status = response.status();
                if status != 200 {
                    return Err(RemoteError::from_status(status));
                }
                let total = response
                    .header("Content-Length")
                    .and_then(|value| value.trim().parse::<u64>().ok());
                if !progress(0, total) {
                    return Err(RemoteError::Cancelled);
                }
                let mut chunk = vec![0_u8; DOWNLOAD_CHUNK_BYTES];
                let mut received = 0_u64;
                let started = Instant::now();
                loop {
                    let read = io::try_read_full(&mut *response, &mut chunk).map_err(|error| {
                        RemoteError::Network(format!("read failed: {:?}", error.0))
                    })?;
                    if read == 0 {
                        break;
                    }
                    sink.write_all(&chunk[..read])
                        .map_err(|error| RemoteError::Card(error.to_string()))?;
                    received += read as u64;
                    if !progress(received, total) {
                        return Err(RemoteError::Cancelled);
                    }
                    if read < chunk.len() {
                        break;
                    }
                }
                if total.is_some_and(|total| total != received) {
                    return Err(RemoteError::Network(format!(
                        "connection closed after {received} bytes"
                    )));
                }
                let ms = started.elapsed().as_millis().max(1);
                log::info!(
                    "rustmix-wave=remote-download bytes={received} ms={ms} kbps={}",
                    u128::from(received) * 1000 / 1024 / ms
                );
                Ok(received)
            })
        })
    }
}

/// Bytes free on the card mounted at `/sdcard`.
#[must_use]
pub fn card_free_bytes() -> Option<u64> {
    let mut total = 0_u64;
    let mut free = 0_u64;
    let path = c"/sdcard";
    // SAFETY: a NUL-terminated path and two out-parameters.
    (unsafe { sys::esp_vfs_fat_info(path.as_ptr(), &mut total, &mut free) } == sys::ESP_OK)
        .then_some(free)
}

/// A stable id for this device, from its MAC address: Jellyfin lists each
/// device by it.
#[must_use]
pub fn device_id() -> String {
    let mut mac = [0_u8; 6];
    // SAFETY: the buffer holds the 6 bytes the call writes.
    unsafe { sys::esp_efuse_mac_get_default(mac.as_mut_ptr()) };
    mac.iter().map(|byte| format!("{byte:02x}")).collect()
}
