//! Program guide (EPG): loading in the background, matching it to the
//! playlist, and the timeline grid.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use chrono::{Local, TimeZone};
use eframe::egui::{self, Color32, RichText, Sense};

use iptv_player::epg::{self, Guide};
use iptv_player::http::Http;
use iptv_player::model::{EpgEntry, Playlist};

use super::settings::cache_dir;

/// Guides are downloaded again when the cached copy is older than this.
const CACHE_MAX_AGE: Duration = Duration::from_secs(12 * 3600);
pub const GRID_ROW_HEIGHT: f32 = 34.0;
const NAME_WIDTH: f32 = 220.0;
const PX_PER_MINUTE: f32 = 4.0;

/// A guide matched to the loaded playlist.
pub struct GuideState {
    pub source_id: String,
    pub guide: Arc<Guide>,
    /// Guide channel for each playlist channel (same index as `channels`).
    pub map: Vec<Option<u32>>,
    pub matched: usize,
    /// When the guide was loaded, for the periodic refresh.
    pub loaded_at: std::time::Instant,
}

impl GuideState {
    pub fn new(source_id: String, guide: Guide, playlist: &Playlist) -> Self {
        Self::matched(source_id, Arc::new(guide), playlist)
    }

    /// Match the same guide against a reloaded playlist (no copy of the guide).
    pub fn rematch(&self, playlist: &Playlist) -> Self {
        let mut g = Self::matched(self.source_id.clone(), self.guide.clone(), playlist);
        g.loaded_at = self.loaded_at;
        g
    }

    fn matched(source_id: String, guide: Arc<Guide>, playlist: &Playlist) -> Self {
        let map: Vec<Option<u32>> = playlist.channels.iter().map(|c| guide.find(c).map(|i| i as u32)).collect();
        let matched = map.iter().filter(|m| m.is_some()).count();
        Self { source_id, guide, map, matched, loaded_at: std::time::Instant::now() }
    }

    /// True once the guide is old enough to be downloaded again.
    pub fn is_stale(&self) -> bool {
        self.loaded_at.elapsed() > CACHE_MAX_AGE
    }

    pub fn programs(&self, channel_index: usize) -> &[EpgEntry] {
        match self.map.get(channel_index).copied().flatten() {
            Some(g) => self.guide.programs.get(g as usize).map_or(&[], Vec::as_slice),
            None => &[],
        }
    }
}

/// Download (or read from cache) and parse every guide URL, merged.
/// Runs on a background thread.
pub fn fetch_guide(http: &Http, source_id: &str, urls: &[String], force: bool) -> Result<Guide, String> {
    let dir = cache_dir().join("epg");
    let _ = std::fs::create_dir_all(&dir);
    let now = chrono::Utc::now().timestamp();
    let mut merged = Guide::default();
    let mut errors = Vec::new();
    for url in urls {
        // Named by source and URL, so an edited EPG URL never reuses another's cache.
        let cache = dir.join(format!("{}-{:016x}.xmltv", safe_file_name(source_id), fnv1a(url.as_bytes())));
        let fresh = std::fs::metadata(&cache)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age < CACHE_MAX_AGE);
        let from_cache = || -> Result<Guide, String> {
            let b = std::fs::read(&cache).map_err(|e| e.to_string())?;
            epg::parse(&b, now).map_err(|e| e.to_string())
        };
        let result = if fresh && !force {
            from_cache()
        } else {
            let downloaded = epg::download(http, url)
                .map_err(|e| e.to_string())
                .and_then(|b| epg::parse(&b, now).map(|g| (g, b)).map_err(|e| e.to_string()));
            match downloaded {
                Ok((g, b)) => {
                    // Only a guide that parsed replaces the cache.
                    let tmp = cache.with_extension(format!("tmp{}", std::process::id()));
                    if std::fs::write(&tmp, &b).is_ok() && std::fs::rename(&tmp, &cache).is_err() {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    Ok(g)
                }
                // Offline, server down or a broken download: an old guide beats none.
                Err(e) => from_cache().map_err(|_| e),
            }
        };
        match result {
            Ok(g) => merged.merge(g),
            Err(e) => errors.push(e),
        }
    }
    if merged.programs.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(merged)
}

/// Small stable hash for cache file names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Delete cached guides of a removed source.
pub fn remove_cache(source_id: &str) {
    let prefix = format!("{}-", safe_file_name(source_id));
    if let Ok(rd) = std::fs::read_dir(cache_dir().join("epg")) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn safe_file_name(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

pub fn fmt_time(ts: i64) -> String {
    Local.timestamp_opt(ts, 0).single().map(|d| d.format("%H:%M").to_string()).unwrap_or_default()
}

pub fn fmt_day(ts: i64) -> String {
    Local.timestamp_opt(ts, 0).single().map(|d| d.format("%a %d %b").to_string()).unwrap_or_default()
}

/// Tooltip text for a program.
pub fn program_details(p: &EpgEntry) -> String {
    let mut s = format!("{}–{}  {}", fmt_time(p.start), fmt_time(p.stop), p.title);
    if !p.description.is_empty() {
        s.push_str("\n\n");
        s.push_str(&p.description);
    }
    s
}

/// What the grid asks the app to do after drawing.
pub enum GridAction {
    None,
    Play(usize),
}

/// Draw the guide grid for `rows` (channel indexes). `from` is the left edge
/// of the timeline (Unix seconds).
#[allow(clippy::too_many_arguments)]
pub fn grid<'a>(
    ui: &mut egui::Ui,
    rows: &[usize],
    playlist: &Playlist,
    programs_for: &dyn Fn(usize) -> &'a [EpgEntry],
    playing: Option<usize>,
    from: &mut i64,
    now: i64,
    scroll_to: Option<usize>,
) -> GridAction {
    let mut action = GridAction::None;
    let pal = Palette::for_ui(ui);

    // Navigation
    ui.horizontal(|ui| {
        if ui.button("◀ 2 h").clicked() {
            *from -= 2 * 3600;
        }
        if ui.button("Now").clicked() {
            *from = default_from(now);
        }
        if ui.button("2 h ▶").clicked() {
            *from += 2 * 3600;
        }
        ui.label(RichText::new(fmt_day(*from)).strong());
        ui.label(RichText::new("Click a program that's on now to watch it.").weak());
    });

    let width = ui.available_width();
    let timeline_w = (width - NAME_WIDTH).max(200.0);
    let span = (timeline_w / PX_PER_MINUTE * 60.0) as i64;
    let to = *from + span;
    let x_of = |t: i64, left: f32| left + NAME_WIDTH + ((t - *from) as f32 / 60.0) * PX_PER_MINUTE;

    // Time header
    let (header, _) = ui.allocate_exact_size(egui::vec2(width, 20.0), Sense::hover());
    let painter = ui.painter_at(header);
    let mut tick = (*from / 1800 + 1) * 1800;
    while tick < to {
        let x = x_of(tick, header.left());
        painter.line_segment([egui::pos2(x, header.top()), egui::pos2(x, header.bottom())], (1.0, pal.tick));
        painter.text(egui::pos2(x + 3.0, header.center().y), egui::Align2::LEFT_CENTER, fmt_time(tick), egui::FontId::proportional(12.0), pal.tick_text);
        tick += 1800;
    }

    let mut scroll = egui::ScrollArea::vertical().auto_shrink(false);
    if let Some(pos) = scroll_to.and_then(|c| rows.iter().position(|&r| r == c)) {
        let y = pos as f32 * (GRID_ROW_HEIGHT + ui.spacing().item_spacing.y) - 150.0;
        scroll = scroll.vertical_scroll_offset(y.max(0.0));
    }
    let out = scroll.show_rows(ui, GRID_ROW_HEIGHT, rows.len(), |ui, range| {
        for &ch_idx in &rows[range] {
            let Some(ch) = playlist.channels.get(ch_idx) else { continue };
            let (row, _) = ui.allocate_exact_size(egui::vec2(width, GRID_ROW_HEIGHT), Sense::hover());
            let painter = ui.painter_at(row);
            let is_playing = playing == Some(ch_idx);

            // Channel name cell
            let name_rect = egui::Rect::from_min_size(row.min, egui::vec2(NAME_WIDTH - 4.0, GRID_ROW_HEIGHT - 2.0));
            let resp = ui.interact(name_rect, ui.scope_id().with(("gname", ch_idx)), Sense::click());
            let bg = if is_playing { pal.playing } else if resp.hovered() { pal.cell_hover } else { pal.cell };
            painter.rect_filled(name_rect, 3.0, bg);
            let name_galley = painter.layout(ch.name.clone(), egui::FontId::proportional(13.0), if is_playing { Color32::WHITE } else { pal.text }, NAME_WIDTH - 12.0);
            painter.galley(name_rect.left_center() + egui::vec2(6.0, -name_galley.size().y / 2.0), name_galley, Color32::WHITE);
            if resp.on_hover_text("Watch this channel").clicked() {
                action = GridAction::Play(ch_idx);
            }

            // Programs
            let visible = epg::in_range(programs_for(ch_idx), *from, to);
            if visible.is_empty() {
                let r = egui::Rect::from_min_max(
                    egui::pos2(row.left() + NAME_WIDTH, row.top()),
                    egui::pos2(row.right(), row.bottom() - 2.0),
                );
                painter.rect_filled(r, 3.0, pal.empty);
                painter.text(r.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, "No guide information", egui::FontId::proportional(12.0), pal.weak);
            }
            for p in visible {
                let x0 = x_of(p.start.max(*from), row.left());
                let x1 = x_of(p.stop.min(to), row.left());
                let r = egui::Rect::from_min_max(egui::pos2(x0 + 1.0, row.top()), egui::pos2(x1 - 1.0, row.bottom() - 2.0));
                if r.width() < 2.0 {
                    continue;
                }
                let on_now = p.start <= now && now < p.stop;
                let resp = ui.interact(r, ui.scope_id().with(("prog", ch_idx, p.start)), Sense::click());
                let fill = match (on_now, resp.hovered()) {
                    (true, true) => pal.now_hover,
                    (true, false) => pal.now,
                    (false, true) => pal.cell_hover,
                    (false, false) => pal.cell,
                };
                painter.rect_filled(r, 3.0, fill);
                if r.width() > 24.0 {
                    let text = format!("{}  {}", fmt_time(p.start), p.title);
                    let g = painter.layout(text, egui::FontId::proportional(12.5), if on_now { pal.now_text } else { pal.text }, r.width() - 8.0);
                    let clipped = painter.with_clip_rect(r.shrink(2.0));
                    clipped.galley(egui::pos2(r.left() + 4.0, r.center().y - g.size().y.min(GRID_ROW_HEIGHT - 6.0) / 2.0), g, Color32::WHITE);
                }
                let resp = resp.on_hover_ui(|ui| {
                    ui.label(program_details(p));
                });
                if resp.clicked() && on_now {
                    action = GridAction::Play(ch_idx);
                }
            }
        }
    });

    // "Now" line over the rows
    if now >= *from && now < to {
        let area = out.inner_rect;
        let x = x_of(now, area.left());
        ui.painter().line_segment(
            [egui::pos2(x, header.top()), egui::pos2(x, area.bottom())],
            (2.0, Color32::from_rgb(220, 60, 60)),
        );
    }
    action
}

/// Grid start: half an hour before now, on a half-hour mark.
pub fn default_from(now: i64) -> i64 {
    (now / 1800) * 1800 - 1800
}

/// Guide colours for the current theme.
struct Palette {
    tick: Color32,
    tick_text: Color32,
    cell: Color32,
    cell_hover: Color32,
    empty: Color32,
    playing: Color32,
    now: Color32,
    now_hover: Color32,
    now_text: Color32,
    text: Color32,
    weak: Color32,
}

impl Palette {
    fn for_ui(ui: &egui::Ui) -> Self {
        if ui.visuals().dark_mode {
            Self {
                tick: Color32::from_gray(70),
                tick_text: Color32::from_gray(170),
                cell: Color32::from_gray(45),
                cell_hover: Color32::from_gray(65),
                empty: Color32::from_gray(28),
                playing: Color32::from_rgb(0, 92, 128),
                now: Color32::from_rgb(30, 80, 110),
                now_hover: Color32::from_rgb(40, 110, 150),
                now_text: Color32::from_gray(235),
                text: Color32::from_gray(225),
                weak: Color32::from_gray(110),
            }
        } else {
            Self {
                tick: Color32::from_gray(190),
                tick_text: Color32::from_gray(90),
                cell: Color32::from_gray(228),
                cell_hover: Color32::from_gray(212),
                empty: Color32::from_gray(240),
                playing: Color32::from_rgb(0, 110, 160),
                now: Color32::from_rgb(196, 226, 246),
                now_hover: Color32::from_rgb(170, 210, 240),
                now_text: Color32::from_gray(20),
                text: Color32::from_gray(30),
                weak: Color32::from_gray(140),
            }
        }
    }
}
