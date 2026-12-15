//! Data model shared by every source type and the UI.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// A password or other secret. Prints as `***` in debug output so it never
/// lands in logs. (Saving it to disk safely is the settings layer's job.)
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

impl From<&str> for Secret {
    fn from(s: &str) -> Self {
        Secret(s.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
}

/// Where a channel's video comes from. Xtream channels keep only their stream
/// id; the URL (with credentials and the currently working server) is built at
/// play time by `XtreamClient::stream_url`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum StreamRef {
    Url(String),
    Xtream { stream_id: u64 },
}

impl std::fmt::Debug for StreamRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StreamRef::Url(u) => write!(f, "Url({})", crate::http::redact_url(u)),
            StreamRef::Xtream { stream_id } => write!(f, "Xtream({stream_id})"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    /// Key that stays the same across playlist refreshes (within one source).
    /// Favorites are stored as (source id, channel id).
    pub id: String,
    pub name: String,
    /// Id of the category in `Playlist::categories`.
    pub category_id: String,
    pub logo: Option<String>,
    /// Channel id in the XMLTV guide (`tvg-id` / `epg_channel_id`).
    pub epg_id: Option<String>,
    /// Alternative name used to match guide data (`tvg-name`).
    pub epg_name: Option<String>,
    /// Channel number shown in the list, if the source gives one.
    pub number: Option<u32>,
    pub stream: StreamRef,
    /// Extra HTTP headers the stream needs (from `#EXTVLCOPT`), e.g. User-Agent.
    pub headers: Vec<(String, String)>,
    /// The server keeps past programs for catch-up playback.
    pub has_archive: bool,
    /// How many days of catch-up, when known.
    pub archive_days: Option<u32>,
}

/// A program guide to download.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum EpgSource {
    Url(String),
    /// The Xtream server's own `xmltv.php` (URL built when downloading).
    XtreamXmltv,
}

impl std::fmt::Debug for EpgSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EpgSource::Url(u) => write!(f, "Url({})", crate::http::redact_url(u)),
            EpgSource::XtreamXmltv => f.write_str("XtreamXmltv"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub categories: Vec<Category>,
    pub channels: Vec<Channel>,
    pub epg_sources: Vec<EpgSource>,
}

impl Playlist {
    /// Channel indexes grouped by category id. Build once after loading; a
    /// linear scan per category is too slow for 50k+ channel lists.
    pub fn category_index(&self) -> HashMap<String, Vec<usize>> {
        let mut map: HashMap<String, Vec<usize>> = HashMap::with_capacity(self.categories.len());
        for (i, ch) in self.channels.iter().enumerate() {
            map.entry(ch.category_id.clone()).or_default().push(i);
        }
        map
    }
}

/// One program in the guide. Times are Unix seconds (UTC).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpgEntry {
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub description: String,
}

/// Make ids unique by suffixing repeats with `#2`, `#3`...
pub(crate) fn dedupe_id(seen: &mut HashMap<String, u32>, base: String) -> String {
    let n = seen.entry(base.clone()).or_insert(0);
    *n += 1;
    if *n == 1 { base } else { format!("{base}#{n}") }
}
