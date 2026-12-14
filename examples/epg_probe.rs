//! Download and parse an XMLTV guide, printing timing and a sample.
//!   cargo run --release --example epg_probe -- URL_OR_FILE
use std::time::Instant;

fn main() {
    let src = std::env::args().nth(1).expect("usage: epg_probe URL_OR_FILE");
    let t = Instant::now();
    let bytes = if src.starts_with("http") {
        iptv_player::epg::download(&iptv_player::http::Http::default(), &src).expect("download failed")
    } else {
        std::fs::read(&src).expect("read failed")
    };
    println!("got {} MB in {:.1?}", bytes.len() / 1_000_000, t.elapsed());
    let now = chrono::Utc::now().timestamp();
    let t = Instant::now();
    let g = iptv_player::epg::parse(&bytes, now).expect("parse failed");
    println!("parsed in {:.1?}: {} channels, {} programs", t.elapsed(), g.programs.len(), g.program_count());
    let with_now = (0..g.programs.len()).filter(|&i| g.now_next(i, now).0.is_some()).count();
    println!("{with_now} channels have a program on now");
}
