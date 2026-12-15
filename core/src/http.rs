//! Small blocking HTTP client wrapper. All network calls in the app run on
//! background threads, so blocking I/O keeps the code simple.

use std::time::Duration;

use crate::error::{Error, Result};

/// Largest response we accept (big M3U lists and XMLTV guides can be 100+ MB).
const MAX_BODY: u64 = 1024 * 1024 * 1024;

/// Many IPTV panels reject unknown clients, so we identify like a common player.
pub const DEFAULT_USER_AGENT: &str = "VLC/3.0.21 LibVLC/3.0.21";

/// Tried in this order when a panel refuses a request (HTTP 403, 511, 513...).
/// Panels often allow only the apps they know.
pub const USER_AGENTS: &[&str] = &[
    DEFAULT_USER_AGENT,
    "IPTVSmartersPro",
    "okhttp/4.12.0",
    "TiviMate/5.1.6 (Android 11)",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
];

/// True for answers that may mean "this client is refused" (some panels
/// answer an unknown client with 404 or a made-up 5xx code).
pub fn is_refusal(e: &Error) -> bool {
    matches!(e, Error::Status { status, .. } if matches!(status, 401 | 403 | 404 | 406 | 429 | 451 | 500..=599))
}

/// Default time limit for API calls and playlists.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Self {
        Self::new(DEFAULT_USER_AGENT, Duration::from_secs(8), DEFAULT_TIMEOUT)
    }
}

/// ureq picks Rustls unless told otherwise, so the TLS library compiled in
/// (see the crate features) has to be named here or https:// links fail.
#[cfg(feature = "native-tls")]
fn tls_config() -> ureq::tls::TlsConfig {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // The operating system's certificate store.
    TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build()
}

#[cfg(all(feature = "rustls", not(feature = "native-tls")))]
// `ring` lacks post-quantum key exchange (hence the deprecation), which only
// matters for https; IPTV panels are plain http. aws-lc-rs would need CMake
// and more NDK setup to cross-compile.
#[allow(deprecated)]
fn tls_config() -> ureq::tls::TlsConfig {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // Mozilla's root certificates, with the `ring` crypto backend (cross-compiles
    // for Android and iOS without extra build tools).
    TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
        .build()
}

#[cfg(not(any(feature = "native-tls", feature = "rustls")))]
compile_error!("enable the `native-tls` or the `rustls` feature of iptv-core");

impl Http {
    pub fn new(user_agent: &str, connect_timeout: Duration, total_timeout: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(user_agent)
            .timeout_connect(Some(connect_timeout))
            .timeout_global(Some(total_timeout))
            .http_status_as_error(false)
            .tls_config(tls_config())
            .build();
        Self { agent: config.into() }
    }

    /// GET `url` with the given query parameters and return the body bytes.
    pub fn get_bytes(&self, url: &str, query: &[(&str, &str)]) -> Result<Vec<u8>> {
        self.get_bytes_timeout(url, query, None)
    }

    /// Like `get_bytes`, with a custom overall time limit (for big XMLTV guides).
    pub fn get_bytes_timeout(&self, url: &str, query: &[(&str, &str)], timeout: Option<Duration>) -> Result<Vec<u8>> {
        self.get_bytes_with(url, query, timeout, None)
    }

    /// Like `get_bytes_timeout`, optionally with another User-Agent.
    pub fn get_bytes_with(
        &self,
        url: &str,
        query: &[(&str, &str)],
        timeout: Option<Duration>,
        user_agent: Option<&str>,
    ) -> Result<Vec<u8>> {
        let safe_url = redact_url(url);
        let mut req = self.agent.get(url);
        if let Some(ua) = user_agent {
            req = req.header("User-Agent", ua);
        }
        for (k, v) in query {
            req = req.query(*k, *v);
        }
        if let Some(t) = timeout {
            req = req.config().timeout_global(Some(t)).build();
        }
        let mut resp = req.call().map_err(|e| Error::Network {
            url: safe_url.clone(),
            reason: redact_text(&e.to_string(), url),
        })?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(Error::Status { status, url: safe_url });
        }
        resp.body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_vec()
            .map_err(|e| Error::Network { url: safe_url, reason: redact_text(&e.to_string(), url) })
    }

    pub fn get_text(&self, url: &str, query: &[(&str, &str)]) -> Result<String> {
        Ok(decode_text(&self.get_bytes(url, query)?))
    }

    pub fn get_json(&self, url: &str, query: &[(&str, &str)]) -> Result<serde_json::Value> {
        self.get_json_ua(url, query, None)
    }

    pub fn get_json_ua(&self, url: &str, query: &[(&str, &str)], user_agent: Option<&str>) -> Result<serde_json::Value> {
        let bytes = self.get_bytes_with(url, query, None, user_agent)?;
        // Some panels prepend a UTF-8 BOM or whitespace.
        let trimmed = strip_bom(&bytes);
        serde_json::from_slice(trimmed)
            .map_err(|e| Error::Parse(format!("invalid JSON from {}: {e}", redact_url(url))))
    }
}

pub fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

/// Decode a text file: UTF-8 (with or without BOM), UTF-16 with BOM (Notepad),
/// or Windows-1252 for older European playlists.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some((enc, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, _) = enc.decode_without_bom_handling(&bytes[bom_len..]);
        return text.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

/// Make a URL safe to show or log: drops user:pass@, query values, and the
/// username/password path segments that Xtream stream URLs carry.
pub fn redact_url(raw: &str) -> String {
    let Ok(mut url) = url::Url::parse(raw.trim()) else {
        return "(invalid URL)".into();
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    if url.query().is_some() {
        let keys: Vec<String> = url.query_pairs().map(|(k, _)| format!("{k}=***")).collect();
        url.set_query(Some(&keys.join("&")));
    }
    let segs: Vec<String> = url.path_segments().map(|s| s.map(String::from).collect()).unwrap_or_default();
    // /live/U/P/id.ts, /movie/U/P/..., /series/U/P/..., /timeshift/U/P/..., /U/P/id (short form)
    let mut masked = segs.clone();
    if let Some(pos) = segs.iter().position(|s| matches!(s.as_str(), "live" | "movie" | "series" | "timeshift" | "playlist")) {
        for i in [pos + 1, pos + 2] {
            if i + 1 < segs.len() || (segs[pos] == "playlist" && i < segs.len()) {
                masked[i] = "***".into();
            }
        }
    } else if segs.len() == 3 {
        masked[0] = "***".into();
        masked[1] = "***".into();
    }
    if masked != segs {
        url.set_path(&masked.join("/"));
    }
    url.to_string()
}

/// Replace any occurrence of `url` (and its query) in an error message.
fn redact_text(msg: &str, url: &str) -> String {
    let mut out = msg.replace(url, &redact_url(url));
    if let Ok(u) = url::Url::parse(url)
        && let Some(q) = u.query() {
            out = out.replace(q, "***");
        }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts() {
        assert_eq!(
            redact_url("http://h:8080/get.php?username=bob&password=SECRET&type=m3u_plus"),
            "http://h:8080/get.php?username=***&password=***&type=***"
        );
        assert_eq!(redact_url("http://h/live/bob/SECRET/101.ts"), "http://h/live/***/***/101.ts");
        assert_eq!(redact_url("http://h/bob/SECRET/101"), "http://h/***/***/101");
        assert_eq!(redact_url("http://u:p@h/list.m3u"), "http://h/list.m3u");
        assert_eq!(redact_url("http://h/playlist/bob/SECRET/m3u_plus"), "http://h/playlist/***/***/m3u_plus");
    }

    #[test]
    fn decodes_encodings() {
        assert_eq!(decode_text(b"caf\xe9"), "café");
        assert_eq!(decode_text("café".as_bytes()), "café");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
    }
}
