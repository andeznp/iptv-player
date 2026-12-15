//! Provider logic shared by every version of the IPTV player (desktop, Android,
//! later iOS): playlist sources (Xtream Codes and M3U), the XMLTV guide, the
//! data model and HTTP helpers. No UI and no video code lives here.

pub mod epg;
pub mod epg_cache;
pub mod error;
pub mod http;
pub mod model;
pub mod sources;

pub use error::{Error, Result};
pub use model::{Category, Channel, EpgEntry, Playlist};
pub use sources::{SourceConfig, load_source};
