//! Xtream Codes API client with automatic fallback between server addresses.
//!
//! Endpoints used:
//! - `player_api.php?username=&password=`                  login + account info
//! - `player_api.php?...&action=get_live_categories`        live categories
//! - `player_api.php?...&action=get_live_streams`           live channels
//! - `player_api.php?...&action=get_short_epg&stream_id=`   now/next guide
//! - `xmltv.php?username=&password=`                        full XMLTV guide
//! - `/live/{user}/{pass}/{stream_id}.{ts|m3u8}`            stream URL

use std::sync::atomic::{AtomicUsize, Ordering};
use std::collections::HashSet;
use std::sync::Arc;

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::http::Http;
use crate::model::{Category, Channel, EpgEntry, EpgSource, Playlist, Secret, StreamRef};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XtreamCredentials {
    pub servers: Vec<String>,
    pub username: String,
    pub password: Secret,
}

impl XtreamCredentials {
    /// Recognize an Xtream playlist link such as
    /// `http://host:8080/get.php?username=U&password=P&type=m3u_plus&output=ts`.
    /// Also returns the stream format the link asks for (`output=ts|m3u8`).
    pub fn from_m3u_url(url: &str) -> Option<(Self, StreamFormat)> {
        let parsed = url::Url::parse(url.trim()).ok()?;
        let path = parsed.path();
        let base_path = path.strip_suffix("/get.php")?;
        let mut user = None;
        let mut pass = None;
        let mut format = StreamFormat::Ts;
        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "username" => user = Some(v.into_owned()),
                "password" => pass = Some(v.into_owned()),
                "output" if matches!(v.as_ref(), "m3u8" | "hls") => format = StreamFormat::Hls,
                _ => {}
            }
        }
        let mut base = parsed.clone();
        base.set_query(None);
        base.set_path(base_path);
        let creds = Self {
            servers: vec![base.as_str().trim_end_matches('/').to_string()],
            username: user?,
            password: Secret(pass?),
        };
        Some((creds, format))
    }
}

/// Container used for live streams. MPEG-TS is what most panels serve best;
/// HLS works on panels that block TS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StreamFormat {
    #[default]
    Ts,
    Hls,
}

impl StreamFormat {
    fn ext(self) -> &'static str {
        match self {
            StreamFormat::Ts => "ts",
            StreamFormat::Hls => "m3u8",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountInfo {
    pub status: String,
    /// Expiry as Unix seconds; `None` means unlimited or not reported.
    pub expires_at: Option<i64>,
    pub max_connections: Option<u32>,
    pub active_connections: Option<u32>,
    pub is_trial: bool,
    /// The panel's own clock zone, e.g. "Europe/London" (affects EPG times).
    pub server_timezone: Option<String>,
}

#[derive(Clone)]
pub struct XtreamClient {
    http: Http,
    creds: XtreamCredentials,
    /// Index into `creds.servers` of the address that last worked. Shared
    /// between clones so every background thread benefits from a failover.
    active: Arc<AtomicUsize>,
    /// Index into `http::USER_AGENTS` of the client name the panel accepts.
    ua: Arc<AtomicUsize>,
    pub format: StreamFormat,
    pub account: AccountInfo,
}

impl std::fmt::Debug for XtreamClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the password.
        f.debug_struct("XtreamClient")
            .field("server", &self.active_server())
            .field("username", &self.creds.username)
            .field("account", &self.account)
            .finish()
    }
}

/// Turn whatever the user typed into `scheme://host[:port]`.
pub fn normalize_server(input: &str) -> Option<String> {
    let mut s = input.trim().to_string();
    if s.is_empty() {
        return None;
    }
    if !s.contains("://") {
        s = format!("http://{s}");
    }
    let mut url = url::Url::parse(&s).ok()?;
    url.host_str()?;
    url.set_query(None);
    url.set_fragment(None);
    // Drop a pasted API file name like /player_api.php or /get.php.
    let mut segs: Vec<String> = url
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).map(String::from).collect())
        .unwrap_or_default();
    if segs.last().is_some_and(|l| matches!(l.as_str(), "player_api.php" | "get.php" | "xmltv.php" | "panel_api.php")) {
        segs.pop();
    }
    url.set_path(&segs.join("/"));
    Some(url.as_str().trim_end_matches('/').to_string())
}

impl XtreamClient {
    /// Log in, trying each server address in order. Returns the client bound
    /// to the first server that accepts the credentials.
    pub fn connect(http: Http, mut creds: XtreamCredentials) -> Result<Self> {
        let mut seen = std::collections::HashSet::new();
        creds.servers = creds
            .servers
            .iter()
            .filter_map(|s| normalize_server(s))
            .filter(|s| seen.insert(s.clone()))
            .collect();
        if creds.servers.is_empty() {
            return Err(Error::Config("no valid server address".into()));
        }
        if creds.username.trim().is_empty() || creds.password.expose().trim().is_empty() {
            return Err(Error::Config("username and password are required".into()));
        }

        let mut failures = Vec::new();
        let ua = Arc::new(AtomicUsize::new(0));
        for (idx, server) in creds.servers.iter().enumerate() {
            let url = format!("{server}/player_api.php");
            let result = get_json_any_ua(&http, &ua, &url, &[("username", &creds.username), ("password", creds.password.expose())])
                .and_then(|v| parse_login(&v));
            match result {
                Ok(account) => {
                    return Ok(Self {
                        http,
                        ua,
                        active: Arc::new(AtomicUsize::new(idx)),
                        creds,
                        format: StreamFormat::default(),
                        account,
                    });
                }
                // The panel itself said no: another address of the same panel will too.
                Err(e @ Error::Auth(_)) => return Err(e),
                // Dead DNS, parked domain, CDN error page...: try the next address.
                Err(e) => failures.push((server.clone(), e)),
            }
        }
        Err(Error::AllServersFailed(failures))
    }

    pub fn active_index(&self) -> usize {
        self.active.load(Ordering::Relaxed)
    }

    pub fn set_active_index(&self, idx: usize) {
        if idx < self.creds.servers.len() {
            self.active.store(idx, Ordering::Relaxed);
        }
    }

    /// The username and password as they appear inside URLs (percent-encoded),
    /// for hiding them in logs.
    pub fn secret_url_forms(&self) -> Vec<String> {
        let (u, p) = (&self.creds.username, self.creds.password.expose());
        let mut v = vec![u.clone(), p.to_string(), enc_path(u), enc_path(p), enc_query(u), enc_query(p)];
        v.retain(|s| !s.is_empty());
        v.sort_by_key(|s| std::cmp::Reverse(s.len()));
        v.dedup();
        v
    }

    /// The User-Agent the panel accepted; use it for streams and the guide too.
    pub fn user_agent(&self) -> &'static str {
        crate::http::USER_AGENTS[self.ua.load(Ordering::Relaxed) % crate::http::USER_AGENTS.len()]
    }

    pub fn active_server(&self) -> &str {
        &self.creds.servers[self.active.load(Ordering::Relaxed)]
    }

    pub fn credentials(&self) -> &XtreamCredentials {
        &self.creds
    }

    /// Call `player_api.php` with an action, failing over to the other servers
    /// on network errors. The server that answers becomes the active one.
    pub fn api(&self, action: &str, extra: &[(&str, &str)]) -> Result<Value> {
        let n = self.creds.servers.len();
        let start = self.active.load(Ordering::Relaxed);
        let mut failures = Vec::new();
        for step in 0..n {
            let idx = (start + step) % n;
            let server = &self.creds.servers[idx];
            let url = format!("{server}/player_api.php");
            let mut q: Vec<(&str, &str)> = vec![
                ("username", &self.creds.username),
                ("password", self.creds.password.expose()),
                ("action", action),
            ];
            q.extend_from_slice(extra);
            match get_json_any_ua(&self.http, &self.ua, &url, &q) {
                Ok(v) => {
                    self.active.store(idx, Ordering::Relaxed);
                    return Ok(v);
                }
                Err(e @ Error::Auth(_)) => return Err(e),
                // Any other failure (unreachable, HTTP error, HTML instead of
                // JSON) may be specific to this address, so try the next one.
                Err(e) => failures.push((server.clone(), e)),
            }
        }
        Err(Error::AllServersFailed(failures))
    }

    pub fn live_categories(&self) -> Result<Vec<Category>> {
        let v = self.api("get_live_categories", &[])?;
        let arr = as_array(&v, "get_live_categories")?;
        Ok(arr
            .iter()
            .filter_map(|c| {
                Some(Category {
                    id: format!("x:{}", str_field(c, "category_id")?),
                    name: str_field(c, "category_name").unwrap_or_default(),
                })
            })
            .collect())
    }

    pub fn live_channels(&self) -> Result<Vec<Channel>> {
        let v = self.api("get_live_streams", &[])?;
        let arr = as_array(&v, "get_live_streams")?;
        Ok(arr
            .iter()
            .filter_map(|s| {
                let stream_id: u64 = str_field(s, "stream_id")?.parse().ok()?;
                Some(Channel {
                    id: format!("x:{stream_id}"),
                    name: str_field(s, "name").unwrap_or_else(|| format!("Channel {stream_id}")),
                    category_id: str_field(s, "category_id")
                        .map(|c| format!("x:{c}"))
                        .unwrap_or_else(|| "x:other".into()),
                    logo: str_field(s, "stream_icon").filter(|u| u.starts_with("http")),
                    epg_id: str_field(s, "epg_channel_id"),
                    epg_name: None,
                    number: str_field(s, "num").and_then(|n| n.parse().ok()),
                    stream: StreamRef::Xtream { stream_id },
                    headers: Vec::new(),
                    has_archive: str_field(s, "tv_archive").is_some_and(|a| a != "0"),
                    archive_days: str_field(s, "tv_archive_duration").and_then(|d| d.parse().ok()).filter(|d| *d > 0),
                })
            })
            .collect())
    }

    /// Load categories and live channels into a playlist.
    pub fn load_live_playlist(&self) -> Result<Playlist> {
        let mut categories = self.live_categories()?;
        let channels = self.live_channels()?;
        let known: HashSet<String> = categories.iter().map(|c| c.id.clone()).collect();
        let used: HashSet<&str> = channels.iter().map(|c| c.category_id.as_str()).collect();
        // Drop empty categories.
        categories.retain(|c| used.contains(c.id.as_str()));
        // Channels may point to categories the panel did not list.
        if used.iter().any(|id| !known.contains(*id)) {
            let other = Category { id: "x:other".into(), name: "Other".into() };
            categories.push(other);
        }
        let channels = channels
            .into_iter()
            .map(|mut ch| {
                if !known.contains(&ch.category_id) {
                    ch.category_id = "x:other".into();
                }
                ch
            })
            .collect();
        Ok(Playlist {
            name: String::new(),
            categories,
            channels,
            epg_sources: vec![EpgSource::XtreamXmltv],
        })
    }

    /// Live stream URL on the currently working server.
    pub fn stream_url(&self, stream_id: u64) -> String {
        self.stream_url_as(stream_id, self.format)
    }

    /// Live stream URL in a given container (HLS for Apple's player and AirPlay).
    pub fn stream_url_as(&self, stream_id: u64, format: StreamFormat) -> String {
        format!(
            "{}/live/{}/{}/{}.{}",
            self.active_server(),
            enc_path(&self.creds.username),
            enc_path(self.creds.password.expose()),
            stream_id,
            format.ext()
        )
    }

    /// Mark the next server as active (call when playback from the current
    /// one fails) and return it.
    pub fn rotate_server(&self) -> &str {
        let n = self.creds.servers.len();
        let next = (self.active.load(Ordering::Relaxed) + 1) % n;
        self.active.store(next, Ordering::Relaxed);
        &self.creds.servers[next]
    }

    /// Full XMLTV guide for every channel on the account.
    pub fn xmltv_url(&self) -> String {
        format!(
            "{}/xmltv.php?username={}&password={}",
            self.active_server(),
            enc_query(&self.creds.username),
            enc_query(self.creds.password.expose())
        )
    }

    /// Now/next (and a few more) programs for one channel. Titles come
    /// base64-encoded from the panel.
    pub fn short_epg(&self, stream_id: u64, limit: u32) -> Result<Vec<EpgEntry>> {
        let id = stream_id.to_string();
        let lim = limit.to_string();
        let v = self.api("get_short_epg", &[("stream_id", &id), ("limit", &lim)])?;
        let list = v.get("epg_listings").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut out: Vec<EpgEntry> = list
            .iter()
            .filter_map(|e| {
                Some(EpgEntry {
                    start: str_field(e, "start_timestamp")?.parse().ok()?,
                    stop: str_field(e, "stop_timestamp")?.parse().ok()?,
                    title: decode_b64(&str_field(e, "title").unwrap_or_default()),
                    description: decode_b64(&str_field(e, "description").unwrap_or_default()),
                })
            })
            .collect();
        out.sort_by_key(|e| e.start);
        // Panels sometimes list a program twice.
        out.dedup_by_key(|e| e.start);
        Ok(out)
    }
}

fn parse_login(v: &Value) -> Result<AccountInfo> {
    let user = v
        .get("user_info")
        .ok_or_else(|| Error::Parse("server did not return account info (is this an Xtream server?)".into()))?;
    let auth = str_field(user, "auth").unwrap_or_default();
    if auth != "1" {
        return Err(Error::Auth("wrong username or password".into()));
    }
    let status = str_field(user, "status").unwrap_or_else(|| "Unknown".into());
    if !status.eq_ignore_ascii_case("active") {
        return Err(Error::Auth(format!("account status is \"{status}\"")));
    }
    Ok(AccountInfo {
        status,
        expires_at: str_field(user, "exp_date").and_then(|s| s.parse().ok()),
        max_connections: str_field(user, "max_connections").and_then(|s| s.parse().ok()),
        active_connections: str_field(user, "active_cons").and_then(|s| s.parse().ok()),
        is_trial: str_field(user, "is_trial").is_some_and(|s| s == "1"),
        server_timezone: v.get("server_info").and_then(|s| str_field(s, "timezone")),
    })
}

/// Panels are inconsistent about strings vs numbers, so read either.
fn str_field(v: &Value, key: &str) -> Option<String> {
    match v.get(key)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if *b { "1" } else { "0" }.to_string()),
        _ => None,
    }
}

fn as_array<'a>(v: &'a Value, what: &str) -> Result<&'a Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a),
        // Some panels return {} instead of [] when the list is empty.
        Value::Object(o) if o.is_empty() => {
            static EMPTY: Vec<Value> = Vec::new();
            Ok(&EMPTY)
        }
        _ => Err(Error::Parse(format!("unexpected response to {what}"))),
    }
}

fn decode_b64(s: &str) -> String {
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_else(|| s.to_string())
}

fn enc_query(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Percent-encode one path segment (a space becomes %20, not +).
fn enc_path(s: &str) -> String {
    const SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    percent_encoding::utf8_percent_encode(s, SEGMENT).to_string()
}

/// GET JSON with the remembered User-Agent; if the panel refuses it, try the
/// other known client names and remember the one that works.
fn get_json_any_ua(http: &Http, ua: &AtomicUsize, url: &str, query: &[(&str, &str)]) -> Result<Value> {
    use crate::http::{USER_AGENTS, is_refusal};
    let start = ua.load(Ordering::Relaxed) % USER_AGENTS.len();
    let mut first_err = None;
    for step in 0..USER_AGENTS.len() {
        let i = (start + step) % USER_AGENTS.len();
        match http.get_json_ua(url, query, Some(USER_AGENTS[i])) {
            Ok(v) => {
                ua.store(i, Ordering::Relaxed);
                return Ok(v);
            }
            Err(e) if is_refusal(&e) => {
                first_err.get_or_insert(e);
            }
            Err(e) => return Err(first_err.unwrap_or(e)),
        }
    }
    Err(first_err.expect("USER_AGENTS is not empty"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_servers() {
        assert_eq!(normalize_server("example.com").as_deref(), Some("http://example.com"));
        assert_eq!(normalize_server(" http://example.com:8080/ ").as_deref(), Some("http://example.com:8080"));
        assert_eq!(
            normalize_server("https://ex.com/player_api.php?username=a").as_deref(),
            Some("https://ex.com")
        );
        assert_eq!(normalize_server("").as_deref(), None);
        assert_eq!(normalize_server("http://h/budget.php").as_deref(), Some("http://h/budget.php"));
        assert_eq!(normalize_server("http://h/sub/get.php").as_deref(), Some("http://h/sub"));
    }

    #[test]
    fn reads_xtream_m3u_link() {
        let (c, f) = XtreamCredentials::from_m3u_url(
            "http://host.tv:8080/get.php?username=bob&password=s3cret&type=m3u_plus&output=ts",
        )
        .unwrap();
        assert_eq!(c.servers, vec!["http://host.tv:8080"]);
        assert_eq!(c.username, "bob");
        assert_eq!(c.password.expose(), "s3cret");
        assert_eq!(f, StreamFormat::Ts);
        let (c, f) = XtreamCredentials::from_m3u_url("http://h/panel/get.php?username=a&password=b&output=m3u8").unwrap();
        assert_eq!(c.servers, vec!["http://h/panel"]);
        assert_eq!(f, StreamFormat::Hls);
        assert!(format!("{:?}", c.password) == "***");
        assert!(XtreamCredentials::from_m3u_url("http://host.tv/list.m3u").is_none());
    }

    #[test]
    fn login_parsing() {
        let ok: Value = serde_json::from_str(
            r#"{"user_info":{"auth":1,"status":"Active","exp_date":"1767225600","max_connections":"1","active_cons":0,"is_trial":"0"},
                "server_info":{"timezone":"Europe/London"}}"#,
        )
        .unwrap();
        let a = parse_login(&ok).unwrap();
        assert_eq!(a.expires_at, Some(1767225600));
        assert_eq!(a.max_connections, Some(1));
        assert_eq!(a.server_timezone.as_deref(), Some("Europe/London"));

        let bad: Value = serde_json::from_str(r#"{"user_info":{"auth":0}}"#).unwrap();
        assert!(matches!(parse_login(&bad), Err(Error::Auth(_))));
        let expired: Value = serde_json::from_str(r#"{"user_info":{"auth":1,"status":"Expired"}}"#).unwrap();
        assert!(matches!(parse_login(&expired), Err(Error::Auth(_))));
    }

    #[test]
    fn path_encoding() {
        assert_eq!(enc_path("a b+c/d"), "a%20b%2Bc%2Fd");
        assert_eq!(enc_query("a b"), "a+b");
    }

    #[test]
    fn b64() {
        assert_eq!(decode_b64("TmV3cyBhdCBUZW4="), "News at Ten");
        assert_eq!(decode_b64("plain title"), "plain title");
    }
}

