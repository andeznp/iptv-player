//! Playlist sources. A `SourceConfig` is what the user enters in the
//! "Add playlist" screen and what gets saved in the settings.

pub mod m3u;
pub mod xtream;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::http::{Http, decode_text};
use crate::model::{EpgSource, Playlist, Secret, StreamRef};
use xtream::{StreamFormat, XtreamClient, XtreamCredentials};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceConfig {
    /// Permanent id, used to key favorites and cached guide data.
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SourceKind {
    Xtream {
        /// Server addresses, tried in order until one works.
        servers: Vec<String>,
        username: String,
        password: Secret,
        #[serde(default)]
        format: StreamFormat,
    },
    M3u {
        /// http(s) URL, file:// URL, or a local file path.
        location: String,
        /// Optional XMLTV guide URL used before the one in the playlist.
        epg_url: Option<String>,
    },
}

impl SourceConfig {
    pub fn new(name: impl Into<String>, kind: SourceKind) -> Self {
        Self { id: new_id(), name: name.into(), kind }
    }
}

/// Unique enough id for a handful of user sources.
fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("src-{nanos:x}-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// What a loaded source hands back to the app.
pub struct LoadedSource {
    pub playlist: Playlist,
    /// Present when the source is (or turned out to be) an Xtream server.
    pub xtream: Option<XtreamClient>,
}

impl LoadedSource {
    /// URL for the video engine. For Xtream this uses whichever server is
    /// currently working, so failover also applies to playback.
    /// The User-Agent an Xtream panel accepted, if any.
    pub fn user_agent(&self) -> Option<&'static str> {
        self.xtream.as_ref().map(|x| x.user_agent())
    }

    pub fn play_url(&self, stream: &StreamRef) -> Option<String> {
        match stream {
            StreamRef::Url(u) => Some(u.clone()),
            StreamRef::Xtream { stream_id } => self.xtream.as_ref().map(|x| x.stream_url(*stream_id)),
        }
    }

    /// An HLS (.m3u8) URL for the stream, or None when there is no HLS form.
    /// Apple's player only plays HLS, and AirPlay hands the URL to the TV.
    pub fn hls_url(&self, stream: &StreamRef) -> Option<String> {
        match stream {
            StreamRef::Xtream { stream_id } => {
                self.xtream.as_ref().map(|x| x.stream_url_as(*stream_id, StreamFormat::Hls))
            }
            StreamRef::Url(u) => hls_form(u),
        }
    }
}

/// The HLS form of a playlist link: as is when it already is HLS, or an
/// Xtream-style `.../live/u/p/123.ts` link switched to `.m3u8`.
fn hls_form(url: &str) -> Option<String> {
    let (path, query) = match url.find(['?', '#']) {
        Some(i) => url.split_at(i),
        None => (url, ""),
    };
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".m3u8") {
        Some(url.to_string())
    } else if lower.ends_with(".ts") && lower.contains("/live/") {
        Some(format!("{}.m3u8{query}", &path[..path.len() - 3]))
    } else {
        None
    }
}

/// Load a source's live channels. Runs blocking network I/O.
pub fn load_source(http: &Http, config: &SourceConfig) -> Result<LoadedSource> {
    match &config.kind {
        SourceKind::Xtream { servers, username, password, format } => {
            let creds = XtreamCredentials {
                servers: servers.clone(),
                username: username.clone(),
                password: password.clone(),
            };
            let mut client = XtreamClient::connect(http.clone(), creds)?;
            client.format = *format;
            let mut playlist = client.load_live_playlist()?;
            playlist.name = config.name.clone();
            Ok(LoadedSource { playlist, xtream: Some(client) })
        }
        SourceKind::M3u { location, epg_url } => {
            let epg_url = epg_url.as_deref().map(str::trim).filter(|s| !s.is_empty());

            // An Xtream "get.php" link is better served by the Xtream API
            // (categories, now/next guide), so try that first.
            if let Some((creds, format)) = XtreamCredentials::from_m3u_url(location) {
                match XtreamClient::connect(http.clone(), creds).and_then(|mut c| {
                    c.format = format;
                    let p = c.load_live_playlist()?;
                    Ok((c, p))
                }) {
                    Ok((client, mut playlist)) => {
                        playlist.name = config.name.clone();
                        if let Some(epg) = epg_url {
                            playlist.epg_sources.insert(0, EpgSource::Url(epg.to_string()));
                        }
                        return Ok(LoadedSource { playlist, xtream: Some(client) });
                    }
                    // Wrong password or server down: downloading get.php won't help.
                    Err(e @ Error::Auth(_)) => return Err(e),
                    Err(e) if e.is_unreachable() => return Err(e),
                    // Server answered but not like an Xtream panel: read it as plain M3U.
                    Err(_) => {}
                }
            }
            let text = read_location(http, location)?;
            let mut playlist = m3u::parse(&text)?;
            playlist.name = config.name.clone();
            if let Some(epg) = epg_url {
                playlist.epg_sources.insert(0, EpgSource::Url(epg.to_string()));
            }
            Ok(LoadedSource { playlist, xtream: None })
        }
    }
}

/// Read an http(s) URL, file:// URL or a local file path into a string.
/// Accepts paths pasted with Explorer's "Copy as path" (surrounding quotes).
pub fn read_location(http: &Http, location: &str) -> Result<String> {
    let loc = location.trim().trim_matches('"').trim();
    if loc.is_empty() {
        return Err(Error::Config("playlist location is empty".into()));
    }
    let lower = loc.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return http.get_text(loc, &[]);
    }
    let path = if lower.starts_with("file:") {
        url::Url::parse(loc)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .ok_or_else(|| Error::Config(format!("not a valid file URL: {loc}")))?
    } else {
        std::path::PathBuf::from(loc)
    };
    let bytes = std::fs::read(&path).map_err(|source| Error::File { path: path.display().to_string(), source })?;
    Ok(decode_text(&bytes))
}

#[cfg(test)]
mod hls_tests {
    use super::hls_form;

    #[test]
    fn hls_form_of_playlist_links() {
        assert_eq!(hls_form("http://h/live/u/p/7.ts").as_deref(), Some("http://h/live/u/p/7.m3u8"));
        assert_eq!(hls_form("http://h/live/u/p/7.TS?x=1").as_deref(), Some("http://h/live/u/p/7.m3u8?x=1"));
        assert_eq!(hls_form("https://cdn/a/index.m3u8?t=1").as_deref(), Some("https://cdn/a/index.m3u8?t=1"));
        assert_eq!(hls_form("http://h/u/p/7"), None);
        assert_eq!(hls_form("http://h/movie/u/p/7.mp4"), None);
    }
}
