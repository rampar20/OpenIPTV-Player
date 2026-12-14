//! Roaming profiles. A Sync Hub with profiles turned on keeps each person's favourites, watch
//! progress, Recently Viewed, and their own category order for the hub's playlists, and every
//! device they open their profile on picks it up. See docs/SYNC_HUB.md.
//!
//! Each part of a profile carries the time it last changed, and two copies merge by taking the
//! newer of each part: the favourites list as a whole, the category order as a whole, and each
//! title's progress on its own. The hub and the devices merge the same way, so a device that was
//! offline loses nothing it changed, and the latest change wins wherever two disagree.
//!
//! Only the hub's playlists are in a profile, because only they are the same on every device.
//! A device's own data for them is kept aside while a profile is open, and comes back if the hub
//! turns profiles off or the device leaves the hub. Playlists added on the device are untouched.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::parental::{check_pin, PinCheck};
use crate::playlist::ItemKind;
use crate::settings::{now_ms, sync_categories, CategoryMove, CategoryPref, HomeChoice, Persisted, PlaylistData, SavedItem, WatchEntry};

/// How long a removed title is remembered as removed, so that a device which last synced before
/// the removal does not bring it back. A device offline for longer may.
const TOMBSTONE_LIFETIME_MS: u64 = 180 * 24 * 60 * 60 * 1000;

/// A value and when it last changed, in milliseconds since 1970. The later one wins a merge.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stamped<T> {
    pub at: u64,
    pub value: T,
}

impl<T: Clone> Stamped<T> {
    /// The newer of two. On a tie, `self`, so both sides of a merge agree.
    fn newer(&self, other: &Self) -> Self {
        if other.at > self.at {
            other.clone()
        } else {
            self.clone()
        }
    }
}

/// A playlist's categories as one person ordered and hid them, instead of the hub's order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnCategories {
    pub live: Vec<CategoryPref>,
    pub movie: Vec<CategoryPref>,
    pub series: Vec<CategoryPref>,
}

impl OwnCategories {
    fn kind(&self, kind: ItemKind) -> &Vec<CategoryPref> {
        match kind {
            ItemKind::Live => &self.live,
            ItemKind::Movie => &self.movie,
            ItemKind::Series => &self.series,
        }
    }

    fn of_kind(&mut self, kind: ItemKind) -> &mut Vec<CategoryPref> {
        match kind {
            ItemKind::Live => &mut self.live,
            ItemKind::Movie => &mut self.movie,
            ItemKind::Series => &mut self.series,
        }
    }
}

/// One person's data for one of the hub's playlists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistDoc {
    /// In the person's order.
    pub favorites: Stamped<Vec<String>>,
    /// None follows the hub's order.
    pub categories: Stamped<Option<OwnCategories>>,
    /// By watch id. None marks a title removed from the history, until it is old enough to forget.
    /// Recently Viewed is in the order of `at`.
    pub history: BTreeMap<String, Stamped<Option<WatchEntry>>>,
    /// How to list each favourite and watched title without its playlist loaded.
    pub items: BTreeMap<String, SavedItem>,
    /// The Modern Home Screen's rows (#105). None shows the default.
    pub home: Stamped<Option<HomeChoice>>,
}

/// One person's data, by playlist id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileDoc {
    pub playlists: BTreeMap<String, PlaylistDoc>,
}

/// What devices are told about a profile. The PIN's hash lets a device check it while the hub
/// is away. Empty means no PIN.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub pin_hash: String,
    /// A small square JPEG or PNG in base64, set on the hub's page. Empty shows the initial.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub picture: String,
    /// Locked categories and titles are left out of every list, instead of asking for the PIN.
    /// Set on the hub's page, for a child's profile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_locked: bool,
}

impl ProfileSummary {
    /// The picture's bytes, for a screen to draw. None when there is none.
    pub fn picture_bytes(&self) -> Option<Vec<u8>> {
        (!self.picture.is_empty()).then(|| super::crypto::decode(&self.picture)).flatten()
    }
}

/// The largest picture a profile may have, decoded. The hub's page shrinks one to fit, and it
/// travels with the profile list to every device.
pub const MAX_PICTURE_BYTES: usize = 12 * 1024;

/// Why a picture in base64 cannot be a profile's, or None if it can.
pub fn picture_problem(picture: &str) -> Option<&'static str> {
    let Some(bytes) = super::crypto::decode(picture) else {
        return Some("That picture could not be read.");
    };
    if bytes.len() > MAX_PICTURE_BYTES {
        return Some("That picture is too large. Choose another, or a smaller one.");
    }
    let jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let png = bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    (!jpeg && !png).then_some("Use a JPEG or PNG picture.")
}

/// A device's profiles, saved with its settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileState {
    /// The hub's profiles, as last heard. Empty while the hub has profiles off.
    pub list: Vec<ProfileSummary>,
    /// Whose favourites and history are in the settings now. None is this device's own.
    pub loaded: Option<String>,
    /// The profile opened last on this device, offered first next time.
    pub last_used: Option<String>,
    /// Each profile's copy on this device, including changes not yet sent to the hub.
    pub docs: BTreeMap<String, ProfileDoc>,
    /// This device's own data for the hub's playlists, kept aside while a profile is open.
    pub device: Option<ProfileDoc>,
    /// A profile was chosen since the app started. Until then the profile list shows.
    #[serde(skip)]
    pub chosen: bool,
    /// "Skip profiles screen": the profile this device opens by itself at launch. It is the one
    /// open when the box was ticked, so its PIN was entered here. Kept on this device only.
    pub skip_to: Option<String>,
    /// The viewer asked for the list, from the profile button, so it shows even when skipped.
    #[serde(skip)]
    pub listing: bool,
}

/// What a device sends the hub, which answers with the merged `ProfileDoc`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileSync {
    pub profile: String,
    pub doc: ProfileDoc,
}

/// The outcome of choosing a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickOutcome {
    Opened,
    WrongPin,
    /// The hub no longer has it.
    Unknown,
}

// ---- Merging ----

/// Both copies combined, taking the newer of each part. The hub and devices both use this.
pub fn merge(ours: &ProfileDoc, theirs: &ProfileDoc, now: u64) -> ProfileDoc {
    let mut playlists = ours.playlists.clone();
    for (id, their) in &theirs.playlists {
        let merged = match ours.playlists.get(id) {
            Some(our) => merge_playlist(our, their),
            None => their.clone(),
        };
        playlists.insert(id.clone(), merged);
    }
    for doc in playlists.values_mut() {
        tidy(doc, now);
    }
    ProfileDoc { playlists }
}

fn merge_playlist(ours: &PlaylistDoc, theirs: &PlaylistDoc) -> PlaylistDoc {
    let mut history = ours.history.clone();
    for (id, their) in &theirs.history {
        let merged = match ours.history.get(id) {
            Some(our) => our.newer(their),
            None => their.clone(),
        };
        history.insert(id.clone(), merged);
    }
    let mut items = theirs.items.clone();
    items.extend(ours.items.iter().map(|(id, item)| (id.clone(), item.clone())));
    PlaylistDoc {
        favorites: ours.favorites.newer(&theirs.favorites),
        categories: ours.categories.newer(&theirs.categories),
        history,
        items,
        home: ours.home.newer(&theirs.home),
    }
}

/// Forgets old removals, and how to list titles nothing refers to any more.
fn tidy(doc: &mut PlaylistDoc, now: u64) {
    doc.history.retain(|_, entry| entry.value.is_some() || entry.at + TOMBSTONE_LIFETIME_MS > now);
    let favorites = &doc.favorites.value;
    let history = &doc.history;
    doc.items.retain(|id, _| {
        favorites.contains(id)
            || history.values().filter_map(|entry| entry.value.as_ref()).any(|entry| entry.id == *id || entry.parent_id == *id)
    });
}

// ---- Between a device's settings and a profile ----

/// The hub's playlists, which are all a profile holds.
fn hub_playlists(state: &Persisted) -> Vec<String> {
    state.sync.client.as_ref().map(|client| client.synced_ids.clone()).unwrap_or_default()
}

fn own_categories(state: &Persisted, id: &str) -> bool {
    state.sync.client.as_ref().is_some_and(|client| client.own_categories.iter().any(|own| own == id))
}

/// A copy of one playlist's saved data.
fn data_of(state: &Persisted, id: &str) -> PlaylistData {
    if state.data_owner.as_deref() == Some(id) {
        return PlaylistData {
            favorite_ids: state.favorite_ids.clone(),
            watch_history: state.watch_history.clone(),
            locked_items: state.locked_items.clone(),
            locked_categories: state.locked_categories.clone(),
            saved_items: state.saved_items.clone(),
            live_categories: state.live_categories.clone(),
            movie_categories: state.movie_categories.clone(),
            series_categories: state.series_categories.clone(),
        };
    }
    state.playlist_data.get(id).cloned().unwrap_or_default()
}

fn set_data(state: &mut Persisted, id: &str, data: PlaylistData) {
    if state.data_owner.as_deref() == Some(id) {
        state.favorite_ids = data.favorite_ids;
        state.watch_history = data.watch_history;
        state.locked_items = data.locked_items;
        state.locked_categories = data.locked_categories;
        state.saved_items = data.saved_items;
        state.live_categories = data.live_categories;
        state.movie_categories = data.movie_categories;
        state.series_categories = data.series_categories;
    } else {
        state.playlist_data.insert(id.to_string(), data);
    }
}

/// The settings' data for the hub's playlists, as a profile. What differs from `base` is
/// stamped as changed now, and what matches keeps `base`'s time.
pub fn capture(state: &Persisted, base: &ProfileDoc, now: u64) -> ProfileDoc {
    let mut doc = base.clone();
    for id in hub_playlists(state) {
        let data = data_of(state, &id);
        let base = base.playlists.get(&id).cloned().unwrap_or_default();
        let mut playlist = capture_playlist(&data, own_categories(state, &id), &base, now);
        let home = state.home_choices.get(&id).cloned();
        playlist.home = if home == base.home.value { base.home.clone() } else { Stamped { at: now, value: home } };
        doc.playlists.insert(id.clone(), playlist);
    }
    doc
}

fn capture_playlist(data: &PlaylistData, own: bool, base: &PlaylistDoc, now: u64) -> PlaylistDoc {
    let favorites = if data.favorite_ids == base.favorites.value {
        base.favorites.clone()
    } else {
        Stamped { at: now, value: data.favorite_ids.clone() }
    };
    let own = own.then(|| OwnCategories {
        live: data.live_categories.clone(),
        movie: data.movie_categories.clone(),
        series: data.series_categories.clone(),
    });
    let categories = if own == base.categories.value { base.categories.clone() } else { Stamped { at: now, value: own } };

    let mut history = BTreeMap::new();
    let count = data.watch_history.len() as u64;
    for (index, entry) in data.watch_history.iter().enumerate() {
        let before = base.history.get(&entry.id);
        let at = match before {
            Some(Stamped { at, value: Some(old) }) if old == entry => *at,
            _ => {
                let floor = before.map_or(0, |old| old.at);
                if entry.updated_at > floor {
                    entry.updated_at
                } else {
                    // Changed without a time, so it changed now. Keeps the list's order.
                    (now + 1).saturating_sub(count - index as u64).max(floor + 1)
                }
            }
        };
        let mut entry = entry.clone();
        entry.updated_at = at;
        history.insert(entry.id.clone(), Stamped { at, value: Some(entry) });
    }
    // Gone from here, so removed here, unless the base already knew that.
    for (id, old) in &base.history {
        if !history.contains_key(id) {
            let at = if old.value.is_some() { now.max(old.at + 1) } else { old.at };
            history.insert(id.clone(), Stamped { at, value: None });
        }
    }
    let mut items = base.items.clone();
    items.extend(data.saved_items.iter().map(|item| (item.id.clone(), item.clone())));
    let mut doc = PlaylistDoc { favorites, categories, history, items, home: base.home.clone() };
    tidy(&mut doc, now);
    doc
}

/// Puts a profile's data into the settings for the hub's playlists. Locks stay as the hub set
/// them. True when a playlist went back to the hub's category order, which the next fetch brings.
fn load(state: &mut Persisted, doc: &ProfileDoc) -> bool {
    let mut follow_hub = false;
    for id in hub_playlists(state) {
        let profile = doc.playlists.get(&id).cloned().unwrap_or_default();
        follow_hub |= load_playlist(state, &id, profile);
    }
    if follow_hub {
        if let Some(client) = state.sync.client.as_mut() {
            client.revision.clear();
        }
    }
    follow_hub
}

/// Puts one playlist's part of a profile into the settings. True when it went back to the
/// hub's category order.
fn load_playlist(state: &mut Persisted, id: &str, profile: PlaylistDoc) -> bool {
    let id = id.to_string();
    let mut follow_hub = false;
    let mut data = data_of(state, &id);
    data.favorite_ids = profile.favorites.value.clone();
    let mut history: Vec<WatchEntry> = profile
        .history
        .values()
        .filter_map(|entry| {
            let mut watched = entry.value.clone()?;
            watched.updated_at = entry.at;
            Some(watched)
        })
        .collect();
    history.sort_by_key(|entry| entry.updated_at);
    data.watch_history = history;
    data.saved_items = profile.items.values().cloned().collect();
    match profile.home.value.clone() {
        Some(home) => {
            state.home_choices.insert(id.clone(), home);
        }
        None => {
            state.home_choices.remove(&id);
        }
    }
    let was_own = own_categories(state, &id);
    match profile.categories.value {
        Some(own) => {
            data.live_categories = own.live;
            data.movie_categories = own.movie;
            data.series_categories = own.series;
            if let Some(client) = state.sync.client.as_mut() {
                if !client.own_categories.contains(&id) {
                    client.own_categories.push(id.clone());
                }
            }
        }
        None if was_own => {
            if let Some(client) = state.sync.client.as_mut() {
                client.own_categories.retain(|own| *own != id);
            }
            follow_hub = true;
        }
        None => {}
    }
    set_data(state, &id, data);
    follow_hub
}

/// The hub's playlists that just reached this device (`ids`), or came back after the hub left
/// them out for a while, take the open profile's data for them (#102). They arrive empty, and
/// the next sync would otherwise take that as the viewer clearing their favourites and progress,
/// and wipe the profile's copy on the hub. True when the settings changed.
pub fn arrived(state: &mut Persisted, ids: &[String]) -> bool {
    let Some(open) = state.sync.profiles.loaded.clone() else {
        return false;
    };
    let Some(doc) = state.sync.profiles.docs.get(&open).cloned() else {
        return false;
    };
    let mut changed = false;
    let mut follow_hub = false;
    for id in ids {
        if let Some(profile) = doc.playlists.get(id) {
            follow_hub |= load_playlist(state, id, profile.clone());
            changed = true;
        }
    }
    if follow_hub {
        if let Some(client) = state.sync.client.as_mut() {
            client.revision.clear();
        }
    }
    changed
}

/// Puts what is open now away, into its profile's copy or the device's own.
fn put_away(state: &mut Persisted, now: u64) {
    match state.sync.profiles.loaded.clone() {
        Some(id) => {
            let base = state.sync.profiles.docs.get(&id).cloned().unwrap_or_default();
            let doc = capture(state, &base, now);
            state.sync.profiles.docs.insert(id, doc);
        }
        None => {
            let base = state.sync.profiles.device.clone().unwrap_or_default();
            state.sync.profiles.device = Some(capture(state, &base, now));
        }
    }
}

/// Brings this device's own data back, as before profiles. True when anything changed.
fn back_to_device(state: &mut Persisted) -> bool {
    let profiles = &mut state.sync.profiles;
    if profiles.loaded.is_none() {
        return false;
    }
    profiles.loaded = None;
    let device = profiles.device.take().unwrap_or_default();
    load(state, &device);
    true
}

// ---- What the apps call ----

/// The hub's profiles from its latest answer: None or empty when profiles are off. Turning them
/// off brings back this device's own data, and a profile the hub removed closes, so the profile
/// list shows again. True when the settings changed and need saving.
pub fn heard(state: &mut Persisted, list: Option<Vec<ProfileSummary>>) -> bool {
    let list = list.unwrap_or_default();
    if list == state.sync.profiles.list {
        return false;
    }
    let loaded_gone = state.sync.profiles.loaded.as_ref().is_some_and(|id| !list.iter().any(|profile| profile.id == *id));
    if loaded_gone {
        back_to_device(state);
        state.sync.profiles.chosen = false;
    }
    let profiles = &mut state.sync.profiles;
    profiles.docs.retain(|id, _| list.iter().any(|profile| profile.id == *id));
    if profiles.last_used.as_ref().is_some_and(|id| !list.iter().any(|profile| profile.id == *id)) {
        profiles.last_used = None;
    }
    if list.is_empty() {
        profiles.device = None;
        profiles.chosen = false;
    }
    profiles.list = list;
    true
}

/// Leaving the hub, or its list, ends profiles here: this device's own data comes back.
pub fn forget(state: &mut Persisted) -> bool {
    let changed = back_to_device(state) || !state.sync.profiles.list.is_empty();
    state.sync.profiles = ProfileState::default();
    changed
}

/// Whether this device skips the profile list, opening its profile by itself.
pub fn skips_list(state: &Persisted) -> bool {
    state.sync.profiles.skip_to.is_some()
}

/// Ticks or clears "Skip profiles screen". Ticking it needs a profile open, which becomes the
/// one opened at launch. False when nothing changed.
pub fn set_skip_list(state: &mut Persisted, on: bool) -> bool {
    let to = if on { current(state).map(|profile| profile.id.clone()) } else { None };
    if on && to.is_none() || state.sync.profiles.skip_to == to {
        return false;
    }
    state.sync.profiles.skip_to = to;
    true
}

/// The profile this device signed in to the hub as, which it always is. None when it paired
/// with an access token, and shows the profile list.
pub fn signed_in_as(state: &Persisted) -> Option<&str> {
    state.sync.client.as_ref().map(|client| client.profile.as_str()).filter(|id| !id.is_empty())
}

/// Opens the skipped-to profile when the list would otherwise show at launch, or the profile
/// this device signed in as, which never shows the list. True when it opened one, after which
/// the settings need saving.
pub fn open_skipped(state: &mut Persisted) -> bool {
    let bound = signed_in_as(state).map(str::to_string);
    let profiles = &state.sync.profiles;
    if !needs_pick(state) || profiles.listing && bound.is_none() {
        return false;
    }
    let Some(id) = bound.or_else(|| profiles.skip_to.clone()) else {
        return false;
    };
    if !profiles.list.iter().any(|profile| profile.id == id) {
        return false;
    }
    open(state, &id);
    true
}

/// True while the profile list should show: the hub has profiles, and none is chosen yet.
pub fn needs_pick(state: &Persisted) -> bool {
    state.sync.following().is_some() && !state.sync.profiles.list.is_empty() && !state.sync.profiles.chosen
}

/// The profile open now, once one is chosen.
pub fn current(state: &Persisted) -> Option<&ProfileSummary> {
    let profiles = &state.sync.profiles;
    if !profiles.chosen {
        return None;
    }
    let id = profiles.loaded.as_ref()?;
    profiles.list.iter().find(|profile| profile.id == *id)
}

/// Opens a profile, after its PIN if it has one. The forgotten-PIN code of the parental lock
/// does not open a profile: the hub's admin can clear a forgotten one.
pub fn pick(state: &mut Persisted, id: &str, pin: &str) -> PickOutcome {
    let Some(profile) = state.sync.profiles.list.iter().find(|profile| profile.id == id).cloned() else {
        return PickOutcome::Unknown;
    };
    if !profile.pin_hash.is_empty() && check_pin(pin, &profile.pin_hash) != PinCheck::Correct {
        return PickOutcome::WrongPin;
    }
    open(state, id);
    // Skipping the list follows whoever opens a profile on this device.
    if state.sync.profiles.skip_to.is_some() {
        state.sync.profiles.skip_to = Some(id.to_string());
    }
    PickOutcome::Opened
}

fn open(state: &mut Persisted, id: &str) {
    if state.sync.profiles.loaded.as_deref() != Some(id) {
        let now = now_ms();
        put_away(state, now);
        let doc = state.sync.profiles.docs.get(id).cloned().unwrap_or_default();
        load(state, &doc);
        state.sync.profiles.loaded = Some(id.to_string());
    }
    state.sync.profiles.last_used = Some(id.to_string());
    state.sync.profiles.chosen = true;
    state.sync.profiles.listing = false;
}

/// The app starting again: the list shows, unless this device skips it.
pub fn relaunch(state: &mut Persisted) {
    state.sync.profiles.chosen = false;
    state.sync.profiles.listing = false;
}

/// Shows the profile list again, even when this device skips it. What is open stays until
/// another is chosen.
pub fn switch(state: &mut Persisted) {
    state.sync.profiles.chosen = false;
    state.sync.profiles.listing = true;
}

/// What to send the hub for the profile whose data is in the settings, if any. That may be one
/// not chosen yet since the app started, which still brings its copy up to date. Its copy here
/// is updated first, so `received` can tell what changes while this is on its way.
pub fn outgoing(state: &mut Persisted) -> Option<ProfileSync> {
    let id = state.sync.profiles.loaded.clone()?;
    if !state.sync.profiles.list.iter().any(|profile| profile.id == id) {
        return None;
    }
    put_away(state, now_ms());
    let doc = state.sync.profiles.docs.get(&id).cloned().unwrap_or_default();
    Some(ProfileSync { profile: id, doc })
}

/// What a profile from the hub changed here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Received {
    /// What the screens list changed.
    pub changed: bool,
    /// A playlist went back to the hub's category order, which the next fetch brings, so fetch now.
    pub fetch: bool,
}

/// The hub's merged copy of a profile. Anything changed here since `outgoing` stays, and the
/// result goes into the settings if that profile is open.
pub fn received(state: &mut Persisted, id: &str, merged: ProfileDoc) -> Received {
    if !state.sync.profiles.list.iter().any(|profile| profile.id == id) {
        return Received::default();
    }
    let now = now_ms();
    if state.sync.profiles.loaded.as_deref() != Some(id) {
        // Put away while this was on its way, perhaps with changes made meanwhile.
        let kept = state.sync.profiles.docs.get(id).cloned().unwrap_or_default();
        state.sync.profiles.docs.insert(id.to_string(), merge(&merged, &kept, now));
        return Received::default();
    }
    let sent = state.sync.profiles.docs.get(id).cloned().unwrap_or_default();
    let since = capture(state, &sent, now);
    let doc = merge(&merged, &since, now);
    let before = snapshot(state);
    let fetch = load(state, &doc);
    state.sync.profiles.docs.insert(id.to_string(), doc);
    Received { changed: snapshot(state) != before, fetch }
}

/// What a profile can change in the settings, to tell whether it did.
fn snapshot(state: &Persisted) -> (Vec<PlaylistData>, Vec<String>) {
    let data = hub_playlists(state).iter().map(|id| data_of(state, id)).collect();
    let own = state.sync.client.as_ref().map(|client| client.own_categories.clone()).unwrap_or_default();
    (data, own)
}

/// The hub's profiles that may open on this device, in the hub's order.
pub fn list(state: &Persisted) -> &[ProfileSummary] {
    &state.sync.profiles.list
}

// ---- Edits from the hub's profile page ----

fn playlist_mut<'a>(doc: &'a mut ProfileDoc, playlist: &str) -> &'a mut PlaylistDoc {
    doc.playlists.entry(playlist.to_string()).or_default()
}

/// Moves a favourite one place, or to the top. True when it moved.
pub fn move_favorite(doc: &mut ProfileDoc, playlist: &str, id: &str, step: CategoryMove, now: u64) -> bool {
    let favorites = &mut playlist_mut(doc, playlist).favorites;
    let Some(at) = favorites.value.iter().position(|known| known == id) else {
        return false;
    };
    let list = &mut favorites.value;
    match step {
        CategoryMove::Up if at > 0 => list.swap(at, at - 1),
        CategoryMove::Down if at + 1 < list.len() => list.swap(at, at + 1),
        CategoryMove::Top if at > 0 => {
            let moved = list.remove(at);
            list.insert(0, moved);
        }
        _ => return false,
    }
    favorites.at = now.max(favorites.at + 1);
    true
}

pub fn remove_favorite(doc: &mut ProfileDoc, playlist: &str, id: &str, now: u64) -> bool {
    let target = playlist_mut(doc, playlist);
    let before = target.favorites.value.len();
    target.favorites.value.retain(|known| known != id);
    if target.favorites.value.len() == before {
        return false;
    }
    target.favorites.at = now.max(target.favorites.at + 1);
    tidy(target, now);
    true
}

/// Removes a title's progress and its place in Recently Viewed, with a series' episodes. None
/// clears the whole playlist's. True when anything was removed.
pub fn clear_progress(doc: &mut ProfileDoc, playlist: &str, id: Option<&str>, now: u64) -> bool {
    let target = playlist_mut(doc, playlist);
    let mut removed = false;
    for entry in target.history.values_mut() {
        let Some(watched) = &entry.value else { continue };
        if id.is_none_or(|id| watched.id == id || watched.parent_id == id) {
            *entry = Stamped { at: now.max(entry.at + 1), value: None };
            removed = true;
        }
    }
    tidy(target, now);
    removed
}

/// The category order this profile sees: its own, or the hub's. `hub` is the hub's order.
pub fn categories_seen(doc: &ProfileDoc, playlist: &str, hub: &OwnCategories) -> (OwnCategories, bool) {
    match doc.playlists.get(playlist).and_then(|doc| doc.categories.value.clone()) {
        Some(mut own) => {
            // Categories the hub added since go last, and ones it no longer has go. A hub that
            // has not read a playlist's categories yet changes nothing.
            for kind in [ItemKind::Live, ItemKind::Movie, ItemKind::Series] {
                let names: Vec<String> = hub.kind(kind).iter().map(|pref| pref.name.clone()).collect();
                if !names.is_empty() {
                    sync_categories(own.of_kind(kind), names);
                }
            }
            (own, true)
        }
        None => (hub.clone(), false),
    }
}

/// Moves or hides one of the profile's categories, starting from the hub's order the first time.
pub fn edit_category(
    doc: &mut ProfileDoc,
    playlist: &str,
    hub: &OwnCategories,
    kind: ItemKind,
    name: &str,
    edit: CategoryEdit,
    now: u64,
) -> bool {
    let (mut own, _) = categories_seen(doc, playlist, hub);
    let prefs = own.of_kind(kind);
    let Some(at) = prefs.iter().position(|pref| pref.name == name) else {
        return false;
    };
    match edit {
        CategoryEdit::Move(CategoryMove::Up) if at > 0 => prefs.swap(at, at - 1),
        CategoryEdit::Move(CategoryMove::Down) if at + 1 < prefs.len() => prefs.swap(at, at + 1),
        CategoryEdit::Move(CategoryMove::Top) if at > 0 => {
            let moved = prefs.remove(at);
            prefs.insert(0, moved);
        }
        CategoryEdit::Hide(hidden) if prefs[at].hidden != hidden => prefs[at].hidden = hidden,
        _ => return false,
    }
    let categories = &mut playlist_mut(doc, playlist).categories;
    *categories = Stamped { at: now.max(categories.at + 1), value: Some(own) };
    true
}

/// Goes back to the hub's category order for this playlist.
pub fn use_hub_order(doc: &mut ProfileDoc, playlist: &str, now: u64) -> bool {
    let categories = &mut playlist_mut(doc, playlist).categories;
    if categories.value.is_none() {
        return false;
    }
    *categories = Stamped { at: now.max(categories.at + 1), value: None };
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryEdit {
    Move(CategoryMove),
    Hide(bool),
}

// ---- A player run by the hub itself ----

/// One of the hub's playlists as a device holds it while this profile is open, for the hub's
/// own player, Watch: its favourites, history, and saved titles, to change by the same rules a
/// device uses. `from_settings` gives the profile back with what changed.
pub fn as_settings(doc: &ProfileDoc, playlist: &str) -> Persisted {
    let mut state = Persisted { data_owner: Some(playlist.to_string()), ..Persisted::default() };
    state.sync.client = Some(crate::settings::SyncClientState { synced_ids: vec![playlist.to_string()], ..Default::default() });
    load(&mut state, doc);
    state
}

/// The profile with what changed in `state`, from `as_settings`, stamped as changed now.
pub fn from_settings(state: &Persisted, doc: &ProfileDoc, now: u64) -> ProfileDoc {
    capture(state, doc, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{SyncClientState, WatchKind};

    #[test]
    fn the_hubs_player_changes_a_profile_by_the_devices_rules() {
        let saved = |id: &str| SavedItem { id: id.into(), title: id.into(), group: "News".into(), kind: ItemKind::Live, poster: None, media: format!("{id}.ts") };
        let mut doc = ProfileDoc::default();
        doc.playlists.insert("other".into(), PlaylistDoc { favorites: Stamped { at: 5, value: vec!["x".into()] }, ..Default::default() });
        let mut state = as_settings(&doc, "p");
        assert!(state.toggle_favorite(saved("live-1")));
        state.record_playback(crate::settings::PlaybackReport {
            watch_id: "vod-9".into(),
            title: "Film".into(),
            kind: WatchKind::Movie,
            parent_id: String::new(),
            poster: None,
            position: 600.0,
            duration: 3600.0,
            ended: false,
        });
        let doc = from_settings(&state, &doc, 1_000);
        let mine = &doc.playlists["p"];
        assert_eq!(mine.favorites.value, vec!["live-1".to_string()]);
        assert_eq!(mine.favorites.at, 1_000);
        assert!(mine.items.contains_key("live-1"));
        assert_eq!(mine.history["vod-9"].value.as_ref().unwrap().position_secs, 600.0);
        assert_eq!(doc.playlists["other"].favorites.value, vec!["x".to_string()], "other playlists stay as they were");
        // Read back, it is the same as a device would see.
        let again = as_settings(&doc, "p");
        assert!(again.is_favorite("live-1"));
        assert_eq!(again.resumable("vod-9").map(|entry| entry.position_secs), Some(600.0));
        // Taking it away again stamps the change.
        let mut state = again;
        assert!(!state.toggle_favorite(saved("live-1")));
        let doc = from_settings(&state, &doc, 2_000);
        assert!(doc.playlists["p"].favorites.value.is_empty());
        assert_eq!(doc.playlists["p"].favorites.at, 2_000);
    }

    fn watched(id: &str, position: f64) -> WatchEntry {
        WatchEntry {
            id: id.into(),
            title: id.into(),
            kind: WatchKind::Movie,
            parent_id: String::new(),
            poster: None,
            completed: false,
            position_secs: position,
            duration_secs: 100.0,
            updated_at: 0,
        }
    }

    fn saved(id: &str) -> SavedItem {
        SavedItem { id: id.into(), title: id.into(), group: "G".into(), kind: ItemKind::Movie, poster: None, media: String::new() }
    }

    /// A client with one hub playlist, `hub`, open, and its own playlist, `mine`.
    fn device() -> Persisted {
        let mut state = Persisted::default();
        state.sync.role = crate::settings::SyncRole::Client;
        state.sync.client = Some(SyncClientState { synced_ids: vec!["hub".into()], source_id: "h".into(), ..SyncClientState::default() });
        state.switch_playlist_data("hub");
        state.playlist_data.insert("mine".into(), PlaylistData { favorite_ids: vec!["local".into()], ..PlaylistData::default() });
        state
    }

    #[test]
    fn a_picture_must_be_a_small_jpeg_or_png() {
        let jpeg = super::super::crypto::encode(&[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]);
        assert_eq!(picture_problem(&jpeg), None);
        let png = super::super::crypto::encode(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]);
        assert_eq!(picture_problem(&png), None);
        assert!(picture_problem(&super::super::crypto::encode(b"GIF89a")).is_some());
        assert!(picture_problem("not base64!").is_some());
        let mut large = vec![0xFF, 0xD8, 0xFF];
        large.resize(MAX_PICTURE_BYTES + 1, 0);
        assert!(picture_problem(&super::super::crypto::encode(&large)).is_some());
        let summary = ProfileSummary { picture: jpeg, ..ProfileSummary::default() };
        assert_eq!(summary.picture_bytes().map(|bytes| bytes.len()), Some(7));
        assert_eq!(ProfileSummary::default().picture_bytes(), None);
    }

    fn profiles() -> Vec<ProfileSummary> {
        vec![
            ProfileSummary { id: "a".into(), name: "Ann".into(), pin_hash: String::new(), picture: String::new(), hide_locked: false },
            ProfileSummary { id: "b".into(), name: "Bob".into(), pin_hash: crate::parental::hash_pin("1234"), picture: String::new(), hide_locked: false },
        ]
    }

    #[test]
    fn a_profile_opens_with_its_own_data_and_the_device_keeps_its_own_aside() {
        let mut state = device();
        state.toggle_favorite(saved("device-fav"));
        assert!(heard(&mut state, Some(profiles())));
        assert!(needs_pick(&state));
        assert_eq!(pick(&mut state, "a", ""), PickOutcome::Opened);
        assert!(state.favorite_ids.is_empty(), "a new profile starts empty");
        assert_eq!(state.playlist_data["mine"].favorite_ids, vec!["local"], "the device's own playlist is untouched");
        state.toggle_favorite(saved("ann-fav"));

        // Bob has a PIN.
        switch(&mut state);
        assert_eq!(pick(&mut state, "b", "0000"), PickOutcome::WrongPin);
        assert_eq!(pick(&mut state, "b", "010203"), PickOutcome::WrongPin, "the parental override opens no profile");
        assert_eq!(pick(&mut state, "b", "1234"), PickOutcome::Opened);
        assert!(state.favorite_ids.is_empty());
        switch(&mut state);
        pick(&mut state, "a", "");
        assert_eq!(state.favorite_ids, vec!["ann-fav"]);
        assert_eq!(state.saved_items[0].id, "ann-fav", "it can still be listed");

        // Profiles off: the device's own favourite is back.
        assert!(heard(&mut state, None));
        assert_eq!(state.favorite_ids, vec!["device-fav"]);
        assert!(!needs_pick(&state));
    }

    #[test]
    fn progress_made_on_two_devices_merges_by_title() {
        let mut tv = device();
        let mut pc = device();
        for state in [&mut tv, &mut pc] {
            heard(state, Some(profiles()));
            pick(state, "a", "");
        }
        let mut hub = ProfileDoc::default();

        tv.upsert_watch(watched("film-1", 30.0));
        let sent = outgoing(&mut tv).unwrap();
        hub = merge(&hub, &sent.doc, now_ms());
        received(&mut tv, "a", hub.clone());

        std::thread::sleep(std::time::Duration::from_millis(5));
        pc.upsert_watch(watched("film-2", 50.0));
        pc.toggle_favorite(saved("film-2"));
        let sent = outgoing(&mut pc).unwrap();
        hub = merge(&hub, &sent.doc, now_ms());
        received(&mut pc, "a", hub.clone());
        assert_eq!(pc.watch_history.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(), vec!["film-1", "film-2"]);

        // The TV watches more of film-1, then hears from the hub.
        std::thread::sleep(std::time::Duration::from_millis(5));
        tv.upsert_watch(watched("film-1", 80.0));
        let sent = outgoing(&mut tv).unwrap();
        hub = merge(&hub, &sent.doc, now_ms());
        assert!(received(&mut tv, "a", hub.clone()).changed);
        assert_eq!(tv.favorite_ids, vec!["film-2"]);
        assert_eq!(tv.watch_history.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(), vec!["film-2", "film-1"], "latest last");
        assert_eq!(tv.watch_history[1].position_secs, 80.0);

        // The PC clears film-2, which reaches the TV and stays cleared.
        let sent = outgoing(&mut pc).unwrap();
        hub = merge(&hub, &sent.doc, now_ms());
        received(&mut pc, "a", hub.clone());
        std::thread::sleep(std::time::Duration::from_millis(5));
        pc.watch_history.retain(|entry| entry.id != "film-2");
        let sent = outgoing(&mut pc).unwrap();
        hub = merge(&hub, &sent.doc, now_ms());
        let sent = outgoing(&mut tv).unwrap();
        hub = merge(&hub, &sent.doc, now_ms());
        received(&mut tv, "a", hub.clone());
        assert_eq!(tv.watch_history.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(), vec!["film-1"]);
    }

    #[test]
    fn a_change_made_while_the_hub_answers_is_kept() {
        let mut tv = device();
        heard(&mut tv, Some(profiles()));
        pick(&mut tv, "a", "");
        let sent = outgoing(&mut tv).unwrap();
        tv.toggle_favorite(saved("late"));
        received(&mut tv, "a", sent.doc);
        assert_eq!(tv.favorite_ids, vec!["late"]);
        assert!(outgoing(&mut tv).unwrap().doc.playlists["hub"].favorites.value == vec!["late".to_string()]);
    }

    #[test]
    fn own_category_order_roams_and_going_back_follows_the_hub() {
        let mut tv = device();
        crate::settings::sync_categories(&mut tv.live_categories, ["News", "Sports"].map(String::from));
        heard(&mut tv, Some(profiles()));
        pick(&mut tv, "a", "");
        tv.live_categories = vec![CategoryPref { name: "News".into(), hidden: false }, CategoryPref { name: "Sports".into(), hidden: false }];
        tv.move_category(ItemKind::Live, "Sports", CategoryMove::Top);
        let doc = outgoing(&mut tv).unwrap().doc;
        assert_eq!(doc.playlists["hub"].categories.value.as_ref().unwrap().live[0].name, "Sports");

        let mut pc = device();
        heard(&mut pc, Some(profiles()));
        pc.sync.profiles.docs.insert("a".into(), doc.clone());
        pick(&mut pc, "a", "");
        assert_eq!(pc.live_categories[0].name, "Sports");
        assert!(pc.categories_are_own("hub"));

        let mut doc = doc;
        assert!(use_hub_order(&mut doc, "hub", now_ms() + 10));
        pc.sync.client.as_mut().unwrap().revision = "r".into();
        assert!(received(&mut pc, "a", doc).fetch);
        assert!(!pc.categories_are_own("hub"));
        assert!(pc.sync.client.as_ref().unwrap().revision.is_empty(), "the hub's order comes with the next fetch");
    }

    /// Customize Home Screen's choice roams with the profile, and the device's own comes back
    /// when no profile is open (#105).
    #[test]
    fn the_home_screens_rows_roam_with_the_profile() {
        let choice = HomeChoice { sections: vec![ItemKind::Series, ItemKind::Movie, ItemKind::Live], movie: vec!["Action".into()], series: vec![] };
        let mut tv = device();
        tv.home_choices.insert("hub".into(), HomeChoice { movie: vec!["Mine".into()], ..HomeChoice::default() });
        heard(&mut tv, Some(profiles()));
        pick(&mut tv, "a", "");
        assert!(!tv.home_choices.contains_key("hub"), "the profile's rows, not the device's");
        tv.home_choices.insert("hub".into(), choice.clone());
        let doc = outgoing(&mut tv).unwrap().doc;
        assert_eq!(doc.playlists["hub"].home.value.as_ref(), Some(&choice));

        let mut pc = device();
        heard(&mut pc, Some(profiles()));
        pc.sync.profiles.docs.insert("a".into(), doc);
        pick(&mut pc, "a", "");
        assert_eq!(pc.home_choices.get("hub"), Some(&choice));

        heard(&mut tv, None);
        assert_eq!(tv.home_choices["hub"].movie, ["Mine"], "the device's own rows come back");
    }

    #[test]
    fn the_profile_page_edits_favourites_progress_and_categories() {
        let mut doc = ProfileDoc::default();
        let now = 1_000_000;
        let target = playlist_mut(&mut doc, "hub");
        target.favorites = Stamped { at: 1, value: vec!["x".into(), "y".into()] };
        let mut episode = watched("s|E1", 10.0);
        episode.parent_id = "s".into();
        target.history.insert("s|E1".into(), Stamped { at: 1, value: Some(episode) });
        target.history.insert("film".into(), Stamped { at: 1, value: Some(watched("film", 5.0)) });

        assert!(move_favorite(&mut doc, "hub", "y", CategoryMove::Top, now));
        assert_eq!(doc.playlists["hub"].favorites.value, vec!["y", "x"]);
        assert!(remove_favorite(&mut doc, "hub", "x", now));
        assert!(clear_progress(&mut doc, "hub", Some("s"), now), "a series clears its episodes");
        assert!(doc.playlists["hub"].history["s|E1"].value.is_none());
        assert!(doc.playlists["hub"].history["film"].value.is_some());

        let hub = OwnCategories { live: vec![CategoryPref { name: "A".into(), hidden: false }, CategoryPref { name: "B".into(), hidden: false }], ..OwnCategories::default() };
        assert!(edit_category(&mut doc, "hub", &hub, ItemKind::Live, "B", CategoryEdit::Move(CategoryMove::Top), now));
        assert!(edit_category(&mut doc, "hub", &hub, ItemKind::Live, "A", CategoryEdit::Hide(true), now));
        let (seen, own) = categories_seen(&doc, "hub", &hub);
        assert!(own);
        assert_eq!(seen.live, vec![CategoryPref { name: "B".into(), hidden: false }, CategoryPref { name: "A".into(), hidden: true }]);
    }

    #[test]
    fn old_removals_are_forgotten_eventually() {
        let mut doc = ProfileDoc::default();
        playlist_mut(&mut doc, "hub").history.insert("gone".into(), Stamped { at: 1, value: None });
        let merged = merge(&doc, &ProfileDoc::default(), TOMBSTONE_LIFETIME_MS + 2);
        assert!(merged.playlists["hub"].history.is_empty());
    }

    #[test]
    fn leaving_the_hub_brings_the_devices_data_back() {
        let mut state = device();
        state.toggle_favorite(saved("mine"));
        heard(&mut state, Some(profiles()));
        pick(&mut state, "a", "");
        assert!(state.favorite_ids.is_empty());
        assert!(forget(&mut state));
        assert_eq!(state.favorite_ids, vec!["mine"]);
        assert!(state.sync.profiles.list.is_empty());
    }

    #[test]
    fn skipping_the_list_opens_the_profile_chosen_here() {
        let mut state = device();
        heard(&mut state, Some(profiles()));
        assert!(!set_skip_list(&mut state, true), "ticking needs a profile open");
        assert_eq!(pick(&mut state, "b", "1234"), PickOutcome::Opened);
        assert!(set_skip_list(&mut state, true));
        assert!(skips_list(&state));

        // The next launch: the list would show, and Bob opens without his PIN being asked again.
        let mut relaunched: Persisted = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert!(needs_pick(&relaunched));
        assert!(open_skipped(&mut relaunched));
        assert!(!needs_pick(&relaunched));
        assert_eq!(current(&relaunched).map(|profile| profile.name.as_str()), Some("Bob"));

        // The profile button still shows the list, and choosing Ann moves the skip to her.
        switch(&mut relaunched);
        assert!(!open_skipped(&mut relaunched));
        assert!(needs_pick(&relaunched));
        assert_eq!(pick(&mut relaunched, "a", ""), PickOutcome::Opened);
        assert_eq!(relaunched.sync.profiles.skip_to.as_deref(), Some("a"));

        // Unticked, the list shows at launch again.
        assert!(set_skip_list(&mut relaunched, false));
        relaunched.sync.profiles.chosen = false;
        assert!(!open_skipped(&mut relaunched));
        assert!(needs_pick(&relaunched));
    }
}
