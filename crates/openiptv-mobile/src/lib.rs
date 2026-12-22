//! What the Android app can call in `openiptv-core`. UniFFI generates the Kotlin side
//! from these definitions. Logic belongs in core; this crate only translates types.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openiptv_core::about;
use openiptv_core::browse;
use openiptv_core::epg::Programme as CoreProgramme;
use openiptv_core::parental::{self, category_key, Attempts, Locks, PinCheck};
use openiptv_core::playlist::{PlaylistForm, PlaylistKind, SavedPlaylist};
use openiptv_core::series::{EpisodeChoice, SeasonChoice};
use openiptv_core::settings::{prefs_for, AutoUpdate, RefreshClock, CategoryMove, ChannelSort, DateFormat, PlaybackReport, Persisted, SavedItem, StreamFormat, WatchKind};
use openiptv_core::source::{in_saved_order, BrowseCategory, CatalogSource};
use openiptv_core::genres::MovieGenres;
use openiptv_core::tmdb::{effective_key, TmdbBus};
use openiptv_core::store::{load_from, save_to, SecretStore};
use openiptv_core::sync::client::{self as sync_client, Offer};
use openiptv_core::sync::profiles::{self, PickOutcome};
use openiptv_core::sync::streams::{self as core_streams, Begin, StreamAsk, StreamSlot};
use openiptv_core::sync::{self, HubNews};
use openiptv_core::settings::SyncRole;
use openiptv_core::{CatalogItem, InstallTarget, ItemKind};

uniffi::setup_scaffolding!();

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Live,
    Movie,
    Series,
}

impl From<ItemKind> for Kind {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::Live => Kind::Live,
            ItemKind::Movie => Kind::Movie,
            ItemKind::Series => Kind::Series,
        }
    }
}

impl From<Kind> for ItemKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Live => ItemKind::Live,
            Kind::Movie => ItemKind::Movie,
            Kind::Series => ItemKind::Series,
        }
    }
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Show a padlock. The PIN is needed to open what is inside.
    pub locked: bool,
    pub hidden: bool,
}

/// The Modern Home Screen's rows (#105): the order of its sections, and the categories of
/// Movies and Series it shows, chosen or picked at random.
#[derive(uniffi::Record, Clone, Debug)]
pub struct HomeLayout {
    /// LiveTV, Movies, and Series in the viewer's order.
    pub sections: Vec<Kind>,
    pub movie: Vec<Category>,
    pub series: Vec<Category>,
    /// The categories the viewer chose, by name; empty when Home picks them.
    pub movie_chosen: Vec<String>,
    pub series_chosen: Vec<String>,
}

/// How many titles a search found in one category.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct CategoryFound {
    pub name: String,
    pub count: u32,
}

/// How many titles a search found in one section.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SectionFound {
    pub kind: Kind,
    pub count: u32,
    pub categories: Vec<CategoryFound>,
}

impl From<Category> for BrowseCategory {
    fn from(category: Category) -> Self {
        BrowseCategory { id: category.id, name: category.name, kind: category.kind.into() }
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct Programme {
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub description: String,
}

impl From<CoreProgramme> for Programme {
    fn from(programme: CoreProgramme) -> Self {
        Programme { start: programme.start, stop: programme.stop, title: programme.title, description: programme.description }
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ResumeRow {
    pub item: Item,
    pub watch_id: String,
    pub parent_id: String,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub remaining: String,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinResult {
    Correct,
    /// The forgotten-PIN code was used, so the saved PIN is gone.
    PinRemoved,
    Wrong,
    /// Too many wrong tries. The value is seconds to wait.
    Wait { seconds: u64 },
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ParentalStatus {
    pub enabled: bool,
    pub pin_set: bool,
    /// A PIN must be entered before locked content or the lock settings open.
    pub blocking: bool,
    pub locked_count: u32,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveFormat {
    Default,
    MpegTs,
    Hls,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelOrder {
    Default,
    AToZ,
    ZToA,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshChoice {
    EveryTime,
    Daily,
    TwoDays,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveStep {
    Up,
    Down,
    Top,
}

/// How dates are written. Core's `DateFormat`.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    Long,
    Short,
    YearMonthDay,
    MonthDayYear,
}

impl From<DateFormat> for DateStyle {
    fn from(format: DateFormat) -> Self {
        match format {
            DateFormat::Long => DateStyle::Long,
            DateFormat::Short => DateStyle::Short,
            DateFormat::YearMonthDay => DateStyle::YearMonthDay,
            DateFormat::MonthDayYear => DateStyle::MonthDayYear,
        }
    }
}

impl From<DateStyle> for DateFormat {
    fn from(style: DateStyle) -> Self {
        match style {
            DateStyle::Long => DateFormat::Long,
            DateStyle::Short => DateFormat::Short,
            DateStyle::YearMonthDay => DateFormat::YearMonthDay,
            DateStyle::MonthDayYear => DateFormat::MonthDayYear,
        }
    }
}

/// Every date style, in Settings' order.
#[uniffi::export]
pub fn date_styles() -> Vec<DateStyle> {
    DateFormat::ALL.into_iter().map(DateStyle::from).collect()
}

/// The style as Settings lists it, with an example.
#[uniffi::export]
pub fn date_style_label(style: DateStyle) -> String {
    DateFormat::from(style).label().to_string()
}

/// A day in this style. `month` and `day` count from 1.
#[uniffi::export]
pub fn format_date(style: DateStyle, year: i32, month: u32, day: u32) -> String {
    DateFormat::from(style).format(year, month, day)
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct Preferences {
    pub time_24h: bool,
    pub date_style: DateStyle,
    pub live_format: LiveFormat,
    pub channel_order: ChannelOrder,
    pub subtitles_enabled: bool,
    pub subtitle_size: f32,
    pub language: String,
    pub refresh: RefreshChoice,
}

/// One of a title's cast, with TMDB's photo when there is one.
#[derive(uniffi::Record, Clone, Debug)]
pub struct CastMember {
    pub name: String,
    pub photo: Option<String>,
}

/// Where a series page starts: positions in its seasons and that season's episodes.
#[derive(uniffi::Record, Clone, Debug)]
pub struct EpisodeSpot {
    pub season: u32,
    pub episode: u32,
}

/// What TMDB found for a title.
#[derive(uniffi::Record, Clone, Debug)]
pub struct ArtworkInfo {
    pub id: String,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub overview: Option<String>,
    pub cast: Vec<CastMember>,
}

/// What the player reports when it stops.
#[derive(uniffi::Record, Clone, Debug)]
pub struct Viewing {
    pub item: Item,
    /// The episode's id, or the title's own.
    pub watch_id: String,
    /// The series of an episode. Otherwise empty.
    pub parent_id: String,
    pub episode_play_url: String,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub ended: bool,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct Episode {
    pub code: String,
    pub title: String,
    pub duration: String,
    pub play_url: String,
    /// The episode's still, or the series poster when the panel has none.
    pub image: Option<String>,
    /// The episode's own plot, empty when the panel has none.
    pub plot: String,
}

impl From<EpisodeChoice> for Episode {
    fn from(episode: EpisodeChoice) -> Self {
        Episode {
            code: episode.code,
            title: episode.title,
            duration: episode.duration,
            play_url: episode.play_url,
            image: episode.image,
            plot: episode.plot,
        }
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct Season {
    pub number: u32,
    pub episodes: Vec<Episode>,
}

impl From<SeasonChoice> for Season {
    fn from(season: SeasonChoice) -> Self {
        Season { number: season.number, episodes: season.episodes.into_iter().map(Episode::from).collect() }
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct SeriesDetails {
    pub plot: String,
    pub backdrop: Option<String>,
    pub seasons: Vec<Season>,
    /// The series' id on TMDB, when the panel gives it. Pass it to `request_artwork`.
    pub tmdb_id: Option<u64>,
    /// What else the panel says, for the information window (#79).
    pub facts: Vec<Fact>,
    pub genres: Vec<String>,
}

/// One line of a title's information window (#79), such as "Director" and who it was.
#[derive(uniffi::Record, Clone, Debug)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

impl From<openiptv_core::xtream::Fact> for Fact {
    fn from(fact: openiptv_core::xtream::Fact) -> Self {
        Fact { label: fact.label, value: fact.value }
    }
}

/// What a panel says about a movie beyond its listing.
#[derive(uniffi::Record, Clone, Debug)]
pub struct MovieDetails {
    pub plot: String,
    pub backdrop: Option<String>,
    pub cast: Vec<String>,
    /// The movie's id on TMDB, when the panel gives it. Pass it to `request_artwork`.
    pub tmdb_id: Option<u64>,
    /// What else the panel says, for the information window (#79).
    pub facts: Vec<Fact>,
    pub genres: Vec<String>,
}

/// One language a title's audio drop-down offers (#113).
#[derive(uniffi::Record, Clone, Debug)]
pub struct AudioLanguage {
    pub code: String,
    /// The language's own name.
    pub label: String,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub group: String,
    pub kind: Kind,
    pub poster: Option<String>,
    pub play_url: String,
    pub user_agent: Option<String>,
    pub referrer: Option<String>,
    pub epg_id: Option<String>,
    /// Days of TV archive. Zero means none.
    pub archive_days: u32,
    /// Show a padlock.
    pub locked: bool,
    /// Needs the PIN to open. Its artwork and guide stay hidden.
    pub blocked: bool,
    /// When the panel added it, in seconds since 1970. 0 when unknown.
    pub added: u64,
    /// The panel's rating in tenths, out of 100. 0 when unrated.
    pub rating: u16,
    /// Such as "Comedy", when the panel lists them (#78). Movies' usually come from TMDB through
    /// `PlaylistStore::genres_of_titles`.
    pub genres: Vec<String>,
    /// The title's id on TMDB, when its panel lists it.
    pub tmdb: Option<u64>,
}

/// How Movies and Series order a category's titles, as core's `TitleOrder`.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleOrder {
    Latest,
    Popular,
    Az,
    Za,
}

impl From<TitleOrder> for browse::TitleOrder {
    fn from(order: TitleOrder) -> Self {
        match order {
            TitleOrder::Latest => browse::TitleOrder::Latest,
            TitleOrder::Popular => browse::TitleOrder::Popular,
            TitleOrder::Az => browse::TitleOrder::Az,
            TitleOrder::Za => browse::TitleOrder::Za,
        }
    }
}

impl From<browse::TitleOrder> for TitleOrder {
    fn from(order: browse::TitleOrder) -> Self {
        match order {
            browse::TitleOrder::Latest => TitleOrder::Latest,
            browse::TitleOrder::Popular => TitleOrder::Popular,
            browse::TitleOrder::Az => TitleOrder::Az,
            browse::TitleOrder::Za => TitleOrder::Za,
        }
    }
}

/// Every order, as the list beside Movies and Series offers them.
#[uniffi::export]
pub fn title_orders() -> Vec<TitleOrder> {
    browse::TitleOrder::ALL.into_iter().map(TitleOrder::from).collect()
}

/// What the list calls an order.
#[uniffi::export]
pub fn title_order_label(order: TitleOrder) -> String {
    browse::TitleOrder::from(order).label().to_string()
}

/// The titles in this order. Ties, and titles a playlist gives no date or rating for, keep their place.
#[uniffi::export]
pub fn order_titles(mut items: Vec<Item>, order: TitleOrder) -> Vec<Item> {
    browse::order_titles(&mut items, order.into(), |item| (item.title.clone(), item.added, item.rating));
    items
}

impl From<CatalogItem> for Item {
    fn from(item: CatalogItem) -> Self {
        Item {
            archive_days: item.catchup_info.as_ref().map_or(0, |catchup| catchup.days),
            epg_id: item.epg_id,
            locked: false,
            blocked: false,
            id: item.id,
            title: item.title,
            group: item.group,
            kind: item.kind.into(),
            poster: item.poster,
            play_url: item.play_url,
            user_agent: item.user_agent,
            referrer: item.referrer,
            added: item.added,
            rating: item.rating,
            genres: item.genres,
            tmdb: item.tmdb,
        }
    }
}

impl From<Item> for CatalogItem {
    fn from(item: Item) -> Self {
        CatalogItem {
            id: item.id,
            title: item.title,
            group: item.group,
            kind: item.kind.into(),
            poster: item.poster,
            backdrop: None,
            play_url: item.play_url,
            user_agent: item.user_agent,
            referrer: item.referrer,
            catchup: false,
            catchup_info: None,
            epg_id: item.epg_id,
            added: item.added,
            rating: item.rating,
            genres: item.genres,
            tmdb: item.tmdb,
        }
    }
}

#[derive(uniffi::Error, thiserror::Error, Debug)]
#[uniffi(flat_error)]
pub enum PlaylistError {
    #[error("{0}")]
    Failed(String),
}

/// A saved playlist as the list screen shows it. Holds no passwords or URLs.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct PlaylistInfo {
    pub id: String,
    pub name: String,
    pub is_demo: bool,
    pub expires: Option<String>,
    pub active: bool,
    /// Came from the Sync Hub, so only the hub can change it.
    pub synced: bool,
    /// Sent by the Sync Hub, even while the hub is away. Playlists lists these apart.
    pub from_hub: bool,
}

/// What `begin_stream` found: play, or every connection is held, by these.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct StreamBegin {
    pub play: bool,
    pub max: u32,
    pub holders: Vec<StreamHolderInfo>,
    /// The Sync Hub's admin closed this profile's connection to the playlist a moment ago (#115).
    pub closed: bool,
}

/// Another device's hold on one of the account's connections.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct StreamHolderInfo {
    pub hold: String,
    /// "Kid on Living Room TV" while profiles are on, else the device.
    pub device: String,
    pub title: String,
}

/// At launch, another playlist to open because the open one is in use by other users (#40).
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct LaunchNotice {
    /// The playlist to open, or empty to keep the one open.
    pub open_id: String,
    pub title: String,
    pub message: String,
}

/// Who uses a playlist on other devices, for the Playlists page (#40).
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct PlaylistUse {
    pub id: String,
    /// "Kid on Living Room TV, Office PC".
    pub users: String,
    /// Only who, for a phone's narrower row: "Kid, Office PC", a device standing in for a user
    /// while profiles are off (#49).
    pub names: String,
    /// No connection is left for this device's user, so it cannot be chosen (#64).
    pub full: bool,
}

/// This device's pairing with a Sync Hub.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SyncStatus {
    pub paired: bool,
    pub server_name: String,
    pub address: String,
    /// The profile this device signed in as, whose name it shows. Empty when it paired with an
    /// access token, or signed in with the admin's login.
    pub signed_in_as: String,
}

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum SyncCheck {
    NotPaired,
    NoChange,
    /// New settings are waiting for `sync_apply`.
    Ready,
    /// The hub has a new list this device has not agreed to follow. Answer with `sync_accept`
    /// or `sync_unpair`.
    NewList { name: String },
    Offline { message: String },
    Removed { message: String },
}

/// One of the Sync Hub's profiles.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub has_pin: bool,
    /// Opened last on this device, so the list starts on it.
    pub last_used: bool,
    /// The picture set on the hub, a small JPEG or PNG. None shows the initial.
    pub picture: Option<Vec<u8>>,
}

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum ProfileOpen {
    Opened,
    WrongPin,
    /// Too many wrong tries. The value is seconds to wait.
    Wait { seconds: u64 },
    /// The hub no longer has it.
    Gone,
}

/// What sending a profile to the hub brought back.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileSynced {
    Unchanged,
    /// What the screens list changed.
    Changed,
    /// Changed, and a playlist went back to the hub's category order: run `sync_check` for it.
    CheckHub,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SyncDefaults {
    pub port: u16,
    pub service: String,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct PlaylistFields {
    pub name: String,
    pub xtream: bool,
    pub host: String,
    pub username: String,
    pub password: String,
    pub m3u_url: String,
    pub epg_url: String,
}

impl From<PlaylistFields> for PlaylistForm {
    fn from(fields: PlaylistFields) -> Self {
        PlaylistForm {
            name: fields.name,
            xtream: fields.xtream,
            host: fields.host,
            username: fields.username,
            password: fields.password,
            m3u_url: fields.m3u_url,
            epg_url: fields.epg_url,
        }
    }
}

/// Android's side of `SecretStore`, implemented in Kotlin.
#[uniffi::export(callback_interface)]
pub trait SecretVault: Send + Sync {
    fn get(&self, name: String) -> Option<String>;
    fn set(&self, name: String, value: String) -> bool;
    fn delete(&self, name: String);
}

struct Vault(Box<dyn SecretVault>);

impl SecretStore for Vault {
    fn get(&self, name: &str) -> Option<String> {
        self.0.get(name.to_string())
    }

    fn set(&self, name: &str, value: &str) -> bool {
        self.0.set(name.to_string(), value.to_string())
    }

    fn delete(&self, name: &str) {
        self.0.delete(name.to_string());
    }
}

struct Saved {
    state: Persisted,
    /// Secrets the store is known to hold, as `store::save_to` needs.
    stored: BTreeMap<String, String>,
}

/// The viewer's saved playlists.
#[derive(uniffi::Object)]
pub struct PlaylistStore {
    path: PathBuf,
    vault: Vault,
    saved: Mutex<Saved>,
    /// The playlist being browsed. Shared so a slow fetch does not hold a lock.
    open: Mutex<Option<Arc<CatalogSource>>>,
    /// One correct PIN opens everything until the app closes.
    pin: Mutex<PinGate>,
    tmdb: Mutex<TmdbBus>,
    /// Movies' genres from TMDB, for the Genre choice (#78).
    movie_genres: MovieGenres,
    notice: Option<String>,
    /// Settings from the Sync Hub, until the screen is free to apply them.
    sync_waiting: Mutex<Option<Offer>>,
    /// A new list on the hub, until the viewer answers.
    sync_prompt: Mutex<Option<Offer>>,
    refresh_clock: Mutex<RefreshClock>,
    /// Wrong profile PINs, apart from the parental PIN's.
    profile_attempts: Mutex<Attempts>,
    /// This device's hold on one of the account's connections, through the Sync Hub.
    streams: StreamSlot,
    /// The page on this network that saves a backup to another device, or takes one back (#29).
    backup_share: Mutex<Option<openiptv_core::backup::BackupShare>>,
    /// A backup sent from that page, until it is restored or the page closes.
    backup_received: Mutex<Option<Vec<u8>>>,
    /// The categories Home picked at random, by playlist and section, kept until the app
    /// closes so Home does not change each time the viewer comes back to it (#105).
    home_picked: Mutex<std::collections::HashMap<(String, Kind), Vec<String>>>,
}

#[derive(Default)]
struct PinGate {
    unlocked: bool,
    attempts: Attempts,
}

const SEARCH_LIMIT: u32 = 2_000;

impl PlaylistStore {
    /// Takes settings from the hub. True when the open playlist must be opened again.
    fn take_synced(&self, apply: impl FnOnce(&mut Persisted)) -> bool {
        let mut saved = self.saved.lock().expect("library");
        if saved.state.sync.role != SyncRole::Client {
            return false;
        }
        let playlist = saved.state.playlists.get(saved.state.active_playlist).cloned();
        let format = saved.state.live_stream_format;
        apply(&mut saved.state);
        let reopen = saved.state.playlists.get(saved.state.active_playlist) != playlist.as_ref()
            || saved.state.live_stream_format != format;
        self.save(&mut saved);
        self.tmdb.lock().expect("tmdb").set_key(effective_key(&saved.state.tmdb_api_key));
        self.movie_genres.set_key(effective_key(&saved.state.tmdb_api_key));
        reopen
    }

    fn save(&self, saved: &mut Saved) {
        save_to(&self.path, &saved.state, &mut saved.stored, &self.vault);
    }

    fn locks(&self, state: &Persisted) -> Locks {
        Locks::new(state, self.pin.lock().expect("pin").unlocked)
    }

    /// Mark what is locked, and hide the artwork of what needs a PIN.
    fn listed(&self, kind: Kind, mut items: Vec<CatalogItem>) -> Vec<Item> {
        if kind == Kind::Live {
            let order = self.saved.lock().expect("library").state.live_channel_sort;
            openiptv_core::browse::sort_channels(&mut items, order);
        }
        self.dress(items)
    }

    fn dress(&self, items: Vec<CatalogItem>) -> Vec<Item> {
        let saved = self.saved.lock().expect("library");
        let locks = self.locks(&saved.state);
        items
            .into_iter()
            .filter(|item| !locks.hidden(item))
            .map(|item| {
                let locked = locks.marked(&item);
                let blocked = locks.blocked(&item);
                let mut dressed = Item::from(item);
                dressed.locked = locked;
                dressed.blocked = blocked;
                if blocked {
                    dressed.poster = None;
                }
                dressed
            })
            .collect()
    }

    fn resolved(&self, saved_items: Vec<SavedItem>) -> Result<Vec<Item>, PlaylistError> {
        let source = self.source()?;
        Ok(self.dress(saved_items.iter().filter_map(|saved| source.resolve(saved)).collect()))
    }

    /// Categories a search leaves out: those the viewer hid, and locked ones for a profile
    /// that hides locked content.
    fn hidden_categories(&self) -> HashMap<ItemKind, HashSet<String>> {
        let saved = self.saved.lock().expect("library");
        let locks = self.locks(&saved.state);
        [ItemKind::Live, ItemKind::Movie, ItemKind::Series]
            .into_iter()
            .map(|kind| {
                let names = prefs_for(&saved.state, kind)
                    .iter()
                    .filter(|pref| pref.hidden || locks.category_hidden(kind, &pref.name))
                    .map(|pref| pref.name.clone())
                    .collect();
                (kind, names)
            })
            .collect()
    }

    fn source(&self) -> Result<Arc<CatalogSource>, PlaylistError> {
        self.open
            .lock()
            .expect("open playlist")
            .clone()
            .ok_or_else(|| PlaylistError::Failed("No playlist is open.".into()))
    }
}

impl PlaylistStore {
    /// A series from its panel, with the episodes' plots the panel leaves out from TMDB (#87),
    /// when the viewer has a key.
    fn series_with_plots(&self, item: Item) -> Result<openiptv_core::series::SeriesDetails, PlaylistError> {
        let mut details = self.source()?.series(&item.into()).map_err(|err| PlaylistError::Failed(err.to_string()))?;
        openiptv_core::series::add_episode_plots(&mut details, &self.tmdb_key(), openiptv_core::i18n::language());
        Ok(details)
    }
}

#[uniffi::export]
impl PlaylistStore {
    #[uniffi::constructor]
    /// `cache_dir` holds what can be fetched again, such as TMDB's answers. On Android it is
    /// the app's cache folder, which the system clears when storage runs low.
    pub fn new(settings_path: String, cache_dir: String, vault: Box<dyn SecretVault>) -> Arc<Self> {
        let path = PathBuf::from(settings_path);
        let vault = Vault(vault);
        let mut stored = BTreeMap::new();
        let (state, notice) = load_from(&path, &mut stored, &vault);
        let tmdb_cache = PathBuf::from(&cache_dir).join("tmdb-cache.json");
        move_old_tmdb_cache(&path.with_file_name("tmdb-cache.json"), &tmdb_cache);
        let tmdb = TmdbBus::new(effective_key(&state.tmdb_api_key), tmdb_cache);
        let movie_genres = MovieGenres::new(effective_key(&state.tmdb_api_key), PathBuf::from(&cache_dir).join("genre-cache.json"));
        Arc::new(PlaylistStore {
            path,
            vault,
            saved: Mutex::new(Saved { state, stored }),
            open: Mutex::new(None),
            pin: Mutex::new(PinGate::default()),
            tmdb: Mutex::new(tmdb),
            movie_genres,
            notice,
            sync_waiting: Mutex::new(None),
            backup_share: Mutex::new(None),
            backup_received: Mutex::new(None),
            sync_prompt: Mutex::new(None),
            profile_attempts: Mutex::new(Attempts::default()),
            refresh_clock: Mutex::new(RefreshClock::default()),
            streams: StreamSlot::new(),
            home_picked: Mutex::new(Default::default()),
        })
    }

    /// Asks the Sync Hub for one of the account's connections before anything plays. Blocks
    /// for at most a few seconds, so call it off the main thread. Plays when the hub cannot be
    /// asked. When every one is held, `play` is false: what plays elsewhere is never stopped.
    /// `take`: the viewer chose to play this, so it may take this user's own connection from
    /// another of their devices (#40). False for a preview the app starts by itself.
    pub fn begin_stream(&self, title: String, take: bool) -> StreamBegin {
        let max = self.open.lock().expect("open playlist").as_ref().map_or(0, |source| source.connections);
        let (account, hub) = {
            let saved = self.saved.lock().expect("library");
            let account = match saved.state.playlists.get(saved.state.active_playlist).map(|playlist| &playlist.kind) {
                Some(PlaylistKind::Xtream(account)) => Some(core_streams::account_key(account)),
                _ => None,
            };
            let hub = saved.state.sync.client.clone().filter(|_| saved.state.sync.role == SyncRole::Client);
            (account, hub)
        };
        let Some(account) = account.filter(|_| max > 0) else {
            self.streams.end();
            return StreamBegin { play: true, max: 0, holders: Vec::new(), closed: false };
        };
        let profile = core_streams::user_profile(&self.saved.lock().expect("library").state);
        match self.streams.begin(hub.as_ref(), StreamAsk { account, max, title, profile, take }) {
            Begin::Play => StreamBegin { play: true, max, holders: Vec::new(), closed: false },
            Begin::Closed => StreamBegin { play: false, max, holders: Vec::new(), closed: true },
            Begin::Full { max, holders } => StreamBegin {
                play: false,
                max,
                holders: holders
                    .into_iter()
                    .map(|holder| StreamHolderInfo {
                        device: if holder.device.is_empty() { String::new() } else { core_streams::holder_label(&holder) },
                        hold: holder.hold,
                        title: holder.title,
                    })
                    .collect(),
                closed: false,
            },
        }
    }

    /// The device that took this one's connection, once, when the same user started playing
    /// there: what plays here should stop and say so (#40). Empty when the Sync Hub's admin
    /// closed it (#115).
    pub fn stream_taken(&self) -> Option<String> {
        self.streams.taken()
    }

    /// Asked once the open playlist has loaded at launch: whether it is in use by other users,
    /// and if so which playlist to open instead (#40). Blocks for a few seconds at most.
    pub fn launch_check(&self) -> Option<LaunchNotice> {
        let max = self.open.lock().expect("open playlist").as_ref().map_or(0, |source| source.connections);
        if max == 0 {
            return None;
        }
        let state = self.saved.lock().expect("library").state.clone();
        let name = |index: usize| state.playlists.get(index).map(|playlist| playlist.name.clone()).unwrap_or_default();
        let open = name(state.active_playlist);
        match core_streams::launch_choice(&state, max) {
            core_streams::LaunchChoice::Keep => None,
            core_streams::LaunchChoice::Switch { to, in_use_by } => {
                let by = if in_use_by.is_empty() { String::new() } else { format!(" by {}", in_use_by.join(", ")) };
                Some(LaunchNotice {
                    open_id: state.playlists[to].id.clone(),
                    title: "Playlist in use".into(),
                    message: format!("{open} is in use{by}, so {} is open instead.", name(to)),
                })
            }
            core_streams::LaunchChoice::AllInUse { demo } => Some(LaunchNotice {
                open_id: demo.map(|demo| state.playlists[demo].id.clone()).unwrap_or_default(),
                title: "All playlists are in use".into(),
                message: format!(
                    "Every playlist you have is in use on other devices.{}",
                    if demo.is_some() { " The Demo playlist is open instead." } else { "" }
                ),
            }),
        }
    }

    /// Who uses each playlist on other devices, from the Sync Hub. Empty when not paired or
    /// the hub cannot say. Blocks for a few seconds at most.
    pub fn playlist_users(&self) -> Vec<PlaylistUse> {
        let max = self.open.lock().expect("open playlist").as_ref().map_or(0, |source| source.connections);
        let state = self.saved.lock().expect("library").state.clone();
        core_streams::playlist_uses(&state, max)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, used)| !used.holders.is_empty())
            .filter_map(|(index, used)| {
                Some(PlaylistUse {
                    id: state.playlists.get(index)?.id.clone(),
                    users: used.holders.iter().map(core_streams::holder_label).collect::<Vec<_>>().join(", "),
                    names: used.holders.iter().map(|holder| if holder.user.is_empty() { holder.device.clone() } else { holder.user.clone() }).collect::<Vec<_>>().join(", "),
                    full: used.full_for_me(),
                })
            })
            .collect()
    }

    /// Lets the connection go, once nothing plays.
    pub fn end_stream(&self) {
        self.streams.end();
    }

    /// Set when the saved settings could not be read.
    pub fn startup_notice(&self) -> Option<String> {
        self.notice.clone()
    }

    pub fn playlists(&self) -> Vec<PlaylistInfo> {
        let saved = self.saved.lock().expect("library");
        saved
            .state
            .playlists
            .iter()
            .enumerate()
            .map(|(index, playlist)| PlaylistInfo {
                id: playlist.id.clone(),
                name: playlist.name.clone(),
                is_demo: matches!(playlist.kind, PlaylistKind::M3uText),
                expires: playlist.expires.as_deref().map(|expires| saved.state.date_format.show(expires)),
                active: index == saved.state.active_playlist,
                synced: saved.state.playlist_is_synced(&playlist.id),
                from_hub: saved.state.playlist_from_hub(&playlist.id),
            })
            .collect()
    }

    /// Saves the playlist and returns its id. The error is a message for the viewer.
    pub fn add_playlist(&self, fields: PlaylistFields) -> Result<String, PlaylistError> {
        let id = uuid::Uuid::new_v4().to_string();
        let playlist = PlaylistForm::from(fields).build(id.clone()).map_err(PlaylistError::Failed)?;
        let mut saved = self.saved.lock().expect("library");
        saved.state.playlists.push(playlist);
        self.save(&mut saved);
        Ok(id)
    }

    /// The saved fields, password included, for the edit form.
    pub fn playlist_fields(&self, id: String) -> Option<PlaylistFields> {
        let saved = self.saved.lock().expect("library");
        let playlist = saved.state.playlists.iter().find(|playlist| playlist.id == id)?;
        let mut fields = PlaylistFields {
            name: playlist.name.clone(),
            xtream: false,
            host: String::new(),
            username: String::new(),
            password: String::new(),
            m3u_url: String::new(),
            epg_url: playlist.epg_url.clone(),
        };
        match &playlist.kind {
            PlaylistKind::Xtream(account) => {
                fields.xtream = true;
                fields.host = account.base_url.clone();
                fields.username = account.username.clone();
                fields.password = account.password.clone();
            }
            PlaylistKind::M3uUrl(url) => fields.m3u_url = url.clone(),
            PlaylistKind::M3uText => {}
        }
        Some(fields)
    }

    pub fn update_playlist(&self, id: String, fields: PlaylistFields) -> Result<(), PlaylistError> {
        let playlist = PlaylistForm::from(fields).build(id.clone()).map_err(PlaylistError::Failed)?;
        let mut saved = self.saved.lock().expect("library");
        if saved.state.playlist_is_synced(&id) {
            return Err(PlaylistError::Failed("This playlist comes from the Sync Hub. Change it there.".into()));
        }
        let Some(slot) = saved.state.playlists.iter_mut().find(|known| known.id == id) else {
            return Err(PlaylistError::Failed("That playlist no longer exists.".into()));
        };
        *slot = playlist;
        self.save(&mut saved);
        Ok(())
    }

    pub fn delete_playlist(&self, id: String) {
        let mut saved = self.saved.lock().expect("library");
        if saved.state.playlist_is_synced(&id) {
            return;
        }
        saved.state.remove_playlist(&id);
        self.save(&mut saved);
    }

    /// Makes this playlist the active one and fetches its categories. Blocks on the
    /// network, like the calls below, so call it away from the main thread.
    pub fn open_playlist(&self, id: String) -> Result<(), PlaylistError> {
        let (playlist, user_agent, extension): (SavedPlaylist, String, &str) = {
            let mut saved = self.saved.lock().expect("library");
            let Some(index) = saved.state.playlists.iter().position(|playlist| playlist.id == id) else {
                return Err(PlaylistError::Failed("That playlist no longer exists.".into()));
            };
            saved.state.active_playlist = index;
            saved.state.switch_playlist_data(&id);
            self.save(&mut saved);
            (
                saved.state.playlists[index].clone(),
                saved.state.user_agent.clone(),
                // A panel can take several seconds longer to answer for HLS.
                saved.state.live_stream_format.extension_defaulting_to("ts"),
            )
        };
        let source = CatalogSource::open(&playlist, &user_agent, extension);
        self.refresh_clock.lock().expect("refresh clock").loaded(source.is_ok());
        let source = source.map_err(|err| PlaylistError::Failed(err.to_string()))?;
        if source.expires.is_some() {
            let mut saved = self.saved.lock().expect("library");
            if let Some(slot) = saved.state.playlists.iter_mut().find(|playlist| playlist.id == id) {
                slot.expires = source.expires.clone();
                self.save(&mut saved);
            }
        }
        *self.open.lock().expect("open playlist") = Some(Arc::new(source));
        Ok(())
    }

    /// True when the viewer's Playlist Refresh setting says the open playlist should update.
    /// A failed `open_playlist` leaves what is open in place, so this is safe to act on.
    pub fn refresh_due(&self) -> bool {
        let choice = {
            let saved = self.saved.lock().expect("library");
            let demo = saved
                .state
                .playlists
                .get(saved.state.active_playlist)
                .is_none_or(|playlist| matches!(playlist.kind, PlaylistKind::M3uText));
            if demo {
                return false;
            }
            saved.state.auto_update
        };
        self.refresh_clock.lock().expect("refresh clock").due(choice)
    }

    /// The open playlist's categories in one section, hidden ones included when asked.
    /// Does not touch the network.
    pub fn categories(&self, kind: Kind, include_hidden: bool) -> Result<Vec<Category>, PlaylistError> {
        let source = self.source()?;
        let mut saved = self.saved.lock().expect("library");
        let core_kind = ItemKind::from(kind);
        let ordered = in_saved_order(&mut saved.state, core_kind, source.categories(core_kind));
        let locks = self.locks(&saved.state);
        Ok(ordered
            .into_iter()
            .map(|category| Category {
                locked: locks.category_marked(core_kind, &category.name),
                hidden: saved.state.category_hidden(core_kind, &category.name),
                id: category.id,
                name: category.name,
                kind,
            })
            .filter(|category| include_hidden || !category.hidden)
            // A profile that hides locked content leaves out locked categories, except where
            // categories are hidden and reordered.
            .filter(|category| include_hidden || !locks.category_hidden(core_kind, &category.name))
            .collect())
    }

    /// The Modern Home Screen's rows for the open playlist (#105). Each of Movies and Series
    /// shows the categories chosen in Customize Home Screen, or three picked at random from the
    /// first ten, in the category list's order and the same until the app closes.
    pub fn home_layout(&self) -> HomeLayout {
        let (choice, playlist) = {
            let saved = self.saved.lock().expect("library");
            let playlist = saved.state.playlists.get(saved.state.active_playlist).map(|playlist| playlist.id.clone()).unwrap_or_default();
            (saved.state.home_choice(), playlist)
        };
        let shown = |kind: Kind| -> Vec<Category> {
            let all = self.categories(kind, false).unwrap_or_default();
            let chosen = choice.categories(kind.into());
            if !chosen.is_empty() {
                return chosen.iter().filter_map(|name| all.iter().find(|category| &category.name == name).cloned()).collect();
            }
            let pool: Vec<&Category> = all.iter().take(openiptv_core::settings::HOME_CATEGORY_POOL).collect();
            let mut picked = self.home_picked.lock().expect("home");
            let names = picked.entry((playlist.clone(), kind)).or_default();
            // Picked again when the list changed under the last pick.
            if names.is_empty() || names.iter().any(|name| pool.iter().all(|category| &category.name != name)) {
                *names = pick_some(pool.iter().map(|category| category.name.clone()).collect(), openiptv_core::settings::HOME_CATEGORIES);
            }
            pool.into_iter().filter(|category| names.contains(&category.name)).cloned().collect()
        };
        HomeLayout {
            sections: choice.section_order().into_iter().map(Kind::from).collect(),
            movie: shown(Kind::Movie),
            series: shown(Kind::Series),
            movie_chosen: choice.movie.clone(),
            series_chosen: choice.series.clone(),
        }
    }

    /// Saves Customize Home Screen's choice for the open playlist (#105). Empty category lists
    /// go back to three picked at random.
    pub fn set_home_choice(&self, sections: Vec<Kind>, movie: Vec<String>, series: Vec<String>) {
        let mut saved = self.saved.lock().expect("library");
        let choice = openiptv_core::settings::HomeChoice { sections: sections.into_iter().map(ItemKind::from).collect(), movie, series };
        saved.state.set_home_choice(choice);
        self.save(&mut saved);
    }

    pub fn move_category(&self, category: Category, step: MoveStep) {
        let step = match step {
            MoveStep::Up => CategoryMove::Up,
            MoveStep::Down => CategoryMove::Down,
            MoveStep::Top => CategoryMove::Top,
        };
        let mut saved = self.saved.lock().expect("library");
        saved.state.move_category(category.kind.into(), &category.name, step);
        self.save(&mut saved);
    }

    pub fn set_category_hidden(&self, category: Category, hidden: bool) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.set_category_hidden(category.kind.into(), &category.name, hidden);
        self.save(&mut saved);
    }

    pub fn items(&self, category: Category) -> Result<Vec<Item>, PlaylistError> {
        let kind = category.kind;
        let items = self
            .source()?
            .items(&category.into())
            .map_err(|err| PlaylistError::Failed(err.to_string()))?;
        Ok(self.listed(kind, items))
    }

    /// A category's titles, if having them needs no network.
    pub fn cached_items(&self, category: Category) -> Option<Vec<Item>> {
        let kind = category.kind;
        let items = self.source().ok()?.cached_items(&category.into())?;
        Some(self.listed(kind, items))
    }

    /// Fetches a category the viewer may open next. Blocks on the network.
    pub fn prefetch(&self, category: Category) {
        if let Ok(source) = self.source() {
            source.prefetch(&category.into());
        }
    }

    pub fn favorites(&self, kind: Kind) -> Result<Vec<Item>, PlaylistError> {
        let saved_items = self.saved.lock().expect("library").state.favorite_items(kind.into());
        self.resolved(saved_items)
    }

    pub fn recently_viewed(&self, kind: Kind) -> Result<Vec<Item>, PlaylistError> {
        let saved_items = self.saved.lock().expect("library").state.recent_items(kind.into());
        self.resolved(saved_items)
    }

    pub fn is_favorite(&self, id: String) -> bool {
        self.saved.lock().expect("library").state.is_favorite(&id)
    }

    /// True when the title is now a favorite.
    pub fn toggle_favorite(&self, item: Item) -> bool {
        let mut saved = self.saved.lock().expect("library");
        let now_favorite = saved.state.toggle_favorite(SavedItem::from_item(&item.into()));
        self.save(&mut saved);
        now_favorite
    }

    /// Movies and episodes that can be picked up again, latest first.
    pub fn resume_rows(&self) -> Result<Vec<ResumeRow>, PlaylistError> {
        let source = self.source()?;
        let rows = self.saved.lock().expect("library").state.resume_items();
        let mut out = Vec::new();
        for (saved, entry) in rows {
            let Some(item) = source.resolve(&saved) else {
                continue;
            };
            let Some(item) = self.dress(vec![item]).pop() else {
                continue;
            };
            out.push(ResumeRow {
                remaining: entry.remaining_label(),
                watch_id: entry.id,
                parent_id: entry.parent_id,
                position_secs: entry.position_secs,
                duration_secs: entry.duration_secs,
                item,
            });
        }
        Ok(out)
    }

    /// Movies, and series by an episode, stopped part way through, to mark "Continue Watching".
    pub fn continuing_ids(&self) -> Vec<String> {
        self.saved.lock().expect("library").state.continuing().into_iter().collect()
    }

    /// Where to pick this title up. None means start from the beginning.
    pub fn resume_position(&self, watch_id: String) -> Option<f64> {
        self.saved.lock().expect("library").state.resumable(&watch_id).map(|entry| entry.position_secs)
    }

    pub fn dismiss_resume(&self, watch_id: String) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.watch_history.retain(|entry| entry.id != watch_id);
        saved.state.prune_saved_items();
        self.save(&mut saved);
    }

    /// Save what the player was showing when it stopped.
    pub fn report_viewing(&self, viewing: Viewing) {
        let Viewing { item, watch_id, parent_id, episode_play_url, position_secs, duration_secs, ended } = viewing;
        let kind = item.kind;
        let mut title_item = CatalogItem::from(item);
        let mut saved = self.saved.lock().expect("library");
        if kind == Kind::Live {
            saved.state.add_channel_time(&watch_id, &title_item.title, title_item.poster.clone(), position_secs);
        } else {
            let watch_kind = match (kind, parent_id.is_empty()) {
                (Kind::Movie, _) => WatchKind::Movie,
                (_, true) => WatchKind::Series,
                (_, false) => WatchKind::Episode,
            };
            let finished = saved.state.record_playback(PlaybackReport {
                watch_id: watch_id.clone(),
                title: title_item.title.clone(),
                kind: watch_kind,
                parent_id: parent_id.clone(),
                poster: title_item.poster.clone(),
                position: position_secs,
                duration: duration_secs,
                ended,
            });
            if finished.is_none() {
                return;
            }
        }
        saved.state.move_to_recent(&watch_id);
        // An episode lists under its series, and plays from its own file.
        if !parent_id.is_empty() {
            let series = SavedItem::from_item(&title_item);
            saved.state.saved_items.retain(|known| known.id != series.id);
            saved.state.saved_items.push(series);
            if let Some((_, code)) = watch_id.split_once('|') {
                title_item.title = format!("{} - {code}", title_item.title);
            }
            title_item.id = watch_id;
            title_item.play_url = episode_play_url;
        }
        saved.state.saved_items.retain(|known| known.id != title_item.id);
        saved.state.saved_items.push(SavedItem::from_item(&title_item));
        saved.state.prune_saved_items();
        self.save(&mut saved);
    }

    /// Which sections hold titles matching the query. The first search of a large panel takes a while.
    pub fn search_sections(&self, query: String) -> Result<Vec<SectionFound>, PlaylistError> {
        let source = self.source()?;
        let hidden = self.hidden_categories();
        let found = source
            .search_sections(&query, |kind, group| hidden.get(&kind).is_some_and(|names| names.contains(group)))
            .map_err(|err| PlaylistError::Failed(err.to_string()))?;
        Ok(found
            .into_iter()
            .map(|section| SectionFound {
                kind: section.kind.into(),
                count: section.count as u32,
                categories: section.categories.into_iter().map(|(name, count)| CategoryFound { name, count: count as u32 }).collect(),
            })
            .collect())
    }

    /// One section's titles matching the query, in one category or, with none named, all of them.
    pub fn search_titles(&self, kind: Kind, query: String, category: Option<String>) -> Result<Vec<Item>, PlaylistError> {
        let source = self.source()?;
        let hidden = self.hidden_categories();
        let found = source
            .search_titles(kind.into(), &query, category.as_deref(), |kind, group| hidden.get(&kind).is_some_and(|names| names.contains(group)), SEARCH_LIMIT as usize)
            .map_err(|err| PlaylistError::Failed(err.to_string()))?;
        Ok(self.listed(kind, found))
    }

    /// The most a search lists at once. Its counts go on past this.
    pub fn search_limit(&self) -> u32 {
        SEARCH_LIMIT
    }

    pub fn end_search(&self) {
        if let Ok(source) = self.source() {
            source.end_search();
        }
    }

    pub fn archive_channels(&self) -> Result<Vec<Item>, PlaylistError> {
        let channels = self.source()?.archive_channels().map_err(|err| PlaylistError::Failed(err.to_string()))?;
        Ok(self.dress(channels))
    }

    /// This channel's guide, oldest first. Empty when there is none, or it needs a PIN.
    pub fn programmes(&self, item: Item) -> Result<Vec<Programme>, PlaylistError> {
        if item.blocked {
            return Ok(Vec::new());
        }
        let rows = self.source()?.programmes(&item.into());
        Ok(rows.into_iter().map(Programme::from).collect())
    }

    /// Past programmes this channel's archive can still play, newest first.
    pub fn archive_programmes(&self, item: Item) -> Result<Vec<Programme>, PlaylistError> {
        if item.blocked {
            return Ok(Vec::new());
        }
        let days = item.archive_days;
        let rows = self.source()?.archive_programmes(&item.into(), days);
        Ok(rows.into_iter().map(Programme::from).collect())
    }

    pub fn archive_url(&self, item: Item, start: i64, stop: i64) -> Result<Option<String>, PlaylistError> {
        Ok(self.source()?.archive_url(&item.into(), start, stop))
    }

    pub fn parental_status(&self) -> ParentalStatus {
        let saved = self.saved.lock().expect("library");
        ParentalStatus {
            enabled: saved.state.parental_enabled,
            pin_set: !saved.state.parental_pin_hash.is_empty(),
            blocking: self.locks(&saved.state).blocking(),
            locked_count: (saved.state.locked_items.len() + saved.state.locked_categories.len()) as u32,
        }
    }

    pub fn check_pin(&self, entry: String) -> PinResult {
        let mut saved = self.saved.lock().expect("library");
        let mut pin = self.pin.lock().expect("pin");
        let left = pin.attempts.remaining_secs();
        if left > 0 {
            return PinResult::Wait { seconds: left };
        }
        match parental::check_pin(&entry, &saved.state.parental_pin_hash) {
            PinCheck::Correct => {
                pin.unlocked = true;
                pin.attempts.reset();
                PinResult::Correct
            }
            PinCheck::Override => {
                saved.state.clear_pin();
                self.save(&mut saved);
                pin.unlocked = false;
                pin.attempts.reset();
                PinResult::PinRemoved
            }
            PinCheck::Wrong => {
                pin.attempts.note_failure();
                PinResult::Wrong
            }
        }
    }

    /// Sets a new PIN and turns the lock on. The error is a message for the viewer.
    pub fn set_pin(&self, pin: String, repeat: String) -> Result<(), PlaylistError> {
        if pin != repeat {
            return Err(PlaylistError::Failed("The two PINs do not match.".into()));
        }
        if let Some(problem) = parental::new_pin_problem(&pin) {
            return Err(PlaylistError::Failed(problem.into()));
        }
        let mut saved = self.saved.lock().expect("library");
        saved.state.parental_pin_hash = parental::hash_pin(&pin);
        saved.state.parental_enabled = true;
        self.save(&mut saved);
        self.pin.lock().expect("pin").unlocked = true;
        Ok(())
    }

    pub fn set_parental_enabled(&self, enabled: bool) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.parental_enabled = enabled && !saved.state.parental_pin_hash.is_empty();
        self.save(&mut saved);
    }

    /// True when the title is now on the lock list.
    pub fn toggle_item_lock(&self, id: String) -> bool {
        let mut saved = self.saved.lock().expect("library");
        if active_is_synced(&saved.state) {
            return saved.state.locked_items.contains(&id);
        }
        let list = &mut saved.state.locked_items;
        let now_locked = !list.contains(&id);
        if now_locked {
            list.push(id);
        } else {
            list.retain(|locked| *locked != id);
        }
        self.save(&mut saved);
        now_locked
    }

    /// True when the category is now on the lock list.
    pub fn toggle_category_lock(&self, category: Category) -> bool {
        let key = category_key(category.kind.into(), &category.name);
        let mut saved = self.saved.lock().expect("library");
        if active_is_synced(&saved.state) {
            return saved.state.locked_categories.contains(&key);
        }
        let list = &mut saved.state.locked_categories;
        let now_locked = !list.contains(&key);
        if now_locked {
            list.push(key);
        } else {
            list.retain(|locked| *locked != key);
        }
        self.save(&mut saved);
        now_locked
    }

    /// Lock every category whose name looks adult. Returns how many were added.
    pub fn lock_adult_categories(&self) -> Result<u32, PlaylistError> {
        let source = self.source()?;
        let mut saved = self.saved.lock().expect("library");
        let mut added = 0;
        for kind in [ItemKind::Live, ItemKind::Movie, ItemKind::Series] {
            for category in source.categories(kind) {
                let key = category_key(kind, &category.name);
                if parental::looks_adult(&category.name) && !saved.state.locked_categories.contains(&key) {
                    saved.state.locked_categories.push(key);
                    added += 1;
                }
            }
        }
        self.save(&mut saved);
        Ok(added)
    }

    pub fn is_category_locked(&self, category: Category) -> bool {
        let key = category_key(category.kind.into(), &category.name);
        self.saved.lock().expect("library").state.locked_categories.contains(&key)
    }

    pub fn is_item_locked(&self, id: String) -> bool {
        self.saved.lock().expect("library").state.locked_items.contains(&id)
    }

    pub fn preferences(&self) -> Preferences {
        let saved = self.saved.lock().expect("library");
        let state = &saved.state;
        Preferences {
            time_24h: state.time_format_24h,
            date_style: state.date_format.into(),
            live_format: match state.live_stream_format {
                StreamFormat::Default => LiveFormat::Default,
                StreamFormat::MpegTs => LiveFormat::MpegTs,
                StreamFormat::Hls => LiveFormat::Hls,
            },
            channel_order: match state.live_channel_sort {
                ChannelSort::Default => ChannelOrder::Default,
                ChannelSort::Az => ChannelOrder::AToZ,
                ChannelSort::Za => ChannelOrder::ZToA,
            },
            subtitles_enabled: state.subtitles.enabled,
            subtitle_size: state.subtitles.size,
            language: state.language.clone(),
            refresh: match state.auto_update {
                AutoUpdate::EveryTime => RefreshChoice::EveryTime,
                AutoUpdate::Daily => RefreshChoice::Daily,
                AutoUpdate::TwoDays => RefreshChoice::TwoDays,
            },
        }
    }

    pub fn set_preferences(&self, preferences: Preferences) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.time_format_24h = preferences.time_24h;
        saved.state.date_format = preferences.date_style.into();
        saved.state.live_stream_format = match preferences.live_format {
            LiveFormat::Default => StreamFormat::Default,
            LiveFormat::MpegTs => StreamFormat::MpegTs,
            LiveFormat::Hls => StreamFormat::Hls,
        };
        saved.state.live_channel_sort = match preferences.channel_order {
            ChannelOrder::Default => ChannelSort::Default,
            ChannelOrder::AToZ => ChannelSort::Az,
            ChannelOrder::ZToA => ChannelSort::Za,
        };
        saved.state.subtitles.enabled = preferences.subtitles_enabled;
        saved.state.subtitles.size = preferences.subtitle_size;
        saved.state.set_language(openiptv_core::i18n::Language::from_setting(&preferences.language));
        saved.state.auto_update = match preferences.refresh {
            RefreshChoice::EveryTime => AutoUpdate::EveryTime,
            RefreshChoice::Daily => AutoUpdate::Daily,
            RefreshChoice::TwoDays => AutoUpdate::TwoDays,
        };
        self.save(&mut saved);
    }

    pub fn history_titles(&self, kind: Kind) -> Vec<String> {
        self.saved.lock().expect("library").state.history_titles(kind.into())
    }

    /// Removes the artwork cache and all history and favourites.
    pub fn clear_cache(&self) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.clear_all_history();
        self.save(&mut saved);
        self.tmdb.lock().expect("tmdb").clear();
        self.movie_genres.clear();
    }

    pub fn sync_status(&self) -> SyncStatus {
        let saved = self.saved.lock().expect("library");
        match saved.state.sync.client.as_ref().filter(|_| saved.state.sync.role == SyncRole::Client) {
            Some(client) => SyncStatus {
                paired: true,
                server_name: client.server_name.clone(),
                address: sync_client::address_of(client),
                // The profile's name, once the hub has said it; its id until then.
                signed_in_as: profiles::signed_in_as(&saved.state)
                    .map(|id| saved.state.sync.profiles.list.iter().find(|profile| profile.id == id).map_or(id.to_string(), |profile| profile.name.clone()))
                    .unwrap_or_default(),
            },
            None => SyncStatus { paired: false, server_name: String::new(), address: String::new(), signed_in_as: String::new() },
        }
    }

    /// The server's name, when this device takes its settings from one.
    pub fn managed_by(&self) -> Option<String> {
        self.saved.lock().expect("library").state.managed_by().map(str::to_string)
    }

    /// What the Settings screen says about sync.
    pub fn sync_note(&self) -> Option<String> {
        self.saved.lock().expect("library").state.sync_note()
    }

    /// True when the open playlist and its locks come from the Sync Hub. Its categories can
    /// still be reordered and hidden here.
    pub fn active_is_synced(&self) -> bool {
        active_is_synced(&self.saved.lock().expect("library").state)
    }

    /// True when the viewer reordered or hid the open synced playlist's categories here, so
    /// the hub's order no longer replaces theirs.
    pub fn categories_are_own(&self) -> bool {
        let saved = self.saved.lock().expect("library");
        let state = &saved.state;
        state.playlists.get(state.active_playlist).is_some_and(|playlist| state.categories_are_own(&playlist.id))
    }

    /// Goes back to the hub's order and hiding for the open playlist's categories. Follow it
    /// with `sync_check` and `sync_apply`, which bring them. True when anything changed.
    pub fn use_hub_categories(&self) -> bool {
        let mut saved = self.saved.lock().expect("library");
        let Some(id) = saved.state.playlists.get(saved.state.active_playlist).map(|playlist| playlist.id.clone()) else {
            return false;
        };
        if !sync::use_hub_categories(&mut saved.state, &id) {
            return false;
        }
        self.save(&mut saved);
        true
    }

    /// Pairs with a server using the PIN on its screen. Blocks on the network.
    pub fn sync_pair(&self, host: String, port: u16, pin: String, device_name: String) -> Result<(), PlaylistError> {
        let client = sync_client::pair_typed(&host, port, &pin, &device_name).map_err(|err| PlaylistError::Failed(err.to_string()))?;
        let mut saved = self.saved.lock().expect("library");
        sync::paired(&mut saved.state, client);
        self.save(&mut saved);
        Ok(())
    }

    /// Signs in to a Sync Hub with a username and password instead of an access token: a
    /// profile's, which this device then always is, or the admin's. `address` is a name behind
    /// a reverse proxy, as `hub.example.com`, or a network address, as `192.168.1.20:8080`.
    /// Blocks on the network, and takes a moment to work out the secret.
    pub fn sync_sign_in(&self, address: String, username: String, password: String, device_name: String) -> Result<(), PlaylistError> {
        let client = sync_client::sign_in(&address, &username, &password, &device_name).map_err(|err| PlaylistError::Failed(err.to_string()))?;
        let mut saved = self.saved.lock().expect("library");
        sync::paired(&mut saved.state, client);
        self.save(&mut saved);
        Ok(())
    }

    /// Tells the hub this device's name, when it is not the one the hub has (#100), as for a
    /// device paired under its model's name. Quiet when the hub cannot be reached, or is too old
    /// to take it: the next check tries again. Blocks on the network.
    pub fn sync_tell_name(&self, device_name: String) {
        let (link, name) = {
            let saved = self.saved.lock().expect("library");
            let link = saved.state.sync.client.clone().filter(|_| saved.state.sync.role == SyncRole::Client);
            let Some(name) = sync::name_to_tell(&saved.state, &device_name) else {
                return;
            };
            match link {
                Some(link) => (link, name),
                None => return,
            }
        };
        if sync_client::rename(&link, &name).is_ok() {
            let mut saved = self.saved.lock().expect("library");
            sync::told_name(&mut saved.state, &name);
            self.save(&mut saved);
        }
    }

    /// The name of the Sync Hub at this address, if one answers. Blocks on the network.
    /// A build newer than this one that the paired Sync Hub offers. None without a hub, when the
    /// hub offers nothing newer, or while it cannot be reached. Blocks on the network.
    pub fn app_update(&self) -> Option<AppUpdateOffer> {
        let link = {
            let saved = self.saved.lock().expect("library");
            saved.state.sync.client.clone().filter(|_| saved.state.sync.role == SyncRole::Client)
        }?;
        let offered = sync_client::update_offered(&link).ok()??;
        if !openiptv_core::update::is_newer(&offered.version, about::VERSION) {
            return None;
        }
        Some(AppUpdateOffer {
            notes: about_blocks(about::notes(&offered.notes)),
            version: offered.version,
            size: offered.size,
            url: sync_client::update_apk_url(&link),
            device_id: link.device_id,
        })
    }

    /// Takes `host` and `port` as the paired hub's new address, when the hub there proves to be
    /// the same one. True when it did, after which a check reads everything from there. Blocks
    /// on the network.
    pub fn sync_hub_moved(&self, host: String, port: u16) -> bool {
        let link = {
            let saved = self.saved.lock().expect("library");
            saved.state.sync.client.clone().filter(|_| saved.state.sync.role == SyncRole::Client)
        };
        let Some(link) = link else {
            return false;
        };
        if !sync_client::moved_to(&link, &host, port) {
            return false;
        }
        let mut saved = self.saved.lock().expect("library");
        if sync::hub_moved(&mut saved.state, &host, port) {
            self.save(&mut saved);
        }
        true
    }

    pub fn sync_server_name(&self, host: String, port: u16) -> Option<String> {
        sync_client::server_info(&host, port).ok().map(|info| info.name)
    }

    /// Asks the server for anything new. Blocks on the network.
    pub fn sync_check(&self) -> SyncCheck {
        // The profile open here decides which of the hub's playlists come, while it has profiles.
        let (client, profile) = {
            let saved = self.saved.lock().expect("library");
            (saved.state.sync.client.clone().filter(|_| saved.state.sync.role == SyncRole::Client), saved.state.sync.profiles.loaded.clone())
        };
        let Some(client) = client else {
            return SyncCheck::NotPaired;
        };
        let fetched = sync_client::fetch_as(&client, profile.as_deref());
        let mut saved = self.saved.lock().expect("library");
        let fetched = match fetched {
            Ok(fetched) => fetched,
            Err(err) => {
                // A device the hub removed pairs again, so its link goes (#77).
                let removed = matches!(err, openiptv_core::Error::SyncRevoked) && sync::revoked(&mut saved.state);
                if sync::server_unavailable(&mut saved.state) || removed {
                    self.save(&mut saved);
                }
                return match err {
                    openiptv_core::Error::SyncRevoked => SyncCheck::Removed { message: err.to_string() },
                    err => SyncCheck::Offline { message: err.to_string() },
                };
            }
        };
        sync::server_available(&mut saved.state);
        let news = sync::understand_fetch(&mut saved.state, fetched);
        if matches!(news, HubNews::ListRemoved | HubNews::NewList(_)) {
            self.save(&mut saved);
        }
        drop(saved);
        match news {
            HubNews::NoChange => SyncCheck::NoChange,
            // Nothing is left to do. What can be edited has changed, which `managed_by` shows.
            HubNews::ListRemoved => {
                *self.sync_waiting.lock().expect("sync") = None;
                *self.sync_prompt.lock().expect("sync") = None;
                SyncCheck::NoChange
            }
            HubNews::Settings(offer) => {
                *self.sync_waiting.lock().expect("sync") = Some(offer);
                SyncCheck::Ready
            }
            HubNews::NewList(offer) => {
                let name = offer.source_name.clone();
                *self.sync_waiting.lock().expect("sync") = None;
                *self.sync_prompt.lock().expect("sync") = Some(offer);
                SyncCheck::NewList { name }
            }
        }
    }

    /// The viewer accepted the hub's new list, which replaces this device's settings. True when
    /// the open playlist must be opened again.
    pub fn sync_accept(&self) -> bool {
        let Some(offer) = self.sync_prompt.lock().expect("sync").take() else {
            return false;
        };
        self.take_synced(|state| sync::accept_list(state, &offer))
    }

    /// Starts the page a phone or computer on this network opens to save a backup or send one
    /// back, and gives its address. Fails without a network.
    pub fn backup_share_start(&self) -> Result<String, PlaylistError> {
        let mut share = self.backup_share.lock().expect("backup");
        if share.is_none() {
            let started = openiptv_core::backup::BackupShare::start()
                .map_err(|err| PlaylistError::Failed(format!("The backup page could not start: {err}")))?;
            *share = Some(started);
        }
        share
            .as_ref()
            .and_then(|share| share.url())
            .ok_or_else(|| PlaylistError::Failed("This TV is not connected to a network.".into()))
    }

    /// Closes the page, and forgets a backup sent to it.
    pub fn backup_share_stop(&self) {
        *self.backup_share.lock().expect("backup") = None;
        *self.backup_received.lock().expect("backup") = None;
    }

    /// Seals this device's own playlists and settings with the password, and hands the file out
    /// on the page. Gives the file's name. Slow, as the password is stretched: call it away from
    /// the main thread.
    pub fn backup_make(&self, password: String, repeat: String) -> Result<String, PlaylistError> {
        if let Some(problem) = openiptv_core::backup::password_problem(&password) {
            return Err(PlaylistError::Failed(problem.into()));
        }
        if password != repeat {
            return Err(PlaylistError::Failed("The passwords are not the same.".into()));
        }
        let state = self.saved.lock().expect("library").state.clone();
        let bytes = openiptv_core::backup::export(&state, &password).map_err(|err| PlaylistError::Failed(err.to_string()))?;
        let name = openiptv_core::backup::file_name(&openiptv_core::backup::today());
        let share = self.backup_share.lock().expect("backup");
        let share = share.as_ref().ok_or_else(|| PlaylistError::Failed("The backup page is not open.".into()))?;
        share.offer(name.clone(), bytes);
        Ok(name)
    }

    /// The day a backup sent from the page was made, in the viewer's date format. None until one
    /// arrives.
    pub fn backup_received(&self) -> Option<String> {
        if let Some(bytes) = self.backup_share.lock().expect("backup").as_ref().and_then(|share| share.take_received()) {
            *self.backup_received.lock().expect("backup") = Some(bytes);
        }
        let bytes = self.backup_received.lock().expect("backup").clone()?;
        let info = openiptv_core::backup::peek(&bytes).ok()?;
        let format = self.saved.lock().expect("library").state.date_format;
        Some(format.show(&info.created_day))
    }

    /// Replaces this device's own playlists and settings with the backup sent from the page,
    /// keeping its pairing and the Sync Hub's playlists. Slow: call it away from the main thread,
    /// then start the screens again.
    pub fn backup_restore(&self, password: String) -> Result<(), PlaylistError> {
        let bytes = self
            .backup_received
            .lock()
            .expect("backup")
            .clone()
            .ok_or_else(|| PlaylistError::Failed("Send a backup from the page first.".into()))?;
        let mut saved = self.saved.lock().expect("library");
        let restored = openiptv_core::backup::restore(&saved.state, &bytes, &password).map_err(|err| PlaylistError::Failed(err.to_string()))?;
        saved.state = restored;
        self.save(&mut saved);
        self.tmdb.lock().expect("tmdb").set_key(effective_key(&saved.state.tmdb_api_key));
        self.movie_genres.set_key(effective_key(&saved.state.tmdb_api_key));
        *self.open.lock().expect("open playlist") = None;
        *self.backup_received.lock().expect("backup") = None;
        Ok(())
    }

    /// Applies what `sync_check` found. True when the open playlist must be opened again.
    pub fn sync_apply(&self) -> bool {
        let Some(offer) = self.sync_waiting.lock().expect("sync").take() else {
            return false;
        };
        self.take_synced(|state| {
            sync::apply_fetched(state, &offer);
        })
    }

    /// Leaves the hub. The settings stay, and can now be edited here. The hub is told if it
    /// can be reached. If not, the entry stays there until someone removes it.
    pub fn sync_unpair(&self) {
        *self.sync_waiting.lock().expect("sync") = None;
        *self.sync_prompt.lock().expect("sync") = None;
        let mut saved = self.saved.lock().expect("library");
        let link = sync::unpair(&mut saved.state);
        self.save(&mut saved);
        if let Some(link) = link {
            std::thread::spawn(move || {
                let _ = sync_client::leave(&link);
            });
        }
    }

    /// Standalone: stops taking settings from the hub, which keeps this device, so Use Sync Hub
    /// takes the link back without pairing (#77). The settings stay, and can now be edited here.
    /// The Sync Hub this device could remove (#98): the one it follows, or one Standalone set
    /// aside, by name. None when there is none.
    pub fn sync_removable_hub(&self) -> Option<String> {
        let saved = self.saved.lock().expect("library");
        if !sync::has_hub(&saved.state) {
            return None;
        }
        let link = saved.state.sync.client.as_ref().or(saved.state.sync.parked.as_ref())?;
        Some(if link.server_name.is_empty() { "Sync Hub".to_string() } else { link.server_name.clone() })
    }

    /// Removes the Sync Hub for good (#98), with the playlists it sent, even while it is offline.
    /// The hub is told if it answers. The open playlist may change, so the caller opens it again.
    pub fn sync_remove_hub(&self) {
        *self.sync_waiting.lock().expect("sync") = None;
        *self.sync_prompt.lock().expect("sync") = None;
        let mut saved = self.saved.lock().expect("library");
        let link = sync::remove_hub(&mut saved.state);
        self.save(&mut saved);
        if let Some(link) = link {
            std::thread::spawn(move || {
                let _ = sync_client::leave(&link);
            });
        }
    }

    pub fn sync_standalone(&self) {
        *self.sync_waiting.lock().expect("sync") = None;
        *self.sync_prompt.lock().expect("sync") = None;
        let mut saved = self.saved.lock().expect("library");
        sync::set_role(&mut saved.state, SyncRole::Off);
        self.save(&mut saved);
    }

    /// Use Sync Hub, taking back the link Standalone set aside. False when there is none, and
    /// the device pairs or signs in. A check comes next, which says if the hub removed it.
    pub fn sync_resume(&self) -> bool {
        let mut saved = self.saved.lock().expect("library");
        if saved.state.sync.parked.is_none() {
            return false;
        }
        sync::set_role(&mut saved.state, SyncRole::Client);
        self.save(&mut saved);
        true
    }

    /// The Sync Hub's profiles. Empty while it has them off.
    pub fn profiles(&self) -> Vec<ProfileInfo> {
        let saved = self.saved.lock().expect("library");
        let last = saved.state.sync.profiles.last_used.clone();
        profiles::list(&saved.state)
            .iter()
            .map(|profile| ProfileInfo {
                id: profile.id.clone(),
                name: profile.name.clone(),
                has_pin: !profile.pin_hash.is_empty(),
                last_used: last.as_deref() == Some(profile.id.as_str()),
                picture: profile.picture_bytes(),
            })
            .collect()
    }

    /// True while the profile list must show: the hub has profiles, and none is chosen yet.
    /// With "Skip profiles screen" ticked, this opens the device's profile instead.
    pub fn needs_profile(&self) -> bool {
        let mut saved = self.saved.lock().expect("library");
        if profiles::open_skipped(&mut saved.state) {
            self.save(&mut saved);
        }
        profiles::needs_pick(&saved.state)
    }

    /// The app opening: the profile list shows next, unless this device skips it.
    pub fn relaunch_profiles(&self) {
        profiles::relaunch(&mut self.saved.lock().expect("library").state);
    }

    /// "Skip profiles screen" in Settings.
    pub fn skips_profile_list(&self) -> bool {
        profiles::skips_list(&self.saved.lock().expect("library").state)
    }

    /// Ticks or clears "Skip profiles screen". Ticking it needs a profile open.
    pub fn set_skip_profile_list(&self, on: bool) {
        let mut saved = self.saved.lock().expect("library");
        if profiles::set_skip_list(&mut saved.state, on) {
            self.save(&mut saved);
        }
    }

    /// The profile open now.
    pub fn current_profile(&self) -> Option<ProfileInfo> {
        let saved = self.saved.lock().expect("library");
        profiles::current(&saved.state).map(|profile| ProfileInfo {
            id: profile.id.clone(),
            name: profile.name.clone(),
            has_pin: !profile.pin_hash.is_empty(),
            last_used: true,
            picture: profile.picture_bytes(),
        })
    }

    /// Opens a profile, checking its PIN if it has one. Slow when it has one, so call it off
    /// the main thread. Follow it with `sync_profile` to bring the hub's latest copy.
    pub fn open_profile(&self, id: String, pin: String) -> ProfileOpen {
        let mut attempts = self.profile_attempts.lock().expect("profile pin");
        let left = attempts.remaining_secs();
        if left > 0 {
            return ProfileOpen::Wait { seconds: left };
        }
        let mut saved = self.saved.lock().expect("library");
        match profiles::pick(&mut saved.state, &id, &pin) {
            PickOutcome::Opened => {
                attempts.reset();
                self.save(&mut saved);
                ProfileOpen::Opened
            }
            PickOutcome::WrongPin => {
                attempts.note_failure();
                ProfileOpen::WrongPin
            }
            PickOutcome::Unknown => ProfileOpen::Gone,
        }
    }

    /// Shows the profile list again. What is open stays until another is chosen.
    pub fn switch_profile(&self) {
        profiles::switch(&mut self.saved.lock().expect("library").state);
    }

    /// Sends the open profile's changes to the hub and takes back its merged copy. Blocks on the
    /// network. Offline, the changes wait for next time.
    pub fn sync_profile(&self) -> ProfileSynced {
        let (link, outgoing) = {
            let mut saved = self.saved.lock().expect("library");
            let link = saved.state.sync.client.clone().filter(|_| saved.state.sync.role == SyncRole::Client);
            let outgoing = profiles::outgoing(&mut saved.state);
            if outgoing.is_some() {
                self.save(&mut saved);
            }
            (link, outgoing)
        };
        let (Some(link), Some(outgoing)) = (link, outgoing) else {
            return ProfileSynced::Unchanged;
        };
        let Ok(merged) = sync_client::sync_profile(&link, &outgoing) else {
            return ProfileSynced::Unchanged;
        };
        let mut saved = self.saved.lock().expect("library");
        let received = profiles::received(&mut saved.state, &outgoing.profile, merged);
        self.save(&mut saved);
        match received {
            profiles::Received { fetch: true, .. } => ProfileSynced::CheckHub,
            profiles::Received { changed: true, .. } => ProfileSynced::Changed,
            _ => ProfileSynced::Unchanged,
        }
    }

    pub fn tmdb_key(&self) -> String {
        effective_key(&self.saved.lock().expect("library").state.tmdb_api_key)
    }

    pub fn set_tmdb_key(&self, key: String) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.tmdb_api_key = effective_key(&key);
        self.save(&mut saved);
        self.tmdb.lock().expect("tmdb").set_key(effective_key(&key));
        self.movie_genres.set_key(effective_key(&key));
    }

    /// Asks TMDB about a title, if the viewer has entered a key. Answers arrive through
    /// `artwork_updates`. `urgent` also asks for the cast, for a details screen. `tmdb_id` is
    /// the panel's id for the title, from `movie` or `series`, which is used before the title.
    pub fn request_artwork(&self, id: String, title: String, kind: Kind, urgent: bool, tmdb_id: Option<u64>) {
        if !self.tmdb_key().is_empty() {
            self.tmdb.lock().expect("tmdb").request(&id, &title, kind.into(), urgent, tmdb_id);
        }
    }

    pub fn artwork_updates(&self) -> Vec<ArtworkInfo> {
        self.tmdb
            .lock()
            .expect("tmdb")
            .poll()
            .into_iter()
            .filter(|art| art.resolved)
            .map(|art| ArtworkInfo {
                id: art.id,
                poster: art.poster,
                backdrop: art.backdrop,
                overview: art.overview,
                cast: art.cast.into_iter().map(|credit| CastMember { name: credit.name, photo: credit.profile }).collect(),
            })
            .collect()
    }

    /// Clears one section's Recently Viewed. Its favourites stay.
    pub fn clear_recent(&self, kind: Kind) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.clear_recent(kind.into());
        self.save(&mut saved);
    }

    /// Moves a favourite among its section's favourites, as `favorites` lists them.
    pub fn move_favorite(&self, kind: Kind, id: String, step: MoveStep) {
        let step = match step {
            MoveStep::Up => CategoryMove::Up,
            MoveStep::Down => CategoryMove::Down,
            MoveStep::Top => CategoryMove::Top,
        };
        let mut saved = self.saved.lock().expect("library");
        let shown: Vec<String> = saved.state.favorite_items(kind.into()).into_iter().map(|item| item.id).collect();
        if saved.state.move_favorite(&shown, &id, step) {
            self.save(&mut saved);
        }
    }

    pub fn clear_history(&self, kind: Kind) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.clear_section_history(kind.into());
        self.save(&mut saved);
    }

    /// Minutes of live TV with nothing pressed before "Are you still watching?", the Sync Hub's
    /// choice or the app's own (#115).
    pub fn still_watching_minutes(&self) -> u32 {
        self.saved.lock().expect("library").state.still_watching_wait()
    }

    /// Whether a movie, or a series with this many episodes, was watched to the end.
    pub fn is_watched(&self, id: String, episode_total: Option<u32>) -> bool {
        self.saved.lock().expect("library").state.series_complete(&id, episode_total.map(|total| total as usize))
    }

    /// The first episode not watched to the end, where a series page starts.
    pub fn first_unfinished(&self, series_id: String, seasons: Vec<Season>) -> EpisodeSpot {
        let codes: Vec<Vec<&str>> =
            seasons.iter().map(|season| season.episodes.iter().map(|episode| episode.code.as_str()).collect()).collect();
        let saved = self.saved.lock().expect("library");
        let (season, episode) = saved.state.first_unfinished(&series_id, &codes);
        EpisodeSpot { season: season as u32, episode: episode as u32 }
    }

    pub fn episode_watched(&self, series_id: String, code: String) -> bool {
        self.saved.lock().expect("library").state.episode_watched(&series_id, &code)
    }

    /// Marks a title watched, or not watched. A series takes all its known episodes with it.
    pub fn toggle_watched(&self, item: Item, episodes: Vec<Episode>) {
        let mut saved = self.saved.lock().expect("library");
        if item.kind == Kind::Series {
            let known: Vec<(String, String, Option<String>)> =
                episodes.into_iter().map(|episode| (episode.code, episode.title, episode.image)).collect();
            let total = (!known.is_empty()).then_some(known.len());
            saved.state.toggle_series_watched(&item.id, &item.title, item.poster.clone(), total, &known);
        } else {
            saved.state.toggle_movie_watched(&item.id, &item.title, item.poster.clone());
        }
        self.save(&mut saved);
    }

    /// Whether every episode of the season on screen is watched (#114).
    pub fn season_watched(&self, series_id: String, season: Season) -> bool {
        let codes: Vec<&str> = season.episodes.iter().map(|episode| episode.code.as_str()).collect();
        self.saved.lock().expect("library").state.season_watched(&series_id, &codes)
    }

    /// A series page's Mark Watched: the season on screen only, never the others (#114).
    pub fn toggle_season_watched(&self, item: Item, season: Season, episodes: Vec<Episode>) {
        let codes: Vec<&str> = season.episodes.iter().map(|episode| episode.code.as_str()).collect();
        let known: Vec<(String, String, Option<String>)> =
            episodes.into_iter().map(|episode| (episode.code, episode.title, episode.image)).collect();
        let mut saved = self.saved.lock().expect("library");
        saved.state.toggle_season_watched(&item.id, &item.title, item.poster.clone(), &codes, &known);
        self.save(&mut saved);
    }

    /// Marks one episode watched, or not watched. `episodes` is every episode known, so that
    /// unmarking one of a series watched whole keeps the rest, and the last one marks the series.
    pub fn toggle_episode_watched(&self, item: Item, code: String, episodes: Vec<Episode>) {
        let mut saved = self.saved.lock().expect("library");
        let known: Vec<(String, String, Option<String>)> =
            episodes.into_iter().map(|episode| (episode.code, episode.title, episode.image)).collect();
        saved.state.toggle_episode_watched(&item.id, &item.title, item.poster.clone(), &code, &known);
        self.save(&mut saved);
    }

    /// Marks one episode watched, never unmarking, from the resume choice (#66).
    pub fn mark_episode_watched(&self, item: Item, code: String, episodes: Vec<Episode>) {
        let mut saved = self.saved.lock().expect("library");
        let known: Vec<(String, String, Option<String>)> =
            episodes.into_iter().map(|episode| (episode.code, episode.title, episode.image)).collect();
        saved.state.mark_episode_watched(&item.id, &item.title, item.poster.clone(), &code, &known);
        self.save(&mut saved);
    }

    /// Movies and series as rows rather than posters.
    pub fn posters_as_list(&self) -> bool {
        self.saved.lock().expect("library").state.posters_as_list
    }

    pub fn set_posters_as_list(&self, as_list: bool) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.posters_as_list = as_list;
        self.save(&mut saved);
    }

    /// Home as the rail, header, and rows instead of the classic tiles (#106). Each device keeps its own.
    pub fn modern_home(&self) -> bool {
        self.saved.lock().expect("library").state.modern_home
    }

    pub fn set_modern_home(&self, modern: bool) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.modern_home = modern;
        self.save(&mut saved);
    }

    /// Whether an episode's end offers the next one (#59), else goes back to the series page.
    pub fn auto_play_next(&self) -> bool {
        self.saved.lock().expect("library").state.auto_play_next
    }

    pub fn set_auto_play_next(&self, on: bool) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.auto_play_next = on;
        self.save(&mut saved);
    }

    /// How Movies and Series order a category's titles on this device.
    pub fn title_order(&self) -> TitleOrder {
        self.saved.lock().expect("library").state.title_order.into()
    }

    /// The language a title plays in (#113): the viewer's choice on its details page, else English.
    /// A series' episodes go by the series' id.
    pub fn audio_choice(&self, id: String) -> String {
        self.saved.lock().expect("library").state.audio_choice(&id)
    }

    /// The languages a title's details page offers, English first: those the player found in it
    /// when it last played. Fewer than two, no choice.
    pub fn audio_languages(&self, id: String) -> Vec<AudioLanguage> {
        let saved = self.saved.lock().expect("library");
        saved.state.audio_options(&id).into_iter().map(|code| AudioLanguage { label: openiptv_core::audio::label_of(&code), code }).collect()
    }

    pub fn choose_audio(&self, id: String, code: String) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.choose_audio(&id, &code);
        self.save(&mut saved);
    }

    /// The player found these audio languages in a title, as the player names them ("en", "ukr").
    pub fn saw_audio_languages(&self, id: String, languages: Vec<String>) {
        let mut saved = self.saved.lock().expect("library");
        if saved.state.saw_audio(&id, &languages) {
            self.save(&mut saved);
        }
    }

    pub fn set_title_order(&self, order: TitleOrder) {
        let mut saved = self.saved.lock().expect("library");
        saved.state.title_order = order.into();
        self.save(&mut saved);
    }

    /// Fetches a series' episodes while the viewer rests on it, so opening it waits less.
    /// Blocks on the network. A failure is not worth mentioning, since opening it tries again.
    pub fn prefetch_series(&self, item: Item) {
        let _ = self.series_with_plots(item);
    }

    pub fn series(&self, item: Item) -> Result<SeriesDetails, PlaylistError> {
        let details = self.series_with_plots(item)?;
        Ok(SeriesDetails {
            plot: details.plot,
            backdrop: details.backdrop,
            seasons: details.seasons.into_iter().map(Season::from).collect(),
            tmdb_id: details.tmdb_id,
            facts: details.facts.into_iter().map(Fact::from).collect(),
            genres: details.genres,
        })
    }

    /// The episode after `code` in this series, into the next season, or None after the last.
    /// The series' episodes are usually cached by then. Blocks on the network when not.
    pub fn next_episode(&self, series: Item, code: String) -> Option<Episode> {
        let details = self.source().ok()?.series(&series.into()).ok()?;
        let episodes: Vec<_> = details.seasons.into_iter().flat_map(|season| season.episodes).collect();
        let at = episodes.iter().position(|episode| episode.code == code)?;
        episodes.into_iter().nth(at + 1).map(Episode::from)
    }

    /// A movie's plot and backdrop from its panel. Blocks on the network.
    pub fn movie(&self, item: Item) -> Result<MovieDetails, PlaylistError> {
        let info = self.source()?.movie_info(&item.into()).map_err(|err| PlaylistError::Failed(err.to_string()))?;
        Ok(MovieDetails {
            plot: info.plot,
            backdrop: info.backdrop,
            cast: info.cast,
            tmdb_id: info.tmdb_id,
            facts: info.facts.into_iter().map(Fact::from).collect(),
            genres: info.genres,
        })
    }

    /// Asks TMDB for the genres of these titles' movies in the background, in place of any not
    /// started yet (#78). Titles whose panel lists their genres are skipped.
    pub fn want_genres(&self, items: Vec<Item>) {
        let items: Vec<CatalogItem> = items.into_iter().map(CatalogItem::from).collect();
        self.movie_genres.want(items.iter());
    }

    /// Every genre among these titles, A to Z, as far as they are known yet.
    pub fn genres_of_titles(&self, items: Vec<Item>) -> Vec<String> {
        let known: Vec<Vec<String>> = items.into_iter().filter_map(|item| self.movie_genres.genres_of(&item.into())).collect();
        openiptv_core::genres::genre_names(known.iter().map(Vec::as_slice))
    }

    /// The titles of this genre, in the order given. Titles whose genres are not known yet are
    /// left out.
    pub fn with_genre(&self, items: Vec<Item>, genre: String) -> Vec<Item> {
        items
            .into_iter()
            .filter(|item| {
                let core: CatalogItem = item.clone().into();
                self.movie_genres.genres_of(&core).is_some_and(|genres| openiptv_core::genres::has_genre(&genres, &genre))
            })
            .collect()
    }

    /// One title's genres, its panel's or TMDB's, empty while not known.
    pub fn title_genres(&self, item: Item) -> Vec<String> {
        self.movie_genres.genres_of(&item.into()).unwrap_or_default()
    }

    /// TMDB lookups for genres still to finish.
    pub fn genres_waiting(&self) -> u32 {
        self.movie_genres.waiting() as u32
    }

    /// Grows with every genre answer, so a screen knows to list them again.
    pub fn genres_answered(&self) -> u64 {
        self.movie_genres.answered()
    }
}

/// TMDB's answers were kept beside the settings, where Android never clears them. Move them
/// to the cache folder once, or drop them if that fails, since they can be fetched again.
fn move_old_tmdb_cache(old: &Path, new: &Path) {
    if !old.exists() {
        return;
    }
    if !new.exists() {
        if let Some(parent) = new.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(old, new).is_ok() {
            return;
        }
    }
    let _ = std::fs::remove_file(old);
}

fn active_is_synced(state: &Persisted) -> bool {
    state.playlists.get(state.active_playlist).is_some_and(|playlist| state.playlist_is_synced(&playlist.id))
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct AboutSpan {
    pub text: String,
    pub bold: bool,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct AboutBlock {
    /// 1 is the largest, and 0 is not a heading.
    pub heading: u8,
    pub bullet: bool,
    pub spans: Vec<AboutSpan>,
}

/// "Series - S01E02 Name", for the player's title.
/// The project's releases page, which a phone's Settings opens to look for a newer build (#65).
#[uniffi::export]
pub fn releases_page() -> String {
    openiptv_core::update::Repository::project().releases_page()
}

#[uniffi::export]
pub fn episode_label(series: String, episode: Episode) -> String {
    openiptv_core::series::episode_label(&series, &episode.code, &episode.title)
}

#[uniffi::export]
pub fn version_label() -> String {
    about::version_label()
}

#[uniffi::export]
pub fn about_page() -> Vec<AboutBlock> {
    about_blocks(about::page(include_str!("about_licences.md")))
}

fn about_blocks(blocks: Vec<about::Block>) -> Vec<AboutBlock> {
    blocks
        .into_iter()
        .map(|block| AboutBlock {
            heading: if let about::BlockKind::Heading(level) = block.kind { level } else { 0 },
            bullet: block.kind == about::BlockKind::Bullet,
            spans: block.spans.into_iter().map(|span| AboutSpan { text: span.text, bold: span.bold }).collect(),
        })
        .collect()
}

/// A newer build the Sync Hub offers this TV.
#[derive(uniffi::Record, Clone, Debug)]
pub struct AppUpdateOffer {
    pub version: String,
    /// The release's notes, drawn as the About page draws its text.
    pub notes: Vec<AboutBlock>,
    /// The APK's size in bytes.
    pub size: u64,
    /// Where to download it from the hub.
    pub url: String,
    /// The header the hub asks for, `x-openiptv-device`, with this device's id.
    pub device_id: String,
}

/// How long to wait before asking an unreachable server again.
/// A language the app can show: its saved setting, as "French", and its own name, as "Français".
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct LanguageChoice {
    pub setting: String,
    pub name: String,
}

#[uniffi::export]
pub fn language_choices() -> Vec<LanguageChoice> {
    openiptv_core::i18n::Language::ALL
        .into_iter()
        .map(|language| LanguageChoice { setting: language.setting().into(), name: language.native_name().into() })
        .collect()
}

/// Every translation for a language, from the English, so the screens look words up themselves.
/// Empty for English.
#[uniffi::export]
pub fn translations(language: String) -> std::collections::HashMap<String, String> {
    openiptv_core::i18n::catalog(openiptv_core::i18n::Language::from_setting(&language)).clone()
}

/// How the screens fit a translated label to its English width: labels up to `longest`
/// characters shrink, never below `smallest` of their size.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LabelFitting {
    pub longest: u32,
    pub smallest: f32,
    /// How much wider than the English a label may be before it shrinks.
    pub slack: f32,
}

#[uniffi::export]
pub fn label_fitting() -> LabelFitting {
    LabelFitting { longest: openiptv_core::i18n::FIT_LONGEST as u32, smallest: openiptv_core::i18n::FIT_SMALLEST, slack: openiptv_core::i18n::FIT_SLACK }
}

#[uniffi::export]
pub fn sync_retry_seconds(failures: u32) -> u64 {
    sync::retry_delay(failures).as_secs()
}

#[uniffi::export]
pub fn sync_defaults() -> SyncDefaults {
    SyncDefaults { port: sync::DEFAULT_PORT, service: sync::MDNS_SERVICE.to_string() }
}

/// Whether a typed hub address needs no port beside it, as `hub.example.com` behind a reverse
/// proxy (#99). See core's `client::is_whole_address`.
#[uniffi::export]
pub fn sync_is_whole_address(text: String) -> bool {
    sync_client::is_whole_address(&text)
}

#[uniffi::export]
pub fn install_label() -> String {
    InstallTarget::current().label().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[derive(Clone, Default)]
    struct MemoryVault(Arc<StdMutex<BTreeMap<String, String>>>);

    impl SecretVault for MemoryVault {
        fn get(&self, name: String) -> Option<String> {
            self.0.lock().unwrap().get(&name).cloned()
        }

        fn set(&self, name: String, value: String) -> bool {
            self.0.lock().unwrap().insert(name, value);
            true
        }

        fn delete(&self, name: String) {
            self.0.lock().unwrap().remove(&name);
        }
    }

    fn test_cache_dir() -> String {
        std::env::temp_dir().join(format!("openiptv-mobile-cache-{}", uuid::Uuid::new_v4())).to_string_lossy().into_owned()
    }

    #[test]
    fn tmdb_answers_move_to_the_cache_folder() {
        let settings = PathBuf::from(temp_path("tmdb-move"));
        let cache = test_cache_dir();
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let old = settings.with_file_name("tmdb-cache.json");
        std::fs::write(&old, "{}").unwrap();
        PlaylistStore::new(settings.to_string_lossy().into_owned(), cache.clone(), Box::new(MemoryVault::default()));
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(PathBuf::from(&cache).join("tmdb-cache.json")).unwrap(), "{}");

        // Already moved: a stale copy beside the settings is only removed.
        std::fs::write(&old, "stale").unwrap();
        PlaylistStore::new(settings.to_string_lossy().into_owned(), cache.clone(), Box::new(MemoryVault::default()));
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(PathBuf::from(&cache).join("tmdb-cache.json")).unwrap(), "{}");
        let _ = std::fs::remove_dir_all(settings.parent().unwrap());
        let _ = std::fs::remove_dir_all(&cache);
    }

    fn temp_path(label: &str) -> String {
        let dir = std::env::temp_dir().join(format!("openiptv-mobile-{label}-{}", uuid::Uuid::new_v4()));
        dir.join("settings.json").to_string_lossy().into_owned()
    }

    fn xtream_fields() -> PlaylistFields {
        PlaylistFields {
            name: "Mine".into(),
            xtream: true,
            host: "http://panel.example:8080".into(),
            username: "viewer".into(),
            password: "hunter2".into(),
            m3u_url: String::new(),
            epg_url: String::new(),
        }
    }

    #[test]
    fn a_new_library_offers_the_demo() {
        let library = PlaylistStore::new(temp_path("demo"), test_cache_dir(), Box::new(MemoryVault::default()));
        let playlists = library.playlists();
        assert_eq!(playlists.len(), 1);
        assert!(playlists[0].is_demo && playlists[0].active);
        library.open_playlist(playlists[0].id.clone()).unwrap();
        let live = library.categories(Kind::Live, false).unwrap();
        let items = library.items(live[0].clone()).unwrap();
        assert!(items.iter().all(|item| item.kind == Kind::Live && !item.play_url.is_empty()));
        let series = library.categories(Kind::Series, false).unwrap();
        let show = library.items(series[0].clone()).unwrap().remove(0);
        assert_eq!(library.series(show).unwrap().seasons.len(), 1);
    }

    fn opened_demo() -> Arc<PlaylistStore> {
        let library = PlaylistStore::new(temp_path("opened"), test_cache_dir(), Box::new(MemoryVault::default()));
        library.open_playlist("demo".into()).unwrap();
        library
    }

    fn first_movie(library: &PlaylistStore) -> Item {
        let movies = library.categories(Kind::Movie, false).unwrap();
        library.items(movies[0].clone()).unwrap().remove(0)
    }

    #[test]
    fn a_favorite_is_listed_and_removed() {
        let library = opened_demo();
        let movie = first_movie(&library);
        assert!(library.toggle_favorite(movie.clone()));
        assert!(library.is_favorite(movie.id.clone()));
        assert_eq!(library.favorites(Kind::Movie).unwrap()[0].id, movie.id);
        assert!(!library.toggle_favorite(movie));
        assert!(library.favorites(Kind::Movie).unwrap().is_empty());
    }

    fn viewing(item: Item, position: f64) -> Viewing {
        Viewing {
            watch_id: item.id.clone(),
            parent_id: String::new(),
            episode_play_url: String::new(),
            position_secs: position,
            duration_secs: 1000.0,
            ended: false,
            item,
        }
    }

    #[test]
    fn a_half_watched_movie_resumes_and_a_finished_one_does_not() {
        let library = opened_demo();
        let movie = first_movie(&library);
        library.report_viewing(viewing(movie.clone(), 500.0));
        assert_eq!(library.resume_position(movie.id.clone()), Some(500.0));
        assert_eq!(library.resume_rows().unwrap()[0].item.id, movie.id);
        assert_eq!(library.recently_viewed(Kind::Movie).unwrap()[0].id, movie.id);
        library.report_viewing(viewing(movie.clone(), 990.0));
        assert_eq!(library.resume_position(movie.id), None);
        assert!(library.resume_rows().unwrap().is_empty());
    }

    #[test]
    fn an_episode_lists_under_its_series_and_resumes_on_its_own() {
        let library = opened_demo();
        let series = library.categories(Kind::Series, false).unwrap();
        let show = library.items(series[0].clone()).unwrap().remove(0);
        let watch_id = format!("{}|S01E01", show.id);
        library.report_viewing(Viewing {
            watch_id: watch_id.clone(),
            parent_id: show.id.clone(),
            episode_play_url: show.play_url.clone(),
            ..viewing(show.clone(), 500.0)
        });
        assert_eq!(library.recently_viewed(Kind::Series).unwrap()[0].id, show.id);
        assert_eq!(library.resume_position(watch_id.clone()), Some(500.0));
        assert_eq!(library.resume_rows().unwrap()[0].watch_id, watch_id);
    }

    #[test]
    fn a_locked_title_needs_the_pin_and_hides_its_artwork() {
        let library = opened_demo();
        let movie = first_movie(&library);
        assert!(library.toggle_item_lock(movie.id.clone()));
        assert!(!first_movie(&library).blocked, "no PIN yet, so nothing is enforced");

        library.set_pin("4821".into(), "4821".into()).unwrap();
        assert!(!first_movie(&library).blocked, "setting the PIN unlocks this session");

        let restarted = PlaylistStore::new(library.path.to_string_lossy().into_owned(), test_cache_dir(), Box::new(MemoryVault::default()));
        restarted.open_playlist("demo".into()).unwrap();
        let locked = first_movie(&restarted);
        assert!(locked.blocked && locked.locked);
        assert_eq!(locked.poster, None);
        assert!(restarted.programmes(locked).unwrap().is_empty());

        assert_eq!(restarted.check_pin("1111".into()), PinResult::Wrong);
        assert!(first_movie(&restarted).blocked);
        assert_eq!(restarted.check_pin("4821".into()), PinResult::Correct);
        assert!(!first_movie(&restarted).blocked);
    }

    #[test]
    fn the_forgotten_pin_code_removes_the_pin() {
        let library = opened_demo();
        library.set_pin("4821".into(), "4821".into()).unwrap();
        assert_eq!(library.check_pin("010203".into()), PinResult::PinRemoved);
        let status = library.parental_status();
        assert!(!status.pin_set && !status.enabled && !status.blocking);
    }

    #[test]
    fn a_bad_new_pin_is_refused() {
        let library = opened_demo();
        assert!(library.set_pin("12".into(), "12".into()).is_err());
        assert!(library.set_pin("1234".into(), "1235".into()).is_err());
        assert!(library.set_pin("010203".into(), "010203".into()).is_err());
    }

    #[test]
    fn a_hidden_category_leaves_browsing_but_not_the_settings_list() {
        let library = opened_demo();
        let live = library.categories(Kind::Live, false).unwrap();
        library.set_category_hidden(live[0].clone(), true);
        assert_eq!(library.categories(Kind::Live, false).unwrap().len(), live.len() - 1);
        assert_eq!(library.categories(Kind::Live, true).unwrap().len(), live.len());
    }

    #[test]
    fn editing_a_playlist_keeps_its_id_and_shows_its_saved_fields() {
        let library = PlaylistStore::new(temp_path("edit"), test_cache_dir(), Box::new(MemoryVault::default()));
        let id = library.add_playlist(xtream_fields()).unwrap();
        assert_eq!(library.playlist_fields(id.clone()).unwrap().password, "hunter2");
        library.update_playlist(id.clone(), PlaylistFields { name: "Renamed".into(), ..xtream_fields() }).unwrap();
        assert!(library.playlists().iter().any(|playlist| playlist.id == id && playlist.name == "Renamed"));
    }

    #[test]
    fn a_moved_category_stays_moved_after_a_restart() {
        let path = temp_path("order");
        let library = PlaylistStore::new(path.clone(), test_cache_dir(), Box::new(MemoryVault::default()));
        library.open_playlist("demo".into()).unwrap();
        let live = library.categories(Kind::Live, false).unwrap();
        assert_eq!(live[0].name, "News");
        library.move_category(live[1].clone(), MoveStep::Top);

        let again = PlaylistStore::new(path, test_cache_dir(), Box::new(MemoryVault::default()));
        again.open_playlist("demo".into()).unwrap();
        assert_eq!(again.categories(Kind::Live, false).unwrap()[0].name, "Sports");
    }

    #[test]
    fn clear_cache_removes_history_and_favourites() {
        let library = opened_demo();
        let movie = first_movie(&library);
        library.toggle_favorite(movie.clone());
        library.report_viewing(viewing(movie, 500.0));
        assert_eq!(library.history_titles(Kind::Movie).len(), 1);
        library.clear_cache();
        assert!(library.history_titles(Kind::Movie).is_empty());
        assert!(library.favorites(Kind::Movie).unwrap().is_empty());
    }

    #[test]
    fn the_tmdb_key_is_a_secret() {
        let path = temp_path("tmdb");
        let vault = MemoryVault::default();
        let library = PlaylistStore::new(path.clone(), test_cache_dir(), Box::new(vault.clone()));
        library.set_tmdb_key(" token ".into());
        assert_eq!(library.tmdb_key(), "token");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("token"));
        assert_eq!(PlaylistStore::new(path, test_cache_dir(), Box::new(vault)).tmdb_key(), "token");
    }

    #[test]
    fn preferences_are_saved() {
        let library = opened_demo();
        let mut preferences = library.preferences();
        preferences.time_24h = true;
        preferences.live_format = LiveFormat::MpegTs;
        library.set_preferences(preferences);
        assert!(library.preferences().time_24h);
        assert_eq!(library.preferences().live_format, LiveFormat::MpegTs);
    }

    #[test]
    fn pairing_brings_the_hubs_playlist_over_as_read_only() {
        use openiptv_core::sync::server::{HubData, HubServer};

        let data = HubData { hub_id: "h1".into(), name: "Sync Hub".into(), ..HubData::default() };
        let server = HubServer::start(data, 0, |_| {}).unwrap();
        let add = |server: &HubServer| {
            server.edit_own_list(|list| list.save_playlist(None, PlaylistForm::from(xtream_fields()), false).map(|saved| saved.id)).unwrap()
        };
        let shared = add(&server);
        let pin = server.open_pairing();

        let path = temp_path("sync-client");
        let vault = MemoryVault::default();
        let library = PlaylistStore::new(path.clone(), test_cache_dir(), Box::new(vault.clone()));
        assert_eq!(library.sync_check(), SyncCheck::NotPaired);
        assert!(library.sync_pair("127.0.0.1".into(), server.port(), "not it".into(), "TV".into()).is_err());
        library.sync_pair("127.0.0.1".into(), server.port(), pin, "TV".into()).unwrap();
        assert_eq!(library.sync_status().server_name, "Sync Hub");

        assert_eq!(library.sync_check(), SyncCheck::Ready);
        assert!(library.sync_apply(), "the new playlist replaces the demo");
        assert_eq!(library.sync_check(), SyncCheck::NoChange);
        let found = library.playlists().into_iter().find(|playlist| playlist.id == shared).unwrap();
        assert!(found.active && found.synced);
        assert_eq!(library.managed_by().as_deref(), Some("Sync Hub"));
        assert!(library.active_is_synced());
        assert!(!library.categories_are_own());
        assert!(!library.use_hub_categories(), "nothing to go back to");

        // The password came over and is out of the file, and only the hub can change it.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("hunter2"));
        assert!(vault.0.lock().unwrap().contains_key("sync-client-key"));
        assert!(library.update_playlist(shared.clone(), xtream_fields()).is_err());
        library.delete_playlist(shared.clone());
        assert!(library.playlists().iter().any(|playlist| playlist.id == shared));
        assert!(!library.toggle_item_lock("vod-1".into()));

        // Still paired after a restart, with its key.
        let again = PlaylistStore::new(path, test_cache_dir(), Box::new(vault));
        assert_eq!(again.sync_check(), SyncCheck::NoChange);

        // The list goes, and this device's copy is its own. Another comes, and it is asked.
        server.remove_list();
        assert_eq!(again.sync_check(), SyncCheck::NoChange);
        assert!(again.managed_by().is_none());
        assert!(!again.active_is_synced());
        let shared = add(&server);
        assert_eq!(again.sync_check(), SyncCheck::NewList { name: "Sync Hub".into() });
        assert!(again.managed_by().is_none(), "still its own until it says yes");
        again.sync_accept();
        assert_eq!(again.managed_by().as_deref(), Some("Sync Hub"));
        assert!(again.playlists().iter().any(|playlist| playlist.id == shared && playlist.synced));
        assert_eq!(again.sync_check(), SyncCheck::NoChange);

        // Standalone sets the link aside and the hub keeps this device, so Use Sync Hub needs no
        // pairing (#77).
        again.sync_standalone();
        assert!(again.managed_by().is_none());
        assert_eq!(again.sync_check(), SyncCheck::NotPaired);
        assert_eq!(server.data().clients.len(), 1, "the hub still lists it");
        assert!(again.sync_resume());
        assert!(matches!(again.sync_check(), SyncCheck::Ready | SyncCheck::NoChange));
        again.sync_apply();
        assert_eq!(again.managed_by().as_deref(), Some("Sync Hub"));

        server.remove_client(&server.data().clients[0].id);
        assert!(matches!(again.sync_check(), SyncCheck::Removed { .. }));
        assert_eq!(again.sync_check(), SyncCheck::NotPaired, "removed, it pairs again");
        assert!(!again.sync_resume(), "nothing set aside to take back");
        assert!(again.managed_by().is_none());
        let kept = again.playlists().into_iter().find(|playlist| playlist.id == shared).unwrap();
        assert!(!kept.synced, "the copy stays, and is now this device's own");
    }

    #[test]
    // Choosing a language changes it for the whole process, so tests leave that to core's.
    fn the_screens_get_each_language_s_words() {
        assert_eq!(translations("French".into()).get("Settings").map(String::as_str), Some("Paramètres"));
        assert!(translations("English".into()).is_empty());
    }

    #[test]
    fn the_demo_never_needs_refreshing_and_a_fresh_playlist_does_not_either() {
        let library = PlaylistStore::new(temp_path("refresh"), test_cache_dir(), Box::new(MemoryVault::default()));
        assert!(!library.refresh_due());
        let demo = library.playlists()[0].id.clone();
        library.open_playlist(demo).unwrap();
        assert!(!library.refresh_due());
    }

    #[test]
    fn browsing_before_opening_a_playlist_is_a_readable_error() {
        let library = PlaylistStore::new(temp_path("closed"), test_cache_dir(), Box::new(MemoryVault::default()));
        assert_eq!(library.categories(Kind::Live, false).unwrap_err().to_string(), "No playlist is open.");
    }

    #[test]
    fn a_saved_playlist_survives_a_restart_with_its_secret_out_of_the_file() {
        let path = temp_path("restart");
        let vault = MemoryVault::default();
        let id = PlaylistStore::new(path.clone(), test_cache_dir(), Box::new(vault.clone())).add_playlist(xtream_fields()).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("hunter2"));
        assert_eq!(vault.0.lock().unwrap().get(&format!("playlist:{id}")).map(String::as_str), Some("hunter2"));

        let again = PlaylistStore::new(path, test_cache_dir(), Box::new(vault));
        assert!(again.playlists().iter().any(|playlist| playlist.id == id && playlist.name == "Mine" && !playlist.is_demo));
    }

    #[test]
    fn deleting_a_playlist_removes_its_secret() {
        let vault = MemoryVault::default();
        let library = PlaylistStore::new(temp_path("delete"), test_cache_dir(), Box::new(vault.clone()));
        let id = library.add_playlist(xtream_fields()).unwrap();
        library.delete_playlist(id.clone());
        assert!(library.playlists().iter().all(|playlist| playlist.id != id));
        assert!(!vault.0.lock().unwrap().contains_key(&format!("playlist:{id}")));
    }

    #[test]
    fn a_bad_form_is_a_readable_error_and_saves_nothing() {
        let library = PlaylistStore::new(temp_path("bad"), test_cache_dir(), Box::new(MemoryVault::default()));
        let err = library.add_playlist(PlaylistFields { name: " ".into(), ..xtream_fields() }).unwrap_err();
        assert_eq!(err.to_string(), "Playlist name is required.");
        assert_eq!(library.playlists().len(), 1);
    }

    #[test]
    fn a_bad_address_is_a_readable_error() {
        let library = PlaylistStore::new(temp_path("address"), test_cache_dir(), Box::new(MemoryVault::default()));
        let id = library
            .add_playlist(PlaylistFields { xtream: false, m3u_url: "not a url".into(), ..xtream_fields() })
            .unwrap();
        let err = library.open_playlist(id).unwrap_err();
        assert!(!err.to_string().is_empty());
    }
}

/// Whether a live stream can be recorded so the player can pause and go back (#27).
#[uniffi::export]
pub fn can_timeshift(url: String) -> bool {
    openiptv_core::timeshift::recordable(&url)
}

/// A live channel recorded as it plays, served to the player from this device, so it can pause,
/// go back, and return to live (#27). It stops, and deletes what it recorded, on `stop` or when
/// dropped.
#[derive(uniffi::Object)]
pub struct TimeshiftSession {
    inner: Mutex<Option<openiptv_core::timeshift::Timeshift>>,
    url: String,
}

#[uniffi::export]
impl TimeshiftSession {
    /// Starts recording `url` in a folder under `dir`, keeping the newest `max_minutes` within
    /// `max_megabytes`.
    #[uniffi::constructor]
    pub fn start(url: String, user_agent: Option<String>, referrer: Option<String>, dir: String, max_megabytes: u32, max_minutes: u32) -> Result<Arc<Self>, PlaylistError> {
        let limits = openiptv_core::timeshift::Limits { max_bytes: u64::from(max_megabytes) * 1024 * 1024, max_secs: f64::from(max_minutes) * 60.0 };
        let inner = openiptv_core::timeshift::Timeshift::start(&url, user_agent.as_deref(), referrer.as_deref(), Path::new(&dir), limits)
            .map_err(|err| PlaylistError::Failed(err.to_string()))?;
        let url = inner.playlist_url();
        Ok(Arc::new(Self { inner: Mutex::new(Some(inner)), url }))
    }

    /// The local playlist the player opens.
    pub fn playlist_url(&self) -> String {
        self.url.clone()
    }

    pub fn stop(&self) {
        *self.inner.lock().expect("timeshift") = None;
    }
}

/// `count` of `names` at random, kept in the order given (#105).
fn pick_some(mut names: Vec<String>, count: usize) -> Vec<String> {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|time| time.as_nanos() as u64).unwrap_or(1) | 1;
    let mut state = seed;
    let mut next = move || {
        // xorshift, which is plenty for choosing rows.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    while names.len() > count {
        let at = (next() % names.len() as u64) as usize;
        names.remove(at);
    }
    names
}
