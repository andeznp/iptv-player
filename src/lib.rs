//! The desktop app's library: re-exports the shared provider logic from
//! `iptv-core` so the GUI (in `main.rs` and `app/`) can use it as before.

pub use iptv_core::*;
