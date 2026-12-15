//! XMLTV program guide: download, parse and look up now/next.
//!
//! Guides can be large (the test provider's is ~76 MB), so parsing streams
//! through the file and keeps only programs inside a time window.

use std::collections::HashMap;
use std::io::Read;

use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeZone, Utc};
use quick_xml::events::Event;

use crate::error::{Error, Result};
use crate::model::{Channel, EpgEntry};

/// Programs older than this (before now) are dropped while parsing.
pub const KEEP_PAST_HOURS: i64 = 12;
/// Programs starting later than this (after now) are dropped.
pub const KEEP_FUTURE_HOURS: i64 = 72;
const MAX_DESCRIPTION: usize = 1000;

/// A parsed guide: programs per XMLTV channel, sorted by start time.
#[derive(Debug, Default, Clone)]
pub struct Guide {
    /// Programs per guide channel.
    pub programs: Vec<Vec<EpgEntry>>,
    /// Lowercased XMLTV channel id -> index into `programs`.
    pub by_id: HashMap<String, usize>,
    /// Normalized display name -> index into `programs`.
    pub by_name: HashMap<String, usize>,
}

impl Guide {
    pub fn is_empty(&self) -> bool {
        self.programs.iter().all(Vec::is_empty)
    }

    pub fn program_count(&self) -> usize {
        self.programs.iter().map(Vec::len).sum()
    }

    fn slot(&mut self, id: &str) -> usize {
        let key = id.trim().to_lowercase();
        if let Some(&i) = self.by_id.get(&key) {
            return i;
        }
        self.programs.push(Vec::new());
        let i = self.programs.len() - 1;
        self.by_id.insert(key, i);
        i
    }

    /// Add another guide's data (several EPG URLs for one playlist).
    pub fn merge(&mut self, other: Guide) {
        let mut remap = HashMap::new();
        for (id, idx) in other.by_id {
            let mine = self.slot(&id);
            remap.insert(idx, mine);
        }
        for (name, idx) in other.by_name {
            if let Some(&mine) = remap.get(&idx) {
                self.by_name.entry(name).or_insert(mine);
            }
        }
        for (idx, progs) in other.programs.into_iter().enumerate() {
            if let Some(&mine) = remap.get(&idx) {
                let list = &mut self.programs[mine];
                if list.is_empty() {
                    *list = progs;
                } else {
                    // Keep the first guide's programs; only fill time it doesn't cover.
                    let (first, last) = (list[0].start, list[list.len() - 1].stop);
                    list.extend(progs.into_iter().filter(|p| p.stop <= first || p.start >= last));
                    tidy(list);
                }
            }
        }
    }

    /// Find the guide channel for a playlist channel: by guide id first,
    /// then by name.
    pub fn find(&self, ch: &Channel) -> Option<usize> {
        if let Some(id) = &ch.epg_id
            && let Some(&i) = self.by_id.get(&id.trim().to_lowercase()) {
                return Some(i);
            }
        [ch.epg_name.as_deref(), Some(ch.name.as_str())]
            .into_iter()
            .flatten()
            .find_map(|n| self.by_name.get(&normalize_name(n)).copied())
    }

    /// The program on at `now` and the one after it.
    pub fn now_next(&self, idx: usize, now: i64) -> (Option<&EpgEntry>, Option<&EpgEntry>) {
        now_next(self.programs.get(idx).map_or(&[][..], Vec::as_slice), now)
    }
}

/// The program on at `now` and the one after it, in a sorted list.
pub fn now_next(list: &[EpgEntry], now: i64) -> (Option<&EpgEntry>, Option<&EpgEntry>) {
    // First program that ends after now.
    let pos = list.partition_point(|p| p.stop <= now);
    match list.get(pos) {
        Some(p) if p.start <= now => (Some(p), list.get(pos + 1)),
        Some(p) => (None, Some(p)),
        None => (None, None),
    }
}

/// Programs overlapping [from, to).
pub fn in_range(list: &[EpgEntry], from: i64, to: i64) -> &[EpgEntry] {
    let start = list.partition_point(|p| p.stop <= from);
    let end = list.partition_point(|p| p.start < to);
    if start < end { &list[start..end] } else { &[] }
}

/// Lowercase and drop quality tags and punctuation, so "BBC One HD" and
/// "bbc one" match.
pub fn normalize_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    // NFKC turns styled letters like "ᴴᴰ" into plain "HD".
    let lower = name.nfkc().collect::<String>().to_lowercase();
    let mut out = String::with_capacity(lower.len());
    // "+" stays: "ITV +1" (timeshift) is a different channel from "ITV 1".
    for word in lower.split(|c: char| !(c.is_alphanumeric() || c == '+')) {
        if word.is_empty() || matches!(word, "hd" | "fhd" | "uhd" | "sd" | "4k" | "hevc" | "raw" | "h265" | "1080p" | "720p") {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Download a guide (large files are allowed up to 10 minutes).
pub fn download(http: &crate::http::Http, url: &str) -> Result<Vec<u8>> {
    http.get_bytes_timeout(url, &[], Some(std::time::Duration::from_secs(600)))
}

/// Parse XMLTV bytes (plain or gzip-compressed), keeping programs between
/// `now - KEEP_PAST_HOURS` and `now + KEEP_FUTURE_HOURS`.
pub fn parse(bytes: &[u8], now: i64) -> Result<Guide> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(bytes)
            .read_to_end(&mut out)
            .map_err(|e| Error::Parse(format!("could not unzip the guide: {e}")))?;
        return parse_xml(&out, now);
    }
    parse_xml(bytes, now)
}

#[derive(PartialEq)]
enum Field {
    None,
    DisplayName,
    Title,
    Desc,
}

fn parse_xml(bytes: &[u8], now: i64) -> Result<Guide> {
    // quick-xml reads UTF-8; transcode guides declared in another encoding
    // (or that simply aren't valid UTF-8, e.g. Latin-1).
    let transcoded;
    let bytes = if std::str::from_utf8(crate::http::strip_bom(bytes)).is_ok() {
        bytes
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_lowercase();
        let enc = head
            .split_once("encoding=")
            .and_then(|(_, rest)| rest.trim_start_matches(['"', '\'']).split(['"', '\'']).next())
            .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
            .filter(|e| *e != encoding_rs::UTF_8)
            .unwrap_or(encoding_rs::WINDOWS_1252);
        transcoded = enc.decode_without_bom_handling(bytes).0.into_owned();
        // The declaration still names the old encoding; quick-xml ignores it.
        transcoded.as_bytes()
    };
    let keep_from = now - KEEP_PAST_HOURS * 3600;
    let keep_to = now + KEEP_FUTURE_HOURS * 3600;

    let mut reader = quick_xml::Reader::from_reader(crate::http::strip_bom(bytes));
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut guide = Guide::default();
    let mut saw_tv = false;

    let mut field = Field::None;
    let mut text = String::new();
    // Current <channel>
    let mut channel_id: Option<String> = None;
    // Current <programme>
    let mut prog: Option<(usize, i64, i64)> = None;
    let mut title = String::new();
    let mut desc = String::new();

    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| Error::Parse(format!("guide XML error at byte {}: {e}", reader.buffer_position())))?;
        match ev {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == "tv" => saw_tv = true,
            Event::Start(e) => match e.name().as_ref() {
                "channel" => channel_id = attr(&e, "id"),
                "display-name" if channel_id.is_some() => {
                    field = Field::DisplayName;
                    text.clear();
                }
                "programme" => {
                    let start = attr(&e, "start").and_then(|s| parse_time(&s));
                    let stop = attr(&e, "stop").and_then(|s| parse_time(&s));
                    // A stop at or before the start is as good as missing.
                    let stop = match (start, stop) {
                        (Some(a), Some(b)) if b <= a => None,
                        _ => stop,
                    };
                    let ch = attr(&e, "channel");
                    prog = match (start, ch) {
                        (Some(start), Some(ch)) => {
                            // Programs without a stop time run until the next one (see `tidy`).
                            let in_window = stop.unwrap_or(start + 6 * 3600) > keep_from && start < keep_to;
                            in_window.then(|| (guide.slot(&ch), start, stop.unwrap_or(NO_STOP)))
                        }
                        _ => None,
                    };
                    title.clear();
                    desc.clear();
                }
                "title" if prog.is_some() && title.is_empty() => {
                    field = Field::Title;
                    text.clear();
                }
                "desc" if prog.is_some() && desc.is_empty() => {
                    field = Field::Desc;
                    text.clear();
                }
                _ => {}
            },
            Event::Text(t) if field != Field::None => text.push_str(&t.xml10_content()),
            Event::CData(t) if field != Field::None => text.push_str(&t.into_inner()),
            Event::GeneralRef(r) if field != Field::None => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    text.push(c);
                } else {
                    text.push_str(match r.into_inner().as_ref() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    });
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "display-name" if field == Field::DisplayName => {
                    if let Some(id) = &channel_id {
                        let idx = guide.slot(id);
                        let key = normalize_name(&text);
                        if !key.is_empty() {
                            guide.by_name.entry(key).or_insert(idx);
                        }
                    }
                    field = Field::None;
                }
                "channel" => channel_id = None,
                "title" if field == Field::Title => {
                    title = text.trim().to_string();
                    field = Field::None;
                }
                "desc" if field == Field::Desc => {
                    desc = text.trim().chars().take(MAX_DESCRIPTION).collect();
                    field = Field::None;
                }
                "programme" => {
                    if let Some((idx, start, stop)) = prog.take() {
                        guide.programs[idx].push(EpgEntry {
                            start,
                            stop,
                            title: std::mem::take(&mut title),
                            description: std::mem::take(&mut desc),
                        });
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    if !saw_tv {
        return Err(Error::Parse("not an XMLTV guide".into()));
    }
    for list in &mut guide.programs {
        tidy(list);
        list.shrink_to_fit();
    }
    Ok(guide)
}

/// Sort, drop duplicates and make stop times consistent, so stops increase
/// along the list (the lookups binary-search on them):
/// - a program ends when the next one starts (overlaps trimmed),
/// - a missing or bad stop (before the start, e.g. midnight wrap) runs to
///   the next program, or 30 minutes for the last one.
fn tidy(list: &mut Vec<EpgEntry>) {
    list.sort_by_key(|p| p.start);
    list.dedup_by_key(|p| p.start);
    let n = list.len();
    for i in 0..n {
        let next_start = list.get(i + 1).map(|p| p.start);
        let p = &mut list[i];
        if p.stop == NO_STOP || p.stop <= p.start {
            p.stop = next_start.unwrap_or(p.start + 1800);
        }
        if let Some(ns) = next_start
            && p.stop > ns
        {
            p.stop = ns;
        }
    }
}

/// Marker for "no stop time given" until `tidy` fills it in.
const NO_STOP: i64 = i64::MIN;

fn attr(e: &quick_xml::events::BytesStart, name: &str) -> Option<String> {
    let a = e.try_get_attribute(name).ok()??;
    a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.into_owned())
}

/// XMLTV time: "20261212173000 +0100" (offset optional; UTC assumed).
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    // Digits first, then an optional offset with or without a space or colon:
    // "20261212173000 +0100", "20261212173000+01:00".
    let digit_len = s.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, rest) = s.split_at(digit_len);
    let offset_str: String = rest.trim().chars().filter(|c| *c != ':').collect();
    let offset = (!offset_str.is_empty()).then_some(offset_str.as_str());
    // Pad short forms like "202612121730".
    let mut d: String = digits.to_string();
    if d.len() < 12 {
        return None;
    }
    while d.len() < 14 {
        d.push('0');
    }
    let naive = NaiveDateTime::parse_from_str(&d[..14], "%Y%m%d%H%M%S").ok()?;
    let offset_secs = match offset {
        Some(o) if o.len() >= 5 && (o.starts_with('+') || o.starts_with('-')) => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let h: i32 = o.get(1..3)?.parse().ok()?;
            let m: i32 = o.get(3..5)?.parse().ok()?;
            sign * (h * 3600 + m * 60)
        }
        _ => 0,
    };
    let tz = FixedOffset::east_opt(offset_secs)?;
    let dt: DateTime<FixedOffset> = tz.from_local_datetime(&naive).single()?;
    Some(dt.with_timezone(&Utc).timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<!DOCTYPE tv SYSTEM "xmltv.dtd">
<tv generator-info-name="test">
  <channel id="BBC1.uk"><display-name>BBC One HD</display-name><icon src="x"/></channel>
  <channel id="news.uk"><display-name lang="en">Sky News</display-name></channel>
  <programme start="20261213100000 +0000" stop="20261213110000 +0000" channel="bbc1.uk">
    <title lang="en">Morning &amp; More</title><desc>News &#38; weather</desc>
  </programme>
  <programme start="20261213110000 +0000" stop="20261213123000 +0000" channel="BBC1.uk">
    <title><![CDATA[Bargain Hunt]]></title>
  </programme>
  <programme start="20261213130000 +0100" stop="20261213140000 +0100" channel="BBC1.uk">
    <title>Lunch</title>
  </programme>
  <programme start="20200101000000 +0000" stop="20200101010000 +0000" channel="BBC1.uk"><title>Old</title></programme>
  <programme start="20261213103000 +0000" channel="news.uk"><title>Headlines</title></programme>
</tv>"#;

    fn ts(s: &str) -> i64 {
        parse_time(s).unwrap()
    }

    #[test]
    fn parses_and_finds_now_next() {
        let now = ts("20261213103000 +0000");
        let g = parse(XML.as_bytes(), now).unwrap();
        let bbc = g.by_id["bbc1.uk"];
        assert_eq!(g.programs[bbc].len(), 3, "old program dropped, ids matched case-insensitively");
        let (cur, next) = g.now_next(bbc, now);
        assert_eq!(cur.unwrap().title, "Morning & More");
        assert_eq!(cur.unwrap().description, "News & weather");
        assert_eq!(next.unwrap().title, "Bargain Hunt");
        // Lunch is 13:00 +0100 = 12:00 UTC, so Bargain Hunt (till 12:30 UTC) is trimmed to 12:00.
        assert_eq!(g.programs[bbc][1].stop, ts("20261213120000 +0000"));
        let news = g.by_id["news.uk"];
        assert_eq!(g.programs[news][0].stop - g.programs[news][0].start, 1800);
    }

    #[test]
    fn matches_channels_by_id_then_name() {
        let g = parse(XML.as_bytes(), ts("20261213103000 +0000")).unwrap();
        let mut ch = Channel {
            id: "1".into(),
            name: "UK: Sky News ◉".into(),
            category_id: String::new(),
            logo: None,
            epg_id: Some("unknown.id".into()),
            epg_name: None,
            number: None,
            stream: crate::model::StreamRef::Xtream { stream_id: 1 },
            headers: vec![],
            has_archive: false,
            archive_days: None,
        };
        assert_eq!(g.find(&ch), None, "prefix 'UK:' keeps it from matching");
        ch.name = "Sky News HD".into();
        assert_eq!(g.find(&ch), Some(g.by_id["news.uk"]));
        ch.epg_id = Some("BBC1.UK".into());
        assert_eq!(g.find(&ch), Some(g.by_id["bbc1.uk"]));
        ch.epg_id = None;
        ch.name = "BBC One ᴴᴰ ◉".into();
        assert_eq!(g.find(&ch), Some(g.by_id["bbc1.uk"]), "styled HD tag and symbols ignored");
    }

    #[test]
    fn gzip_and_errors() {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(XML.as_bytes()).unwrap();
        let gz = enc.finish().unwrap();
        assert!(parse(&gz, ts("20261213103000 +0000")).is_ok());
        assert!(parse(b"<html>nope</html>", 0).is_err());
        assert_ne!(normalize_name("ITV +1"), normalize_name("ITV 1"));
    }

    #[test]
    fn merge_keeps_stops_sorted() {
        let mk = |s, e, t: &str| EpgEntry { start: s, stop: e, title: t.into(), description: String::new() };
        let mut a = Guide::default();
        let i = a.slot("x");
        a.programs[i] = vec![mk(100, 400, "long")];
        let mut b = Guide::default();
        let j = b.slot("x");
        b.programs[j] = vec![mk(0, 100, "before"), mk(200, 300, "inside"), mk(400, 500, "after")];
        a.merge(b);
        let titles: Vec<_> = a.programs[i].iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["before", "long", "after"]);
        assert_eq!(a.now_next(i, 300).0.unwrap().title, "long");
    }

    #[test]
    fn bad_and_missing_stops() {
        let xml = r#"<tv>
          <programme start="20261213233000 +0000" stop="20261213003000 +0000" channel="a"><title>Wrap</title></programme>
          <programme start="20261214010000 +0000" channel="a"><title>NoStop</title></programme>
          <programme start="20261214030000 +0000" stop="20261214040000 +0000" channel="a"><title>Late</title></programme>
        </tv>"#;
        let g = parse(xml.as_bytes(), ts("20261213230000 +0000")).unwrap();
        let l = &g.programs[g.by_id["a"]];
        assert_eq!(l[0].stop, ts("20261214010000 +0000"), "bad stop runs to next start");
        assert_eq!(l[1].stop, ts("20261214030000 +0000"), "missing stop runs to next start");
        assert!(l.windows(2).all(|w| w[0].stop <= w[1].stop));
    }

    #[test]
    fn latin1_guide() {
        let mut xml = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><tv><programme start=\"20261213100000 +0000\" stop=\"20261213110000 +0000\" channel=\"a\"><title>M".to_vec();
        xml.push(0xfc); // ü in Latin-1
        xml.extend_from_slice(b"nchen</title></programme></tv>");
        let g = parse(&xml, ts("20261213103000 +0000")).unwrap();
        assert_eq!(g.programs[g.by_id["a"]][0].title, "München");
    }

    #[test]
    fn times() {
        assert_eq!(ts("20261213120000 +01:00"), ts("20261213110000 +0000"));
        assert_eq!(ts("20261213120000+0100"), ts("20261213110000 +0000"));
        assert_eq!(ts("20261213120000 +0100"), ts("20261213110000 +0000"));
        assert_eq!(ts("20261213120000 -0230"), ts("20261213143000 +0000"));
        assert_eq!(ts("20261213120000"), ts("20261213120000 +0000"));
        assert!(parse_time("garbage").is_none());
    }

    #[test]
    fn range_and_now_next_edges() {
        let mk = |s, e| EpgEntry { start: s, stop: e, title: String::new(), description: String::new() };
        let l = vec![mk(0, 10), mk(10, 20), mk(30, 40)];
        assert_eq!(now_next(&l, 25).0, None);
        assert_eq!(now_next(&l, 25).1.unwrap().start, 30);
        assert_eq!(now_next(&l, 10).0.unwrap().start, 10);
        assert_eq!(in_range(&l, 5, 31).len(), 3);
        assert_eq!(in_range(&l, 20, 30).len(), 0);
    }
}
