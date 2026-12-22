//! What is saved for the viewer: settings, favorites, watch history, and locks.
//! Nothing here touches a file or the OS. `store` does that.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::playlist::{CatalogItem, ItemKind, PlaylistKind, SavedPlaylist};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryPref {
    pub name: String,
    pub hidden: bool,
}

/// What this device does for settings sync, one thing at a time. Off is Standalone.
///
/// `Server` was a desktop hosting its own clients, and `Primary` a desktop sending its settings
/// to a hub. Both load as Standalone: `sync::forget_old_server` drops what they left behind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncRole {
    #[default]
    #[serde(alias = "Server", alias = "Primary")]
    Off,
    /// Takes playlists and settings from a Sync Hub.
    Client,
    /// Runs a Sync Hub in the app, for other devices. Desktops only. This device's own settings
    /// stay its own, as when Standalone.
    Hub,
}

/// Where a device stands with its Sync Hub. See `Persisted::sync_mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    /// Not taking anything from a hub. Everything can be edited here.
    Standalone,
    /// Its settings come from the hub, and are read-only here.
    ClientPaired,
    /// Paired, but the hub cannot be reached or has no list, so its copy can be edited.
    ClientDisconnected,
}

/// A device paired with this PC when it could be a sync server. Only read, so that the
/// device's key can be removed from the `SecretStore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncDevice {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub key: String,
}

/// The server this client is paired with. `key` is a secret, kept in the `SecretStore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SyncClientState {
    pub server_id: String,
    pub server_name: String,
    pub host: String,
    pub port: u16,
    pub device_id: String,
    #[serde(default)]
    pub key: String,
    /// What the hub last sent. Empty means nothing yet.
    #[serde(default)]
    pub revision: String,
    /// Where the list this device follows comes from: the hub's own id. Empty means none yet.
    /// Saved as `primary_id` before hubs stopped taking a Primary.
    #[serde(default, alias = "primary_id")]
    pub source_id: String,
    #[serde(default, alias = "primary_name")]
    pub source_name: String,
    /// The list this device followed was removed, so the next one has to be accepted first.
    #[serde(default)]
    pub detached: bool,
    /// Playlists that came from the server, and so are read-only here.
    #[serde(default)]
    pub synced_ids: Vec<String>,
    /// Synced playlists whose categories the viewer reordered or hid on this device. Their
    /// order and hiding stay as they are here when the hub's settings come again. Locks still
    /// come from the hub.
    #[serde(default)]
    pub own_categories: Vec<String>,
    /// The last check found the server unavailable, so its copy can be edited here for now.
    #[serde(skip)]
    pub unavailable: bool,
    /// The hub's whole address when it was signed in to by one, as `https://hub.example.com`
    /// behind a reverse proxy, used instead of `host` and `port`. Empty for a hub paired by its
    /// network address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// The profile this device signed in as, which it always opens. Empty when it was paired
    /// with an access token, or signed in with the admin's login.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    /// The name this device last gave the hub, at pairing or since (#100). Empty for a link from
    /// before it was kept, which tells the hub its name at the next check.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSettings {
    pub role: SyncRole,
    /// The hub's port, to offer next time. Its address comes from what is typed.
    pub port: u16,
    /// From when this PC could be a sync server. Emptied by `sync::forget_old_server`.
    pub devices: Vec<SyncDevice>,
    /// The link to a hub, as a client.
    pub client: Option<SyncClientState>,
    /// The hub's profiles, and this device's copies of them. See `sync::profiles`.
    pub profiles: crate::sync::profiles::ProfileState,
    /// The link to a hub this device set aside for Standalone or a hub of its own (#77). Choosing
    /// Use Sync Hub again takes it back, so the device need not pair again unless the hub removed it.
    pub parked: Option<SyncClientState>,
    /// The Sync Hub this PC runs, while its role is Hub. Only the desktop uses it, so it is left out
    /// of the file until changed.
    #[serde(skip_serializing_if = "HubSettings::is_default")]
    pub hub: HubSettings,
}

impl SyncSettings {
    /// The hub this device follows: the one it paired with while it uses a Sync Hub, or, on a PC
    /// running a hub, that hub itself, which the PC follows as any device does (#83).
    pub fn following(&self) -> Option<&SyncClientState> {
        self.client.as_ref().filter(|_| matches!(self.role, SyncRole::Client | SyncRole::Hub))
    }

    pub fn following_mut(&mut self) -> Option<&mut SyncClientState> {
        self.client.as_mut().filter(|_| matches!(self.role, SyncRole::Client | SyncRole::Hub))
    }
}

/// How the desktop runs its Sync Hub (#77): the options the hub run on its own takes from its
/// environment, as in Docker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubSettings {
    /// What devices and the admin page call it. Empty is the computer's name.
    pub name: String,
    /// The admin page's port.
    pub admin_port: u16,
    /// Watch, the player for browsers and phones, at /watch/ on the admin port.
    pub watch: bool,
    /// Offers paired Android devices the newest release of `update_repo`.
    pub updates: bool,
    /// The repository's web address. Empty is the project's own.
    pub update_repo: String,
    /// A read-only token for a private repository. Kept in the credential store.
    pub update_token: String,
    /// Runs in its own process, which stays after the app closes and starts at sign-in.
    pub background: bool,
    /// Its address behind a reverse proxy, such as `hub.example.com` (#99). Devices that find
    /// the hub offer it beside the local address. Empty for none.
    pub public_url: String,
}

/// The desktop's admin page port. Docker's 8080 is too often taken on a desktop.
pub const HUB_ADMIN_PORT: u16 = 47811;

impl HubSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for HubSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            admin_port: HUB_ADMIN_PORT,
            watch: false,
            updates: false,
            update_repo: String::new(),
            update_token: String::new(),
            background: false,
            public_url: String::new(),
        }
    }
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            role: SyncRole::Off,
            port: crate::sync::DEFAULT_PORT,
            devices: Vec::new(),
            client: None,
            profiles: Default::default(),
            parked: None,
            hub: HubSettings::default(),
        }
    }
}

/// How dates are written: Home's date, a playlist's expiry, and the Sync Hub's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DateFormat {
    /// November 10, 2026
    #[default]
    Long,
    /// Nov 10, 2026
    Short,
    /// 2026/11/10
    YearMonthDay,
    /// 11/10/2026
    MonthDayYear,
}

impl DateFormat {
    pub const ALL: [DateFormat; 4] = [DateFormat::Long, DateFormat::Short, DateFormat::YearMonthDay, DateFormat::MonthDayYear];

    /// The choice as Settings lists it, with an example.
    pub fn label(self) -> &'static str {
        match self {
            DateFormat::Long => "Long: November 10, 2026",
            DateFormat::Short => "Short: Nov 10, 2026",
            DateFormat::YearMonthDay => "Numeric: 2026/11/10",
            DateFormat::MonthDayYear => "Numeric: 11/10/2026",
        }
    }

    /// The name the Sync Hub's page sends and stores.
    pub fn key(self) -> &'static str {
        match self {
            DateFormat::Long => "Long",
            DateFormat::Short => "Short",
            DateFormat::YearMonthDay => "YearMonthDay",
            DateFormat::MonthDayYear => "MonthDayYear",
        }
    }

    /// A day in this format. An impossible date is written as numbers.
    pub fn format(self, year: i32, month: u32, day: u32) -> String {
        self.format_in(crate::i18n::language(), year, month, day)
    }

    /// `format`, in a language other than the one this app shows, as the hub's pages do.
    pub fn format_in(self, language: crate::i18n::Language, year: i32, month: u32, day: u32) -> String {
        let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month, day) else {
            return format!("{year:04}/{month:02}/{day:02}");
        };
        // In French and Spanish, the day comes first, with the language's own month names.
        if language != crate::i18n::Language::English && matches!(self, DateFormat::Long | DateFormat::Short) {
            return local_date(language, self == DateFormat::Long, year, month, day);
        }
        let pattern = match self {
            DateFormat::Long => "%B %-d, %Y",
            DateFormat::Short => "%b %d, %Y",
            DateFormat::YearMonthDay => "%Y/%m/%d",
            DateFormat::MonthDayYear => "%m/%d/%Y",
        };
        date.format(pattern).to_string()
    }

    /// A saved `YYYY-MM-DD`, as a playlist's expiry is kept, in this format. Anything else, as
    /// a panel's own wording, is returned as it is.
    pub fn show(self, saved: &str) -> String {
        self.show_in(crate::i18n::language(), saved)
    }

    /// `show`, in a language other than the one this app shows.
    pub fn show_in(self, language: crate::i18n::Language, saved: &str) -> String {
        let mut parts = saved.trim().splitn(3, '-');
        let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
            return saved.to_string();
        };
        match (year.parse(), month.parse(), day.parse()) {
            (Ok(year), Ok(month), Ok(day)) if year > 0 && chrono::NaiveDate::from_ymd_opt(year, month, day).is_some() => self.format_in(language, year, month, day),
            _ => saved.to_string(),
        }
    }
}

/// A Long or Short date in French or Spanish: "16 novembre 2026", "16 nov. 2026",
/// "16 de noviembre de 2026", "16 nov 2026".
fn local_date(language: crate::i18n::Language, long: bool, year: i32, month: u32, day: u32) -> String {
    const FRENCH: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    const FRENCH_SHORT: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
    const SPANISH: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    const SPANISH_SHORT: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];
    let at = (month.clamp(1, 12) - 1) as usize;
    match (language, long) {
        (crate::i18n::Language::Spanish, true) => format!("{day} de {} de {year}", SPANISH[at]),
        (crate::i18n::Language::Spanish, false) => format!("{day} {} {year}", SPANISH_SHORT[at]),
        (_, true) => format!("{day} {} {year}", FRENCH[at]),
        (_, false) => format!("{day} {} {year}", FRENCH_SHORT[at]),
    }
}

/// One step on a Hide & Reorder list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryMove {
    Up,
    Down,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamFormat {
    Default,
    MpegTs,
    Hls,
}

impl StreamFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::MpegTs => "MPEGTS (.ts)",
            Self::Hls => "HLS (.m3u8)",
        }
    }

    /// File extension of Xtream live streams. Default is MPEG-TS, as on the TV: a real panel was
    /// far slower to answer for HLS, and only MPEG-TS channels are recorded to pause (#39).
    pub fn extension(self) -> &'static str {
        self.extension_defaulting_to("ts")
    }

    /// For a platform whose player does better with another format.
    pub fn extension_defaulting_to(self, default: &'static str) -> &'static str {
        match self {
            Self::MpegTs => "ts",
            Self::Hls => "m3u8",
            Self::Default => default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelSort {
    Default,
    Az,
    Za,
}

impl ChannelSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Az => "Order by A-Z",
            Self::Za => "Order by Z-A",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoUpdate {
    EveryTime,
    Daily,
    TwoDays,
}

/// The language a new install shows. `i18n::Language` lists the others.
pub const LANGUAGE: &str = "English";

/// The shortest wait between updates, and after a failed one, so that coming back to the
/// app often does not hammer a panel.
const REFRESH_FLOOR: Duration = Duration::from_secs(15 * 60);

/// When the open playlist last loaded, to tell when it should update again. Wall-clock
/// time, because a TV's monotonic clock stops while it sleeps.
#[derive(Debug, Default)]
pub struct RefreshClock {
    last: Option<SystemTime>,
    failed: bool,
}

impl RefreshClock {
    pub fn loaded(&mut self, ok: bool) {
        self.loaded_at(ok, SystemTime::now());
    }

    fn loaded_at(&mut self, ok: bool, now: SystemTime) {
        self.last = Some(now);
        self.failed = !ok;
    }

    pub fn due(&self, choice: AutoUpdate) -> bool {
        self.due_at(choice, SystemTime::now())
    }

    fn due_at(&self, choice: AutoUpdate, now: SystemTime) -> bool {
        let Some(last) = self.last else {
            return false;
        };
        let wait = if self.failed { REFRESH_FLOOR } else { choice.interval() };
        // A clock set backwards reads as not due, and sorts itself out once time passes.
        now.duration_since(last).is_ok_and(|age| age >= wait)
    }
}

impl AutoUpdate {
    pub fn interval(self) -> Duration {
        match self {
            Self::EveryTime => REFRESH_FLOOR,
            Self::Daily => Duration::from_secs(24 * 60 * 60),
            Self::TwoDays => Duration::from_secs(2 * 24 * 60 * 60),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EveryTime => "Auto-Update Live, Movie & Series every time",
            Self::Daily => "Auto-Update Live, Movie & Series every day",
            Self::TwoDays => "Auto-Update Live, Movie & Series after 2 days",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubtitleSettings {
    pub enabled: bool,
    pub size: f32,
    pub color: [u8; 3],
    pub background: [u8; 3],
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            size: 40.0,
            color: [255, 255, 255],
            background: [0, 0, 0],
        }
    }
}

/// What a device knows of one title's audio languages (#113).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TitleAudio {
    /// Language codes the player found in it, English first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
    /// The language the viewer picked on its details page. None plays English when it has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chosen: Option<String>,
    /// When this last changed, in milliseconds, so the oldest go first.
    pub at: u64,
}

/// How long live TV plays with nothing pressed before a device asks "Are you still watching?",
/// unless the Sync Hub sets another wait (#115).
pub const STILL_WATCHING_DEFAULT_MINUTES: u32 = 150;
/// The waits the Sync Hub may choose, in minutes (#115).
pub const STILL_WATCHING_RANGE: std::ops::RangeInclusive<u32> = 15..=1440;

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl Persisted {
    /// The wait before "Are you still watching?", in minutes (#115).
    pub fn still_watching_wait(&self) -> u32 {
        if self.still_watching_minutes == 0 { STILL_WATCHING_DEFAULT_MINUTES } else { self.still_watching_minutes }
    }
}

/// The most titles whose audio languages a device keeps.
pub const MAX_TITLE_AUDIO: usize = 2_000;

/// A field missing from an older file takes its default instead of failing the whole file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Persisted {
    pub playlists: Vec<SavedPlaylist>,
    pub active_playlist: usize,
    pub user_agent: String,
    pub time_format_24h: bool,
    pub date_format: DateFormat,
    pub live_categories: Vec<CategoryPref>,
    pub movie_categories: Vec<CategoryPref>,
    pub series_categories: Vec<CategoryPref>,
    pub live_stream_format: StreamFormat,
    pub live_channel_sort: ChannelSort,
    /// Movies and series as a column of rows instead of a grid of posters. Each device keeps its own.
    pub posters_as_list: bool,
    /// Home as the rail, header, and rows (the Modern Home Screen) instead of the classic tiles.
    /// Each device keeps its own, and every device starts on the classic one (#106).
    pub modern_home: bool,
    /// The Modern Home Screen's rows as the viewer set them in Customize Home Screen (#105), by
    /// playlist id. A playlist without one shows the default. For the Sync Hub's playlists it
    /// travels with the open profile (`PlaylistDoc::home`), as favourites do.
    pub home_choices: HashMap<String, HomeChoice>,
    /// How Movies and Series order a category's titles. Each device keeps its own.
    pub title_order: crate::browse::TitleOrder,
    /// Auto Play Next (#59): about two minutes before an episode ends, Up next counts down and
    /// plays the next one. Off, it waits for Play Now, and an episode's end goes back to the
    /// series page. Off by default, under a new name so 0.1.50's saved default does not keep it on.
    /// Each device keeps its own.
    #[serde(rename = "auto_play_next_episode")]
    pub auto_play_next: bool,
    /// Audio languages by title id, a series' episodes under the series (#113): those the player
    /// found in it, and the one the viewer chose. Each device keeps its own, the newest
    /// `MAX_TITLE_AUDIO`. Left out of the file while empty, so older versions read it unchanged.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub title_audio: HashMap<String, TitleAudio>,
    pub auto_update: AutoUpdate,
    pub subtitles: SubtitleSettings,
    pub language: String,
    pub parental_enabled: bool,
    /// Only read from older files, then replaced by `parental_pin_hash`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub parental_pin: String,
    /// Empty means no PIN is set.
    pub parental_pin_hash: String,
    /// Locks of the active playlist, swapped with it like `favorite_ids`.
    pub locked_items: Vec<String>,
    pub locked_categories: Vec<String>,
    /// Personal TMDB key. Empty means TMDB is not used.
    #[serde(default)]
    pub tmdb_api_key: String,
    /// How long live TV plays with nothing pressed before "Are you still watching?", in
    /// minutes, as the Sync Hub sets it (#115). 0 is the app's own wait,
    /// `STILL_WATCHING_DEFAULT_MINUTES`. Left out of the file while 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub still_watching_minutes: u32,
    /// Catalog item ids marked from the Live TV favourite button.
    #[serde(default)]
    pub favorite_ids: Vec<String>,
    /// Movies and series episodes the viewer has started or finished.
    #[serde(default)]
    pub watch_history: Vec<WatchEntry>,
    /// Playlist that `favorite_ids` and `watch_history` belong to. Item ids only
    /// mean something inside one playlist. None marks a file from before this.
    pub data_owner: Option<String>,
    /// Favorites and history of the playlists that are not active.
    pub playlist_data: HashMap<String, PlaylistData>,
    /// What a screen needs to list a favorite or watched title without its category.
    /// Swapped with the playlist like `favorite_ids`. The desktop holds whole catalogs
    /// and leaves this empty.
    pub saved_items: Vec<SavedItem>,
    pub sync: SyncSettings,
}

/// The Modern Home Screen's rows for one playlist, as chosen in Customize Home Screen (#105).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeChoice {
    /// The order of the LiveTV, Movies, and Series rows. Any left out follow in that order.
    pub sections: Vec<ItemKind>,
    /// Movies' categories on Home, by name, in order, at most `HOME_CATEGORIES`. Empty picks
    /// them at random from the first `HOME_CATEGORY_POOL`.
    pub movie: Vec<String>,
    /// As `movie`, for Series.
    pub series: Vec<String>,
}

/// Categories of each of Movies and Series on the Modern Home Screen (#105).
pub const HOME_CATEGORIES: usize = 3;
/// Home's categories are picked at random from this many at the top of the category list.
pub const HOME_CATEGORY_POOL: usize = 10;

impl HomeChoice {
    /// The three sections in the viewer's order, any not named after the rest in the usual order.
    pub fn section_order(&self) -> Vec<ItemKind> {
        let mut order: Vec<ItemKind> = Vec::new();
        for kind in self.sections.iter().chain(&[ItemKind::Live, ItemKind::Movie, ItemKind::Series]) {
            if !order.contains(kind) {
                order.push(*kind);
            }
        }
        order
    }

    /// The categories chosen for one section; empty for Live TV, whose row is its favourites.
    pub fn categories(&self, kind: ItemKind) -> &[String] {
        match kind {
            ItemKind::Movie => &self.movie,
            ItemKind::Series => &self.series,
            ItemKind::Live => &[],
        }
    }
}

impl Persisted {
    /// The language a title plays in (#113): the viewer's choice, else English.
    pub fn audio_choice(&self, id: &str) -> String {
        self.title_audio.get(id).and_then(|audio| audio.chosen.clone()).unwrap_or_else(|| crate::audio::PREFERRED.to_string())
    }

    /// The languages a title's details page offers: those the player found in it, English first.
    /// Fewer than two means there is nothing to choose.
    pub fn audio_options(&self, id: &str) -> Vec<String> {
        self.title_audio.get(id).map(|audio| audio.seen.clone()).unwrap_or_default()
    }

    /// Remembers the viewer's language for a title.
    pub fn choose_audio(&mut self, id: &str, code: &str) {
        let Some(code) = crate::audio::code_of(code) else { return };
        let entry = self.title_audio.entry(id.to_string()).or_default();
        entry.chosen = (code != crate::audio::PREFERRED).then(|| code.to_string());
        entry.at = now_ms();
        self.trim_title_audio();
    }

    /// Remembers the languages the player found in a title. True when that changed anything.
    pub fn saw_audio(&mut self, id: &str, names: &[String]) -> bool {
        let codes = crate::audio::ordered(names);
        if codes.len() < 2 && !self.title_audio.contains_key(id) {
            // One language offers no choice, and keeping it would only fill the file.
            return false;
        }
        let entry = self.title_audio.entry(id.to_string()).or_default();
        let merged = crate::audio::ordered(entry.seen.iter().chain(&codes));
        if merged == entry.seen {
            return false;
        }
        entry.seen = merged;
        entry.at = now_ms();
        self.trim_title_audio();
        true
    }

    fn trim_title_audio(&mut self) {
        if self.title_audio.len() <= MAX_TITLE_AUDIO {
            return;
        }
        let mut ages: Vec<(u64, String)> = self.title_audio.iter().map(|(id, audio)| (audio.at, id.clone())).collect();
        ages.sort();
        for (_, id) in ages.into_iter().take(self.title_audio.len() - MAX_TITLE_AUDIO) {
            self.title_audio.remove(&id);
        }
    }

    /// The open playlist's Home choice, or the default.
    pub fn home_choice(&self) -> HomeChoice {
        self.playlists.get(self.active_playlist).and_then(|playlist| self.home_choices.get(&playlist.id)).cloned().unwrap_or_default()
    }

    /// Sets the open playlist's Home choice. The default is not kept.
    pub fn set_home_choice(&mut self, mut choice: HomeChoice) {
        let Some(id) = self.playlists.get(self.active_playlist).map(|playlist| playlist.id.clone()) else { return };
        choice.movie.truncate(HOME_CATEGORIES);
        choice.series.truncate(HOME_CATEGORIES);
        choice.sections = choice.section_order();
        if choice.sections == HomeChoice::default().section_order() && choice.movie.is_empty() && choice.series.is_empty() {
            self.home_choices.remove(&id);
        } else {
            self.home_choices.insert(id, choice);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistData {
    pub favorite_ids: Vec<String>,
    pub watch_history: Vec<WatchEntry>,
    pub locked_items: Vec<String>,
    pub locked_categories: Vec<String>,
    pub saved_items: Vec<SavedItem>,
    pub live_categories: Vec<CategoryPref>,
    pub movie_categories: Vec<CategoryPref>,
    pub series_categories: Vec<CategoryPref>,
}

/// A title kept outside the catalog. This goes in the settings file, so it holds no
/// stream URL, which can carry the login. `media` is the panel's file name, such as
/// `71.mkv`, and `source` rebuilds the URL from it. An episode's id is `series|code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedItem {
    pub id: String,
    pub title: String,
    pub group: String,
    pub kind: ItemKind,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub media: String,
}

impl SavedItem {
    pub fn from_item(item: &CatalogItem) -> Self {
        let on_panel = item.id.starts_with("live-") || item.id.starts_with("vod-") || item.id.starts_with("series-");
        let media = if on_panel { item.play_url.rsplit('/').next().unwrap_or_default() } else { "" };
        Self {
            id: item.id.clone(),
            title: item.title.clone(),
            group: item.group.clone(),
            kind: item.kind,
            poster: item.poster.clone(),
            media: media.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatchKind {
    Movie,
    Episode,
    Series,
    Channel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchEntry {
    pub id: String,
    pub title: String,
    pub kind: WatchKind,
    #[serde(default)]
    pub parent_id: String,
    #[serde(default)]
    pub poster: Option<String>,
    pub completed: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    /// When this last changed here, in milliseconds since 1970, so that a profile's copies on
    /// several devices can tell which is newer. 0 in files from before profiles.
    #[serde(default)]
    pub updated_at: u64,
}

/// Titles kept in one playlist's watch history. The oldest go first, so the file stays small
/// on a TV that is never cleared.
pub const MAX_WATCH_HISTORY: usize = 1_000;

/// Milliseconds since 1970, for `WatchEntry::updated_at` and a profile's changes.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
}

impl WatchEntry {
    pub fn remaining_secs(&self) -> f64 {
        (self.duration_secs - self.position_secs).max(0.0)
    }

    /// Catch Up keeps a title after more than 10% has been watched and more than 10% is still left.
    pub fn in_catchup(&self) -> bool {
        self.duration_secs > 0.0
            && !self.completed
            && self.position_secs > self.duration_secs * 0.10
            && self.remaining_secs() > self.duration_secs * 0.10
    }

    pub fn remaining_label(&self) -> String {
        let mins = (self.remaining_secs() / 60.0).ceil().max(1.0) as u64;
        if mins >= 60 {
            format!("{}h {:02}m", mins / 60, mins % 60)
        } else {
            format!("{mins}m")
        }
    }
}

/// One viewing of a movie or episode, as the player reports it when it stops.
#[derive(Debug, Clone)]
pub struct PlaybackReport {
    pub watch_id: String,
    pub title: String,
    pub kind: WatchKind,
    pub parent_id: String,
    pub poster: Option<String>,
    pub position: f64,
    pub duration: f64,
    pub ended: bool,
}

/// None means the viewing is not worth remembering. Otherwise the value says whether
/// the title now counts as finished. More than 10% watched with more than 10% left is
/// resumable; less than 10% left is finished. Clips of 30 seconds or less only count
/// when they play to the end.
pub fn playback_outcome(position: f64, duration: f64, ended: bool) -> Option<bool> {
    let remaining = if duration > 0.0 { (duration - position).max(0.0) } else { f64::MAX };
    let watched = duration > 0.0 && position > duration * 0.10;
    let resumable = watched && remaining > duration * 0.10;
    let long_enough = duration > 30.0;
    let completed = ended || (long_enough && watched && !resumable);
    (completed || (long_enough && resumable)).then_some(completed)
}

impl Default for Persisted {
    fn default() -> Self {
        Self {
            playlists: vec![demo_playlist()],
            active_playlist: 0,
            user_agent: "OpenIPTV-Player/0.1".into(),
            time_format_24h: false,
            date_format: DateFormat::Long,
            live_categories: Vec::new(),
            movie_categories: Vec::new(),
            series_categories: Vec::new(),
            live_stream_format: StreamFormat::Default,
            live_channel_sort: ChannelSort::Default,
            posters_as_list: false,
            modern_home: false,
            home_choices: HashMap::new(),
            title_order: crate::browse::TitleOrder::default(),
            auto_play_next: false,
            title_audio: HashMap::new(),
            auto_update: AutoUpdate::Daily,
            subtitles: SubtitleSettings::default(),
            language: LANGUAGE.into(),
            parental_enabled: false,
            parental_pin: String::new(),
            parental_pin_hash: String::new(),
            locked_items: Vec::new(),
            locked_categories: Vec::new(),
            tmdb_api_key: String::new(),
            still_watching_minutes: 0,
            favorite_ids: Vec::new(),
            watch_history: Vec::new(),
            data_owner: None,
            playlist_data: HashMap::new(),
            saved_items: Vec::new(),
            sync: SyncSettings::default(),
        }
    }
}

impl Persisted {
    pub fn upsert_watch(&mut self, mut entry: WatchEntry) {
        entry.updated_at = now_ms();
        if let Some(slot) = self.watch_history.iter_mut().find(|saved| saved.id == entry.id) {
            *slot = entry;
        } else {
            self.watch_history.push(entry);
            self.trim_watch_history(MAX_WATCH_HISTORY);
        }
    }

    /// Keep the `limit` entries changed most recently, in their order. Entries from before
    /// changes were stamped count as oldest, earlier ones first.
    fn trim_watch_history(&mut self, limit: usize) {
        let excess = self.watch_history.len().saturating_sub(limit);
        if excess == 0 {
            return;
        }
        let mut oldest: Vec<(u64, usize)> =
            self.watch_history.iter().enumerate().map(|(index, entry)| (entry.updated_at, index)).collect();
        oldest.sort_unstable();
        let dropped: HashSet<usize> = oldest.into_iter().take(excess).map(|(_, index)| index).collect();
        let mut index = 0;
        self.watch_history.retain(|_| {
            index += 1;
            !dropped.contains(&(index - 1))
        });
        self.prune_saved_items();
    }

    /// The language these settings choose.
    pub fn shown_language(&self) -> crate::i18n::Language {
        crate::i18n::Language::from_setting(&self.language)
    }

    /// Chooses the language, and shows it from now on.
    pub fn set_language(&mut self, language: crate::i18n::Language) {
        self.language = language.setting().to_string();
        crate::i18n::set_language(language);
    }

    pub fn is_completed(&self, id: &str) -> bool {
        self.watch_history.iter().any(|entry| entry.id == id && entry.completed)
    }

    fn episodes_completed(&self, series_id: &str) -> usize {
        self.watch_history
            .iter()
            .filter(|entry| entry.parent_id == series_id && entry.kind == WatchKind::Episode && entry.completed)
            .count()
    }

    /// `episode_total` is unknown until the series page has loaded its episodes.
    pub fn series_complete(&self, series_id: &str, episode_total: Option<usize>) -> bool {
        if self.is_completed(series_id) {
            return true;
        }
        episode_total.is_some_and(|total| total > 0 && self.episodes_completed(series_id) >= total)
    }

    /// Ids that get a "watched" mark on their poster.
    pub fn watched_ids(&self, episode_totals: &HashMap<String, usize>) -> HashSet<String> {
        let mut ids: HashSet<String> = self
            .watch_history
            .iter()
            .filter(|entry| entry.completed && matches!(entry.kind, WatchKind::Movie | WatchKind::Series))
            .map(|entry| entry.id.clone())
            .collect();
        for (series_id, total) in episode_totals {
            if self.series_complete(series_id, Some(*total)) {
                ids.insert(series_id.clone());
            }
        }
        ids
    }

    pub fn episode_watched(&self, series_id: &str, code: &str) -> bool {
        self.is_completed(&format!("{series_id}|{code}")) || self.is_completed(series_id)
    }

    pub fn resumable(&self, id: &str) -> Option<WatchEntry> {
        self.watch_history.iter().find(|entry| entry.id == id && entry.in_catchup()).cloned()
    }

    /// Where a series page starts (#52): the first episode stopped part way or not watched, as
    /// (season, episode) positions. One marked watched, or watched with the whole series, counts
    /// as watched. `codes` lists each season's episode codes in order.
    pub fn first_unfinished(&self, series_id: &str, codes: &[Vec<&str>]) -> (usize, usize) {
        crate::series::first_unfinished(codes, |code| {
            self.episode_watched(series_id, code) && self.resumable(&format!("{series_id}|{code}")).is_none()
        })
    }

    /// Save a viewing if it is worth remembering, and say whether it was finished.
    pub fn record_playback(&mut self, report: PlaybackReport) -> Option<bool> {
        let completed = playback_outcome(report.position, report.duration, report.ended)?;
        self.upsert_watch(WatchEntry {
            id: report.watch_id,
            title: report.title,
            kind: report.kind,
            parent_id: report.parent_id,
            poster: report.poster,
            completed,
            position_secs: if completed { report.duration.max(report.position) } else { report.position },
            duration_secs: report.duration,
            updated_at: 0,
        });
        Some(completed)
    }

    /// Mark a series finished once every episode is. True when that changed anything.
    pub fn complete_series_if_done(
        &mut self,
        series_id: &str,
        episode_total: usize,
        title: String,
        poster: Option<String>,
    ) -> bool {
        if episode_total == 0 || self.is_completed(series_id) || self.episodes_completed(series_id) < episode_total {
            return false;
        }
        self.upsert_watch(WatchEntry {
            id: series_id.to_string(),
            title,
            kind: WatchKind::Series,
            parent_id: String::new(),
            poster,
            completed: true,
            position_secs: 0.0,
            duration_secs: 0.0,
            updated_at: 0,
        });
        true
    }

    pub fn toggle_movie_watched(&mut self, id: &str, title: &str, poster: Option<String>) {
        if self.is_completed(id) {
            self.watch_history.retain(|entry| entry.id != id);
            return;
        }
        self.upsert_watch(WatchEntry {
            id: id.to_string(),
            title: title.to_string(),
            kind: WatchKind::Movie,
            parent_id: String::new(),
            poster,
            completed: true,
            position_secs: 0.0,
            duration_secs: 0.0,
            updated_at: 0,
        });
    }

    /// `episodes` is (code, title, image) for what is known of the series, and may be empty.
    pub fn toggle_series_watched(
        &mut self,
        id: &str,
        title: &str,
        poster: Option<String>,
        episode_total: Option<usize>,
        episodes: &[(String, String, Option<String>)],
    ) {
        if self.series_complete(id, episode_total) {
            self.watch_history.retain(|entry| entry.id != id && entry.parent_id != id);
            return;
        }
        self.upsert_watch(WatchEntry {
            id: id.to_string(),
            title: title.to_string(),
            kind: WatchKind::Series,
            parent_id: String::new(),
            poster: poster.clone(),
            completed: true,
            position_secs: 0.0,
            duration_secs: 0.0,
            updated_at: 0,
        });
        for (code, episode_title, image) in episodes {
            self.upsert_watch(WatchEntry {
                id: format!("{id}|{code}"),
                title: format!("{title} - {code} {episode_title}"),
                kind: WatchKind::Episode,
                parent_id: id.to_string(),
                poster: image.clone().or_else(|| poster.clone()),
                completed: true,
                position_secs: 0.0,
                duration_secs: 0.0,
                updated_at: 0,
            });
        }
    }

    /// Marks one episode watched, or not watched. Unmarking an episode of a series marked
    /// watched whole keeps the rest: the series mark gives way to a mark on each other episode.
    /// Marking the last unwatched episode marks the series. `episodes` is (code, title, image)
    /// for every episode known.
    pub fn toggle_episode_watched(
        &mut self,
        series_id: &str,
        series_title: &str,
        poster: Option<String>,
        code: &str,
        episodes: &[(String, String, Option<String>)],
    ) {
        let episode_id = format!("{series_id}|{code}");
        let mark = |state: &mut Self, (code, title, image): &(String, String, Option<String>)| {
            state.upsert_watch(WatchEntry {
                id: format!("{series_id}|{code}"),
                title: format!("{series_title} - {code} {title}"),
                kind: WatchKind::Episode,
                parent_id: series_id.to_string(),
                poster: image.clone().or_else(|| poster.clone()),
                completed: true,
                position_secs: 0.0,
                duration_secs: 0.0,
                updated_at: 0,
            });
        };
        if self.episode_watched(series_id, code) {
            if self.is_completed(series_id) {
                self.watch_history.retain(|entry| entry.id != series_id);
                for episode in episodes.iter().filter(|episode| episode.0 != code) {
                    if !self.is_completed(&format!("{series_id}|{}", episode.0)) {
                        mark(self, episode);
                    }
                }
            }
            self.watch_history.retain(|entry| entry.id != episode_id);
            return;
        }
        self.mark_episode_watched(series_id, series_title, poster, code, episodes);
    }

    /// Whether every episode of one season is watched, a series page's Mark Watched (#114).
    /// `codes` is the season's episode codes; an empty season is never watched.
    pub fn season_watched(&self, series_id: &str, codes: &[&str]) -> bool {
        !codes.is_empty() && codes.iter().all(|code| self.episode_watched(series_id, code))
    }

    /// A series page's Mark Watched (#114): marks the season on screen watched, or not watched,
    /// leaving the other seasons as they are. Unmarking a season of a series marked watched whole
    /// gives each episode of the other seasons its own mark first. Marking the last unwatched
    /// season marks the series. `season` lists that season's codes, and `episodes` is (code,
    /// title, image) for every episode known.
    pub fn toggle_season_watched(
        &mut self,
        series_id: &str,
        series_title: &str,
        poster: Option<String>,
        season: &[&str],
        episodes: &[(String, String, Option<String>)],
    ) {
        let entry = |code: &str| -> (String, String, Option<String>) {
            episodes.iter().find(|episode| episode.0 == code).cloned().unwrap_or_else(|| (code.to_string(), String::new(), None))
        };
        let mark = |state: &mut Self, (code, title, image): (String, String, Option<String>)| {
            state.upsert_watch(WatchEntry {
                id: format!("{series_id}|{code}"),
                title: format!("{series_title} - {code} {title}"),
                kind: WatchKind::Episode,
                parent_id: series_id.to_string(),
                poster: image.or_else(|| poster.clone()),
                completed: true,
                position_secs: 0.0,
                duration_secs: 0.0,
                updated_at: 0,
            });
        };
        if self.season_watched(series_id, season) {
            if self.is_completed(series_id) {
                self.watch_history.retain(|entry| entry.id != series_id);
                for episode in episodes.iter().filter(|episode| !season.contains(&episode.0.as_str())) {
                    if !self.is_completed(&format!("{series_id}|{}", episode.0)) {
                        mark(self, episode.clone());
                    }
                }
            }
            let ids: HashSet<String> = season.iter().map(|code| format!("{series_id}|{code}")).collect();
            self.watch_history.retain(|entry| !ids.contains(&entry.id));
            return;
        }
        for code in season {
            if !self.is_completed(&format!("{series_id}|{code}")) {
                mark(self, entry(code));
            }
        }
        self.complete_series_if_done(series_id, episodes.len(), series_title.to_string(), poster.clone());
    }

    /// Marks one episode watched, never unmarking: the resume choice's Mark as Watched (#66).
    /// It replaces any place the episode stopped, so it leaves Continue Watching.
    pub fn mark_episode_watched(
        &mut self,
        series_id: &str,
        series_title: &str,
        poster: Option<String>,
        code: &str,
        episodes: &[(String, String, Option<String>)],
    ) {
        if self.is_completed(&format!("{series_id}|{code}")) {
            return;
        }
        let (code, title, image) = episodes.iter().find(|episode| episode.0 == code).cloned().unwrap_or_else(|| (code.to_string(), String::new(), None));
        self.upsert_watch(WatchEntry {
            id: format!("{series_id}|{code}"),
            title: format!("{series_title} - {code} {title}"),
            kind: WatchKind::Episode,
            parent_id: series_id.to_string(),
            poster: image.or_else(|| poster.clone()),
            completed: true,
            position_secs: 0.0,
            duration_secs: 0.0,
            updated_at: 0,
        });
        self.complete_series_if_done(series_id, episodes.len(), series_title.to_string(), poster);
    }

    /// Add time spent on a live channel to its running total.
    pub fn add_channel_time(&mut self, id: &str, title: &str, poster: Option<String>, seconds: f64) {
        let previous = self
            .watch_history
            .iter()
            .find(|entry| entry.id == id && entry.kind == WatchKind::Channel)
            .map_or(0.0, |entry| entry.position_secs);
        self.upsert_watch(WatchEntry {
            id: id.to_string(),
            title: title.to_string(),
            kind: WatchKind::Channel,
            parent_id: String::new(),
            poster,
            completed: false,
            position_secs: previous + seconds,
            duration_secs: 0.0,
            updated_at: 0,
        });
    }

    /// Take a title off the resume lists. For a series, `episode` narrows it to one
    /// episode. True when anything was removed.
    pub fn dismiss_resume(&mut self, id: &str, kind: ItemKind, episode: Option<&str>) -> bool {
        let before = self.watch_history.len();
        self.watch_history.retain(|entry| {
            if !entry.in_catchup() {
                return true;
            }
            match kind {
                ItemKind::Series => match episode {
                    Some(code) => entry.id != format!("{id}|{code}"),
                    None => entry.parent_id != id,
                },
                _ => entry.id != id,
            }
        });
        self.watch_history.len() != before
    }

    /// Put away the current playlist's favorites and history and bring in this playlist's.
    pub fn switch_playlist_data(&mut self, id: &str) {
        if self.data_owner.as_deref() == Some(id) {
            return;
        }
        let incoming = self.playlist_data.remove(id).unwrap_or_default();
        let favorite_ids = std::mem::replace(&mut self.favorite_ids, incoming.favorite_ids);
        let watch_history = std::mem::replace(&mut self.watch_history, incoming.watch_history);
        let locked_items = std::mem::replace(&mut self.locked_items, incoming.locked_items);
        let locked_categories = std::mem::replace(&mut self.locked_categories, incoming.locked_categories);
        let saved_items = std::mem::replace(&mut self.saved_items, incoming.saved_items);
        // Each playlist has its own categories, so its order and hidden ones must not be
        // judged against another playlist's list.
        let live_categories = std::mem::replace(&mut self.live_categories, incoming.live_categories);
        let movie_categories = std::mem::replace(&mut self.movie_categories, incoming.movie_categories);
        let series_categories = std::mem::replace(&mut self.series_categories, incoming.series_categories);
        if let Some(owner) = self.data_owner.replace(id.to_string()) {
            self.playlist_data.insert(
                owner,
                PlaylistData {
                    favorite_ids,
                    watch_history,
                    locked_items,
                    locked_categories,
                    saved_items,
                    live_categories,
                    movie_categories,
                    series_categories,
                },
            );
        }
    }

    fn paired_server(&self) -> Option<&SyncClientState> {
        self.sync.following()
    }

    /// Where this device stands with its hub right now.
    pub fn sync_mode(&self) -> SyncMode {
        match (self.sync.role, &self.sync.client) {
            (SyncRole::Client | SyncRole::Hub, Some(client)) if client.unavailable || client.source_id.is_empty() => SyncMode::ClientDisconnected,
            (SyncRole::Client | SyncRole::Hub, Some(_)) => SyncMode::ClientPaired,
            _ => SyncMode::Standalone,
        }
    }

    /// The hub's name, when this device takes its settings from it right now.
    pub fn managed_by(&self) -> Option<&str> {
        if self.sync_mode() != SyncMode::ClientPaired {
            return None;
        }
        self.paired_server().map(|client| client.source_name.as_str())
    }

    /// True for a playlist only the hub can change right now. Its categories can still be
    /// reordered and hidden here: see `categories_are_own`.
    pub fn playlist_is_synced(&self, id: &str) -> bool {
        self.managed_by().is_some()
            && self.paired_server().is_some_and(|client| client.synced_ids.iter().any(|synced| synced == id))
    }

    /// Only the built-in demo is saved, as on a new install: Home asks, at every launch, whether
    /// to add a playlist (#75).
    pub fn only_demo(&self) -> bool {
        self.playlists.iter().all(|playlist| matches!(playlist.kind, PlaylistKind::M3uText))
    }

    /// True for a playlist the Sync Hub sent, whether or not the hub is reachable right now.
    /// Playlists lists these apart from this device's own.
    pub fn playlist_from_hub(&self, id: &str) -> bool {
        self.paired_server().is_some_and(|client| client.synced_ids.iter().any(|synced| synced == id))
    }

    /// True for a synced playlist whose category order and hiding the viewer changed here, so
    /// the hub's next settings leave them as they are.
    pub fn categories_are_own(&self, id: &str) -> bool {
        self.paired_server().is_some_and(|client| client.own_categories.iter().any(|own| own == id))
    }

    /// The open playlist's categories were reordered or hidden by the viewer. A synced playlist
    /// keeps that order from then on, instead of taking the hub's again. `move_category` and
    /// `set_category_hidden` call this. A caller that rewrites the list itself calls it too.
    pub fn categories_changed_here(&mut self) {
        let Some(id) = self.data_owner.clone() else {
            return;
        };
        if !self.playlist_is_synced(&id) {
            return;
        }
        if let Some(client) = self.sync.client.as_mut() {
            if !client.own_categories.contains(&id) {
                client.own_categories.push(id);
            }
        }
    }

    /// What the Settings screen says about sync.
    pub fn sync_note(&self) -> Option<String> {
        if self.sync.role == SyncRole::Hub {
            return Some("This PC runs a Sync Hub for other devices.".into());
        }
        let client = self.paired_server()?;
        Some(if client.unavailable {
            crate::tf!("{hub} is not available. Changes made here last until it is back.", hub = client.server_name)
        } else if client.detached {
            crate::tf!("{hub} has no playlists for this device. It now manages its own settings.", hub = client.server_name)
        } else if client.source_id.is_empty() {
            crate::tf!("Paired with {hub}, which has nothing to send yet. Add playlists on its admin page.", hub = client.server_name)
        } else {
            crate::tf!("Managed by {hub}", hub = client.source_name)
        })
    }

    /// Remember how to list a title. Saved items no favorite or history entry needs are dropped.
    pub fn remember_item(&mut self, saved: SavedItem) {
        if let Some(slot) = self.saved_items.iter_mut().find(|known| known.id == saved.id) {
            *slot = saved;
        } else {
            self.saved_items.push(saved);
        }
        self.prune_saved_items();
    }

    /// Remembers how to list each favourite and watched title found in this catalog, for a
    /// device that keeps whole catalogs and so never needed `saved_items`. A profile carries them
    /// to devices that do.
    pub fn remember_listed(&mut self, catalog: &[CatalogItem]) {
        let wanted: HashSet<&str> = self
            .favorite_ids
            .iter()
            .map(String::as_str)
            .chain(self.watch_history.iter().flat_map(|entry| [entry.id.as_str(), entry.parent_id.as_str()]))
            .filter(|id| !id.is_empty())
            .collect();
        let known: HashSet<String> = self.saved_items.iter().map(|saved| saved.id.clone()).collect();
        let found: Vec<SavedItem> = catalog
            .iter()
            .filter(|item| wanted.contains(item.id.as_str()) && !known.contains(&item.id))
            .map(SavedItem::from_item)
            .collect();
        self.saved_items.extend(found);
    }

    pub fn prune_saved_items(&mut self) {
        let favorite_ids = &self.favorite_ids;
        let watch_history = &self.watch_history;
        self.saved_items
            .retain(|saved| {
                favorite_ids.contains(&saved.id)
                    || watch_history.iter().any(|entry| entry.id == saved.id || entry.parent_id == saved.id)
            });
    }

    pub fn is_favorite(&self, id: &str) -> bool {
        self.favorite_ids.iter().any(|favorite| favorite == id)
    }

    /// True when the title is now a favorite.
    pub fn toggle_favorite(&mut self, saved: SavedItem) -> bool {
        if self.is_favorite(&saved.id) {
            let id = saved.id;
            self.favorite_ids.retain(|favorite| *favorite != id);
            self.prune_saved_items();
            return false;
        }
        self.favorite_ids.push(saved.id.clone());
        self.remember_item(saved);
        true
    }

    /// Favorites of one section, oldest first.
    pub fn favorite_items(&self, kind: ItemKind) -> Vec<SavedItem> {
        self.favorite_ids
            .iter()
            .filter_map(|id| self.saved_items.iter().find(|saved| saved.id == *id))
            .filter(|saved| saved.kind == kind)
            .cloned()
            .collect()
    }

    /// Put a title at the front of Recently Viewed.
    pub fn move_to_recent(&mut self, id: &str) {
        if let Some(index) = self.watch_history.iter().position(|entry| entry.id == id) {
            let mut entry = self.watch_history.remove(index);
            entry.updated_at = now_ms();
            self.watch_history.push(entry);
        }
    }

    /// Ids of every title with a history entry, latest first. Episodes count as their series.
    pub fn recent_ids(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        self.watch_history
            .iter()
            .rev()
            .map(|entry| if entry.parent_id.is_empty() { entry.id.as_str() } else { entry.parent_id.as_str() })
            .filter(|id| seen.insert(*id))
            .collect()
    }

    /// Titles of one section with a history entry, latest first.
    pub fn recent_items(&self, kind: ItemKind) -> Vec<SavedItem> {
        self.recent_ids()
            .into_iter()
            .filter_map(|id| self.saved_items.iter().find(|saved| saved.id == id))
            .filter(|saved| saved.kind == kind)
            .cloned()
            .collect()
    }

    /// The titles to mark "Continue Watching" (#42): each movie, and each episode's series,
    /// stopped part way through with more than a tenth left, by id.
    pub fn continuing(&self) -> HashSet<String> {
        self.watch_history
            .iter()
            .filter(|entry| entry.in_catchup())
            .filter_map(|entry| match entry.kind {
                WatchKind::Movie => Some(entry.id.clone()),
                WatchKind::Episode if !entry.parent_id.is_empty() => Some(entry.parent_id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Movies and episodes that can be picked up again, latest first.
    pub fn resume_items(&self) -> Vec<(SavedItem, WatchEntry)> {
        self.watch_history
            .iter()
            .rev()
            .filter(|entry| entry.in_catchup())
            .filter_map(|entry| Some((self.saved_items.iter().find(|saved| saved.id == entry.id)?.clone(), entry.clone())))
            .collect()
    }

    /// Clear one section's history, along with its favorites as the desktop does.
    pub fn clear_section_history(&mut self, kind: ItemKind) {
        let in_section: HashSet<String> =
            self.saved_items.iter().filter(|saved| saved.kind == kind).map(|saved| saved.id.clone()).collect();
        self.clear_recent(kind);
        self.favorite_ids.retain(|id| !in_section.contains(id));
        self.prune_saved_items();
    }

    /// Clear one section's Recently Viewed, and only that: its favourites stay.
    pub fn clear_recent(&mut self, kind: ItemKind) {
        self.watch_history.retain(|entry| match kind {
            ItemKind::Live => entry.kind != WatchKind::Channel,
            ItemKind::Movie => entry.kind != WatchKind::Movie,
            ItemKind::Series => !matches!(entry.kind, WatchKind::Series | WatchKind::Episode),
        });
        self.prune_saved_items();
    }

    /// Moves a favourite one place, or to the top, among `shown`: the favourites one list shows,
    /// in its order. Favourites of other lists keep their places. True when it moved.
    pub fn move_favorite(&mut self, shown: &[String], id: &str, step: CategoryMove) -> bool {
        let mut order: Vec<String> = shown.iter().filter(|shown| self.favorite_ids.contains(shown)).cloned().collect();
        order.dedup();
        let Some(at) = order.iter().position(|known| known == id) else {
            return false;
        };
        match step {
            CategoryMove::Up if at > 0 => order.swap(at, at - 1),
            CategoryMove::Down if at + 1 < order.len() => order.swap(at, at + 1),
            CategoryMove::Top if at > 0 => {
                let moved = order.remove(at);
                order.insert(0, moved);
            }
            _ => return false,
        }
        let slots: Vec<usize> = self
            .favorite_ids
            .iter()
            .enumerate()
            .filter(|(_, favourite)| order.contains(favourite))
            .map(|(slot, _)| slot)
            .collect();
        for (slot, favourite) in slots.into_iter().zip(order) {
            self.favorite_ids[slot] = favourite;
        }
        true
    }

    /// The forgotten-PIN code removes the PIN and turns the lock off.
    pub fn clear_pin(&mut self) {
        self.parental_pin_hash.clear();
        self.parental_enabled = false;
    }

    /// What History lists for one section, latest first.
    pub fn history_titles(&self, kind: ItemKind) -> Vec<String> {
        self.watch_history
            .iter()
            .rev()
            .filter(|entry| match kind {
                ItemKind::Live => entry.kind == WatchKind::Channel,
                ItemKind::Movie => entry.kind == WatchKind::Movie,
                ItemKind::Series => matches!(entry.kind, WatchKind::Series | WatchKind::Episode),
            })
            .map(|entry| entry.title.clone())
            .collect()
    }

    /// Clear Cache removes all history and favourites, on every playlist.
    pub fn clear_all_history(&mut self) {
        for kind in [ItemKind::Live, ItemKind::Movie, ItemKind::Series] {
            self.clear_section_history(kind);
        }
        self.clear_other_playlist_history();
    }

    pub fn move_category(&mut self, kind: ItemKind, name: &str, step: CategoryMove) {
        let prefs = prefs_for_mut(self, kind);
        let Some(index) = prefs.iter().position(|pref| pref.name == name) else {
            return;
        };
        match step {
            CategoryMove::Up if index > 0 => prefs.swap(index, index - 1),
            CategoryMove::Down if index + 1 < prefs.len() => prefs.swap(index, index + 1),
            CategoryMove::Top if index > 0 => {
                let pref = prefs.remove(index);
                prefs.insert(0, pref);
            }
            _ => return,
        }
        self.categories_changed_here();
    }

    pub fn category_hidden(&self, kind: ItemKind, name: &str) -> bool {
        prefs_for(self, kind).iter().any(|pref| pref.name == name && pref.hidden)
    }

    pub fn set_category_hidden(&mut self, kind: ItemKind, name: &str, hidden: bool) {
        let prefs = prefs_for_mut(self, kind);
        if let Some(pref) = prefs.iter_mut().find(|pref| pref.name == name) {
            if pref.hidden == hidden {
                return;
            }
            pref.hidden = hidden;
        } else {
            prefs.push(CategoryPref { name: name.to_string(), hidden });
        }
        self.categories_changed_here();
    }

    /// A deleted playlist takes its favorites and history with it.
    /// Remove a playlist and what was saved for it. The list is never left empty.
    /// True when the active playlist changed, so the catalog must load again.
    pub fn remove_playlist(&mut self, id: &str) -> bool {
        let Some(index) = self.playlists.iter().position(|playlist| playlist.id == id) else {
            return false;
        };
        let was_active = self.active_playlist == index;
        self.forget_playlist_data(id);
        self.playlists.remove(index);
        if self.playlists.is_empty() {
            self.playlists.push(demo_playlist());
            self.active_playlist = 0;
            return true;
        }
        if was_active {
            self.active_playlist = self.active_playlist.min(self.playlists.len() - 1);
        } else if self.active_playlist > index {
            self.active_playlist -= 1;
        }
        was_active
    }

    pub fn forget_playlist_data(&mut self, id: &str) {
        if self.data_owner.as_deref() == Some(id) {
            self.data_owner = None;
            self.favorite_ids.clear();
            self.watch_history.clear();
            self.locked_items.clear();
            self.locked_categories.clear();
            self.saved_items.clear();
            self.live_categories.clear();
            self.movie_categories.clear();
            self.series_categories.clear();
        } else {
            self.playlist_data.remove(id);
        }
    }

    /// Clearing the cache must not lift the locks of the other playlists.
    pub fn clear_other_playlist_history(&mut self) {
        for data in self.playlist_data.values_mut() {
            data.favorite_ids.clear();
            data.watch_history.clear();
        }
    }

    /// Older files saved the PIN itself. It is hashed on the first load.
    pub(crate) fn migrate_pin(&mut self) {
        if !self.parental_pin.is_empty() {
            self.parental_pin_hash = crate::parental::hash_pin(&self.parental_pin);
            self.parental_pin.clear();
        }
    }

    /// Older files kept one shared list. Hand each id to the playlist kind it came from.
    pub(crate) fn migrate_unscoped(&mut self) {
        if self.data_owner.is_some() {
            return;
        }
        let active = self
            .playlists
            .get(self.active_playlist)
            .map(|playlist| playlist.id.clone())
            .unwrap_or_else(|| "demo".into());
        let mut data: HashMap<String, PlaylistData> = HashMap::new();
        for id in std::mem::take(&mut self.favorite_ids) {
            let owner = self.legacy_owner(&id);
            data.entry(owner).or_default().favorite_ids.push(id);
        }
        for entry in std::mem::take(&mut self.watch_history) {
            let owner = self.legacy_owner(&entry.id);
            data.entry(owner).or_default().watch_history.push(entry);
        }
        let current = data.remove(&active).unwrap_or_default();
        self.favorite_ids = current.favorite_ids;
        self.watch_history = current.watch_history;
        self.playlist_data = data;
        self.data_owner = Some(active);
    }

    fn legacy_owner(&self, item_id: &str) -> String {
        if item_id.starts_with("demo-") {
            return "demo".into();
        }
        let m3u = item_id.starts_with("m3u-");
        let fits = |playlist: &&SavedPlaylist| match playlist.kind {
            PlaylistKind::M3uUrl(_) => m3u,
            PlaylistKind::Xtream(_) => !m3u,
            PlaylistKind::M3uText => false,
        };
        self.playlists
            .get(self.active_playlist)
            .filter(fits)
            .or_else(|| self.playlists.iter().find(fits))
            .map(|playlist| playlist.id.clone())
            .unwrap_or_else(|| "unassigned".into())
    }
}

/// M3U ids used to be row numbers (`m3u-12`, `m3u-12-1`). History remembers titles,
/// so entries are matched back to the catalog by title. A row number alone cannot
/// be trusted, because the list may have moved since it was saved.
pub fn rekey_legacy_m3u(history: &mut [WatchEntry], catalog: &[CatalogItem]) {
    let is_legacy = |id: &str| {
        id.strip_prefix("m3u-")
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit() || ch == '-'))
    };
    let find = |kind: ItemKind, title: &str| {
        catalog
            .iter()
            .find(|item| item.kind == kind && item.title == title)
            .map(|item| item.id.clone())
    };
    for entry in history.iter_mut() {
        match entry.kind {
            WatchKind::Episode => {
                let Some((parent, code)) = entry.id.split_once('|') else {
                    continue;
                };
                if !is_legacy(parent) {
                    continue;
                }
                let series = entry.title.rsplit_once(" - ").map_or(entry.title.as_str(), |(series, _)| series);
                if let Some(id) = find(ItemKind::Series, series) {
                    entry.id = format!("{id}|{code}");
                    entry.parent_id = id;
                }
            }
            kind if is_legacy(&entry.id) => {
                let item_kind = match kind {
                    WatchKind::Movie => ItemKind::Movie,
                    WatchKind::Series => ItemKind::Series,
                    _ => ItemKind::Live,
                };
                if let Some(id) = find(item_kind, &entry.title) {
                    entry.id = id;
                }
            }
            _ => {}
        }
    }
}

pub fn demo_playlist() -> SavedPlaylist {
    SavedPlaylist {
        id: "demo".into(),
        name: "Demo".into(),
        kind: PlaylistKind::M3uText,
        expires: None,
        epg_url: String::new(),
    }
}

pub fn prefs_for(state: &Persisted, kind: ItemKind) -> &Vec<CategoryPref> {
    match kind {
        ItemKind::Live => &state.live_categories,
        ItemKind::Movie => &state.movie_categories,
        ItemKind::Series => &state.series_categories,
    }
}

pub fn prefs_for_mut(state: &mut Persisted, kind: ItemKind) -> &mut Vec<CategoryPref> {
    match kind {
        ItemKind::Live => &mut state.live_categories,
        ItemKind::Movie => &mut state.movie_categories,
        ItemKind::Series => &mut state.series_categories,
    }
}

/// Keep order and hide flags for categories in this catalog, drop the rest, then append new names.
/// Categories that belong only to another playlist are removed.
pub fn sync_categories(prefs: &mut Vec<CategoryPref>, names: impl IntoIterator<Item = String>) {
    let incoming: Vec<String> = names.into_iter().collect();
    let keep: std::collections::HashSet<String> = incoming.iter().cloned().collect();
    prefs.retain(|pref| keep.contains(&pref.name));
    let mut seen: std::collections::HashSet<String> = prefs.iter().map(|pref| pref.name.clone()).collect();
    for name in incoming {
        if seen.insert(name.clone()) {
            prefs.push(CategoryPref {
                name,
                hidden: false,
            });
        }
    }
}

/// Stable sort: categories follow `prefs` order, and rows inside a category stay put.
pub fn sort_by_category_order<T>(items: &mut [T], prefs: &[CategoryPref], group: impl Fn(&T) -> &str) {
    let rank: std::collections::HashMap<&str, usize> = prefs
        .iter()
        .enumerate()
        .map(|(index, pref)| (pref.name.as_str(), index))
        .collect();
    items.sort_by(|a, b| {
        let left = rank.get(group(a)).copied().unwrap_or(usize::MAX);
        let right = rank.get(group(b)).copied().unwrap_or(usize::MAX);
        left.cmp(&right)
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn one_episode_marks_and_unmarks_without_losing_the_rest() {
        let mut state = Persisted::default();
        let episodes: Vec<(String, String, Option<String>)> =
            ["S01E01", "S01E02", "S01E03"].iter().map(|code| (code.to_string(), String::new(), None)).collect();
        state.toggle_episode_watched("s", "Show", None, "S01E01", &episodes);
        assert!(state.episode_watched("s", "S01E01") && !state.episode_watched("s", "S01E02"));
        state.toggle_episode_watched("s", "Show", None, "S01E02", &episodes);
        state.toggle_episode_watched("s", "Show", None, "S01E03", &episodes);
        assert!(state.is_completed("s"), "the last one marks the series");
        // Unmarking one of a finished series keeps the others.
        state.toggle_episode_watched("s", "Show", None, "S01E02", &episodes);
        assert!(!state.is_completed("s"));
        assert!(state.episode_watched("s", "S01E01") && state.episode_watched("s", "S01E03"));
        assert!(!state.episode_watched("s", "S01E02"));
    }

    #[test]
    fn a_series_starts_on_the_first_episode_not_watched_or_marked() {
        let mut state = Persisted::default();
        let episodes: Vec<(String, String, Option<String>)> =
            ["S01E01", "S01E02", "S01E03"].iter().map(|code| (code.to_string(), String::new(), None)).collect();
        let codes = vec![vec!["S01E01", "S01E02", "S01E03"]];
        assert_eq!(state.first_unfinished("s", &codes), (0, 0));
        // Marked by hand, not played: still passed over (#52).
        state.toggle_episode_watched("s", "Show", None, "S01E01", &episodes);
        assert_eq!(state.first_unfinished("s", &codes), (0, 1));
        state.toggle_episode_watched("s", "Show", None, "S01E02", &episodes);
        state.toggle_episode_watched("s", "Show", None, "S01E03", &episodes);
        assert_eq!(state.first_unfinished("s", &codes), (0, 0), "all watched starts at the first");
        state.toggle_episode_watched("s", "Show", None, "S01E03", &episodes);
        assert_eq!(state.first_unfinished("s", &codes), (0, 2));
    }

    #[test]
    fn marking_an_episode_stopped_part_way_watched_never_unmarks_it() {
        let mut state = Persisted::default();
        let episodes: Vec<(String, String, Option<String>)> =
            ["S01E01", "S01E02"].iter().map(|code| (code.to_string(), String::new(), None)).collect();
        state.toggle_series_watched("s", "Show", None, Some(2), &episodes);
        state.upsert_watch(WatchEntry {
            id: "s|S01E02".into(),
            title: "Show - S01E02".into(),
            kind: WatchKind::Episode,
            parent_id: "s".into(),
            poster: None,
            completed: false,
            position_secs: 600.0,
            duration_secs: 2400.0,
            updated_at: 0,
        });
        assert!(state.resumable("s|S01E02").is_some());
        // The series counts as watched, which the toggle would have taken as "unmark".
        state.mark_episode_watched("s", "Show", None, "S01E02", &episodes);
        assert!(state.is_completed("s|S01E02"));
        assert!(state.resumable("s|S01E02").is_none(), "no longer in Continue Watching");
        state.mark_episode_watched("s", "Show", None, "S01E02", &episodes);
        assert!(state.is_completed("s|S01E02"), "a second mark keeps it watched");
    }
    use crate::xtream::XtreamAccount;

    #[test]
    fn only_default_follows_the_platform_for_a_live_stream() {
        assert_eq!(StreamFormat::Default.extension(), "ts");
        assert_eq!(StreamFormat::Default.extension_defaulting_to("ts"), "ts");
        assert_eq!(StreamFormat::Hls.extension_defaulting_to("ts"), "m3u8");
        assert_eq!(StreamFormat::MpegTs.extension_defaulting_to("m3u8"), "ts");
    }

    #[test]
    fn a_playlist_updates_on_the_chosen_schedule() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let hours = |count: u64| start + Duration::from_secs(count * 60 * 60);
        let mut clock = RefreshClock::default();
        assert!(!clock.due_at(AutoUpdate::EveryTime, hours(100)), "nothing loaded yet");

        clock.loaded_at(true, start);
        assert!(!clock.due_at(AutoUpdate::EveryTime, start + Duration::from_secs(14 * 60)));
        assert!(clock.due_at(AutoUpdate::EveryTime, start + Duration::from_secs(15 * 60)));
        assert!(!clock.due_at(AutoUpdate::Daily, hours(23)));
        assert!(clock.due_at(AutoUpdate::Daily, hours(24)));
        assert!(!clock.due_at(AutoUpdate::TwoDays, hours(47)));
        assert!(clock.due_at(AutoUpdate::TwoDays, hours(48)));
        assert!(!clock.due_at(AutoUpdate::Daily, start - Duration::from_secs(60)), "clock set backwards");
    }

    #[test]
    fn a_failed_update_tries_again_soon_but_not_at_once() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut clock = RefreshClock::default();
        clock.loaded_at(false, start);
        assert!(!clock.due_at(AutoUpdate::TwoDays, start + Duration::from_secs(14 * 60)));
        assert!(clock.due_at(AutoUpdate::TwoDays, start + Duration::from_secs(15 * 60)));
        clock.loaded_at(true, start);
        assert!(!clock.due_at(AutoUpdate::TwoDays, start + Duration::from_secs(15 * 60)));
    }

    pub(crate) fn with_playlists() -> Persisted {
        let mut state = Persisted::default();
        state.playlists.push(SavedPlaylist {
            id: "x".into(),
            name: "Portal".into(),
            kind: PlaylistKind::Xtream(XtreamAccount::new("http://panel.invalid", "alice", "hunter2").unwrap()),
            expires: None,
            epg_url: "http://panel.invalid/xmltv.php?password=hunter4".into(),
        });
        state.playlists.push(SavedPlaylist {
            id: "m".into(),
            name: "List".into(),
            kind: PlaylistKind::M3uUrl("http://list.invalid/get.php?password=hunter3".into()),
            expires: None,
            epg_url: String::new(),
        });
        state.tmdb_api_key = "tmdbsecret".into();
        state
    }

    fn catalog_item(id: &str, kind: ItemKind, url: &str) -> CatalogItem {
        CatalogItem {
            id: id.into(),
            title: format!("Title {id}"),
            group: "G".into(),
            kind,
            poster: None,
            backdrop: None,
            play_url: url.into(),
            user_agent: None,
            referrer: None,
            catchup: false,
            catchup_info: None,
            epg_id: None,
            added: 0,
            rating: 0,
            genres: Vec::new(),
            tmdb: None,
        }
    }

    #[test]
    fn a_saved_item_never_holds_the_login_in_its_url() {
        let panel = SavedItem::from_item(&catalog_item("vod-71", ItemKind::Movie, "http://p.test/movie/me/secret/71.mkv"));
        assert_eq!(panel.media, "71.mkv");
        let m3u = SavedItem::from_item(&catalog_item("m3u-u1", ItemKind::Live, "http://p.test/get?password=secret"));
        assert_eq!(m3u.media, "");
        let text = serde_json::to_string(&[panel, m3u]).unwrap();
        assert!(!text.contains("secret"));
    }

    #[test]
    fn favorites_and_their_saved_items_come_and_go_together_by_playlist() {
        let mut state = Persisted::default();
        state.switch_playlist_data("one");
        let film = SavedItem::from_item(&catalog_item("vod-1", ItemKind::Movie, "http://p.test/1.mp4"));
        assert!(state.toggle_favorite(film.clone()));
        assert_eq!(state.favorite_items(ItemKind::Movie), vec![film.clone()]);
        assert!(state.favorite_items(ItemKind::Live).is_empty());

        state.switch_playlist_data("two");
        assert!(state.favorite_items(ItemKind::Movie).is_empty());
        state.switch_playlist_data("one");
        assert_eq!(state.favorite_items(ItemKind::Movie).len(), 1);

        assert!(!state.toggle_favorite(film));
        assert!(state.saved_items.is_empty(), "nothing needs it any more");
    }

    #[test]
    fn recent_lists_latest_first_and_folds_episodes_into_their_series() {
        let mut state = Persisted::default();
        let film = SavedItem::from_item(&catalog_item("vod-1", ItemKind::Movie, "http://p.test/1.mp4"));
        let show = SavedItem::from_item(&catalog_item("series-2", ItemKind::Series, ""));
        for (id, parent, kind) in [("vod-1", "", WatchKind::Movie), ("series-2|S01E01", "series-2", WatchKind::Episode), ("series-2|S01E02", "series-2", WatchKind::Episode)] {
            state.upsert_watch(watch(id, kind, "t", parent));
        }
        state.saved_items = vec![film, show];
        assert_eq!(state.recent_items(ItemKind::Series).len(), 1);
        assert_eq!(state.recent_items(ItemKind::Movie).len(), 1);
        state.move_to_recent("vod-1");
        assert_eq!(state.watch_history.last().unwrap().id, "vod-1");
    }

    #[test]
    fn each_playlist_keeps_its_own_category_order_and_hidden_ones() {
        let mut state = Persisted::default();
        state.switch_playlist_data("one");
        sync_categories(&mut state.live_categories, ["News", "Sports"].map(String::from));
        state.move_category(ItemKind::Live, "Sports", CategoryMove::Top);
        state.set_category_hidden(ItemKind::Live, "News", true);

        // Another playlist has other categories, and syncing them must not touch the first's.
        state.switch_playlist_data("two");
        assert!(state.live_categories.is_empty());
        sync_categories(&mut state.live_categories, ["Kids"].map(String::from));

        state.switch_playlist_data("one");
        let names: Vec<&str> = state.live_categories.iter().map(|pref| pref.name.as_str()).collect();
        assert_eq!(names, vec!["Sports", "News"]);
        assert!(state.category_hidden(ItemKind::Live, "News"));

        state.switch_playlist_data("two");
        assert_eq!(state.live_categories[0].name, "Kids");
    }

    #[test]
    fn a_category_moves_within_its_section_and_stops_at_the_ends() {
        let mut state = Persisted::default();
        sync_categories(&mut state.live_categories, ["A", "B", "C"].map(String::from));
        let order = |state: &Persisted| state.live_categories.iter().map(|pref| pref.name.clone()).collect::<Vec<_>>().join("");
        state.move_category(ItemKind::Live, "B", CategoryMove::Up);
        assert_eq!(order(&state), "BAC");
        state.move_category(ItemKind::Live, "B", CategoryMove::Up);
        assert_eq!(order(&state), "BAC");
        state.move_category(ItemKind::Live, "A", CategoryMove::Down);
        assert_eq!(order(&state), "BCA");
        state.move_category(ItemKind::Live, "A", CategoryMove::Down);
        assert_eq!(order(&state), "BCA");
        state.move_category(ItemKind::Live, "A", CategoryMove::Top);
        assert_eq!(order(&state), "ABC");
        state.move_category(ItemKind::Movie, "C", CategoryMove::Top);
        assert_eq!(order(&state), "ABC", "another section's list is left alone");
    }

    #[test]
    fn hidden_categories_are_per_section() {
        let mut state = Persisted::default();
        state.set_category_hidden(ItemKind::Live, "Kids", true);
        assert!(state.category_hidden(ItemKind::Live, "Kids"));
        assert!(!state.category_hidden(ItemKind::Movie, "Kids"));
        state.set_category_hidden(ItemKind::Live, "Kids", false);
        assert!(!state.category_hidden(ItemKind::Live, "Kids"));
    }

    #[test]
    fn removing_a_playlist_keeps_the_active_one_and_never_empties_the_list() {
        // The list is demo, x, m.
        let mut state = with_playlists();
        state.active_playlist = 2;
        assert!(!state.remove_playlist("x"));
        assert_eq!(state.playlists[state.active_playlist].id, "m");

        assert!(!state.remove_playlist("missing"));

        assert!(state.remove_playlist("m"));
        assert_eq!(state.playlists[state.active_playlist].id, "demo");

        assert!(state.remove_playlist("demo"));
        assert_eq!(state.playlists, vec![demo_playlist()]);
        assert!(state.only_demo());
        assert_eq!(state.active_playlist, 0);
    }

    fn watch(id: &str, kind: WatchKind, title: &str, parent: &str) -> WatchEntry {
        WatchEntry {
            id: id.into(),
            title: title.into(),
            kind,
            parent_id: parent.into(),
            poster: None,
            completed: true,
            position_secs: 0.0,
            duration_secs: 0.0,
            updated_at: 0,
        }
    }

    #[test]
    fn watch_history_keeps_the_newest_titles() {
        let mut state = Persisted::default();
        // From before entries were stamped, then stamped ones, the newest first.
        state.watch_history.push(watch("unstamped", WatchKind::Movie, "Old", ""));
        for (id, at) in [("late", 30), ("early", 10), ("middle", 20)] {
            state.watch_history.push(WatchEntry { updated_at: at, ..watch(id, WatchKind::Movie, id, "") });
        }
        state.saved_items = ["unstamped", "early", "late"]
            .iter()
            .map(|id| SavedItem { id: id.to_string(), title: id.to_string(), group: String::new(), kind: ItemKind::Movie, poster: None, media: String::new() })
            .collect();
        state.trim_watch_history(2);
        let ids: Vec<&str> = state.watch_history.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, ["late", "middle"]);
        let saved: Vec<&str> = state.saved_items.iter().map(|saved| saved.id.as_str()).collect();
        assert_eq!(saved, ["late"]);

        // A new title is always kept.
        for n in 0..MAX_WATCH_HISTORY {
            state.upsert_watch(watch(&format!("film-{n}"), WatchKind::Movie, "Film", ""));
        }
        assert_eq!(state.watch_history.len(), MAX_WATCH_HISTORY);
        assert!(state.watch_history.iter().any(|entry| entry.id == format!("film-{}", MAX_WATCH_HISTORY - 1)));
        assert!(!state.watch_history.iter().any(|entry| entry.id == "late"));
    }

    #[test]
    fn locks_belong_to_their_playlist_and_survive_a_cache_clear() {
        let mut state = with_playlists();
        state.switch_playlist_data("x");
        state.locked_items.push("live-1".into());
        state.locked_categories.push("Live:News".into());
        state.favorite_ids.push("live-1".into());
        state.switch_playlist_data("m");
        assert!(state.locked_items.is_empty() && state.locked_categories.is_empty());
        state.clear_other_playlist_history();
        state.switch_playlist_data("x");
        assert_eq!(state.locked_items, ["live-1"]);
        assert_eq!(state.locked_categories, ["Live:News"]);
        assert!(state.favorite_ids.is_empty());
    }

    #[test]
    fn recent_ids_are_latest_first_with_episodes_as_their_series() {
        let mut state = with_playlists();
        state.watch_history.push(watch("live-1", WatchKind::Channel, "News", ""));
        state.watch_history.push(watch("series-1|s1e1", WatchKind::Episode, "Show", "series-1"));
        state.watch_history.push(watch("vod-1", WatchKind::Movie, "Film", ""));
        state.watch_history.push(watch("series-1|s1e2", WatchKind::Episode, "Show", "series-1"));
        assert_eq!(state.recent_ids(), ["series-1", "vod-1", "live-1"]);
    }

    #[test]
    fn favorites_and_history_do_not_cross_playlists() {
        let mut state = with_playlists();
        state.switch_playlist_data("x");
        state.favorite_ids.push("live-1".into());
        state.watch_history.push(watch("vod-9", WatchKind::Movie, "Film", ""));
        state.switch_playlist_data("m");
        assert!(state.favorite_ids.is_empty());
        assert!(state.watch_history.is_empty());
        state.favorite_ids.push("live-1".into());
        state.switch_playlist_data("x");
        assert_eq!(state.watch_history.len(), 1);
        state.forget_playlist_data("m");
        state.switch_playlist_data("m");
        assert!(state.favorite_ids.is_empty());
        state.forget_playlist_data("m");
        state.switch_playlist_data("x");
        assert_eq!(state.favorite_ids, ["live-1"]);
    }

    #[test]
    fn a_shared_list_from_an_older_file_is_divided_by_id() {
        let mut state = with_playlists();
        state.active_playlist = 2;
        state.favorite_ids = vec!["demo-movie-1".into(), "live-7".into(), "m3u-3".into()];
        state.watch_history = vec![
            watch("m3u-4", WatchKind::Channel, "News", ""),
            watch("vod-1", WatchKind::Movie, "Film", ""),
        ];
        state.migrate_unscoped();
        assert_eq!(state.data_owner.as_deref(), Some("m"));
        assert_eq!(state.favorite_ids, ["m3u-3"]);
        assert_eq!(state.watch_history[0].id, "m3u-4");
        assert_eq!(state.playlist_data["demo"].favorite_ids, ["demo-movie-1"]);
        assert_eq!(state.playlist_data["x"].favorite_ids, ["live-7"]);
        assert_eq!(state.playlist_data["x"].watch_history[0].id, "vod-1");
    }

    #[test]
    fn old_row_number_ids_are_matched_by_title() {
        let text = "#EXTM3U\n#EXTINF:-1,News\nhttp://x.invalid/n\n#EXTINF:-1 group-title=\"Movies\",Film\nhttp://x.invalid/f\n#EXTINF:-1 group-title=\"Series\",Show\nhttp://x.invalid/s\n";
        let catalog = crate::playlist::catalog_from_m3u(text).unwrap();
        let mut history = vec![
            watch("m3u-40", WatchKind::Channel, "News", ""),
            watch("m3u-41", WatchKind::Movie, "Film", ""),
            watch("m3u-42|S01E02", WatchKind::Episode, "Show - S01E02", "m3u-42"),
            watch("m3u-43", WatchKind::Channel, "Gone", ""),
        ];
        rekey_legacy_m3u(&mut history, &catalog);
        assert_eq!(history[0].id, catalog[0].id);
        assert_eq!(history[1].id, catalog[1].id);
        assert_eq!(history[2].id, format!("{}|S01E02", catalog[2].id));
        assert_eq!(history[2].parent_id, catalog[2].id);
        assert_eq!(history[3].id, "m3u-43");
        let settled = history.clone();
        rekey_legacy_m3u(&mut history, &catalog);
        assert_eq!(history, settled);
    }

    #[test]
    fn sync_keeps_order_and_adds_new() {
        let mut prefs = vec![
            CategoryPref {
                name: "News".into(),
                hidden: true,
            },
            CategoryPref {
                name: "Kids".into(),
                hidden: false,
            },
            CategoryPref {
                name: "Sports".into(),
                hidden: false,
            },
        ];
        sync_categories(&mut prefs, ["News".into(), "Films".into(), "Sports".into()]);
        assert_eq!(prefs.len(), 3);
        assert_eq!(prefs[0].name, "News");
        assert!(prefs[0].hidden);
        assert_eq!(prefs[1].name, "Sports");
        assert_eq!(prefs[2].name, "Films");
        assert!(!prefs[2].hidden);
    }

    #[test]
    fn category_order_is_stable_inside_each_group() {
        let prefs = vec![
            CategoryPref {
                name: "Sports".into(),
                hidden: false,
            },
            CategoryPref {
                name: "News".into(),
                hidden: false,
            },
        ];
        let mut rows = vec![
            ("News", "B"),
            ("Sports", "A"),
            ("News", "A"),
            ("Sports", "B"),
        ];
        sort_by_category_order(&mut rows, &prefs, |row| row.0);
        assert_eq!(
            rows,
            [
                ("Sports", "A"),
                ("Sports", "B"),
                ("News", "B"),
                ("News", "A"),
            ]
        );
    }

    #[test]
    fn playback_outcome_follows_the_ten_percent_rules() {
        assert_eq!(playback_outcome(5.0, 100.0, false), None, "barely started");
        assert_eq!(playback_outcome(50.0, 100.0, false), Some(false), "resumable");
        assert_eq!(playback_outcome(95.0, 100.0, false), Some(true), "almost done counts as done");
        assert_eq!(playback_outcome(15.0, 20.0, false), None, "a short clip must finish");
        assert_eq!(playback_outcome(20.0, 20.0, true), Some(true));
        assert_eq!(playback_outcome(10.0, 0.0, false), None, "no duration, like a live stream");
    }

    fn report(id: &str, parent: &str, kind: WatchKind, position: f64, ended: bool) -> PlaybackReport {
        PlaybackReport {
            watch_id: id.into(),
            title: id.into(),
            kind,
            parent_id: parent.into(),
            poster: None,
            position,
            duration: 100.0,
            ended,
        }
    }

    #[test]
    fn continuing_lists_part_watched_movies_and_their_series_for_episodes() {
        let mut state = Persisted::default();
        state.record_playback(report("m", "", WatchKind::Movie, 50.0, false));
        state.record_playback(report("done", "", WatchKind::Movie, 95.0, false));
        state.record_playback(report("s|S01E02", "s", WatchKind::Episode, 40.0, false));
        let continuing = state.continuing();
        assert!(continuing.contains("m"));
        assert!(continuing.contains("s"), "an episode marks its series");
        assert!(!continuing.contains("done"), "less than a tenth left is finished");
        assert!(!continuing.contains("s|S01E02"));
    }

    #[test]
    fn a_viewing_becomes_resumable_then_finished() {
        let mut state = Persisted::default();
        assert_eq!(state.record_playback(report("m", "", WatchKind::Movie, 5.0, false)), None);
        assert!(state.watch_history.is_empty());
        assert_eq!(state.record_playback(report("m", "", WatchKind::Movie, 50.0, false)), Some(false));
        assert_eq!(state.resumable("m").unwrap().position_secs, 50.0);
        assert_eq!(state.record_playback(report("m", "", WatchKind::Movie, 100.0, true)), Some(true));
        assert!(state.resumable("m").is_none());
        assert!(state.is_completed("m"));
        assert_eq!(state.watch_history.len(), 1, "one entry per title");
    }

    #[test]
    fn a_series_finishes_with_its_last_episode() {
        let mut state = Persisted::default();
        state.record_playback(report("s|S01E01", "s", WatchKind::Episode, 100.0, true));
        assert!(!state.series_complete("s", None), "unknown length");
        assert!(!state.series_complete("s", Some(2)));
        assert!(!state.complete_series_if_done("s", 2, "S".into(), None));
        state.record_playback(report("s|S01E02", "s", WatchKind::Episode, 100.0, true));
        assert!(state.series_complete("s", Some(2)));
        assert!(state.complete_series_if_done("s", 2, "S".into(), None));
        assert!(!state.complete_series_if_done("s", 2, "S".into(), None), "only once");
        assert!(state.is_completed("s"));
        assert!(state.episode_watched("s", "S09E09"), "a finished series covers every episode");
    }

    #[test]
    fn watched_marks_can_be_toggled() {
        let mut state = Persisted::default();
        state.toggle_movie_watched("m", "Film", None);
        assert!(state.watched_ids(&HashMap::new()).contains("m"));
        state.toggle_movie_watched("m", "Film", None);
        assert!(state.watch_history.is_empty());

        let episodes = [("S01E01".to_string(), "One".to_string(), None)];
        state.toggle_series_watched("s", "Show", Some("p".into()), Some(1), &episodes);
        assert!(state.episode_watched("s", "S01E01"));
        assert_eq!(state.watch_history[1].title, "Show - S01E01 One");
        assert_eq!(state.watch_history[1].poster.as_deref(), Some("p"));
        state.toggle_series_watched("s", "Show", None, Some(1), &episodes);
        assert!(state.watch_history.is_empty(), "the series and its episodes both go");
    }

    #[test]
    fn channel_time_adds_up_and_is_never_resumable() {
        let mut state = Persisted::default();
        state.add_channel_time("c", "News", None, 10.0);
        state.add_channel_time("c", "News", None, 5.0);
        assert_eq!(state.watch_history[0].position_secs, 15.0);
        assert!(state.resumable("c").is_none());
    }

    #[test]
    fn a_favourite_moves_among_its_own_list_only() {
        let mut state = Persisted { favorite_ids: ["m1", "live1", "m2", "m3", "live2"].map(String::from).to_vec(), ..Persisted::default() };
        let movies: Vec<String> = ["m1", "m2", "m3"].map(String::from).to_vec();
        assert!(state.move_favorite(&movies, "m3", CategoryMove::Top));
        assert_eq!(state.favorite_ids, ["m3", "live1", "m1", "m2", "live2"]);
        let movies: Vec<String> = ["m3", "m1", "m2"].map(String::from).to_vec();
        assert!(state.move_favorite(&movies, "m3", CategoryMove::Down));
        assert_eq!(state.favorite_ids, ["m1", "live1", "m3", "m2", "live2"]);
        let first: Vec<String> = ["m1", "m3", "m2"].map(String::from).to_vec();
        assert!(!state.move_favorite(&first, "m1", CategoryMove::Up), "already first");
        assert!(!state.move_favorite(&first, "gone", CategoryMove::Top));
    }

    #[test]
    fn clearing_recently_viewed_keeps_favourites_and_other_sections() {
        let mut state = Persisted::default();
        state.record_playback(report("m", "", WatchKind::Movie, 50.0, false));
        state.add_channel_time("c", "News", None, 10.0);
        state.favorite_ids.push("m".into());
        state.clear_recent(ItemKind::Movie);
        assert!(state.resumable("m").is_none());
        assert_eq!(state.watch_history.len(), 1, "the channel stays");
        assert_eq!(state.favorite_ids, ["m"]);
    }

    #[test]
    fn dismissing_only_touches_the_resume_lists() {
        let mut state = Persisted::default();
        state.record_playback(report("m", "", WatchKind::Movie, 50.0, false));
        state.record_playback(report("s|S01E01", "s", WatchKind::Episode, 50.0, false));
        state.record_playback(report("s|S01E02", "s", WatchKind::Episode, 50.0, false));
        state.record_playback(report("done", "", WatchKind::Movie, 100.0, true));
        assert!(state.dismiss_resume("s", ItemKind::Series, Some("S01E01")));
        assert!(state.resumable("s|S01E02").is_some());
        assert!(state.dismiss_resume("s", ItemKind::Series, None));
        assert!(state.resumable("s|S01E02").is_none());
        assert!(state.dismiss_resume("m", ItemKind::Movie, None));
        assert!(!state.dismiss_resume("done", ItemKind::Movie, None), "finished titles stay");
        assert!(state.is_completed("done"));
    }

    #[test]
    fn dates_follow_the_chosen_format() {
        assert_eq!(DateFormat::Long.format(2026, 11, 5), "November 5, 2026");
        assert_eq!(DateFormat::Short.format(2026, 11, 5), "Nov 05, 2026");
        assert_eq!(DateFormat::YearMonthDay.format(2026, 11, 5), "2026/11/05");
        assert_eq!(DateFormat::MonthDayYear.format(2026, 11, 5), "11/05/2026");
        assert_eq!(DateFormat::Short.show("2030-01-01"), "Jan 01, 2030");
        assert_eq!(DateFormat::Short.show("Unlimited"), "Unlimited");
        assert_eq!(DateFormat::Long.show("2030-02-31"), "2030-02-31");
        let old: Persisted = serde_json::from_str("{}").unwrap();
        assert_eq!(old.date_format, DateFormat::Long);
    }
}

#[cfg(test)]
mod title_audio_tests {
    use super::*;

    #[test]
    fn a_title_offers_what_the_player_found_in_it() {
        let mut saved = Persisted::default();
        assert_eq!(saved.audio_choice("vod-1"), "en");
        assert!(!saved.saw_audio("vod-1", &["eng".into()]), "one language is not kept");
        assert!(saved.title_audio.is_empty());
        assert!(saved.saw_audio("series-7", &["ukr".into(), "eng".into(), "und".into()]));
        assert!(!saved.saw_audio("series-7", &["en".into(), "uk".into()]), "nothing new");
        assert_eq!(saved.audio_options("series-7"), ["en", "uk"]);
        assert!(saved.audio_options("vod-1").is_empty());
        saved.choose_audio("series-7", "Українська");
        assert_eq!(saved.audio_choice("series-7"), "uk");
        saved.choose_audio("series-7", "en");
        assert_eq!(saved.title_audio["series-7"].chosen, None);
        // Older versions never see the field while it is empty.
        let empty = serde_json::to_value(Persisted::default()).unwrap();
        assert!(empty.get("title_audio").is_none());
    }

    #[test]
    fn the_oldest_titles_go_first() {
        let mut saved = Persisted::default();
        for n in 0..MAX_TITLE_AUDIO + 5 {
            saved.title_audio.insert(format!("t{n}"), TitleAudio { seen: vec!["en".into(), "fr".into()], chosen: None, at: n as u64 });
        }
        saved.choose_audio("t3", "fr");
        assert_eq!(saved.title_audio.len(), MAX_TITLE_AUDIO);
        assert!(saved.title_audio.contains_key("t3"));
        assert!(!saved.title_audio.contains_key("t0"));
    }
}

#[cfg(test)]
mod season_watched_tests {
    use super::*;

    fn episodes() -> Vec<(String, String, Option<String>)> {
        ["S01E01", "S01E02", "S02E01", "S02E02"].iter().map(|code| (code.to_string(), String::new(), None)).collect()
    }

    #[test]
    fn marking_a_season_leaves_the_others() {
        let mut state = Persisted::default();
        let all = episodes();
        state.toggle_season_watched("s", "Show", None, &["S02E01", "S02E02"], &all);
        assert!(state.season_watched("s", &["S02E01", "S02E02"]));
        assert!(!state.episode_watched("s", "S01E01"));
        assert!(!state.series_complete("s", Some(4)));
        state.toggle_season_watched("s", "Show", None, &["S01E01", "S01E02"], &all);
        assert!(state.is_completed("s"), "the last season marks the series");
        state.toggle_season_watched("s", "Show", None, &["S01E01", "S01E02"], &all);
        assert!(!state.is_completed("s"));
        assert!(!state.episode_watched("s", "S01E02"));
        assert!(state.season_watched("s", &["S02E01", "S02E02"]), "season two keeps its marks");
    }

    #[test]
    fn unmarking_a_season_of_a_series_watched_whole_keeps_the_rest() {
        let mut state = Persisted::default();
        let all = episodes();
        state.toggle_series_watched("s", "Show", None, Some(4), &[]);
        state.toggle_season_watched("s", "Show", None, &["S01E01", "S01E02"], &all);
        assert!(!state.is_completed("s"));
        assert!(!state.episode_watched("s", "S01E01"));
        assert!(state.episode_watched("s", "S02E02"));
        assert!(!state.season_watched("s", &[]));
    }
}
