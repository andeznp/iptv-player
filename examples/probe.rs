//! Command-line check of a playlist source, before the GUI exists.
//!
//! Xtream (repeat --server for backup addresses):
//!   cargo run --example probe -- --server http://host1 --server http://host2 --user NAME --pass PASSWORD
//! M3U (URL or file):
//!   cargo run --example probe -- --m3u "http://host/get.php?username=...&password=...&type=m3u_plus"

use iptv_player::http::Http;
use iptv_player::model::{Secret, StreamRef};
use iptv_player::sources::{SourceConfig, SourceKind, load_source};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut servers = Vec::new();
    let (mut user, mut pass, mut m3u) = (None, None, None);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--server" => servers.extend(it.next()),
            "--user" => user = it.next(),
            "--pass" => pass = it.next(),
            "--m3u" => m3u = it.next(),
            _ => {
                eprintln!("unknown argument {a}");
                std::process::exit(2);
            }
        }
    }

    let config = if let Some(location) = m3u {
        SourceConfig::new("probe", SourceKind::M3u { location, epg_url: None })
    } else if let (Some(username), Some(password), false) = (user, pass, servers.is_empty()) {
        SourceConfig::new(
            "probe",
            SourceKind::Xtream { servers, username, password: Secret(password), format: Default::default() },
        )
    } else {
        eprintln!("usage: probe --server URL [--server URL ...] --user NAME --pass PASSWORD\n       probe --m3u URL_OR_FILE");
        std::process::exit(2);
    };

    let started = std::time::Instant::now();
    let loaded = match load_source(&Http::default(), &config) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("FAILED: {e}");
            std::process::exit(1);
        }
    };
    let p = &loaded.playlist;
    println!("Loaded in {:.1?}", started.elapsed());
    if let Some(x) = &loaded.xtream {
        println!("Xtream server in use: {}", x.active_server());
        let a = &x.account;
        println!(
            "Account: {} | expires: {} | connections: {}/{}",
            a.status,
            a.expires_at.map(|t| t.to_string()).unwrap_or_else(|| "never".into()),
            a.active_connections.unwrap_or(0),
            a.max_connections.map(|m| m.to_string()).unwrap_or_else(|| "?".into())
        );
    }
    println!("{} categories, {} channels, {} EPG source(s)", p.categories.len(), p.channels.len(), p.epg_sources.len());
    let index = p.category_index();
    for c in p.categories.iter().take(10) {
        println!("  [{}] {} channels", c.name, index.get(&c.id).map_or(0, Vec::len));
    }
    // First channel that has a guide id (section headers like "#### 4K ####" have none).
    let with_epg = p.channels.iter().find(|c| c.epg_id.is_some() && matches!(c.stream, StreamRef::Xtream { .. }));
    if let (Some(x), Some(ch)) = (&loaded.xtream, with_epg) {
        let StreamRef::Xtream { stream_id } = ch.stream else { unreachable!() };
        println!("Short EPG for \"{}\":", ch.name);
        match x.short_epg(stream_id, 3) {
            Ok(list) if list.is_empty() => println!("  (no guide data)"),
            Ok(list) => list.iter().for_each(|e| println!("  {} -> {}  {}", e.start, e.stop, e.title)),
            Err(e) => println!("  error: {e}"),
        }
    }
}
