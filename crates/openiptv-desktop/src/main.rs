// A release build is a windowed program, so neither it nor its background Sync Hub opens a console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod backups;
mod catalog_view;
mod detail_buttons;
#[cfg(feature = "dev-mcp")]
mod dev_mcp;
mod guide;
mod hub_background;
mod nav;
mod persist;
mod playback;
mod player;
mod settings;
mod stream_proxy;
mod sync_host;
mod theme;
mod tr;
mod tv_guide;

use eframe::egui::{self, Color32, Sense, ViewportCommand};
use tr::{tf, tr, AddSizedFit, RichText};
use openiptv_core::{
    catchup_url, demo_catalog, load_m3u, set_live_extension, CatalogItem, ItemKind, LoadedPlaylist,
    PlaylistForm, PlaylistKind, Programme, SavedPlaylist, Section, XtreamAccount,
};
use openiptv_core::settings::{DateFormat, SyncRole};
use openiptv_core::sync::profiles as core_profiles;
use openiptv_core::sync::streams::{self as core_streams, Begin, StreamAsk, StreamHolder, StreamSlot};
use openiptv_core::sync::HubNews;
use openiptv_core::{parental, series, sync as core_sync, tmdb};
use uuid::Uuid;

use crate::catalog_view::{IndexedCategory, TitleSort, ViewMode};
use crate::detail_buttons::Icon;
use crate::persist::{
    prefs_for, prefs_for_mut, sync_categories, Persisted, PlaybackReport, WatchEntry, WatchKind,
};
use crate::player::{EmbeddedPlayer, PlayerLayout};
use crate::settings::{Modal, ModalAction, ModalDraft, SettingsPick, SyncAction};
use crate::sync_host::{SyncEvent, SyncHost};
use crate::theme::{HOME_CARD, PANEL, SURFACE_RAISED, TEAL, TEXT, TEXT_MUTED};

/// At least this long, so a quick load does not flash the logo past.
const SPLASH_MINIMUM: std::time::Duration = std::time::Duration::from_millis(1200);
/// A panel that never answers should not keep the viewer from changing playlist.
const SPLASH_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);
const SPLASH_FADE_SECONDS: f32 = 0.3;
/// How often the open profile goes to the Sync Hub and comes back merged, as on the TV (#96).
const PROFILE_SYNC_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
const GUIDE_TIME_WIDTH: f32 = 150.0;
/// What a viewer is told when the Sync Hub's admin closed their connection (#115).
const CLOSED_TITLE: &str = "Connection closed";
const CLOSED_TEXT: &str = "The Sync Hub's admin closed your connection to this playlist.";
/// A category's first channel waits this long, so going through categories opens no streams.
const LIVE_PREVIEW_WAIT: std::time::Duration = std::time::Duration::from_millis(2500);
const UPDATE_FAILED: &str = "Could not update the playlist. Keeping the current list.";

fn main() -> eframe::Result<()> {
    // The Sync Hub alone, with no window, kept running after the app closes (#77).
    if std::env::args().any(|arg| arg == hub_background::FLAG) {
        hub_background::run();
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    player::init_linux();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([960.0, 600.0])
        .with_position([10.0, 10.0])
        .with_title("OpenIPTV Player");
    if let Some(icon) = assets::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "OpenIPTV Player",
        options,
        Box::new(|cc| {
            #[cfg(target_os = "linux")]
            player::isolate_x_errors(cc);
            Ok(Box::new(OpenIptvApp::new(cc)))
        }),
    )
}

#[derive(Clone, PartialEq, Eq)]
struct ViewKey {
    generation: u64,
    section: Section,
    query: String,
    sort: persist::ChannelSort,
    prefs_stamp: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct HomeSearchKey {
    generation: u64,
    query: String,
    stamps: [u64; 3],
}

/// What Home's search can open: section, icon and label, and how the section lists its titles.
const SEARCH_SECTIONS: [(ItemKind, Section, &str, ViewMode); 3] = [
    (ItemKind::Live, Section::Live, "LiveTV", ViewMode::List),
    (ItemKind::Movie, Section::Movies, "Movies", ViewMode::Grid),
    (ItemKind::Series, Section::Series, "Series", ViewMode::Grid),
];

#[derive(Default)]
struct BrowseView {
    key: Option<ViewKey>,
    indices: Vec<usize>,
    /// `indices` with each title once, for lists that are not of one category.
    distinct: Vec<usize>,
    categories: Vec<IndexedCategory>,
}


struct OpenIptvApp {
    section: Section,
    persist: Persisted,
    catalog: Vec<CatalogItem>,
    query: String,
    /// Find a Movie or Find a Series: narrows the category on screen. Set from Home's search too.
    find: String,
    /// The control that takes keyboard focus once it is next drawn.
    focus_next: Option<FocusTarget>,
    /// The screen drawn last frame, to see when it changes.
    shown_section: Section,
    /// Where closing Settings or Playlists returns to, and the button that opened it.
    return_to: Option<(Section, FocusTarget)>,
    /// Asking whether to clear Recently Viewed.
    clearing_recent: bool,
    status: String,
    now_playing: Option<String>,
    view_mode: ViewMode,
    category_filter: Option<String>,
    /// A section was just opened, so choose its category once its list is known.
    pick_category: bool,
    category_search: String,
    /// What Home's search found, and for which text and list.
    home_found: Option<(HomeSearchKey, Vec<openiptv_core::browse::SectionMatches>)>,
    /// A key moved focus in Home's search list: a row, or -1 for the field. egui moves focus at
    /// the end of the frame a key arrives in, so this takes effect in the next one.
    home_search_focus: Option<isize>,
    player: EmbeddedPlayer,
    modal: Modal,
    draft: ModalDraft,
    original_draft: ModalDraft,
    detail: Option<CatalogItem>,
    change_playlist: bool,
    loading_playlist: bool,
    load_token: u64,
    load_rx: Option<std::sync::mpsc::Receiver<(u64, LoadOutcome)>>,
    /// A panel's movies and series, fetched a category at a time (#30). None for other playlists.
    lazy: Option<LazyPanel>,
    /// The locks whose titles were left out of `catalog`, for a profile that hides them (#28).
    hidden_by: Option<(Vec<String>, Vec<String>)>,
    /// The open profile and whether it hides locked content, to notice either changing.
    profile_hiding: Option<(String, bool)>,
    /// A backup being made or restored, away from the screen's thread (#29).
    backup_rx: Option<std::sync::mpsc::Receiver<BackupDone>>,
    backup_found: Vec<backups::FoundBackup>,
    backup_status: Option<(bool, String, bool)>,
    /// A short note over Settings, such as Update Now starting, and when it began.
    settings_toast: Option<(String, std::time::Instant)>,
    favorites: std::collections::HashSet<String>,
    catalog_generation: u64,
    loaded_playlist_id: Option<String>,
    view: BrowseView,
    /// When to preview the first channel of the category the viewer is on.
    live_preview_due: Option<std::time::Instant>,
    /// The category that was last counted from.
    live_preview_category: Option<String>,
    tmdb: tmdb::TmdbBus,
    cast: Vec<tmdb::CastCredit>,
    overviews: std::collections::HashMap<String, String>,
    series_guide: series::SeriesGuide,
    movie_guide: series::MovieGuide,
    /// Scroll the episode row to the picked episode once, when the series page opens.
    reveal_episode: bool,
    /// The episode the series page last started, and whether from its tile rather than Play,
    /// so that coming back focuses that again, or the next episode once it was finished (#52).
    episode_started: Option<(bool, String)>,
    /// Focus to give back on the series page: the picked episode's tile, or Play.
    episode_focus_back: Option<bool>,
    /// The pass the details page was last drawn in, which tells when it opens again.
    detail_drawn: u64,
    /// The category Movies or Series last showed, so a new one starts at the top.
    vod_list_key: Option<(Section, Option<String>)>,
    playing: Option<PlayingNow>,
    resume_prompt: Option<ResumePrompt>,
    /// The episode tile pointed at on a series page, whose plot shows in place of the series' (#43).
    episode_highlight: Option<usize>,
    link_ok: Option<bool>,
    episode_totals: std::collections::HashMap<String, usize>,
    pending_episode: Option<(String, String)>,
    posters_stale: bool,
    live_session: Option<LiveSession>,
    reveal_live: bool,
    live_list_key: String,
    startup_notice: Option<String>,
    guide: guide::Guide,
    /// Seconds east of UTC on the Xtream panel, for catch-up URLs.
    server_offset: i64,
    /// Channel picked in the TV Archive list.
    archive_channel: Option<String>,
    locks: parental::Locks,
    /// One correct PIN opens everything until the app closes.
    pin_unlocked: bool,
    pin_attempts: parental::Attempts,
    pin_after: Option<AfterPin>,
    sync: SyncHost,
    /// To wake the frame loop after a save.
    repaint: egui::Context,
    /// Settings from the Sync Hub, waiting until nothing is playing.
    sync_waiting: Option<core_sync::client::Offer>,
    /// A new list on the hub, waiting until nothing is playing to ask about it.
    sync_prompt: Option<core_sync::client::Offer>,
    /// The profile list's state, while the Sync Hub has profiles and none is chosen.
    profile_pick: ProfilePick,
    /// When the open profile last went to the hub, and the favourites it carried, so a change
    /// reaches the profile's other devices soon and theirs come back (#96).
    profile_sent: (std::time::Instant, Vec<String>),
    /// The order's choices are showing beside Movies' and Series' list.
    choosing_order: bool,
    /// Movies' and Series' Genre choice, None for every genre (#78).
    genre: Option<String>,
    /// The genres are showing under Movies' and Series' toolbar.
    choosing_genre: bool,
    /// Movies' genres from TMDB, looked up in the background (#78).
    movie_genres: openiptv_core::genres::MovieGenres,
    /// The titles last given to `movie_genres`, so they are asked for once.
    genres_wanted: String,
    /// The channel whose whole name and guide are open, by id.
    /// The TV guide grid, while it is open over Live TV.
    tv_guide: Option<tv_guide::TvGuide>,
    /// Keys the input hook took for the guide this frame.
    guide_keys: Vec<egui::Key>,
    /// The channel watched before this one in full window, for Backspace or 0.
    last_channel: Option<String>,
    /// An episode that ended, when it did, and the next one's name: it plays after a countdown.
    up_next: Option<(String, Option<std::time::Instant>, String)>,
    /// The episode Up next was offered for, so it is offered once, and whether it was cancelled.
    up_next_offered: Option<String>,
    up_next_declined: bool,
    /// Digits typed for a channel number, and when the last one came.
    channel_digits: String,
    channel_digits_at: Option<std::time::Instant>,
    /// This device's hold on one of the account's connections, through the Sync Hub.
    streams: StreamSlot,
    /// Streams the open playlist's account may play at once. 0 when unknown.
    connections: u32,
    /// Every connection is held: who holds them, until the viewer closes the window.
    connections_full: Option<FullPrompt>,
    /// A preview the app starts by itself does not open a window.
    quiet_ask: bool,
    /// Said in the preview when a preview the app started found the account full.
    full_note: Option<String>,
    /// A message in a window with OK: the connection taken by another of this user's devices,
    /// or another playlist opened at launch because this one was in use (#40).
    stream_notice: Option<(String, String)>,
    /// Who uses each playlist on other devices, by index, for the Playlists page (#40).
    /// Who uses each playlist on other devices, and whether that leaves no connection for this
    /// device's user (#64).
    playlist_users: PlaylistUsers,
    playlist_users_rx: Option<std::sync::mpsc::Receiver<PlaylistUsers>>,
    playlist_users_at: Option<std::time::Instant>,
    /// Playlists focuses and scrolls to the playlist in use once it has loaded: as the page
    /// opens, and after another is chosen (#49). The pass Playlists was last drawn in tells
    /// when it opens.
    playlist_focus_pending: bool,
    playlists_drawn: u64,
    /// A release newer than this build, as its version and page, once one is found (#53).
    app_update: Option<(String, String)>,
    app_update_rx: Option<std::sync::mpsc::Receiver<Option<(String, String)>>>,
    app_update_at: Option<std::time::Instant>,
    /// The launch's check that the open playlist has a connection free, once.
    launch_checked: bool,
    launch_rx: Option<std::sync::mpsc::Receiver<core_streams::LaunchChoice>>,
    /// Set while the first playlist loads, from when the app started.
    splash_since: Option<std::time::Instant>,
    /// Home asked this launch whether to add a playlist (#75).
    first_playlist_asked: bool,
    refresh_clock: persist::RefreshClock,
    /// The load under way is a scheduled update: what is on screen stays until it succeeds.
    quiet_load: bool,
    /// Why the playlist did not load, for Home.
    load_failed: Option<String>,
    /// A scheduled update failed, and the list on screen is the older one.
    update_failed: bool,
    #[cfg(feature = "dev-mcp")]
    dev: dev_mcp::DevBridge,
}

/// A control that keeps the highlight as the viewer moves between screens, so the top bar and
/// Home always show where they are, and a key carries on from there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusTarget {
    /// A section's button in the top bar.
    Pill(Section),
    /// The gear in the top bar.
    Settings,
    /// The playlist button in the top bar.
    Playlists,
    /// A section's tile or bar on Home.
    Tile(Section),
    /// The active category in Live TV's, Movies', or Series' list of categories.
    Category,
}

/// What to carry on with once the PIN prompt succeeds.
enum AfterPin {
    Nothing,
    Play(CatalogItem),
    Open(CatalogItem),
    Archive(CatalogItem, Programme),
    Modal(Modal),
    ToggleLock(String),
    AddPlaylist,
    EditPlaylist(usize),
    DeletePlaylist(usize),
}

/// Every connection on the account is held, by these.
struct FullPrompt {
    max: u32,
    holders: Vec<StreamHolder>,
}

#[derive(Clone)]
struct PlayingNow {
    watch_id: String,
    title: String,
    kind: WatchKind,
    parent_id: String,
    poster: Option<String>,
    position: f64,
    duration: f64,
    ended: bool,
    url: String,
    user_agent: Option<String>,
    referrer: Option<String>,
}

struct ResumePrompt {
    start_at: f64,
    playing: PlayingNow,
}

struct LiveSession {
    id: String,
    title: String,
    poster: Option<String>,
    started: std::time::Instant,
    /// The viewer picked this, rather than the app previewing it unasked. Only a pick is history.
    chosen: bool,
}

impl OpenIptvApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        tr::init(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let (persist, startup_notice) = persist::load();
        let tmdb = tmdb::TmdbBus::new(tmdb::effective_key(&persist.tmdb_api_key), persist::tmdb_cache_path());
        let movie_genres = openiptv_core::genres::MovieGenres::new(tmdb::effective_key(&persist.tmdb_api_key), persist::genre_cache_path());
        let favorites = persist.favorite_ids.iter().cloned().collect();
        let mut app = Self {
            section: Section::Home,
            persist,
            catalog: demo_catalog(),
            query: String::new(),
            find: String::new(),
            focus_next: None,
            shown_section: Section::Home,
            return_to: None,
            clearing_recent: false,
            status: "OpenIPTV Player".into(),
            now_playing: None,
            view_mode: ViewMode::List,
            category_filter: None,
            pick_category: false,
            category_search: String::new(),
            home_found: None,
            home_search_focus: None,
            player: EmbeddedPlayer::default(),
            modal: Modal::None,
            draft: ModalDraft::default(),
            original_draft: ModalDraft::default(),
            detail: None,
            change_playlist: false,
            loading_playlist: false,
            load_token: 0,
            load_rx: None,
            favorites,
            catalog_generation: 0,
            lazy: None,
            hidden_by: None,
            profile_hiding: None,
            backup_rx: None,
            backup_found: Vec::new(),
            backup_status: None,
            settings_toast: None,
            loaded_playlist_id: None,
            view: BrowseView::default(),
            live_preview_due: None,
            live_preview_category: None,
            tmdb,
            cast: Vec::new(),
            overviews: std::collections::HashMap::new(),
            series_guide: series::SeriesGuide::default(),
            movie_guide: series::MovieGuide::default(),
            reveal_episode: false,
            episode_started: None,
            episode_focus_back: None,
            detail_drawn: 0,
            vod_list_key: None,
            playing: None,
            resume_prompt: None,
            episode_highlight: None,
            link_ok: None,
            episode_totals: std::collections::HashMap::new(),
            pending_episode: None,
            posters_stale: false,
            live_session: None,
            reveal_live: false,
            live_list_key: String::new(),
            startup_notice,
            guide: guide::Guide::default(),
            server_offset: 0,
            archive_channel: None,
            locks: parental::Locks::default(),
            pin_unlocked: false,
            pin_attempts: parental::Attempts::default(),
            pin_after: None,
            sync: SyncHost::default(),
            repaint: cc.egui_ctx.clone(),
            sync_waiting: None,
            sync_prompt: None,
            profile_pick: ProfilePick::default(),
            profile_sent: (std::time::Instant::now(), Vec::new()),
            choosing_order: false,
            genre: None,
            choosing_genre: false,
            movie_genres,
            genres_wanted: String::new(),
            tv_guide: None,
            guide_keys: Vec::new(),
            last_channel: None,
            up_next: None,
            up_next_offered: None,
            up_next_declined: false,
            channel_digits: String::new(),
            channel_digits_at: None,
            streams: StreamSlot::new(),
            connections: 0,
            connections_full: None,
            stream_notice: None,
            playlist_users: std::collections::HashMap::new(),
            playlist_users_rx: None,
            playlist_users_at: None,
            playlist_focus_pending: false,
            playlists_drawn: 0,
            app_update: None,
            app_update_rx: None,
            app_update_at: None,
            launch_checked: false,
            launch_rx: None,
            quiet_ask: false,
            full_note: None,
            splash_since: Some(std::time::Instant::now()),
            first_playlist_asked: false,
            refresh_clock: persist::RefreshClock::default(),
            quiet_load: false,
            load_failed: None,
            update_failed: false,
            #[cfg(feature = "dev-mcp")]
            dev: dev_mcp::DevBridge::start(cc.egui_ctx.clone()),
        };
        if app.persist.playlists.is_empty() {
            app.persist.playlists.push(persist::demo_playlist());
        }
        app.sync.start(&app.persist);
        if core_sync::forget_old_server(&mut app.persist) {
            app.save();
        }
        app.load_active();
        app
    }

    fn save(&mut self) {
        // A panel loaded a category at a time lists favourites and history from these at launch.
        if self.lazy.is_some() {
            self.persist.remember_listed(&self.catalog);
            self.persist.prune_saved_items();
        }
        persist::save(&self.persist);
        self.repaint.request_repaint();
    }

    /// Draws the splash screen. True while it is all there is to draw this frame.
    fn show_splash(&mut self, ctx: &egui::Context) -> bool {
        if let Some(since) = self.splash_since {
            let age = since.elapsed();
            if age >= SPLASH_MINIMUM && (!self.loading_playlist || age >= SPLASH_LIMIT) {
                self.splash_since = None;
            }
        }
        let holding = self.splash_since.is_some();
        let opacity = ctx.animate_bool_with_time(egui::Id::new("splash-fade"), holding, SPLASH_FADE_SECONDS);
        let name = self.active_playlist().map(|playlist| playlist.name.clone());
        if holding {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(PANEL))
                .show(ctx, |ui| paint_splash(ui, name.as_deref()));
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        } else if opacity > 0.0 {
            // Over the first real frame, which is drawn beneath this.
            egui::Area::new(egui::Id::new("splash-fading"))
                .fixed_pos(ctx.screen_rect().min)
                .order(egui::Order::Foreground)
                .interactable(false)
                .show(ctx, |ui| {
                    ui.multiply_opacity(opacity);
                    ui.painter().rect_filled(ctx.screen_rect(), 0.0, PANEL);
                    paint_splash(ui, name.as_deref());
                });
        }
        holding
    }

    fn poll_sync(&mut self, ctx: &egui::Context) {
        match self.sync.tick(&self.persist.sync) {
            Some(SyncEvent::Paired(link)) => {
                core_sync::paired(&mut self.persist, link);
                self.draft.sync_pin.clear();
                self.save();
            }
            Some(SyncEvent::Hosted(link)) => {
                core_sync::hosted(&mut self.persist, link);
                self.save();
            }
            Some(SyncEvent::Moved(host, port)) => {
                if core_sync::hub_moved(&mut self.persist, &host, port) {
                    self.save();
                }
            }
            Some(SyncEvent::Fetched(fetched)) => {
                core_sync::server_available(&mut self.persist);
                // Each check also carries the open profile's changes both ways.
                self.send_profile();
                match core_sync::understand_fetch(&mut self.persist, fetched) {
                    HubNews::NoChange => {}
                    HubNews::ListRemoved => {
                        self.sync_waiting = None;
                        self.sync_prompt = None;
                        self.save();
                    }
                    HubNews::Settings(offer) => self.sync_waiting = Some(offer),
                    HubNews::NewList(offer) => {
                        self.sync_waiting = None;
                        self.sync_prompt = Some(offer);
                        self.save();
                    }
                }
            }
            Some(SyncEvent::Unavailable(message)) => {
                if core_sync::server_unavailable(&mut self.persist) {
                    self.save();
                }
                self.status = message;
            }
            Some(SyncEvent::Removed(message)) => {
                if core_sync::revoked(&mut self.persist) {
                    self.save();
                }
                // Looks for hubs to pair with, and says why.
                self.sync.start(&self.persist);
                self.sync.say(message.clone());
                self.status = message;
            }
            None => {}
        }
        // The open profile goes to the hub when its favourites change, and every half minute
        // anyway, which also brings what its other devices changed (#96).
        if core_profiles::current(&self.persist).is_some()
            && (self.profile_sent.0.elapsed() >= PROFILE_SYNC_EVERY || self.profile_sent.1 != self.persist.favorite_ids)
        {
            self.profile_sent = (std::time::Instant::now(), self.persist.favorite_ids.clone());
            self.send_profile();
        }
        if core_profiles::current(&self.persist).is_some() {
            // A window left alone draws no frames, so it wakes for the next one.
            ctx.request_repaint_after(PROFILE_SYNC_EVERY.saturating_sub(self.profile_sent.0.elapsed()));
        }
        if let Some((id, doc)) = self.sync.profile_answer() {
            let received = core_profiles::received(&mut self.persist, &id, doc);
            if received.changed {
                self.favorites = self.persist.favorite_ids.iter().cloned().collect();
            }
            // What arrived is not a change to send back.
            self.profile_sent.1 = self.persist.favorite_ids.clone();
            // Back on the hub's category order, which comes with a fetch.
            if received.fetch {
                self.sync.refresh_now();
            }
            self.save();
        }
        // Not under a playing video, or under a form the viewer is filling in.
        let busy = self.player.is_playing() || !matches!(self.modal, Modal::None | Modal::Sync | Modal::Managed | Modal::About | Modal::TitleInfo);
        if !busy {
            if let Some(offer) = self.sync_waiting.take() {
                self.take_synced(|state| {
                    core_sync::apply_fetched(state, &offer);
                });
            }
            if let Some(name) = self.sync_prompt.as_ref().map(|offer| offer.source_name.clone()) {
                let mut draft = self.snapshot_draft();
                draft.playlist_name = name;
                self.original_draft = draft.clone();
                self.draft = draft;
                self.modal = Modal::NewList;
            }
        }
        if let Some(wait) = self.sync.next_frame(self.modal == Modal::Sync) {
            ctx.request_repaint_after(wait);
        }
    }

    /// Sends the open profile's changes to the hub, which answers with its merged copy.
    fn send_profile(&mut self) {
        // This app keeps whole catalogs, so it fills in how to list each title before it goes.
        self.persist.remember_listed(&self.catalog);
        let link = self.persist.sync.following().cloned();
        if let (Some(link), Some(outgoing)) = (link, core_profiles::outgoing(&mut self.persist)) {
            self.save();
            self.sync.send_profile(link, outgoing);
        }
    }

    /// Takes settings from the hub, and catches up with whatever they changed.
    fn take_synced(&mut self, apply: impl FnOnce(&mut Persisted)) {
        let playlist = self.active_playlist().cloned();
        let format = self.persist.live_stream_format;
        apply(&mut self.persist);
        self.tmdb.set_key(tmdb::effective_key(&self.persist.tmdb_api_key));
        self.movie_genres.set_key(tmdb::effective_key(&self.persist.tmdb_api_key));
        self.refresh_locks();
        if self.active_playlist() != playlist.as_ref() || self.persist.live_stream_format != format {
            self.load_active();
        }
        self.save();
    }

    fn run_sync_action(&mut self, action: SyncAction) {
        self.draft.sync_error.clear();
        match action {
            SyncAction::SetRole(role) => self.change_sync_role(role),
            SyncAction::OpenAdminPage(url) => crate::sync_host::open_in_browser(&url),
            SyncAction::HubSettings => {
                let mut draft = self.snapshot_draft();
                draft.hub = self.persist.sync.hub.clone();
                draft.hub_admin_port = self.persist.sync.hub.admin_port.to_string();
                draft.sync_port = self.persist.sync.port.to_string();
                self.original_draft = draft.clone();
                self.draft = draft;
                self.modal = Modal::HubSettings;
            }
            SyncAction::UseHubCategories => {
                let id = self.active_playlist().map(|playlist| playlist.id.clone()).unwrap_or_default();
                if core_sync::use_hub_categories(&mut self.persist, &id) {
                    self.save();
                    self.sync.refresh_now();
                }
                self.modal = Modal::None;
            }
            // A whole address, as behind a reverse proxy, needs no port (#99).
            SyncAction::Pair if core_sync::client::is_whole_address(&self.draft.sync_host) => {
                let port = self.persist.sync.port;
                self.sync.pair(self.draft.sync_host.trim().to_string(), port, self.draft.sync_pin.trim().to_string());
            }
            SyncAction::Pair => match self.draft.sync_port.trim().parse::<u16>() {
                Ok(port) if port > 0 => {
                    self.persist.sync.port = port;
                    self.sync.pair(self.draft.sync_host.trim().to_string(), port, self.draft.sync_pin.trim().to_string());
                }
                _ => self.draft.sync_error = "Enter a port from 1 to 65535.".into(),
            },
            SyncAction::Refresh => self.sync.refresh_now(),
            SyncAction::AcceptList => {
                self.modal = Modal::None;
                if let Some(offer) = self.sync_prompt.take() {
                    self.take_synced(|state| core_sync::accept_list(state, &offer));
                }
            }
            SyncAction::DeclineList => {
                self.modal = Modal::None;
                self.unpair_sync();
            }
            SyncAction::RemoveHub => self.remove_sync_hub(),
        }
    }

    /// Removes the Sync Hub for good, with the playlists it sent, even while it is offline (#98).
    /// It is told if it still answers.
    fn remove_sync_hub(&mut self) {
        let link = core_sync::remove_hub(&mut self.persist);
        self.sync_waiting = None;
        self.sync_prompt = None;
        self.sync.start(&self.persist);
        if let Some(link) = link {
            self.sync.leave(link);
        }
        self.favorites = self.persist.favorite_ids.iter().cloned().collect();
        self.save();
        // The open playlist may have been one of the hub's.
        self.load_active();
    }

    /// Sets the hub's link aside if this device was linked, keeping its settings (#77). The hub
    /// keeps this device, so Use Sync Hub takes the link back without pairing.
    fn change_sync_role(&mut self, role: SyncRole) {
        let was_hub = self.persist.sync.role == SyncRole::Hub;
        core_sync::set_role(&mut self.persist, role);
        self.sync_waiting = None;
        self.sync_prompt = None;
        self.sync.start(&self.persist);
        // The sign-in entry follows the hub: there while it runs in the background.
        let background = role == SyncRole::Hub && self.persist.sync.hub.background;
        if was_hub != (role == SyncRole::Hub) && (was_hub && self.persist.sync.hub.background || background) {
            self.sync.set_autostart(background);
        }
        self.save();
    }

    /// Saves the Sync Hub's options from their window and restarts it with them (#77). False, with
    /// the reason in the window, when they will not do.
    fn apply_hub_settings(&mut self) -> bool {
        let port = |text: &str| text.trim().parse::<u16>().ok().filter(|port| *port > 0);
        let (Some(admin), Some(devices)) = (port(&self.draft.hub_admin_port), port(&self.draft.sync_port)) else {
            self.draft.hub_problem = "Enter ports from 1 to 65535.".into();
            return false;
        };
        if admin == devices {
            self.draft.hub_problem = "The admin page and devices need different ports.".into();
            return false;
        }
        if let Some(problem) = self.draft.hub.updates.then(|| crate::sync_host::repository_problem(&self.draft.hub.update_repo)).flatten() {
            self.draft.hub_problem = problem;
            return false;
        }
        let mut hub = self.draft.hub.clone();
        hub.name = hub.name.trim().to_string();
        hub.update_repo = hub.update_repo.trim().to_string();
        hub.update_token = hub.update_token.trim().to_string();
        hub.public_url = hub.public_url.trim().to_string();
        if !hub.public_url.is_empty() && openiptv_core::sync::client::hub_address(&hub.public_url).is_err() {
            self.draft.hub_problem = "Enter the reverse proxy's address, such as hub.example.com, or leave it empty.".into();
            return false;
        }
        hub.admin_port = admin;
        let autostart = hub.background != self.persist.sync.hub.background;
        self.persist.sync.hub = hub.clone();
        self.persist.sync.port = devices;
        self.save();
        self.sync.restart_hub(&self.persist);
        if autostart {
            self.sync.set_autostart(hub.background);
        }
        self.draft.hub_problem.clear();
        true
    }

    /// Leaves the hub for good, as declining its new list does, and tells it.
    fn unpair_sync(&mut self) {
        let link = core_sync::unpair(&mut self.persist);
        self.sync_waiting = None;
        self.sync_prompt = None;
        self.sync.start(&self.persist);
        if let Some(link) = link {
            self.sync.leave(link);
        }
        self.save();
    }

    /// Shows why this device cannot change something that comes from the Sync Hub.
    fn show_managed(&mut self) {
        let server = self.persist.managed_by().unwrap_or("the Sync Hub").to_string();
        let mut draft = self.snapshot_draft();
        draft.playlist_name = tf!("This comes from {server}. Change it there, and it will update here.", server);
        self.original_draft = draft.clone();
        self.draft = draft;
        self.modal = Modal::Managed;
    }

    fn active_playlist(&self) -> Option<&SavedPlaylist> {
        self.persist.playlists.get(self.persist.active_playlist)
    }

    fn ensure_view(&mut self) {
        let kind = match self.section {
            Section::Live | Section::CatchUp => Some(ItemKind::Live),
            Section::Movies => Some(ItemKind::Movie),
            Section::Series => Some(ItemKind::Series),
            _ => None,
        };
        let sort = self.persist.live_channel_sort;
        let stamp = kind.map(|kind| prefs_stamp(prefs_for(&self.persist, kind))).unwrap_or(0);
        let cache_hit = self.view.key.as_ref().is_some_and(|key| {
            key.generation == self.catalog_generation
                && key.section == self.section
                && key.sort == sort
                && key.prefs_stamp == stamp
                && key.query == self.query
        });
        if cache_hit {
            return;
        }
        self.view.key = Some(ViewKey {
            generation: self.catalog_generation,
            section: self.section,
            query: self.query.clone(),
            sort,
            prefs_stamp: stamp,
        });
        self.view.indices.clear();
        self.view.distinct.clear();
        self.view.categories.clear();
        let Some(kind) = kind else {
            return;
        };
        let prefs = prefs_for(&self.persist, kind);
        let hidden: Vec<String> = prefs
            .iter()
            .filter(|pref| pref.hidden)
            .map(|pref| pref.name.clone())
            .collect();
        let order: Vec<String> = prefs.iter().map(|pref| pref.name.clone()).collect();
        let title_sort = if kind == ItemKind::Live {
            match sort {
                persist::ChannelSort::Az => TitleSort::Az,
                persist::ChannelSort::Za => TitleSort::Za,
                persist::ChannelSort::Default => TitleSort::None,
            }
        } else {
            TitleSort::None
        };
        let (indices, categories) = catalog_view::build_browse_index(
            &self.catalog,
            kind,
            self.section == Section::CatchUp,
            &openiptv_core::browse::search_key(&self.query),
            &hidden,
            &order,
            title_sort,
        );
        self.view.distinct = openiptv_core::browse::one_of_each(&self.catalog, &indices);
        let mut categories = categories;
        if let Some(lazy) = self.lazy.as_ref().filter(|_| self.query.trim().is_empty()) {
            let locks = &self.locks;
            let unfetched: Vec<String> = lazy.unfetched(kind).into_iter().filter(|name| !locks.category_hidden(kind, name)).collect();
            openiptv_core::browse::add_pending_categories(&mut categories, &unfetched, &hidden, &order, indices.len());
            for category in &mut categories {
                category.pending = unfetched.contains(&category.name);
            }
        }
        self.view.indices = indices;
        self.view.categories = categories;
    }

    /// Whether this section lists only the categories fetched so far, so All would be partial.
    fn section_partial(&self) -> bool {
        self.lazy.as_ref().is_some_and(|lazy| !lazy.has_titles())
            && matches!(self.section, Section::Movies | Section::Series)
            && self.query.trim().is_empty()
    }

    /// Favourites and history from a panel's movies and series, which are not loaded until their
    /// category is, rebuilt from what was saved about them.
    fn add_saved_titles(&mut self, account: &XtreamAccount, live_extension: &str) -> std::collections::HashSet<String> {
        let known: std::collections::HashSet<String> = self.catalog.iter().map(|item| item.id.clone()).collect();
        let saved: Vec<CatalogItem> = self
            .persist
            .saved_items
            .iter()
            .filter(|saved| saved.kind != ItemKind::Live && !saved.id.contains('|') && !known.contains(&saved.id))
            .filter_map(|saved| openiptv_core::source::saved_panel_item(account, saved, live_extension))
            .collect();
        let ids = saved.iter().map(|item| item.id.clone()).collect();
        self.catalog.extend(saved);
        ids
    }

    /// Whether a favourite or watched movie or series has nothing saved to list it by.
    fn saved_titles_missing(&self) -> bool {
        let saved: std::collections::HashSet<&str> = self.persist.saved_items.iter().map(|saved| saved.id.as_str()).collect();
        let panel_title = |id: &str| (id.starts_with("vod-") || id.starts_with("series-")) && !id.contains('|');
        self.persist
            .favorite_ids
            .iter()
            .map(String::as_str)
            .chain(self.persist.watch_history.iter().flat_map(|entry| [entry.id.as_str(), entry.parent_id.as_str()]))
            .any(|id| panel_title(id) && !saved.contains(id))
    }

    /// Fetches the category on screen when it has not been, and takes in what has arrived.
    fn poll_lazy(&mut self, ctx: &egui::Context) {
        let Some(lazy) = self.lazy.as_mut() else {
            return;
        };
        let kind = match self.section {
            Section::Movies => Some(ItemKind::Movie),
            Section::Series => Some(ItemKind::Series),
            _ => None,
        };
        if let (Some(kind), Some(name)) = (kind, self.category_filter.as_deref()) {
            lazy.fetch(kind, name, ctx);
        }
        // Live TV's search looks only at channels, which are all here.
        let searching = !self.query.trim().is_empty() && matches!(self.section, Section::Home | Section::Movies | Section::Series);
        if searching || lazy.want_titles {
            lazy.fetch_titles(ctx);
        }
        let mut arrived = Vec::new();
        while let Ok(result) = lazy.rx.try_recv() {
            arrived.push(result);
        }
        if arrived.is_empty() {
            return;
        }
        for result in arrived {
            let items = match result {
                LazyResult::Category { kind, name, items } => {
                    let key = (kind, name);
                    lazy.loading.remove(&key);
                    match items {
                        Ok(items) => {
                            lazy.fetched.insert(key);
                            items
                        }
                        Err(err) => {
                            lazy.failed.insert(key, err);
                            continue;
                        }
                    }
                }
                LazyResult::Titles(items) => match items {
                    Ok(items) => {
                        lazy.titles = LazyTitles::Loaded;
                        for category in &lazy.categories {
                            lazy.fetched.insert((category.kind, category.name.clone()));
                        }
                        items
                    }
                    Err(err) => {
                        lazy.titles = LazyTitles::Failed(err);
                        continue;
                    }
                },
            };
            // A saved stand-in gives way to the real title, which has its rating and date.
            let ids: std::collections::HashSet<String> = items.iter().map(|item| item.id.clone()).collect();
            let stand_ins = &mut lazy.stand_ins;
            self.catalog.retain(|item| !(stand_ins.contains(&item.id) && ids.contains(&item.id)));
            stand_ins.retain(|id| !ids.contains(id));
            // A title another category's fetch already brought stays as it is.
            let known: std::collections::HashSet<(String, String)> =
                self.catalog.iter().map(|item| (item.id.clone(), item.group.clone())).collect();
            let fresh = items.into_iter().filter(|item| !known.contains(&(item.id.clone(), item.group.clone())));
            self.catalog.extend(fresh);
        }
        self.drop_hidden_titles();
        self.catalog_generation = self.catalog_generation.wrapping_add(1);
        self.view.key = None;
        self.tmdb.catalog_changed();
        self.posters_stale = true;
        // Records how to list favourites and history found in what arrived.
        self.save();
    }

    /// What the titles area says about a panel category that has no titles to show yet.
    fn lazy_note(&self) -> Option<String> {
        let lazy = self.lazy.as_ref()?;
        if !matches!(self.section, Section::Home | Section::Movies | Section::Series) {
            return None;
        }
        if !self.query.trim().is_empty() {
            return match &lazy.titles {
                LazyTitles::Loaded => None,
                LazyTitles::Failed(err) => Some(tf!("Could not search the movies and series: {err}", err)),
                _ => Some("Searching the movies and series...".into()),
            };
        }
        let kind = match self.section {
            Section::Movies => ItemKind::Movie,
            Section::Series => ItemKind::Series,
            _ => return None,
        };
        let name = self.category_filter.as_deref()?;
        let key = (kind, name.to_string());
        if let Some(err) = lazy.failed.get(&key) {
            Some(tf!("Could not load {name}: {err}", name, err))
        } else if lazy.loading.contains(&key) {
            Some(tf!("Loading {name}...", name))
        } else if lazy.fetched.contains(&key) {
            Some(tf!("{name} is empty.", name))
        } else {
            None
        }
    }

    fn favourite_count(&self) -> usize {
        self.view
            .distinct
            .iter()
            .filter(|index| {
                self.catalog
                    .get(**index)
                    .is_some_and(|item| self.favorites.contains(&item.id))
            })
            .count()
    }

    /// This section's titles with a history entry, latest first.
    fn recent_indices(&self) -> Vec<usize> {
        let ranks: std::collections::HashMap<&str, usize> =
            self.persist.recent_ids().into_iter().enumerate().map(|(rank, id)| (id, rank)).collect();
        if ranks.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(usize, usize)> = self
            .view
            .distinct
            .iter()
            .filter_map(|index| Some((*ranks.get(self.catalog.get(*index)?.id.as_str())?, *index)))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, index)| index).collect()
    }

    /// Opens a section on what the viewer most likely wants, once its list is known.
    fn pick_opening_category(&mut self) {
        if !self.pick_category || self.loading_playlist {
            return;
        }
        self.pick_category = false;
        // A search shows everything it found, not only what is also a favourite.
        if self.query.trim().is_empty()
            && self.category_filter.is_none()
            && matches!(self.section, Section::Live | Section::Movies | Section::Series)
        {
            self.category_filter = catalog_view::opening_category(self.favourite_count(), self.recent_indices().len());
        }
        self.leave_partial_all();
    }

    /// A section fetched a category at a time has no All row, so it opens on its first category.
    fn leave_partial_all(&mut self) {
        if self.category_filter.is_none() && self.section_partial() && !self.loading_playlist {
            self.category_filter = self.view.categories.first().map(|category| category.name.clone());
        }
    }

    fn visible_indices(&self) -> Vec<usize> {
        let listed = self.category_indices();
        let find = openiptv_core::browse::search_key(&self.find);
        if !matches!(self.section, Section::Movies | Section::Series) {
            return listed;
        }
        // The Genre choice, like the order, leaves Favourites and Recently Viewed alone (#78).
        let genre = self.genre.as_deref().filter(|_| !self.saved_list());
        if find.is_empty() && genre.is_none() {
            return listed;
        }
        listed
            .into_iter()
            .filter(|index| {
                self.catalog.get(*index).is_some_and(|item| {
                    (find.is_empty() || openiptv_core::browse::title_matches(&item.title, &find))
                        && genre.is_none_or(|genre| {
                            self.movie_genres.genres_of(item).is_some_and(|genres| openiptv_core::genres::has_genre(&genres, genre))
                        })
                })
            })
            .collect()
    }

    /// Favourites or Recently Viewed, which keep their own order and every genre.
    fn saved_list(&self) -> bool {
        matches!(self.category_filter.as_deref(), Some(catalog_view::FAVOURITES) | Some(catalog_view::RECENTLY_VIEWED))
    }

    /// The titles of the category on screen, before Find narrows them.
    fn category_indices(&self) -> Vec<usize> {
        match self.category_filter.as_deref() {
            None => self.view.distinct.clone(),
            Some(catalog_view::RECENTLY_VIEWED) => self.recent_indices(),
            Some(catalog_view::FAVOURITES) => {
                // In the viewer's order, which the reorder buttons change.
                let rank: std::collections::HashMap<&str, usize> =
                    self.persist.favorite_ids.iter().enumerate().map(|(rank, id)| (id.as_str(), rank)).collect();
                let mut found: Vec<(usize, usize)> = self
                    .view
                    .distinct
                    .iter()
                    .filter_map(|index| Some((*rank.get(self.catalog.get(*index)?.id.as_str())?, *index)))
                    .collect();
                found.sort_unstable();
                found.into_iter().map(|(_, index)| index).collect()
            }
            Some(name) => self
                .view
                .categories
                .iter()
                .find(|category| category.name == name)
                .and_then(|category| self.view.indices.get(category.start..category.start + category.count))
                .unwrap_or(&[])
                .to_vec(),
        }
    }

    fn favorite_groups(&self) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
        let query = openiptv_core::browse::search_key(&self.query);
        let mut live = Vec::new();
        let mut movies = Vec::new();
        let mut series = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (index, item) in self.catalog.iter().enumerate() {
            if !self.favorites.contains(&item.id) || !seen.insert(item.id.as_str()) {
                continue;
            }
            if !openiptv_core::browse::title_matches(&item.title, &query) {
                continue;
            }
            match item.kind {
                ItemKind::Live => live.push(index),
                ItemKind::Movie => movies.push(index),
                ItemKind::Series => series.push(index),
            }
        }
        (live, movies, series)
    }

    fn favorite_counts(&self) -> (usize, usize, usize) {
        let (live, movies, series) = self.favorite_groups();
        (live.len(), movies.len(), series.len())
    }

    fn ui_favourites(&mut self, ui: &mut egui::Ui) {
        let (live, movies, series) = self.favorite_groups();
        let (live, movies, series) = match self.category_filter.as_deref() {
            Some("LiveTV") => (live, Vec::new(), Vec::new()),
            Some("Movies") => (Vec::new(), movies, Vec::new()),
            Some("Series") => (Vec::new(), Vec::new(), series),
            _ => (live, movies, series),
        };
        let marks = self.poster_marks();
        if let Some(item) = catalog_view::show_favourite_mix(
            ui,
            &self.catalog,
            &live,
            &movies,
            &series,
            self.now_playing.as_deref(),
            &marks,
            &self.locks,
        ) {
            if item.kind == ItemKind::Live {
                self.play_preview(&item);
            } else {
                self.open_detail(item);
            }
        }
    }

    fn catch_counts(&self) -> (usize, usize) {
        let (movies, series) = self.catch_cards();
        (movies.len(), series.len())
    }

    /// Home's Continue Watching: the newest titles stopped part way, movies and episodes
    /// together, each with how far in it is.
    fn continue_cards(&self, limit: usize) -> Vec<(catalog_view::ResumeCard, f32, f64)> {
        let mut cards = Vec::new();
        for entry in self.persist.watch_history.iter().rev() {
            if cards.len() >= limit {
                break;
            }
            if !entry.in_catchup() || !matches!(entry.kind, WatchKind::Movie | WatchKind::Episode) {
                continue;
            }
            let episode = entry.kind == WatchKind::Episode;
            let owner = if episode { &entry.parent_id } else { &entry.id };
            let kind = if episode { ItemKind::Series } else { ItemKind::Movie };
            let mut item = self
                .catalog
                .iter()
                .find(|item| &item.id == owner)
                .cloned()
                .unwrap_or_else(|| placeholder_item(owner, &entry.title, kind));
            item.title = entry.title.clone();
            if entry.poster.is_some() {
                item.poster = entry.poster.clone();
            }
            let done = if entry.duration_secs > 0.0 { (entry.position_secs / entry.duration_secs).clamp(0.0, 1.0) as f32 } else { 0.0 };
            cards.push((
                catalog_view::ResumeCard {
                    item,
                    remaining: entry.remaining_label(),
                    series_id: episode.then(|| entry.parent_id.clone()),
                    episode_code: entry.id.split_once('|').map(|(_, code)| code.to_string()),
                },
                done,
                entry.position_secs,
            ));
        }
        cards
    }

    fn catch_cards(&self) -> (Vec<catalog_view::ResumeCard>, Vec<catalog_view::ResumeCard>) {
        let mut movies = Vec::new();
        let mut series = Vec::new();
        for entry in self.persist.watch_history.iter().rev() {
            if !entry.in_catchup() {
                continue;
            }
            match entry.kind {
                WatchKind::Movie => {
                    let mut item = self
                        .catalog
                        .iter()
                        .find(|item| item.id == entry.id)
                        .cloned()
                        .unwrap_or_else(|| placeholder_item(&entry.id, &entry.title, ItemKind::Movie));
                    if item.poster.is_none() {
                        item.poster = entry.poster.clone();
                    }
                    movies.push(catalog_view::ResumeCard {
                        item,
                        remaining: entry.remaining_label(),
                        series_id: None,
                        episode_code: None,
                    });
                }
                WatchKind::Episode => {
                    let code = entry.id.split_once('|').map(|(_, code)| code.to_string());
                    let mut item = self
                        .catalog
                        .iter()
                        .find(|item| item.id == entry.parent_id)
                        .cloned()
                        .unwrap_or_else(|| placeholder_item(&entry.parent_id, &entry.title, ItemKind::Series));
                    item.title = entry.title.clone();
                    if entry.poster.is_some() {
                        item.poster = entry.poster.clone();
                    }
                    series.push(catalog_view::ResumeCard {
                        item,
                        remaining: entry.remaining_label(),
                        series_id: Some(entry.parent_id.clone()),
                        episode_code: code,
                    });
                }
                WatchKind::Series | WatchKind::Channel => {}
            }
        }
        (movies, series)
    }

    fn refresh_locks(&mut self) {
        if self.rebuild_locks() && !self.loading_playlist {
            // Titles left out before are wanted again, and only a load brings them back.
            self.quiet_load = true;
            self.start_load();
        } else {
            self.drop_hidden_titles();
        }
    }

    /// True when something left out of the catalog should now be listed again.
    fn rebuild_locks(&mut self) -> bool {
        self.locks = parental::Locks::new(&self.persist, self.pin_unlocked);
        self.profile_hiding = core_profiles::current(&self.persist).map(|profile| (profile.id.clone(), profile.hide_locked));
        let now = self.locks.hiding().then(|| (self.persist.locked_items.clone(), self.persist.locked_categories.clone()));
        let before = std::mem::replace(&mut self.hidden_by, now);
        match (before, &self.hidden_by) {
            (Some(_), None) => true,
            (Some((items, categories)), Some((now_items, now_categories))) => {
                items.iter().any(|id| !now_items.contains(id)) || categories.iter().any(|key| !now_categories.contains(key))
            }
            _ => false,
        }
    }

    fn run_backup_action(&mut self, action: settings::BackupAction, ctx: &egui::Context) {
        match action {
            settings::BackupAction::OpenFolder => {
                let folder = backups::folder();
                let _ = std::fs::create_dir_all(&folder);
                crate::sync_host::open_in_browser(&folder.display().to_string());
            }
            settings::BackupAction::Save => {
                let password = std::mem::take(&mut self.draft.backup_password);
                let repeat = std::mem::take(&mut self.draft.backup_repeat);
                if let Some(problem) = openiptv_core::backup::password_problem(&password) {
                    self.backup_status = Some((false, problem.into(), true));
                    return;
                }
                if password != repeat {
                    self.backup_status = Some((false, "The passwords are not the same.".into(), true));
                    return;
                }
                let state = self.persist.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                self.backup_rx = Some(rx);
                self.backup_status = None;
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let done = match openiptv_core::backup::export(&state, &password) {
                        Ok(bytes) => match backups::save(&bytes) {
                            Ok(path) => BackupDone::Saved(path),
                            Err(err) => BackupDone::Failed(tf!("Could not save the backup: {err}", err), true),
                        },
                        Err(err) => BackupDone::Failed(err.to_string(), true),
                    };
                    let _ = tx.send(done);
                    ctx.request_repaint();
                });
            }
            settings::BackupAction::Restore(path) => {
                let password = std::mem::take(&mut self.draft.restore_password);
                let Some(bytes) = backups::read_small(&path) else {
                    self.backup_status = Some((false, "That backup could not be read.".into(), false));
                    return;
                };
                let state = self.persist.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                self.backup_rx = Some(rx);
                self.backup_status = None;
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let done = match openiptv_core::backup::restore(&state, &bytes, &password) {
                        Ok(restored) => BackupDone::Restored(Box::new(restored)),
                        Err(err) => BackupDone::Failed(err.to_string(), false),
                    };
                    let _ = tx.send(done);
                    ctx.request_repaint();
                });
            }
        }
    }

    fn poll_backup(&mut self) {
        let Some(done) = self.backup_rx.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.backup_rx = None;
        match done {
            BackupDone::Saved(path) => {
                let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                self.backup_status = Some((true, tf!("Saved {name}.", name), true));
                self.backup_found = backups::find();
            }
            BackupDone::Restored(restored) => {
                self.persist = *restored;
                self.favorites = self.persist.favorite_ids.iter().cloned().collect();
                self.tmdb.set_key(tmdb::effective_key(&self.persist.tmdb_api_key));
                self.movie_genres.set_key(tmdb::effective_key(&self.persist.tmdb_api_key));
                self.loaded_playlist_id = None;
                self.backup_status = Some((true, "Restored. The playlist is loading again.".into(), false));
                self.draft.restore_pick = None;
                self.load_active();
                self.save();
            }
            BackupDone::Failed(message, saving) => self.backup_status = Some((false, message, saving)),
        }
    }

    /// A profile that hides locked content never lists it, so it leaves the catalog itself.
    fn drop_hidden_titles(&mut self) {
        if !self.locks.hiding() {
            return;
        }
        let before = self.catalog.len();
        let locks = &self.locks;
        self.catalog.retain(|item| !locks.hidden(item));
        if self.catalog.len() != before {
            self.catalog_generation = self.catalog_generation.wrapping_add(1);
            self.view.key = None;
            self.home_found = None;
        }
    }

    /// Opening another profile, or the hub changing whether it hides locked content.
    fn notice_profile_hiding(&mut self) {
        let now = core_profiles::current(&self.persist).map(|profile| (profile.id.clone(), profile.hide_locked));
        if now != self.profile_hiding {
            self.refresh_locks();
        }
    }

    fn ask_pin(&mut self, after: AfterPin) {
        self.pin_after = Some(after);
        let draft = self.snapshot_draft();
        self.original_draft = draft.clone();
        self.draft = draft;
        self.modal = Modal::PinPrompt;
    }

    fn submit_pin(&mut self) {
        if self.pin_attempts.remaining_secs() > 0 {
            return;
        }
        let entry = std::mem::take(&mut self.draft.pin_entry);
        match parental::check_pin(&entry, &self.persist.parental_pin_hash) {
            parental::PinCheck::Correct => self.pin_unlocked = true,
            parental::PinCheck::Override => {
                self.persist.parental_pin_hash.clear();
                self.persist.parental_enabled = false;
                self.pin_unlocked = false;
                self.save();
                self.status = "The saved PIN was deleted. Set a new one under Parental Control.".into();
            }
            parental::PinCheck::Wrong => {
                self.pin_attempts.note_failure();
                self.draft.pin_error = "That PIN is not right.".into();
                return;
            }
        }
        self.pin_attempts.reset();
        self.refresh_locks();
        self.modal = Modal::None;
        match self.pin_after.take() {
            Some(AfterPin::Play(item)) => self.play_preview(&item),
            Some(AfterPin::Open(item)) => self.open_detail(item),
            Some(AfterPin::Archive(item, programme)) => self.play_archive(&item, &programme),
            Some(AfterPin::Modal(modal)) => self.open_modal(modal),
            Some(AfterPin::ToggleLock(id)) => self.toggle_item_lock(&id),
            Some(AfterPin::AddPlaylist) => self.open_add_playlist(),
            Some(AfterPin::EditPlaylist(index)) => self.open_edit_playlist(index),
            Some(AfterPin::DeletePlaylist(index)) => self.open_delete_playlist(index),
            Some(AfterPin::Nothing) | None => {}
        }
    }

    /// False keeps the dialog open to show what is wrong.
    fn save_parental(&mut self) -> bool {
        let new_pin = self.draft.new_pin.trim().to_string();
        let first_pin = self.persist.parental_pin_hash.is_empty();
        if first_pin || !new_pin.is_empty() {
            if let Some(problem) = parental::new_pin_problem(&new_pin) {
                self.draft.pin_error = problem.into();
                return false;
            }
            if self.draft.repeat_pin.trim() != new_pin {
                self.draft.pin_error = "The two PINs do not match.".into();
                return false;
            }
            self.persist.parental_pin_hash = parental::hash_pin(&new_pin);
        }
        if first_pin {
            self.persist.parental_enabled = true;
            self.pin_unlocked = false;
            if self.draft.lock_adult {
                for (kind, name) in self.adult_categories() {
                    let key = parental::category_key(kind, &name);
                    if !self.persist.locked_categories.contains(&key) {
                        self.persist.locked_categories.push(key);
                    }
                }
            }
        } else {
            self.persist.parental_enabled = self.draft.parental_enabled;
        }
        true
    }

    fn adult_categories(&self) -> Vec<(ItemKind, String)> {
        let mut found = Vec::new();
        for kind in [ItemKind::Live, ItemKind::Movie, ItemKind::Series] {
            for pref in prefs_for(&self.persist, kind) {
                if parental::looks_adult(&pref.name) {
                    found.push((kind, pref.name.clone()));
                }
            }
        }
        found
    }

    fn open_detail(&mut self, item: CatalogItem) {
        if self.locks.blocked(&item) {
            self.ask_pin(AfterPin::Open(item));
            return;
        }
        self.cast.clear();
        self.detail = Some(item);
    }

    fn toggle_item_lock(&mut self, id: &str) {
        if self.active_playlist().is_some_and(|playlist| self.persist.playlist_is_synced(&playlist.id)) {
            self.show_managed();
            return;
        }
        if self.persist.parental_pin_hash.is_empty() {
            self.status = "Set a PIN first.".into();
            self.open_modal(Modal::Parental);
            return;
        }
        if self.locks.blocking() {
            self.ask_pin(AfterPin::ToggleLock(id.to_string()));
            return;
        }
        if self.persist.locked_items.iter().any(|locked| locked == id) {
            self.persist.locked_items.retain(|locked| locked != id);
        } else if self.catalog.iter().any(|item| item.id == id && self.locks.category_listed(item)) {
            self.status = "This is locked by its category. Change that under Hide & Reorder.".into();
            return;
        } else {
            self.persist.locked_items.push(id.to_string());
        }
        self.refresh_locks();
        self.save();
    }

    fn show_lock_button(&mut self, ui: &mut egui::Ui, id: &str) {
        let locked = self.catalog.iter().any(|item| item.id == id && self.locks.listed(item));
        let size = egui::vec2(40.0, 40.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let fill = if locked { TEAL } else { Color32::from_rgb(32, 42, 64) };
        ui.painter().rect_filled(rect, 8.0, fill);
        catalog_view::paint_padlock(ui.painter(), rect.center(), 24.0, Color32::WHITE);
        nav::ring(ui, &response);
        if response.clicked() {
            self.toggle_item_lock(id);
        }
    }

    fn play_archive(&mut self, item: &CatalogItem, programme: &Programme) {
        if self.locks.blocked(item) {
            self.ask_pin(AfterPin::Archive(item.clone(), programme.clone()));
            return;
        }
        let account = self.active_xtream();
        let url = item.catchup_info.as_ref().and_then(|catchup| {
            catchup_url(
                catchup,
                &item.play_url,
                account.as_ref(),
                self.server_offset,
                programme.start,
                programme.stop,
                guide::now(),
            )
        });
        let Some(url) = url else {
            self.status = "This channel's archive could not be reached.".into();
            return;
        };
        let title = format!("{} - {}", item.title, programme.title);
        if !self.may_play(&title) {
            return;
        }
        self.commit_live_session();
        self.commit_playback();
        self.playing = None;
        self.player.play(
            url,
            title.clone(),
            PlayerLayout::AppFill,
            false,
            0.0,
            item.user_agent.clone(),
            item.referrer.clone(),
        );
        if self.player.is_playing() {
            self.status = tf!("Playing {title}", title);
            self.now_playing = Some(title);
        }
    }

    /// Channels with an archive on the left, their finished programmes on the right.
    fn ui_archive(&mut self, ui: &mut egui::Ui) {
        let indices = self.view.distinct.clone();
        if indices.is_empty() {
            ui.add_space(28.0);
            ui.label(
                RichText::new("No channel in this playlist has an archive.")
                    .color(TEXT_MUTED)
                    .size(16.0),
            );
            return;
        }
        let selected = self
            .archive_channel
            .as_ref()
            .and_then(|id| self.catalog.iter().find(|item| &item.id == id))
            .or_else(|| self.catalog.get(indices[0]))
            .cloned();
        let Some(channel) = selected else {
            return;
        };
        let now = guide::now();
        let days = channel.catchup_info.as_ref().map_or(0, |catchup| catchup.days);
        let locked = self.locks.blocked(&channel);
        let programmes = if locked { Vec::new() } else { self.guide.programmes(&channel) };
        let waiting = !locked && programmes.is_empty() && self.guide.loading();
        let rows = if locked { Vec::new() } else { guide::archive_rows(&programmes, days, now) };
        let mut enter_pin = false;
        let twenty_four = self.persist.time_format_24h;
        let mut picked = None;
        let mut play = None;
        ui.columns(2, |columns| {
            picked = catalog_view::show_numbered_list(
                &mut columns[0],
                &self.catalog,
                &indices,
                Some(channel.title.as_str()),
                false,
                &self.locks,
                None,
            );
            let ui = &mut columns[1];
            ui.label(theme::bold_text(&channel.title, 18.0));
            ui.add_space(8.0);
            if locked {
                ui.label(RichText::new("This channel is locked.").color(TEXT_MUTED));
                ui.add_space(8.0);
                let response = ui.add_sized_fit(
                    [160.0, 36.0],
                    || egui::Button::new(RichText::new("Enter PIN").color(TEXT)).fill(SURFACE_RAISED),
                );
                nav::ring(ui, &response);
                enter_pin = nav::activate(&response);
                return;
            }
            if waiting {
                ui.label(RichText::new("Loading guide…").color(TEXT_MUTED));
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("archive-programmes")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut day = String::new();
                    for row in &rows {
                        let label = guide::day_label(row.start);
                        if label != day {
                            ui.add_space(8.0);
                            ui.label(RichText::new(&label).strong().color(TEXT_MUTED));
                            day = label;
                        }
                        let text = format!(
                            "{}  {}",
                            guide::time_label(row.start, twenty_four),
                            row.title
                        );
                        let response = ui.add_sized_fit(
                            [ui.available_width(), 36.0],
                            || egui::Button::new(RichText::new(text).color(TEXT)).fill(SURFACE_RAISED),
                        );
                        nav::ring(ui, &response);
                        if nav::activate(&response) {
                            play = Some(row.clone());
                        }
                    }
                });
        });
        if waiting {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some(item) = picked {
            self.archive_channel = Some(item.id);
        }
        if enter_pin {
            self.ask_pin(AfterPin::Nothing);
        }
        if let Some(programme) = play {
            self.play_archive(&channel, &programme);
        }
    }

    fn ui_catchup(&mut self, ui: &mut egui::Ui) {
        let (movies, series) = self.catch_cards();
        let archive_only = self.category_filter.as_deref() == Some(catalog_view::TV_ARCHIVE);
        let nothing_to_resume = movies.is_empty() && series.is_empty() && self.category_filter.is_none();
        if archive_only || (nothing_to_resume && !self.view.indices.is_empty()) {
            self.ui_archive(ui);
            return;
        }
        let (movies, series) = match self.category_filter.as_deref() {
            Some("Movies") => (movies, Vec::new()),
            Some("Series") => (Vec::new(), series),
            _ => (movies, series),
        };
        if movies.is_empty() && series.is_empty() {
            ui.add_space(28.0);
            ui.label(
                RichText::new("Nothing to resume yet. A movie or episode watched past 10%, with more than 10% left, will show up here.")
                    .color(TEXT_MUTED)
                    .size(16.0),
            );
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("catch-board")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !movies.is_empty() {
                    ui.label(theme::bold_text(&tf!("Movies  {movies}", movies = movies.len()), 18.0));
                    ui.add_space(8.0);
                    if let Some(index) = catalog_view::show_resume_grid(ui, &movies, &self.locks) {
                        self.open_detail(movies[index].item.clone());
                    }
                    ui.add_space(18.0);
                }
                if !series.is_empty() {
                    ui.label(theme::bold_text(&tf!("Series  {series}", series = series.len()), 18.0));
                    ui.add_space(8.0);
                    if let Some(index) = catalog_view::show_resume_grid(ui, &series, &self.locks) {
                        let card = series[index].clone();
                        if let (Some(series_id), Some(code)) = (card.series_id, card.episode_code) {
                            self.pending_episode = Some((series_id.clone(), code));
                            if let Some(item) = self.catalog.iter().find(|item| item.id == series_id).cloned() {
                                self.open_detail(item);
                            }
                        }
                    }
                }
            });
    }

    /// Keeps the order the viewer gave the favourites. A new one goes last.
    fn store_favorites(&mut self) {
        let favorites = &self.favorites;
        let mut ids: Vec<String> = self.persist.favorite_ids.iter().filter(|id| favorites.contains(*id)).cloned().collect();
        let mut added: Vec<String> = favorites.iter().filter(|id| !ids.contains(id)).cloned().collect();
        added.sort();
        ids.extend(added);
        self.persist.favorite_ids = ids;
        self.save();
    }

    fn is_completed(&self, id: &str) -> bool {
        self.persist.is_completed(id)
    }

    fn series_complete(&self, series_id: &str) -> bool {
        self.persist.series_complete(series_id, self.episode_totals.get(series_id).copied())
    }

    fn poster_marks(&self) -> catalog_view::PosterMarks {
        catalog_view::PosterMarks {
            watched: self.persist.watched_ids(&self.episode_totals),
            continuing: self.persist.continuing(),
        }
    }

    fn episode_watched(&self, series_id: &str, code: &str) -> bool {
        self.persist.episode_watched(series_id, code)
    }

    fn resumable(&self, id: &str) -> Option<WatchEntry> {
        self.persist.resumable(id)
    }

    fn note_progress(&mut self, body: &str) {
        let mut parts = body.split('|');
        let position = parts.next().and_then(|part| part.parse::<f64>().ok()).unwrap_or(0.0);
        let duration = parts.next().and_then(|part| part.parse::<f64>().ok()).unwrap_or(0.0);
        let Some(play) = &mut self.playing else {
            return;
        };
        // 25 seconds before an episode ends, or in its last tenth (#59, #92).
        let near_end = play.kind == WatchKind::Episode && duration > 0.0 && duration - position <= (duration / 10.0).min(UP_NEXT_BEFORE);
        let offered = self.up_next_offered.as_deref() == Some(play.watch_id.as_str());
        if position > play.position {
            play.position = position;
        }
        if duration > play.duration {
            play.duration = duration;
        }
        if near_end && !offered {
            self.offer_up_next(self.persist.auto_play_next);
        }
    }

    /// Records the end. True when the player should close: an episode played to its end goes
    /// back to the series page (#59), unless Up next is counting down, which plays the next one
    /// at once.
    fn note_ended(&mut self) -> bool {
        if let Some(play) = &mut self.playing {
            play.ended = true;
            if play.duration > 0.0 {
                play.position = play.duration;
            }
        }
        self.commit_playback();
        let Some(play) = self.playing.clone().filter(|play| play.kind == WatchKind::Episode) else {
            return false;
        };
        if self.up_next.as_ref().is_some_and(|(_, countdown, _)| countdown.is_some()) {
            self.answer_up_next(true);
            return false;
        }
        // Offered too late to show, as after seeking to the end, with Auto Play Next on.
        let offered = self.up_next_offered.as_deref() == Some(play.watch_id.as_str());
        let offer_now = !offered && !self.up_next_declined && self.persist.auto_play_next;
        !(offer_now && self.offer_up_next(true))
    }

    /// Shows Up next in the player for the episode after the one playing, when it was played
    /// from its series' page, counting down to it with Auto Play Next (#59). True when shown.
    fn offer_up_next(&mut self, countdown: bool) -> bool {
        let Some(play) = self.playing.clone().filter(|play| play.kind == WatchKind::Episode) else {
            return false;
        };
        self.up_next_offered = Some(play.watch_id.clone());
        self.up_next_declined = false;
        if self.series_guide.item_id.as_deref() != Some(play.parent_id.as_str()) {
            return false;
        }
        let Some(next) = self.series_guide.next().filter(|next| !next.play_url.is_empty()).cloned() else {
            return false;
        };
        let series_title = self.catalog.iter().find(|item| item.id == play.parent_id).map_or("Series".to_string(), |item| item.title.clone());
        let label = series::episode_label(&series_title, &next.code, &next.title);
        if !countdown {
            self.player.up_next(&tf!("Up next\n{label}", label));
        }
        self.up_next = Some((play.watch_id, countdown.then(std::time::Instant::now), label));
        true
    }

    /// Plays the next episode at once, or forgets it, from the Up next box's buttons. True when
    /// the player should close: cancelled once the episode has ended (#59).
    fn answer_up_next(&mut self, play: bool) -> bool {
        if self.up_next.take().is_none() {
            return false;
        }
        self.player.up_next("");
        if play {
            self.step_episode(1);
            return false;
        }
        self.up_next_declined = true;
        self.playing.as_ref().is_some_and(|play| play.ended)
    }

    /// Counts down to the next episode in the player, and plays it. Leaving the player, or
    /// anything else playing, cancels it.
    fn tick_up_next(&mut self, ctx: &egui::Context) {
        let Some((watch_id, started, label)) = self.up_next.clone() else {
            return;
        };
        if !self.player.is_playing() || self.playing.as_ref().is_none_or(|play| play.watch_id != watch_id) {
            self.up_next = None;
            self.player.up_next("");
            return;
        }
        // Without Auto Play Next it waits for Play Now, and shows no countdown.
        let Some(started) = started else {
            return;
        };
        let elapsed = started.elapsed().as_secs();
        if elapsed >= UP_NEXT_SECONDS {
            self.answer_up_next(true);
            return;
        }
        // Once a second, the box in the middle of the picture counts down.
        let shown = egui::Id::new("up-next-shown");
        if ctx.data(|data| data.get_temp::<u64>(shown)) != Some(elapsed) {
            ctx.data_mut(|data| data.insert_temp(shown, elapsed));
            self.player.up_next(&tf!("Up next in {n}\n{label}", n = UP_NEXT_SECONDS - elapsed, label));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    fn commit_playback(&mut self) {
        let Some(play) = self.playing.clone() else {
            return;
        };
        let parent = play.parent_id.clone();
        let kind = play.kind;
        let finished = self.persist.record_playback(PlaybackReport {
            watch_id: play.watch_id,
            title: play.title,
            kind,
            parent_id: play.parent_id,
            poster: play.poster,
            position: play.position,
            duration: play.duration,
            ended: play.ended,
        });
        let Some(finished) = finished else {
            return;
        };
        self.save();
        if finished && kind == WatchKind::Episode {
            self.complete_series_if_done(&parent);
        }
    }

    fn complete_series_if_done(&mut self, series_id: &str) {
        let Some(total) = self.episode_totals.get(series_id).copied() else {
            return;
        };
        let item = self.catalog.iter().find(|item| item.id == series_id);
        let title = item.map_or_else(|| "Series".to_string(), |item| item.title.clone());
        let poster = item.and_then(|item| item.poster.clone());
        if self.persist.complete_series_if_done(series_id, total, title, poster) {
            self.save();
        }
    }

    fn note_series_roster(&mut self) {
        let Some(id) = self.series_guide.item_id.clone() else {
            return;
        };
        let total: usize = self.series_guide.seasons.iter().map(|season| season.episodes.len()).sum();
        if total == 0 {
            return;
        }
        self.episode_totals.insert(id.clone(), total);
        self.complete_series_if_done(&id);
    }

    fn select_pending_episode(&mut self) {
        let Some((series_id, code)) = self.pending_episode.clone() else {
            return;
        };
        if self.series_guide.item_id.as_deref() != Some(series_id.as_str()) || self.series_guide.loading {
            return;
        }
        for (season_index, season) in self.series_guide.seasons.iter().enumerate() {
            if let Some(episode_index) = season.episodes.iter().position(|episode| episode.code == code) {
                self.series_guide.season = season_index;
                self.series_guide.episode = episode_index;
                self.pending_episode = None;
                return;
            }
        }
    }

    fn offer_or_play(&mut self, mut playing: PlayingNow) {
        if let Some(entry) = self.resumable(&playing.watch_id) {
            playing.duration = entry.duration_secs;
            playing.position = entry.position_secs;
            self.resume_prompt = Some(ResumePrompt {
                start_at: entry.position_secs,
                playing,
            });
            return;
        }
        self.start_watch(playing, 0.0);
    }

    /// What the player shows beside its back arrow: the title, or the series and the episode
    /// with its name when the series page has it.
    fn player_label(&self, playing: &PlayingNow) -> String {
        if playing.kind != WatchKind::Episode || self.series_guide.item_id.as_deref() != Some(playing.parent_id.as_str()) {
            return playing.title.clone();
        }
        let Some((_, code)) = playing.watch_id.split_once('|') else {
            return playing.title.clone();
        };
        let series = self.catalog.iter().find(|item| item.id == playing.parent_id).map(|item| item.title.as_str()).unwrap_or("Series");
        self.series_guide
            .seasons
            .iter()
            .flat_map(|season| &season.episodes)
            .find(|episode| episode.code == code)
            .map_or_else(|| playing.title.clone(), |episode| series::episode_label(series, code, &episode.title))
    }

    fn start_watch(&mut self, mut playing: PlayingNow, start_at: f64) {
        let owner = if playing.parent_id.is_empty() { &playing.watch_id } else { &playing.parent_id };
        if self.catalog.iter().any(|item| &item.id == owner && self.locks.blocked(item)) {
            self.ask_pin(AfterPin::Nothing);
            return;
        }
        if !self.may_play(&playing.title.clone()) {
            return;
        }
        playing.position = start_at;
        playing.ended = false;
        let url = playing.url.clone();
        let title = playing.title.clone();
        let label = self.player_label(&playing);
        let user_agent = playing.user_agent.clone();
        let referrer = playing.referrer.clone();
        self.playing = Some(playing);
        // Each time something plays, Up next may be offered again, as when an episode is replayed.
        self.up_next_offered = None;
        self.up_next_declined = false;
        self.player.play(url, label, PlayerLayout::AppFill, false, start_at, user_agent, referrer);
        if self.player.is_playing() {
            self.now_playing = Some(title.clone());
            self.status = tf!("Playing {title}", title);
        } else {
            self.playing = None;
            self.now_playing = None;
        }
    }

    fn toggle_movie_watched(&mut self, item: &CatalogItem) {
        self.persist.toggle_movie_watched(&item.id, &item.title, item.poster.clone());
        self.save();
    }

    /// One episode watched, or not watched, from its menu.
    /// Marks what the resume prompt offered as watched, an episode or a movie.
    fn mark_prompt_watched(&mut self, playing: &PlayingNow) {
        if playing.kind == WatchKind::Episode {
            let Some((series_id, code)) = playing.watch_id.split_once('|') else {
                return;
            };
            let series = self.catalog.iter().find(|item| item.id == series_id).cloned().unwrap_or_else(|| placeholder_item(series_id, &playing.title, ItemKind::Series));
            let episodes: Vec<(String, String, Option<String>)> = if self.series_guide.item_id.as_deref() == Some(series_id) {
                self.series_guide
                    .seasons
                    .iter()
                    .flat_map(|season| season.episodes.iter())
                    .map(|episode| (episode.code.clone(), episode.title.clone(), episode.image.clone()))
                    .collect()
            } else {
                Vec::new()
            };
            self.persist.mark_episode_watched(series_id, &series.title, series.poster.clone(), code, &episodes);
            self.save();
        } else if !self.is_completed(&playing.watch_id) {
            let movie = self.catalog.iter().find(|item| item.id == playing.watch_id).cloned().unwrap_or_else(|| placeholder_item(&playing.watch_id, &playing.title, ItemKind::Movie));
            self.toggle_movie_watched(&movie);
        }
    }

    fn toggle_episode_watched(&mut self, item: &CatalogItem, code: &str) {
        let episodes: Vec<(String, String, Option<String>)> = self
            .series_guide
            .seasons
            .iter()
            .flat_map(|season| season.episodes.iter())
            .map(|episode| (episode.code.clone(), episode.title.clone(), episode.image.clone()))
            .collect();
        self.persist.toggle_episode_watched(&item.id, &item.title, item.poster.clone(), code, &episodes);
        self.save();
    }

    /// The season on screen, when the series page has its episodes (#114).
    fn shown_season_codes(&self, item: &CatalogItem) -> Option<Vec<String>> {
        if self.series_guide.item_id.as_deref() != Some(item.id.as_str()) {
            return None;
        }
        let season = self.series_guide.seasons.get(self.series_guide.season)?;
        Some(season.episodes.iter().map(|episode| episode.code.clone()).collect())
    }

    fn series_page_watched(&self, item: &CatalogItem) -> bool {
        match self.shown_season_codes(item) {
            Some(codes) => self.persist.season_watched(&item.id, &codes.iter().map(String::as_str).collect::<Vec<_>>()),
            None => self.series_complete(&item.id),
        }
    }

    fn toggle_series_watched(&mut self, item: &CatalogItem) {
        if let Some(codes) = self.shown_season_codes(item) {
            let episodes: Vec<_> = self
                .series_guide
                .seasons
                .iter()
                .flat_map(|season| season.episodes.iter())
                .map(|episode| (episode.code.clone(), episode.title.clone(), episode.image.clone()))
                .collect();
            let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
            self.persist.toggle_season_watched(&item.id, &item.title, item.poster.clone(), &codes, &episodes);
            self.save();
            return;
        }
        let episodes: Vec<_> = if self.series_guide.item_id.as_deref() == Some(item.id.as_str()) {
            self.series_guide
                .seasons
                .iter()
                .flat_map(|season| season.episodes.iter())
                .map(|episode| (episode.code.clone(), episode.title.clone(), episode.image.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let total = self.episode_totals.get(&item.id).copied();
        self.persist.toggle_series_watched(&item.id, &item.title, item.poster.clone(), total, &episodes);
        self.save();
    }

    fn play_preview(&mut self, item: &CatalogItem) {
        // The viewer's own pick replaces any preview still waiting.
        self.live_preview_due = None;
        if self.locks.blocked(item) {
            self.ask_pin(AfterPin::Play(item.clone()));
            return;
        }
        if !self.may_play(&item.title) {
            return;
        }
        let layout = if self.section == Section::Live && item.kind == ItemKind::Live {
            PlayerLayout::Preview
        } else {
            PlayerLayout::AppFill
        };
        let live = item.kind == ItemKind::Live;
        if live {
            self.commit_live_session();
            self.playing = None;
            self.live_session = Some(LiveSession {
                id: item.id.clone(),
                title: item.title.clone(),
                poster: item.poster.clone(),
                started: std::time::Instant::now(),
                chosen: true,
            });
        }
        self.player.play(
            item.play_url.clone(),
            item.title.clone(),
            layout,
            live,
            0.0,
            item.user_agent.clone(),
            item.referrer.clone(),
        );
        if self.player.is_playing() {
            self.now_playing = Some(item.title.clone());
            self.status = tf!("Previewing {title}", title = item.title);
        } else if let Some(err) = &self.player.error {
            self.status = err.clone();
            self.now_playing = None;
        }
    }

    /// Asks the Sync Hub for one of the account's connections before anything plays. False when
    /// every one is held: what plays elsewhere is never stopped, so the viewer is told who is
    /// watching and to choose another playlist (or, for a preview the app started itself, the
    /// preview says so).
    fn may_play(&mut self, title: &str) -> bool {
        let Some(account) = self.active_xtream().filter(|_| self.connections > 0) else {
            self.streams.end();
            return true;
        };
        let hub = self.persist.sync.following().cloned();
        let ask = StreamAsk {
            account: core_streams::account_key(&account),
            max: self.connections,
            title: title.to_string(),
            profile: core_streams::user_profile(&self.persist),
            // A preview the app starts by itself never takes this user's connection elsewhere.
            take: !self.quiet_ask,
        };
        match self.streams.begin(hub.as_ref(), ask) {
            Begin::Play => {
                self.full_note = None;
                true
            }
            Begin::Closed => {
                if self.quiet_ask {
                    self.full_note = Some(tr(CLOSED_TEXT).to_string());
                } else {
                    self.stream_notice = Some((CLOSED_TITLE.into(), CLOSED_TEXT.into()));
                }
                false
            }
            Begin::Full { max, holders } => {
                if self.quiet_ask {
                    self.full_note = Some(full_note(max, &holders));
                } else {
                    self.connections_full = Some(FullPrompt { max, holders });
                }
                false
            }
        }
    }

    /// Who holds the account's connections, and the way to another playlist.
    fn ui_connections(&mut self, ctx: &egui::Context) {
        let Some(prompt) = &self.connections_full else {
            return;
        };
        let (max, holders) = (prompt.max, prompt.holders.clone());
        let frame = egui::Frame::new().fill(theme::SURFACE_RAISED).stroke(egui::Stroke::new(1.0_f32, theme::CARD_EDGE)).corner_radius(12).inner_margin(24);
        let (mut close, mut change) = (false, false);
        let shown = egui::Modal::new(egui::Id::new("connections-full")).frame(frame).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() * 0.5).clamp(360.0, 640.0));
            ui.label(RichText::new(connections_in_use(max)).strong().size(20.0).color(TEXT));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("It cannot be watched here until one of them stops. Choose another playlist to watch now.").size(15.0).color(TEXT_MUTED)).wrap());
            ui.add_space(14.0);
            for holder in &holders {
                egui::Frame::new().fill(theme::SURFACE).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let who = core_streams::holder_label(holder);
                    let device = if holder.device.is_empty() { "A paired device" } else { who.as_str() };
                    ui.label(RichText::new(device).strong().size(16.0).color(TEXT));
                    if !holder.title.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&holder.title).size(14.0).color(TEXT_MUTED)).truncate());
                    }
                });
                ui.add_space(6.0);
            }
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let ok = ui.add_sized_fit([110.0, 36.0], || theme::pill_button("OK", false));
                let other = ui.add_sized_fit([180.0, 36.0], || theme::pill_button("Change Playlist", true));
                if nav::window_opens(ui.ctx(), "connections-full") {
                    other.request_focus();
                }
                nav::claim_and_stay(&other);
                nav::pill_ring(ui, &ok);
                nav::pill_ring(ui, &other);
                close = nav::activate(&ok);
                change = nav::activate(&other);
            });
        });
        if change {
            self.connections_full = None;
            self.open_playlists(ctx);
        } else if close || shown.should_close() {
            self.connections_full = None;
        }
    }

    /// The connection taken by this user on another device, and the launch's check, as they
    /// arrive, and the window that says so (#40).
    fn ui_stream_notices(&mut self, ctx: &egui::Context) {
        if let Some(device) = self.streams.taken() {
            if self.player.is_playing() {
                self.stop_playback(ctx);
                self.live_session = None;
            }
            self.stream_notice = Some(if device.is_empty() {
                (CLOSED_TITLE.into(), CLOSED_TEXT.into())
            } else {
                ("Playing on another device".into(), tf!("You started watching this playlist on {device}, so it stopped here.", device))
            });
        }
        if let Some(choice) = self.launch_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.launch_rx = None;
            let open = self.active_playlist().map(|playlist| playlist.name.clone()).unwrap_or_default();
            match choice {
                core_streams::LaunchChoice::Keep => {}
                core_streams::LaunchChoice::Switch { to, in_use_by } => {
                    let next = self.persist.playlists.get(to).map(|playlist| playlist.name.clone()).unwrap_or_default();
                    let by = if in_use_by.is_empty() { String::new() } else { format!(" by {}", in_use_by.join(", ")) };
                    self.persist.active_playlist = to;
                    self.load_active();
                    self.stream_notice = Some(("Playlist in use".into(), tf!("{open} is in use{by}, so {next} is open instead.", open, by, next)));
                }
                core_streams::LaunchChoice::AllInUse { demo } => {
                    if let Some(demo) = demo {
                        self.persist.active_playlist = demo;
                        self.load_active();
                    }
                    let opened = if demo.is_some() { " The Demo playlist is open instead." } else { "" };
                    self.stream_notice = Some(("All playlists are in use".into(), tf!("Every playlist you have is in use on other devices.{opened}", opened)));
                }
            }
        }
        if self.launch_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if self.streams.holding() {
            ctx.request_repaint_after(std::time::Duration::from_secs(2));
        }
        let Some((title, body)) = self.stream_notice.clone() else {
            return;
        };
        let frame = egui::Frame::new().fill(theme::SURFACE_RAISED).stroke(egui::Stroke::new(1.0_f32, theme::CARD_EDGE)).corner_radius(12).inner_margin(24);
        let mut close = false;
        let shown = egui::Modal::new(egui::Id::new("stream-notice")).frame(frame).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() * 0.4).clamp(340.0, 560.0));
            ui.label(RichText::new(&title).strong().size(20.0).color(TEXT));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(&body).size(15.0).color(TEXT_MUTED)).wrap());
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ok = ui.add_sized_fit([110.0, 36.0], || theme::pill_button("OK", true));
                if nav::window_opens(ui.ctx(), "stream-notice") {
                    ok.request_focus();
                }
                nav::claim_and_stay(&ok);
                nav::pill_ring(ui, &ok);
                close = nav::activate(&ok);
            });
        });
        if close || shown.should_close() {
            self.stream_notice = None;
        }
    }

    /// Asks the hub, now and then while the Playlists page shows, who uses each playlist.
    fn ask_playlist_users(&mut self) {
        if let Some(rx) = &self.playlist_users_rx {
            if let Ok(users) = rx.try_recv() {
                self.playlist_users = users;
                self.playlist_users_rx = None;
            }
        }
        let due = self.playlist_users_at.is_none_or(|at| at.elapsed() > std::time::Duration::from_secs(10));
        if !due || self.playlist_users_rx.is_some() || self.persist.sync.following().is_none() {
            return;
        }
        self.playlist_users_at = Some(std::time::Instant::now());
        let state = self.persist.clone();
        let open_max = self.connections;
        let (tx, rx) = std::sync::mpsc::channel();
        self.playlist_users_rx = Some(rx);
        std::thread::spawn(move || {
            let users = core_streams::playlist_uses(&state, open_max)
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, used)| !used.holders.is_empty())
                .map(|(index, used)| (index, (used.holders.iter().map(core_streams::holder_label).collect(), used.full_for_me())))
                .collect();
            let _ = tx.send(users);
        });
    }

    /// Looks for a release newer than this build at launch, every six hours, and when `now`
    /// (Update Now) once a minute has passed (#53). The paired Sync Hub knows first, since it
    /// may read a private repository; otherwise the project's repository is read without a
    /// token, which works once it is public. The desktop only links to the release's page.
    fn check_app_update(&mut self, now: bool) {
        if let Some(rx) = &self.app_update_rx {
            if let Ok(found) = rx.try_recv() {
                if found.is_some() {
                    self.app_update = found;
                }
                self.app_update_rx = None;
            }
        }
        let gap = if now { std::time::Duration::from_secs(60) } else { std::time::Duration::from_secs(6 * 3600) };
        if self.app_update_rx.is_some() || self.app_update_at.is_some_and(|at| at.elapsed() < gap) {
            return;
        }
        self.app_update_at = Some(std::time::Instant::now());
        let link = self.persist.sync.following().cloned();
        let (tx, rx) = std::sync::mpsc::channel();
        self.app_update_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(newer_release(link));
        });
    }

    fn stop_playback(&mut self, ctx: &egui::Context) {
        let watching = self.playing.is_some() || self.live_session.is_some();
        self.commit_live_session();
        self.commit_playback();
        // What was just watched reaches the profile on other devices.
        if watching {
            self.send_profile();
        }
        self.playing = None;
        self.player.stop();
        self.now_playing = None;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        self.status = "Playback stopped.".into();
    }

    fn commit_live_session(&mut self) {
        let Some(session) = self.live_session.take() else {
            return;
        };
        let seconds = session.started.elapsed().as_secs_f64();
        if seconds < 1.0 || !session.chosen {
            return;
        }
        self.persist.add_channel_time(&session.id, &session.title, session.poster, seconds);
        self.save();
    }

    fn clear_section_history(&mut self, kind: settings::HistoryKind) {
        if kind == settings::HistoryKind::Channels {
            self.live_session = None;
        }
        self.persist
            .watch_history
            .retain(|entry| !history_kind_matches(kind, entry.kind));
        let drop_ids: Vec<String> = self
            .favorites
            .iter()
            .filter(|id| self.favorite_in_section(id, kind))
            .cloned()
            .collect();
        for id in drop_ids {
            self.favorites.remove(&id);
        }
        let mut ids: Vec<String> = self.favorites.iter().cloned().collect();
        ids.sort();
        self.persist.favorite_ids = ids;
    }

    fn favorite_in_section(&self, id: &str, kind: settings::HistoryKind) -> bool {
        if let Some(item) = self.catalog.iter().find(|item| item.id == id) {
            return match kind {
                settings::HistoryKind::Channels => item.kind == ItemKind::Live,
                settings::HistoryKind::Movies => item.kind == ItemKind::Movie,
                settings::HistoryKind::Series => item.kind == ItemKind::Series,
            };
        }
        match kind {
            settings::HistoryKind::Channels => id.starts_with("live-") || id.starts_with("demo-live-"),
            settings::HistoryKind::Movies => id.starts_with("vod-") || id.starts_with("demo-movie-"),
            settings::HistoryKind::Series => id.starts_with("series-") || id.starts_with("demo-series-"),
        }
    }

    /// Entering a section highlights its button in the top bar (Movies' and Series' category when
    /// opened from Home), and going back to Home highlights
    /// the section's tile, unless something already asked for the highlight.
    fn track_section(&mut self) {
        if self.section == self.shown_section {
            return;
        }
        let left = std::mem::replace(&mut self.shown_section, self.section);
        if self.focus_next.is_some() {
            return;
        }
        self.focus_next = match self.section {
            // Opened from elsewhere, Movies and Series start on their category, and the viewer moves
            // into the titles themselves. Switching between sections keeps to the top bar.
            Section::Movies | Section::Series if !matches!(left, Section::Live | Section::Movies | Section::Series) => Some(FocusTarget::Category),
            Section::Live | Section::Movies | Section::Series => Some(FocusTarget::Pill(self.section)),
            Section::Home if matches!(left, Section::Live | Section::Movies | Section::Series | Section::CatchUp | Section::Favorites) => {
                Some(FocusTarget::Tile(left))
            }
            _ => None,
        };
    }

    /// Gives `response` the highlight if it was asked for.
    /// Left from a row of the category list goes up to this section's button in the top bar
    /// (#71), as on a TV. The search box keeps Left for its cursor.
    fn left_to_section_pill(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        if !ctx.input(|input| input.key_pressed(egui::Key::ArrowLeft)) {
            return;
        }
        let Some(focused) = ctx.memory(|memory| memory.focused()) else {
            return;
        };
        if egui::TextEdit::load_state(ctx, focused).is_some() {
            return;
        }
        let in_rail = ctx.read_response(focused).is_some_and(|response| ui.max_rect().contains(response.rect.center()));
        if in_rail {
            self.focus_next = Some(FocusTarget::Pill(self.section));
        }
    }

    fn focus_if(&mut self, target: FocusTarget, response: &egui::Response) {
        if self.focus_next == Some(target) {
            response.request_focus();
            self.focus_next = None;
        }
    }

    /// Closing Settings or Playlists goes back where they were opened from, with the button that
    /// opened them highlighted. Without one, Home.
    fn close_page(&mut self, ctx: &egui::Context) {
        let Some((section, target)) = self.return_to.take().filter(|(section, _)| !matches!(section, Section::Settings | Section::Playlists)) else {
            self.go_home(ctx);
            return;
        };
        self.focus_next = Some(target);
        self.section = section;
        self.shown_section = section;
        self.detail = None;
        self.change_playlist = false;
        self.modal = Modal::None;
        if section == Section::Live {
            // The preview starts again on the category the viewer was on.
            self.player.set_layout(PlayerLayout::Preview);
            self.live_preview_due = Some(std::time::Instant::now() + LIVE_PREVIEW_WAIT);
        }
    }

    fn go_home(&mut self, ctx: &egui::Context) {
        self.stop_playback(ctx);
        self.section = Section::Home;
        self.detail = None;
        self.change_playlist = false;
        self.modal = Modal::None;
        self.live_preview_due = None;
    }

    fn enter_live(&mut self, ctx: &egui::Context) {
        let showing = self.section == Section::Live && self.detail.is_none() && !self.change_playlist;
        if self.section != Section::Live && self.player.is_playing() {
            self.stop_playback(ctx);
        }
        self.section = Section::Live;
        self.view_mode = ViewMode::List;
        self.detail = None;
        self.change_playlist = false;
        self.player.set_layout(PlayerLayout::Preview);
        if !showing {
            self.category_filter = None;
            self.pick_category = true;
            self.category_search.clear();
            self.live_preview_due = Some(std::time::Instant::now() + LIVE_PREVIEW_WAIT);
            self.live_preview_category = None;
            self.reveal_live = true;
        }
    }

    fn open_playlists(&mut self, ctx: &egui::Context) {
        if self.player.is_playing() {
            self.stop_playback(ctx);
        }
        self.detail = None;
        self.change_playlist = false;
        self.live_preview_due = None;
        self.section = Section::Playlists;
    }

    /// Previews a category's first channel once the viewer has stayed on it.
    fn autostart_live(&mut self, ctx: &egui::Context) {
        if self.section != Section::Live || self.detail.is_some() || self.change_playlist {
            self.live_preview_due = None;
            return;
        }
        if self.live_preview_category != self.category_filter {
            self.live_preview_category = self.category_filter.clone();
            self.live_preview_due = Some(std::time::Instant::now() + LIVE_PREVIEW_WAIT);
        }
        let Some(due) = self.live_preview_due else {
            return;
        };
        let now = std::time::Instant::now();
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        if self.loading_playlist || self.modal.is_open() {
            return;
        }
        self.live_preview_due = None;
        self.ensure_view();
        // Never prompt for a PIN just because the first channel in the list is locked.
        let first_open = self
            .visible_indices()
            .into_iter()
            .find(|index| self.catalog.get(*index).is_some_and(|item| !self.locks.blocked(item)));
        let Some(index) = first_open else {
            return;
        };
        let item = self.catalog.get(index).cloned();
        if let Some(item) = item {
            // A category can start with the channel already showing, which must not restart.
            if self.playing_live_item().is_none_or(|showing| showing.id != item.id) {
                // Found full, it stays quiet and says so in the preview, as nobody asked.
                self.quiet_ask = true;
                self.play_preview(&item);
                self.quiet_ask = false;
                if let Some(session) = &mut self.live_session {
                    session.chosen = false;
                }
            }
        }
    }

    fn handle_player_keys(&mut self, ctx: &egui::Context) {
        if self.resume_prompt.is_some() && nav::back_pressed(ctx) {
            self.resume_prompt = None;
            return;
        }
        if self.modal.is_open() {
            return;
        }
        let typing = nav::take_typing(ctx);
        self.take_channel_number(ctx);
        self.tick_up_next(ctx);
        let mut handled_back = false;
        for event in self.player.poll_events() {
            if let Some(body) = event.strip_prefix("progress|") {
                self.note_progress(body);
                continue;
            }
            match event.as_str() {
                "ended" => {
                    if self.note_ended() {
                        self.close_title_playback(ctx);
                        handled_back = true;
                    }
                    continue;
                }
                "up-next-play" => {
                    self.answer_up_next(true);
                }
                "up-next-cancel" => {
                    if self.answer_up_next(false) {
                        self.close_title_playback(ctx);
                        handled_back = true;
                    }
                }
                "monitor-toggle" => self.toggle_monitor(ctx),
                "select-player" => self.select_live_player(),
                "title-next" => self.step_title(1),
                "title-prev" => self.step_title(-1),
                "channel-up" => self.step_channel(1),
                "channel-down" => self.step_channel(-1),
                "channel-last" => self.back_to_last_channel(),
                key if key.starts_with("channel-digit|") => self.type_channel_digit(&key["channel-digit|".len()..]),
                "back" => {
                    self.player_back(ctx);
                    handled_back = true;
                }
                _ => {}
            }
        }
        if handled_back {
            return;
        }
        let back = nav::back_pressed(ctx);
        if back && typing {
            nav::leave_text(ctx);
            return;
        }
        if back {
            if self.player.fills_window() {
                self.player_back(ctx);
            } else if self.detail.is_some() {
                self.detail = None;
            } else if self.change_playlist {
                self.change_playlist = false;
            } else if matches!(self.section, Section::Settings | Section::Playlists) {
                self.close_page(ctx);
            } else if self.section != Section::Home {
                self.go_home(ctx);
            } else {
                self.clear_search();
            }
        }
    }

    /// The channel on screen. Two channels can share a name, so this goes by id.
    fn playing_live_item(&self) -> Option<&CatalogItem> {
        if !self.player.is_playing() {
            return None;
        }
        let session = self.live_session.as_ref()?;
        if self.now_playing.as_deref() != Some(session.title.as_str()) {
            return None;
        }
        self.catalog.iter().find(|item| item.id == session.id)
    }

    fn playing_live_channel(&self) -> bool {
        self.player.is_playing()
            && self.now_playing.as_ref().is_some_and(|title| {
                self.catalog
                    .iter()
                    .any(|item| &item.title == title && item.kind == ItemKind::Live)
            })
    }

    fn notify_player(&mut self, text: &str) {
        self.status = text.into();
        self.player.toast(text);
    }

    /// The live channels the one on screen was opened among: Live TV's list as it shows now.
    fn channel_list(&mut self) -> Vec<usize> {
        if self.section != Section::Live {
            return Vec::new();
        }
        self.visible_indices().into_iter().filter(|&index| self.catalog[index].kind == ItemKind::Live).collect()
    }

    /// The next channel up or down Live TV's list, round from the end, passing over locked ones.
    fn step_channel(&mut self, by: isize) {
        let Some(current) = self.playing_live_item().map(|item| item.id.clone()) else {
            return;
        };
        let list = self.channel_list();
        if list.is_empty() {
            self.notify_player("Open the channel from Live TV to change channels here.");
            return;
        }
        let from = list.iter().position(|&index| self.catalog[index].id == current).unwrap_or(0) as isize;
        let count = list.len() as isize;
        for n in 1..=count {
            let index = list[(from + by * n).rem_euclid(count) as usize];
            if !self.locks.blocked(&self.catalog[index]) {
                let item = self.catalog[index].clone();
                self.switch_channel(&item);
                return;
            }
        }
    }

    fn back_to_last_channel(&mut self) {
        let Some(item) = self.last_channel.clone().and_then(|id| self.catalog.iter().find(|item| item.id == id).cloned()) else {
            return;
        };
        self.switch_channel(&item);
    }

    /// A digit toward a channel number, taken once the typing stops (`take_channel_number`).
    fn type_channel_digit(&mut self, digit: &str) {
        if digit == "0" && self.channel_digits.is_empty() {
            self.back_to_last_channel();
            return;
        }
        if self.channel_digits.len() < 4 {
            self.channel_digits.push_str(digit);
        }
        self.channel_digits_at = Some(std::time::Instant::now());
        let text = tf!("Channel {channel_digits}", channel_digits = self.channel_digits);
        self.notify_player(&text);
    }

    fn take_channel_number(&mut self, ctx: &egui::Context) {
        let Some(at) = self.channel_digits_at else {
            return;
        };
        let wait = std::time::Duration::from_millis(1500);
        if at.elapsed() < wait {
            ctx.request_repaint_after(wait - at.elapsed());
            return;
        }
        self.channel_digits_at = None;
        let number: usize = std::mem::take(&mut self.channel_digits).parse().unwrap_or(0);
        let list = self.channel_list();
        match number.checked_sub(1).and_then(|at| list.get(at)) {
            Some(&index) => {
                let item = self.catalog[index].clone();
                self.switch_channel(&item);
            }
            None => self.notify_player(&tf!("No channel {number}", number)),
        }
    }

    /// Changes the full-window channel, keeping the window full, and says which it is.
    fn switch_channel(&mut self, item: &CatalogItem) {
        let current = self.playing_live_item().map(|showing| showing.id.clone());
        if current.as_deref() == Some(item.id.as_str()) {
            return;
        }
        if self.locks.blocked(item) {
            self.notify_player(&tf!("{title} is locked. Choose it in Live TV to enter the PIN.", title = item.title));
            return;
        }
        self.last_channel = current;
        self.play_preview(item);
        self.select_live_player();
        let number = self.channel_list().iter().position(|&index| self.catalog[index].id == item.id).map(|at| at + 1);
        let now = guide::now();
        let on = self.guide.programmes(item).into_iter().find(|programme| programme.start <= now && now < programme.stop);
        let mut banner = number.map_or_else(|| item.title.clone(), |number| format!("{number}  {}", item.title));
        if let Some(programme) = on {
            banner.push_str(&tf!(" - Now: {title}", title = programme.title));
        }
        self.notify_player(&banner);
    }

    fn step_title(&mut self, delta: isize) {
        match self.playing.as_ref().map(|play| play.kind) {
            Some(WatchKind::Episode) => self.step_episode(delta),
            Some(WatchKind::Movie) => self.step_movie(delta),
            _ => {}
        }
    }

    /// Move through the list the movie was opened from, or else its category.
    fn step_movie(&mut self, delta: isize) {
        let Some(play) = self.playing.clone() else {
            return;
        };
        let visible = self.visible_indices();
        let listed = visible
            .iter()
            .any(|index| self.catalog.get(*index).is_some_and(|item| item.id == play.watch_id));
        let order = if listed {
            visible
        } else {
            let group = self.catalog.iter().find(|item| item.id == play.watch_id).map(|item| item.group.clone());
            (0..self.catalog.len())
                .filter(|index| {
                    let item = &self.catalog[*index];
                    item.kind == ItemKind::Movie && Some(&item.group) == group.as_ref()
                })
                .collect()
        };
        let next = catalog_view::neighbour(&self.catalog, &order, &play.watch_id, delta, |item| {
            !item.play_url.is_empty() && !self.locks.blocked(item)
        })
        .cloned();
        let Some(item) = next else {
            self.notify_player("No other movie.");
            return;
        };
        self.commit_playback();
        let start_at = self.resumable(&item.id).map_or(0.0, |entry| entry.position_secs);
        self.cast.clear();
        self.detail = Some(item.clone());
        self.start_watch(
            PlayingNow {
                watch_id: item.id.clone(),
                title: item.title.clone(),
                kind: WatchKind::Movie,
                parent_id: String::new(),
                poster: item.poster.clone(),
                position: 0.0,
                duration: 0.0,
                ended: false,
                url: item.play_url.clone(),
                user_agent: item.user_agent.clone(),
                referrer: item.referrer.clone(),
            },
            start_at,
        );
    }

    fn step_episode(&mut self, delta: isize) {
        let Some(play) = self.playing.clone() else {
            return;
        };
        if play.kind != WatchKind::Episode {
            return;
        }
        let Some(episode) = self.series_guide.step(delta) else {
            self.notify_player("No other episode.");
            return;
        };
        if episode.play_url.is_empty() {
            self.notify_player("This episode has no stream.");
            return;
        }
        self.commit_playback();
        let series_title = self
            .catalog
            .iter()
            .find(|item| item.id == play.parent_id)
            .map(|item| item.title.clone())
            .unwrap_or_else(|| "Series".into());
        self.start_watch(
            PlayingNow {
                watch_id: format!("{}|{}", play.parent_id, episode.code),
                title: format!("{series_title} - {}", episode.code),
                kind: WatchKind::Episode,
                parent_id: play.parent_id,
                poster: episode.image.or(play.poster),
                position: 0.0,
                duration: 0.0,
                ended: false,
                url: episode.play_url,
                user_agent: play.user_agent,
                referrer: play.referrer,
            },
            0.0,
        );
    }

    fn select_live_player(&mut self) {
        if matches!(self.section, Section::Live | Section::Favorites)
            && self.playing_live_channel()
            && self.player.layout() == PlayerLayout::Preview
        {
            self.player.set_layout(PlayerLayout::AppFill);
            self.player.hold_playback();
            if let Some(session) = &mut self.live_session {
                session.chosen = true;
            }
        }
    }

    fn toggle_monitor(&mut self, ctx: &egui::Context) {
        if !self.player.is_playing() {
            return;
        }
        if self.player.layout() == PlayerLayout::Monitor {
            if self.section == Section::Live
                || (self.section == Section::Favorites && self.playing_live_channel())
            {
                self.return_live_preview(ctx);
            } else {
                self.leave_monitor(ctx);
            }
        } else {
            self.player.set_layout(PlayerLayout::Monitor);
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }

    /// Live TV returns to the preview pane. Movies and series stop and show
    /// the page where Play was pressed.
    fn player_back(&mut self, ctx: &egui::Context) {
        if !self.player.fills_window() {
            return;
        }
        match self.section {
            Section::Live => self.return_live_preview(ctx),
            Section::Favorites if self.playing_live_channel() => self.return_live_preview(ctx),
            _ if self.player.layout() == PlayerLayout::Monitor => self.leave_monitor(ctx),
            _ => self.close_title_playback(ctx),
        }
    }

    /// A movie or episode keeps playing in the window when full screen ends.
    fn leave_monitor(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        self.player.set_layout(PlayerLayout::AppFill);
    }

    fn close_title_playback(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        self.stop_playback(ctx);
    }

    fn return_live_preview(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        self.player.set_layout(PlayerLayout::Preview);
        if let Some(title) = &self.now_playing {
            self.status = tf!("Previewing {title}", title);
        }
    }

    fn snapshot_draft(&self) -> ModalDraft {
        ModalDraft {
            time_24h: self.persist.time_format_24h,
            date_format: self.persist.date_format,
            stream_format: self.persist.live_stream_format,
            channel_sort: self.persist.live_channel_sort,
            auto_update: self.persist.auto_update,
            subtitles: self.persist.subtitles.clone(),
            parental_enabled: self.persist.parental_enabled,
            pin_set: !self.persist.parental_pin_hash.is_empty(),
            new_pin: String::new(),
            repeat_pin: String::new(),
            pin_entry: String::new(),
            pin_error: String::new(),
            pin_wait: 0,
            adult_categories: Vec::new(),
            lock_adult: true,
            locked_categories: Vec::new(),
            language: self.persist.language.clone(),
            categories: Vec::new(),
            playlist_name: String::new(),
            kind_xtream: true,
            host: String::new(),
            username: String::new(),
            password: String::new(),
            m3u_url: String::new(),
            epg_url: String::new(),
            tmdb_api_key: tmdb::effective_key(&self.persist.tmdb_api_key),
            sync_host: String::new(),
            sync_port: String::new(),
            sync_pin: String::new(),
            sync_error: String::new(),
            categories_from: None,
            categories_own: false,
            ..ModalDraft::default()
        }
    }

    fn open_modal(&mut self, modal: Modal) {
        let from_server = match modal {
            Modal::TimeFormat
            | Modal::LiveChannel
            | Modal::Automatic
            | Modal::Subtitles
            | Modal::Parental
            | Modal::Language
            | Modal::Tmdb => self.persist.managed_by().is_some(),
            // Categories can be reordered and hidden here even when they come from the hub.
            _ => false,
        };
        if from_server {
            self.show_managed();
            return;
        }
        // A backup holds the locks and PIN, and restoring one replaces them.
        if self.locks.blocking() && matches!(modal, Modal::Parental | Modal::OrderHide(_) | Modal::Sync | Modal::Backup) {
            self.ask_pin(AfterPin::Modal(modal));
            return;
        }
        let mut draft = self.snapshot_draft();
        if modal == Modal::Backup {
            self.backup_status = None;
            self.backup_found = backups::find();
        }
        if modal == Modal::Sync {
            draft.sync_port = self.persist.sync.port.to_string();
            draft.hub = self.persist.sync.hub.clone();
            draft.hub_admin_port = self.persist.sync.hub.admin_port.to_string();
            if let Some(client) = &self.persist.sync.client {
                draft.sync_host.clone_from(&client.host);
            }
        }
        if let Modal::OrderHide(kind) = modal {
            let active = self.active_playlist().map(|playlist| playlist.id.clone()).unwrap_or_default();
            if self.persist.playlist_is_synced(&active) {
                draft.categories_from = self.persist.managed_by().map(str::to_string);
                draft.categories_own = self.persist.categories_are_own(&active);
            }
            draft.categories = prefs_for(&self.persist, kind).clone();
            draft.locked_categories = draft
                .categories
                .iter()
                .filter(|pref| {
                    self.persist
                        .locked_categories
                        .contains(&parental::category_key(kind, &pref.name))
                })
                .map(|pref| pref.name.clone())
                .collect();
        }
        if modal == Modal::Parental {
            draft.adult_categories = self.adult_categories().into_iter().map(|(_, name)| name).collect();
        }
        self.original_draft = draft.clone();
        self.draft = draft;
        self.modal = modal;
    }

    fn apply_modal_save(&mut self) {
        if self.modal == Modal::PinPrompt {
            self.submit_pin();
            return;
        }
        match self.modal {
            Modal::TimeFormat => {
                self.persist.time_format_24h = self.draft.time_24h;
                self.persist.date_format = self.draft.date_format;
            }
            Modal::LiveChannel => {
                if self.persist.live_stream_format != self.draft.stream_format
                    && matches!(self.active_playlist().map(|p| &p.kind), Some(PlaylistKind::Xtream(_)))
                {
                    set_live_extension(&mut self.catalog, self.draft.stream_format.extension());
                }
                self.persist.live_stream_format = self.draft.stream_format;
                self.persist.live_channel_sort = self.draft.channel_sort;
            }
            Modal::Automatic => self.persist.auto_update = self.draft.auto_update,
            Modal::Subtitles => self.persist.subtitles = self.draft.subtitles.clone(),
            Modal::Parental => {
                if !self.save_parental() {
                    return;
                }
            }
            Modal::Language => {
                let language = openiptv_core::i18n::Language::from_setting(&self.draft.language);
                self.persist.set_language(language);
            }
            Modal::OrderHide(kind) => {
                if *prefs_for_mut(&mut self.persist, kind) != self.draft.categories {
                    *prefs_for_mut(&mut self.persist, kind) = self.draft.categories.clone();
                    self.persist.categories_changed_here();
                }
                // Locks on a synced playlist come from the hub.
                if !self.active_playlist().is_some_and(|playlist| self.persist.playlist_is_synced(&playlist.id)) {
                    // Keep this kind's locks on categories that are not in the list right now.
                    let shown: Vec<String> = self
                        .draft
                        .categories
                        .iter()
                        .map(|pref| parental::category_key(kind, &pref.name))
                        .collect();
                    self.persist.locked_categories.retain(|key| !shown.contains(key));
                    for name in &self.draft.locked_categories {
                        self.persist.locked_categories.push(parental::category_key(kind, name));
                    }
                }
                if self.category_filter.as_ref().is_some_and(|name| {
                    self.draft
                        .categories
                        .iter()
                        .any(|category| category.hidden && &category.name == name)
                }) {
                    self.category_filter = None;
                }
            }
            Modal::ClearCache => {
                self.live_session = None;
                self.persist.watch_history.clear();
                self.favorites.clear();
                self.persist.favorite_ids.clear();
                self.persist.clear_other_playlist_history();
                self.tmdb.clear();
                self.movie_genres.clear();
                self.status = "Cache, history, Catch Up, and Favourites cleared.".into();
            }
            Modal::PinPrompt | Modal::Sync | Modal::Managed | Modal::About | Modal::Backup | Modal::NewList | Modal::TitleInfo => {}
            Modal::FirstPlaylist => {
                self.modal = Modal::None;
                self.open_add_playlist();
                return;
            }
            Modal::HubSettings => {
                // Back to the Sync window, which shows the hub starting again.
                if self.apply_hub_settings() {
                    self.modal = Modal::Sync;
                }
                return;
            }
            Modal::Tmdb => {
                self.persist.tmdb_api_key = self.draft.tmdb_api_key.trim().to_string();
                self.tmdb.set_key(tmdb::effective_key(&self.persist.tmdb_api_key));
                self.movie_genres.set_key(tmdb::effective_key(&self.persist.tmdb_api_key));
                self.status = "TMDB access saved.".into();
            }
            Modal::ClearHistory(_) => {}
            Modal::ConfirmClearHistory(kind) => {
                self.clear_section_history(kind);
                self.status = "History, Catch Up, and Favourites cleared for that section.".into();
            }
            Modal::AddPlaylist => self.commit_playlist(None),
            Modal::EditPlaylist(idx) => self.commit_playlist(Some(idx)),
            Modal::ConfirmDelete { index, .. } => self.delete_playlist(index),
            Modal::None => {}
        }
        self.refresh_locks();
        self.save();
        self.modal = Modal::None;
    }

    fn commit_playlist(&mut self, edit: Option<usize>) {
        let form = PlaylistForm {
            name: self.draft.playlist_name.clone(),
            xtream: self.draft.kind_xtream,
            host: self.draft.host.clone(),
            username: self.draft.username.clone(),
            password: self.draft.password.clone(),
            m3u_url: self.draft.m3u_url.clone(),
            epg_url: self.draft.epg_url.clone(),
        };
        let id = edit
            .and_then(|i| self.persist.playlists.get(i).map(|p| p.id.clone()))
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let playlist = match form.build(id) {
            Ok(playlist) => playlist,
            Err(message) => {
                self.status = message;
                return;
            }
        };
        if let Some(idx) = edit {
            if let Some(slot) = self.persist.playlists.get_mut(idx) {
                *slot = playlist;
                self.persist.active_playlist = idx;
            }
        } else {
            self.persist.playlists.push(playlist);
            self.persist.active_playlist = self.persist.playlists.len() - 1;
        }
        self.load_active();
    }

    fn delete_playlist(&mut self, idx: usize) {
        if idx >= self.persist.playlists.len() {
            return;
        }
        let name = self.persist.playlists[idx].name.clone();
        let id = self.persist.playlists[idx].id.clone();
        let reload = self.persist.remove_playlist(&id);
        self.status = tf!("Deleted {name}.", name);
        if reload {
            self.load_active();
        } else {
            self.save();
        }
    }

    fn load_active(&mut self) {
        self.quiet_load = false;
        self.load_failed = None;
        self.update_failed = false;
        self.start_load();
    }

    /// Updates the open playlist when the Playlist Refresh setting says so, on a screen
    /// where the list changing will not pull anything out from under the viewer.
    fn poll_refresh(&mut self, ctx: &egui::Context) {
        if matches!(self.active_playlist().map(|playlist| &playlist.kind), None | Some(PlaylistKind::M3uText)) {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(60));
        let free = !self.player.is_playing()
            && self.modal == Modal::None
            && self.detail.is_none()
            && matches!(self.section, Section::Home | Section::Settings | Section::Playlists);
        if free && !self.loading_playlist && self.refresh_clock.due(self.persist.auto_update) {
            self.quiet_load = true;
            self.start_load();
        }
    }

    fn start_load(&mut self) {
        let Some(playlist) = self.persist.playlists.get(self.persist.active_playlist).cloned() else {
            return;
        };
        if self.persist.data_owner.as_deref() != Some(playlist.id.as_str()) {
            self.commit_live_session();
            self.commit_playback();
            self.playing = None;
            self.resume_prompt = None;
            self.pending_episode = None;
            self.episode_totals.clear();
            self.archive_channel = None;
            self.persist.switch_playlist_data(&playlist.id);
            self.favorites = self.persist.favorite_ids.iter().cloned().collect();
            self.clear_search();
        }
        self.rebuild_locks();
        self.category_filter = None;
        self.pick_category = true;
        self.load_token = self.load_token.wrapping_add(1);
        let token = self.load_token;
        if matches!(playlist.kind, PlaylistKind::M3uText) {
            self.loading_playlist = false;
            self.load_rx = None;
            self.catalog = demo_catalog();
            self.drop_hidden_titles();
            self.note_catalog_replaced(Some(playlist.id));
            self.guide.set_source(guide::GuideSource::None, "");
            self.server_offset = 0;
            self.connections = 0;
            self.link_ok = Some(true);
            self.status = "Loaded the built-in demo catalog.".into();
            self.sync_all_categories();
            self.save();
            return;
        }
        if !self.quiet_load {
            self.catalog.clear();
            self.note_catalog_replaced(None);
            self.guide.set_source(guide::GuideSource::None, "");
            self.server_offset = 0;
            self.link_ok = None;
            self.status = "Loading playlist…".into();
        }
        self.loading_playlist = true;
        let ua = self.persist.user_agent.clone();
        let live_extension = self.persist.live_stream_format.extension();
        let (tx, rx) = std::sync::mpsc::channel();
        self.load_rx = Some(rx);
        std::thread::spawn(move || {
            let outcome = match playlist.kind {
                PlaylistKind::M3uUrl(url) => match load_m3u(&url, &ua) {
                    Ok(loaded) => LoadOutcome::Ready {
                        status: tf!("Loaded {items} M3U entries.", items = loaded.items.len()),
                        loaded,
                    },
                    Err(err) => LoadOutcome::Failed(err.to_string()),
                },
                PlaylistKind::Xtream(account) => match openiptv_core::xtream::load_xtream_live(&account, live_extension) {
                    Ok(loaded) => {
                        let count = |kind| loaded.pending.iter().filter(|category| category.kind == kind).count();
                        let status = tf!("Loaded {items} live, {count} movie and {count2} series categories.", items = loaded.items.len(), count = count(ItemKind::Movie), count2 = count(ItemKind::Series));
                        LoadOutcome::Ready { status, loaded }
                    }
                    Err(err) => LoadOutcome::Failed(err.to_string()),
                },
                PlaylistKind::M3uText => LoadOutcome::Failed("Built-in playlist is already loaded.".into()),
            };
            let _ = tx.send((token, outcome));
        });
    }

    fn poll_load(&mut self) {
        let finished = match self.load_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok((token, outcome))) if token == self.load_token => Some(outcome),
            Some(Ok(_)) => None,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                Some(LoadOutcome::Failed("Playlist load stopped.".into()))
            }
            _ => None,
        };
        let Some(outcome) = finished else {
            return;
        };
        self.load_rx = None;
        self.loading_playlist = false;
        match outcome {
            LoadOutcome::Ready { status, loaded } => {
                self.refresh_clock.loaded(true);
                self.load_failed = None;
                self.update_failed = false;
                let LoadedPlaylist { items, expires, epg_url, server_offset, connections, pending } = loaded;
                self.catalog = items;
                self.lazy = None;
                if !pending.is_empty() {
                    if let Some(PlaylistKind::Xtream(account)) = self.active_playlist().map(|playlist| playlist.kind.clone()) {
                        let live_extension = self.persist.live_stream_format.extension().to_string();
                        let stand_ins = self.add_saved_titles(&account, &live_extension);
                        let mut lazy = LazyPanel::new(account, live_extension, pending);
                        // Favourites and history saved before this version have nothing to list
                        // them by: one full download records them, and later launches need none.
                        lazy.want_titles = self.saved_titles_missing();
                        lazy.stand_ins = stand_ins;
                        self.lazy = Some(lazy);
                    }
                }
                self.drop_hidden_titles();
                self.connections = connections;
                self.server_offset = server_offset;
                // At launch, a playlist this user cannot watch now gives way to one they can (#40).
                if !self.launch_checked {
                    self.launch_checked = true;
                    if self.persist.sync.following().is_some() && connections > 0 {
                        let state = self.persist.clone();
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.launch_rx = Some(rx);
                        std::thread::spawn(move || {
                            let _ = tx.send(core_streams::launch_choice(&state, connections));
                        });
                    }
                }
                if let Some(playlist) = self.active_playlist().cloned() {
                    let source = guide::source_for(&playlist, epg_url.as_deref());
                    let user_agent = self.persist.user_agent.clone();
                    self.guide.set_source(source, &user_agent);
                }
                persist::rekey_legacy_m3u(&mut self.persist.watch_history, &self.catalog);
                let loaded_id = self
                    .persist
                    .playlists
                    .get(self.persist.active_playlist)
                    .map(|playlist| playlist.id.clone());
                self.note_catalog_replaced(loaded_id);
                self.status = status;
                if expires.is_some() {
                    if let Some(slot) = self.persist.playlists.get_mut(self.persist.active_playlist) {
                        slot.expires = expires;
                    }
                }
                self.link_ok = Some(true);
                self.sync_all_categories();
                self.save();
            }
            LoadOutcome::Failed(err) => {
                self.refresh_clock.loaded(false);
                if self.quiet_load {
                    self.update_failed = true;
                    self.status = UPDATE_FAILED.into();
                } else {
                    self.link_ok = Some(false);
                    self.load_failed = Some(tf!("Could not load: {err}", err));
                    self.status = err;
                }
            }
        }
    }

    fn note_catalog_replaced(&mut self, playlist_id: Option<String>) {
        let playlist_switched = self.loaded_playlist_id != playlist_id;
        self.catalog_generation = self.catalog_generation.wrapping_add(1);
        self.view.key = None;
        self.tmdb.catalog_changed();
        self.posters_stale = true;
        if playlist_switched {
            self.overviews.clear();
            self.cast.clear();
            self.series_guide = series::SeriesGuide::default();
            self.movie_guide = series::MovieGuide::default();
            self.detail = None;
        }
        self.loaded_playlist_id = playlist_id;
    }

    fn sync_all_categories(&mut self) {
        for kind in [ItemKind::Live, ItemKind::Movie, ItemKind::Series] {
            let mut names = Vec::new();
            let mut seen = std::collections::HashSet::new();
            // A panel's categories in its own order, fetched or not, so none is forgotten.
            let listed = self.lazy.iter().flat_map(|lazy| lazy.categories.iter()).filter(|category| category.kind == kind);
            for name in listed.map(|category| category.name.clone()) {
                if seen.insert(name.clone()) {
                    names.push(name);
                }
            }
            for item in self.catalog.iter().filter(|i| i.kind == kind) {
                if seen.insert(item.group.clone()) {
                    names.push(item.group.clone());
                }
            }
            // A category a profile hides is still there, so its place and settings stay.
            let locks = &self.locks;
            let left_out = prefs_for(&self.persist, kind).iter().filter(|pref| locks.category_hidden(kind, &pref.name));
            for name in left_out.map(|pref| pref.name.clone()).collect::<Vec<_>>() {
                if seen.insert(name.clone()) {
                    names.push(name);
                }
            }
            sync_categories(prefs_for_mut(&mut self.persist, kind), names);
        }
    }
}

impl eframe::App for OpenIptvApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        #[cfg(feature = "dev-mcp")]
        self.dev.feed_input(raw_input);
        // The guide moves its own highlight, so it takes its keys before egui moves focus.
        if self.tv_guide.is_some() && self.section == Section::Live && self.modal == Modal::None && !self.player.fills_window() {
            raw_input.events.retain(|event| match event {
                egui::Event::Key { key, pressed, .. } if tv_guide::KEYS.contains(key) => {
                    if *pressed {
                        self.guide_keys.push(*key);
                    }
                    false
                }
                _ => true,
            });
        }
        nav::hold_window_arrows(ctx, raw_input);
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(target_os = "linux")]
        player::pump_gtk();
        #[cfg(feature = "dev-mcp")]
        dev_mcp::pump(self, ctx);
        theme::apply(ctx);
        let ui_zoom = design_zoom(ctx);
        self.poll_load();
        self.poll_backup();
        self.poll_lazy(ctx);
        self.notice_profile_hiding();
        self.poll_sync(ctx);
        self.track_section();
        self.poll_refresh(ctx);
        if self.show_splash(ctx) {
            return;
        }
        // "Skip profiles screen" opens this device's profile by itself.
        if core_profiles::open_skipped(&mut self.persist) {
            self.favorites = self.persist.favorite_ids.iter().cloned().collect();
            self.save();
            self.send_profile();
        }
        if core_profiles::needs_pick(&self.persist) {
            self.ui_profile_pick(ctx);
            nav::steer_in_window(ctx);
            return;
        }
        self.ui_connections(ctx);
        self.ui_stream_notices(ctx);
        self.guide.poll();
        if self.guide.available() {
            let wait = if self.guide.loading() { 200 } else { 60_000 };
            ctx.request_repaint_after(std::time::Duration::from_millis(wait));
        }
        if !self.loading_playlist {
            if let Some(notice) = self.startup_notice.take() {
                self.status = notice;
            }
        }
        if self.posters_stale {
            ctx.forget_all_images();
            self.posters_stale = false;
        }
        for art in self.tmdb.poll() {
            self.apply_artwork(&art);
        }
        if self.tmdb.pending() || self.series_guide.loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if self.series_guide.poll() {
            self.note_series_roster();
            // Start on the first episode not watched to the end. Catch Up's pick still wins below.
            self.pick_first_unfinished();
        }
        self.select_pending_episode();
        self.handle_player_keys(ctx);

        if let Some(err) = self.player.error.take() {
            self.status = err;
        }

        let guide_open = self.tv_guide.is_some() && self.section == Section::Live && self.detail.is_none() && !self.change_playlist;
        if self.tv_guide.is_some() && self.section != Section::Live {
            self.tv_guide = None;
        }
        // Back from full window, a channel would preview unseen behind the guide.
        if guide_open && self.player.is_playing() && self.player.layout() == PlayerLayout::Preview {
            self.stop_playback(ctx);
        }
        // The guide takes Live TV's whole width, without its categories and preview.
        let live_preview = self.section == Section::Live
            && self.detail.is_none()
            && !self.change_playlist
            && !guide_open;
        let browse = matches!(
            self.section,
            Section::Live | Section::Movies | Section::Series | Section::CatchUp | Section::Favorites
        ) && self.detail.is_none()
            && !self.change_playlist;
        let fav_screen = self.section == Section::Favorites && self.detail.is_none() && !self.change_playlist;
        let catch_screen = self.section == Section::CatchUp && self.detail.is_none() && !self.change_playlist;
        let vod_browse = browse
            && self.section != Section::Live
            && self.section != Section::Favorites
            && self.section != Section::CatchUp;
        if browse {
            self.ensure_view();
            self.pick_opening_category();
            self.leave_partial_all();
        }
        self.autostart_live(ctx);

        let mut player_rect = None;
        let mut preview_slot = None;
        let screen_w = ctx.screen_rect().width();
        let video_fills = self.player.fills_window();

        if video_fills {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::BLACK))
                .show(ctx, |_ui| {});
            player_rect = Some(ctx.screen_rect());
        } else {
        self.ui_top_bar(ctx, browse);

        let favourite_count = if browse { self.favourite_count() } else { 0 };
        let recent_count = if browse { self.recent_indices().len() } else { 0 };
        if live_preview {
            // Three columns, none pushing another: categories a quarter, channels a third, and
            // the preview and guide the rest, which needs the room.
            egui::SidePanel::right("preview_pane")
                .exact_width(screen_w * 0.42)
                .resizable(false)
                .frame(egui::Frame::new().fill(Color32::from_rgb(8, 10, 18)).inner_margin(10.0))
                .show(ctx, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        let width = ui.available_width();
                        let preview_h = width * 9.0 / 16.0;
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(width, preview_h), Sense::click());
                        nav::ring(ui, &response);
                        preview_slot = Some(rect);
                        if let Some(note) = self.full_note.as_ref().filter(|_| !self.player.is_playing()) {
                            ui.painter().rect_filled(rect, 8.0, theme::SURFACE_RAISED);
                            let galley = ui.painter().layout(note.clone(), egui::FontId::proportional(15.0), TEXT_MUTED, rect.width() - 48.0);
                            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, TEXT_MUTED);
                        }
                        if self.player.is_playing() && response.clicked() {
                            self.select_live_player();
                        }
                        ui.add_space(8.0);
                        let playing = self
                            .playing_live_item()
                            .or_else(|| self.catalog.iter().find(|i| self.now_playing.as_deref() == Some(i.title.as_str())))
                            .cloned();
                        let schedule = playing
                            .as_ref()
                            .map(|item| self.guide.programmes(item))
                            .unwrap_or_default();
                        let guide_on = playing.is_some() && self.guide.available();
                        if let Some(item) = playing {
                            let item_id = item.id.clone();
                            ui.horizontal(|ui| {
                                // The buttons first, from the right, so a long title shortens instead of
                                // pushing them off. The title opens the channel's whole name and guide.
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let selected = self.favorites.contains(&item_id);
                                    if mark_button(ui, "Favorites", selected).clicked() {
                                        toggle_mark(&mut self.favorites, &item_id);
                                        self.store_favorites();
                                    }
                                    self.show_lock_button(ui, &item_id);
                                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                        channel_title(ui, &item.title);
                                    });
                                });
                            });
                        }
                        let now = guide::now();
                        let rows = guide::upcoming(&schedule, now, 7);
                        let twenty_four = self.persist.time_format_24h;
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for row in &rows {
                            let time = format!(
                                "{} - {}",
                                guide::time_label(row.start, twenty_four),
                                guide::time_label(row.stop, twenty_four)
                            );
                            guide_row(ui, &time, &row.title, row.start <= now);
                        }
                        if guide_on && rows.is_empty() {
                            let note = if self.guide.loading() { "Loading guide…" } else { "No program information" };
                            ui.label(RichText::new(note).color(TEXT_MUTED).size(13.0));
                        }
                    });
                });
            egui::SidePanel::left("categories")
                .exact_width(screen_w * 0.25)
                .resizable(false)
                .frame(egui::Frame::new().fill(PANEL).inner_margin(8.0))
                .show(ctx, |ui| {
                    let total = self.view.distinct.len();
                    catalog_view::show_category_rail(
                        ui,
                        &mut self.category_search,
                        &mut self.category_filter,
                        &self.view.categories,
                        Some(total),
                        favourite_count,
                        recent_count,
                        self.reveal_live && !self.view.indices.is_empty(),
                        ItemKind::Live,
                        &self.locks,
                        self.focus_next == Some(FocusTarget::Category),
                    );
                    if self.focus_next == Some(FocusTarget::Category) {
                        self.focus_next = None;
                    }
                    self.left_to_section_pill(ui);
                });
        } else if fav_screen {
            let (live_n, movie_n, series_n) = self.favorite_counts();
            if self.playing_live_channel() && self.player.layout() == PlayerLayout::Preview {
                egui::SidePanel::right("preview_pane")
                    .exact_width(screen_w * 0.42)
                    .resizable(false)
                    .frame(egui::Frame::new().fill(Color32::from_rgb(8, 10, 18)).inner_margin(10.0))
                    .show(ctx, |ui| {
                        let width = ui.available_width();
                        let preview_h = width * 9.0 / 16.0;
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(width, preview_h), Sense::click());
                        nav::ring(ui, &response);
                        preview_slot = Some(rect);
                        if let Some(note) = self.full_note.as_ref().filter(|_| !self.player.is_playing()) {
                            ui.painter().rect_filled(rect, 8.0, theme::SURFACE_RAISED);
                            let galley = ui.painter().layout(note.clone(), egui::FontId::proportional(15.0), TEXT_MUTED, rect.width() - 48.0);
                            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, TEXT_MUTED);
                        }
                        if response.clicked() {
                            self.select_live_player();
                        }
                        ui.add_space(8.0);
                        if let Some(title) = self.now_playing.clone() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&title).strong().color(TEXT).size(19.0));
                                if let Some(item_id) = self
                                    .playing_live_item()
                                    .or_else(|| self.catalog.iter().find(|item| item.title == title && item.kind == ItemKind::Live))
                                    .map(|item| item.id.clone())
                                {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let selected = self.favorites.contains(&item_id);
                                        if mark_button(ui, "Favorites", selected).clicked() {
                                            toggle_mark(&mut self.favorites, &item_id);
                                            self.store_favorites();
                                        }
                                        self.show_lock_button(ui, &item_id);
                                    });
                                }
                            });
                        }
                    });
            }
            egui::SidePanel::left("categories")
                .exact_width(268.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(PANEL).inner_margin(8.0))
                .show(ctx, |ui| {
                    catalog_view::show_favourite_sections(
                        ui,
                        &mut self.category_filter,
                        live_n,
                        movie_n,
                        series_n,
                    );
                });
        } else if catch_screen {
            let (movie_n, series_n) = self.catch_counts();
            egui::SidePanel::left("categories")
                .exact_width(268.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(PANEL).inner_margin(8.0))
                .show(ctx, |ui| {
                    let channels = self.view.distinct.len();
                    catalog_view::show_catch_sections(ui, &mut self.category_filter, movie_n, series_n, channels);
                });
        } else if vod_browse {
            // Two columns: categories a quarter, titles the rest.
            egui::SidePanel::left("categories")
                .exact_width(screen_w * 0.25)
                // A resizable edge takes focus, invisibly, on Right from a category.
                .resizable(false)
                .frame(egui::Frame::new().fill(PANEL).inner_margin(8.0))
                .show(ctx, |ui| {
                    let total = (!self.section_partial()).then_some(self.view.distinct.len());
                    catalog_view::show_category_rail(
                        ui,
                        &mut self.category_search,
                        &mut self.category_filter,
                        &self.view.categories,
                        total,
                        favourite_count,
                        recent_count,
                        false,
                        if self.section == Section::Series { ItemKind::Series } else { ItemKind::Movie },
                        &self.locks,
                        self.focus_next == Some(FocusTarget::Category),
                    );
                    if self.focus_next == Some(FocusTarget::Category) {
                        self.focus_next = None;
                    }
                    self.left_to_section_pill(ui);
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(PANEL).inner_margin(12.0))
            .show(ctx, |ui| {
                if self.change_playlist {
                    self.ui_change_playlist(ui);
                } else if let Some(item) = self.detail.clone() {
                    self.ui_detail(ui, &item);
                } else if guide_open {
                    self.ui_tv_guide(ui);
                } else {
                    match self.section {
                        Section::Home => self.ui_home(ui),
                        Section::Playlists => self.ui_change_playlist(ui),
                        Section::Settings => self.ui_settings(ui),
                        Section::Favorites => self.ui_favourites(ui),
                        Section::CatchUp => self.ui_catchup(ui),
                        _ => self.ui_browse_channels(ui),
                    }
                }
            });
        }

        if self.player.is_playing() && self.player.layout() == PlayerLayout::Preview {
            if let Some(rect) = preview_slot {
                player_rect = Some(rect);
            }
        }

        if self.modal == Modal::PinPrompt {
            self.draft.pin_wait = self.pin_attempts.remaining_secs();
            if self.draft.pin_wait > 0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        let history_lines = self.history_popup_lines();
        let sync_view = self.sync.view(&self.persist);
        let backup_view = settings::BackupView {
            days: self.backup_found.iter().map(|found| self.persist.date_format.show(&found.day)).collect(),
            found: self.backup_found.clone(),
            folder: backups::folder().display().to_string(),
            status: self.backup_status.clone(),
            busy: self.backup_rx.is_some(),
        };
        let action = settings::overlay(
            ctx,
            &self.modal,
            &mut self.draft,
            &self.original_draft,
            &history_lines,
            &sync_view,
            &backup_view,
        );
        match action {
            ModalAction::None => {}
            ModalAction::Backup(action) => self.run_backup_action(action, ctx),
            ModalAction::Sync(action) => self.run_sync_action(action),
            ModalAction::Dismiss => {
                self.modal = match self.modal {
                    Modal::ConfirmDelete {
                        index,
                        from_edit: true,
                    } => Modal::EditPlaylist(index),
                    Modal::ConfirmClearHistory(kind) => Modal::ClearHistory(kind),
                    Modal::HubSettings => Modal::Sync,
                    _ => Modal::None,
                };
                self.pin_after = None;
            }
            ModalAction::RequestClear => {
                if let Modal::ClearHistory(kind) = self.modal {
                    self.modal = Modal::ConfirmClearHistory(kind);
                }
            }
            ModalAction::RequestDelete => {
                if let Modal::EditPlaylist(index) = self.modal {
                    if self.draft.playlist_name.trim().is_empty() {
                        if let Some(playlist) = self.persist.playlists.get(index) {
                            self.draft.playlist_name = playlist.name.clone();
                        }
                    }
                    self.modal = Modal::ConfirmDelete {
                        index,
                        from_edit: true,
                    };
                }
            }
            ModalAction::Save => self.apply_modal_save(),
            ModalAction::Tab(next) => {
                // A tab keeps the changes made on the one it leaves.
                if matches!(self.modal, Modal::OrderHide(_)) {
                    if self.draft != self.original_draft {
                        self.apply_modal_save();
                    }
                    self.open_modal(next);
                } else {
                    self.modal = next;
                }
            }
            ModalAction::SelectAll => {
                let all_hidden = self.draft.categories.iter().all(|c| c.hidden);
                for c in &mut self.draft.categories {
                    c.hidden = !all_hidden;
                }
            }
        }

        if self.player.take_exit_monitor() {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        match take_resume(ctx, self.resume_prompt.as_ref()) {
            ResumePick::Resume => {
                if let Some(prompt) = self.resume_prompt.take() {
                    let start = prompt.start_at;
                    self.start_watch(prompt.playing, start);
                }
            }
            ResumePick::Restart => {
                if let Some(prompt) = self.resume_prompt.take() {
                    if let Some(entry) = self.persist.watch_history.iter_mut().find(|entry| entry.id == prompt.playing.watch_id) {
                        entry.position_secs = 0.0;
                    }
                    self.save();
                    self.start_watch(prompt.playing, 0.0);
                }
            }
            ResumePick::Watched => {
                if let Some(prompt) = self.resume_prompt.take() {
                    self.mark_prompt_watched(&prompt.playing);
                }
            }
            ResumePick::Dismiss => self.resume_prompt = None,
            ResumePick::Wait => {}
        }
        self.player.set_step_controls(self.playing.is_some());
        // A dialog, or a channel's info, hides the video, which would otherwise sit over it.
        self.player.set_covered(self.modal.is_open() || self.connections_full.is_some());
        // Whatever stopped playing lets its connection go.
        if !self.player.is_playing() && self.streams.holding() {
            self.streams.end();
        }
        self.player.sync(ctx, frame, player_rect, ui_zoom);
        nav::steer_in_window(ctx);
        // A scheduled update happens behind what is on screen, with no spinner over it.
        if self.loading_playlist && !self.quiet_load {
            show_thinking(ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save();
        self.player.stop();
    }
}

impl OpenIptvApp {
    fn go_browse(&mut self, ctx: &egui::Context, section: Section, mode: ViewMode) {
        if section == Section::Home {
            self.go_home(ctx);
            return;
        }
        if self.player.is_playing() {
            self.stop_playback(ctx);
        }
        if section == Section::Live {
            self.enter_live(ctx);
            return;
        }
        self.live_preview_due = None;
        self.section = section;
        self.view_mode = mode;
        self.category_filter = None;
        self.pick_category = true;
        self.category_search.clear();
        self.find = self.query.trim().to_string();
        self.genre = None;
        self.choosing_genre = false;
        self.detail = None;
        self.change_playlist = false;
        self.player.set_layout(PlayerLayout::Preview);
    }

    fn clear_search(&mut self) {
        self.query.clear();
        self.find.clear();
        self.category_search.clear();
        self.home_found = None;
        self.home_search_focus = None;
    }

    /// What Home's search found, worked out again only when the text or the list changes.
    fn found_sections(&mut self) -> &[openiptv_core::browse::SectionMatches] {
        let key = HomeSearchKey {
            generation: self.catalog_generation,
            query: self.query.clone(),
            stamps: [ItemKind::Live, ItemKind::Movie, ItemKind::Series].map(|kind| prefs_stamp(prefs_for(&self.persist, kind))),
        };
        if self.home_found.as_ref().map(|(known, _)| known) != Some(&key) {
            let found = openiptv_core::browse::section_matches(&self.catalog, &self.query, |kind, group| {
                self.persist.category_hidden(kind, group)
            });
            self.home_found = Some((key, found));
        }
        self.home_found.as_ref().map_or(&[], |(_, found)| found.as_slice())
    }

    /// The sections holding what was typed into Home's search. Choosing one opens it with the
    /// text still in place, so it is already filtered.
    fn ui_home_search(&mut self, ctx: &egui::Context, field: &egui::Response) {
        if self.query.trim().is_empty() || self.modal.is_open() {
            return;
        }
        let wanted = self.home_search_focus.take();
        if wanted == Some(-1) {
            field.request_focus();
        }
        let loading = self.loading_playlist;
        let titles_note = self.lazy_note();
        let query = self.query.trim().to_string();
        let rows: Vec<(Section, &str, ViewMode, usize)> = self
            .found_sections()
            .iter()
            .filter(|section| section.count > 0)
            .filter_map(|section| {
                let (_, target, label, mode) = SEARCH_SECTIONS.iter().find(|(kind, ..)| *kind == section.kind)?;
                Some((*target, *label, *mode, section.count))
            })
            .collect();
        let mut open = None;
        let mut responses = Vec::new();
        egui::Area::new(egui::Id::new("home-search-found"))
            .order(egui::Order::Foreground)
            // The response is the text inside the pill, which is 320 wide with 14 of margin.
            .fixed_pos(egui::pos2(field.rect.right() + 14.0 - 320.0, field.rect.bottom() + 12.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, theme::CARD_EDGE))
                    .corner_radius(10)
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.set_width(306.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if rows.is_empty() && titles_note.is_none() {
                            let note = if loading { "Loading playlist...".to_string() } else { tf!("Nothing matches \"{query}\".", query) };
                            ui.add(egui::Label::new(RichText::new(note).color(TEXT_MUTED).size(14.0)).wrap());
                        }
                        for (index, (section, label, mode, count)) in rows.iter().enumerate() {
                            let row = catalog_view::found_row(ui, label, label, *count);
                            if wanted == Some(index as isize) {
                                row.request_focus();
                            }
                            if nav::activate(&row) {
                                open = Some((*section, *mode));
                            }
                            responses.push(row);
                        }
                        if let Some(note) = &titles_note {
                            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                                ui.add(egui::Label::new(RichText::new(note).color(TEXT_MUTED).size(14.0)).wrap());
                            });
                        }
                    });
            });
        let (down, up, enter) = ctx.input(|input| {
            (input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::ArrowUp), input.key_pressed(egui::Key::Enter))
        });
        let last = responses.len() as isize - 1;
        let mut next = None;
        if last >= 0 && (field.has_focus() && down || field.lost_focus() && enter) {
            next = Some(0);
        }
        if let Some(at) = responses.iter().position(egui::Response::has_focus) {
            let at = at as isize;
            if down {
                next = Some((at + 1).min(last));
            } else if up {
                next = Some(at - 1);
            }
        }
        if next.is_some() {
            self.home_search_focus = next;
            ctx.request_repaint();
        }
        if let Some((section, mode)) = open {
            self.home_search_focus = None;
            self.go_browse(ctx, section, mode);
        }
    }

    fn ui_top_bar(&mut self, ctx: &egui::Context, browse: bool) {
        let home = self.section == Section::Home && self.detail.is_none() && !self.change_playlist;
        let mut home_field = None;
        let show_search = self.section == Section::Home || browse;
        let title = if let Some(item) = &self.detail {
            match item.kind {
                ItemKind::Movie => Some("Movie Details"),
                ItemKind::Series => Some("Series Details"),
                ItemKind::Live => None,
            }
        } else if self.change_playlist || self.section == Section::Playlists {
            Some("Change Playlist")
        } else if self.section == Section::Settings {
            Some("Settings")
        } else {
            None
        };
        let logo_height = if home { 40.0 * 2.5 } else { 80.0 };
        egui::TopBottomPanel::top("chrome")
            .exact_height(logo_height + 20.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if !home {
                        let back_blocked = self.modal.sticky();
                        let clicked = ui
                            .add_enabled_ui(!back_blocked, back_button)
                            .inner
                            .clicked();
                        if clicked {
                            if self.detail.is_some() {
                                self.detail = None;
                            } else if self.change_playlist {
                                self.change_playlist = false;
                                self.section = Section::Settings;
                            } else if matches!(self.section, Section::Settings | Section::Playlists) {
                                self.close_page(ctx);
                            } else {
                                self.go_home(ctx);
                            }
                        }
                        ui.add_space(8.0);
                        // The drawing's own height in the 80-point square it used to fill, now
                        // without the empty margin round it (#72).
                        assets::show_mark(ui, 48.0);
                        if let Some(title) = title {
                            ui.label(RichText::plain(format!("|  {}", tr(title))).size(18.0).color(TEXT));
                        }
                    } else {
                        ui.add_space(12.0);
                        assets::show_logo(ui, logo_height);
                    }
                    if browse {
                        ui.add_space(12.0);
                        for (label, section, mode, width) in [
                            ("LiveTV", Section::Live, ViewMode::List, 92.0),
                            ("Movies", Section::Movies, ViewMode::Grid, 92.0),
                            ("Series", Section::Series, ViewMode::Grid, 92.0),
                        ] {
                            let pill = ui.add_sized_fit(
                                [width, 34.0],
                                || theme::pill_button(label, self.section == section),
                            );
                            self.focus_if(FocusTarget::Pill(section), &pill);
                            // Down goes to the category in use, not whatever sits below the button.
                            if matches!(self.section, Section::Live | Section::Movies | Section::Series) {
                                nav::steered(&pill);
                                if nav::take_step(&pill, egui::Vec2::DOWN) {
                                    self.focus_next = Some(FocusTarget::Category);
                                }
                            }
                            nav::pill_ring(ui, &pill);
                            if pill.clicked() {
                                self.go_browse(ctx, section, mode);
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // The Sync Hub's profile open now, at the far right of every screen.
                        // Pressing it shows the profile list.
                        if let Some(profile) = core_profiles::current(&self.persist).cloned() {
                            if profile_button(ui, &profile).on_hover_text(tf!("{name}: switch profile", name = profile.name)).clicked() {
                                self.go_home(ctx);
                                self.send_profile();
                                core_profiles::switch(&mut self.persist);
                                self.profile_pick = ProfilePick::default();
                            }
                        }
                        // Only the three sections have the playlist button. Home has its own tile.
                        if browse && matches!(self.section, Section::Live | Section::Movies | Section::Series) {
                            let playlists = circle_icon_button(ui, "Playlist");
                            self.focus_if(FocusTarget::Playlists, &playlists);
                            if playlists.clicked() {
                                self.return_to = Some((self.section, FocusTarget::Playlists));
                                self.open_playlists(ctx);
                            }
                        }
                        if show_search {
                            let settings = ui.add_sized_fit([36.0, 36.0], || theme::icon_button("⚙"));
                            self.focus_if(FocusTarget::Settings, &settings);
                            nav::pill_ring(ui, &settings);
                            if settings.clicked() {
                                self.return_to = Some((self.section, FocusTarget::Settings));
                                self.live_preview_due = None;
                                self.stop_playback(ctx);
                                self.section = Section::Settings;
                                self.change_playlist = false;
                                self.detail = None;
                            }
                            // Movies and Series have their own Find field above their list instead.
                            let finding = browse && matches!(self.section, Section::Movies | Section::Series);
                            let had_text = !self.query.trim().is_empty();
                            let search = if finding {
                                None
                            } else {
                                let field = theme::rounded_text_field(ui, &mut self.query, 320.0, "Search", false, true);
                                nav::note_typing(ui, &field);
                                Some(field)
                            };
                            let has_text = !self.query.trim().is_empty();
                            if browse && !finding && had_text != has_text {
                                // Starting looks through the whole section. Clearing goes back to how a section opens.
                                self.category_filter = None;
                                self.pick_category = !has_text;
                            }
                            if home {
                                home_field = search;
                            }
                        }
                    });
                });
            });
        if let Some(field) = home_field {
            self.ui_home_search(ctx, &field);
        }
    }

    fn ui_home(&mut self, ui: &mut egui::Ui) {
        // A new install, or one whose playlists were all removed: asked once a launch (#75).
        if !self.first_playlist_asked && !self.modal.is_open() && self.persist.only_demo() {
            self.first_playlist_asked = true;
            self.open_modal(Modal::FirstPlaylist);
        }
        let w = ui.available_width();
        let avail_h = ui.available_height();
        let gap = (w * 0.02).clamp(14.0, 24.0);
        let card = ((w - gap * 2.0) / 3.0).clamp(200.0, 340.0);
        let movies_h = card * 0.92;
        let icon = card * 0.42;
        let pill_h = (card * 0.16).clamp(46.0, 58.0);
        let live_h = movies_h + gap + pill_h;
        let group_w = card * 3.0 + gap * 2.0;
        // Catch Up's Continue Watching holds something: a star on its bar says so (#33). The TV
        // archive does not count.
        let resumable = !self.loading_playlist && !self.continue_cards(1).is_empty();
        let side = ((w - group_w) * 0.5).max(0.0);
        let failed = self.load_failed.clone();
        let note = (if self.update_failed { Some(UPDATE_FAILED) } else { None })
            .or(self.sync.notice())
            .map(str::to_string);
        // The note fits the space already there, so it does not move the cards when it appears.
        let footer_h = 56.0 + if failed.is_some() { 64.0 } else { 0.0 };
        ui.add_space(((avail_h - live_h - footer_h) * 0.5).max(8.0));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(side);
                let live = home_card(ui, "LiveTV", "LiveTV", egui::vec2(card, live_h), icon);
                self.focus_if(FocusTarget::Tile(Section::Live), &live);
                nav::claim(&live);
                // Right goes to Movies beside its top, not the bar beside its foot.
                nav::steered(&live);
                if live.clicked() {
                    self.clear_search();
                    self.enter_live(ui.ctx());
                }
                ui.add_space(gap);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let movies = home_card(ui, "Movies", "Movies", egui::vec2(card, movies_h), icon);
                        self.focus_if(FocusTarget::Tile(Section::Movies), &movies);
                        if movies.clicked() {
                            self.clear_search();
                            self.category_filter = None;
                            self.pick_category = true;
                            self.section = Section::Movies;
                            self.view_mode = ViewMode::Grid;
                        }
                        ui.add_space(gap);
                        let series = home_card(ui, "Series", "Series", egui::vec2(card, movies_h), icon);
                        self.focus_if(FocusTarget::Tile(Section::Series), &series);
                        if series.clicked() {
                            self.clear_search();
                            self.category_filter = None;
                            self.pick_category = true;
                            self.section = Section::Series;
                            self.view_mode = ViewMode::Grid;
                        }
                    });
                    ui.add_space(gap);
                    let pill_w = (card * 2.0 - gap) / 3.0;
                    let pill = egui::vec2(pill_w, pill_h);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let playlists = home_bar(ui, "Playlist", "Playlists", pill, pill_h * 0.42);
                        self.focus_if(FocusTarget::Tile(Section::Playlists), &playlists);
                        if playlists.clicked() {
                            self.return_to = Some((Section::Home, FocusTarget::Tile(Section::Playlists)));
                            self.clear_search();
                            self.open_playlists(ui.ctx());
                        }
                        ui.add_space(gap);
                        let catch_up = home_bar(ui, "Catchup", "Catch Up", pill, pill_h * 0.42);
                        if resumable {
                            ui.painter().text(
                                catch_up.rect.right_top() + egui::vec2(-12.0, 8.0),
                                egui::Align2::RIGHT_TOP,
                                "★",
                                egui::FontId::proportional(18.0),
                                Color32::from_rgb(0xF5, 0xC5, 0x18),
                            );
                        }
                        self.focus_if(FocusTarget::Tile(Section::CatchUp), &catch_up);
                        if catch_up.clicked() {
                            self.clear_search();
                            self.category_filter = None;
                            self.detail = None;
                            self.section = Section::CatchUp;
                            self.view_mode = ViewMode::List;
                        }
                        ui.add_space(gap);
                        let favourites = home_bar(ui, "Favorites", "Favourites", pill, pill_h * 0.42);
                        self.focus_if(FocusTarget::Tile(Section::Favorites), &favourites);
                        if favourites.clicked() {
                            self.clear_search();
                            self.category_filter = None;
                            self.detail = None;
                            self.section = Section::Favorites;
                            self.view_mode = ViewMode::Grid;
                        }
                    });
                });
            });
        });

        let name = self
            .active_playlist()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "None".into());
        let expires = self
            .active_playlist()
            .and_then(|p| p.expires.as_deref().map(|expires| self.persist.date_format.show(expires)))
            .unwrap_or_else(|| "Unknown".into());
        let mut retry = false;
        let twenty_four = self.persist.time_format_24h;
        let date_format = self.persist.date_format;
        self.check_app_update(false);
        let update = self.app_update.clone();
        let mut open_update = None;
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.add_space(18.0);
            home_footer(ui, &name, &expires, twenty_four, date_format);
            ui.add_space(6.0);
            // A newer release above the version, as on Settings (#73). It opens the release's page.
            if let Some((version, page)) = &update {
                let button = ui.add(
                    egui::Button::new(RichText::new(tf!("Update to {version}", version)).color(Color32::WHITE).size(14.0))
                        .fill(theme::TEAL)
                        .corner_radius(8)
                        .min_size(egui::vec2(140.0, 30.0)),
                );
                nav::ring(ui, &button);
                if button.clicked() {
                    open_update = Some(page.clone());
                }
                ui.add_space(6.0);
            }
            if failed.is_some() {
                let button = ui.add_sized_fit([120.0, 32.0], || theme::nav_button("Try again", false));
                nav::ring(ui, &button);
                retry = button.clicked();
                ui.add_space(4.0);
            }
            if let Some(failed) = &failed {
                ui.add(egui::Label::new(RichText::new(failed).color(theme::PROBLEM).size(15.0)).truncate());
            } else if let Some(note) = &note {
                ui.add(egui::Label::new(RichText::new(note).color(TEXT_MUTED).size(15.0)).truncate());
            }
        });
        if retry {
            self.load_active();
        }
        if let Some(page) = open_update {
            crate::sync_host::open_in_browser(&page);
        }
    }

    /// Above Movies' and Series' list: posters or rows, the order, and Find, in the list's own
    /// column so the category column beside it does not move.
    fn ui_vod_toolbar(&mut self, ui: &mut egui::Ui, ordered: bool, genres: &[String], finding_genres: usize) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if catalog_view::view_toggle(ui, self.persist.posters_as_list).clicked() {
                self.persist.posters_as_list = !self.persist.posters_as_list;
                self.save();
            }
            // Favourites and Recently Viewed keep their own order.
            if ordered {
                if catalog_view::order_button(ui, self.persist.title_order.label(), self.choosing_order).clicked() {
                    self.choosing_order = !self.choosing_order;
                }
                if self.choosing_order {
                    for order in catalog_view::TitleOrder::ALL {
                        let choice = ui.add_sized_fit([84.0, 32.0], || theme::pill_button(order.label(), order == self.persist.title_order));
                        nav::pill_ring(ui, &choice);
                        if choice.clicked() {
                            self.persist.title_order = order;
                            self.choosing_order = false;
                            catalog_view::start_at_top(ui.ctx());
                            self.save();
                        }
                    }
                }
                // The Genre choice follows the order (#78), once any title here has a genre.
                if !genres.is_empty() || self.genre.is_some() {
                    let label = self.genre.clone().unwrap_or_else(|| "All Genres".into());
                    if catalog_view::genre_button(ui, &label, self.choosing_genre).clicked() {
                        self.choosing_genre = !self.choosing_genre;
                        self.choosing_order = false;
                    }
                }
            }
            let hint = if self.section == Section::Movies { "Find a Movie" } else { "Find a Series" };
            let before = self.find.clone();
            let width = ui.available_width().clamp(160.0, 320.0);
            let field = theme::rounded_text_field(ui, &mut self.find, width, hint, false, true);
            nav::note_typing(ui, &field);
            // Typing here ends a search begun on Home, and looks only in the category on screen.
            if self.find != before && !self.query.is_empty() {
                self.query.clear();
                self.home_found = None;
            }
        });
        if ordered && self.choosing_genre {
            ui.add_space(6.0);
            let mut chosen = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                ui.spacing_mut().button_padding = egui::vec2(14.0, 4.0);
                let all = ui.add(theme::pill_button("All Genres", self.genre.is_none()).min_size(egui::vec2(84.0, 32.0)));
                nav::pill_ring(ui, &all);
                if all.clicked() {
                    chosen = Some(None);
                }
                // A genre chosen in another category stays listed, so it can be changed here.
                let mut names = genres.to_vec();
                if let Some(genre) = self.genre.as_ref().filter(|genre| !openiptv_core::genres::has_genre(genres, genre)) {
                    names.insert(0, genre.clone());
                }
                for name in names {
                    let selected = self.genre.as_deref().is_some_and(|genre| genre.eq_ignore_ascii_case(&name));
                    let choice = ui.add(theme::pill_button(&name, selected).min_size(egui::vec2(84.0, 32.0)));
                    nav::pill_ring(ui, &choice);
                    if choice.clicked() {
                        chosen = Some(Some(name));
                    }
                }
            });
            if finding_genres > 0 {
                ui.label(RichText::new(tf!("Finding genres on TMDB, {finding_genres} left", finding_genres)).color(TEXT_MUTED).size(13.0));
            }
            if let Some(genre) = chosen {
                self.genre = genre;
                self.choosing_genre = false;
                catalog_view::start_at_top(ui.ctx());
            }
        }
        ui.add_space(8.0);
    }

    /// The genres among the category's titles, after Find, and asks TMDB for its movies' (#78).
    fn category_genres(&mut self, ctx: &egui::Context) -> (Vec<String>, usize) {
        let find = openiptv_core::browse::search_key(&self.find);
        let listed: Vec<usize> = self
            .category_indices()
            .into_iter()
            .filter(|index| find.is_empty() || self.catalog.get(*index).is_some_and(|item| openiptv_core::browse::title_matches(&item.title, &find)))
            .collect();
        if self.section == Section::Movies {
            let wanted: Vec<&CatalogItem> = listed.iter().filter_map(|index| self.catalog.get(*index)).collect();
            let key: Vec<&str> = wanted.iter().take(3).map(|item| item.id.as_str()).collect();
            let key = format!("{}|{:?}|{}", wanted.len(), key, self.movie_genres.has_key());
            // Asked again only when the list changes, so the queue keeps its order meanwhile.
            if self.genres_wanted != key {
                self.genres_wanted = key;
                self.movie_genres.want(wanted);
            }
        }
        let known: Vec<Vec<String>> = listed.iter().filter_map(|index| self.catalog.get(*index)).filter_map(|item| self.movie_genres.genres_of(item)).collect();
        let waiting = if self.section == Section::Movies { self.movie_genres.waiting() } else { 0 };
        if waiting > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        (openiptv_core::genres::genre_names(known.iter().map(Vec::as_slice)), waiting)
    }

    fn ui_browse_channels(&mut self, ui: &mut egui::Ui) {
        let vod = matches!(self.section, Section::Movies | Section::Series);
        let saved_list = self.saved_list();
        let (genres, finding_genres) = if vod && !saved_list { self.category_genres(ui.ctx()) } else { (Vec::new(), 0) };
        if vod {
            self.ui_vod_toolbar(ui, !saved_list, &genres, finding_genres);
        }
        let mut indices = self.visible_indices();
        if vod && !saved_list {
            let catalog = &self.catalog;
            catalog_view::order_titles(&mut indices, self.persist.title_order, |&index| {
                let item = &catalog[index];
                (item.title.as_str(), item.added, item.rating)
            });
        }
        let finding = vod && !self.find.trim().is_empty();
        if indices.is_empty() && vod && !saved_list && self.lazy_note().is_none() {
            if let Some(genre) = &self.genre {
                ui.add_space(12.0);
                let note = if finding_genres > 0 { tf!("Finding {genre} titles here.", genre) } else { tf!("Nothing here is {genre}.", genre) };
                ui.label(RichText::new(note).color(TEXT_MUTED).size(16.0));
                return;
            }
        }
        if indices.is_empty() && !saved_list {
            if let Some(note) = self.lazy_note() {
                ui.add_space(12.0);
                ui.label(RichText::new(note).color(TEXT_MUTED).size(16.0));
                return;
            }
        }
        if indices.is_empty() && (finding || !self.query.trim().is_empty()) {
            ui.add_space(12.0);
            let text = if finding { self.find.trim() } else { self.query.trim() };
            let note = tf!("Nothing here matches \"{text}\".", text);
            ui.label(RichText::new(note).color(TEXT_MUTED).size(16.0));
            return;
        }
        // An empty saved list says what it is, as on the TV.
        let empty = match self.category_filter.as_deref() {
            _ if !indices.is_empty() => None,
            Some(catalog_view::RECENTLY_VIEWED) => Some("Nothing watched here yet."),
            Some(catalog_view::FAVOURITES) => Some("No favourites here yet."),
            _ => None,
        };
        if let Some(note) = empty {
            ui.add_space(12.0);
            ui.label(RichText::new(note).color(TEXT_MUTED).size(16.0));
            return;
        }
        let kind = match self.section {
            Section::Live => Some(ItemKind::Live),
            Section::Movies => Some(ItemKind::Movie),
            Section::Series => Some(ItemKind::Series),
            _ => None,
        };
        // The guide for every channel listed here, above the channels.
        if self.section == Section::Live && !indices.is_empty() {
            let open = ui.add_sized_fit([ui.available_width(), 32.0], || theme::nav_button("TV Guide", false));
            nav::ring(ui, &open);
            if open.clicked() {
                let heading = match self.category_filter.as_deref() {
                    Some(catalog_view::FAVOURITES) => "Favourites".to_string(),
                    Some(catalog_view::RECENTLY_VIEWED) => "Recently Viewed".to_string(),
                    Some(name) => name.to_string(),
                    None => "All".to_string(),
                };
                let showing = self.playing_live_item().map(|item| item.id.clone());
                let row = showing.and_then(|id| indices.iter().position(|&index| self.catalog[index].id == id)).unwrap_or(0);
                self.tv_guide = Some(tv_guide::TvGuide::new(heading, indices.clone(), row));
                // The preview has no place beside the guide, so it stops rather than play unseen.
                if self.player.is_playing() && self.player.layout() == PlayerLayout::Preview {
                    let ctx = ui.ctx().clone();
                    self.stop_playback(&ctx);
                }
                // Nothing on the page keeps the highlight under the guide.
                if let Some(focused) = ui.ctx().memory(|memory| memory.focused()) {
                    ui.ctx().memory_mut(|memory| memory.surrender_focus(focused));
                }
                return;
            }
            ui.add_space(6.0);
        }
        if let (Some(kind), Some(catalog_view::RECENTLY_VIEWED)) = (kind, self.category_filter.as_deref()) {
            if !indices.is_empty() && self.clear_recent_bar(ui) {
                self.persist.clear_recent(kind);
                self.save();
                return;
            }
        }
        let favourites = kind.is_some() && self.category_filter.as_deref() == Some(catalog_view::FAVOURITES) && self.find.trim().is_empty();
        let mut moved: catalog_view::FavouriteMove = None;
        match self.section {
            Section::Live | Section::CatchUp => {
                let list_key = self.category_filter.clone().unwrap_or_default();
                let category_changed = self.section == Section::Live && self.live_list_key != list_key;
                let reveal = self.section == Section::Live
                    && !indices.is_empty()
                    && (self.reveal_live || category_changed);
                if reveal && category_changed {
                    self.live_list_key = list_key;
                }
                if let Some(item) = catalog_view::show_numbered_list(
                    ui,
                    &self.catalog,
                    &indices,
                    self.now_playing.as_deref(),
                    reveal,
                    &self.locks,
                    favourites.then_some(&mut moved),
                ) {
                    self.play_preview(&item);
                }
                if reveal {
                    self.reveal_live = false;
                }
            }
            _ => {
                let mut painted = Vec::new();
                let marks = self.poster_marks();
                // Each category starts from its first title.
                let list_key = Some((self.section, self.category_filter.clone()));
                if self.vod_list_key != list_key {
                    self.vod_list_key = list_key;
                    catalog_view::start_at_top(ui.ctx());
                }
                // Movies and series follow the viewer's choice of posters or rows.
                let mode = match self.section {
                    Section::Movies | Section::Series if self.persist.posters_as_list => ViewMode::List,
                    Section::Movies | Section::Series => ViewMode::Grid,
                    _ => self.view_mode,
                };
                if favourites && mode == ViewMode::Grid && indices.len() > 1 {
                    ui.label(RichText::new("Switch to rows with the button beside Find to reorder favourites.").color(TEXT_MUTED).size(14.0));
                    ui.add_space(6.0);
                }
                if let Some(item) = catalog_view::show_catalog(
                    ui,
                    &self.catalog,
                    &indices,
                    mode,
                    &mut painted,
                    &marks,
                    &self.locks,
                    favourites.then_some(&mut moved),
                ) {
                    self.open_detail(item);
                }
                let jobs: Vec<_> = painted
                    .into_iter()
                    .filter_map(|index| {
                        let item = self.catalog.get(index)?;
                        // No artwork lookups for what is locked.
                        if self.locks.blocked(item) {
                            return None;
                        }
                        Some((item.id.clone(), item.title.clone(), item.kind))
                    })
                    .collect();
                for (id, title, kind) in jobs {
                    self.tmdb.request(&id, &title, kind, false, None);
                }
            }
        }
        if let Some((id, step)) = moved {
            let shown: Vec<String> = indices.iter().filter_map(|index| self.catalog.get(*index)).map(|item| item.id.clone()).collect();
            if self.persist.move_favorite(&shown, &id, step) {
                self.save();
            }
        }
    }

    /// Above Recently Viewed: a button that asks, then clears it. True once confirmed. The
    /// question wraps within the column, with Keep, the safe answer, focused first, and either
    /// answer puts focus back on the category, since the buttons go away.
    fn clear_recent_bar(&mut self, ui: &mut egui::Ui) -> bool {
        let mut clear = false;
        if self.clearing_recent {
            ui.add(egui::Label::new(RichText::new("Clear everything in Recently Viewed here?").color(TEXT).size(15.0)).wrap());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let keep = ui.add_sized_fit([90.0, 32.0], || theme::nav_button("Keep", false));
                if nav::window_opens(ui.ctx(), "clear-recent") {
                    keep.request_focus();
                }
                nav::ring(ui, &keep);
                if keep.clicked() {
                    self.clearing_recent = false;
                    self.focus_next = Some(FocusTarget::Category);
                }
                let yes = ui.add_sized_fit([90.0, 32.0], || theme::danger_button("Clear"));
                nav::ring(ui, &yes);
                if yes.clicked() {
                    self.clearing_recent = false;
                    self.focus_next = Some(FocusTarget::Category);
                    clear = true;
                }
            });
        } else {
            // A dustpan and brush, then Clear.
            let ask = ui.add_sized_fit([96.0, 32.0], || theme::nav_button("       Clear", false)).on_hover_text(tr("Clear Recently Viewed"));
            let icon = egui::Rect::from_center_size(ask.rect.left_center() + egui::vec2(24.0, 0.0), egui::vec2(18.0, 18.0));
            assets::show_home_icon(&mut ui.new_child(egui::UiBuilder::new().max_rect(icon)), "Clear", icon.size());
            nav::ring(ui, &ask);
            if ask.clicked() {
                self.clearing_recent = true;
            }
        }
        ui.add_space(6.0);
        clear
    }

    fn apply_artwork(&mut self, art: &tmdb::Artwork) {
        if !art.resolved {
            return;
        }
        if let Some(item) = self.catalog.iter_mut().find(|item| item.id == art.id) {
            if let Some(poster) = &art.poster {
                item.poster = Some(poster.clone());
            }
            if let Some(backdrop) = &art.backdrop {
                item.backdrop = Some(backdrop.clone());
            }
        }
        if let Some(detail) = &mut self.detail {
            if detail.id == art.id {
                if let Some(poster) = &art.poster {
                    detail.poster = Some(poster.clone());
                }
                if let Some(backdrop) = &art.backdrop {
                    detail.backdrop = Some(backdrop.clone());
                }
            }
        }
        if art.cast_ready && self.detail.as_ref().is_some_and(|detail| detail.id == art.id) {
            self.cast = art.cast.clone();
        }
        if let Some(overview) = art.overview.as_ref().filter(|text| !text.trim().is_empty()) {
            self.overviews.insert(art.id.clone(), overview.clone());
        }
    }

    fn active_xtream(&self) -> Option<XtreamAccount> {
        match &self.active_playlist()?.kind {
            PlaylistKind::Xtream(account) => Some(account.clone()),
            _ => None,
        }
    }

    /// Picks the series' first episode not watched to the end, stopped part way or not started,
    /// and brings it into view.
    fn pick_first_unfinished(&mut self) {
        let Some(id) = self.series_guide.item_id.clone() else {
            return;
        };
        let codes: Vec<Vec<&str>> = self
            .series_guide
            .seasons
            .iter()
            .map(|season| season.episodes.iter().map(|episode| episode.code.as_str()).collect())
            .collect();
        let (season, episode) = self.persist.first_unfinished(&id, &codes);
        self.series_guide.season = season;
        self.series_guide.episode = episode;
        self.reveal_episode = true;
    }

    fn ui_detail(&mut self, ui: &mut egui::Ui, item: &CatalogItem) {
        // A series opened again, whose episodes are already here, starts again on the first
        // one not watched, as it does when they first arrive. Not when coming back from one.
        let pass = ui.ctx().cumulative_pass_nr();
        let reopened = pass > self.detail_drawn + 1;
        self.detail_drawn = pass;
        // The page opens on Play, its word showing, as on a TV (#68).
        let focus_play = reopened && self.episode_started.is_none();
        if reopened
            && self.episode_started.is_none()
            && self.pending_episode.is_none()
            && !self.series_guide.loading
            && self.series_guide.item_id.as_deref() == Some(item.id.as_str())
        {
            self.pick_first_unfinished();
        }
        // Back from an episode: focus what started it, or the next episode once it was finished,
        // which Up next may have played on from (#52).
        if self.playing.is_none() && self.resume_prompt.is_none() {
            if let Some((from_tile, watch_id)) = self.episode_started.take() {
                if self.persist.is_completed(&watch_id) && self.resumable(&watch_id).is_none() {
                    self.pick_first_unfinished();
                }
                self.episode_focus_back = Some(from_tile);
            }
        }
        self.series_guide.ensure(item, self.active_xtream(), &tmdb::effective_key(&self.persist.tmdb_api_key));
        self.movie_guide.ensure(item, self.active_xtream());
        self.movie_guide.poll();
        // TMDB is asked once the panel has answered, with the panel's id for the title when it
        // gives one. Without it, TMDB is searched by the title.
        let (panel_loading, panel_id) = match item.kind {
            ItemKind::Movie => (self.movie_guide.loading, self.movie_guide.info.tmdb_id),
            ItemKind::Series => (self.series_guide.loading, self.series_guide.tmdb_id),
            ItemKind::Live => (false, None),
        };
        if !panel_loading {
            self.tmdb.request(&item.id, &item.title, item.kind, true, panel_id);
        }
        if self.movie_guide.loading {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        // TMDB's backdrop first, then the panel's.
        let panel_backdrop = match item.kind {
            ItemKind::Series if self.series_guide.item_id.as_deref() == Some(item.id.as_str()) => self.series_guide.backdrop.clone(),
            ItemKind::Movie if self.movie_guide.item_id.as_deref() == Some(item.id.as_str()) => self.movie_guide.info.backdrop.clone(),
            _ => None,
        };
        if let Some(url) = item.backdrop.clone().or(panel_backdrop).as_deref() {
            catalog_view::paint_backdrop(ui, url, ui.max_rect());
        }
        let column_w = (ui.available_width() - 268.0).max(320.0);
        let portal_plot = match item.kind {
            ItemKind::Series => self.series_guide.plot.clone(),
            ItemKind::Movie => self.movie_guide.info.plot.clone(),
            ItemKind::Live => String::new(),
        };
        let tmdb_plot = self.overviews.get(&item.id).cloned().unwrap_or_default();
        let mut blurb = catalog_view::short_description(if portal_plot.is_empty() {
            &tmdb_plot
        } else {
            &portal_plot
        });
        // While an episode tile is pointed at, its own information takes the series' place (#43).
        let mut episode_heading = None;
        if item.kind == ItemKind::Series {
            let shown = self.episode_highlight.and_then(|index| {
                self.series_guide.seasons.get(self.series_guide.season)?.episodes.get(index)
            });
            if let Some(episode) = shown {
                episode_heading = Some(if episode.title.is_empty() || episode.title == episode.code {
                    episode.code.clone()
                } else {
                    format!("{} - {}", episode.code, episode.title)
                });
                blurb = if episode.plot.trim().is_empty() {
                    "No description for this episode.".into()
                } else {
                    catalog_view::short_description(&episode.plot)
                };
            }
        }
        // Where the movie, or the episode picked, stopped part way: Play then resumes, with
        // Restart beside it (#66).
        let resume_at = if item.kind == ItemKind::Series {
            self.series_guide
                .selected()
                .and_then(|episode| self.resumable(&format!("{}|{}", item.id, episode.code)))
        } else {
            self.resumable(&item.id)
        }
        .map(|entry| (entry.position_secs, entry.duration_secs));
        let play_word = if resume_at.is_some() { "Resume" } else { "Play" };
        let play_label = self
            .series_guide
            .selected()
            .filter(|_| item.kind == ItemKind::Series)
            .map(|episode| format!("{play_word} - {}", episode.code))
            .unwrap_or_else(|| play_word.into());
        let season_labels: Vec<(usize, u32)> = self
            .series_guide
            .seasons
            .iter()
            .enumerate()
            .map(|(index, season)| (index, season.number))
            .collect();
        let mut season_pick = self.series_guide.season;
        let episode_tiles: Vec<catalog_view::EpisodeTile> = self
            .series_guide
            .seasons
            .get(self.series_guide.season)
            .map(|season| {
                season
                    .episodes
                    .iter()
                    .map(|episode| catalog_view::EpisodeTile {
                        code: episode.code.clone(),
                        title: episode.title.clone(),
                        duration: episode.duration.clone(),
                        image: episode.image.clone(),
                        watched: self.episode_watched(&item.id, &episode.code),
                        continuing: self.resumable(&format!("{}|{}", item.id, episode.code)).is_some(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let episode_pick = self.series_guide.episode;
        let series_loading = self.series_guide.loading;
        let title_genres = self.title_genres(item);
        let mut open_info = false;
        let series_error = self.series_guide.error.clone();
        egui::ScrollArea::vertical()
            .id_salt("title-detail")
            .auto_shrink([false, false])
            .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.add_space(8.0);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(220.0, 320.0), Sense::hover());
                catalog_view::paint_poster(ui, item, rect, 8);
                let poster_done = if item.kind == ItemKind::Series {
                    self.series_complete(&item.id)
                } else {
                    self.is_completed(&item.id)
                };
                if poster_done {
                    catalog_view::paint_watched_mark(ui, rect);
                }
                if self.persist.continuing().contains(&item.id) {
                    catalog_view::paint_continue(ui, rect);
                }
            });
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_width(column_w);
                ui.label(RichText::new(&item.title).size(26.0).strong().color(TEXT));
                // The title's own genres when known (#78), else the category it is listed in.
                let genre_line = if title_genres.is_empty() { item.group.clone() } else { title_genres.join(", ") };
                ui.label(RichText::new(tf!("Genre: {genre_line}", genre_line)).color(TEXT_MUTED));
                // The same room whichever text shows, so the buttons below stay put when the
                // pointer moves from an episode up to them.
                ui.vertical(|ui| {
                    if item.kind == ItemKind::Series {
                        ui.set_min_height(104.0);
                    }
                    if let Some(heading) = &episode_heading {
                        ui.add_space(10.0);
                        ui.label(RichText::new(heading).size(16.0).strong().color(TEXT));
                    }
                    if !blurb.is_empty() {
                        ui.add_space(if episode_heading.is_some() { 4.0 } else { 10.0 });
                        // The text opens everything about the title in a window that scrolls (#79).
                        // The text answers a click, and the link under it the keyboard too.
                        let text = ui.add(egui::Label::new(RichText::new(&blurb).size(15.0).color(TEXT)).sense(Sense::CLICK));
                        let more = ui.add(egui::Label::new(RichText::new("More Information").size(14.0).color(theme::TEAL).underline()).sense(Sense::click()));
                        if text.hovered() || more.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        nav::ring(ui, &more);
                        if text.clicked() || more.clicked() {
                            open_info = true;
                        }
                    }
                });
                // Right under the text (#59 undid #52's lining up with the poster's bottom).
                ui.add_space(16.0);
                let row = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let detail_id = |name: &str| egui::Id::new(("detail-button", name));
                    let play = detail_buttons::reveal_button(ui, detail_id("play"), &play_label, Icon::Play, true, false);
                    nav::claim(&play);
                    if focus_play {
                        play.request_focus();
                    }
                    if self.episode_focus_back == Some(false) {
                        self.episode_focus_back = None;
                        play.request_focus();
                    }
                    // "Restart - S01E02" on a series, as Play names the episode (#66).
                    let restart_label = self
                        .series_guide
                        .selected()
                        .filter(|_| item.kind == ItemKind::Series)
                        .map_or_else(|| "Restart".to_string(), |episode| tf!("Restart - {code}", code = episode.code));
                    let restart = resume_at.map(|_| detail_buttons::reveal_button(ui, detail_id("restart"), &restart_label, Icon::Restart, false, true));
                    // The season stays a drop-down, after Play and Restart, before the icons.
                    if item.kind == ItemKind::Series && !season_labels.is_empty() {
                        let current = season_labels
                            .iter()
                            .find(|(index, _)| *index == season_pick)
                            .map(|(_, number)| tf!("Season {number}", number))
                            .unwrap_or_else(|| "Season".into());
                        theme::season_select(
                            ui,
                            ("series-season", item.id.as_str()),
                            &current,
                            &season_labels,
                            &mut season_pick,
                        );
                    }
                    let start = if play.clicked() {
                        Some(resume_at.unwrap_or_default())
                    } else if restart.is_some_and(|button| button.clicked()) {
                        Some((0.0, resume_at.map_or(0.0, |(_, duration)| duration)))
                    } else {
                        None
                    };
                    if let Some((at, duration)) = start {
                        if item.kind == ItemKind::Series {
                            self.play_selected_episode(item, series_loading, false, Some((at, duration)));
                        } else {
                            self.start_watch(
                                PlayingNow {
                                    watch_id: item.id.clone(),
                                    title: item.title.clone(),
                                    kind: WatchKind::Movie,
                                    parent_id: String::new(),
                                    poster: item.poster.clone(),
                                    position: at,
                                    duration,
                                    ended: false,
                                    url: item.play_url.clone(),
                                    user_agent: item.user_agent.clone(),
                                    referrer: item.referrer.clone(),
                                },
                                at,
                            );
                        }
                    }
                    let watched_on = if item.kind == ItemKind::Series {
                        self.series_page_watched(item)
                    } else {
                        self.is_completed(&item.id)
                    };
                    let watched_label = if watched_on { "Mark Unwatched" } else { "Mark Watched" };
                    if detail_buttons::reveal_button(ui, detail_id("watched"), watched_label, Icon::Eye(watched_on), false, false).clicked() {
                        if item.kind == ItemKind::Series {
                            self.toggle_series_watched(item);
                        } else {
                            self.toggle_movie_watched(item);
                        }
                    }
                    let fav_on = self.favorites.contains(&item.id);
                    if detail_buttons::reveal_button(ui, detail_id("favourite"), "Favourite", Icon::Favourite(fav_on), false, false).clicked() {
                        toggle_mark(&mut self.favorites, &item.id);
                        self.store_favorites();
                    }
                    let locked = self.catalog.iter().any(|listed| listed.id == item.id && self.locks.listed(listed));
                    if detail_buttons::reveal_button(ui, detail_id("lock"), if locked { "Unlock" } else { "Lock" }, Icon::Lock(locked), false, false).clicked() {
                        self.toggle_item_lock(&item.id);
                    }
                    // Whether an episode's end plays the next, or comes back here (#59).
                    if item.kind == ItemKind::Series {
                        let on = self.persist.auto_play_next;
                        let auto = detail_buttons::reveal_button(ui, detail_id("auto-play"), "Auto Play Next", Icon::Check(on), false, false)
                            .on_hover_text(tr("At an episode's end, play the next one after a countdown. Off, the player comes back to this page."));
                        if auto.clicked() {
                            self.persist.auto_play_next = !on;
                            self.save();
                        }
                    }
                    });
                });
                detail_buttons::end_row(ui.ctx(), row.response.rect);
            });
        });
        if item.kind == ItemKind::Series {
            if series_loading {
                ui.add_space(22.0);
                ui.label(RichText::new("Loading episodes…").color(TEXT_MUTED).size(16.0));
            } else if let Some(error) = &series_error {
                ui.add_space(22.0);
                ui.label(RichText::new(error).color(TEXT_MUTED).size(16.0));
            } else {
                let reveal = std::mem::take(&mut self.reveal_episode);
                let focus_tile = self.episode_focus_back == Some(true);
                if focus_tile {
                    self.episode_focus_back = None;
                }
                let pick = catalog_view::show_episodes(ui, &episode_tiles, episode_pick, reveal, focus_tile);
                if pick.highlighted != self.episode_highlight {
                    self.episode_highlight = pick.highlighted;
                    ui.ctx().request_repaint();
                }
                if let Some(index) = pick.picked {
                    self.series_guide.episode = index;
                }
                if pick.play {
                    self.play_selected_episode(item, series_loading, true, None);
                }
                if let Some(code) = pick.toggle_watched.and_then(|index| episode_tiles.get(index)).map(|tile| tile.code.clone()) {
                    self.toggle_episode_watched(item, &code);
                }
            }
        } else if item.kind == ItemKind::Movie {
            // TMDB's cast with pictures first, then the names the panel lists.
            if self.cast.is_empty() && self.movie_guide.item_id.as_deref() == Some(item.id.as_str()) {
                let named: Vec<tmdb::CastCredit> = self
                    .movie_guide
                    .info
                    .cast
                    .iter()
                    .map(|name| tmdb::CastCredit { name: name.clone(), profile: None })
                    .collect();
                catalog_view::show_cast(ui, &named);
            } else {
                catalog_view::show_cast(ui, &self.cast);
            }
        }
            });
        if season_pick != self.series_guide.season {
            self.series_guide.select_season(season_pick);
        }
        if open_info {
            self.open_title_info(item);
        }
    }

    /// The title's own genres: its panel's listing, its details, or TMDB's (#78).
    fn title_genres(&self, item: &CatalogItem) -> Vec<String> {
        let details = match item.kind {
            ItemKind::Movie if self.movie_guide.item_id.as_deref() == Some(item.id.as_str()) => self.movie_guide.info.genres.clone(),
            ItemKind::Series if self.series_guide.item_id.as_deref() == Some(item.id.as_str()) => self.series_guide.genres.clone(),
            _ => Vec::new(),
        };
        if !details.is_empty() {
            return details;
        }
        self.movie_genres.genres_of(item).unwrap_or_default()
    }

    /// Opens the window with everything known about this title (#79).
    fn open_title_info(&mut self, item: &CatalogItem) {
        let (mut facts, plot) = match item.kind {
            ItemKind::Movie if self.movie_guide.item_id.as_deref() == Some(item.id.as_str()) => (self.movie_guide.info.facts.clone(), self.movie_guide.info.plot.clone()),
            ItemKind::Series if self.series_guide.item_id.as_deref() == Some(item.id.as_str()) => (self.series_guide.facts.clone(), self.series_guide.plot.clone()),
            _ => (Vec::new(), String::new()),
        };
        let plot = if plot.trim().is_empty() { self.overviews.get(&item.id).cloned().unwrap_or_default() } else { plot };
        let genres = self.title_genres(item);
        if !facts.iter().any(|fact| fact.label == "Genre") {
            let value = if genres.is_empty() { item.group.clone() } else { genres.join(", ") };
            facts.insert(0, openiptv_core::xtream::Fact { label: "Genre".into(), value });
        }
        if !facts.iter().any(|fact| fact.label == "Cast") && !self.cast.is_empty() {
            let names: Vec<&str> = self.cast.iter().map(|person| person.name.as_str()).collect();
            facts.push(openiptv_core::xtream::Fact { label: "Cast".into(), value: names.join(", ") });
        }
        self.open_modal(Modal::TitleInfo);
        self.draft.info_title = item.title.clone();
        self.draft.info_facts = facts;
        self.draft.info_plot = if plot.trim().is_empty() { "No description for this title.".into() } else { plot };
        self.original_draft = self.draft.clone();
    }

    /// Plays the episode picked on a series page, offering to resume one stopped part way, or
    /// from `start` (where, and the length) when Play or Restart already chose (#66).
    /// `from_tile` is whether its tile started it rather than Play, for focus afterwards (#52).
    fn play_selected_episode(&mut self, item: &CatalogItem, series_loading: bool, from_tile: bool, start: Option<(f64, f64)>) {
        let picked = self.series_guide.selected().map(|episode| {
            (
                episode.play_url.clone(),
                episode.code.clone(),
                episode.image.clone(),
                format!("{} - {}", item.title, episode.code),
            )
        });
        if let Some((url, code, image, title)) = picked {
            self.episode_started = Some((from_tile, format!("{}|{code}", item.id)));
            let playing = PlayingNow {
                watch_id: format!("{}|{code}", item.id),
                title,
                kind: WatchKind::Episode,
                parent_id: item.id.clone(),
                poster: image.or_else(|| item.poster.clone()),
                position: 0.0,
                duration: start.map_or(0.0, |(_, duration)| duration),
                ended: false,
                url,
                user_agent: item.user_agent.clone(),
                referrer: item.referrer.clone(),
            };
            match start {
                Some((at, _)) => self.start_watch(playing, at),
                None => self.offer_or_play(playing),
            }
        } else if series_loading {
            self.status = "Episodes are still loading.".into();
        } else {
            self.status = "This series has no episodes to play.".into();
        }
    }

    fn history_popup_lines(&self) -> Vec<String> {
        match self.modal {
            Modal::ClearHistory(settings::HistoryKind::Channels) => self.channel_history_lines(),
            Modal::ClearHistory(settings::HistoryKind::Movies) => self
                .persist
                .watch_history
                .iter()
                .rev()
                .filter(|entry| entry.kind == WatchKind::Movie && watched_enough(entry))
                .map(history_line)
                .collect(),
            Modal::ClearHistory(settings::HistoryKind::Series) => self
                .persist
                .watch_history
                .iter()
                .rev()
                .filter(|entry| {
                    matches!(entry.kind, WatchKind::Episode | WatchKind::Series) && watched_enough(entry)
                })
                .map(history_line)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn channel_history_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut seen_current = false;
        for entry in self.persist.watch_history.iter().rev() {
            if entry.kind != WatchKind::Channel {
                continue;
            }
            let mut secs = entry.position_secs;
            if self.live_session.as_ref().is_some_and(|session| session.id == entry.id) {
                secs += self
                    .live_session
                    .as_ref()
                    .map(|session| session.started.elapsed().as_secs_f64())
                    .unwrap_or(0.0);
                seen_current = true;
            }
            if secs > 600.0 {
                lines.push(format!("{}    {}", entry.title, watched_label(secs)));
            }
        }
        if !seen_current {
            if let Some(session) = &self.live_session {
                let secs = session.started.elapsed().as_secs_f64();
                if secs > 600.0 {
                    lines.insert(0, format!("{}    {}", session.title, watched_label(secs)));
                }
            }
        }
        lines
    }

    /// The short note over Settings, for two seconds.
    fn show_settings_toast(&mut self, ctx: &egui::Context) {
        let Some((text, since)) = self.settings_toast.clone() else {
            return;
        };
        let age = since.elapsed().as_secs_f32();
        // Two seconds for a short note, longer for a sentence.
        if age > (text.len() as f32 / 20.0).clamp(2.0, 5.0) {
            self.settings_toast = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("settings-toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -72.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(10, 16, 28, 235))
                    .stroke(egui::Stroke::new(1.0_f32, theme::CARD_EDGE))
                    .corner_radius(12)
                    .inner_margin(egui::Margin::symmetric(22, 12))
                    .show(ui, |ui| {
                        ui.set_max_width(screen.width() * 0.6);
                        ui.label(RichText::new(text).color(TEXT).size(16.0));
                    });
            });
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        let note = self.persist.sync_note();
        let skip = core_profiles::current(&self.persist).map(|_| core_profiles::skips_list(&self.persist));
        let managed = self.persist.managed_by().is_some();
        self.show_settings_toast(ui.ctx());
        self.check_app_update(false);
        let update = self.app_update.as_ref().map(|(version, _)| version.clone());
        match settings::settings_hub_full(ui, note.as_deref(), skip, managed, update.as_deref()) {
            SettingsPick::None => {}
            SettingsPick::SkipProfiles(on) => {
                if core_profiles::set_skip_list(&mut self.persist, on) {
                    self.save();
                }
            }
            SettingsPick::Modal(m) => self.open_modal(m),
            SettingsPick::ChangePlaylist => {
                self.change_playlist = true;
                self.section = Section::Playlists;
            }
            SettingsPick::OpenReleases => {
                let page = self.app_update.as_ref().map_or_else(|| openiptv_core::update::Repository::project().releases_page(), |(_, page)| page.clone());
                crate::sync_host::open_in_browser(&page);
            }
            SettingsPick::UpdateNow => {
                self.check_app_update(true);
                self.load_active();
                self.status = "Playlist refresh started.".into();
                // Settings stays open, with a short note that the refresh began (#34).
                self.settings_toast = Some(("Refreshing the playlist".into(), std::time::Instant::now()));
            }
        }
    }

    fn ui_change_playlist(&mut self, ui: &mut egui::Ui) {
        self.ask_playlist_users();
        if self.playlist_users_rx.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(10));
        }
        const ADD_W: f32 = 240.0;
        const GAP: f32 = 24.0;
        const MAX_LIST_W: f32 = 760.0;
        // A heading's height with the gap below it.
        const HEADING_H: f32 = 30.0;
        ui.add_space(8.0);
        let mut load = None;
        let mut edit = None;
        let mut delete = None;
        let mut add = false;
        let mut add_hub = false;
        let hub_set = self.persist.sync.role == SyncRole::Hub || self.persist.sync_mode() != openiptv_core::settings::SyncMode::Standalone;
        // Two columns, centred: Add Playlist, then this device's playlists and the Sync Hub's,
        // each under its own heading.
        let (mut synced, mut local): (Vec<usize>, Vec<usize>) =
            (0..self.persist.playlists.len()).partition(|&idx| self.persist.playlist_from_hub(&self.persist.playlists[idx].id));
        // The playlist in use leads its group, and among the Sync Hub's, those in use on other
        // devices follow it (#49).
        let active = self.persist.active_playlist;
        local.sort_by_key(|&idx| idx != active);
        synced.sort_by_key(|&idx| (idx != active, !self.playlist_users.contains_key(&idx)));
        let pass = ui.ctx().cumulative_pass_nr();
        if pass > self.playlists_drawn + 1 {
            self.playlist_focus_pending = true;
        }
        self.playlists_drawn = pass;
        let list_w = (ui.available_width() - ADD_W - GAP - 32.0).clamp(320.0, MAX_LIST_W);
        let side = ((ui.available_width() - (ADD_W + GAP + list_w)) / 2.0).max(0.0);
        // Room is kept for the two lines under the list, so a long list scrolls instead of running
        // off the window.
        let list_h = (ui.available_height() - 56.0).max(120.0);
        egui::ScrollArea::vertical().id_salt("playlists").auto_shrink([false, true]).max_height(list_h).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                ui.add_space((side - GAP).max(0.0));
                ui.vertical(|ui| {
                    // Level with the first playlist, below its heading.
                    if !local.is_empty() || !synced.is_empty() {
                        ui.add_space(HEADING_H);
                    }
                    let button = ui.add_sized_fit(
                        [ADD_W, 64.0],
                        || egui::Button::new(RichText::new("+ Add Playlist").color(Color32::WHITE).size(16.0)).fill(SURFACE_RAISED).corner_radius(10),
                    );
                    nav::ring_with(ui, &button, 10.0);
                    add = button.clicked();
                    // The Sync window, as Settings' Sync opens it (#75). With a hub, paired or
                    // run here, it is where the hub is changed (#85).
                    ui.add_space(10.0);
                    let hub_label = if hub_set { "Edit Sync Hub" } else { "+ Add Sync Hub" };
                    let hub = ui.add_sized_fit(
                        [ADD_W, 64.0],
                        || egui::Button::new(RichText::new(hub_label).color(Color32::WHITE).size(16.0)).fill(SURFACE_RAISED).corner_radius(10),
                    );
                    nav::ring_with(ui, &hub, 10.0);
                    add_hub = hub.clicked();
                });
                ui.vertical(|ui| {
                    ui.set_width(list_w);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    let mut first = true;
                    let has_active = local.contains(&active) || synced.contains(&active);
                    for (heading, rows, own) in [("Local Playlists", &local, true), ("Sync Hub Playlists", &synced, false)] {
                        if rows.is_empty() {
                            continue;
                        }
                        let (place, _) = ui.allocate_exact_size(egui::vec2(list_w, HEADING_H - 10.0), Sense::hover());
                        let (heading, font) = tr::fit_font_to(heading, egui::FontId::proportional(15.0), list_w);
                        ui.painter().text(place.left_center(), egui::Align2::LEFT_CENTER, heading, font, TEXT_MUTED);
                        for &idx in rows {
                            let playlist = &self.persist.playlists[idx];
                            let selected = self.persist.active_playlist == idx;
                            let kind = match playlist.kind {
                                _ if !own => "From the Sync Hub",
                                PlaylistKind::Xtream(_) => "Xtream portal",
                                PlaylistKind::M3uUrl(_) => "M3U URL",
                                PlaylistKind::M3uText => "Built-in demo",
                            };
                            let link = if selected { self.link_ok } else { None };
                            // Who uses it on other devices, from the Sync Hub (#40), in a red pill (#49).
                            let in_use = self.playlist_users.get(&idx).map(|(users, _)| tf!("In use by {users}", users = users.join(", ")));
                            let row = playlist_row(ui, &playlist.id.clone(), list_w, &playlist.name.clone(), kind, in_use.as_deref(), selected, link, own);
                            if selected || (first && !has_active) {
                                nav::claim(&row.card);
                            }
                            first = false;
                            if selected && self.playlist_focus_pending && link.is_some() {
                                self.playlist_focus_pending = false;
                                row.card.request_focus();
                                row.card.scroll_to_me(Some(egui::Align::Center));
                            }
                            if row.card.clicked() {
                                load = Some(idx);
                            }
                            if (own && (row.card.secondary_clicked() || row.card.double_clicked())) || row.edit {
                                edit = Some(idx);
                            }
                            if row.delete {
                                delete = Some(idx);
                            }
                        }
                        ui.add_space(8.0);
                    }
                    if local.is_empty() && synced.is_empty() {
                        ui.label(RichText::new("No playlists yet. Add one to start.").size(15.0).color(TEXT_MUTED));
                    }
                });
            });
        });
        // A playlist whose every connection someone else holds, or kept for two minutes after
        // they stopped, cannot be chosen (#64).
        let refused = load.filter(|idx| *idx != active).and_then(|idx| self.playlist_users.get(&idx).filter(|(_, full)| *full));
        if let Some((users, _)) = refused {
            let text = tf!("In use by {users}. It is free two minutes after they stop watching.", users = users.join(", "));
            self.settings_toast = Some((text, std::time::Instant::now()));
            load = None;
        }
        self.show_settings_toast(ui.ctx());
        if let Some(idx) = load {
            self.persist.active_playlist = idx;
            self.load_active();
            self.playlist_focus_pending = true;
        }
        if let Some(idx) = edit {
            self.open_edit_playlist(idx);
        }
        if let Some(idx) = delete {
            self.open_delete_playlist(idx);
        }
        if add {
            self.open_add_playlist();
        }
        if add_hub {
            self.open_modal(Modal::Sync);
        }
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("Click a playlist to load it. Edit changes it and Delete removes it.")
                    .color(TEXT_MUTED),
            );
            ui.label(RichText::new("The Sync Hub's change only on the hub.").color(theme::HUB_YELLOW));
        });
    }

    /// A new or edited playlist starts without locks, so playlist changes need the PIN.
    fn open_add_playlist(&mut self) {
        if self.locks.blocking() {
            self.ask_pin(AfterPin::AddPlaylist);
            return;
        }
        let mut draft = self.snapshot_draft();
        draft.playlist_name = "My playlist".into();
        draft.kind_xtream = true;
        self.original_draft = draft.clone();
        self.draft = draft;
        self.modal = Modal::AddPlaylist;
    }

    fn open_edit_playlist(&mut self, idx: usize) {
        if self.persist.playlists.get(idx).is_some_and(|playlist| self.persist.playlist_is_synced(&playlist.id)) {
            self.show_managed();
            return;
        }
        if self.locks.blocking() {
            self.ask_pin(AfterPin::EditPlaylist(idx));
            return;
        }
        let Some(p) = self.persist.playlists.get(idx) else {
            return;
        };
        let mut draft = self.snapshot_draft();
        draft.playlist_name = p.name.clone();
        draft.epg_url = p.epg_url.clone();
        match &p.kind {
            PlaylistKind::Xtream(a) => {
                draft.kind_xtream = true;
                draft.host = a.base_url.clone();
                draft.username = a.username.clone();
                draft.password = a.password.clone();
            }
            PlaylistKind::M3uUrl(url) => {
                draft.kind_xtream = false;
                draft.m3u_url = url.clone();
            }
            PlaylistKind::M3uText => {
                draft.kind_xtream = false;
                draft.m3u_url.clear();
            }
        }
        self.original_draft = draft.clone();
        self.draft = draft;
        self.modal = Modal::EditPlaylist(idx);
    }

    fn open_delete_playlist(&mut self, idx: usize) {
        if self.persist.playlists.get(idx).is_some_and(|playlist| self.persist.playlist_is_synced(&playlist.id)) {
            self.show_managed();
            return;
        }
        if self.locks.blocking() {
            self.ask_pin(AfterPin::DeletePlaylist(idx));
            return;
        }
        let Some(playlist) = self.persist.playlists.get(idx) else {
            return;
        };
        let mut draft = self.snapshot_draft();
        draft.playlist_name = playlist.name.clone();
        self.original_draft = draft.clone();
        self.draft = draft;
        self.modal = Modal::ConfirmDelete {
            index: idx,
            from_edit: false,
        };
    }
}

/// One row of the guide table, with the time and the listing in their own columns.
fn guide_row(ui: &mut egui::Ui, time: &str, title: &str, on_now: bool) {
    let (fill, color) = if on_now { (theme::SURFACE_RAISED, TEXT) } else { (Color32::TRANSPARENT, TEXT_MUTED) };
    egui::Frame::new().fill(fill).corner_radius(4).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(GUIDE_TIME_WIDTH, 18.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(GUIDE_TIME_WIDTH);
                    ui.add(egui::Label::new(RichText::new(time).color(color).size(13.0)).truncate());
                },
            );
            ui.add(egui::Label::new(RichText::new(title).color(color).size(13.0)).truncate());
        });
    });
}

/// The profile list's state: the profile whose PIN is being asked for, and what was typed.
#[derive(Default)]
struct ProfilePick {
    asking: Option<String>,
    /// The PIN field takes focus once, when it appears.
    focus_pin: bool,
    pin: String,
    problem: String,
    attempts: parental::Attempts,
}

impl OpenIptvApp {
    /// The Sync Hub's profiles, after the splash, until one is chosen. Each person's favourites,
    /// watch progress, and category order come with their profile.
    fn ui_profile_pick(&mut self, ctx: &egui::Context) {
        let profiles = core_profiles::list(&self.persist).to_vec();
        let last = self.persist.sync.profiles.last_used.clone();
        let mut chosen: Option<(String, String)> = None;
        // As on the TV: the logo at the top left over a line, and the profiles in the middle.
        egui::TopBottomPanel::top("profile-pick-bar")
            .exact_height(40.0 * 2.5 + 20.0)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin::symmetric(12, 10)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.0);
                    assets::show_logo(ui, 40.0 * 2.5);
                });
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(PANEL)).show(ctx, |ui| {
            let screen = ui.max_rect();
            let rows = profiles.len().div_ceil(PROFILES_PER_ROW).max(1) as f32;
            let content = 40.0 + 32.0 + rows * (96.0 + 44.0 + 20.0);
            ui.add_space(((screen.height() - content) * 0.45).max(24.0));
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Who's watching?").size(30.0).strong().color(TEXT));
                ui.add_space(32.0);
                // Up to six to a row, each row centred. A column is a little wider than its
                // circle, for the name under it.
                let tile = 96.0;
                let column = tile + 20.0;
                let gap = 24.0;
                for row in profiles.chunks(PROFILES_PER_ROW) {
                let width = row.len() as f32 * (column + gap) - gap;
                ui.allocate_ui_with_layout(egui::vec2(width.min(screen.width() - 32.0), tile + 48.0), egui::Layout::left_to_right(egui::Align::TOP), |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for profile in row {
                        ui.vertical(|ui| {
                            ui.set_width(column);
                            let (slot, response) = ui.allocate_exact_size(egui::vec2(column, tile), Sense::click());
                            let rect = egui::Rect::from_center_size(slot.center(), egui::vec2(tile, tile));
                            let lit = response.hovered() || response.has_focus();
                            // The one in reach, hovered or used last, is teal with the ring, as the
                            // TV's focused profile is.
                            let current = lit || (last.as_deref() == Some(profile.id.as_str()) && !ui.ui_contains_pointer());
                            let rect = if current { egui::Rect::from_center_size(rect.center(), egui::vec2(tile * 1.08, tile * 1.08)) } else { rect };
                            paint_profile(ui, rect, profile, if current { TEAL } else { theme::SURFACE_RAISED }, 40.0);
                            if current {
                                ui.painter().circle_stroke(rect.center(), rect.width() / 2.0 + 2.0, egui::Stroke::new(3.0_f32, nav::RING));
                            } else {
                                ui.painter().circle_stroke(rect.center(), rect.width() / 2.0, egui::Stroke::new(1.0_f32, theme::CARD_EDGE));
                            }
                            // A PIN shows as a padlock on a dark disc at the bottom of the circle.
                            if !profile.pin_hash.is_empty() {
                                let at = rect.center_bottom() - egui::vec2(0.0, 18.0);
                                ui.painter().circle_filled(at, 12.0, Color32::from_black_alpha(176));
                                catalog_view::paint_padlock(ui.painter(), at, 14.0, Color32::WHITE);
                            }
                            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.add_space(10.0);
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new(&profile.name).size(16.0).color(TEXT));
                            });
                            if response.clicked() {
                                if profile.pin_hash.is_empty() {
                                    chosen = Some((profile.id.clone(), String::new()));
                                } else {
                                    self.profile_pick.asking = Some(profile.id.clone());
                                    self.profile_pick.focus_pin = true;
                                    self.profile_pick.pin.clear();
                                    self.profile_pick.problem.clear();
                                }
                            }
                        });
                    }
                });
                ui.add_space(20.0);
                }
                if let Some(asking) = self.profile_pick.asking.clone() {
                    let name = profiles.iter().find(|profile| profile.id == asking).map_or(String::new(), |profile| profile.name.clone());
                    ui.add_space(24.0);
                    ui.label(RichText::new(tf!("{name}'s PIN", name)).size(16.0).color(TEXT_MUTED));
                    ui.add_space(6.0);
                    let field = theme::rounded_text_field(ui, &mut self.profile_pick.pin, 200.0, "PIN", true, false);
                    if std::mem::take(&mut self.profile_pick.focus_pin) {
                        field.request_focus();
                    }
                    nav::note_typing(ui, &field);
                    let entered = (field.has_focus() || field.lost_focus()) && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    ui.add_space(10.0);
                    let open = ui.add_sized_fit([120.0, 34.0], || theme::pill_button("Open", true));
                    nav::pill_ring(ui, &open);
                    if entered || open.clicked() {
                        chosen = Some((asking, self.profile_pick.pin.clone()));
                    }
                }
                ui.add_space(12.0);
                ui.label(RichText::new(&self.profile_pick.problem).size(15.0).color(theme::DANGER));
            });
        });
        let Some((id, pin)) = chosen else {
            return;
        };
        let left = self.profile_pick.attempts.remaining_secs();
        if left > 0 {
            self.profile_pick.problem = tf!("Too many tries. Wait {left} seconds.", left);
            return;
        }
        match core_profiles::pick(&mut self.persist, &id, &pin) {
            core_profiles::PickOutcome::Opened => {
                self.profile_pick = ProfilePick::default();
                self.favorites = self.persist.favorite_ids.iter().cloned().collect();
                self.go_home(ctx);
                self.save();
                self.send_profile();
                // The hub may have more for this profile, such as its category order.
                self.sync.refresh_now();
            }
            core_profiles::PickOutcome::WrongPin => {
                self.profile_pick.attempts.note_failure();
                self.profile_pick.pin.clear();
                self.profile_pick.focus_pin = true;
                self.profile_pick.problem = "That PIN is not right.".into();
            }
            core_profiles::PickOutcome::Unknown => {
                self.profile_pick = ProfilePick::default();
                self.profile_pick.problem = "That profile is no longer on the Sync Hub.".into();
            }
        }
    }
}

fn paint_splash(ui: &mut egui::Ui, playlist: Option<&str>) {
    let screen = ui.ctx().screen_rect();
    let height = 170.0;
    let logo = egui::Rect::from_center_size(screen.center(), egui::vec2(height * assets::LOGO_ASPECT, height));
    ui.scope_builder(egui::UiBuilder::new().max_rect(logo), |ui| assets::show_logo(ui, height));
    let time = ui.input(|input| input.time) as f32;
    let pulse = 0.72 + 0.28 * (time * 3.5).sin();
    let text = playlist.map_or("Loading…".to_string(), |name| tf!("Loading {name}…", name));
    ui.painter().text(
        logo.center_bottom() + egui::vec2(0.0, 24.0),
        egui::Align2::CENTER_TOP,
        text,
        egui::FontId::proportional(16.0),
        TEXT_MUTED.gamma_multiply(pulse),
    );
}

fn placeholder_item(id: &str, title: &str, kind: ItemKind) -> CatalogItem {
    CatalogItem {
        id: id.to_string(),
        title: title.to_string(),
        group: String::new(),
        kind,
        poster: None,
        backdrop: None,
        play_url: String::new(),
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

fn history_line(entry: &WatchEntry) -> String {
    if entry.completed {
        tf!("{title}    Watched", title = entry.title)
    } else {
        tf!("{title}    {remaining_label} left", title = entry.title, remaining_label = entry.remaining_label())
    }
}

fn history_kind_matches(kind: settings::HistoryKind, watch: WatchKind) -> bool {
    match kind {
        settings::HistoryKind::Movies => watch == WatchKind::Movie,
        settings::HistoryKind::Series => matches!(watch, WatchKind::Episode | WatchKind::Series),
        settings::HistoryKind::Channels => watch == WatchKind::Channel,
    }
}

fn watched_enough(entry: &WatchEntry) -> bool {
    entry.completed
        || (entry.duration_secs > 0.0 && entry.position_secs > entry.duration_secs * 0.10)
}

fn watched_label(secs: f64) -> String {
    let mins = (secs / 60.0).floor().max(1.0) as u64;
    if mins >= 60 {
        tf!("{hours}h {minutes}m watched", hours = mins / 60, minutes = format!("{:02}", mins % 60))
    } else {
        tf!("{mins}m watched", mins)
    }
}

enum ResumePick {
    Wait,
    Resume,
    Restart,
    /// Marked watched without playing, which takes it out of Continue Watching (#66).
    Watched,
    Dismiss,
}

/// "12:34", or "1:02:03" past an hour.
fn clock_label(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, (seconds / 60) % 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

fn take_resume(ctx: &egui::Context, prompt: Option<&ResumePrompt>) -> ResumePick {
    let Some(prompt) = prompt else {
        return ResumePick::Wait;
    };
    let mut pick = ResumePick::Wait;
    let screen = ctx.screen_rect();
    let size = egui::vec2(460.0, 300.0);
    let rect = egui::Align2::CENTER_CENTER.align_size_within_rect(size, screen);
    egui::Area::new(egui::Id::new("resume_dim"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let dim = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(170));
            if dim.clicked() && !rect.contains(dim.interact_pointer_pos().unwrap_or(rect.center())) {
                pick = ResumePick::Dismiss;
            }
        });
    egui::Area::new(egui::Id::new("resume_prompt"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(Color32::from_rgb(10, 52, 56))
                .corner_radius(10.0)
                .inner_margin(16.0)
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(52, 118, 122)));
            frame.show(ui, |ui| {
                ui.set_width(size.x - 32.0);
                ui.label(theme::bold_text("Resume playback?", 18.0));
                ui.add_space(8.0);
                ui.label(RichText::new(&prompt.playing.title).color(TEXT).size(16.0));
                ui.label(
                    RichText::new(tf!("{remaining_label} remaining", remaining_label = persist::WatchEntry {
                        id: String::new(),
                        title: String::new(),
                        kind: prompt.playing.kind,
                        parent_id: String::new(),
                        poster: None,
                        completed: false,
                        position_secs: prompt.start_at,
                        duration_secs: prompt.playing.duration.max(prompt.start_at),
                        updated_at: 0,
                    }.remaining_label()))
                    .color(TEXT_MUTED),
                );
                ui.add_space(16.0);
                // One a line, each saying what it does, as on the TV (#66).
                ui.spacing_mut().item_spacing.y = 8.0;
                let wide = size.x - 32.0;
                let resume = ui.add_sized_fit(
                    [wide, 36.0],
                    || egui::Button::new(RichText::new(tf!("Resume from {clock}", clock = clock_label(prompt.start_at))).color(Color32::WHITE).size(16.0)).fill(TEAL),
                );
                nav::claim(&resume);
                if resume.clicked() {
                    pick = ResumePick::Resume;
                }
                if ui.add_sized_fit([wide, 36.0], || theme::nav_button("Restart from Beginning", false)).clicked() {
                    pick = ResumePick::Restart;
                }
                if ui.add_sized_fit([wide, 36.0], || theme::nav_button("Mark as Watched", false)).clicked() {
                    pick = ResumePick::Watched;
                }
            });
        });
    pick
}

fn back_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::click());
    let fill = if response.hovered() {
        Color32::from_rgb(40, 52, 74)
    } else {
        Color32::from_rgb(28, 36, 54)
    };
    let painter = ui.painter();
    painter.circle_filled(rect.center(), 18.0, fill);
    let center = rect.center();
    let shaft = egui::Rect::from_min_max(
        center + egui::vec2(-1.0, -1.6),
        center + egui::vec2(7.5, 1.6),
    );
    painter.rect_filled(shaft, 0.0, Color32::WHITE);
    painter.add(egui::Shape::convex_polygon(
        vec![
            center + egui::vec2(-8.0, 0.0),
            center + egui::vec2(-1.0, -6.2),
            center + egui::vec2(-1.0, 6.2),
        ],
        Color32::WHITE,
        egui::Stroke::NONE,
    ));
    nav::pill_ring(ui, &response);
    response
}

/// What was pressed on one row of Playlists.
struct PlaylistRow {
    card: egui::Response,
    edit: bool,
    delete: bool,
}

/// One playlist on Playlists: its name over where it comes from, who uses it elsewhere and the
/// connection for the one in use at the right, then Edit and Delete when it is this device's own.
fn playlist_row(ui: &mut egui::Ui, id: &str, width: f32, name: &str, kind: &str, in_use: Option<&str>, selected: bool, link: Option<bool>, own: bool) -> PlaylistRow {
    const BUTTON: egui::Vec2 = egui::vec2(96.0, 32.0);
    // Its id comes from the playlist, so the highlight follows it when the one in use moves up.
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 64.0), Sense::hover());
    let card = ui.interact(rect, egui::Id::new(("playlist-row", id)), Sense::click());
    let fill = if card.hovered() { Color32::from_rgb(34, 46, 66) } else { SURFACE_RAISED };
    ui.painter().rect_filled(rect, 10.0, fill);
    if selected {
        ui.painter().rect_stroke(rect, 10.0, egui::Stroke::new(1.0_f32, Color32::from_rgb(220, 228, 240)), egui::StrokeKind::Inside);
    }
    let buttons_w = if own { BUTTON.x * 2.0 + 8.0 + 14.0 } else { 0.0 };
    // The pills sit at the right, before the buttons: the connection last, who uses it before it.
    let mut pills_right = rect.right() - 14.0 - buttons_w;
    if let Some(ok) = link {
        let width = link_pill_width(ui, ok);
        paint_link(ui, egui::pos2(pills_right - width, rect.center().y), ok);
        pills_right -= width + 8.0;
    }
    if let Some(text) = in_use {
        let max = (pills_right - rect.left() - 14.0 - 160.0).clamp(80.0, 320.0);
        let width = paint_in_use(ui, pills_right, rect.center().y, text, max);
        pills_right -= width + 8.0;
    }
    let text_w = (pills_right - rect.left() - 14.0 - 6.0).max(40.0);
    let text_x = rect.left() + 14.0;
    let kind_color = if own { TEXT_MUTED } else { theme::HUB_YELLOW };
    for (text, top, size, color) in [(name, 12.0, 16.0, Color32::WHITE), (kind, 36.0, 13.0, kind_color)] {
        let (text, font) = tr::fit_font_to(text, egui::FontId::proportional(size), text_w);
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        let galley = ui.fonts(|fonts| fonts.layout_job(job));
        ui.painter().galley(egui::pos2(text_x, rect.top() + top), galley, color);
    }
    nav::ring_with(ui, &card, 10.0);
    let (mut edit, mut delete) = (false, false);
    if own {
        let mut x = rect.right() - 14.0 - BUTTON.x * 2.0 - 8.0;
        for (label, danger) in [("Edit", false), ("Delete", true)] {
            let place = egui::Rect::from_min_size(egui::pos2(x, rect.center().y - BUTTON.y / 2.0), BUTTON);
            let button = if danger { theme::danger_button(label) } else { theme::nav_button(label, false) };
            // On the row, without moving the page's own layout on.
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(("playlist-row", id, label)));
            let response = child.add_sized_fit(BUTTON, || button);
            nav::ring(ui, &response);
            if response.clicked() {
                if danger {
                    delete = true;
                } else {
                    edit = true;
                }
            }
            x += BUTTON.x + 8.0;
        }
    }
    PlaylistRow { card, edit, delete }
}

const PILL_RED: Color32 = Color32::from_rgb(220, 64, 64);

fn link_pill_width(ui: &egui::Ui, connected: bool) -> f32 {
    let label = if connected { "Connected" } else { "Not connected" };
    let galley = tr::galley(ui, label, egui::FontId::proportional(13.0), TEXT);
    8.0 + 16.0 + 6.0 + galley.size().x + 10.0
}

/// Who uses a playlist on other devices, in red, shaped as the connection's pill is (#49), with
/// its right edge at `right`, at most `max` wide. Returns its width.
fn paint_in_use(ui: &egui::Ui, right: f32, center_y: f32, text: &str, max: f32) -> f32 {
    let font = egui::FontId::proportional(13.0);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, PILL_RED);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max - 40.0);
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    let height = 24.0;
    let width = 8.0 + 16.0 + 6.0 + galley.size().x + 10.0;
    let rect = egui::Rect::from_min_size(egui::pos2(right - width, center_y - height * 0.5), egui::vec2(width, height));
    let painter = ui.painter();
    painter.rect_stroke(rect, height * 0.5, egui::Stroke::new(1.4_f32, PILL_RED), egui::StrokeKind::Inside);
    // A person, white on a red dot.
    let circle = egui::pos2(rect.left() + 13.0, rect.center().y);
    painter.circle_filled(circle, 6.5, PILL_RED);
    painter.circle_filled(circle + egui::vec2(0.0, -1.6), 2.1, Color32::WHITE);
    let shoulders: Vec<egui::Pos2> = (0..=12)
        .map(|step| {
            let angle = std::f32::consts::PI * (1.0 + step as f32 / 12.0);
            circle + egui::vec2(0.0, 4.1) + egui::vec2(3.6 * angle.cos(), 2.7 * angle.sin())
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(shoulders, Color32::WHITE, egui::Stroke::NONE));
    // Where the connection's pill puts its words.
    painter.galley(egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, PILL_RED);
    width
}

fn paint_link(ui: &egui::Ui, left_center: egui::Pos2, connected: bool) {
    let color = if connected { Color32::from_rgb(34, 197, 94) } else { PILL_RED };
    let label = if connected { "Connected" } else { "Not connected" };
    let font = egui::FontId::proportional(13.0);
    let galley = tr::galley(ui, label, font.clone(), color);
    let height = 24.0;
    let width = 8.0 + 16.0 + 6.0 + galley.size().x + 10.0;
    let rect = egui::Rect::from_min_size(
        egui::pos2(left_center.x, left_center.y - height * 0.5),
        egui::vec2(width, height),
    );
    let painter = ui.painter();
    painter.rect_stroke(
        rect,
        height * 0.5,
        egui::Stroke::new(1.4_f32, color),
        egui::StrokeKind::Inside,
    );
    let circle = egui::pos2(rect.left() + 13.0, rect.center().y);
    painter.circle_filled(circle, 6.5, color);
    let mark = egui::Stroke::new(1.6_f32, Color32::WHITE);
    if connected {
        painter.line_segment(
            [circle + egui::vec2(-2.8, 0.3), circle + egui::vec2(-0.7, 2.4)],
            mark,
        );
        painter.line_segment(
            [circle + egui::vec2(-0.7, 2.4), circle + egui::vec2(3.1, -2.4)],
            mark,
        );
    } else {
        painter.line_segment(
            [circle + egui::vec2(-2.6, -2.6), circle + egui::vec2(2.6, 2.6)],
            mark,
        );
        painter.line_segment(
            [circle + egui::vec2(-2.6, 2.6), circle + egui::vec2(2.6, -2.6)],
            mark,
        );
    }
    painter.text(
        egui::pos2(circle.x + 11.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        color,
    );
}

/// A release newer than this build, as its version and page: the hub's, else the project's
/// repository's. Blocks on the network.
fn newer_release(link: Option<openiptv_core::settings::SyncClientState>) -> Option<(String, String)> {
    use openiptv_core::update::{self, Repository};
    let current = openiptv_core::about::VERSION;
    let from_hub = link.and_then(|link| core_sync::client::update_offered(&link).ok().flatten()).filter(|offered| update::is_newer(&offered.version, current));
    let offered = from_hub.or_else(|| update::newest_release(&Repository::project(), "", false).ok().flatten().map(|release| release.update).filter(|offered| update::is_newer(&offered.version, current)))?;
    // A hub before 0.1.45 does not say where the release is.
    let page = if offered.page.is_empty() { Repository::project().releases_page() } else { offered.page };
    Some((offered.version, page))
}

/// Home's last two lines: the playlist and when it expires at the left, the version in the
/// middle level with the second line, and the time over the date at the right. The clock is
/// this computer's own, in its own time zone.
fn home_footer(ui: &mut egui::Ui, playlist: &str, expires: &str, twenty_four: bool, date_format: DateFormat) {
    const SIDE: f32 = 48.0;
    const GAP: f32 = 2.0;
    let font = egui::FontId::new(14.0, theme::footer_font());
    let now = chrono::Local::now();
    let clock = now.format(if twenty_four { "%H:%M" } else { "%-I:%M %p" }).to_string();
    let date = {
        use chrono::Datelike;
        date_format.format(now.year(), now.month(), now.day())
    };
    // A newer release has its own button above this (#73).
    let version = openiptv_core::about::version_label();
    let version_color = TEXT_MUTED;
    let ctx = ui.ctx().clone();
    let layout = |text: String, color: Color32| ctx.fonts(|fonts| fonts.layout_no_wrap(text, font.clone(), color));
    let line_h = layout("Ag".into(), TEXT).size().y;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), line_h * 2.0 + GAP), Sense::hover());
    let (left, right) = (rect.left() + SIDE, rect.right() - SIDE);
    let (first, second) = (rect.top(), rect.top() + line_h + GAP);
    let painter = ui.painter();
    for (y, label, value) in [(first, "Active Playlist:", playlist), (second, "Playlist Expires:", expires)] {
        let label = layout(tr(label).to_string(), TEXT);
        let label_w = label.size().x;
        painter.galley(egui::pos2(left, y), label, TEXT);
        painter.galley(egui::pos2(left + label_w, y), layout(format!(" {}", tr(value)), TEAL), TEAL);
    }
    let version = layout(version, version_color);
    painter.galley(egui::pos2(rect.center().x - version.size().x / 2.0, second), version, version_color);
    let clock = layout(clock, TEXT);
    painter.galley(egui::pos2(right - clock.size().x, first), clock, TEXT);
    let date = layout(date, TEAL);
    painter.galley(egui::pos2(right - date.size().x, second), date, TEAL);
    // Turn the clock over with the minute.
    let seconds = u64::from(60 - chrono::Timelike::second(&now).min(59));
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(seconds));
}

/// Keep the 1280×720 layout density when the window is larger.
/// A maximized window otherwise leaves every control at the small design size.
fn design_zoom(ctx: &egui::Context) -> f32 {
    let native = ctx.native_pixels_per_point().unwrap_or(1.0).max(0.5);
    let ppp = ctx.pixels_per_point().max(0.5);
    let rect = ctx.screen_rect();
    let phys_w = rect.width() * ppp;
    let phys_h = rect.height() * ppp;
    if phys_w < 200.0 || phys_h < 200.0 {
        return ctx.zoom_factor().max(1.0);
    }
    let zoom = ((phys_w / 1280.0).min(phys_h / 720.0) / native * 100.0).round() / 100.0;
    let zoom = zoom.clamp(1.0, 2.5);
    ctx.set_zoom_factor(zoom);
    zoom
}

fn home_card(ui: &mut egui::Ui, icon: &str, label: &str, size: egui::Vec2, icon_size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() {
        Color32::from_rgb(38, 48, 78)
    } else {
        HOME_CARD
    };
    ui.painter().rect_filled(rect, 16.0, fill);
    ui.painter().rect_stroke(
        rect,
        16.0,
        egui::Stroke::new(1.0_f32, theme::CARD_EDGE),
        egui::StrokeKind::Inside,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    let label_size = (size.x * 0.11).clamp(20.0, 34.0);
    let block = icon_size + 12.0 + label_size;
    child.add_space(((size.y - block) * 0.5).max(0.0));
    child.add(assets::home_icon(icon, egui::vec2(icon_size, icon_size)));
    nav::ring_with(ui, &response, 16.0);
    child.add_space(12.0);
    // The card keeps its size, so a longer translation shrinks only when it would not fit.
    let (label, font) = tr::fit_font_to(label, egui::FontId::new(label_size, theme::impact()), size.x - 32.0);
    child.label(RichText::plain(label).font(font).color(Color32::WHITE));
    response
}

/// How long Up next waits before playing the next episode.
const UP_NEXT_SECONDS: u64 = 10;
/// By playlist index, who uses it on other devices, and whether that leaves none for this
/// device's user (#64).
type PlaylistUsers = std::collections::HashMap<usize, (Vec<String>, bool)>;
/// Up next shows this many seconds before an episode ends, or in its last tenth when shorter (#59).
const UP_NEXT_BEFORE: f64 = 25.0;

fn home_bar(ui: &mut egui::Ui, icon: &str, label: &str, size: egui::Vec2, icon_size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() {
        Color32::from_rgb(38, 48, 78)
    } else {
        HOME_CARD
    };
    ui.painter().rect_filled(rect, 10.0, fill);
    ui.painter().rect_stroke(
        rect,
        10.0,
        egui::Stroke::new(1.0_f32, theme::CARD_EDGE),
        egui::StrokeKind::Inside,
    );
    let font_size = (size.y * 0.42).clamp(18.0, 28.0);
    let galley = tr::galley_to(ui, label, egui::FontId::new(font_size, theme::impact()), Color32::WHITE, rect.width() - icon_size - 10.0 - 28.0);
    let gap = 10.0;
    let total_w = icon_size + gap + galley.size().x;
    let x = rect.center().x - total_w * 0.5;
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(x, rect.center().y - icon_size * 0.5),
        egui::vec2(icon_size, icon_size),
    );
    let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
    assets::show_home_icon(&mut icon_ui, icon, icon_rect.size());
    ui.painter().galley(
        egui::pos2(x + icon_size + gap, rect.center().y - galley.size().y * 0.5),
        galley,
        Color32::WHITE,
    );
    nav::ring_with(ui, &response, 10.0);
    response
}

/// How making or restoring a backup ended.
enum BackupDone {
    Saved(std::path::PathBuf),
    Restored(Box<openiptv_core::settings::Persisted>),
    /// What went wrong, and whether it was a save.
    Failed(String, bool),
}

/// What a panel loaded a category at a time knows about its movies and series.
struct LazyPanel {
    account: XtreamAccount,
    live_extension: String,
    categories: Vec<openiptv_core::playlist::PendingCategory>,
    fetched: std::collections::HashSet<(ItemKind, String)>,
    loading: std::collections::HashSet<(ItemKind, String)>,
    failed: std::collections::HashMap<(ItemKind, String), String>,
    titles: LazyTitles,
    /// Fetch the whole lists at once, without waiting for a search.
    want_titles: bool,
    /// Favourites and history rebuilt from what was saved, until their category arrives.
    stand_ins: std::collections::HashSet<String>,
    tx: std::sync::mpsc::Sender<LazyResult>,
    rx: std::sync::mpsc::Receiver<LazyResult>,
}

/// The whole movie and series lists, fetched once for the first search.
#[derive(PartialEq)]
enum LazyTitles {
    NotLoaded,
    Loading,
    Loaded,
    Failed(String),
}

enum LazyResult {
    Category { kind: ItemKind, name: String, items: Result<Vec<CatalogItem>, String> },
    Titles(Result<Vec<CatalogItem>, String>),
}

impl LazyPanel {
    fn new(account: XtreamAccount, live_extension: String, categories: Vec<openiptv_core::playlist::PendingCategory>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            account,
            live_extension,
            categories,
            fetched: Default::default(),
            loading: Default::default(),
            failed: Default::default(),
            titles: LazyTitles::NotLoaded,
            want_titles: false,
            stand_ins: Default::default(),
            tx,
            rx,
        }
    }

    fn has_titles(&self) -> bool {
        self.titles == LazyTitles::Loaded
    }

    /// This kind's categories not fetched yet.
    fn unfetched(&self, kind: ItemKind) -> Vec<String> {
        self.categories
            .iter()
            .filter(|category| category.kind == kind && !self.fetched.contains(&(kind, category.name.clone())))
            .map(|category| category.name.clone())
            .collect()
    }

    /// Starts fetching a category, once, unless it failed: choosing it again tries again.
    fn fetch(&mut self, kind: ItemKind, name: &str, ctx: &egui::Context) {
        let key = (kind, name.to_string());
        if self.fetched.contains(&key) || self.loading.contains(&key) || self.failed.contains_key(&key) {
            return;
        }
        let Some(category) = self.categories.iter().find(|category| category.kind == kind && category.name == name) else {
            return;
        };
        self.loading.insert(key);
        let (account, id, name, extension) =
            (self.account.clone(), category.id.clone(), category.name.clone(), self.live_extension.clone());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let items = openiptv_core::XtreamClient::new(account)
                .and_then(|client| openiptv_core::xtream::load_xtream_category(&client, kind, &id, &name, &extension))
                .map_err(|err| err.to_string());
            let _ = tx.send(LazyResult::Category { kind, name, items });
            ctx.request_repaint();
        });
    }

    fn fetch_titles(&mut self, ctx: &egui::Context) {
        if self.titles != LazyTitles::NotLoaded {
            return;
        }
        self.titles = LazyTitles::Loading;
        let account = self.account.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let items = openiptv_core::xtream::load_xtream_titles(&account).map_err(|err| err.to_string());
            let _ = tx.send(LazyResult::Titles(items));
            ctx.request_repaint();
        });
    }
}

enum LoadOutcome {
    Ready {
        status: String,
        loaded: LoadedPlaylist,
    },
    Failed(String),
}


/// What the preview says when the account was full as it tried to start by itself.
fn full_note(max: u32, holders: &[StreamHolder]) -> String {
    let who: Vec<String> = holders.iter().filter(|holder| !holder.device.is_empty()).map(core_streams::holder_label).collect();
    let in_use = connections_in_use(max);
    if who.is_empty() {
        tf!("{in_use}. Choose another playlist to watch now.", in_use)
    } else {
        tf!("{in_use}, by {who}. Choose another playlist to watch now.", who = who.join(", "), in_use)
    }
}

/// "The only connection on this playlist is in use", or "All 3 connections ... are".
fn connections_in_use(max: u32) -> String {
    if max == 1 {
        "The only connection on this playlist is in use".to_string()
    } else {
        tf!("All {max} connections on this playlist are in use", max)
    }
}

/// The previewed channel's name, shortened to fit, and whole on hover. The TV Guide has its listings.
fn channel_title(ui: &mut egui::Ui, title: &str) {
    let width = ui.available_width().max(40.0);
    ui.allocate_ui(egui::vec2(width, 28.0), |ui| {
        ui.add(egui::Label::new(RichText::new(title).strong().color(TEXT).size(19.0)).truncate()).on_hover_text(title);
    });
}

/// The profile list's widest row, on every platform.
const PROFILES_PER_ROW: usize = 6;

/// A profile's circle: its picture from the Sync Hub filling it, or its initial on `fill`.
fn paint_profile(ui: &egui::Ui, rect: egui::Rect, profile: &core_profiles::ProfileSummary, fill: Color32, initial_size: f32) {
    ui.painter().circle_filled(rect.center(), rect.width() / 2.0, fill);
    if let Some(bytes) = profile.picture_bytes() {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        profile.picture.hash(&mut hasher);
        // A new picture gets a new address, so the old one is not shown from the cache.
        let uri = format!("bytes://profile/{}-{:016x}", profile.id, hasher.finish());
        egui::Image::from_bytes(uri, bytes).corner_radius(rect.width() / 2.0).paint_at(ui, rect);
        return;
    }
    let initial = profile.name.trim().chars().next().map(|first| first.to_uppercase().to_string()).unwrap_or_default();
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(initial_size), Color32::WHITE);
}

/// The open profile's circle in the top bar.
fn profile_button(ui: &mut egui::Ui, profile: &core_profiles::ProfileSummary) -> egui::Response {
    let size = 40.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let fill = if response.hovered() { TEAL } else { theme::SURFACE };
    paint_profile(ui, rect, profile, fill, 18.0);
    ui.painter().circle_stroke(rect.center(), size / 2.0, egui::Stroke::new(1.0_f32, theme::CARD_EDGE));
    nav::pill_ring(ui, &response);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn circle_icon_button(ui: &mut egui::Ui, icon: &str) -> egui::Response {
    let size = 36.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let fill = if response.hovered() {
        Color32::from_rgb(38, 48, 78)
    } else {
        HOME_CARD
    };
    ui.painter().rect_filled(rect, 18.0, fill);
    ui.painter().rect_stroke(
        rect,
        18.0,
        egui::Stroke::new(1.0_f32, theme::CARD_EDGE),
        egui::StrokeKind::Inside,
    );
    let icon_size = 20.0;
    let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(icon_size, icon_size));
    let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
    assets::show_home_icon(&mut icon_ui, icon, icon_rect.size());
    nav::pill_ring(ui, &response);
    response
}

fn mark_button(ui: &mut egui::Ui, icon: &str, selected: bool) -> egui::Response {
    let size = 40.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let fill = if selected {
        theme::TEAL
    } else {
        Color32::from_rgb(32, 42, 64)
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    let icon_size = 22.0;
    let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(icon_size, icon_size));
    let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
    assets::show_home_icon(&mut icon_ui, icon, icon_rect.size());
    nav::ring(ui, &response);
    response
}

fn toggle_mark(set: &mut std::collections::HashSet<String>, id: &str) {
    if !set.remove(id) {
        set.insert(id.to_string());
    }
}

fn show_thinking(ctx: &egui::Context) {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("playlist_thinking"))
        .order(egui::Order::Tooltip)
        .fixed_pos(screen.min)
        .interactable(false)
        .show(ctx, |ui| {
            let _ = ui.allocate_rect(screen, egui::Sense::hover());
            let t = ui.input(|i| i.time) as f32;
            let painter = ui.painter();
            let radius = 46.0;
            let n = 12;
            let words = tr::galley(ui, "Loading...", egui::FontId::proportional(18.0), Color32::WHITE);
            // The dots and the words are centred together, on a plate so the words stay readable.
            let dots_height: f32 = (radius + 7.0) * 2.0;
            let gap = 14.0;
            let plate = egui::Rect::from_center_size(
                screen.center(),
                egui::vec2(dots_height.max(words.size().x) + 56.0, dots_height + gap + words.size().y + 40.0),
            );
            painter.rect_filled(plate, 16.0, Color32::from_black_alpha(176));
            let center = egui::pos2(plate.center().x, plate.top() + 20.0 + dots_height * 0.5);
            painter.galley(
                egui::pos2(plate.center().x - words.size().x * 0.5, plate.bottom() - 20.0 - words.size().y),
                words,
                Color32::WHITE,
            );
            for i in 0..n {
                let phase = i as f32 / n as f32;
                let ang = t * 5.5 - phase * std::f32::consts::TAU;
                let pos = center + egui::vec2(ang.cos(), ang.sin()) * radius;
                let alpha = (255.0 * (1.0 - phase * 0.8)) as u8;
                painter.circle_filled(pos, 7.0, Color32::from_white_alpha(alpha));
            }
        });
    ctx.request_repaint();
}

fn prefs_stamp(prefs: &[persist::CategoryPref]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for pref in prefs {
        for byte in pref.name.bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= u64::from(pref.hidden);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xtream_portal_indexes_only_groups_that_have_channels() {
        let url = match std::env::var("OPENIPTV_XTREAM_URL") {
            Ok(url) => url,
            Err(_) => return,
        };
        let username = std::env::var("OPENIPTV_XTREAM_USER").expect("username");
        let password = std::env::var("OPENIPTV_XTREAM_PASS").expect("password");
        let account = XtreamAccount::new(url, username, password).expect("account");
        let started = std::time::Instant::now();
        let items = openiptv_core::load_xtream(&account, "m3u8").expect("load").items;
        let loaded = started.elapsed();
        let live = items.iter().filter(|item| item.kind == ItemKind::Live).count();
        assert!(live > 1000, "expected the live catalog, got {live}");
        let order: Vec<String> = Vec::new();
        let indexed = std::time::Instant::now();
        let (indices, categories) = catalog_view::build_browse_index(
            &items,
            ItemKind::Live,
            false,
            "",
            &[],
            &order,
            TitleSort::None,
        );
        let indexed = indexed.elapsed();
        assert_eq!(indices.len(), live);
        assert!(!categories.is_empty());
        assert!(categories.iter().all(|category| category.count > 0));
        assert!(
            categories.iter().any(|category| category.name.chars().any(|ch| !ch.is_ascii_digit())),
            "live categories should use portal names"
        );
        eprintln!(
            "xtream items={} live={} categories={} load={loaded:.1?} index={indexed:.1?}",
            items.len(),
            live,
            categories.len()
        );
    }
}
