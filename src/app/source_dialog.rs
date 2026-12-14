//! The "Add playlist" / "Edit playlist" window.

use eframe::egui;

use iptv_player::model::Secret;
use iptv_player::sources::xtream::StreamFormat;
use iptv_player::sources::{SourceConfig, SourceKind};

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Xtream,
    M3u,
}

pub struct SourceDialog {
    /// Id of the source being edited; `None` when adding.
    editing: Option<String>,
    kind: Kind,
    name: String,
    servers: String,
    username: String,
    password: String,
    show_password: bool,
    format: StreamFormat,
    location: String,
    epg_url: String,
    error: Option<String>,
}

pub enum DialogResult {
    Open,
    Cancel,
    Save(SourceConfig),
}

impl SourceDialog {
    pub fn new_source() -> Self {
        Self {
            editing: None,
            kind: Kind::Xtream,
            name: "My IPTV".into(),
            servers: String::new(),
            username: String::new(),
            password: String::new(),
            show_password: false,
            format: StreamFormat::Ts,
            location: String::new(),
            epg_url: String::new(),
            error: None,
        }
    }

    pub fn edit(src: &SourceConfig) -> Self {
        let mut d = Self::new_source();
        d.editing = Some(src.id.clone());
        d.name = src.name.clone();
        match &src.kind {
            SourceKind::Xtream { servers, username, password, format } => {
                d.kind = Kind::Xtream;
                d.servers = servers.join("\n");
                d.username = username.clone();
                d.password = password.expose().to_string();
                d.format = *format;
            }
            SourceKind::M3u { location, epg_url } => {
                d.kind = Kind::M3u;
                d.location = location.clone();
                d.epg_url = epg_url.clone().unwrap_or_default();
            }
        }
        d
    }

    pub fn show(&mut self, ctx: &egui::Context) -> DialogResult {
        let mut result = DialogResult::Open;
        let title = if self.editing.is_some() { "Edit playlist" } else { "Add playlist" };
        let mut open = true;
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.kind, Kind::Xtream, "Xtream Codes login");
                    ui.selectable_value(&mut self.kind, Kind::M3u, "M3U playlist");
                });
                ui.separator();
                egui::Grid::new("source_form").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut self.name);
                    ui.end_row();
                    match self.kind {
                        Kind::Xtream => {
                            ui.label("Server URLs").on_hover_text(
                                "One per line. Backup addresses are tried automatically when the first one is down.",
                            );
                            ui.add(
                                egui::TextEdit::multiline(&mut self.servers)
                                    .desired_rows(4)
                                    .hint_text("http://server1.example\nhttp://server2.example"),
                            );
                            ui.end_row();
                            ui.label("Username");
                            ui.text_edit_singleline(&mut self.username);
                            ui.end_row();
                            ui.label("Password");
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.password).password(!self.show_password));
                                ui.checkbox(&mut self.show_password, "Show");
                            });
                            ui.end_row();
                            ui.label("Stream type").on_hover_text("MPEG-TS works for most providers. Try HLS if channels don't start.");
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut self.format, StreamFormat::Ts, "MPEG-TS");
                                ui.radio_value(&mut self.format, StreamFormat::Hls, "HLS (m3u8)");
                            });
                            ui.end_row();
                        }
                        Kind::M3u => {
                            ui.label("Playlist URL or file");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.location)
                                    .hint_text("http://... or C:\\path\\list.m3u")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                            ui.label("Guide (EPG) URL");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.epg_url)
                                    .hint_text("optional, XMLTV .xml or .xml.gz")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                        }
                    }
                });
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(230, 90, 90), e);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Save and load").clicked() {
                        match self.build() {
                            Ok(cfg) => result = DialogResult::Save(cfg),
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        result = DialogResult::Cancel;
                    }
                });
            });
        if !open {
            result = DialogResult::Cancel;
        }
        result
    }

    fn build(&self) -> Result<SourceConfig, String> {
        let name = if self.name.trim().is_empty() { "IPTV".to_string() } else { self.name.trim().to_string() };
        let kind = match self.kind {
            Kind::Xtream => {
                let servers: Vec<String> = self
                    .servers
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
                if servers.is_empty() {
                    return Err("Enter at least one server URL.".into());
                }
                if let Some(bad) = servers.iter().find(|s| iptv_player::sources::xtream::normalize_server(s).is_none()) {
                    return Err(format!("\"{bad}\" is not a valid server address."));
                }
                // Passwords are kept exactly as typed (spaces can be part of them).
                if self.username.trim().is_empty() || self.password.trim().is_empty() {
                    return Err("Enter the username and password.".into());
                }
                SourceKind::Xtream {
                    servers,
                    username: self.username.trim().to_string(),
                    password: Secret(self.password.clone()),
                    format: self.format,
                }
            }
            Kind::M3u => {
                if self.location.trim().is_empty() {
                    return Err("Enter a playlist URL or file path.".into());
                }
                let epg = self.epg_url.trim();
                SourceKind::M3u {
                    location: self.location.trim().to_string(),
                    epg_url: (!epg.is_empty()).then(|| epg.to_string()),
                }
            }
        };
        let mut cfg = SourceConfig::new(name, kind);
        if let Some(id) = &self.editing {
            cfg.id = id.clone();
        }
        Ok(cfg)
    }
}
