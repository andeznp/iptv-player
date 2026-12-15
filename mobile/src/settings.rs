//! What the mobile app remembers between runs, in `<data dir>/settings.json`.
//! Passwords are never written here: they go to the platform's secret store
//! (Android Keystore, iOS Keychain) through [`crate::SecretStore`].

use std::path::{Path, PathBuf};

use iptv_core::SourceConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sources: Vec<SourceConfig>,
    pub active_source: Option<String>,
    /// "source id/channel id" keys.
    pub favorites: Vec<String>,
    /// "system", "light" or "dark".
    pub theme: String,
    /// Last played channel per source: (source id, channel id).
    pub last_channel: Vec<(String, String)>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

impl Settings {
    /// Load settings. A file that can't be read is kept aside as
    /// `settings.json.bad` so a broken file never silently loses sources.
    pub fn load(data_dir: &Path) -> Self {
        let p = path(data_dir);
        match std::fs::read(&p) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(s) => s,
                Err(_) => {
                    let _ = std::fs::rename(&p, p.with_extension("json.bad"));
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    /// Write atomically (temporary file, then rename). The caller must have
    /// emptied every password first.
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let p = path(data_dir);
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
    }

    pub fn last_channel(&self, source_id: &str) -> Option<&str> {
        self.last_channel.iter().find(|(s, _)| s == source_id).map(|(_, c)| c.as_str())
    }

    pub fn set_last_channel(&mut self, source_id: &str, channel_id: &str) {
        self.last_channel.retain(|(s, _)| s != source_id);
        self.last_channel.push((source_id.to_string(), channel_id.to_string()));
    }
}

pub fn favorite_key(source_id: &str, channel_id: &str) -> String {
    format!("{source_id}/{channel_id}")
}
