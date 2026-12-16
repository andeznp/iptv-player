//! The shared core of the mobile apps, exposed to Kotlin (and later Swift)
//! through UniFFI. It owns everything that isn't screens or video: saved
//! sources, loading playlists, search, favorites, the guide and its cache.
//!
//! Every method may block (network, disk): call them off the UI thread.
//! Secrets (passwords, and M3U/EPG links, which usually carry the login) are
//! kept by the platform through [`SecretStore`], never in our files.

mod settings;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use iptv_core::epg::{self, Guide};
use iptv_core::epg_cache;
use iptv_core::http::{self, Http};
use iptv_core::model::{EpgEntry, EpgSource, Secret, StreamRef};
use iptv_core::sources::xtream::StreamFormat;
use iptv_core::sources::{LoadedSource, SourceConfig, SourceKind, load_source};
use serde::{Deserialize, Serialize};

use settings::{Settings, favorite_key};

uniffi::setup_scaffolding!();

/// Category id of the favorites list in [`PlaylistInfo::categories`].
pub const FAVORITES_ID: &str = "__favorites__";
/// Category id of the list of every channel.
pub const ALL_ID: &str = "__all__";
/// Most search results returned at once.
const SEARCH_LIMIT: usize = 300;
/// Xtream short guide answers are reused for this long.
const SHORT_EPG_MAX_AGE: Duration = Duration::from_secs(600);

// ---------------------------------------------------------------------------
// Types shared with the app

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum CoreError {
    /// Wrong username or password, expired account, or missing password.
    #[error("{message}")]
    Login { message: String },
    /// The server could not be reached.
    #[error("{message}")]
    Network { message: String },
    #[error("{message}")]
    Other { message: String },
}

impl From<iptv_core::Error> for CoreError {
    fn from(e: iptv_core::Error) -> Self {
        let message = e.to_string();
        match e {
            iptv_core::Error::Auth(_) => CoreError::Login { message },
            e if e.is_unreachable() => CoreError::Network { message },
            _ => CoreError::Other { message },
        }
    }
}

fn other(message: impl Into<String>) -> CoreError {
    CoreError::Other { message: message.into() }
}

/// The platform's secret storage (Android Keystore, iOS Keychain).
#[uniffi::export(with_foreign)]
pub trait SecretStore: Send + Sync {
    fn get(&self, key: String) -> Option<String>;
    /// Returns true when the secret is safely stored.
    fn set(&self, key: String, value: String) -> bool;
    fn delete(&self, key: String);
}

/// What the "add / edit playlist" screen edits.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SourceForm {
    /// None for a new source.
    pub id: Option<String>,
    pub name: String,
    pub kind: SourceFormKind,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SourceFormKind {
    Xtream {
        /// Tried in order until one works.
        servers: Vec<String>,
        username: String,
        /// Empty when editing means "keep the saved password".
        /// [`IptvCore::source_form`] returns the saved one (from the secret
        /// store) so the owner can check what they typed.
        password: String,
        /// Ask for HLS (.m3u8) streams instead of MPEG-TS.
        hls: bool,
    },
    M3u {
        /// http(s) link, or a file in the app's storage: its full path, or
        /// its path inside `data_dir` (iOS moves the app's folder on updates,
        /// so the iPhone app saves `playlists/<file>`).
        location: String,
        epg_url: Option<String>,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub is_xtream: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CategoryInfo {
    pub id: String,
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PlaylistInfo {
    pub source_id: String,
    pub name: String,
    pub channel_count: u32,
    /// Favorites and "All channels" first, then the source's categories.
    pub categories: Vec<CategoryInfo>,
    /// The channel played last time on this source.
    pub last_channel: Option<u32>,
    pub has_guide: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ChannelInfo {
    /// Position in the loaded playlist; pass it back to other calls.
    pub index: u32,
    pub name: String,
    pub logo: Option<String>,
    pub number: Option<u32>,
    pub favorite: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct StreamInfo {
    pub index: u32,
    pub channel_name: String,
    pub url: String,
    pub user_agent: String,
    pub referrer: Option<String>,
    pub headers: Vec<HttpHeader>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Program {
    /// Unix seconds.
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub description: String,
}

impl From<&EpgEntry> for Program {
    fn from(e: &EpgEntry) -> Self {
        Program { start: e.start, stop: e.stop, title: e.title.clone(), description: e.description.clone() }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NowNext {
    pub index: u32,
    pub now: Option<Program>,
    pub next: Option<Program>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct GuideInfo {
    /// Playlist channels that have guide data.
    pub matched: u32,
    pub channels: u32,
    pub programs: u32,
}

// ---------------------------------------------------------------------------
// Secrets kept per source

/// Everything about a source that may contain the login. Stored as one JSON
/// value per source in the platform's secret store.
#[derive(Debug, Default, Serialize, Deserialize)]
struct SourceSecrets {
    #[serde(default)]
    password: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    epg_url: Option<String>,
}

fn take_secrets(cfg: &mut SourceConfig) -> SourceSecrets {
    match &mut cfg.kind {
        SourceKind::Xtream { password, .. } => {
            SourceSecrets { password: std::mem::take(password).0, ..Default::default() }
        }
        SourceKind::M3u { location, epg_url } => SourceSecrets {
            location: std::mem::take(location),
            epg_url: epg_url.take(),
            ..Default::default()
        },
    }
}

fn put_secrets(cfg: &mut SourceConfig, s: SourceSecrets) {
    match &mut cfg.kind {
        SourceKind::Xtream { password, .. } => *password = Secret(s.password),
        SourceKind::M3u { location, epg_url } => {
            *location = s.location;
            *epg_url = s.epg_url;
        }
    }
}

// ---------------------------------------------------------------------------
// The core

struct Loaded {
    source_id: String,
    src: LoadedSource,
    /// Channel indexes per category id.
    by_category: HashMap<String, Vec<usize>>,
    /// Lowercased channel names, for search.
    names_lower: Vec<String>,
    guide: Mutex<Option<MatchedGuide>>,
    short_epg: Mutex<HashMap<u64, (Instant, Vec<EpgEntry>)>>,
}

struct MatchedGuide {
    guide: Guide,
    /// Guide channel for each playlist channel.
    map: Vec<Option<u32>>,
}

impl MatchedGuide {
    fn programs(&self, index: usize) -> &[EpgEntry] {
        match self.map.get(index).copied().flatten() {
            Some(g) => self.guide.programs.get(g as usize).map_or(&[], Vec::as_slice),
            None => &[],
        }
    }
}

impl Loaded {
    /// HTTP client that identifies like the client the panel accepted.
    fn http(&self) -> Http {
        let ua = self.src.user_agent().unwrap_or(http::DEFAULT_USER_AGENT);
        Http::new(ua, Duration::from_secs(8), http::DEFAULT_TIMEOUT)
    }

    fn guide_urls(&self) -> Vec<String> {
        self.src
            .playlist
            .epg_sources
            .iter()
            .filter_map(|s| match s {
                EpgSource::Url(u) => Some(u.clone()),
                EpgSource::XtreamXmltv => self.src.xtream.as_ref().map(|x| x.xmltv_url()),
            })
            .collect()
    }

    fn stream_id(&self, index: usize) -> Option<u64> {
        match self.src.playlist.channels.get(index)?.stream {
            StreamRef::Xtream { stream_id } => Some(stream_id),
            StreamRef::Url(_) => None,
        }
    }
}

#[derive(uniffi::Object)]
pub struct IptvCore {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
    settings: Mutex<Settings>,
    loaded: Mutex<Option<Arc<Loaded>>>,
    /// Bumped by every `load`; only the newest load is installed.
    load_generation: AtomicU64,
    /// One guide download at a time (they can be 100 MB).
    guide_lock: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[uniffi::export]
impl IptvCore {
    /// `data_dir`: private app storage for settings (backed-up is fine, it
    /// holds no secrets). `cache_dir`: storage for the guide cache.
    #[uniffi::constructor]
    pub fn new(data_dir: String, cache_dir: String, secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        let data_dir = PathBuf::from(data_dir);
        let settings = Settings::load(&data_dir);
        Arc::new(Self {
            data_dir,
            cache_dir: PathBuf::from(cache_dir),
            secrets,
            settings: Mutex::new(settings),
            loaded: Mutex::new(None),
            load_generation: AtomicU64::new(0),
            guide_lock: Mutex::new(()),
        })
    }

    // ----- sources -----

    pub fn sources(&self) -> Vec<SourceInfo> {
        lock(&self.settings)
            .sources
            .iter()
            .map(|s| SourceInfo {
                id: s.id.clone(),
                name: s.name.clone(),
                is_xtream: matches!(s.kind, SourceKind::Xtream { .. }),
            })
            .collect()
    }

    pub fn active_source(&self) -> Option<String> {
        let s = lock(&self.settings);
        s.active_source
            .clone()
            .filter(|id| s.sources.iter().any(|x| &x.id == id))
            .or_else(|| s.sources.first().map(|x| x.id.clone()))
    }

    /// The saved source for the edit screen, including the saved password and
    /// links (read from the secret store; never written to a file or log).
    pub fn source_form(&self, id: String) -> Option<SourceForm> {
        let cfg = lock(&self.settings).sources.iter().find(|s| s.id == id).cloned()?;
        let secrets = self.read_secrets(&id);
        Some(SourceForm {
            id: Some(cfg.id),
            name: cfg.name,
            kind: match cfg.kind {
                SourceKind::Xtream { servers, username, format, .. } => SourceFormKind::Xtream {
                    servers,
                    username,
                    password: secrets.password,
                    hls: format == StreamFormat::Hls,
                },
                SourceKind::M3u { .. } => {
                    SourceFormKind::M3u { location: secrets.location, epg_url: secrets.epg_url }
                }
            },
        })
    }

    /// Add or update a source and make it the active one. Returns its id.
    pub fn save_source(&self, form: SourceForm) -> Result<String, CoreError> {
        let name = form.name.trim().to_string();
        let cfg = match form.kind {
            SourceFormKind::Xtream { servers, username, password, hls } => {
                let servers: Vec<String> =
                    servers.iter().filter_map(|s| iptv_core::sources::xtream::normalize_server(s)).collect();
                if servers.is_empty() {
                    return Err(other("Enter the server address."));
                }
                let username = username.trim().to_string();
                if username.is_empty() {
                    return Err(other("Enter the username."));
                }
                SourceKind::Xtream {
                    servers,
                    username,
                    password: Secret(password),
                    format: if hls { StreamFormat::Hls } else { StreamFormat::Ts },
                }
            }
            SourceFormKind::M3u { location, epg_url } => {
                let location = location.trim().to_string();
                if location.is_empty() {
                    return Err(other("Enter the playlist link."));
                }
                // Only web links, or files the app copied into its own storage
                // (anything else would end up in an error message as a "path").
                if !is_web_link(&location) && !self.is_app_file(&location) {
                    return Err(other("The playlist link must start with http:// or https://."));
                }
                let epg_url = epg_url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
                if epg_url.as_deref().is_some_and(|u| !is_web_link(u)) {
                    return Err(other("The TV guide link must start with http:// or https://."));
                }
                SourceKind::M3u { location, epg_url }
            }
        };
        let id = match &form.id {
            Some(id) => id.clone(),
            None => SourceConfig::new("", cfg.clone()).id,
        };
        // The file never holds secrets: they move to the platform's store.
        let mut stored = SourceConfig { id: id.clone(), name, kind: cfg };
        let mut new_secrets = take_secrets(&mut stored);
        if let SourceKind::Xtream { .. } = stored.kind {
            if new_secrets.password.is_empty() {
                // Editing without retyping the password keeps the saved one.
                new_secrets.password = self.read_secrets(&id).password;
            }
            if new_secrets.password.is_empty() {
                return Err(other("Enter the password."));
            }
        }
        let blob = serde_json::to_string(&new_secrets).map_err(|e| other(e.to_string()))?;
        if !self.secrets.set(id.clone(), blob) {
            return Err(other("The password could not be stored safely on this device."));
        }
        if stored.name.is_empty() {
            stored.name = "Playlist".into();
        }
        let mut s = lock(&self.settings);
        match s.sources.iter_mut().find(|x| x.id == id) {
            Some(existing) => *existing = stored,
            None => s.sources.push(stored),
        }
        s.active_source = Some(id.clone());
        s.save(&self.data_dir).map_err(other)?;
        drop(s);
        // A changed source must be loaded again.
        let mut loaded = lock(&self.loaded);
        if loaded.as_ref().is_some_and(|l| l.source_id == id) {
            *loaded = None;
        }
        Ok(id)
    }

    pub fn remove_source(&self, id: String) -> Result<(), CoreError> {
        let mut s = lock(&self.settings);
        s.sources.retain(|x| x.id != id);
        let prefix = format!("{id}/");
        s.favorites.retain(|f| !f.starts_with(&prefix));
        s.last_channel.retain(|(src, _)| src != &id);
        if s.active_source.as_deref() == Some(id.as_str()) {
            s.active_source = s.sources.first().map(|x| x.id.clone());
        }
        s.save(&self.data_dir).map_err(other)?;
        drop(s);
        self.secrets.delete(id.clone());
        epg_cache::remove_cache(&self.epg_dir(), &id);
        let mut loaded = lock(&self.loaded);
        if loaded.as_ref().is_some_and(|l| l.source_id == id) {
            *loaded = None;
        }
        Ok(())
    }

    // ----- playlist -----

    /// Log in and download the source's channel list, and make it active.
    pub fn load(&self, source_id: String) -> Result<PlaylistInfo, CoreError> {
        let generation = self.load_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let mut cfg = lock(&self.settings)
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .cloned()
            .ok_or_else(|| other("This playlist no longer exists."))?;
        put_secrets(&mut cfg, self.read_secrets(&source_id));
        if let SourceKind::M3u { location, .. } = &mut cfg.kind
            && !location.is_empty()
            && !is_web_link(location)
            && Path::new(location.as_str()).is_relative()
        {
            *location = self.data_dir.join(location.as_str()).display().to_string();
        }
        match &cfg.kind {
            SourceKind::Xtream { password, .. } if password.0.is_empty() => {
                return Err(CoreError::Login { message: "The password is missing. Edit the playlist and enter it again.".into() });
            }
            SourceKind::M3u { location, .. } if location.is_empty() => {
                return Err(other("The playlist link is missing. Edit the playlist and enter it again."));
            }
            _ => {}
        }
        let src = load_source(&Http::default(), &cfg)?;
        let by_category = src.playlist.category_index();
        let names_lower = src.playlist.channels.iter().map(|c| c.name.to_lowercase()).collect();
        let loaded = Arc::new(Loaded {
            source_id: source_id.clone(),
            src,
            by_category,
            names_lower,
            guide: Mutex::new(None),
            short_epg: Mutex::new(HashMap::new()),
        });
        // Another playlist was asked for while this one loaded: drop this one.
        let mut current = lock(&self.loaded);
        if self.load_generation.load(Ordering::SeqCst) != generation {
            return Err(other("Another playlist was opened."));
        }
        let info = {
            let mut s = lock(&self.settings);
            s.active_source = Some(source_id.clone());
            let _ = s.save(&self.data_dir);
            self.playlist_info(&loaded, &s)
        };
        *current = Some(loaded);
        Ok(info)
    }

    /// Summary of the loaded playlist (favorite counts change as you go).
    pub fn playlist(&self) -> Option<PlaylistInfo> {
        let l = self.current()?;
        let s = lock(&self.settings);
        Some(self.playlist_info(&l, &s))
    }

    /// Channels of a category ([`FAVORITES_ID`], [`ALL_ID`] or a source category).
    pub fn channels(&self, category_id: String) -> Vec<ChannelInfo> {
        let Some(l) = self.current() else { return Vec::new() };
        let s = lock(&self.settings);
        let indexes: Vec<usize> = match category_id.as_str() {
            FAVORITES_ID => favorite_indexes(&l, &s),
            ALL_ID => (0..l.src.playlist.channels.len()).collect(),
            id => l.by_category.get(id).cloned().unwrap_or_default(),
        };
        indexes.into_iter().filter_map(|i| channel_info(&l, &s, i)).collect()
    }

    /// Channels whose name contains every word of `query` (any case).
    pub fn search(&self, query: String) -> Vec<ChannelInfo> {
        let Some(l) = self.current() else { return Vec::new() };
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let s = lock(&self.settings);
        l.names_lower
            .iter()
            .enumerate()
            .filter(|(_, n)| words.iter().all(|w| n.contains(w.as_str())))
            .take(SEARCH_LIMIT)
            .filter_map(|(i, _)| channel_info(&l, &s, i))
            .collect()
    }

    pub fn channel(&self, index: u32) -> Option<ChannelInfo> {
        let l = self.current()?;
        let s = lock(&self.settings);
        channel_info(&l, &s, index as usize)
    }

    /// Returns the new state.
    pub fn toggle_favorite(&self, index: u32) -> bool {
        let Some(l) = self.current() else { return false };
        let Some(ch) = l.src.playlist.channels.get(index as usize) else { return false };
        let key = favorite_key(&l.source_id, &ch.id);
        let mut s = lock(&self.settings);
        let now_fav = if let Some(pos) = s.favorites.iter().position(|f| f == &key) {
            s.favorites.remove(pos);
            false
        } else {
            s.favorites.push(key);
            true
        };
        let _ = s.save(&self.data_dir);
        now_fav
    }

    /// What the player needs to open a channel. Remembers it as the last one.
    pub fn stream(&self, index: u32) -> Option<StreamInfo> {
        let l = self.current()?;
        let ch = l.src.playlist.channels.get(index as usize)?;
        let url = l.src.play_url(&ch.stream)?;
        let mut user_agent = l.src.user_agent().unwrap_or(http::DEFAULT_USER_AGENT).to_string();
        let mut referrer = None;
        let mut headers = Vec::new();
        for (k, v) in &ch.headers {
            if k.eq_ignore_ascii_case("user-agent") {
                user_agent = v.clone();
            } else if k.eq_ignore_ascii_case("referer") {
                referrer = Some(v.clone());
            } else {
                headers.push(HttpHeader { name: k.clone(), value: v.clone() });
            }
        }
        {
            let mut s = lock(&self.settings);
            s.set_last_channel(&l.source_id, &ch.id);
            let _ = s.save(&self.data_dir);
        }
        Some(StreamInfo { index, channel_name: ch.name.clone(), url, user_agent, referrer, headers })
    }

    /// HLS link for channel `index`, for Apple's player while AirPlay sends
    /// the video to a TV (the TV opens the link itself). None when the
    /// channel has no HLS form; the app then plays it the usual way.
    pub fn airplay_url(&self, index: u32) -> Option<String> {
        let l = self.current()?;
        let ch = l.src.playlist.channels.get(index as usize)?;
        l.src.hls_url(&ch.stream)
    }

    /// Switch to the next Xtream server after playback failed. Returns false
    /// when there is no other server to try.
    pub fn next_server(&self) -> bool {
        let Some(l) = self.current() else { return false };
        match &l.src.xtream {
            Some(x) if x.credentials().servers.len() > 1 => {
                x.rotate_server();
                true
            }
            _ => false,
        }
    }

    // ----- guide -----

    /// Download (or read from the 12-hour cache) and match the guide.
    pub fn load_guide(&self, force: bool) -> Result<GuideInfo, CoreError> {
        let _one_at_a_time = lock(&self.guide_lock);
        let l = self.current().ok_or_else(|| other("No playlist is loaded."))?;
        // A load that waited behind another just reads the fresh cache.
        if lock(&l.guide).is_some() && !force {
            let g = lock(&l.guide);
            let m = g.as_ref().unwrap();
            return Ok(GuideInfo {
                matched: m.map.iter().filter(|x| x.is_some()).count() as u32,
                channels: m.map.len() as u32,
                programs: m.guide.program_count() as u32,
            });
        }
        let urls = l.guide_urls();
        if urls.is_empty() {
            return Ok(GuideInfo { matched: 0, channels: l.src.playlist.channels.len() as u32, programs: 0 });
        }
        let guide = epg_cache::fetch_guide(&l.http(), &self.epg_dir(), &l.source_id, &urls, force)
            .map_err(|message| CoreError::Network { message })?;
        let map: Vec<Option<u32>> =
            l.src.playlist.channels.iter().map(|c| guide.find(c).map(|i| i as u32)).collect();
        let info = GuideInfo {
            matched: map.iter().filter(|m| m.is_some()).count() as u32,
            channels: map.len() as u32,
            programs: guide.program_count() as u32,
        };
        *lock(&l.guide) = Some(MatchedGuide { guide, map });
        Ok(info)
    }

    /// Now and next for each channel, from what's already loaded (no network).
    pub fn now_next(&self, indexes: Vec<u32>, now: i64) -> Vec<NowNext> {
        let Some(l) = self.current() else { return Vec::new() };
        let guide = lock(&l.guide);
        let short = lock(&l.short_epg);
        indexes
            .into_iter()
            .map(|index| {
                let i = index as usize;
                let mut list = guide.as_ref().map_or(&[][..], |g| g.programs(i));
                if list.is_empty()
                    && let Some((_, s)) = l.stream_id(i).and_then(|id| short.get(&id))
                {
                    list = s;
                }
                let (n, x) = epg::now_next(list, now);
                NowNext { index, now: n.map(Program::from), next: x.map(Program::from) }
            })
            .collect()
    }

    /// Programs of one channel between `from` and `to` (Unix seconds). Uses
    /// the Xtream short guide (network) when the full guide has nothing.
    pub fn programs(&self, index: u32, from: i64, to: i64) -> Vec<Program> {
        let Some(l) = self.current() else { return Vec::new() };
        let i = index as usize;
        {
            let guide = lock(&l.guide);
            if let Some(g) = guide.as_ref() {
                let list = g.programs(i);
                if !list.is_empty() {
                    return epg::in_range(list, from, to).iter().map(Program::from).collect();
                }
            }
        }
        let list = self.short_epg(&l, i);
        epg::in_range(&list, from, to).iter().map(Program::from).collect()
    }

    // ----- preferences -----

    /// "system", "light" or "dark".
    pub fn theme(&self) -> String {
        let t = lock(&self.settings).theme.clone();
        if t.is_empty() { "system".into() } else { t }
    }

    pub fn set_theme(&self, theme: String) {
        let mut s = lock(&self.settings);
        s.theme = theme;
        let _ = s.save(&self.data_dir);
    }
}

impl IptvCore {
    fn current(&self) -> Option<Arc<Loaded>> {
        lock(&self.loaded).clone()
    }

    /// A playlist file inside the app's storage (full path, or relative to it).
    fn is_app_file(&self, location: &str) -> bool {
        let p = Path::new(location);
        if p.is_relative() {
            // Only the app's own playlists folder (a typed link like
            // "host:8080/get.php?..." must not count as a file).
            location.starts_with("playlists/")
                && p.components().all(|c| matches!(c, std::path::Component::Normal(_)))
        } else {
            p.starts_with(&self.data_dir)
        }
    }

    fn epg_dir(&self) -> PathBuf {
        self.cache_dir.join("epg")
    }

    fn read_secrets(&self, id: &str) -> SourceSecrets {
        self.secrets
            .get(id.to_string())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn playlist_info(&self, l: &Loaded, s: &Settings) -> PlaylistInfo {
        let p = &l.src.playlist;
        let mut categories = vec![
            CategoryInfo { id: FAVORITES_ID.into(), name: "Favorites".into(), count: favorite_indexes(l, s).len() as u32 },
            CategoryInfo { id: ALL_ID.into(), name: "All channels".into(), count: p.channels.len() as u32 },
        ];
        categories.extend(p.categories.iter().filter_map(|c| {
            let n = l.by_category.get(&c.id).map_or(0, Vec::len);
            (n > 0).then(|| CategoryInfo { id: c.id.clone(), name: c.name.clone(), count: n as u32 })
        }));
        let last_channel = s
            .last_channel(&l.source_id)
            .and_then(|id| p.channels.iter().position(|c| c.id == id))
            .map(|i| i as u32);
        PlaylistInfo {
            source_id: l.source_id.clone(),
            name: p.name.clone(),
            channel_count: p.channels.len() as u32,
            categories,
            last_channel,
            has_guide: !l.guide_urls().is_empty() || l.src.xtream.is_some(),
        }
    }

    /// Xtream's per-channel guide, cached for a few minutes.
    fn short_epg(&self, l: &Loaded, index: usize) -> Vec<EpgEntry> {
        let (Some(x), Some(stream_id)) = (&l.src.xtream, l.stream_id(index)) else { return Vec::new() };
        if let Some((at, list)) = lock(&l.short_epg).get(&stream_id)
            && at.elapsed() < SHORT_EPG_MAX_AGE
        {
            return list.clone();
        }
        let list = x.short_epg(stream_id, 8).unwrap_or_default();
        lock(&l.short_epg).insert(stream_id, (Instant::now(), list.clone()));
        list
    }
}

fn is_web_link(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://")) && l.len() > 8
}

fn favorite_indexes(l: &Loaded, s: &Settings) -> Vec<usize> {
    // In the order they were added.
    let pos: HashMap<&str, usize> =
        l.src.playlist.channels.iter().enumerate().map(|(i, c)| (c.id.as_str(), i)).collect();
    let prefix = format!("{}/", l.source_id);
    s.favorites
        .iter()
        .filter_map(|f| f.strip_prefix(&prefix))
        .filter_map(|id| pos.get(id).copied())
        .collect()
}

fn channel_info(l: &Loaded, s: &Settings, i: usize) -> Option<ChannelInfo> {
    let c = l.src.playlist.channels.get(i)?;
    let key = favorite_key(&l.source_id, &c.id);
    Some(ChannelInfo {
        index: i as u32,
        name: c.name.clone(),
        logo: c.logo.clone(),
        number: c.number,
        favorite: s.favorites.iter().any(|f| f == &key),
    })
}

#[cfg(test)]
mod tests;
