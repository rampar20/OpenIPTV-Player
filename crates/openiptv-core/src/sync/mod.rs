//! Settings sync. A Sync Hub keeps a list of playlists and settings, edited on its admin page.
//! It runs in Docker, or inside a desktop app. Clients (TVs, phones, other desktops) pull a
//! copy from there, so nobody has to type a playlist with a TV remote. See docs/SYNC_HUB.md.
//!
//! The network is not trusted, because this carries playlist logins. An access token pairs
//! a device through SPAKE2, which never sends the token and cannot be guessed from captured
//! traffic. Pairing gives the device its own key, and everything after that is encrypted
//! with it. The hub itself can read what it holds.

pub mod client;
pub(crate) mod crypto;
pub mod hub_files;
pub mod hub_list;
pub mod profiles;
pub mod server;
pub mod streams;

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::playlist::{PlaylistKind, SavedPlaylist};
use crate::settings::{
    AutoUpdate, CategoryPref, ChannelSort, DateFormat, Persisted, StreamFormat, SubtitleSettings, SyncClientState, SyncRole,
};
use client::{Fetched, Offer};

/// Raised when an older client could no longer talk to a newer hub.
pub const PROTOCOL_VERSION: u32 = 2;
/// Raised when the payload changes in a way older clients cannot read.
pub const SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_PORT: u16 = 47810;
/// What hubs advertise on the local network.
pub const MDNS_SERVICE: &str = "_openiptv._tcp";
/// What an older desktop is told when it tries to link to a hub as its Primary.
pub const NO_PRIMARY: &str = "Sync Hubs no longer take a Primary. Add playlists on the hub's admin page, and pair this device as a client.";

/// How long to wait before trying an unreachable hub again, after this many failures.
pub fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 30,
        2 => 2 * 60,
        _ => 10 * 60,
    })
}

/// A desktop could once be a sync server, and then a hub's Primary. Both load as Standalone.
/// Saving afterwards removes the old devices' keys, and a Primary's link to its hub, from the
/// secret store. The hub has already dropped that Primary. True when this needs saving.
pub fn forget_old_server(state: &mut Persisted) -> bool {
    let old_devices = !std::mem::take(&mut state.sync.devices).is_empty();
    let old_primary = state.sync.role == SyncRole::Off && state.sync.client.take().is_some();
    old_devices || old_primary
}

/// A device is one thing at a time. Changing role unlinks it, which keeps its copy of the
/// settings and makes that copy editable.
///
/// Leaving Use Sync Hub sets the link aside, and the hub keeps this device, so choosing Use Sync
/// Hub again takes it back without pairing (#77). The copies of the hub's playlists stay, and are
/// this device's own meanwhile. Coming back, the hub's next answer is the full list, which
/// replaces them.
pub fn set_role(state: &mut Persisted, role: SyncRole) {
    if state.sync.role != role {
        profiles::forget(state);
        // A PC that stops running a hub stops following it too (#83): that link is to itself,
        // and goes. The hub keeps the PC, which takes it back if it runs the hub again.
        let hosted = state.sync.role == SyncRole::Hub;
        if let Some(link) = state.sync.client.take().filter(|_| !hosted) {
            state.sync.parked = Some(link);
        }
        if role == SyncRole::Client {
            if let Some(mut link) = state.sync.parked.take() {
                link.revision.clear();
                state.sync.client = Some(link);
            }
        }
    }
    state.sync.role = role;
}

/// Leaves the hub for good, as declining its new list does: Standalone, with no link set aside.
/// The link it had, to tell the hub, if any.
pub fn unpair(state: &mut Persisted) -> Option<SyncClientState> {
    let link = state.sync.client.clone();
    set_role(state, SyncRole::Off);
    state.sync.parked = None;
    link
}

/// Removes the Sync Hub from this device for good (#98), as for a hub that is gone: the link,
/// and one Standalone set aside, go, and so do the playlists it sent, with their data, so
/// nothing is left that only that hub could change. This device's own playlists and its copy of
/// the settings stay. The link it had, to tell the hub if it still answers. A PC running a hub
/// is left as it is, since its link is to itself.
pub fn remove_hub(state: &mut Persisted) -> Option<SyncClientState> {
    if state.sync.role == SyncRole::Hub {
        return None;
    }
    let links: Vec<SyncClientState> = [state.sync.client.take(), state.sync.parked.take()].into_iter().flatten().collect();
    let sent: Vec<String> = links.iter().flat_map(|link| link.synced_ids.iter().cloned()).collect();
    profiles::forget(state);
    state.sync.role = SyncRole::Off;
    for id in &sent {
        state.remove_playlist(id);
    }
    links.into_iter().next()
}

/// Whether there is a hub to remove: one followed, or one Standalone set aside.
pub fn has_hub(state: &Persisted) -> bool {
    state.sync.role != SyncRole::Hub && (state.sync.client.is_some() || state.sync.parked.is_some())
}

/// The hub no longer knows this device, as after removing it on the admin page: the link goes,
/// so Use Sync Hub asks to pair again. The copies stay. True when this needs saving.
pub fn revoked(state: &mut Persisted) -> bool {
    if state.sync.client.is_none() && state.sync.parked.is_none() {
        return false;
    }
    profiles::forget(state);
    state.sync.client = None;
    state.sync.parked = None;
    true
}

/// A PC running a hub follows it, with the link the hub made for it (#83). Settings come next.
pub fn hosted(state: &mut Persisted, link: SyncClientState) {
    if state.sync.role == SyncRole::Hub {
        state.sync.client = Some(link);
    }
}

/// Saves a finished pairing. Settings come next.
pub fn paired(state: &mut Persisted, link: SyncClientState) {
    state.sync.role = SyncRole::Client;
    state.sync.client = Some(link);
    state.sync.parked = None;
}

/// Goes back to the hub's order and hiding for this playlist's categories. Forgetting the
/// revision makes the hub's next answer the full settings, so the caller fetches next.
/// True when this needs saving.
pub fn use_hub_categories(state: &mut Persisted, playlist_id: &str) -> bool {
    let Some(client) = state.sync.client.as_mut() else {
        return false;
    };
    let before = client.own_categories.len();
    client.own_categories.retain(|own| own != playlist_id);
    if client.own_categories.len() == before {
        return false;
    }
    client.revision.clear();
    true
}

/// The hub cannot be reached, or no longer knows this device. Its copy stays, and can
/// be edited here until it answers. Forgetting the revision makes its next answer the full
/// settings, which replace any such edit, because the hub wins. True when this needs saving.
pub fn server_unavailable(state: &mut Persisted) -> bool {
    let Some(client) = &mut state.sync.client else {
        return false;
    };
    client.unavailable = true;
    !std::mem::take(&mut client.revision).is_empty()
}

/// The paired hub now answers at another address, as `client::moved_to` confirmed. The next
/// fetch reads everything again, so addresses that point at the hub, such as an uploaded M3U
/// file's, follow it. True when this changed anything.
pub fn hub_moved(state: &mut Persisted, host: &str, port: u16) -> bool {
    let Some(client) = state.sync.client.as_mut() else {
        return false;
    };
    // A hub signed in to by its whole address, as behind a reverse proxy, stays at that address.
    if client.host == host && client.port == port || !client.url.is_empty() {
        return false;
    }
    client.host = host.to_string();
    client.port = port;
    client.revision.clear();
    true
}

/// The name to tell the hub, when it is not the one this device last gave it (#100).
pub fn name_to_tell(state: &Persisted, name: &str) -> Option<String> {
    let name = name.trim();
    let client = state.sync.following()?;
    (!name.is_empty() && client.name != name).then(|| name.to_string())
}

/// The hub has this device's new name.
pub fn told_name(state: &mut Persisted, name: &str) {
    if let Some(client) = state.sync.client.as_mut() {
        client.name = name.trim().to_string();
    }
}

/// The hub answered, so what it sends is read-only here again.
pub fn server_available(state: &mut Persisted) {
    if let Some(client) = &mut state.sync.client {
        client.unavailable = false;
    }
}

/// What a fetch means for this device.
#[derive(Debug, Clone, PartialEq)]
pub enum HubNews {
    NoChange,
    /// The list this device followed was removed. Its copy is now its own, and needs saving.
    ListRemoved,
    /// More of the list this device follows, for `apply_fetched` when the screen is free.
    Settings(Offer),
    /// A list after this device's was removed, or from a hub that once had a Primary. The
    /// viewer has to choose `accept_list` or to leave the hub.
    NewList(Offer),
}

/// Stops following the hub's list. What it sent stays and is this device's own from now on.
fn release_list(client: &mut SyncClientState) {
    client.source_id.clear();
    client.source_name.clear();
    client.synced_ids.clear();
    client.own_categories.clear();
    client.detached = true;
}

/// Works out what a fetch means. A device that pairs before ever following a list takes the
/// first one it finds without asking, since pairing was the asking, and nothing it has is lost.
pub fn understand_fetch(state: &mut Persisted, fetched: Fetched) -> HubNews {
    let Some(client) = state.sync.following_mut() else {
        return HubNews::NoChange;
    };
    match fetched {
        Fetched::NotModified => HubNews::NoChange,
        Fetched::NoList { revision, profiles } => {
            client.revision = revision;
            if client.source_id.is_empty() {
                self::profiles::heard(state, profiles);
                return HubNews::NoChange;
            }
            // Without the hub's playlists there is nothing for a profile to hold.
            self::profiles::forget(state);
            if let Some(client) = state.sync.client.as_mut() {
                release_list(client);
            }
            HubNews::ListRemoved
        }
        Fetched::Updated(offer) => {
            if offer.source_id == client.source_id || (client.source_id.is_empty() && !client.detached) {
                return HubNews::Settings(offer);
            }
            if !client.source_id.is_empty() {
                self::profiles::forget(state);
                if let Some(client) = state.sync.client.as_mut() {
                    release_list(client);
                }
            }
            HubNews::NewList(offer)
        }
    }
}

fn follow(client: &mut SyncClientState, offer: &Offer) {
    client.revision.clone_from(&offer.revision);
    client.synced_ids = offer.payload.playlist_ids();
    let synced = &client.synced_ids;
    client.own_categories.retain(|id| synced.contains(id));
    client.source_id.clone_from(&offer.source_id);
    client.source_name.clone_from(&offer.source_name);
    client.detached = false;
}

/// Applies more of the list this device follows. True when anything changed.
pub fn apply_fetched(state: &mut Persisted, offer: &Offer) -> bool {
    let previous = state.sync.client.as_ref().map(|client| client.synced_ids.clone()).unwrap_or_default();
    // First, so a profile closing hands its category order back before the hub's is applied.
    let profiles_changed = profiles::heard(state, offer.profiles.clone());
    let changed = offer.payload.apply_to(state, &previous);
    if let Some(client) = &mut state.sync.client {
        follow(client, offer);
    }
    let arrived = profiles::arrived(state, &newly_synced(state, &previous));
    profiles_changed || changed || arrived
}

/// The hub's playlists this device follows now that it did not before.
fn newly_synced(state: &Persisted, previous: &[String]) -> Vec<String> {
    let now = state.sync.client.as_ref().map(|client| client.synced_ids.clone()).unwrap_or_default();
    now.into_iter().filter(|id| !previous.contains(id)).collect()
}

/// The viewer accepted a new list, so it replaces this device's settings, including any
/// playlist added here. Favourites and watch history stay, as they always do.
pub fn accept_list(state: &mut Persisted, offer: &Offer) {
    let local: Vec<String> = state
        .playlists
        .iter()
        .filter(|playlist| !matches!(playlist.kind, PlaylistKind::M3uText))
        .map(|playlist| playlist.id.clone())
        .collect();
    if let Some(client) = &mut state.sync.client {
        client.own_categories.clear();
    }
    let previous = state.sync.client.as_ref().map(|client| client.synced_ids.clone()).unwrap_or_default();
    profiles::heard(state, offer.profiles.clone());
    offer.payload.apply_to(state, &local);
    if let Some(client) = &mut state.sync.client {
        follow(client, offer);
    }
    profiles::arrived(state, &newly_synced(state, &previous));
}

/// `GET /v1/info`, which needs no pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub server_id: String,
    pub name: String,
    pub protocol: u32,
    pub pairing_open: bool,
    /// Always false now. Older apps still read it.
    pub has_primary: bool,
    /// The hub has a list for devices to follow.
    #[serde(default)]
    pub has_own_list: bool,
}

/// What one playlist keeps apart from the others.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistPrefs {
    pub live_categories: Vec<CategoryPref>,
    pub movie_categories: Vec<CategoryPref>,
    pub series_categories: Vec<CategoryPref>,
    pub locked_items: Vec<String>,
    pub locked_categories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncedSettings {
    pub user_agent: String,
    pub time_format_24h: bool,
    /// Missing from devices and hubs from before 0.1.26, which then mean Long.
    #[serde(default)]
    pub date_format: DateFormat,
    pub live_stream_format: StreamFormat,
    pub live_channel_sort: ChannelSort,
    pub auto_update: AutoUpdate,
    pub subtitles: SubtitleSettings,
    pub language: String,
    pub parental_enabled: bool,
    pub parental_pin_hash: String,
    pub tmdb_api_key: String,
    /// The wait before "Are you still watching?", in minutes; 0 for the app's own (#115).
    /// Missing from hubs and devices before 0.2.10.
    #[serde(default)]
    pub still_watching_minutes: u32,
}

/// Everything a hub hands to its clients. Catalogs are not here: a client fetches
/// its own from each playlist's source. Watch history and favorites stay on each device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncPayload {
    pub schema: u32,
    pub playlists: Vec<SavedPlaylist>,
    /// By playlist id. A sorted map, so the same settings always read the same.
    pub prefs: BTreeMap<String, PlaylistPrefs>,
    pub settings: SyncedSettings,
}

impl SyncPayload {
    pub fn from_state(state: &Persisted) -> Self {
        let playlists: Vec<SavedPlaylist> = state
            .playlists
            .iter()
            .filter(|playlist| !matches!(playlist.kind, PlaylistKind::M3uText))
            .cloned()
            .collect();
        let prefs = playlists
            .iter()
            .map(|playlist| (playlist.id.clone(), prefs_of(state, &playlist.id)))
            .collect();
        Self {
            schema: SCHEMA_VERSION,
            playlists,
            prefs,
            settings: SyncedSettings {
                user_agent: state.user_agent.clone(),
                time_format_24h: state.time_format_24h,
                date_format: state.date_format,
                live_stream_format: state.live_stream_format,
                live_channel_sort: state.live_channel_sort,
                auto_update: state.auto_update,
                subtitles: state.subtitles.clone(),
                language: state.language.clone(),
                parental_enabled: state.parental_enabled,
                parental_pin_hash: state.parental_pin_hash.clone(),
                tmdb_api_key: state.tmdb_api_key.clone(),
                still_watching_minutes: state.still_watching_minutes,
            },
        }
    }

    /// Make this device match the hub. The hub wins for all it sends, except the order and
    /// hiding of categories the viewer changed here (`Persisted::categories_are_own`). A playlist
    /// added on this device stays, and what the hub no longer lists is removed.
    /// True when anything changed.
    pub fn apply_to(&self, state: &mut Persisted, previously_synced: &[String]) -> bool {
        let before = SyncPayloadView::of(state);
        let active_id = state.playlists.get(state.active_playlist).map(|playlist| playlist.id.clone());
        let on_demo = state
            .playlists
            .get(state.active_playlist)
            .is_some_and(|playlist| matches!(playlist.kind, PlaylistKind::M3uText));

        for id in previously_synced {
            if !self.playlists.iter().any(|playlist| playlist.id == *id) {
                state.remove_playlist(id);
            }
        }
        for playlist in &self.playlists {
            match state.playlists.iter_mut().find(|known| known.id == playlist.id) {
                Some(slot) => *slot = playlist.clone(),
                None => state.playlists.push(playlist.clone()),
            }
        }
        // Someone pairing a new TV wants to see their playlist, not the demo. After that,
        // what is open is up to them.
        let wanted = if on_demo && previously_synced.is_empty() {
            self.playlists.first().map(|playlist| playlist.id.clone())
        } else {
            active_id
        };
        if let Some(index) = wanted.and_then(|id| state.playlists.iter().position(|playlist| playlist.id == id)) {
            state.active_playlist = index;
        }
        for (id, prefs) in &self.prefs {
            let keep_order = state.categories_are_own(id);
            set_prefs(state, id, prefs, keep_order);
        }

        let settings = &self.settings;
        state.user_agent.clone_from(&settings.user_agent);
        state.time_format_24h = settings.time_format_24h;
        state.date_format = settings.date_format;
        state.live_stream_format = settings.live_stream_format;
        state.live_channel_sort = settings.live_channel_sort;
        state.auto_update = settings.auto_update;
        state.subtitles = settings.subtitles.clone();
        state.language = crate::i18n::Language::from_setting(&settings.language).setting().to_string();
        crate::i18n::set_language(state.shown_language());
        state.parental_enabled = settings.parental_enabled;
        state.parental_pin_hash.clone_from(&settings.parental_pin_hash);
        state.tmdb_api_key.clone_from(&settings.tmdb_api_key);
        state.still_watching_minutes = settings.still_watching_minutes;
        before != SyncPayloadView::of(state)
    }

    pub fn playlist_ids(&self) -> Vec<String> {
        self.playlists.iter().map(|playlist| playlist.id.clone()).collect()
    }
}

/// The parts of the state a payload can change, to tell whether it changed them.
#[derive(PartialEq)]
struct SyncPayloadView {
    payload: SyncPayload,
    active: usize,
}

impl SyncPayloadView {
    fn of(state: &Persisted) -> Self {
        Self { payload: SyncPayload::from_state(state), active: state.active_playlist }
    }
}

fn prefs_of(state: &Persisted, id: &str) -> PlaylistPrefs {
    if state.data_owner.as_deref() == Some(id) {
        return PlaylistPrefs {
            live_categories: state.live_categories.clone(),
            movie_categories: state.movie_categories.clone(),
            series_categories: state.series_categories.clone(),
            locked_items: state.locked_items.clone(),
            locked_categories: state.locked_categories.clone(),
        };
    }
    let Some(data) = state.playlist_data.get(id) else {
        return PlaylistPrefs::default();
    };
    PlaylistPrefs {
        live_categories: data.live_categories.clone(),
        movie_categories: data.movie_categories.clone(),
        series_categories: data.series_categories.clone(),
        locked_items: data.locked_items.clone(),
        locked_categories: data.locked_categories.clone(),
    }
}

/// Locks always come from the hub. `keep_order` leaves the categories' order and hiding as the
/// viewer set them here.
fn set_prefs(state: &mut Persisted, id: &str, prefs: &PlaylistPrefs, keep_order: bool) {
    let prefs = prefs.clone();
    if state.data_owner.as_deref() == Some(id) {
        if !keep_order {
            state.live_categories = prefs.live_categories;
            state.movie_categories = prefs.movie_categories;
            state.series_categories = prefs.series_categories;
        }
        state.locked_items = prefs.locked_items;
        state.locked_categories = prefs.locked_categories;
        return;
    }
    let data = state.playlist_data.entry(id.to_string()).or_default();
    if !keep_order {
        data.live_categories = prefs.live_categories;
        data.movie_categories = prefs.movie_categories;
        data.series_categories = prefs.series_categories;
    }
    data.locked_items = prefs.locked_items;
    data.locked_categories = prefs.locked_categories;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::tests::with_playlists;
    use crate::settings::{demo_playlist, CategoryMove, SyncMode};
    use crate::playlist::ItemKind;

    fn server_state() -> Persisted {
        let mut state = with_playlists();
        state.switch_playlist_data("x");
        crate::settings::sync_categories(&mut state.live_categories, ["News", "Sports"].map(String::from));
        state.move_category(ItemKind::Live, "Sports", CategoryMove::Top);
        state.locked_categories.push("Live:Kids".into());
        state.time_format_24h = true;
        state
    }

    #[test]
    fn the_demo_is_not_sent_and_each_playlist_brings_its_own_prefs() {
        let payload = SyncPayload::from_state(&server_state());
        assert_eq!(payload.playlist_ids(), vec!["x", "m"]);
        assert_eq!(payload.prefs["x"].live_categories[0].name, "Sports");
        assert_eq!(payload.prefs["x"].locked_categories, vec!["Live:Kids"]);
        assert!(payload.prefs["m"].live_categories.is_empty());
    }

    #[test]
    fn a_new_client_gets_everything_and_leaves_the_demo() {
        let payload = SyncPayload::from_state(&server_state());
        let mut client = Persisted::default();
        assert!(payload.apply_to(&mut client, &[]));
        assert_eq!(client.playlists.len(), 3);
        assert_eq!(client.playlists[client.active_playlist].id, "x");
        assert!(client.time_format_24h);
        assert_eq!(client.playlist_data["x"].live_categories[0].name, "Sports");
        assert_eq!(client.playlist_data["x"].locked_categories, vec!["Live:Kids"]);
    }

    #[test]
    fn prefs_of_the_open_playlist_land_where_it_reads_them() {
        let payload = SyncPayload::from_state(&server_state());
        let mut client = Persisted::default();
        payload.apply_to(&mut client, &[]);
        client.switch_playlist_data("x");
        assert_eq!(client.live_categories[0].name, "Sports");
        assert!(!payload.apply_to(&mut client, &["x".into(), "m".into()]), "nothing new came in");
        assert_eq!(client.live_categories[0].name, "Sports");
    }

    #[test]
    fn local_data_survives_and_the_server_can_remove_what_it_sent() {
        let mut client = Persisted::default();
        let mut payload = SyncPayload::from_state(&server_state());
        payload.apply_to(&mut client, &[]);

        // A playlist added on this device, and something watched.
        let mut local = demo_playlist();
        local.id = "local".into();
        local.kind = PlaylistKind::M3uUrl("http://list.invalid/a.m3u".into());
        client.playlists.push(local);
        client.switch_playlist_data("x");
        client.favorite_ids.push("vod-1".into());

        let synced = payload.playlist_ids();
        payload.playlists.retain(|playlist| playlist.id != "m");
        assert!(payload.apply_to(&mut client, &synced));
        let ids: Vec<&str> = client.playlists.iter().map(|playlist| playlist.id.as_str()).collect();
        assert_eq!(ids, vec!["demo", "x", "local"]);
        assert_eq!(client.favorite_ids, vec!["vod-1"]);
        assert_eq!(client.playlists[client.active_playlist].id, "x", "the open playlist stays open");
    }

    #[test]
    fn going_back_to_the_demo_is_not_undone_by_the_next_sync() {
        let mut server = server_state();
        let mut client = Persisted::default();
        SyncPayload::from_state(&server).apply_to(&mut client, &[]);
        client.active_playlist = 0;
        server.time_format_24h = false;
        SyncPayload::from_state(&server).apply_to(&mut client, &["x".into(), "m".into()]);
        assert_eq!(client.playlists[client.active_playlist].id, "demo");
    }

    #[test]
    fn removing_the_open_playlist_leaves_a_valid_one_open() {
        let server = server_state();
        let mut client = Persisted::default();
        let mut payload = SyncPayload::from_state(&server);
        payload.apply_to(&mut client, &[]);
        let synced = payload.playlist_ids();
        payload.playlists.clear();
        payload.prefs.clear();
        assert!(payload.apply_to(&mut client, &synced));
        assert_eq!(client.playlists.len(), 1);
        assert_eq!(client.playlists[client.active_playlist].id, "demo");
    }

    fn link() -> SyncClientState {
        SyncClientState {
            server_id: "s".into(),
            server_name: "Hub".into(),
            host: "192.0.2.1".into(),
            port: DEFAULT_PORT,
            device_id: "me".into(),
            key: "k".into(),
            ..SyncClientState::default()
        }
    }

    fn offer(source: &str) -> Offer {
        offer_of(source, &server_state())
    }

    fn offer_of(source: &str, state: &Persisted) -> Offer {
        Offer {
            revision: format!("rev-{source}-{}", state.time_format_24h),
            source_id: source.into(),
            source_name: format!("{source} hub"),
            payload: Box::new(SyncPayload::from_state(state)),
            profiles: None,
        }
    }

    /// A device that has taken this hub's list.
    fn following(source: &str) -> Persisted {
        let mut client = Persisted::default();
        paired(&mut client, link());
        let HubNews::Settings(first) = understand_fetch(&mut client, Fetched::Updated(offer(source))) else {
            panic!("the first list needs no asking");
        };
        assert!(apply_fetched(&mut client, &first));
        client
    }

    /// A hub playlist that leaves a device for a while, and comes back, brings the open
    /// profile's favourites and progress back with it (#102). It came back empty, which the next
    /// profile sync took as the viewer clearing everything, and the hub's copy was wiped.
    #[test]
    fn a_playlist_coming_back_brings_the_open_profiles_data_and_wipes_nothing() {
        use crate::settings::{SavedItem, WatchEntry, WatchKind};
        let mut tv = following("a");
        let list = vec![profiles::ProfileSummary { id: "ann".into(), name: "Ann".into(), ..Default::default() }];
        profiles::heard(&mut tv, Some(list.clone()));
        assert_eq!(profiles::pick(&mut tv, "ann", ""), profiles::PickOutcome::Opened);
        tv.switch_playlist_data("x");
        tv.toggle_favorite(SavedItem { id: "film".into(), title: "Film".into(), group: "G".into(), kind: ItemKind::Movie, poster: None, media: String::new() });
        tv.upsert_watch(WatchEntry { id: "film".into(), title: "Film".into(), kind: WatchKind::Movie, parent_id: String::new(), poster: None, completed: false, position_secs: 30.0, duration_secs: 100.0, updated_at: 0 });
        let hub = profiles::merge(&profiles::ProfileDoc::default(), &profiles::outgoing(&mut tv).unwrap().doc, crate::settings::now_ms());
        profiles::received(&mut tv, "ann", hub.clone());

        // The hub's list leaves x out for a while, then has it again.
        let mut without = server_state();
        without.remove_playlist("x");
        let mut gone = offer_of("a", &without);
        gone.revision = "r2".into();
        gone.profiles = Some(list.clone());
        apply_fetched(&mut tv, &gone);
        assert!(!tv.playlists.iter().any(|playlist| playlist.id == "x"));
        std::thread::sleep(std::time::Duration::from_millis(5));
        let mut back = offer("a");
        back.revision = "r3".into();
        back.profiles = Some(list);
        apply_fetched(&mut tv, &back);

        let hub = profiles::merge(&hub, &profiles::outgoing(&mut tv).unwrap().doc, crate::settings::now_ms());
        assert_eq!(hub.playlists["x"].favorites.value, vec!["film"], "the hub's copy keeps the favourite");
        assert!(hub.playlists["x"].history["film"].value.is_some(), "and the progress");
        tv.switch_playlist_data("x");
        assert_eq!(tv.favorite_ids, vec!["film"], "and both are back here");
        assert_eq!(tv.watch_history.len(), 1);
    }

    #[test]
    fn modes_follow_the_link() {
        let mut state = Persisted::default();
        assert_eq!(state.sync_mode(), SyncMode::Standalone);
        set_role(&mut state, SyncRole::Hub);
        assert_eq!(state.sync_mode(), SyncMode::Standalone, "a PC running a hub keeps its own settings");
        assert_eq!(state.managed_by(), None);
        assert!(state.sync_note().unwrap().contains("runs a Sync Hub"));

        let mut client = following("a");
        assert_eq!(client.sync_mode(), SyncMode::ClientPaired);
        server_unavailable(&mut client);
        assert_eq!(client.sync_mode(), SyncMode::ClientDisconnected);
        server_available(&mut client);
        assert_eq!(client.sync_mode(), SyncMode::ClientPaired);
    }

    #[test]
    fn leaving_the_client_role_unlinks_and_makes_the_copy_editable() {
        let mut client = following("a");
        assert_eq!(client.managed_by(), Some("a hub"));
        assert!(client.playlist_is_synced("x"));
        assert!(client.sync.client.as_ref().unwrap().revision.starts_with("rev-a"));

        set_role(&mut client, SyncRole::Off);
        assert_eq!(client.managed_by(), None);
        assert!(!client.playlist_is_synced("x"));
        assert!(client.playlists.iter().any(|playlist| playlist.id == "x"), "the copy stays");
    }

    #[test]
    fn the_list_going_away_makes_the_copy_this_devices_own_for_good() {
        let mut client = following("a");
        let news = understand_fetch(&mut client, Fetched::NoList { revision: "none".into(), profiles: None });
        assert_eq!(news, HubNews::ListRemoved);
        assert_eq!(client.sync_mode(), SyncMode::ClientDisconnected);
        assert_eq!(client.managed_by(), None);
        assert!(!client.playlist_is_synced("x"));
        assert!(client.playlists.iter().any(|playlist| playlist.id == "x"), "the copy stays");
        assert!(client.sync_note().unwrap().contains("no playlists for this device"));

        // Unlike the hub being away, this outlasts the app.
        let reloaded: Persisted = serde_json::from_str(&serde_json::to_string(&client).unwrap()).unwrap();
        assert_eq!(reloaded.sync_mode(), SyncMode::ClientDisconnected);
        assert!(!reloaded.playlist_is_synced("x"));

        // Hearing it again is no news.
        assert_eq!(understand_fetch(&mut client, Fetched::NoList { revision: "none".into(), profiles: None }), HubNews::NoChange);
    }

    #[test]
    fn a_new_list_has_to_be_accepted_after_a_gap() {
        let mut client = following("a");
        understand_fetch(&mut client, Fetched::NoList { revision: "none".into(), profiles: None });
        assert!(matches!(understand_fetch(&mut client, Fetched::Updated(offer("a"))), HubNews::NewList(_)));
        assert_eq!(client.sync_mode(), SyncMode::ClientDisconnected, "writable until the viewer answers");
    }

    #[test]
    fn a_hub_that_dropped_its_primary_asks_before_its_own_list_replaces_anything() {
        // Saved by an older app, while following a desktop that was the hub's Primary.
        let old = r#"{"sync":{"role":"Client","client":{"server_id":"s","server_name":"Hub","host":"h","port":47810,"device_id":"me","revision":"r","primary_id":"pc","primary_name":"Living Room PC","synced_ids":["x"]}}}"#;
        let mut client: Persisted = serde_json::from_str(old).unwrap();
        assert_eq!(client.managed_by(), Some("Living Room PC"));
        let HubNews::NewList(_) = understand_fetch(&mut client, Fetched::Updated(offer("hub"))) else {
            panic!("expected a question");
        };
        assert_eq!(client.managed_by(), None, "the Primary is gone, whatever the answer");
        assert!(!client.playlist_is_synced("x"));
    }

    #[test]
    fn more_of_the_same_list_needs_no_asking() {
        let mut client = following("a");
        assert!(matches!(understand_fetch(&mut client, Fetched::Updated(offer("a"))), HubNews::Settings(_)));
        assert_eq!(understand_fetch(&mut client, Fetched::NotModified), HubNews::NoChange);
    }

    #[test]
    fn pairing_with_an_empty_hub_then_finding_a_first_list_needs_no_asking() {
        let mut client = Persisted::default();
        paired(&mut client, link());
        assert_eq!(understand_fetch(&mut client, Fetched::NoList { revision: "none".into(), profiles: None }), HubNews::NoChange);
        assert_eq!(client.sync_mode(), SyncMode::ClientDisconnected);
        assert!(client.sync_note().unwrap().contains("nothing to send yet"));
        assert!(matches!(understand_fetch(&mut client, Fetched::Updated(offer("a"))), HubNews::Settings(_)));
    }

    #[test]
    fn accepting_replaces_local_playlists_and_goes_back_to_read_only() {
        let mut client = following("a");
        understand_fetch(&mut client, Fetched::NoList { revision: "none".into(), profiles: None });
        let mut local = demo_playlist();
        local.id = "local".into();
        local.kind = PlaylistKind::M3uUrl("http://list.invalid/a.m3u".into());
        client.playlists.push(local);
        client.favorite_ids.push("vod-1".into());

        let mut from_b = offer("b");
        from_b.payload.playlists.retain(|playlist| playlist.id != "m");
        accept_list(&mut client, &from_b);

        let ids: Vec<&str> = client.playlists.iter().map(|playlist| playlist.id.as_str()).collect();
        assert_eq!(ids, vec!["demo", "x"], "the local playlist and the old list's are gone");
        assert_eq!(client.favorite_ids, vec!["vod-1"], "favourites stay on each device");
        assert_eq!(client.sync_mode(), SyncMode::ClientPaired);
        assert_eq!(client.managed_by(), Some("b hub"));
        assert!(client.playlist_is_synced("x"));
        assert!(client.sync.client.as_ref().unwrap().revision.starts_with("rev-b"));
    }

    #[test]
    fn removing_the_hub_takes_its_playlists_and_keeps_this_devices_own() {
        for set_aside in [false, true] {
            let mut client = following("a");
            let mut local = client.playlists[0].clone();
            local.id = "mine".into();
            local.name = "Mine".into();
            client.playlists.push(local);
            let sent = client.sync.client.as_ref().unwrap().synced_ids.clone();
            assert!(!sent.is_empty());
            if set_aside {
                set_role(&mut client, SyncRole::Off);
                assert!(client.sync.parked.is_some());
            }
            assert!(has_hub(&client));
            assert!(remove_hub(&mut client).is_some(), "the link comes back, to tell the hub");
            assert!(!has_hub(&client));
            assert!(client.sync.client.is_none() && client.sync.parked.is_none());
            assert_eq!(client.sync_mode(), SyncMode::Standalone);
            assert!(client.playlists.iter().all(|playlist| !sent.contains(&playlist.id)), "the hub's playlists are gone");
            assert!(client.playlists.iter().any(|playlist| playlist.id == "mine"), "this device's own stay");
            assert!(client.active_playlist < client.playlists.len());
        }
    }

    #[test]
    fn a_pc_running_a_hub_keeps_its_link() {
        let mut host = following("a");
        host.sync.role = SyncRole::Hub;
        assert!(!has_hub(&host));
        assert!(remove_hub(&mut host).is_none());
        assert!(host.sync.client.is_some());
    }

    #[test]
    fn declining_keeps_everything_and_leaves_the_hub() {
        let mut client = following("a");
        understand_fetch(&mut client, Fetched::NoList { revision: "none".into(), profiles: None });
        let before = client.playlists.clone();
        assert!(unpair(&mut client).is_some(), "the link comes back, to tell the hub");
        assert_eq!(client.sync_mode(), SyncMode::Standalone);
        assert_eq!(client.playlists, before);
        assert!(client.sync.client.is_none());
        assert!(client.sync.parked.is_none(), "nothing is set aside to come back to");
    }

    #[test]
    fn another_role_sets_the_link_aside_and_use_sync_hub_takes_it_back() {
        for other in [SyncRole::Off, SyncRole::Hub] {
            let mut client = following("a");
            let key = client.sync.client.as_ref().unwrap().key.clone();
            set_role(&mut client, other);
            assert!(client.sync.client.is_none());
            assert_eq!(client.managed_by(), None, "the copy is this device's own meanwhile");
            assert!(client.sync.parked.is_some());

            set_role(&mut client, SyncRole::Client);
            let link = client.sync.client.as_ref().expect("no pairing again");
            assert_eq!(link.key, key);
            assert!(link.revision.is_empty(), "the hub's next answer is the full list");
            assert!(client.sync.parked.is_none());
            assert!(client.playlist_is_synced("x"));
        }
    }

    #[test]
    fn a_device_the_hub_removed_pairs_again() {
        let mut client = following("a");
        assert!(revoked(&mut client));
        assert!(client.sync.client.is_none() && client.sync.parked.is_none());
        assert!(client.playlists.iter().any(|playlist| playlist.id == "x"), "the copy stays");
        set_role(&mut client, SyncRole::Off);
        set_role(&mut client, SyncRole::Client);
        assert!(client.sync.client.is_none(), "Use Sync Hub shows pairing");
        assert!(!revoked(&mut client), "nothing to save the second time");
    }

    #[test]
    fn settings_can_be_edited_while_the_hub_is_away_and_the_hub_wins_when_it_returns() {
        let mut client = following("a");
        let sent = offer("a");
        assert_eq!(client.sync_note().as_deref(), Some("Managed by a hub"));

        assert!(server_unavailable(&mut client), "the forgotten revision must be saved");
        assert!(!server_unavailable(&mut client), "and only needs saving once");
        assert_eq!(client.managed_by(), None);
        assert!(!client.playlist_is_synced("x"));
        assert!(client.sync_note().unwrap().contains("not available"));
        assert!(client.playlists.iter().any(|playlist| playlist.id == "x"), "the copy stays");
        assert_eq!(client.sync.client.as_ref().unwrap().synced_ids, sent.payload.playlist_ids());

        // Whether it is away does not outlast the app, or the next launch could not lock again.
        let reloaded: Persisted = serde_json::from_str(&serde_json::to_string(&client).unwrap()).unwrap();
        assert_eq!(reloaded.managed_by(), Some("a hub"));
        assert!(reloaded.sync.client.as_ref().unwrap().revision.is_empty(), "so the hub's copy comes back");

        client.time_format_24h = !sent.payload.settings.time_format_24h;
        server_available(&mut client);
        assert_eq!(client.managed_by(), Some("a hub"));
        assert!(client.playlist_is_synced("x"));
        assert!(apply_fetched(&mut client, &sent));
        assert_eq!(client.time_format_24h, sent.payload.settings.time_format_24h, "the hub wins");
    }

    fn live_order(state: &Persisted) -> Vec<String> {
        state.live_categories.iter().map(|pref| pref.name.clone()).collect()
    }

    #[test]
    fn categories_follow_the_hub_until_the_viewer_reorders_them_here() {
        let mut hub = server_state();
        let mut client = following("a");
        client.switch_playlist_data("x");
        assert_eq!(live_order(&client), ["Sports", "News"]);
        assert!(!client.categories_are_own("x"));

        // The hub changes its order, and a device that changed nothing takes it.
        hub.move_category(ItemKind::Live, "News", CategoryMove::Top);
        apply_fetched(&mut client, &offer_of("a", &hub));
        assert_eq!(live_order(&client), ["News", "Sports"]);

        // The viewer changes it here, and from then on it stays.
        client.move_category(ItemKind::Live, "Sports", CategoryMove::Top);
        client.set_category_hidden(ItemKind::Live, "News", true);
        assert!(client.categories_are_own("x"));
        assert!(!client.categories_are_own("m"), "only the playlist that changed");
        hub.move_category(ItemKind::Live, "Sports", CategoryMove::Top);
        hub.move_category(ItemKind::Live, "News", CategoryMove::Top);
        hub.locked_categories.push("Live:Sports".into());
        hub.time_format_24h = false;
        apply_fetched(&mut client, &offer_of("a", &hub));
        assert_eq!(live_order(&client), ["Sports", "News"]);
        assert!(client.category_hidden(ItemKind::Live, "News"));
        assert!(client.locked_categories.contains(&"Live:Sports".to_string()), "locks still come from the hub");
        assert!(!client.time_format_24h, "and so does everything else");

        // It lasts, and going back to the hub's order asks for everything again.
        let mut client: Persisted = serde_json::from_str(&serde_json::to_string(&client).unwrap()).unwrap();
        assert!(client.categories_are_own("x"));
        assert!(use_hub_categories(&mut client, "x"));
        assert!(!use_hub_categories(&mut client, "x"), "only once");
        assert!(client.sync.client.as_ref().unwrap().revision.is_empty());
        apply_fetched(&mut client, &offer_of("a", &hub));
        assert_eq!(live_order(&client), ["News", "Sports"]);
        assert!(!client.category_hidden(ItemKind::Live, "News"));
    }

    #[test]
    fn a_playlist_of_this_devices_own_never_counts_as_reordered_from_the_hub() {
        let mut client = following("a");
        let mut local = demo_playlist();
        local.id = "local".into();
        client.playlists.push(local);
        client.switch_playlist_data("local");
        crate::settings::sync_categories(&mut client.live_categories, ["A", "B"].map(String::from));
        client.move_category(ItemKind::Live, "B", CategoryMove::Top);
        assert!(client.sync.client.as_ref().unwrap().own_categories.is_empty());
    }

    #[test]
    fn retries_slow_down() {
        let waits: Vec<u64> = (1..=4).map(|failures| retry_delay(failures).as_secs()).collect();
        assert_eq!(waits, vec![30, 120, 600, 600]);
    }

    #[test]
    fn an_old_server_role_loads_as_standalone() {
        let old = r#"{"sync":{"role":"Server","server_id":"s","server_name":"PC","port":47810,"devices":[{"id":"d","name":"TV"}],"client":null}}"#;
        let mut state: Persisted = serde_json::from_str(old).unwrap();
        assert_eq!(state.sync.role, SyncRole::Off);
        assert_eq!(state.sync_mode(), SyncMode::Standalone);
        assert_eq!(state.sync.devices.len(), 1, "read, so its key can be found and removed");
        assert!(forget_old_server(&mut state));
        assert!(!forget_old_server(&mut state));
    }

    #[test]
    fn an_old_primary_loads_as_standalone_and_forgets_its_hub() {
        let old = r#"{"sync":{"role":"Primary","port":47810,"client":{"server_id":"s","server_name":"Hub","host":"h","port":47810,"device_id":"pc"}}}"#;
        let mut state: Persisted = serde_json::from_str(old).unwrap();
        assert_eq!(state.sync.role, SyncRole::Off);
        assert_eq!(state.sync_mode(), SyncMode::Standalone);
        assert_eq!(state.sync_note(), None);
        assert!(forget_old_server(&mut state), "so its key leaves the secret store");
        assert!(state.sync.client.is_none());
        assert!(!forget_old_server(&mut state));
    }

    #[test]
    fn the_hub_sets_a_language_there_is_a_translation_for() {
        let mut payload = SyncPayload::from_state(&server_state());
        payload.settings.language = "German".into();
        let mut client = Persisted::default();
        payload.apply_to(&mut client, &[]);
        assert_eq!(client.language, "English");
        payload.settings.language = "Spanish".into();
        payload.apply_to(&mut client, &[]);
        assert_eq!(client.language, "Spanish");
    }

    #[test]
    fn the_server_can_rename_the_open_playlist() {
        let mut server = server_state();
        let mut client = Persisted::default();
        SyncPayload::from_state(&server).apply_to(&mut client, &[]);
        server.playlists.iter_mut().find(|playlist| playlist.id == "x").unwrap().name = "Renamed".into();
        assert!(SyncPayload::from_state(&server).apply_to(&mut client, &["x".into(), "m".into()]));
        assert_eq!(client.playlists[client.active_playlist].name, "Renamed");
    }
}
