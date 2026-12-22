//! The list a Sync Hub keeps, edited on its admin page. It is an ordinary `SyncPayload`, as
//! devices expect. Every error here is written for the admin.

use serde::Deserialize;

use super::SyncPayload;
use crate::parental::{category_key, hash_pin, new_pin_problem};
use crate::playlist::{ItemKind, PlaylistForm, PlaylistKind};
use crate::settings::{sync_categories, AutoUpdate, CategoryMove, CategoryPref, ChannelSort, DateFormat, Persisted, StreamFormat, SubtitleSettings};

const SUBTITLE_SIZES: std::ops::RangeInclusive<f32> = 12.0..=72.0;

/// What the admin page's settings form sends. A blank `new_pin` or `tmdb_api_key` keeps the saved
/// one, because the page is never given them.
#[derive(Debug, Clone, Deserialize)]
pub struct HubSettingsForm {
    pub user_agent: String,
    pub time_format_24h: bool,
    #[serde(default)]
    pub date_format: DateFormat,
    pub live_stream_format: StreamFormat,
    pub live_channel_sort: ChannelSort,
    pub auto_update: AutoUpdate,
    pub subtitles: SubtitleSettings,
    pub parental_enabled: bool,
    #[serde(default)]
    pub new_pin: String,
    #[serde(default)]
    pub tmdb_api_key: String,
    #[serde(default)]
    pub clear_tmdb: bool,
    /// As saved, "French". Missing from pages before translations, which keep the language.
    #[serde(default)]
    pub language: String,
    /// The wait before "Are you still watching?", in minutes, 0 for the app's own (#115).
    /// Missing from pages before 0.2.10, which keep the saved one.
    #[serde(default)]
    pub still_watching_minutes: Option<u32>,
}

/// A saved playlist, and whether where it reads from changed, so its categories need reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedEntry {
    pub id: String,
    pub source_changed: bool,
}

/// A new list, with the settings a new device would have.
pub fn new_list() -> SyncPayload {
    SyncPayload::from_state(&Persisted::default())
}

impl SyncPayload {
    /// Adds a playlist, or changes the one named by `id`. A blank password, M3U URL, or guide URL
    /// keeps what is saved, because the admin page is never given those.
    pub fn save_playlist(&mut self, id: Option<&str>, mut form: PlaylistForm, clear_epg: bool) -> Result<SavedEntry, String> {
        let known = match id {
            Some(id) => Some(self.playlists.iter().find(|playlist| playlist.id == id).ok_or(GONE)?.clone()),
            None => None,
        };
        if let Some(known) = &known {
            match &known.kind {
                PlaylistKind::Xtream(account) if form.xtream && form.password.is_empty() => form.password.clone_from(&account.password),
                PlaylistKind::M3uUrl(url) if !form.xtream && form.m3u_url.trim().is_empty() => form.m3u_url.clone_from(url),
                _ => {}
            }
            if form.epg_url.trim().is_empty() && !clear_epg {
                form.epg_url.clone_from(&known.epg_url);
            }
        }
        if form.xtream && (form.username.trim().is_empty() || form.password.is_empty()) {
            return Err("An Xtream playlist needs a username and a password.".into());
        }
        let id = id.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string);
        let mut built = form.build(id.clone())?;
        let source_changed = known.as_ref().is_none_or(|known| known.kind != built.kind);
        match known {
            Some(known) => {
                if !source_changed {
                    built.expires = known.expires;
                }
                if let Some(slot) = self.playlists.iter_mut().find(|playlist| playlist.id == id) {
                    *slot = built;
                }
            }
            None => self.playlists.push(built),
        }
        Ok(SavedEntry { id, source_changed })
    }

    pub fn remove_playlist(&mut self, id: &str) {
        self.playlists.retain(|playlist| playlist.id != id);
        self.prefs.remove(id);
    }

    /// One section's categories in the admin's order. Empty until they have been read.
    pub fn categories(&self, id: &str, kind: ItemKind) -> &[CategoryPref] {
        self.prefs.get(id).map_or(&[], |prefs| match kind {
            ItemKind::Live => prefs.live_categories.as_slice(),
            ItemKind::Movie => prefs.movie_categories.as_slice(),
            ItemKind::Series => prefs.series_categories.as_slice(),
        })
    }

    fn section_mut(&mut self, id: &str, kind: ItemKind) -> Result<&mut Vec<CategoryPref>, String> {
        if !self.playlists.iter().any(|playlist| playlist.id == id) {
            return Err(GONE.into());
        }
        let prefs = self.prefs.entry(id.to_string()).or_default();
        Ok(match kind {
            ItemKind::Live => &mut prefs.live_categories,
            ItemKind::Movie => &mut prefs.movie_categories,
            ItemKind::Series => &mut prefs.series_categories,
        })
    }

    /// Takes what the playlist lists now. Order and hiding stay, and a new category goes last.
    pub fn adopt_categories(&mut self, id: &str, kind: ItemKind, names: Vec<String>) -> Result<(), String> {
        let section = self.section_mut(id, kind)?;
        sync_categories(section, names);
        hidden_last(section);
        Ok(())
    }

    pub fn move_category_to(&mut self, id: &str, kind: ItemKind, name: &str, to: usize) -> Result<(), String> {
        let section = self.section_mut(id, kind)?;
        let from = section.iter().position(|pref| pref.name == name).ok_or(NO_CATEGORY)?;
        let pref = section.remove(from);
        section.insert(to.min(section.len()), pref);
        hidden_last(section);
        Ok(())
    }

    /// Hides or shows a category. A category hidden goes to the bottom of the list (#94), and
    /// one shown goes to the end of those still showing.
    pub fn set_category_hidden(&mut self, id: &str, kind: ItemKind, name: &str, hidden: bool) -> Result<(), String> {
        let section = self.section_mut(id, kind)?;
        let from = section.iter().position(|pref| pref.name == name).ok_or(NO_CATEGORY)?;
        if section[from].hidden != hidden {
            let mut pref = section.remove(from);
            pref.hidden = hidden;
            let to = if hidden { section.len() } else { section.iter().position(|pref| pref.hidden).unwrap_or(section.len()) };
            section.insert(to, pref);
        }
        hidden_last(section);
        Ok(())
    }

    /// Puts every playlist's hidden categories after those showing, keeping each group's order.
    /// True when anything moved, as for lists saved before hidden ones went to the bottom.
    pub fn hidden_categories_last(&mut self) -> bool {
        let mut moved = false;
        for prefs in self.prefs.values_mut() {
            for section in [&mut prefs.live_categories, &mut prefs.movie_categories, &mut prefs.series_categories] {
                moved |= hidden_last(section);
            }
        }
        moved
    }

    pub fn set_section_hidden(&mut self, id: &str, kind: ItemKind, hidden: bool) -> Result<(), String> {
        for pref in self.section_mut(id, kind)? {
            pref.hidden = hidden;
        }
        Ok(())
    }

    pub fn category_locked(&self, id: &str, kind: ItemKind, name: &str) -> bool {
        self.prefs.get(id).is_some_and(|prefs| prefs.locked_categories.contains(&category_key(kind, name)))
    }

    pub fn set_category_locked(&mut self, id: &str, kind: ItemKind, name: &str, locked: bool) -> Result<(), String> {
        if !self.section_mut(id, kind)?.iter().any(|pref| pref.name == name) {
            return Err(NO_CATEGORY.into());
        }
        let key = category_key(kind, name);
        let locks = &mut self.prefs.entry(id.to_string()).or_default().locked_categories;
        locks.retain(|known| *known != key);
        if locked {
            locks.push(key);
        }
        Ok(())
    }

    /// Replaces the settings every device takes from the hub. Nothing changes on an error.
    pub fn apply_settings(&mut self, form: HubSettingsForm) -> Result<(), String> {
        if !form.new_pin.is_empty() {
            if let Some(problem) = new_pin_problem(&form.new_pin) {
                return Err(problem.into());
            }
        }
        if form.parental_enabled && form.new_pin.is_empty() && self.settings.parental_pin_hash.is_empty() {
            return Err("Choose a PIN to turn on Parental Control.".into());
        }
        if form.still_watching_minutes.is_some_and(|minutes| minutes != 0 && !crate::settings::STILL_WATCHING_RANGE.contains(&minutes)) {
            return Err(crate::tf!(
                "The wait before \"Are you still watching?\" must be from {shortest} to {longest} minutes.",
                shortest = crate::settings::STILL_WATCHING_RANGE.start(),
                longest = crate::settings::STILL_WATCHING_RANGE.end()
            ));
        }
        if !SUBTITLE_SIZES.contains(&form.subtitles.size) {
            return Err(crate::tf!("Subtitle size must be from {smallest} to {largest}.", smallest = SUBTITLE_SIZES.start(), largest = SUBTITLE_SIZES.end()));
        }
        let settings = &mut self.settings;
        let agent = form.user_agent.trim();
        settings.user_agent = if agent.is_empty() { Persisted::default().user_agent } else { agent.to_string() };
        settings.time_format_24h = form.time_format_24h;
        settings.date_format = form.date_format;
        settings.live_stream_format = form.live_stream_format;
        settings.live_channel_sort = form.live_channel_sort;
        settings.auto_update = form.auto_update;
        settings.subtitles = form.subtitles;
        settings.parental_enabled = form.parental_enabled;
        if let Some(minutes) = form.still_watching_minutes {
            settings.still_watching_minutes = minutes;
        }
        if !form.language.trim().is_empty() {
            settings.language = crate::i18n::Language::from_setting(&form.language).setting().to_string();
        }
        if !form.new_pin.is_empty() {
            settings.parental_pin_hash = hash_pin(&form.new_pin);
        }
        let key = form.tmdb_api_key.trim();
        if !key.is_empty() {
            settings.tmdb_api_key = key.to_string();
        } else if form.clear_tmdb {
            settings.tmdb_api_key.clear();
        }
        Ok(())
    }
}

const GONE: &str = "That playlist is no longer on the hub.";
const NO_CATEGORY: &str = "That category is no longer on this playlist.";

/// The order after moving several categories at once, as the admin page's selection does.
/// Up and Down move each selected one a step, keeping the gaps between them, and one already
/// against the end or another selected one stays. Top puts them first, in `selected`'s order,
/// which is the order they were chosen in. Names not in `order` are ignored.
pub fn step_selection(order: &[String], selected: &[String], step: CategoryMove) -> Vec<String> {
    let mut order = order.to_vec();
    let picked = |name: &String| selected.contains(name);
    match step {
        CategoryMove::Up => {
            for index in 1..order.len() {
                if picked(&order[index]) && !picked(&order[index - 1]) {
                    order.swap(index, index - 1);
                }
            }
        }
        CategoryMove::Down => {
            for index in (0..order.len().saturating_sub(1)).rev() {
                if picked(&order[index]) && !picked(&order[index + 1]) {
                    order.swap(index, index + 1);
                }
            }
        }
        CategoryMove::Top => {
            let first: Vec<String> = selected.iter().filter(|name| order.contains(name)).cloned().collect();
            order.retain(|name| !picked(name));
            order.splice(0..0, first);
        }
    }
    order
}

/// The order after moving the selected categories to the bottom, in `selected`'s order, as the
/// admin page's Bottom does. Names not in `order` are ignored.
pub fn selection_to_bottom(order: &[String], selected: &[String]) -> Vec<String> {
    let mut order = order.to_vec();
    let last: Vec<String> = selected.iter().filter(|name| order.contains(name)).cloned().collect();
    order.retain(|name| !selected.contains(name));
    order.extend(last);
    order
}

/// Moves a section's hidden categories after those showing, keeping each group's order (#94).
/// True when anything moved.
fn hidden_last(section: &mut [CategoryPref]) -> bool {
    if section.windows(2).all(|pair| !pair[0].hidden || pair[1].hidden) {
        return false;
    }
    section.sort_by_key(|pref| pref.hidden);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parental::{check_pin, PinCheck};
    use crate::sync::client::{Fetched, Offer};
    use crate::sync::{apply_fetched, understand_fetch, HubNews};

    fn m3u(name: &str, url: &str) -> PlaylistForm {
        PlaylistForm { name: name.into(), m3u_url: url.into(), ..PlaylistForm::default() }
    }

    fn xtream(password: &str) -> PlaylistForm {
        PlaylistForm { name: "Panel".into(), xtream: true, host: "http://panel.invalid".into(), username: "me".into(), password: password.into(), ..PlaylistForm::default() }
    }

    fn settings_form() -> HubSettingsForm {
        HubSettingsForm {
            user_agent: "Mine".into(),
            time_format_24h: true,
            date_format: DateFormat::Short,
            live_stream_format: StreamFormat::Hls,
            live_channel_sort: ChannelSort::Az,
            auto_update: AutoUpdate::Daily,
            subtitles: SubtitleSettings::default(),
            parental_enabled: false,
            new_pin: String::new(),
            tmdb_api_key: String::new(),
            clear_tmdb: false,
            language: String::new(),
            still_watching_minutes: None,
        }
    }

    #[test]
    fn the_still_watching_wait_reaches_devices_and_an_old_page_keeps_it() {
        let mut list = new_list();
        assert!(list.apply_settings(HubSettingsForm { still_watching_minutes: Some(5), ..settings_form() }).is_err());
        list.apply_settings(HubSettingsForm { still_watching_minutes: Some(60), ..settings_form() }).unwrap();
        list.apply_settings(settings_form()).unwrap();
        assert_eq!(list.settings.still_watching_minutes, 60);
        let mut device = Persisted::default();
        assert_eq!(device.still_watching_wait(), crate::settings::STILL_WATCHING_DEFAULT_MINUTES);
        list.apply_to(&mut device, &[]);
        assert_eq!(device.still_watching_wait(), 60);
        list.apply_settings(HubSettingsForm { still_watching_minutes: Some(0), ..settings_form() }).unwrap();
        list.apply_to(&mut device, &[]);
        assert_eq!(device.still_watching_wait(), crate::settings::STILL_WATCHING_DEFAULT_MINUTES);
    }

    fn names(list: &SyncPayload, id: &str) -> Vec<String> {
        list.categories(id, ItemKind::Live).iter().map(|pref| pref.name.clone()).collect()
    }

    fn with_categories() -> (SyncPayload, String) {
        let mut list = new_list();
        let id = list.save_playlist(None, m3u("One", "http://x.invalid/a.m3u"), false).unwrap().id;
        list.adopt_categories(&id, ItemKind::Live, ["A", "B", "C"].map(String::from).to_vec()).unwrap();
        (list, id)
    }

    #[test]
    fn hidden_categories_go_to_the_bottom() {
        let (mut list, id) = with_categories();
        list.adopt_categories(&id, ItemKind::Live, ["A", "B", "C", "D"].map(String::from).to_vec()).unwrap();
        list.set_category_hidden(&id, ItemKind::Live, "A", true).unwrap();
        assert_eq!(names(&list, &id), ["B", "C", "D", "A"]);
        list.set_category_hidden(&id, ItemKind::Live, "B", true).unwrap();
        assert_eq!(names(&list, &id), ["C", "D", "A", "B"], "each newly hidden goes last");
        list.set_category_hidden(&id, ItemKind::Live, "B", false).unwrap();
        assert_eq!(names(&list, &id), ["C", "D", "B", "A"], "shown again, it ends those showing");
        list.move_category_to(&id, ItemKind::Live, "A", 0).unwrap();
        assert_eq!(names(&list, &id), ["C", "D", "B", "A"], "a hidden one cannot rise above those showing");
        list.move_category_to(&id, ItemKind::Live, "B", 0).unwrap();
        assert_eq!(names(&list, &id), ["B", "C", "D", "A"]);
    }

    #[test]
    fn lists_saved_before_put_hidden_categories_last() {
        let (mut list, id) = with_categories();
        list.prefs.get_mut(&id).unwrap().live_categories[0].hidden = true;
        assert!(list.hidden_categories_last());
        assert_eq!(names(&list, &id), ["B", "C", "A"]);
        assert!(!list.hidden_categories_last(), "nothing left to move");
    }

    #[test]
    fn a_new_list_holds_what_a_new_device_has() {
        let list = new_list();
        assert!(list.playlists.is_empty(), "the demo stays on each device");
        assert_eq!(list.settings.user_agent, Persisted::default().user_agent);
        assert!(!list.settings.parental_enabled);
    }

    #[test]
    fn editing_keeps_what_the_page_is_never_given() {
        let mut list = new_list();
        let id = list.save_playlist(None, xtream("secret"), false).unwrap().id;
        list.playlists[0].expires = Some("2030-01-01".into());
        let again = list.save_playlist(Some(&id), PlaylistForm { name: "Renamed".into(), ..xtream("") }, false).unwrap();
        assert!(!again.source_changed, "so its categories are not read again");
        let saved = &list.playlists[0];
        assert_eq!(saved.name, "Renamed");
        assert_eq!(saved.expires.as_deref(), Some("2030-01-01"));
        assert!(matches!(&saved.kind, PlaylistKind::Xtream(account) if account.password == "secret"));
        assert!(list.save_playlist(Some(&id), xtream("new"), false).unwrap().source_changed);
    }

    #[test]
    fn a_blank_url_keeps_the_saved_one_and_clearing_the_guide_is_asked_for() {
        let mut list = new_list();
        let form = PlaylistForm { epg_url: "http://x.invalid/guide".into(), ..m3u("One", "http://x.invalid/a.m3u") };
        let id = list.save_playlist(None, form, false).unwrap().id;
        list.save_playlist(Some(&id), m3u("One", ""), false).unwrap();
        assert!(matches!(&list.playlists[0].kind, PlaylistKind::M3uUrl(url) if url == "http://x.invalid/a.m3u"));
        assert_eq!(list.playlists[0].epg_url, "http://x.invalid/guide");
        list.save_playlist(Some(&id), m3u("One", ""), true).unwrap();
        assert_eq!(list.playlists[0].epg_url, "");
    }

    #[test]
    fn a_playlist_that_cannot_work_is_refused() {
        let mut list = new_list();
        assert!(list.save_playlist(None, xtream(""), false).unwrap_err().contains("password"));
        assert!(list.save_playlist(None, m3u("", "http://x.invalid/a"), false).is_err());
        assert!(list.save_playlist(None, m3u("One", ""), false).is_err());
        assert!(list.save_playlist(Some("gone"), m3u("One", "http://x.invalid/a"), false).is_err());
        assert!(list.playlists.is_empty());
    }

    #[test]
    fn categories_move_and_hide_and_survive_being_read_again() {
        let (mut list, id) = with_categories();
        list.move_category_to(&id, ItemKind::Live, "C", 0).unwrap();
        assert_eq!(names(&list, &id), ["C", "A", "B"]);
        list.move_category_to(&id, ItemKind::Live, "C", 99).unwrap();
        assert_eq!(names(&list, &id), ["A", "B", "C"]);
        list.move_category_to(&id, ItemKind::Live, "B", 0).unwrap();
        list.set_category_hidden(&id, ItemKind::Live, "A", true).unwrap();
        list.adopt_categories(&id, ItemKind::Live, ["A", "B", "New"].map(String::from).to_vec()).unwrap();
        assert_eq!(names(&list, &id), ["B", "New", "A"], "a new category shows, above the hidden one (#94)");
        assert!(list.categories(&id, ItemKind::Live)[2].hidden);
        list.set_section_hidden(&id, ItemKind::Live, true).unwrap();
        assert!(list.categories(&id, ItemKind::Live).iter().all(|pref| pref.hidden));
        assert!(list.set_category_hidden(&id, ItemKind::Live, "Nope", true).is_err());
        assert!(list.move_category_to("gone", ItemKind::Live, "A", 0).is_err());
    }

    #[test]
    fn a_category_lock_uses_the_key_devices_read() {
        let (mut list, id) = with_categories();
        list.set_category_locked(&id, ItemKind::Live, "A", true).unwrap();
        list.set_category_locked(&id, ItemKind::Live, "A", true).unwrap();
        assert_eq!(list.prefs[&id].locked_categories, vec![category_key(ItemKind::Live, "A")]);
        assert!(list.category_locked(&id, ItemKind::Live, "A"));
        list.set_category_locked(&id, ItemKind::Live, "A", false).unwrap();
        assert!(!list.category_locked(&id, ItemKind::Live, "A"));
    }

    #[test]
    fn parental_control_needs_a_pin_and_the_pin_is_only_ever_hashed() {
        let mut list = new_list();
        let enabled = HubSettingsForm { parental_enabled: true, ..settings_form() };
        assert!(list.apply_settings(enabled.clone()).unwrap_err().contains("PIN"));
        assert!(list.apply_settings(HubSettingsForm { new_pin: "12".into(), ..enabled.clone() }).is_err());
        assert_eq!(list.settings.user_agent, Persisted::default().user_agent, "nothing changes on an error");
        list.apply_settings(HubSettingsForm { new_pin: "4821".into(), ..enabled.clone() }).unwrap();
        let hash = list.settings.parental_pin_hash.clone();
        assert_eq!(check_pin("4821", &hash), PinCheck::Correct);
        assert!(!hash.contains("4821"));
        list.apply_settings(enabled).unwrap();
        assert_eq!(list.settings.parental_pin_hash, hash, "a blank PIN keeps the saved one");
    }

    #[test]
    fn settings_apply_and_the_tmdb_key_is_kept_unless_cleared() {
        let mut list = new_list();
        list.apply_settings(HubSettingsForm { tmdb_api_key: " key ".into(), ..settings_form() }).unwrap();
        assert_eq!(list.settings.tmdb_api_key, "key");
        assert_eq!(list.settings.user_agent, "Mine");
        assert!(list.settings.time_format_24h);
        assert_eq!(list.settings.date_format, DateFormat::Short);
        assert_eq!(list.settings.live_stream_format, StreamFormat::Hls);
        list.apply_settings(HubSettingsForm { user_agent: " ".into(), ..settings_form() }).unwrap();
        assert_eq!(list.settings.tmdb_api_key, "key");
        assert_eq!(list.settings.user_agent, Persisted::default().user_agent);
        list.apply_settings(HubSettingsForm { clear_tmdb: true, ..settings_form() }).unwrap();
        assert_eq!(list.settings.tmdb_api_key, "");
        let mut bad = settings_form();
        bad.subtitles.size = 5.0;
        assert!(list.apply_settings(bad).is_err());
    }

    #[test]
    fn a_new_device_follows_the_hubs_list() {
        let (mut list, id) = with_categories();
        list.set_category_hidden(&id, ItemKind::Live, "B", true).unwrap();
        let mut device = Persisted::default();
        device.sync.role = crate::settings::SyncRole::Client;
        device.sync.client = Some(crate::settings::SyncClientState::default());
        let offer = Offer { source_id: "hub".into(), source_name: "Hub".into(), revision: "1".into(), payload: Box::new(list.clone()), profiles: None };
        let HubNews::Settings(first) = understand_fetch(&mut device, Fetched::Updated(offer)) else {
            panic!("the first list is taken without asking");
        };
        apply_fetched(&mut device, &first);
        assert_eq!(device.managed_by(), Some("Hub"));
        assert!(device.playlist_is_synced(&id));
        assert_eq!(device.playlists[device.active_playlist].id, id, "and leaves the demo");

        list.remove_playlist(&id);
        let offer = Offer { source_id: "hub".into(), source_name: "Hub".into(), revision: "2".into(), payload: Box::new(list), profiles: None };
        let HubNews::Settings(next) = understand_fetch(&mut device, Fetched::Updated(offer)) else {
            panic!("the same source");
        };
        apply_fetched(&mut device, &next);
        assert!(!device.playlists.iter().any(|playlist| playlist.id == id), "removing it on the page removes it here");
    }

    #[test]
    fn a_selection_moves_together_keeping_its_gaps() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let order = names(&["a", "b", "c", "d", "e", "f", "g"]);
        // b, e, and g, with rows between them.
        let chosen = names(&["e", "b", "g"]);
        assert_eq!(step_selection(&order, &chosen, CategoryMove::Up), names(&["b", "a", "c", "e", "d", "g", "f"]));
        assert_eq!(step_selection(&order, &chosen, CategoryMove::Down), names(&["a", "c", "b", "d", "f", "e", "g"]));
        // To the top in the order chosen.
        assert_eq!(step_selection(&order, &chosen, CategoryMove::Top), names(&["e", "b", "g", "a", "c", "d", "f"]));
        // Against the top, the first stays and the one below it stops under it.
        let order = names(&["a", "b", "c"]);
        assert_eq!(step_selection(&order, &names(&["a", "b"]), CategoryMove::Up), order);
        assert_eq!(step_selection(&order, &names(&["a", "c"]), CategoryMove::Up), names(&["a", "c", "b"]));
        // To the bottom in the order chosen, ignoring a name that has gone.
        let order = names(&["a", "b", "c", "d"]);
        assert_eq!(selection_to_bottom(&order, &names(&["c", "gone", "a"])), names(&["b", "d", "c", "a"]));
    }
}
