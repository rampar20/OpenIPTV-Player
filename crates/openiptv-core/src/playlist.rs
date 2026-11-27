use serde::{Deserialize, Serialize};

use crate::catchup::Catchup;
use crate::error::Result;
use crate::m3u::{parse_m3u, M3uPlaylist};
use crate::xtream::XtreamAccount;

/// How the user provided a catalog. OpenIPTV never ships paid catalogs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaylistKind {
    Xtream(XtreamAccount),
    M3uUrl(String),
    M3uText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPlaylist {
    pub id: String,
    pub name: String,
    pub kind: PlaylistKind,
    /// Human-readable expiry from the portal (`YYYY-MM-DD`), if known.
    #[serde(default)]
    pub expires: Option<String>,
    /// The viewer's own guide URL. Empty means use what the playlist provides.
    #[serde(default)]
    pub epg_url: String,
}

/// What the viewer entered to add or edit a playlist.
#[derive(Debug, Clone, Default)]
pub struct PlaylistForm {
    pub name: String,
    /// Xtream login when true, otherwise an M3U URL.
    pub xtream: bool,
    pub host: String,
    pub username: String,
    pub password: String,
    pub m3u_url: String,
    pub epg_url: String,
}

impl PlaylistForm {
    /// The error is a message for the viewer.
    pub fn build(&self, id: String) -> std::result::Result<SavedPlaylist, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Playlist name is required.".into());
        }
        let kind = if self.xtream {
            let account = XtreamAccount::new(&self.host, &self.username, &self.password).map_err(|err| err.to_string())?;
            PlaylistKind::Xtream(account)
        } else {
            let url = self.m3u_url.trim();
            if url.is_empty() {
                return Err("M3U URL is required.".into());
            }
            PlaylistKind::M3uUrl(url.to_string())
        };
        let epg_url = self.epg_url.trim();
        if !epg_url.is_empty() && !epg_url.starts_with("http://") && !epg_url.starts_with("https://") {
            return Err("EPG URL must start with http:// or https://.".into());
        }
        Ok(SavedPlaylist { id, name: name.to_string(), kind, expires: None, epg_url: epg_url.to_string() })
    }
}

/// A playlist as fetched from its source.
#[derive(Debug, Clone, Default)]
pub struct LoadedPlaylist {
    pub items: Vec<CatalogItem>,
    pub expires: Option<String>,
    /// Guide URL the playlist itself declares.
    pub epg_url: Option<String>,
    /// Seconds east of UTC on the panel, for catch-up URLs.
    pub server_offset: i64,
    /// Streams the account may play at once. 0 when unknown, or not a panel.
    pub connections: u32,
    /// Movie and series categories listed but not fetched yet, from `load_xtream_live`.
    pub pending: Vec<PendingCategory>,
}

/// A panel's movie or series category, known by name, whose titles are fetched when opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCategory {
    pub kind: ItemKind,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Section {
    Home,
    Live,
    Movies,
    Series,
    CatchUp,
    Favorites,
    Playlists,
    Settings,
}

impl Section {
    pub fn all() -> &'static [Section] {
        &[
            Section::Home,
            Section::Live,
            Section::Movies,
            Section::Series,
            Section::CatchUp,
            Section::Favorites,
            Section::Playlists,
            Section::Settings,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Home => "Home",
            Section::Live => "Live TV",
            Section::Movies => "Movies",
            Section::Series => "Series",
            Section::CatchUp => "Catch-up",
            Section::Favorites => "Favorites",
            Section::Playlists => "Playlists",
            Section::Settings => "Settings",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: String,
    pub title: String,
    pub group: String,
    pub kind: ItemKind,
    pub poster: Option<String>,
    /// Wide artwork behind a selected movie or series.
    #[serde(default)]
    pub backdrop: Option<String>,
    pub play_url: String,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub referrer: Option<String>,
    pub catchup: bool,
    /// How to reach this channel's archive. Set whenever `catchup` is true.
    #[serde(default)]
    pub catchup_info: Option<Catchup>,
    /// Channel id in the programme guide.
    #[serde(default)]
    pub epg_id: Option<String>,
    /// When the panel added it, in seconds since 1970, for sorting by Latest. 0 when unknown.
    #[serde(default)]
    pub added: u64,
    /// The panel's rating in tenths, out of 100, for sorting by Popular. 0 when unrated.
    #[serde(default)]
    pub rating: u16,
    /// Such as "Comedy", as the panel lists them (#78). A movie's usually come from TMDB
    /// instead, through `genres::MovieGenres`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    /// The title's id on TMDB, when its panel lists it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemKind {
    Live,
    Movie,
    Series,
}

pub fn catalog_from_m3u(text: &str) -> Result<Vec<CatalogItem>> {
    Ok(items_from_entries(parse_m3u(text)?))
}

/// Download and parse an M3U playlist.
pub fn load_m3u(url: &str, user_agent: &str) -> Result<LoadedPlaylist> {
    let playlist = parse_m3u(&fetch_text(url, user_agent)?)?;
    let epg_url = playlist.epg_url.clone();
    Ok(LoadedPlaylist {
        items: items_from_entries(playlist),
        epg_url,
        ..LoadedPlaylist::default()
    })
}

fn fetch_text(url: &str, user_agent: &str) -> Result<String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(user_agent)
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(120))
        .build()?;
    Ok(client
        .get(cache_bust(url))
        .header("cache-control", "no-cache, no-store")
        .header("pragma", "no-cache")
        .send()?
        .error_for_status()?
        .text()?)
}

fn cache_bust(url: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0);
    if url.contains('?') {
        format!("{url}&_={stamp}")
    } else {
        format!("{url}?_={stamp}")
    }
}

fn items_from_entries(playlist: M3uPlaylist) -> Vec<CatalogItem> {
    let M3uPlaylist { entries, .. } = playlist;
    let mut items = Vec::new();
    let mut repeats = std::collections::HashMap::new();
    for entry in entries {
        let base = m3u_id(&entry.url, &mut repeats);
        let placements = placements(entry.group_title.as_deref(), &entry.url);
        let catchup_info = Catchup::from_m3u(
            entry.catchup_mode.as_deref(),
            entry.catchup_source.as_deref(),
            entry.catchup_days.as_deref(),
        );
        let mut ids: Vec<(ItemKind, String)> = Vec::new();
        for (nth, (kind, group)) in placements.into_iter().enumerate() {
            // One title under several categories keeps one id per section, so its favourite and
            // lock follow it. A section after the first gets the id saved since before categories split.
            let id = match ids.iter().find(|(known, _)| *known == kind) {
                Some((_, id)) => id.clone(),
                None => {
                    let id = if nth == 0 { base.clone() } else { format!("{base}-{nth}") };
                    ids.push((kind, id.clone()));
                    id
                }
            };
            items.push(CatalogItem {
                id,
                title: entry.title.clone(),
                group,
                kind,
                poster: entry.tvg_logo.clone(),
                backdrop: None,
                play_url: entry.url.clone(),
                user_agent: entry.user_agent.clone(),
                referrer: entry.referrer.clone(),
                catchup: kind == ItemKind::Live && catchup_info.is_some(),
                catchup_info: catchup_info.clone().filter(|_| kind == ItemKind::Live),
                epg_id: entry.tvg_id.clone(),
                added: 0,
                rating: 0,
                genres: Vec::new(),
                tmdb: None,
            });
        }
    }
    items
}

/// Favorites and history are keyed by this id, so it follows the stream URL and
/// not the row number. A URL listed again gets a counter to stay unique.
fn m3u_id(url: &str, repeats: &mut std::collections::HashMap<u64, u32>) -> String {
    let hash = fnv1a(url);
    let seen = repeats.entry(hash).or_insert(0);
    let id = if *seen == 0 {
        format!("m3u-u{hash:016x}")
    } else {
        format!("m3u-u{hash:016x}d{seen}")
    };
    *seen += 1;
    id
}

/// These ids are saved to disk, so the hash must not change between Rust releases.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// iptv-org and other M3U lists name the section in `group-title` (`Movies`,
/// `Series`, or both separated by `;`). The stream URL is only a fallback.
/// Anything else separated by `;` is several categories, and the title is listed under each,
/// within each section it belongs to. Sections come first, because saved ids depend on that order.
fn placements(group: Option<&str>, url: &str) -> Vec<(ItemKind, String)> {
    let mut names: Vec<&str> = Vec::new();
    for part in group.unwrap_or("").split(';') {
        let name = part.trim();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    let section = |name: &str| {
        let lower = name.to_ascii_lowercase();
        if is_movie_group(&lower) {
            Some(ItemKind::Movie)
        } else if is_series_group(&lower) {
            Some(ItemKind::Series)
        } else {
            None
        }
    };
    let mut placed: Vec<(ItemKind, String)> = names
        .iter()
        .filter_map(|name| section(name).map(|kind| (kind, name.to_string())))
        .collect();
    if placed.is_empty() {
        let kind = guess_kind(url);
        placed.extend(names.iter().map(|name| (kind, name.to_string())));
        if placed.is_empty() {
            placed.push((kind, "All".to_string()));
        }
        return placed;
    }
    let mut kinds: Vec<ItemKind> = Vec::new();
    for (kind, _) in &placed {
        if !kinds.contains(kind) {
            kinds.push(*kind);
        }
    }
    for kind in kinds {
        for name in names.iter().filter(|name| section(name).is_none()) {
            placed.push((kind, name.to_string()));
        }
    }
    placed
}

fn is_movie_group(name: &str) -> bool {
    matches!(name, "movies" | "movie" | "vod" | "vods" | "films" | "film")
}

fn is_series_group(name: &str) -> bool {
    matches!(name, "series" | "tv series" | "tv shows")
}

fn guess_kind(url: &str) -> ItemKind {
    let lower = url.to_ascii_lowercase();
    if lower.contains("/movie/") || lower.contains("/vod/") {
        ItemKind::Movie
    } else if lower.contains("/series/") {
        ItemKind::Series
    } else {
        ItemKind::Live
    }
}

/// Built-in sample catalog so the UI runs without a paid service or vendor demo.
pub fn demo_catalog() -> Vec<CatalogItem> {
    let hls = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";
    let steel = "https://demo.unified-streaming.com/k8s/features/stable/video/tears-of-steel/tears-of-steel.ism/.m3u8";
    vec![
        demo_item("demo-live-1", "Open News (demo)", "News", ItemKind::Live, hls),
        demo_item("demo-live-2", "World Report (demo)", "News", ItemKind::Live, hls),
        demo_item("demo-live-3", "Weather 24 (demo)", "News", ItemKind::Live, hls),
        demo_item("demo-movie-1", "Big Buck Bunny (demo)", "Animation", ItemKind::Movie, hls),
        demo_item("demo-movie-2", "Tears of Steel (demo)", "Films", ItemKind::Movie, steel),
        demo_item("demo-series-1", "Tears of Steel chapters (demo)", "Films", ItemKind::Series, steel),
        demo_item("demo-series-2", "Studio shorts (demo)", "Animation", ItemKind::Series, hls),
        demo_item("demo-live-4", "Open Sports (demo)", "Sports", ItemKind::Live, hls),
    ]
}

/// Format an Xtream `exp_date` (unix seconds or already a date string).
pub fn format_expiry(raw: Option<&str>) -> Option<String> {
    let raw = raw.map(str::trim).filter(|s| !s.is_empty())?;
    if raw.eq_ignore_ascii_case("null") || raw == "0" || raw == "-1" {
        return None;
    }
    if let Ok(ts) = raw.parse::<i64>() {
        return Some(unix_to_ymd(ts));
    }
    Some(raw.to_string())
}

fn unix_to_ymd(ts: i64) -> String {
    let z = ts.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn demo_item(
    id: &str,
    title: &str,
    group: &str,
    kind: ItemKind,
    play_url: &str,
) -> CatalogItem {
    CatalogItem {
        id: id.into(),
        title: title.into(),
        group: group.into(),
        kind,
        poster: None,
        backdrop: None,
        play_url: play_url.into(),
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

#[cfg(test)]
mod tests {
    use super::{catalog_from_m3u, format_expiry, ItemKind, PlaylistForm, PlaylistKind};

    fn m3u_form() -> PlaylistForm {
        PlaylistForm { name: " Mine ".into(), m3u_url: " http://a.test/list.m3u ".into(), ..PlaylistForm::default() }
    }

    #[test]
    fn a_form_builds_a_trimmed_playlist() {
        let playlist = m3u_form().build("id".into()).unwrap();
        assert_eq!(playlist.name, "Mine");
        assert_eq!(playlist.kind, PlaylistKind::M3uUrl("http://a.test/list.m3u".into()));
    }

    #[test]
    fn a_form_explains_what_is_missing() {
        let no_name = PlaylistForm { name: "  ".into(), ..m3u_form() };
        assert_eq!(no_name.build("id".into()).unwrap_err(), "Playlist name is required.");
        let no_url = PlaylistForm { m3u_url: " ".into(), ..m3u_form() };
        assert_eq!(no_url.build("id".into()).unwrap_err(), "M3U URL is required.");
        let bad_guide = PlaylistForm { epg_url: "ftp://a.test".into(), ..m3u_form() };
        assert_eq!(bad_guide.build("id".into()).unwrap_err(), "EPG URL must start with http:// or https://.");
        let bad_host = PlaylistForm { xtream: true, host: String::new(), ..m3u_form() };
        assert!(bad_host.build("id".into()).is_err());
    }

    #[test]
    fn movie_and_series_groups_stay_out_of_live() {
        let text = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Movies\",00s Replay\n\
https://example.invalid/live/00s.m3u8\n\
#EXTINF:-1 group-title=\"Series\",Some Show\n\
https://example.invalid/live/show.m3u8\n\
#EXTINF:-1 group-title=\"Classic;Movies\",Old Film\n\
https://example.invalid/live/old.m3u8\n\
#EXTINF:-1 group-title=\"News\",Headline\n\
https://example.invalid/live/news.m3u8\n\
#EXTINF:-1 group-title=\"General\",Portal Film\n\
http://example.invalid/movie/user/pass/1.mkv\n";
        let items = catalog_from_m3u(text).unwrap();
        assert_eq!(items[0].kind, ItemKind::Movie);
        assert_eq!(items[0].group, "Movies");
        assert_eq!(items[1].kind, ItemKind::Series);
        assert_eq!(items[2].kind, ItemKind::Movie);
        assert_eq!(items[2].group, "Movies");
        assert_eq!(items[3].kind, ItemKind::Movie);
        assert_eq!(items[3].group, "Classic");
        assert_eq!(items[4].kind, ItemKind::Live);
        assert_eq!(items[4].group, "News");
        assert_eq!(items[5].kind, ItemKind::Movie);
    }

    #[test]
    fn a_channel_is_listed_under_each_of_its_categories_as_one_channel() {
        let text = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Entertainment; Family;;Family\",Mixed\n\
https://example.invalid/live/mixed.m3u8\n\
#EXTINF:-1 group-title=\";\",Nameless\n\
https://example.invalid/live/nameless.m3u8\n\
#EXTINF:-1 group-title=\"Movies;Series\",Both\n\
https://example.invalid/live/both.m3u8\n";
        let items = catalog_from_m3u(text).unwrap();
        assert_eq!(items[0].group, "Entertainment");
        assert_eq!(items[1].group, "Family");
        assert_eq!(items[0].id, items[1].id);
        assert_eq!(items[0].kind, ItemKind::Live);
        assert_eq!(items[2].group, "All");
        // A movie and a series are separate titles, as they always were.
        assert_eq!(items[3].kind, ItemKind::Movie);
        assert_eq!(items[4].kind, ItemKind::Series);
        assert_ne!(items[3].id, items[4].id);
        assert_eq!(items.len(), 5);
    }

    #[test]
    fn a_title_in_a_section_keeps_its_other_categories() {
        let text = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Comedy;Series\",One\n\
https://example.invalid/live/one.m3u8\n\
#EXTINF:-1 group-title=\"Drama;Movies;Series;Movies\",Two\n\
https://example.invalid/live/two.m3u8\n";
        let items = catalog_from_m3u(text).unwrap();
        let listed = |title: &str| -> Vec<(ItemKind, &str, &str)> {
            items.iter().filter(|item| item.title == title).map(|item| (item.kind, item.group.as_str(), item.id.as_str())).collect()
        };
        let one = listed("One");
        assert_eq!(one.iter().map(|row| (row.0, row.1)).collect::<Vec<_>>(), [(ItemKind::Series, "Series"), (ItemKind::Series, "Comedy")]);
        assert_eq!(one[0].2, one[1].2);
        let two = listed("Two");
        assert_eq!(
            two.iter().map(|row| (row.0, row.1)).collect::<Vec<_>>(),
            [(ItemKind::Movie, "Movies"), (ItemKind::Series, "Series"), (ItemKind::Movie, "Drama"), (ItemKind::Series, "Drama")]
        );
        // The movie and the series stay separate titles, each with the id it was saved under.
        assert_eq!(two[0].2, two[2].2);
        assert_eq!(two[1].2, two[3].2);
        assert_eq!(two[1].2, format!("{}-1", two[0].2));
    }

    #[test]
    fn m3u_items_carry_their_guide_id_and_archive() {
        let text = "#EXTM3U\n#EXTINF:-1 tvg-id=\"a.uk\" catchup=\"shift\" catchup-days=\"2\",A\nhttp://x.invalid/a\n#EXTINF:-1,B\nhttp://x.invalid/b\n#EXTINF:-1 group-title=\"Movies\" catchup=\"shift\",C\nhttp://x.invalid/c\n";
        let items = catalog_from_m3u(text).unwrap();
        assert_eq!(items[0].epg_id.as_deref(), Some("a.uk"));
        assert!(items[0].catchup);
        assert_eq!(items[0].catchup_info.as_ref().unwrap().days, 2);
        assert!(!items[1].catchup && items[1].catchup_info.is_none());
        assert!(!items[2].catchup && items[2].catchup_info.is_none());
    }

    #[test]
    fn m3u_ids_survive_a_reorder_and_stay_unique() {
        let first = "#EXTM3U\n#EXTINF:-1,A\nhttp://x.invalid/a\n#EXTINF:-1,B\nhttp://x.invalid/b\n";
        let second = "#EXTM3U\n#EXTINF:-1,New\nhttp://x.invalid/n\n#EXTINF:-1,B\nhttp://x.invalid/b\n#EXTINF:-1,A\nhttp://x.invalid/a\n";
        let before = catalog_from_m3u(first).unwrap();
        let after = catalog_from_m3u(second).unwrap();
        assert_eq!(before[0].id, after[2].id);
        assert_eq!(before[1].id, after[1].id);
        // Saved on disk, so this exact value must never change.
        assert_eq!(before[0].id, "m3u-u88fae4e32a8c9aa4");

        let repeated = "#EXTM3U\n#EXTINF:-1,A\nhttp://x.invalid/a\n#EXTINF:-1,A again\nhttp://x.invalid/a\n#EXTINF:-1 group-title=\"Movies;Series\",C\nhttp://x.invalid/c\n";
        let ids: std::collections::HashSet<_> = catalog_from_m3u(repeated).unwrap().into_iter().map(|item| item.id).collect();
        assert_eq!(ids.len(), 4);
    }

    #[test]
    fn expiry_unix_and_missing() {
        assert_eq!(format_expiry(None), None);
        assert_eq!(format_expiry(Some("0")), None);
        assert_eq!(format_expiry(Some("1735689600")), Some("2025-01-01".into()));
        assert_eq!(format_expiry(Some("2026-10-30")), Some("2026-10-30".into()));
    }
}
