//! Core library for the IPTV player: playlist sources (Xtream Codes and M3U),
//! the shared data model, and HTTP helpers. The GUI lives in `main.rs`.

pub mod epg;
pub mod error;
pub mod http;
pub mod model;
pub mod sources;

pub use error::{Error, Result};
pub use model::{Category, Channel, EpgEntry, Playlist};
pub use sources::{SourceConfig, load_source};
