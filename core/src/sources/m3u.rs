//! M3U / M3U8 (extended) playlist parser.
//!
//! Handles the common IPTV dialect:
//! ```text
//! #EXTM3U url-tvg="http://example.com/epg.xml"
//! #EXTINF:-1 tvg-id="bbc1.uk" tvg-name="BBC One" tvg-logo="http://..." group-title="UK",BBC One HD
//! http://example.com/live/1.ts
//! ```

use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::model::{Category, Channel, EpgSource, Playlist, StreamRef, dedupe_id};

const UNCATEGORIZED: &str = "Uncategorized";

pub fn parse(text: &str) -> Result<Playlist> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut playlist = Playlist::default();
    let mut cat_ids: HashMap<String, String> = HashMap::new();
    let mut seen_ids: HashMap<String, u32> = HashMap::new();

    let mut pending: Option<PendingEntry> = None;
    let mut saw_header = false;
    let mut saw_extinf = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = strip_prefix_ci(line, "#EXTM3U") {
            saw_header = true;
            let attrs = parse_attributes(rest);
            for key in ["url-tvg", "x-tvg-url", "tvg-url"] {
                if let Some(v) = attrs.get(key) {
                    for url in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        let src = EpgSource::Url(url.to_string());
                        if !playlist.epg_sources.contains(&src) {
                            playlist.epg_sources.push(src);
                        }
                    }
                }
            }
        } else if let Some(rest) = strip_prefix_ci(line, "#EXTINF:") {
            saw_extinf = true;
            pending = Some(PendingEntry::from_extinf(rest));
        } else if let Some(rest) = strip_prefix_ci(line, "#EXTGRP:") {
            if let Some(p) = pending.as_mut()
                && p.group.is_none() {
                    p.group = Some(rest.trim().to_string());
                }
        } else if let Some(rest) = strip_prefix_ci(line, "#EXTVLCOPT:") {
            if let (Some(p), Some((k, v))) = (pending.as_mut(), rest.split_once('=')) {
                let header = match k.trim().to_ascii_lowercase().as_str() {
                    "http-user-agent" => Some("User-Agent"),
                    "http-referrer" | "http-referer" => Some("Referer"),
                    "http-origin" => Some("Origin"),
                    _ => None,
                };
                if let Some(h) = header {
                    p.headers.push((h.to_string(), v.trim().to_string()));
                }
            }
        } else if line.starts_with('#') {
            // Other directives (#KODIPROP, comments) are ignored.
        } else if pending.is_none() && !is_stream_location(line) {
            // Stray text, e.g. an HTML error page served instead of a playlist.
        } else {
            let entry = pending.take().unwrap_or_default();
            let group = entry
                .group
                .clone()
                .filter(|g| !g.trim().is_empty())
                .unwrap_or_else(|| UNCATEGORIZED.to_string());
            let category_id = cat_ids
                .entry(group.clone())
                .or_insert_with(|| {
                    let id = format!("m3u:{group}");
                    playlist.categories.push(Category { id: id.clone(), name: group.clone() });
                    id
                })
                .clone();
            let name = entry
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| line.rsplit('/').next().unwrap_or(line).to_string());
            // Stable key: tvg-id, else name + group. Survives reordering of the list.
            let base = match &entry.epg_id {
                Some(id) => format!("m3u:id:{id}"),
                None => format!("m3u:n:{group}|{name}"),
            };
            playlist.channels.push(Channel {
                id: dedupe_id(&mut seen_ids, base),
                name,
                category_id,
                logo: entry.logo,
                epg_id: entry.epg_id,
                epg_name: entry.epg_name,
                number: entry.number,
                stream: StreamRef::Url(line.to_string()),
                headers: entry.headers,
                has_archive: entry.has_archive,
                archive_days: entry.archive_days,
            });
        }
    }

    if !saw_header && !saw_extinf && playlist.channels.is_empty() {
        return Err(Error::Parse("not an M3U playlist (no #EXTM3U header or entries)".into()));
    }
    Ok(playlist)
}

#[derive(Default)]
struct PendingEntry {
    name: Option<String>,
    group: Option<String>,
    logo: Option<String>,
    epg_id: Option<String>,
    epg_name: Option<String>,
    number: Option<u32>,
    headers: Vec<(String, String)>,
    has_archive: bool,
    archive_days: Option<u32>,
}

impl PendingEntry {
    fn from_extinf(rest: &str) -> Self {
        // `rest` is: <duration> [attributes...],<title>
        let (attr_part, title) = split_title(rest);
        let attrs = parse_attributes(attr_part);
        let non_empty = |k: &str| attrs.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

        let title = title.trim();
        let epg_name = non_empty("tvg-name");
        let name = if !title.is_empty() { Some(title.to_string()) } else { epg_name.clone() };
        let archive_days = non_empty("catchup-days").or_else(|| non_empty("tvg-rec")).and_then(|s| s.parse().ok());
        PendingEntry {
            name,
            group: non_empty("group-title"),
            logo: non_empty("tvg-logo"),
            epg_id: non_empty("tvg-id"),
            epg_name,
            number: non_empty("tvg-chno").and_then(|s| s.parse().ok()),
            headers: Vec::new(),
            has_archive: attrs.contains_key("catchup")
                || attrs.contains_key("catchup-source")
                || archive_days.is_some_and(|d: u32| d > 0),
            archive_days,
        }
    }
}

/// A bare line that is entirely a stream URL or a file path.
fn is_stream_location(line: &str) -> bool {
    if line.contains(char::is_whitespace) || line.contains('<') {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    const SCHEMES: [&str; 10] =
        ["http://", "https://", "rtmp://", "rtmps://", "rtsp://", "udp://", "rtp://", "mms://", "srt://", "file:"];
    SCHEMES.iter().any(|s| lower.starts_with(s)) || looks_like_path(line)
}

/// Split at the first comma that is not inside double quotes.
fn split_title(s: &str) -> (&str, &str) {
    let mut in_quotes = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => return (&s[..i], &s[i + 1..]),
            _ => {}
        }
    }
    (s, "")
}

/// Parse `key="value" key2=value2` pairs. Keys are lowercased.
fn parse_attributes(s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // skip to start of a key
        while i < b.len() && (b[i].is_ascii_whitespace()) {
            i += 1;
        }
        let key_start = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            continue; // bare token such as the duration "-1"
        }
        let key = s[key_start..i].to_ascii_lowercase();
        i += 1; // '='
        let value = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
            let quote = b[i];
            i += 1;
            let v_start = i;
            while i < b.len() && b[i] != quote {
                i += 1;
            }
            let v = &s[v_start..i.min(b.len())];
            i += 1; // closing quote
            v
        } else {
            let v_start = i;
            while i < b.len() && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            &s[v_start..i]
        };
        if !key.is_empty() {
            out.insert(key, value.to_string());
        }
    }
    out
}

fn looks_like_path(line: &str) -> bool {
    // Local files: C:\path\video.ts or /path/video.ts
    (line.len() > 2 && line.as_bytes()[1] == b':') || line.starts_with('/') || line.starts_with('\\')
}

fn strip_prefix_ci<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    if line.len() >= prefix.len() && line.is_char_boundary(prefix.len()) && line[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&line[prefix.len()..])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}#EXTM3U url-tvg=\"http://epg.example/guide.xml, http://epg.example/b.xml\"\r\n\
#EXTINF:-1 tvg-id=\"bbc1.uk\" tvg-name=\"BBC One\" tvg-logo=\"http://logo/bbc1.png\" group-title=\"UK, Main\" tvg-chno=\"101\",BBC One HD\r\n\
http://srv/live/u/p/1.ts\r\n\
\r\n\
#EXTINF:-1 tvg-id=\"cnn.us\" group-title=\"News\" catchup=\"default\",CNN\r\n\
#EXTVLCOPT:http-user-agent=Foo\r\n\
http://srv/live/u/p/2.ts\r\n\
#EXTINF:-1,No Group Channel\r\n\
#EXTGRP:Misc\r\n\
http://srv/live/u/p/3.m3u8\r\n\
#EXTINF:-1 group-title=\"News\",Sky News\r\n\
http://srv/live/u/p/4.ts\r\n\
http://bare.example/stream.ts\r\n";

    #[test]
    fn parses_sample() {
        let p = parse(SAMPLE).unwrap();
        assert_eq!(p.epg_sources, vec![EpgSource::Url("http://epg.example/guide.xml".into()), EpgSource::Url("http://epg.example/b.xml".into())]);
        assert_eq!(p.channels.len(), 5);
        let names: Vec<_> = p.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["UK, Main", "News", "Misc", UNCATEGORIZED]);

        let bbc = &p.channels[0];
        assert_eq!(bbc.name, "BBC One HD");
        assert_eq!(bbc.epg_id.as_deref(), Some("bbc1.uk"));
        assert_eq!(bbc.logo.as_deref(), Some("http://logo/bbc1.png"));
        assert_eq!(bbc.number, Some(101));
        assert_eq!(bbc.stream, StreamRef::Url("http://srv/live/u/p/1.ts".into()));
        assert_eq!(bbc.id, "m3u:id:bbc1.uk");
        assert_eq!(bbc.epg_name.as_deref(), Some("BBC One"));
        assert_eq!(p.channels[1].headers, vec![("User-Agent".to_string(), "Foo".to_string())]);

        assert!(p.channels[1].has_archive);
        assert_eq!(p.channels[1].category_id, p.channels[3].category_id);
        assert_eq!(p.channels[2].name, "No Group Channel");
        assert_eq!(p.channels[4].name, "stream.ts");
    }

    #[test]
    fn rejects_non_m3u() {
        assert!(parse("<html>Not found</html>").is_err());
        assert!(parse("<html><body>\n<a href=\"https://help.example\">help</a>\n</body></html>").is_err());
    }

    #[test]
    fn ids_survive_reordering() {
        let a = parse("#EXTM3U\n#EXTINF:-1 group-title=\"G\",One\nhttp://x/1\n#EXTINF:-1 group-title=\"G\",Two\nhttp://x/2\n").unwrap();
        let b = parse("#EXTM3U\n#EXTINF:-1 group-title=\"G\",New\nhttp://x/0\n#EXTINF:-1 group-title=\"G\",Two\nhttp://x/2\n#EXTINF:-1 group-title=\"G\",One\nhttp://x/1\n").unwrap();
        let id = |p: &Playlist, n: &str| p.channels.iter().find(|c| c.name == n).unwrap().id.clone();
        assert_eq!(id(&a, "One"), id(&b, "One"));
        assert_eq!(id(&a, "Two"), id(&b, "Two"));
        let dup = parse("#EXTM3U\n#EXTINF:-1,Same\nhttp://x/1\n#EXTINF:-1,Same\nhttp://x/2\n").unwrap();
        assert_ne!(dup.channels[0].id, dup.channels[1].id);
    }

    #[test]
    fn single_quoted_attributes() {
        let p = parse("#EXTM3U\n#EXTINF:-1 tvg-id='a.b' group-title='News',X\nhttp://x/1\n").unwrap();
        assert_eq!(p.channels[0].epg_id.as_deref(), Some("a.b"));
        assert_eq!(p.categories[0].name, "News");
    }

    #[test]
    fn title_with_comma_in_attribute() {
        let (attrs, title) = split_title("-1 group-title=\"A, B\",Name, with comma");
        assert_eq!(title, "Name, with comma");
        assert_eq!(parse_attributes(attrs).get("group-title").unwrap(), "A, B");
    }
}
