//! Settings saved between runs, in `data_dir()/settings.json`.
//! Passwords go to the Windows Credential Manager or the macOS Keychain, not
//! the JSON file.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use iptv_player::model::Secret;
use iptv_player::sources::{SourceConfig, SourceKind};

const APP_DIR: &str = "IPTVPlayer";
const KEYRING_SERVICE: &str = "IPTVPlayer";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sources: Vec<SourceConfig>,
    /// Id of the source shown at start-up.
    pub active_source: Option<String>,
    /// "source id/channel id" that was playing when the app closed.
    pub last_channel: Option<String>,
    /// Favorites as "source id/channel id".
    pub favorites: BTreeSet<String>,
    pub volume: f64,
    pub muted: bool,
    pub user_agent: String,
    /// Play the last channel automatically at start-up.
    pub resume_last_channel: bool,
    /// "system", "dark" or "light".
    pub theme: String,
    /// Sources whose current password is known to be in the credential
    /// store, so `save` can leave it out of the file without asking the
    /// store again (on macOS every read can show a Keychain prompt).
    #[serde(skip)]
    in_store: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            active_source: None,
            last_channel: None,
            favorites: BTreeSet::new(),
            volume: 100.0,
            muted: false,
            user_agent: iptv_player::http::DEFAULT_USER_AGENT.to_string(),
            resume_last_channel: true,
            theme: "system".into(),
            in_store: BTreeSet::new(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    if cfg!(target_os = "macos")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join("Library/Application Support").join(APP_DIR);
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(APP_DIR)
}

/// Large re-downloadable data (the guide cache): %LOCALAPPDATA% on Windows,
/// so it doesn't roam with the profile.
pub fn cache_dir() -> PathBuf {
    if cfg!(target_os = "macos")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join("Library/Caches").join(APP_DIR);
    }
    match std::env::var_os("LOCALAPPDATA") {
        Some(d) => PathBuf::from(d).join(APP_DIR),
        None => data_dir(),
    }
}

fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

impl Settings {
    /// Load settings. A file that can't be read is kept aside as
    /// `settings.json.bad-<time>` (and reported) instead of being overwritten.
    pub fn load() -> (Self, Option<String>) {
        let path = settings_path();
        let mut notice = None;
        let mut s: Settings = match std::fs::read(&path) {
            Err(_) => Settings::default(), // first run
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(s) => s,
                Err(e) => {
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let backup = path.with_file_name(format!("settings.json.bad-{stamp}"));
                    let _ = std::fs::rename(&path, &backup);
                    notice = Some(format!(
                        "Your settings file couldn't be read ({e}). It was kept as {} and the app started fresh.",
                        backup.display()
                    ));
                    Settings::default()
                }
            },
        };
        for src in &mut s.sources {
            if let SourceKind::Xtream { password, .. } = &mut src.kind
                && password.0.is_empty()
                && let Some(p) = secret_store::get(&src.id)
            {
                *password = Secret(p);
                s.in_store.insert(src.id.clone());
            }
        }
        (s, notice)
    }

    pub fn save(&self) -> Result<(), String> {
        let mut on_disk = self.clone();
        for src in &mut on_disk.sources {
            // Leave the password out of the file only when the credential
            // store is known to hold it. If the store couldn't be read (a
            // denied Keychain prompt), the password is empty here and stays so.
            if let SourceKind::Xtream { password, .. } = &mut src.kind
                && self.in_store.contains(&src.id)
            {
                *password = Secret::default();
            }
        }
        let dir = data_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(&on_disk).map_err(|e| e.to_string())?;
        let tmp = dir.join("settings.json.tmp");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            f.write_all(&json).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
        }
        // Antivirus or backup tools can hold the file briefly on Windows.
        let mut result = std::fs::rename(&tmp, settings_path());
        for _ in 0..3 {
            if result.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            result = std::fs::rename(&tmp, settings_path());
        }
        result.map_err(|e| e.to_string())
    }

    pub fn source(&self, id: &str) -> Option<&SourceConfig> {
        self.sources.iter().find(|s| s.id == id)
    }

    pub fn remove_source(&mut self, id: &str) {
        self.sources.retain(|s| s.id != id);
        self.in_store.remove(id);
        secret_store::delete(id);
        let prefix = format!("{id}/");
        self.favorites.retain(|f| !f.starts_with(&prefix));
        if self.active_source.as_deref() == Some(id) {
            self.active_source = self.sources.first().map(|s| s.id.clone());
        }
    }
}

/// Save a source's password in the Credential Manager / Keychain (called when
/// the user saves the playlist dialog). Empty passwords are never stored.
/// Returns false when the credential store refused the password.
impl Settings {
    pub fn store_password(&mut self, src: &SourceConfig) -> bool {
        self.in_store.remove(&src.id);
        if let SourceKind::Xtream { password, .. } = &src.kind
            && !password.0.is_empty()
        {
            if !secret_store::set(&src.id, password.expose()) {
                return false;
            }
            self.in_store.insert(src.id.clone());
        }
        true
    }
}

pub fn favorite_key(source_id: &str, channel_id: &str) -> String {
    format!("{source_id}/{channel_id}")
}

#[cfg(any(windows, target_os = "macos"))]
mod secret_store {
    use super::KEYRING_SERVICE;

    pub fn get(id: &str) -> Option<String> {
        keyring::Entry::new(KEYRING_SERVICE, id).ok()?.get_password().ok()
    }
    /// Returns true when the password is safely stored.
    pub fn set(id: &str, password: &str) -> bool {
        keyring::Entry::new(KEYRING_SERVICE, id).and_then(|e| e.set_password(password)).is_ok()
    }
    pub fn delete(id: &str) {
        if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, id) {
            let _ = e.delete_credential();
        }
    }
}

/// Other systems (only used for development): passwords stay in the file.
#[cfg(not(any(windows, target_os = "macos")))]
mod secret_store {
    pub fn get(_id: &str) -> Option<String> {
        let _ = super::KEYRING_SERVICE;
        None
    }
    pub fn set(_id: &str, _password: &str) -> bool {
        false
    }
    pub fn delete(_id: &str) {}
}
