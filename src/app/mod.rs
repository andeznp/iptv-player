//! The main window: playlists, categories, channel list and video.

mod guide;
pub mod settings;
mod source_dialog;

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Key, RichText};

use iptv_player::http::Http;
use iptv_player::model::{Channel, EpgEntry, EpgSource, StreamRef};
use iptv_player::sources::{LoadedSource, load_source};

use crate::player::{Player, PlayerEvent, PlayerState};
use settings::{Settings, favorite_key};
use source_dialog::{DialogResult, SourceDialog};

const ROW_HEIGHT: f32 = 24.0;
/// How many times a live stream is restarted automatically after it drops.
const MAX_AUTO_RETRIES: u32 = 3;

#[allow(clippy::large_enum_variant)]
enum BgMsg {
    SourceLoaded { source_id: String, result: Result<LoadedSource, String> },
    GuideLoaded { source_id: String, result: Result<iptv_player::epg::Guide, String> },
    ShortEpg { source_id: String, stream_id: u64, list: Vec<EpgEntry> },
}

#[derive(Clone, PartialEq)]
enum CategorySel {
    All,
    Favorites,
    Id(String),
}

/// A loaded source plus lookup tables for fast UI.
struct Loaded {
    source_id: String,
    src: LoadedSource,
    by_category: HashMap<String, Vec<usize>>,
    by_id: HashMap<String, usize>,
    /// Lowercased channel names, for fast search.
    names_lower: Vec<String>,
}

struct Playing {
    index: usize,
    /// When the current connection attempt started.
    started: Instant,
    /// Generation of the player load for this attempt (0 = not sent yet).
    generation: u64,
    /// Server switches tried for this channel (Xtream failover).
    server_attempts: usize,
    /// Server that was active when the channel was picked.
    first_server: Option<usize>,
    /// Restarts after the stream dropped.
    retries: u32,
    /// When the stream last started playing.
    loaded_at: Option<Instant>,
    /// A reconnect is scheduled for this time (backoff after a drop).
    retry_at: Option<Instant>,
}

impl Playing {
    fn loaded(&self) -> bool {
        self.loaded_at.is_some()
    }
}

pub struct App {
    settings: Settings,
    http: Http,
    player: Option<Player>,
    player_error: Option<String>,
    /// One-off message shown in a small window (e.g. unreadable settings).
    notice: Option<String>,
    tx: Sender<BgMsg>,
    rx: Receiver<BgMsg>,

    loaded: Option<Loaded>,
    loading: Option<String>,
    load_error: Option<String>,

    category: CategorySel,
    category_filter: String,
    search: String,
    /// Channel indexes currently listed (category + search applied).
    visible: Vec<usize>,
    visible_dirty: bool,
    scroll_to_playing: bool,

    playing: Option<Playing>,
    play_error: Option<String>,
    last_log: Option<String>,

    dialog: Option<SourceDialog>,
    confirm_remove: Option<String>,
    fullscreen: bool,
    /// When we last asked the window to change full screen (it takes a few frames).
    fullscreen_asked: Option<Instant>,
    last_pointer_move: Instant,
    /// A channel was picked before the video renderer was ready.
    pending_start: bool,
    /// Resume the last channel when the first playlist loads.
    startup_resume: bool,

    guide: Option<guide::GuideState>,
    /// Source id whose guide is downloading.
    guide_loading: Option<String>,
    guide_error: Option<String>,
    /// A guide (re)load was requested; `true` = ignore the cache.
    guide_wanted: Option<bool>,
    /// Now/next fetched from the Xtream API for channels missing from the guide.
    /// Keyed by stream id, with when it was fetched.
    short_epg: HashMap<u64, (Instant, Vec<EpgEntry>)>,
    short_epg_pending: HashSet<u64>,
    /// Another guide load was asked for while one was running (`true` = force).
    guide_reload_after: Option<bool>,
    show_guide: bool,
    guide_from: i64,
    guide_scroll_to_playing: bool,
    /// Channel step (Up/Down) waiting to be played, so holding a key doesn't
    /// open a stream for every channel it passes.
    pending_step: Option<(usize, Instant)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fallback_fonts(&cc.egui_ctx);
        let (settings, settings_notice) = Settings::load();
        cc.egui_ctx.set_theme(theme_preference(&settings.theme));
        let gl_renderer = cc
            .gl
            .as_ref()
            .map(|gl| unsafe {
                use eframe::glow::HasContext;
                gl.get_parameter_string(eframe::glow::RENDERER)
            })
            .unwrap_or_default();
        let (player, player_error) = match cc.get_proc_address.clone() {
            Some(gpa) => match Player::new(&cc.egui_ctx, gpa, &gl_renderer, &settings.user_agent, settings.volume, settings.muted) {
                Ok(p) => (Some(p), None),
                Err(e) => (None, Some(e)),
            },
            None => (None, Some("OpenGL is not available, so video can't be shown.".into())),
        };

        let (tx, rx) = channel();
        let mut app = Self {
            settings,
            http: Http::default(),
            player,
            player_error,
            notice: settings_notice,
            tx,
            rx,
            loaded: None,
            loading: None,
            load_error: None,
            category: CategorySel::All,
            category_filter: String::new(),
            search: String::new(),
            visible: Vec::new(),
            visible_dirty: true,
            scroll_to_playing: false,
            playing: None,
            play_error: None,
            last_log: None,
            dialog: None,
            confirm_remove: None,
            fullscreen: false,
            fullscreen_asked: None,
            last_pointer_move: Instant::now(),
            pending_start: false,
            startup_resume: true,
            guide: None,
            guide_loading: None,
            guide_error: None,
            guide_wanted: None,
            short_epg: HashMap::new(),
            short_epg_pending: HashSet::new(),
            guide_reload_after: None,
            show_guide: false,
            guide_from: guide::default_from(chrono::Utc::now().timestamp()),
            guide_scroll_to_playing: false,
            pending_step: None,
        };
        let start = app
            .settings
            .active_source
            .clone()
            .filter(|id| app.settings.source(id).is_some())
            .or_else(|| app.settings.sources.first().map(|s| s.id.clone()));
        match start {
            Some(id) => app.load(&id, &cc.egui_ctx),
            None => app.dialog = Some(SourceDialog::new_source()),
        }
        app
    }

    fn save_settings(&self) {
        if let Err(e) = self.settings.save() {
            eprintln!("could not save settings: {e}");
        }
    }

    // ---------------------------------------------------------------- loading

    fn load(&mut self, source_id: &str, ctx: &egui::Context) {
        let Some(cfg) = self.settings.source(source_id).cloned() else { return };
        self.loading = Some(source_id.to_string());
        self.load_error = None;
        let tx = self.tx.clone();
        let http = self.http.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = load_source(&http, &cfg).map_err(|e| e.to_string());
            let _ = tx.send(BgMsg::SourceLoaded { source_id: cfg.id.clone(), result });
            ctx.request_repaint();
        });
    }

    fn handle_bg(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                BgMsg::SourceLoaded { source_id, result } => {
                    if self.loading.as_deref() != Some(&source_id) {
                        continue; // superseded by another load
                    }
                    self.loading = None;
                    match result {
                        Ok(src) => self.install_source(source_id, src),
                        Err(e) => {
                            self.load_error = Some(e);
                            // Select it anyway, so Edit and Reload work on the failing playlist.
                            if self.settings.active_source.as_deref() != Some(&source_id) {
                                self.settings.active_source = Some(source_id);
                                self.save_settings();
                            }
                        }
                    }
                }
                BgMsg::GuideLoaded { source_id, result } => {
                    if self.guide_loading.as_deref() != Some(&source_id) {
                        continue;
                    }
                    self.guide_loading = None;
                    if let Some(force) = self.guide_reload_after.take() {
                        self.guide_wanted = Some(force);
                    }
                    let Some(l) = self.loaded.as_ref().filter(|l| l.source_id == source_id) else { continue };
                    match result {
                        Ok(g) => {
                            self.guide = Some(guide::GuideState::new(source_id, g, &l.src.playlist));
                            self.guide_error = None;
                        }
                        Err(e) => self.guide_error = Some(e),
                    }
                }
                BgMsg::ShortEpg { source_id, stream_id, list } => {
                    if self.loaded.as_ref().is_some_and(|l| l.source_id == source_id) {
                        self.short_epg_pending.remove(&stream_id);
                        self.short_epg.insert(stream_id, (Instant::now(), list));
                    }
                }
            }
        }
    }

    fn install_source(&mut self, source_id: String, src: LoadedSource) {
        let same_source = self.loaded.as_ref().is_some_and(|l| l.source_id == source_id);
        let playing_id = self.playing_channel().map(|c| c.id.clone());
        let by_category = src.playlist.category_index();
        let by_id = src.playlist.channels.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
        let names_lower = src.playlist.channels.iter().map(|c| c.name.to_lowercase()).collect();
        self.loaded = Some(Loaded { source_id: source_id.clone(), src, by_category, by_id, names_lower });
        self.load_error = None;
        if self.settings.active_source.as_deref() != Some(&source_id) {
            self.settings.active_source = Some(source_id);
            self.save_settings();
        }
        if same_source {
            // Reload: keep the current channel selected (its index may have moved).
            if let (Some(p), Some(id)) = (self.playing.as_mut(), playing_id) {
                match self.loaded.as_ref().and_then(|l| l.by_id.get(&id)) {
                    Some(&i) => p.index = i,
                    None => self.stop(),
                }
            }
            // Reload also refreshes the guide (from cache when it's recent).
            self.guide_wanted = Some(false);
            // Channel indexes changed: re-match the guide we already have.
            if let (Some(g), Some(l)) = (&self.guide, &self.loaded) {
                self.guide = Some(g.rematch(&l.src.playlist));
            }
        } else {
            self.stop();
            self.category = CategorySel::All;
            self.guide = None;
            self.guide_error = None;
            self.short_epg.clear();
            self.short_epg_pending.clear();
            self.guide_reload_after = None;
            self.guide_wanted = Some(false);
            // Resume the last channel only at start-up, not on a manual switch.
            if std::mem::take(&mut self.startup_resume) && self.settings.resume_last_channel {
                let key = self.settings.last_channel.clone().unwrap_or_default();
                let found = self.loaded.as_ref().and_then(|l| {
                    let id = key.strip_prefix(&format!("{}/", l.source_id))?;
                    l.by_id.get(id).copied()
                });
                if let Some(i) = found {
                    self.play(i);
                    self.scroll_to_playing = true;
                }
            }
        }
        // Rebuild now so a key press in this same frame indexes the new list.
        self.rebuild_visible();
    }

    fn load_guide(&mut self, ctx: &egui::Context, force: bool) {
        let Some(l) = &self.loaded else { return };
        if self.guide_loading.as_deref() == Some(&l.source_id) {
            // One download at a time; run again when this one is done.
            self.guide_reload_after = Some(force || self.guide_reload_after == Some(true));
            return;
        }
        let urls: Vec<String> = l
            .src
            .playlist
            .epg_sources
            .iter()
            .filter_map(|s| match s {
                EpgSource::Url(u) => Some(u.clone()),
                EpgSource::XtreamXmltv => l.src.xtream.as_ref().map(|x| x.xmltv_url()),
            })
            .collect();
        if urls.is_empty() {
            self.guide_loading = None;
            return;
        }
        let source_id = l.source_id.clone();
        self.guide_loading = Some(source_id.clone());
        let http = match l.src.user_agent() {
            Some(ua) if ua != iptv_player::http::DEFAULT_USER_AGENT => {
                Http::new(ua, Duration::from_secs(8), iptv_player::http::DEFAULT_TIMEOUT)
            }
            _ => self.http.clone(),
        };
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = guide::fetch_guide(&http, &source_id, &urls, force);
            let _ = tx.send(BgMsg::GuideLoaded { source_id, result });
            ctx.request_repaint();
        });
    }

    fn toggle_guide(&mut self) {
        self.show_guide = !self.show_guide;
        if self.show_guide {
            self.guide_scroll_to_playing = true;
            self.guide_from = guide::default_from(chrono::Utc::now().timestamp());
        }
    }

    /// Guide programs for a channel: the XMLTV guide, or now/next from the
    /// Xtream API when the guide doesn't cover it.
    fn programs_for(&self, index: usize) -> &[EpgEntry] {
        let full = self.guide.as_ref().map_or(&[][..], |g| g.programs(index));
        let short = match self.channel(index).map(|c| &c.stream) {
            Some(StreamRef::Xtream { stream_id }) => self.short_epg.get(stream_id).map_or(&[][..], |(_, l)| l.as_slice()),
            _ => &[],
        };
        if short.is_empty() {
            return full;
        }
        // Prefer the full guide unless it has nothing on right now.
        let now = chrono::Utc::now().timestamp();
        if iptv_player::epg::now_next(full, now).0.is_some() || iptv_player::epg::now_next(short, now).0.is_none() && !full.is_empty() {
            full
        } else {
            short
        }
    }

    /// Fetch now/next from the Xtream API for the playing channel if the
    /// guide has nothing for it.
    fn ensure_short_epg(&mut self, ctx: &egui::Context) {
        if self.guide_loading.is_some() {
            return; // wait for the full guide first
        }
        let Some(index) = self.playing.as_ref().map(|p| p.index) else { return };
        let now = chrono::Utc::now().timestamp();
        let has_current = iptv_player::epg::now_next(self.programs_for(index), now).0.is_some();
        let Some(StreamRef::Xtream { stream_id }) = self.channel(index).map(|c| c.stream.clone()) else { return };
        if has_current || self.short_epg_pending.contains(&stream_id) {
            return;
        }
        // Ask at most every 10 minutes per channel, whatever the answer was.
        if self.short_epg.get(&stream_id).is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(600)) {
            return;
        }
        let (Some(l), Some(x)) = (&self.loaded, self.xtream()) else { return };
        let (x, source_id, tx, ctx) = (x.clone(), l.source_id.clone(), self.tx.clone(), ctx.clone());
        self.short_epg_pending.insert(stream_id);
        std::thread::spawn(move || {
            let list = x.short_epg(stream_id, 8).unwrap_or_default();
            let _ = tx.send(BgMsg::ShortEpg { source_id, stream_id, list });
            ctx.request_repaint();
        });
    }

    // --------------------------------------------------------------- playback

    fn channel(&self, index: usize) -> Option<&Channel> {
        self.loaded.as_ref()?.src.playlist.channels.get(index)
    }

    fn playing_channel(&self) -> Option<&Channel> {
        self.channel(self.playing.as_ref()?.index)
    }

    fn play(&mut self, index: usize) {
        let first_server = self.xtream().map(|x| x.active_index());
        self.playing = Some(Playing {
            index,
            started: Instant::now(),
            generation: 0,
            server_attempts: 0,
            first_server,
            retries: 0,
            loaded_at: None,
            retry_at: None,
        });
        self.play_error = None;
        self.last_log = None;
        if let Some(l) = &self.loaded
            && let Some(ch) = l.src.playlist.channels.get(index) {
                self.settings.last_channel = Some(favorite_key(&l.source_id, &ch.id));
            }
        self.start_stream();
    }

    fn xtream(&self) -> Option<&iptv_player::sources::xtream::XtreamClient> {
        self.loaded.as_ref()?.src.xtream.as_ref()
    }

    /// (Re)open the stream of the current channel.
    fn start_stream(&mut self) {
        self.pending_start = false;
        if self.playing.is_none() {
            return;
        }
        match &self.player {
            None => {
                self.play_error = Some("Video can't play because the video engine didn't start.".into());
                return;
            }
            Some(pl) if pl.render_error().is_some() => return, // shown as an overlay
            Some(pl) if !pl.is_ready() => {
                self.pending_start = true; // retried after the first frame is painted
                return;
            }
            Some(_) => {}
        }
        let (Some(loaded), Some(player), Some(p)) = (&self.loaded, &self.player, &self.playing) else { return };
        let Some(ch) = loaded.src.playlist.channels.get(p.index) else { return };
        let Some(url) = loaded.src.play_url(&ch.stream) else { return };

        let mut ua = self.settings.user_agent.clone();
        if ua == iptv_player::http::DEFAULT_USER_AGENT
            && let Some(accepted) = loaded.src.user_agent()
        {
            ua = accepted.to_string(); // the client name the panel let in
        }
        let mut referrer = String::new();
        let mut extra = Vec::new();
        for (k, v) in &ch.headers {
            match k.as_str() {
                "User-Agent" => ua = v.clone(),
                "Referer" => referrer = v.clone(),
                _ => extra.push((k.clone(), v.clone())),
            }
        }
        // mpv's "replace" stops the old stream first, which matters on
        // accounts that allow only one connection at a time.
        let generation = player.load(&url, &ua, &referrer, &extra);
        if let Some(p) = &mut self.playing {
            p.generation = generation;
            p.started = Instant::now();
            p.loaded_at = None;
            p.retry_at = None;
        }
        self.last_log = None;
    }

    fn stop(&mut self) {
        self.playing = None;
        self.play_error = None;
        if let Some(p) = &self.player {
            p.stop();
        }
    }

    fn handle_player_events(&mut self) {
        let Some(player) = &self.player else { return };
        let events = player.events();
        for (generation, ev) in events {
            // Ignore anything from a stream we have since replaced or stopped.
            if self.playing.as_ref().is_none_or(|p| p.generation != generation) {
                continue;
            }
            match ev {
                PlayerEvent::FileLoaded | PlayerEvent::PlaybackRestart => {
                    if let Some(p) = &mut self.playing
                        && p.loaded_at.is_none() {
                            p.loaded_at = Some(Instant::now());
                        }
                    self.play_error = None;
                }
                PlayerEvent::Log { level, text } => {
                    if level == "error" || level == "fatal" || level == "warn" {
                        let line = self.redact(&text);
                        let log = self.last_log.get_or_insert_with(String::new);
                        if !log.is_empty() {
                            log.push_str(" | ");
                        }
                        log.push_str(&line);
                        // Keep only the tail.
                        if log.len() > 600 {
                            let cut = log.len() - 600;
                            let cut = (cut..log.len()).find(|&i| log.is_char_boundary(i)).unwrap_or(0);
                            log.drain(..cut);
                        }
                    }
                }
                PlayerEvent::EndFile { error, eof } => self.on_end_file(error, eof),
                _ => {}
            }
        }
    }

    fn on_end_file(&mut self, error: Option<String>, eof: bool) {
        if error.is_none() && !eof {
            return; // stopped or replaced by us
        }
        let log = self.last_log.clone().unwrap_or_default();
        // An HTTP answer (404, 403, 511...) means the server is up: every
        // address of the same panel would answer the same way.
        let server_answered = log.to_lowercase().contains("http error");
        let xtream = self.loaded.as_ref().and_then(|l| l.src.xtream.as_ref());
        let server_count = xtream.map_or(1, |x| x.credentials().servers.len());
        let Some(p) = &mut self.playing else { return };

        // A stream that played for a while before dropping earns fresh retries.
        if p.loaded_at.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) {
            p.retries = 0;
        }

        if !p.loaded() && error.is_some() && !server_answered && p.server_attempts + 1 < server_count {
            // Never started and the server didn't answer: try the next address.
            p.server_attempts += 1;
            if let Some(x) = xtream {
                x.rotate_server();
            }
            self.start_stream();
        } else if p.loaded() && p.retries < MAX_AUTO_RETRIES {
            // Was playing and dropped: reconnect after 1 s, 2 s, 4 s.
            let delay = Duration::from_secs(1 << p.retries);
            p.retries += 1;
            p.loaded_at = None;
            p.retry_at = Some(Instant::now() + delay);
        } else {
            // Give up. Go back to the server we started with, so one bad
            // channel doesn't leave a dead backup address active.
            if let (Some(x), Some(first)) = (xtream, p.first_server)
                && p.server_attempts > 0 {
                    x.set_active_index(first);
                }
            let reason = error.unwrap_or_else(|| "the stream ended".into());
            self.play_error = Some(friendly_play_error(&reason, &log));
        }
    }

    /// Run a scheduled reconnect when its time has come.
    fn run_scheduled_retry(&mut self, ctx: &egui::Context) {
        let Some(at) = self.playing.as_ref().and_then(|p| p.retry_at) else { return };
        let now = Instant::now();
        if now >= at {
            self.start_stream();
        } else {
            ctx.request_repaint_after(at - now);
        }
    }

    /// Hide account credentials in text from mpv's log: every URL goes
    /// through the URL redactor, and the Xtream login is masked in any form.
    fn redact(&self, text: &str) -> String {
        let mut out: String = text
            .split(' ')
            .map(|word| {
                if word.contains("://") {
                    let trimmed = word.trim_end_matches(['.', ',', ')', '\'', '"']);
                    let tail = &word[trimmed.len()..];
                    format!("{}{tail}", iptv_player::http::redact_url(trimmed.trim_start_matches(['(', '\'', '"'])))
                } else {
                    word.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(x) = self.xtream() {
            for secret in x.secret_url_forms() {
                out = out.replace(&secret, "***");
            }
        }
        out
    }

    /// Move the selection up or down. The channel opens once the key has
    /// been released for a moment.
    fn step_channel(&mut self, delta: isize) {
        if self.visible.is_empty() {
            return;
        }
        let current = self.pending_step.map(|(i, _)| i).or(self.playing.as_ref().map(|p| p.index));
        let pos = current
            .and_then(|c| self.visible.iter().position(|&i| i == c))
            .map_or(0, |pos| (pos as isize + delta).rem_euclid(self.visible.len() as isize) as usize);
        self.pending_step = Some((self.visible[pos], Instant::now()));
        self.scroll_to_playing = true;
    }

    fn run_pending_step(&mut self, ctx: &egui::Context) {
        let Some((index, at)) = self.pending_step else { return };
        let wait = Duration::from_millis(350);
        if at.elapsed() >= wait {
            self.pending_step = None;
            self.play(index);
        } else {
            ctx.request_repaint_after(wait - at.elapsed());
        }
    }

    fn set_volume(&mut self, v: f64) {
        self.settings.volume = v.clamp(0.0, 150.0);
        if let Some(p) = &self.player {
            p.set_volume(self.settings.volume);
        }
    }

    fn toggle_mute(&mut self) {
        self.settings.muted = !self.settings.muted;
        if let Some(p) = &self.player {
            p.set_mute(self.settings.muted);
        }
    }

    fn toggle_pause(&self) {
        if let Some(p) = &self.player {
            p.toggle_pause();
        }
    }

    /// Follow full screen changes made outside the app (the green window
    /// button, Ctrl+Cmd+F, window manager keys).
    fn sync_fullscreen(&mut self, ctx: &egui::Context) {
        if self.fullscreen_asked.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return; // our own request is still in progress
        }
        if let Some(fs) = ctx.input(|i| i.viewport().fullscreen)
            && fs != self.fullscreen
        {
            self.fullscreen = fs;
            self.last_pointer_move = Instant::now();
        }
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        self.fullscreen_asked = Some(Instant::now());
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    // ---------------------------------------------------------------- listing

    fn toggle_favorite(&mut self, index: usize) {
        let Some(l) = &self.loaded else { return };
        let Some(ch) = l.src.playlist.channels.get(index) else { return };
        let key = favorite_key(&l.source_id, &ch.id);
        if !self.settings.favorites.remove(&key) {
            self.settings.favorites.insert(key);
        }
        if self.category == CategorySel::Favorites {
            self.visible_dirty = true;
        }
        self.save_settings();
    }

    fn rebuild_visible(&mut self) {
        self.visible_dirty = false;
        self.visible.clear();
        let Some(l) = &self.loaded else { return };
        let needle = self.search.trim().to_lowercase();
        // Searching looks through every channel, whatever category is selected.
        let category = if needle.is_empty() { &self.category } else { &CategorySel::All };
        let base: Box<dyn Iterator<Item = usize>> = match category {
            CategorySel::All => Box::new(0..l.src.playlist.channels.len()),
            CategorySel::Favorites => {
                let prefix = format!("{}/", l.source_id);
                let mut v: Vec<usize> = self
                    .settings
                    .favorites
                    .iter()
                    .filter_map(|f| f.strip_prefix(&prefix))
                    .filter_map(|id| l.by_id.get(id).copied())
                    .collect();
                v.sort_unstable();
                Box::new(v.into_iter())
            }
            CategorySel::Id(id) => Box::new(l.by_category.get(id).cloned().unwrap_or_default().into_iter()),
        };
        self.visible = if needle.is_empty() {
            base.collect()
        } else {
            base.filter(|&i| l.names_lower[i].contains(&needle)).collect()
        };
    }

    // --------------------------------------------------------------------- UI

    fn top_bar(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        egui::Panel::top("top").show(root, |ui| {
            ui.horizontal(|ui| {
                let current = self
                    .settings
                    .active_source
                    .as_ref()
                    .and_then(|id| self.settings.source(id))
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "No playlist".into());
                let mut switch_to = None;
                egui::ComboBox::from_id_salt("source").selected_text(current).width(180.0).show_ui(ui, |ui| {
                    for s in &self.settings.sources {
                        let selected = self.settings.active_source.as_deref() == Some(&s.id);
                        if ui.selectable_label(selected, &s.name).clicked() {
                            switch_to = Some(s.id.clone());
                        }
                    }
                });
                if let Some(id) = switch_to {
                    self.load(&id, ctx);
                }
                if ui.button("+ Add").on_hover_text("Add a playlist").clicked() {
                    self.dialog = Some(SourceDialog::new_source());
                }
                let active = self.settings.active_source.clone();
                ui.add_enabled_ui(active.is_some(), |ui| {
                    if ui.button("Edit").clicked()
                        && let Some(src) = active.as_ref().and_then(|id| self.settings.source(id)) {
                            self.dialog = Some(SourceDialog::edit(src));
                        }
                    if ui.button("Remove").clicked() {
                        self.confirm_remove = active.clone();
                    }
                    if ui.button("Reload").on_hover_text("Download the channel list again").clicked()
                        && let Some(id) = &active {
                            self.load(&id.clone(), ctx);
                        }
                });
                ui.separator();
                let guide_label = if self.show_guide { "Back to video" } else { "TV guide" };
                if ui.add_enabled(self.loaded.is_some(), egui::Button::new(guide_label)).on_hover_text("G").clicked() {
                    self.toggle_guide();
                }
                if self.loading.is_some() {
                    ui.spinner();
                    ui.label("Loading channels…");
                } else if self.guide_loading.is_some() {
                    ui.spinner();
                    ui.label("Loading TV guide…");
                } else if let Some(e) = &self.guide_error {
                    ui.colored_label(Color32::from_rgb(230, 150, 90), "Guide unavailable").on_hover_text(e.as_str());
                } else if let Some(g) = &self.guide {
                    ui.label(RichText::new(format!("Guide: {} channels", g.matched)).weak())
                        .on_hover_text("Channels with program information from the TV guide");
                } else if let Some(e) = &self.load_error
                    && self.loaded.is_some() {
                        ui.colored_label(Color32::from_rgb(230, 90, 90), "Couldn't load the playlist")
                            .on_hover_text(e.as_str());
                    }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let current = self.settings.theme.clone();
                    let mut chosen = current.clone();
                    egui::ComboBox::from_id_salt("theme")
                        .selected_text(theme_label(&current))
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for t in ["system", "dark", "light"] {
                                ui.selectable_value(&mut chosen, t.to_string(), theme_label(t));
                            }
                        })
                        .response
                        .on_hover_text("Colour theme");
                    if chosen != current {
                        ui.ctx().set_theme(theme_preference(&chosen));
                        self.settings.theme = chosen;
                        self.save_settings();
                    }
                    if let Some(x) = self.loaded.as_ref().and_then(|l| l.src.xtream.as_ref()) {
                        let a = &x.account;
                        let exp = a
                            .expires_at
                            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                            .map(|d| d.with_timezone(&chrono::Local).format("%d %b %Y").to_string())
                            .unwrap_or_else(|| "never".into());
                        let conns = a.max_connections.map(|m| format!(" · {m} connection(s)")).unwrap_or_default();
                        ui.label(RichText::new(format!("Expires {exp}{conns}")).weak())
                            .on_hover_text(format!("Server: {}", x.active_server()));
                    }
                });
            });
        });
    }

    fn categories_panel(&mut self, root: &mut egui::Ui) {
        egui::Panel::left("categories").resizable(true).default_size(220.0).show(root, |ui| {
            ui.add_space(4.0);
            ui.add(egui::TextEdit::singleline(&mut self.category_filter).hint_text("Filter categories"));
            ui.add_space(4.0);
            let Some(l) = &self.loaded else {
                if let Some(e) = &self.load_error {
                    ui.colored_label(Color32::from_rgb(230, 90, 90), format!("Could not load the playlist:\n{e}"));
                    if ["HTTP 403", "HTTP 511", "HTTP 512", "HTTP 513"].iter().any(|c| e.contains(c)) {
                        ui.label(
                            "The provider's server refused this connection. That usually means it blocks your \
                             internet address (VPN, or too many logins in a short time) or that server address \
                             isn't for your account. Try the other server addresses from your provider, \
                             one per line, or wait a while and press Reload.",
                        );
                    }
                }
                return;
            };
            let mut new_sel = None;
            let fav_count = {
                let prefix = format!("{}/", l.source_id);
                self.settings.favorites.iter().filter(|f| f.starts_with(&prefix)).count()
            };
            if ui
                .selectable_label(self.category == CategorySel::All, format!("All channels ({})", l.src.playlist.channels.len()))
                .clicked()
            {
                new_sel = Some(CategorySel::All);
            }
            if ui.selectable_label(self.category == CategorySel::Favorites, format!("★ Favorites ({fav_count})")).clicked() {
                new_sel = Some(CategorySel::Favorites);
            }
            ui.separator();
            let filter = self.category_filter.trim().to_lowercase();
            let cats: Vec<_> = l
                .src
                .playlist
                .categories
                .iter()
                .filter(|c| filter.is_empty() || c.name.to_lowercase().contains(&filter))
                .collect();
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_HEIGHT, cats.len(), |ui, range| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                for c in &cats[range] {
                    let count = l.by_category.get(&c.id).map_or(0, Vec::len);
                    let selected = self.category == CategorySel::Id(c.id.clone());
                    let resp = ui.add(
                        egui::Button::selectable(selected, format!("{} ({count})", c.name))
                            .truncate()
                            .min_size(egui::vec2(0.0, ROW_HEIGHT)),
                    );
                    if resp.clicked() {
                        new_sel = Some(CategorySel::Id(c.id.clone()));
                    }
                }
                });
            });
            if let Some(s) = new_sel {
                self.category = s;
                self.visible_dirty = true;
            }
        });
    }

    fn channels_panel(&mut self, root: &mut egui::Ui) {
        egui::Panel::left("channels").resizable(true).default_size(320.0).show(root, |ui| {
            ui.add_space(4.0);
            let resp = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search all channels"));
            if resp.changed() {
                self.visible_dirty = true;
            }
            if self.visible_dirty {
                self.rebuild_visible();
            }
            ui.label(RichText::new(format!("{} channels", self.visible.len())).weak());
            ui.add_space(2.0);

            // While stepping with the arrow keys, highlight the pending channel.
            let playing = self.pending_step.map(|(i, _)| i).or(self.playing.as_ref().map(|p| p.index));
            let mut clicked = None;
            let mut fav_clicked = None;
            let mut scroll = egui::ScrollArea::vertical().auto_shrink(false);
            if std::mem::take(&mut self.scroll_to_playing)
                && let Some(pos) = playing.and_then(|p| self.visible.iter().position(|&i| i == p)) {
                    let spacing = ui.spacing().item_spacing.y;
                    let y = pos as f32 * (ROW_HEIGHT + spacing) - 200.0;
                    scroll = scroll.vertical_scroll_offset(y.max(0.0));
                }
            let Some(l) = &self.loaded else { return };
            let channels = &l.src.playlist.channels;
            let now = chrono::Utc::now().timestamp();
            scroll.show_rows(ui, ROW_HEIGHT, self.visible.len(), |ui, range| {
                // Now-playing titles for the rows on screen only.
                let rows = &self.visible[range];
                let now_titles: Vec<Option<String>> = rows
                    .iter()
                    .map(|&i| iptv_player::epg::now_next(self.programs_for(i), now).0.map(|p| p.title.clone()))
                    .collect();
                for (k, &i) in rows.iter().enumerate() {
                    let ch = &channels[i];
                    let fav = self.settings.favorites.contains(&favorite_key(&l.source_id, &ch.id));
                    ui.horizontal(|ui| {
                        ui.set_height(ROW_HEIGHT);
                        let star = if fav { RichText::new("★").color(Color32::GOLD) } else { RichText::new("☆").weak() };
                        if ui.add(egui::Button::new(star).frame(false)).on_hover_text("Favorite").clicked() {
                            fav_clicked = Some(i);
                        }
                        let mut label = egui::text::LayoutJob::default();
                        let body = egui::TextStyle::Button.resolve(ui.style());
                        let name = match ch.number {
                            Some(n) => format!("{n}  {}", ch.name),
                            None => ch.name.clone(),
                        };
                        label.append(&name, 0.0, egui::TextFormat::simple(body.clone(), ui.visuals().text_color()));
                        if let Some(p) = &now_titles[k] {
                            label.append(&format!("   {p}"), 0.0, egui::TextFormat::simple(body, ui.visuals().weak_text_color()));
                        }
                        ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                            let resp = ui.add(
                                egui::Button::selectable(playing == Some(i), label)
                                    .truncate()
                                    .min_size(egui::vec2(0.0, ROW_HEIGHT)),
                            );
                            if resp.clicked() {
                                clicked = Some(i);
                            }
                        });
                    });
                }
            });
            if let Some(i) = fav_clicked {
                self.toggle_favorite(i);
            }
            if let Some(i) = clicked {
                self.play(i);
            }
        });
    }

    fn video_area(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        let show_controls = !self.fullscreen || self.last_pointer_move.elapsed() < Duration::from_secs(3);
        if show_controls {
            self.controls_bar(root);
        }
        let guide_mode = self.show_guide && !self.fullscreen && self.loaded.is_some();
        let fill = if guide_mode { root.visuals().extreme_bg_color } else { Color32::BLACK };
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(fill)).show(root, |ui| {
            let full = ui.max_rect();
            // In guide mode the video shrinks to a preview in the top-right corner.
            let rect = if guide_mode {
                let w = (full.width() * 0.3).clamp(200.0, 360.0);
                egui::Rect::from_min_size(egui::pos2(full.right() - w - 8.0, full.top() + 8.0), egui::vec2(w, w * 9.0 / 16.0))
            } else {
                full
            };
            if guide_mode {
                ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
                let grid_rect = egui::Rect::from_min_max(egui::pos2(full.left() + 6.0, rect.bottom() + 8.0), full.max);
                let now = chrono::Utc::now().timestamp();
                let playing = self.playing.as_ref().map(|p| p.index);
                let scroll_to = std::mem::take(&mut self.guide_scroll_to_playing).then_some(playing).flatten();
                let mut from = self.guide_from;
                let action = {
                    let programs_for = |i: usize| self.programs_for(i);
                    let playlist = &self.loaded.as_ref().unwrap().src.playlist;
                    let mut grid_ui = ui.new_child(egui::UiBuilder::new().max_rect(grid_rect).layout(egui::Layout::top_down(egui::Align::Min)));
                    guide::grid(&mut grid_ui, &self.visible, playlist, &programs_for, playing, &mut from, now, scroll_to)
                };
                self.guide_from = from;
                if let guide::GridAction::Play(i) = action {
                    self.play(i);
                }
                // Header text left of the preview.
                if let Some(ch) = self.playing_channel() {
                    let info = egui::Rect::from_min_max(full.min + egui::vec2(10.0, 8.0), egui::pos2(rect.left() - 10.0, rect.bottom()));
                    let mut info_ui = ui.new_child(egui::UiBuilder::new().max_rect(info).layout(egui::Layout::top_down(egui::Align::Min)));
                    info_ui.label(RichText::new(&ch.name).size(18.0).strong());
                    self.now_next_line(&mut info_ui);
                    if let Some(e) = &self.play_error {
                        info_ui.add(egui::Label::new(RichText::new(e).color(Color32::from_rgb(240, 120, 120))).wrap());
                    }
                }
                ctx.request_repaint_after(Duration::from_secs(30)); // keep the "now" line moving
            }
            let resp = ui.interact(rect, ui.scope_id().with("video"), egui::Sense::click());
            if resp.double_clicked() {
                self.show_guide = false;
                self.set_fullscreen(ctx, !self.fullscreen);
            }
            if let Some(player) = &self.player {
                if !player.is_ready() {
                    player.paint(ui, rect); // creates the renderer on the GL thread
                } else if self.playing.is_some() {
                    // Keep mpv's render loop running every frame, but cover the
                    // video while connecting so the previous channel's last
                    // frame doesn't linger.
                    player.paint(ui, rect);
                    if !self.playing.as_ref().is_some_and(|p| p.loaded()) || self.play_error.is_some() {
                        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
                    }
                }
            }
            // Overlay messages.
            let msg = if let Some(e) = self.player_error.as_ref().or(self.player.as_ref().and_then(|p| p.render_error()).as_ref()) {
                Some((format!("Video engine problem: {e}"), true))
            } else if let Some(e) = &self.play_error {
                Some((e.clone(), true))
            } else if let Some(p) = &self.playing {
                let buffering = self.player.as_ref().is_some_and(|pl| pl.state().buffering);
                if p.retry_at.is_some() {
                    Some(("Connection dropped, reconnecting…".into(), false))
                } else if !p.loaded() {
                    let secs = p.started.elapsed().as_secs();
                    Some((if secs > 2 { format!("Connecting… {secs}s") } else { "Connecting…".into() }, false))
                } else if buffering {
                    Some(("Buffering…".into(), false))
                } else {
                    None
                }
            } else if self.loaded.is_some() {
                Some(("Pick a channel".into(), false))
            } else {
                None
            };
            if let Some((mut text, is_err)) = msg {
                if guide_mode && is_err {
                    // The preview is small: short note here, full message beside it.
                    text = "Can't play this channel".into();
                }
                let color = if is_err { Color32::from_rgb(240, 120, 120) } else { Color32::from_gray(200) };
                let area = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width() * 0.8, rect.height() * 0.6));
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        ui.add_space(area.height() * 0.35);
                        for line in text.lines() {
                            let size = if guide_mode { 14.0 } else { 17.0 };
                            ui.add(egui::Label::new(RichText::new(line).size(size).color(color)).wrap());
                        }
                    },
                );
                if !is_err {
                    ctx.request_repaint_after(Duration::from_millis(500));
                }
            }
        });
    }

    /// "Now" and "Next" for the playing channel, with a progress bar.
    fn now_next_line(&self, ui: &mut egui::Ui) {
        let Some(index) = self.playing.as_ref().map(|p| p.index) else { return };
        let now = chrono::Utc::now().timestamp();
        let (cur, next) = iptv_player::epg::now_next(self.programs_for(index), now);
        if cur.is_none() && next.is_none() {
            return;
        }
        ui.horizontal(|ui| {
            if let Some(p) = cur {
                ui.label(RichText::new("Now").strong().color(Color32::from_rgb(120, 190, 230)));
                let frac = ((now - p.start) as f32 / (p.stop - p.start).max(1) as f32).clamp(0.0, 1.0);
                ui.add(egui::ProgressBar::new(frac).desired_width(80.0).desired_height(6.0));
                ui.label(format!("{}–{}", guide::fmt_time(p.start), guide::fmt_time(p.stop)));
                ui.label(RichText::new(&p.title).strong()).on_hover_text(guide::program_details(p));
            }
            if let Some(p) = next {
                ui.separator();
                ui.label(RichText::new("Next").weak());
                ui.label(format!("{}  {}", guide::fmt_time(p.start), p.title)).on_hover_text(guide::program_details(p));
            }
        });
    }

    fn controls_bar(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        egui::Panel::bottom("controls").show(root, |ui| {
            self.now_next_line(ui);
            ui.horizontal(|ui| {
                let paused = self.player.as_ref().is_some_and(|p| p.state().paused);
                if ui.button(if paused { "Play" } else { "Pause" }).on_hover_text("Space").clicked() {
                    self.toggle_pause();
                }
                if ui.button("Stop").clicked() {
                    self.stop();
                }
                if ui.button("Prev").on_hover_text("Previous channel (Up arrow)").clicked() {
                    self.step_channel(-1);
                }
                if ui.button("Next").on_hover_text("Next channel (Down arrow)").clicked() {
                    self.step_channel(1);
                }
                let mute_text = if self.settings.muted { "Unmute" } else { "Mute" };
                if ui.button(mute_text).on_hover_text("M").clicked() {
                    self.toggle_mute();
                }
                let mut vol = self.settings.volume;
                let r = ui.add(egui::Slider::new(&mut vol, 0.0..=150.0).show_value(false));
                if r.changed() {
                    self.set_volume(vol);
                }
                if r.drag_stopped() {
                    self.save_settings();
                }
                if ui.button(if self.fullscreen { "Exit full screen" } else { "Full screen" }).on_hover_text("F or double-click the video").clicked() {
                    self.set_fullscreen(ctx, !self.fullscreen);
                }
                ui.separator();
                if let Some(ch) = self.playing_channel() {
                    let mut text = ch.name.clone();
                    if let Some(p) = &self.player
                        && let PlayerState { width: Some(w), height: Some(h), .. } = p.state() {
                            text.push_str(&format!("   {w}×{h}"));
                        }
                    ui.label(RichText::new(text).strong());
                }
            });
        });
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return; // typing in a text box
        }
        // Leave Cmd/Ctrl/Alt shortcuts (Cmd+M, Cmd+F...) to the system.
        if ctx.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt || i.modifiers.mac_cmd) {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::G)) && self.loaded.is_some() {
            self.toggle_guide();
        }
        let (space, f, esc, up, down, m, plus, minus) = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::F) || i.key_pressed(Key::F11),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::PageUp),
                i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::PageDown),
                i.key_pressed(Key::M),
                i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals),
                i.key_pressed(Key::Minus),
            )
        });
        if space {
            self.toggle_pause();
        }
        if f {
            self.set_fullscreen(ctx, !self.fullscreen);
        }
        if esc && self.fullscreen {
            self.set_fullscreen(ctx, false);
        }
        if up {
            self.step_channel(-1);
        }
        if down {
            self.step_channel(1);
        }
        if m {
            self.toggle_mute();
        }
        if plus {
            self.set_volume(self.settings.volume + 5.0);
        }
        if minus {
            self.set_volume(self.settings.volume - 5.0);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(d) = &mut self.dialog {
            match d.show(ctx) {
                DialogResult::Open => {}
                DialogResult::Cancel => self.dialog = None,
                DialogResult::Save(cfg) => {
                    self.dialog = None;
                    let id = cfg.id.clone();
                    if !self.settings.store_password(&cfg) && (cfg!(windows) || cfg!(target_os = "macos")) {
                        let store = if cfg!(windows) { "Windows Credential Manager" } else { "the macOS Keychain" };
                        self.notice = Some(format!(
                            "The password couldn't be saved in {store}, so it is kept in the settings file instead."
                        ));
                    }
                    match self.settings.sources.iter_mut().find(|s| s.id == id) {
                        Some(existing) => *existing = cfg,
                        None => self.settings.sources.push(cfg),
                    }
                    self.save_settings();
                    // Force a fresh load even when editing the active source.
                    if self.loaded.as_ref().is_some_and(|l| l.source_id == id) {
                        self.stop();
                        self.loaded = None;
                    }
                    self.load(&id, ctx);
                }
            }
        }
        if let Some(text) = self.notice.clone() {
            egui::Window::new("Notice")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_TOP, [0.0, 40.0])
                .show(ctx, |ui| {
                    ui.label(text);
                    if ui.button("OK").clicked() {
                        self.notice = None;
                    }
                });
        }
        if let Some(id) = self.confirm_remove.clone() {
            let name = self.settings.source(&id).map(|s| s.name.clone()).unwrap_or_default();
            egui::Window::new("Remove playlist")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!("Remove \"{name}\" and its favorites?"));
                    ui.horizontal(|ui| {
                        if ui.button("Remove").clicked() {
                            let was_shown = self.loaded.as_ref().is_some_and(|l| l.source_id == id)
                                || self.loading.as_deref() == Some(&id);
                            self.settings.remove_source(&id);
                            guide::remove_cache(&id);
                            if self.loading.as_deref() == Some(&id) {
                                self.loading = None; // drop its result when it arrives
                            }
                            if self.loaded.is_none() {
                                self.load_error = None; // it was the playlist that failed to load
                            }
                            if was_shown {
                                self.stop();
                                self.loaded = None;
                                self.load_error = None;
                                self.visible_dirty = true;
                                if let Some(next) = self.settings.active_source.clone() {
                                    self.load(&next, ctx);
                                }
                            }
                            self.save_settings();
                            self.confirm_remove = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_remove = None;
                        }
                    });
                });
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.handle_bg();
        self.sync_fullscreen(ctx);
        if self.pending_start {
            self.start_stream();
            if self.pending_start {
                ctx.request_repaint(); // renderer not created yet; it will be on this frame's paint
            }
        }
        self.handle_player_events();
        self.run_scheduled_retry(ctx);
        self.run_pending_step(ctx);
        if self.guide_loading.is_none() && self.guide.as_ref().is_some_and(|g| g.is_stale()) {
            if let Some(g) = &mut self.guide {
                g.loaded_at = Instant::now(); // don't ask again every frame
            }
            self.guide_wanted = Some(false);
        }
        if let Some(force) = self.guide_wanted.take() {
            self.load_guide(ctx, force);
        }
        self.ensure_short_epg(ctx);
        if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
            self.last_pointer_move = Instant::now();
        }
        if self.fullscreen {
            ctx.request_repaint_after(Duration::from_millis(500)); // hide controls on time
        }
        self.keyboard(ctx);
        if !self.fullscreen {
            self.top_bar(ui);
            self.categories_panel(ui);
            self.channels_panel(ui);
        } else if self.visible_dirty {
            self.rebuild_visible();
        }
        self.video_area(ui);
        self.dialogs(ctx);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.save_settings();
        if let Some(p) = &self.player {
            p.destroy_gl(gl);
        }
    }
}

fn friendly_play_error(reason: &str, log: &str) -> String {
    let d = log.to_lowercase();
    let hint = if d.contains("http error 511") || d.contains("http error 403") || d.contains("http error 401") {
        "The provider refused the stream. Another device may be using your only connection, or the account may be blocked on this network."
    } else if d.contains("http error 404") {
        "The provider says this channel doesn't exist anymore. Try Reload."
    } else if d.contains("timed out") || d.contains("timeout") {
        "The server didn't answer in time."
    } else {
        "The channel could not be opened."
    };
    // Show the most telling log line, e.g. "HTTP error 511 Network Authentication Required".
    let detail = log
        .split(" | ")
        .find(|l| l.to_lowercase().contains("http error"))
        .or_else(|| log.split(" | ").last())
        .map(|l| l.split_once(": http: ").map_or(l, |(_, rest)| rest).trim())
        .filter(|l| !l.is_empty())
        .unwrap_or(reason);
    format!("{hint}\n{detail}")
}

/// egui's built-in fonts miss many symbols IPTV lists use in channel names
/// (ᵁᴴᴰ, ◉, ☼...). Add Windows system fonts as fallbacks when present.
fn install_fallback_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: String, bytes: Vec<u8>| {
        fonts.font_data.insert(name.clone(), egui::FontData::from_owned(bytes).into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.clone());
        }
    };
    // Bundled, so channel names like "ITV ᴴᴰ" or "⁶⁰fps" and the favourite
    // star look the same on every computer.
    add("dejavu".into(), include_bytes!("../../assets/fonts/DejaVuSans.ttf").to_vec());
    // System fonts for other scripts and symbols.
    let candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\seguisym.ttf",
        r"C:\Windows\Fonts\arialuni.ttf",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/Library/Fonts/Arial Unicode.ttf",
        "/System/Library/Fonts/Apple Symbols.ttf",
    ];
    for (i, path) in candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            add(format!("system{i}"), bytes);
        }
    }
    ctx.set_fonts(fonts);
}

fn theme_preference(name: &str) -> egui::ThemePreference {
    match name {
        "dark" => egui::ThemePreference::Dark,
        "light" => egui::ThemePreference::Light,
        _ => egui::ThemePreference::System,
    }
}

fn theme_label(name: &str) -> &'static str {
    match name {
        "dark" => "Dark theme",
        "light" => "Light theme",
        _ => "System theme",
    }
}
