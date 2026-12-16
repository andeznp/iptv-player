use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Mutex;

use super::*;

/// In-memory stand-in for the Android Keystore / iOS Keychain.
#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn get(&self, key: String) -> Option<String> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn set(&self, key: String, value: String) -> bool {
        self.0.lock().unwrap().insert(key, value);
        true
    }
    fn delete(&self, key: String) {
        self.0.lock().unwrap().remove(&key);
    }
}

/// Serves fixed bodies by path on a local port, on a thread. `routes` gets
/// the server's address, so bodies can link back to it.
fn serve(routes: impl FnOnce(&str) -> Vec<(&'static str, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes = Arc::new(routes(&base));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let routes = routes.clone();
            std::thread::spawn(move || {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            loop {
                let mut l = String::new();
                if reader.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
                    break;
                }
            }
            let path = first.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap().to_string();
            if path.starts_with("/slow") {
                std::thread::sleep(std::time::Duration::from_millis(800));
            }
            let mut out = stream;
            match routes.iter().find(|(p, _)| *p == path) {
                Some((_, body)) => {
                    let _ = write!(out, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                }
                None => {
                    let _ = write!(out, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
            }
            });
        }
    });
    base
}

fn xmltv(now: i64) -> String {
    let t = |ts: i64| chrono::DateTime::from_timestamp(ts, 0).unwrap().format("%Y%m%d%H%M%S +0000").to_string();
    format!(
        r#"<?xml version="1.0"?><tv>
<channel id="one.uk"><display-name>One</display-name></channel>
<programme start="{}" stop="{}" channel="one.uk"><title>Morning News</title><desc>Headlines</desc></programme>
<programme start="{}" stop="{}" channel="one.uk"><title>Weather</title></programme>
</tv>"#,
        t(now - 600),
        t(now + 600),
        t(now + 600),
        t(now + 1200)
    )
}

fn playlist(base: &str) -> String {
    format!(
        "#EXTM3U url-tvg=\"{base}/epg.xml?username=me&password=secret\"\n\
#EXTINF:-1 tvg-id=\"one.uk\" tvg-logo=\"http://logo/1.png\" group-title=\"News\",One HD\n\
#EXTVLCOPT:http-user-agent=Special/1.0\n\
{base}/live/1.ts\n\
#EXTINF:-1 group-title=\"Sport\",Sport Two\n\
{base}/live/2.ts\n\
#EXTINF:-1 group-title=\"Sport\",Sport Three Extra\n\
{base}/live/3.ts\n"
    )
}

fn setup() -> (tempfile::TempDir, Arc<MemSecrets>, Arc<IptvCore>, String) {
    let now = chrono::Utc::now().timestamp();
    let base = serve(|base| {
        vec![("/get.m3u", playlist(base)), ("/slow.m3u", playlist(base)), ("/epg.xml", xmltv(now))]
    });
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemSecrets::default());
    let core = IptvCore::new(
        dir.path().join("data").display().to_string(),
        dir.path().join("cache").display().to_string(),
        secrets.clone(),
    );
    (dir, secrets, core, base)
}

fn m3u_form(base: &str) -> SourceForm {
    SourceForm {
        id: None,
        name: "Test".into(),
        kind: SourceFormKind::M3u { location: format!("{base}/get.m3u?username=me&password=secret"), epg_url: None },
    }
}

#[test]
fn m3u_source_end_to_end() {
    let (dir, secrets, core, base) = setup();
    let id = core.save_source(m3u_form(&base)).unwrap();
    assert_eq!(core.active_source().as_deref(), Some(id.as_str()));

    let info = core.load(id.clone()).unwrap();
    assert_eq!(info.channel_count, 3);
    let names: Vec<_> = info.categories.iter().map(|c| (c.name.as_str(), c.count)).collect();
    assert_eq!(names, vec![("Favorites", 0), ("All channels", 3), ("News", 1), ("Sport", 2)]);
    assert_eq!(info.last_channel, None);

    let sport = core.channels(info.categories[3].id.clone());
    assert_eq!(sport.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["Sport Two", "Sport Three Extra"]);

    // Search: every word, any case.
    let found = core.search("three SPORT".into());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Sport Three Extra");
    assert!(core.search("  ".into()).is_empty());

    // Favorites.
    assert!(core.toggle_favorite(2));
    let favs = core.channels(FAVORITES_ID.into());
    assert_eq!(favs.len(), 1);
    assert!(favs[0].favorite);
    assert_eq!(core.playlist().unwrap().categories[0].count, 1);

    // Stream info carries the playlist's User-Agent and is remembered.
    let s = core.stream(0).unwrap();
    assert_eq!(s.url, format!("{base}/live/1.ts"));
    assert_eq!(s.user_agent, "Special/1.0");
    assert_eq!(core.stream(1).unwrap().user_agent, http::DEFAULT_USER_AGENT);
    assert!(!core.next_server());

    // Guide from the playlist header.
    let g = core.load_guide(false).unwrap();
    assert_eq!(g.matched, 1);
    let now = chrono::Utc::now().timestamp();
    let nn = core.now_next(vec![0, 1], now);
    assert_eq!(nn[0].now.as_ref().unwrap().title, "Morning News");
    assert_eq!(nn[0].next.as_ref().unwrap().title, "Weather");
    assert!(nn[1].now.is_none());
    assert_eq!(core.programs(0, now - 3600, now + 3600).len(), 2);

    // A fresh start (app restarted) remembers everything...
    let core2 = IptvCore::new(
        dir.path().join("data").display().to_string(),
        dir.path().join("cache").display().to_string(),
        secrets.clone(),
    );
    let info2 = core2.load(id.clone()).unwrap();
    assert_eq!(info2.last_channel, Some(1));
    assert_eq!(core2.channels(FAVORITES_ID.into()).len(), 1);
    // ...and the guide comes from the cache.
    assert_eq!(core2.load_guide(false).unwrap().matched, 1);

    // The settings file holds no login: the link is in the secret store.
    let file = std::fs::read_to_string(dir.path().join("data/settings.json")).unwrap();
    assert!(!file.contains("secret"), "{file}");
    assert!(!file.contains("get.m3u"), "{file}");

    // The edit form gets the link back.
    match core.source_form(id.clone()).unwrap().kind {
        SourceFormKind::M3u { location, .. } => assert!(location.contains("get.m3u")),
        k => panic!("{k:?}"),
    }

    core.remove_source(id.clone()).unwrap();
    assert!(core.sources().is_empty());
    assert!(secrets.get(id).is_none());
    assert!(core.playlist().is_none());
}

#[test]
fn xtream_password_never_in_file_and_kept_on_edit() {
    let (dir, secrets, core, _base) = setup();
    let form = SourceForm {
        id: None,
        name: "Panel".into(),
        kind: SourceFormKind::Xtream {
            servers: vec!["panel.example:8080/player_api.php".into(), "  ".into()],
            username: " user ".into(),
            password: "hunter2".into(),
            hls: false,
        },
    };
    let id = core.save_source(form).unwrap();
    let file = std::fs::read_to_string(dir.path().join("data/settings.json")).unwrap();
    assert!(!file.contains("hunter2"), "{file}");
    assert!(file.contains("http://panel.example:8080"), "{file}");

    // The form shows the saved password; saving it empty keeps the old one.
    let mut form = core.source_form(id.clone()).unwrap();
    match &mut form.kind {
        SourceFormKind::Xtream { password, username, hls, .. } => {
            assert_eq!(password, "hunter2");
            password.clear();
            assert_eq!(username, "user");
            *hls = true;
        }
        k => panic!("{k:?}"),
    }
    core.save_source(form).unwrap();
    assert!(secrets.get(id.clone()).unwrap().contains("hunter2"));
    assert_eq!(core.sources().len(), 1);

    // A new source needs a password.
    let err = core
        .save_source(SourceForm {
            id: None,
            name: "x".into(),
            kind: SourceFormKind::Xtream { servers: vec!["h".into()], username: "u".into(), password: "".into(), hls: false },
        })
        .unwrap_err();
    assert!(err.to_string().contains("password"), "{err}");
}

#[test]
fn playlist_link_must_be_a_web_link() {
    let (_dir, _secrets, core, _base) = setup();
    let form = |location: &str| SourceForm {
        id: None,
        name: "x".into(),
        kind: SourceFormKind::M3u { location: location.into(), epg_url: None },
    };
    // Without http:// it would be read as a file path, and the path (with the
    // login in it) shown in the error.
    let err = core.save_source(form("host:8080/get.php?username=u&password=p")).unwrap_err();
    assert!(!err.to_string().contains("password=p"), "{err}");
    assert!(core.save_source(form("/etc/passwd")).is_err());
    assert!(core.save_source(form("playlists/../../etc/passwd")).is_err());
    assert!(core.save_source(form("other/list.m3u")).is_err());
    assert!(core.save_source(form("HTTP://host/list.m3u")).is_ok());
}

#[test]
fn only_the_newest_load_is_kept() {
    let (_dir, _secrets, core, base) = setup();
    let slow = core
        .save_source(SourceForm {
            name: "Slow".into(),
            kind: SourceFormKind::M3u { location: format!("{base}/slow.m3u"), epg_url: None },
            id: None,
        })
        .unwrap();
    let fast = core.save_source(m3u_form(&base)).unwrap();
    // The slow playlist is still loading when the fast one is opened.
    let c = core.clone();
    let t = std::thread::spawn(move || c.load(slow));
    std::thread::sleep(std::time::Duration::from_millis(200));
    core.load(fast.clone()).unwrap();
    assert!(t.join().unwrap().is_err());
    assert_eq!(core.playlist().unwrap().source_id, fast);
    assert_eq!(core.active_source().as_deref(), Some(fast.as_str()));
}

#[test]
fn unreachable_server_is_a_network_error() {
    let (_dir, _secrets, core, _base) = setup();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let id = core
        .save_source(SourceForm {
            id: None,
            name: "Dead".into(),
            kind: SourceFormKind::Xtream { servers: vec![dead], username: "u".into(), password: "p".into(), hls: false },
        })
        .unwrap();
    match core.load(id) {
        Err(CoreError::Network { .. }) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn playlist_file_by_path_inside_the_app_folder() {
    // iOS moves the app's folder on every update: the iPhone app saves the
    // file's path inside its data folder, and the core resolves it on load.
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("playlists")).unwrap();
    std::fs::write(
        data.join("playlists/mine.m3u"),
        "#EXTM3U\n#EXTINF:-1 group-title=\"News\",One\nhttp://127.0.0.1:9/1.ts\n",
    )
    .unwrap();
    let core = IptvCore::new(
        data.display().to_string(),
        dir.path().join("cache").display().to_string(),
        Arc::new(MemSecrets::default()),
    );
    let id = core
        .save_source(SourceForm {
            id: None,
            name: "File".into(),
            kind: SourceFormKind::M3u { location: "playlists/mine.m3u".into(), epg_url: None },
        })
        .unwrap();
    assert_eq!(core.load(id.clone()).unwrap().channel_count, 1);
    match core.source_form(id).unwrap().kind {
        SourceFormKind::M3u { location, .. } => assert_eq!(location, "playlists/mine.m3u"),
        k => panic!("{k:?}"),
    }
}
