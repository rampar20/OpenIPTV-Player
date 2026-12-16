//! Independent IPTV catalog helpers: M3U and public Xtream-style portals.
//!
//! This crate does not include any vendor UI, assets, or credentials. Users
//! supply playlists they are authorized to use.

pub mod about;
pub mod audio;
pub mod backup;
pub mod browse;
pub mod catchup;
pub mod epg;
pub mod error;
pub mod genres;
pub mod guide;
pub mod i18n;
pub mod m3u;
pub mod parental;
pub mod platform;
pub mod playlist;
pub mod series;
pub mod settings;
pub mod source;
pub mod store;
pub mod sync;
pub mod timeshift;
pub mod tmdb;
pub mod update;
pub mod xtream;

pub use catchup::{catchup_url, Catchup, CatchupSource};
pub use epg::{fetch_xmltv, guide_window, EpgData, Programme};
pub use error::{Error, Result};
pub use m3u::{parse_m3u, M3uEntry, M3uPlaylist};
pub use platform::InstallTarget;
pub use playlist::{
    catalog_from_m3u, demo_catalog, format_expiry, load_m3u, CatalogItem, ItemKind, LoadedPlaylist,
    PlaylistForm, PlaylistKind, SavedPlaylist, Section,
};
pub use xtream::{
    load_xtream, set_live_extension, XtreamAccount, XtreamCategory, XtreamClient, XtreamEpisode, XtreamSeason,
    XtreamSeriesDetails,
};
