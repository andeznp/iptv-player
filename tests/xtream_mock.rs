//! Runs the Xtream client against a tiny local fake panel.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;

use iptv_player::http::Http;
use iptv_player::sources::xtream::{XtreamClient, XtreamCredentials};
use iptv_player::model::{EpgSource, Secret, StreamRef};
use iptv_player::sources::{SourceConfig, SourceKind, load_source};
use iptv_player::Error;

fn fake_panel() -> String {
    serve(respond)
}

/// A server that answers 200 with an HTML page to everything (parked domain).
fn parked_domain() -> String {
    serve(|_| "<html><body>This domain is for sale</body></html>".into())
}

fn serve(respond: fn(&str) -> String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                    break;
                }
            }
            let path = request_line.split_whitespace().nth(1).unwrap_or("/").to_string();
            let body = respond(&path);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}")
}

fn respond(path: &str) -> String {
    let authed = path.contains("username=user") && path.contains("password=pa%24s");
    if !path.starts_with("/player_api.php") {
        return "not found".into();
    }
    if !authed {
        return r#"{"user_info":{"auth":0}}"#.into();
    }
    if path.contains("action=get_live_categories") {
        r#"[{"category_id":"1","category_name":"News","parent_id":0},{"category_id":"2","category_name":"Empty","parent_id":0}]"#.into()
    } else if path.contains("action=get_live_streams") {
        r#"[{"num":1,"name":"News 24","stream_type":"live","stream_id":101,"stream_icon":"http://logo/1.png","epg_channel_id":"news24.uk","category_id":"1","tv_archive":1},
            {"num":"2","name":"Orphan","stream_id":"102","stream_icon":"","epg_channel_id":null,"category_id":"99","tv_archive":0}]"#.into()
    } else if path.contains("action=get_short_epg") {
        r#"{"epg_listings":[{"title":"TGF0ZXI=","description":"","start_timestamp":"2000","stop_timestamp":"3000"},
                            {"title":"TmV3cw==","description":"VG9wIHN0b3JpZXM=","start_timestamp":"1000","stop_timestamp":"2000"}]}"#.into()
    } else {
        r#"{"user_info":{"auth":1,"status":"Active","exp_date":null,"max_connections":"1"},"server_info":{"timezone":"UTC"}}"#.into()
    }
}

fn creds(servers: Vec<String>, password: &str) -> XtreamCredentials {
    XtreamCredentials { servers, username: "user".into(), password: Secret(password.into()) }
}

#[test]
fn falls_back_to_working_server_and_loads_channels() {
    let good = fake_panel();
    // Port 1 on localhost refuses connections, standing in for a dead DNS.
    let client = XtreamClient::connect(Http::default(), creds(vec!["127.0.0.1:1".into(), good.clone()], "pa$s")).unwrap();
    assert_eq!(client.active_server(), good);
    assert_eq!(client.account.max_connections, Some(1));

    let p = client.load_live_playlist().unwrap();
    assert_eq!(p.channels.len(), 2);
    let names: Vec<_> = p.categories.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["News", "Other"], "empty category dropped, missing one added");
    assert_eq!(p.channels[0].stream, StreamRef::Xtream { stream_id: 101 });
    assert_eq!(client.stream_url(101), format!("{good}/live/user/pa%24s/101.ts"));
    assert!(p.channels[0].has_archive);
    assert_eq!(p.channels[1].logo, None);
    assert_eq!(p.epg_sources, vec![EpgSource::XtreamXmltv]);
    assert!(client.xmltv_url().contains("/xmltv.php?username=user&password=pa%24s"));
    assert!(!format!("{client:?}").contains("pa$s"));

    let epg = client.short_epg(101, 4).unwrap();
    assert_eq!(epg[0].title, "News");
    assert_eq!(epg[0].description, "Top stories");
    assert_eq!(epg[1].title, "Later");
}

#[test]
fn wrong_password_is_auth_error() {
    let good = fake_panel();
    let err = XtreamClient::connect(Http::default(), creds(vec![good], "nope")).unwrap_err();
    assert!(matches!(err, Error::Auth(_)), "{err}");
}

#[test]
fn all_dead_servers_reported() {
    let err = XtreamClient::connect(Http::default(), creds(vec!["127.0.0.1:1".into(), "127.0.0.1:2".into()], "x")).unwrap_err();
    match err {
        Error::AllServersFailed(list) => assert_eq!(list.len(), 2),
        other => panic!("unexpected {other}"),
    }
}

#[test]
fn m3u_get_php_link_uses_xtream_api() {
    let good = fake_panel();
    let cfg = SourceConfig::new(
        "Mine",
        SourceKind::M3u {
            location: format!("{good}/get.php?username=user&password=pa%24s&type=m3u_plus&output=ts"),
            epg_url: Some("  ".into()),
        },
    );
    let loaded = load_source(&Http::default(), &cfg).unwrap();
    assert!(loaded.xtream.is_some());
    assert_eq!(loaded.playlist.name, "Mine");
    assert_eq!(loaded.playlist.channels.len(), 2);
    assert_eq!(loaded.playlist.epg_sources, vec![EpgSource::XtreamXmltv], "blank EPG box ignored");
}

#[test]
fn m3u_from_file() {
    let dir = std::env::temp_dir().join(format!("iptv-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("list.m3u");
    std::fs::write(&file, "#EXTM3U\n#EXTINF:-1 group-title=\"Kids\",Toons\nhttp://x/1.ts\n").unwrap();
    // Quoted, as pasted from Explorer's "Copy as path".
    let cfg = SourceConfig::new(
        "File",
        SourceKind::M3u { location: format!("\"{}\"", file.display()), epg_url: Some("http://epg/guide.xml".into()) },
    );
    let loaded = load_source(&Http::default(), &cfg).unwrap();
    assert!(loaded.xtream.is_none());
    assert_eq!(loaded.playlist.channels[0].name, "Toons");
    assert_eq!(loaded.playlist.epg_sources, vec![EpgSource::Url("http://epg/guide.xml".into())]);
}

#[test]
fn parked_domain_falls_through_to_backup() {
    let parked = parked_domain();
    let good = fake_panel();
    let client = XtreamClient::connect(Http::default(), creds(vec![parked, good.clone()], "pa$s")).unwrap();
    assert_eq!(client.active_server(), good);
}

#[test]
fn errors_never_contain_password() {
    let parked = parked_domain();
    let cfg = SourceConfig::new(
        "x",
        SourceKind::M3u { location: format!("{parked}/get.php?username=user&password=TOPSECRET"), epg_url: None },
    );
    let err = load_source(&Http::default(), &cfg).err().expect("should fail");
    let text = format!("{err} {err:?}");
    assert!(!text.contains("TOPSECRET"), "{text}");

    let cfg = SourceConfig::new(
        "x",
        SourceKind::Xtream { servers: vec!["127.0.0.1:1".into()], username: "u".into(), password: Secret("TOPSECRET".into()), format: Default::default() },
    );
    assert!(!format!("{cfg:?}").contains("TOPSECRET"));
    let err = load_source(&Http::default(), &cfg).err().unwrap();
    assert!(!format!("{err} {err:?}").contains("TOPSECRET"));
}

/// A panel that answers HTTP 513 unless the client calls itself okhttp.
fn picky_panel() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut ok_agent = false;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                    break;
                }
                if h.to_ascii_lowercase().starts_with("user-agent:") && h.contains("okhttp") {
                    ok_agent = true;
                }
            }
            let path = request_line.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, body) = if ok_agent { ("200 OK", respond(&path)) } else { ("513 Blocked", String::new()) };
            let resp = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}")
}

#[test]
fn tries_other_user_agents_when_refused() {
    let panel = picky_panel();
    let client = XtreamClient::connect(Http::default(), creds(vec![panel], "pa$s")).unwrap();
    assert_eq!(client.user_agent(), "okhttp/4.12.0");
    assert_eq!(client.live_channels().unwrap().len(), 2);
}
