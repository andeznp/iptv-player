//! Downloading guides with an on-disk cache, shared by every app version.
//! Each app passes its own cache folder.

use std::path::Path;
use std::time::{Duration, SystemTime};

use crate::epg::{self, Guide};
use crate::http::Http;

/// Guides are downloaded again when the cached copy is older than this.
pub const CACHE_MAX_AGE: Duration = Duration::from_secs(12 * 3600);

/// Download (or read from `dir`) and parse every guide URL, merged.
/// Blocking; run it on a background thread.
pub fn fetch_guide(http: &Http, dir: &Path, source_id: &str, urls: &[String], force: bool) -> Result<Guide, String> {
    let _ = std::fs::create_dir_all(dir);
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
                    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let tmp = cache.with_extension(format!("tmp{}-{n}", std::process::id()));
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

/// Delete the cached guides of a removed source.
pub fn remove_cache(dir: &Path, source_id: &str) {
    let prefix = format!("{}-", safe_file_name(source_id));
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Small stable hash for cache file names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

fn safe_file_name(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}
