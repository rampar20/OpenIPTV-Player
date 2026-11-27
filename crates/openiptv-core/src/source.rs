//! A playlist as a browse screen reads it, one category at a time. A panel can list
//! hundreds of thousands of titles, so only the category on screen is fetched.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

use crate::browse::{search_key, section_matches, title_matches, MatchTally, SectionMatches};
use crate::catchup::{catchup_url, Catchup, CatchupSource};
use crate::epg::{fetch_xmltv, guide_window, EpgData, Programme};
use crate::error::{Error, Result};
use crate::guide::{archive_rows, now, source_for, GuideSource};
use crate::playlist::{demo_catalog, format_expiry, load_m3u, CatalogItem, ItemKind, PlaylistKind, SavedPlaylist};
use crate::series::{fetch_movie_info, fetch_series, local_season, SeriesDetails};
use crate::xtream::XtreamMovieInfo;
use crate::settings::{prefs_for, prefs_for_mut, sync_categories, Persisted, SavedItem};
use crate::xtream::{load_xtream_category, XtreamAccount, XtreamCategory, XtreamClient};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseCategory {
    pub id: String,
    pub name: String,
    pub kind: ItemKind,
}

/// About 10 MB of titles, on devices with little memory to spare.
const KEPT_PANEL_ROWS: usize = 20_000;

type PanelKey = (ItemKind, String);

/// The panel categories fetched so far, so going back to one asks the panel nothing.
#[derive(Default)]
struct PanelCache {
    rows: HashMap<PanelKey, Arc<Vec<CatalogItem>>>,
    /// Oldest use first.
    order: VecDeque<PanelKey>,
    total: usize,
    /// Being fetched now. A second caller waits for that answer, rather than asking again.
    fetching: HashSet<PanelKey>,
}

impl PanelCache {
    fn get(&mut self, key: &PanelKey) -> Option<Arc<Vec<CatalogItem>>> {
        let rows = self.rows.get(key)?.clone();
        self.order.retain(|kept| kept != key);
        self.order.push_back(key.clone());
        Some(rows)
    }

    /// The newest category stays, however large it is.
    fn put(&mut self, key: PanelKey, rows: Vec<CatalogItem>) {
        self.total += rows.len();
        self.rows.insert(key.clone(), Arc::new(rows));
        self.order.push_back(key);
        while self.total > KEPT_PANEL_ROWS && self.order.len() > 1 {
            if let Some(gone) = self.order.pop_front().and_then(|oldest| self.rows.remove(&oldest)) {
                self.total -= gone.len();
            }
        }
    }
}

enum Rows {
    Panel { client: XtreamClient, live_extension: String },
    /// M3U lists come as one file, so they are held whole.
    Whole(Vec<CatalogItem>),
}

pub struct CatalogSource {
    rows: Rows,
    categories: Vec<BrowseCategory>,
    pub expires: Option<String>,
    /// Streams the account may play at once. 0 when unknown, or not a panel.
    pub connections: u32,
    server_offset: i64,
    guide: GuideSource,
    user_agent: String,
    xmltv: Mutex<Option<Arc<EpgData>>>,
    /// The panel's XMLTV guide, for channels whose own listing has nothing current.
    panel_guide: crate::guide::PanelGuide,
    search: Mutex<Option<Arc<Vec<SearchRow>>>>,
    panel_cache: Mutex<PanelCache>,
    panel_answered: Condvar,
}

/// One title of a panel, kept small because a panel can list hundreds of thousands.
struct SearchRow {
    kind: ItemKind,
    id: u64,
    title: Box<str>,
    group: Arc<str>,
    poster: Option<Box<str>>,
    extension: Option<Box<str>>,
    /// Days of TV archive. Zero means none.
    archive_days: u32,
    epg_id: Option<Box<str>>,
}

impl SearchRow {
    /// The same title a category fetch would give.
    fn item(&self, account: &XtreamAccount, live_extension: &str) -> CatalogItem {
        let (id, play_url) = match self.kind {
            ItemKind::Live => (format!("live-{}", self.id), account.live_stream_url(self.id, live_extension)),
            ItemKind::Movie => (format!("vod-{}", self.id), account.vod_url(self.id, self.extension.as_deref().unwrap_or("mp4"))),
            ItemKind::Series => (format!("series-{}", self.id), String::new()),
        };
        CatalogItem {
            id,
            title: self.title.to_string(),
            group: self.group.to_string(),
            kind: self.kind,
            poster: self.poster.as_deref().map(str::to_string),
            backdrop: None,
            play_url,
            user_agent: None,
            referrer: None,
            catchup: self.archive_days > 0,
            catchup_info: (self.archive_days > 0).then_some(Catchup {
                days: self.archive_days,
                source: CatchupSource::Xtream { stream_id: self.id },
            }),
            epg_id: self.epg_id.as_deref().map(str::to_string),
            added: 0,
            rating: 0,
            genres: Vec::new(),
            tmdb: None,
        }
    }
}

fn category_names(categories: &[BrowseCategory], kind: ItemKind) -> HashMap<&str, Arc<str>> {
    categories
        .iter()
        .filter(|category| category.kind == kind)
        .map(|category| (category.id.as_str(), Arc::from(category.name.as_str())))
        .collect()
}

fn split_media(media: &str) -> (&str, &str) {
    media.rsplit_once('.').unwrap_or((media, "mp4"))
}

fn panel_categories(listed: Result<Vec<XtreamCategory>>, kind: ItemKind, into: &mut Vec<BrowseCategory>) {
    for category in listed.unwrap_or_default() {
        let name = category.category_name.trim();
        if !name.is_empty() {
            into.push(BrowseCategory { id: category.category_id, name: name.to_string(), kind });
        }
    }
}

/// Put one section's categories in the viewer's saved order. A new one goes last.
pub fn in_saved_order(state: &mut Persisted, kind: ItemKind, mut categories: Vec<BrowseCategory>) -> Vec<BrowseCategory> {
    sync_categories(prefs_for_mut(state, kind), categories.iter().map(|category| category.name.clone()));
    let prefs = prefs_for(state, kind);
    categories.sort_by_key(|category| prefs.iter().position(|pref| pref.name == category.name));
    categories
}

/// Categories in the order the list first mentions them, which is the order its author chose.
fn whole_categories(items: &[CatalogItem]) -> Vec<BrowseCategory> {
    let mut seen = HashSet::new();
    let mut categories = Vec::new();
    for item in items {
        if seen.insert((item.kind, item.group.as_str())) {
            categories.push(BrowseCategory { id: item.group.clone(), name: item.group.clone(), kind: item.kind });
        }
    }
    categories
}

/// A saved title from a panel, rebuilt without its list: the panel's file name gives its
/// address. None when the saved id is not one a panel gives.
pub fn saved_panel_item(account: &XtreamAccount, saved: &SavedItem, live_extension: &str) -> Option<CatalogItem> {
    let base = saved.id.split('|').next().unwrap_or(&saved.id);
    let (stem, extension) = split_media(&saved.media);
    let play_url = if base.starts_with("live-") {
        account.live_stream_url(base.strip_prefix("live-")?.parse().ok()?, live_extension)
    } else if base.starts_with("vod-") {
        account.vod_url(stem.parse().ok()?, extension)
    } else if saved.id.contains('|') {
        account.series_url(stem.parse().ok()?, extension)
    } else {
        String::new()
    };
    let archive = base.strip_prefix("live-").and_then(|id| id.parse().ok());
    Some(CatalogItem {
        id: saved.id.clone(),
        title: saved.title.clone(),
        group: saved.group.clone(),
        kind: saved.kind,
        poster: saved.poster.clone(),
        backdrop: None,
        play_url,
        user_agent: None,
        referrer: None,
        catchup: false,
        catchup_info: archive.map(|stream_id| Catchup { days: 7, source: CatchupSource::Xtream { stream_id } }),
        epg_id: None,
        added: 0,
        rating: 0,
        genres: Vec::new(),
        tmdb: None,
    })
}

impl CatalogSource {
    /// Blocks on the network. `live_extension` is the Live Stream Format setting.
    pub fn open(playlist: &SavedPlaylist, user_agent: &str, live_extension: &str) -> Result<Self> {
        let (items, declared) = match &playlist.kind {
            PlaylistKind::Xtream(account) => return Self::open_panel(playlist, account, user_agent, live_extension),
            PlaylistKind::M3uUrl(url) => {
                let loaded = load_m3u(url, user_agent)?;
                (loaded.items, loaded.epg_url)
            }
            PlaylistKind::M3uText => (demo_catalog(), None),
        };
        let categories = whole_categories(&items);
        Ok(Self {
            rows: Rows::Whole(items),
            categories,
            expires: None,
            connections: 0,
            server_offset: 0,
            guide: source_for(playlist, declared.as_deref()),
            user_agent: user_agent.to_string(),
            xmltv: Mutex::new(None),
            panel_guide: Default::default(),
            search: Mutex::new(None),
            panel_cache: Mutex::default(),
            panel_answered: Condvar::new(),
        })
    }

    fn open_panel(playlist: &SavedPlaylist, account: &XtreamAccount, user_agent: &str, live_extension: &str) -> Result<Self> {
        let client = XtreamClient::new(account.clone())?;
        let auth = client.authenticate()?;
        let expires = format_expiry(auth.user_info.as_ref().and_then(|info| info.exp_date.as_deref()));
        let mut categories = Vec::new();
        panel_categories(client.live_categories(), ItemKind::Live, &mut categories);
        panel_categories(client.vod_categories(), ItemKind::Movie, &mut categories);
        panel_categories(client.series_categories(), ItemKind::Series, &mut categories);
        if categories.is_empty() {
            return Err(Error::Xtream("The playlist returned no categories.".into()));
        }
        Ok(Self {
            rows: Rows::Panel { client, live_extension: live_extension.to_string() },
            categories,
            expires,
            connections: auth.max_connections(),
            server_offset: auth.server_offset(),
            guide: source_for(playlist, None),
            user_agent: user_agent.to_string(),
            xmltv: Mutex::new(None),
            panel_guide: Default::default(),
            search: Mutex::new(None),
            panel_cache: Mutex::default(),
            panel_answered: Condvar::new(),
        })
    }

    pub fn categories(&self, kind: ItemKind) -> Vec<BrowseCategory> {
        self.categories.iter().filter(|category| category.kind == kind).cloned().collect()
    }

    /// May block on the network.
    pub fn items(&self, category: &BrowseCategory) -> Result<Vec<CatalogItem>> {
        match &self.rows {
            Rows::Panel { client, live_extension } => {
                let key = (category.kind, category.id.clone());
                let mut cache = self.panel_cache.lock().expect("panel cache");
                loop {
                    if let Some(rows) = cache.get(&key) {
                        return Ok(rows.as_ref().clone());
                    }
                    if !cache.fetching.contains(&key) {
                        break;
                    }
                    cache = self.panel_answered.wait(cache).expect("panel cache");
                }
                cache.fetching.insert(key.clone());
                drop(cache);
                let fetched = load_xtream_category(client, category.kind, &category.id, &category.name, live_extension);
                let mut cache = self.panel_cache.lock().expect("panel cache");
                cache.fetching.remove(&key);
                if let Ok(rows) = &fetched {
                    cache.put(key, rows.clone());
                }
                self.panel_answered.notify_all();
                fetched
            }
            Rows::Whole(_) => Ok(self.cached_items(category).unwrap_or_default()),
        }
    }

    /// A category's titles, if having them needs no network.
    pub fn cached_items(&self, category: &BrowseCategory) -> Option<Vec<CatalogItem>> {
        match &self.rows {
            Rows::Panel { .. } => {
                let key = (category.kind, category.id.clone());
                self.panel_cache.lock().expect("panel cache").get(&key).map(|rows| rows.as_ref().clone())
            }
            Rows::Whole(items) => Some(
                items
                    .iter()
                    .filter(|item| item.kind == category.kind && item.group == category.id)
                    .cloned()
                    .collect(),
            ),
        }
    }

    /// Fetches a category the viewer may open next. Blocks on the network. A failure is
    /// not worth mentioning here, because opening the category tries again and says so.
    pub fn prefetch(&self, category: &BrowseCategory) {
        if matches!(self.rows, Rows::Panel { .. }) {
            let _ = self.items(category);
        }
    }

    /// The plot, backdrop, and seasons of a series. May block on the network.
    pub fn series(&self, item: &CatalogItem) -> Result<SeriesDetails> {
        let panel_id = item.id.strip_prefix("series-").and_then(|id| id.parse().ok());
        match (&self.rows, panel_id) {
            (Rows::Panel { client, .. }, Some(series_id)) => {
                fetch_series(client.account(), series_id, item.poster.clone())
            }
            _ => Ok(SeriesDetails { seasons: local_season(item), ..SeriesDetails::default() }),
        }
    }

    /// A movie's plot and backdrop, which only a panel has. May block on the network.
    pub fn movie_info(&self, item: &CatalogItem) -> Result<XtreamMovieInfo> {
        let vod_id = item.id.strip_prefix("vod-").and_then(|id| id.parse().ok());
        match (&self.rows, vod_id) {
            (Rows::Panel { client, .. }, Some(vod_id)) => fetch_movie_info(client.account(), vod_id),
            _ => Ok(XtreamMovieInfo::default()),
        }
    }

    /// Rebuild a saved title. None means a list no longer has it. May not block.
    pub fn resolve(&self, saved: &SavedItem) -> Option<CatalogItem> {
        let base = saved.id.split('|').next().unwrap_or(&saved.id);
        match &self.rows {
            Rows::Whole(items) => items.iter().find(|item| item.id == base).cloned(),
            Rows::Panel { client, live_extension } => saved_panel_item(client.account(), saved, live_extension),
        }
    }

    /// Which sections hold titles matching the query. The first search of a panel downloads
    /// all its lists, so it blocks. `end_search` frees them again.
    pub fn search_sections(&self, query: &str, hidden: impl Fn(ItemKind, &str) -> bool) -> Result<Vec<SectionMatches>> {
        match &self.rows {
            Rows::Whole(items) => Ok(section_matches(items, query, hidden)),
            Rows::Panel { client, .. } => {
                let key = search_key(query);
                let mut tally = MatchTally::new();
                if key.is_empty() {
                    return Ok(tally.finish());
                }
                for row in self.search_rows(client)?.iter() {
                    if title_matches(&row.title, &key) && !hidden(row.kind, &row.group) {
                        tally.add(row.kind, &row.group, true);
                    }
                }
                Ok(tally.finish())
            }
        }
    }

    /// One section's titles matching the query, in one category or, with none named, each title
    /// once. Blocks as `search_sections` does.
    pub fn search_titles(
        &self,
        kind: ItemKind,
        query: &str,
        category: Option<&str>,
        hidden: impl Fn(ItemKind, &str) -> bool,
        limit: usize,
    ) -> Result<Vec<CatalogItem>> {
        let key = search_key(query);
        if key.is_empty() {
            return Ok(Vec::new());
        }
        let in_place = |row_kind: ItemKind, group: &str| {
            row_kind == kind && category.is_none_or(|name| name == group) && !hidden(row_kind, group)
        };
        match &self.rows {
            Rows::Whole(items) => {
                let mut seen = HashSet::new();
                Ok(items
                    .iter()
                    .filter(|item| {
                        in_place(item.kind, &item.group)
                            && title_matches(&item.title, &key)
                            && (category.is_some() || seen.insert(item.id.as_str()))
                    })
                    .take(limit)
                    .cloned()
                    .collect())
            }
            Rows::Panel { client, live_extension } => {
                let rows = self.search_rows(client)?;
                Ok(rows
                    .iter()
                    .filter(|row| in_place(row.kind, &row.group) && title_matches(&row.title, &key))
                    .take(limit)
                    .map(|row| row.item(client.account(), live_extension))
                    .collect())
            }
        }
    }

    pub fn end_search(&self) {
        *self.search.lock().expect("search index") = None;
    }

    fn search_rows(&self, client: &XtreamClient) -> Result<Arc<Vec<SearchRow>>> {
        if let Some(rows) = self.search.lock().expect("search index").clone() {
            return Ok(rows);
        }
        let mut rows = Vec::new();
        let group = |names: &HashMap<&str, Arc<str>>, id: &Option<String>, fallback: &str| -> Arc<str> {
            id.as_deref().and_then(|id| names.get(id).cloned()).unwrap_or_else(|| Arc::from(fallback))
        };
        let names = category_names(&self.categories, ItemKind::Live);
        for row in client.live_streams()? {
            rows.push(SearchRow {
                kind: ItemKind::Live,
                id: row.stream_id,
                group: group(&names, &row.category_id, "Live"),
                title: row.name.into(),
                poster: row.stream_icon.map(String::into_boxed_str),
                extension: None,
                archive_days: if row.tv_archive.unwrap_or(0) > 0 {
                    row.tv_archive_duration.filter(|days| *days > 0).unwrap_or(7) as u32
                } else {
                    0
                },
                epg_id: row.epg_channel_id.map(String::into_boxed_str),
            });
        }
        let names = category_names(&self.categories, ItemKind::Movie);
        for row in client.vod_streams()? {
            rows.push(SearchRow {
                kind: ItemKind::Movie,
                id: row.stream_id,
                group: group(&names, &row.category_id, "Movies"),
                title: row.name.into(),
                poster: row.stream_icon.map(String::into_boxed_str),
                extension: row.container_extension.map(String::into_boxed_str),
                archive_days: 0,
                epg_id: None,
            });
        }
        let names = category_names(&self.categories, ItemKind::Series);
        for row in client.series()? {
            rows.push(SearchRow {
                kind: ItemKind::Series,
                id: row.series_id,
                group: group(&names, &row.category_id, "Series"),
                title: row.name.into(),
                poster: row.cover.map(String::into_boxed_str),
                extension: None,
                archive_days: 0,
                epg_id: None,
            });
        }
        let rows = Arc::new(rows);
        *self.search.lock().expect("search index") = Some(rows.clone());
        Ok(rows)
    }

    /// Channels with a TV archive. May block on the network.
    pub fn archive_channels(&self) -> Result<Vec<CatalogItem>> {
        match &self.rows {
            Rows::Whole(items) => {
                let mut seen = HashSet::new();
                Ok(items.iter().filter(|item| item.catchup && seen.insert(item.id.as_str())).cloned().collect())
            }
            Rows::Panel { client, live_extension } => {
                let names = category_names(&self.categories, ItemKind::Live);
                Ok(client
                    .live_streams()?
                    .into_iter()
                    .filter(|row| row.tv_archive.unwrap_or(0) > 0)
                    .map(|row| {
                        let group = row.category_id.as_deref().and_then(|id| names.get(id)).map_or("Live".to_string(), |name| name.to_string());
                        crate::xtream::live_item(client.account(), row, group, live_extension)
                    })
                    .collect())
            }
        }
    }

    /// This channel's programmes, oldest first. Empty when the playlist has no guide.
    /// May block on the network, and the first call with an XMLTV guide downloads it.
    pub fn programmes(&self, item: &CatalogItem) -> Vec<Programme> {
        match &self.guide {
            GuideSource::None => Vec::new(),
            GuideSource::Xtream(_) => {
                let Rows::Panel { client, .. } = &self.rows else {
                    return Vec::new();
                };
                self.panel_guide.programmes(client, item, &self.user_agent)
            }
            GuideSource::Xmltv(urls) => {
                let data = self.xmltv_data(urls);
                data.programmes(item.epg_id.as_deref(), &item.title).to_vec()
            }
        }
    }

    fn xmltv_data(&self, urls: &[String]) -> Arc<EpgData> {
        let mut cached = self.xmltv.lock().expect("guide");
        if let Some(data) = cached.as_ref() {
            return data.clone();
        }
        let window = guide_window(now());
        let mut merged = EpgData::default();
        for url in urls {
            if let Ok(data) = fetch_xmltv(url, &self.user_agent, window) {
                merged.merge(data);
            }
        }
        let data = Arc::new(merged);
        *cached = Some(data.clone());
        data
    }

    /// Finished programmes the archive of this channel can still play, newest first.
    pub fn archive_programmes(&self, item: &CatalogItem, days: u32) -> Vec<Programme> {
        archive_rows(&self.programmes(item), days, now())
    }

    /// The stream of one past programme. None when the channel has no archive.
    pub fn archive_url(&self, item: &CatalogItem, start: i64, stop: i64) -> Option<String> {
        let (catchup, play_url, account) = match &self.rows {
            Rows::Panel { client, .. } => {
                let stream_id = item.id.strip_prefix("live-")?.parse().ok()?;
                (Catchup { days: 7, source: CatchupSource::Xtream { stream_id } }, item.play_url.clone(), Some(client.account()))
            }
            Rows::Whole(items) => {
                let known = items.iter().find(|known| known.id == item.id)?;
                (known.catchup_info.clone()?, known.play_url.clone(), None)
            }
        };
        catchup_url(&catchup, &play_url, account, self.server_offset, start, stop, now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::demo_playlist;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Answers like a panel. `honours_filter` false is an older panel that ignores `category_id`.
    fn panel(honours_filter: bool, requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
                let mut stream = stream.unwrap();
                let mut buffer = [0; 2048];
                let read = stream.read(&mut buffer).unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let filtered = honours_filter && path.contains("category_id=9");
                let body = if path.contains("action=get_live_categories") {
                    r#"[{"category_id":"1","category_name":"News"}]"#
                } else if path.contains("action=get_vod_categories") {
                    r#"[{"category_id":"9","category_name":"Films"},{"category_id":"8","category_name":" "}]"#
                } else if path.contains("action=get_series_categories") {
                    "[]"
                } else if path.contains("action=get_vod_streams") && filtered {
                    r#"[{"name":"Mine","stream_id":5,"category_id":"9"},
                        {"name":"Also","stream_id":6,"category_id":"7","category_ids":[7,9]}]"#
                } else if path.contains("action=get_vod_streams") {
                    r#"[{"name":"Mine","stream_id":5,"category_id":"9","container_extension":"mkv"},
                        {"name":"Other","stream_id":7,"category_id":"7"}]"#
                } else {
                    r#"{"user_info":{"status":"Active","exp_date":"1893456000"}}"#
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        format!("http://{address}")
    }

    #[test]
    fn categories_follow_the_saved_order_and_new_ones_go_last() {
        let source = CatalogSource::open(&demo_playlist(), "test", "m3u8").unwrap();
        let mut state = Persisted::default();
        let names = |state: &mut Persisted| -> Vec<String> {
            in_saved_order(state, ItemKind::Live, source.categories(ItemKind::Live)).into_iter().map(|c| c.name).collect()
        };
        assert_eq!(names(&mut state), vec!["News", "Sports"]);
        state.move_category(ItemKind::Live, "Sports", crate::settings::CategoryMove::Top);
        assert_eq!(names(&mut state), vec!["Sports", "News"]);
        state.live_categories.retain(|pref| pref.name != "News");
        assert_eq!(names(&mut state), vec!["Sports", "News"]);
    }

    fn saved(id: &str, kind: ItemKind, media: &str) -> SavedItem {
        SavedItem { id: id.into(), title: "T".into(), group: "G".into(), kind, poster: None, media: media.into() }
    }

    #[test]
    fn a_saved_title_gets_its_panel_url_back_from_the_login() {
        let source = CatalogSource::open(&panel_playlist(&panel(true, 4)), "test", "ts").unwrap();
        let url = |saved: SavedItem| source.resolve(&saved).unwrap().play_url;
        assert!(url(saved("vod-5", ItemKind::Movie, "5.mkv")).ends_with("/movie/user/pass/5.mkv"));
        assert!(url(saved("live-3", ItemKind::Live, "3.m3u8")).ends_with("/live/user/pass/3.ts"), "the current format wins");
        assert!(url(saved("series-9|S01E02", ItemKind::Series, "71.mp4")).ends_with("/series/user/pass/71.mp4"));
        assert_eq!(url(saved("series-9", ItemKind::Series, "")), "");
    }

    #[test]
    fn a_saved_title_in_a_whole_list_is_found_by_id() {
        let source = CatalogSource::open(&demo_playlist(), "test", "m3u8").unwrap();
        assert!(!source.resolve(&saved("demo-live-1", ItemKind::Live, "")).unwrap().play_url.is_empty());
        assert!(source.resolve(&saved("gone", ItemKind::Live, "")).is_none());
    }

    #[test]
    fn a_search_ignores_case_stops_at_the_limit_and_keeps_to_its_section() {
        let source = CatalogSource::open(&demo_playlist(), "test", "m3u8").unwrap();
        let none = |_: ItemKind, _: &str| false;
        let live = source.search_titles(ItemKind::Live, "DEMO", None, none, 1).unwrap();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].kind, ItemKind::Live);
        let bunny = source.search_titles(ItemKind::Movie, "bunny", None, none, 10).unwrap();
        assert_eq!(bunny[0].title, "Big Buck Bunny (demo)");
        assert!(source.search_titles(ItemKind::Live, "bunny", None, none, 10).unwrap().is_empty());
        assert!(source.search_titles(ItemKind::Movie, "  ", None, none, 10).unwrap().is_empty());
        assert!(source.search_titles(ItemKind::Movie, "bunny", Some("Nowhere"), none, 10).unwrap().is_empty());
        let group = bunny[0].group.clone();
        assert!(source.search_titles(ItemKind::Movie, "bunny", None, |_, name| name == group, 10).unwrap().is_empty());
        let found = source.search_sections("bunny", none).unwrap();
        assert_eq!(found[1].count, bunny.len());
        assert_eq!(found[1].categories.get(bunny[0].group.as_str()), Some(&bunny.len()));
    }

    #[test]
    fn a_panel_search_finds_titles_as_a_category_fetch_would_give_them() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(7) {
                let mut stream = stream.unwrap();
                let mut buffer = [0; 2048];
                let read = stream.read(&mut buffer).unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let body = if path.contains("action=get_live_categories") {
                    r#"[{"category_id":"1","category_name":"News"}]"#
                } else if path.contains("action=get_vod_categories") {
                    r#"[{"category_id":"9","category_name":"Films"}]"#
                } else if path.contains("action=get_series_categories") {
                    "[]"
                } else if path.contains("action=get_live_streams") {
                    r#"[{"name":"World News","stream_id":3,"category_id":"1","tv_archive":1,"tv_archive_duration":"5"}]"#
                } else if path.contains("action=get_vod_streams") {
                    r#"[{"name":"The News Movie","stream_id":5,"category_id":"9","container_extension":"mkv"},
                        {"name":"Other","stream_id":6,"category_id":"9"}]"#
                } else if path.contains("action=get_series") {
                    "[]"
                } else {
                    r#"{"user_info":{"status":"Active","exp_date":"1893456000"}}"#
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        let source = CatalogSource::open(&panel_playlist(&format!("http://{address}")), "test", "ts").unwrap();
        let none = |_: ItemKind, _: &str| false;
        // Exactly one download, because a second would find nothing listening.
        let found = source.search_sections("news", none).unwrap();
        assert_eq!((found[0].count, found[1].count, found[2].count), (1, 1, 0));
        let channel = source.search_titles(ItemKind::Live, "NEWS", Some("News"), none, 10).unwrap().remove(0);
        assert_eq!(channel.id, "live-3");
        assert!(channel.play_url.ends_with("/live/user/pass/3.ts"));
        assert_eq!(channel.catchup_info.map(|info| info.days), Some(5));
        let movie = source.search_titles(ItemKind::Movie, "news", None, none, 10).unwrap().remove(0);
        assert!(movie.play_url.ends_with("/movie/user/pass/5.mkv"));
        assert_eq!(movie.group, "Films");
    }

    #[test]
    fn a_list_with_no_guide_or_archive_says_so() {
        let source = CatalogSource::open(&demo_playlist(), "test", "m3u8").unwrap();
        let item = source.resolve(&saved("demo-live-1", ItemKind::Live, "")).unwrap();
        assert!(source.programmes(&item).is_empty());
        assert!(source.archive_channels().unwrap().is_empty());
        assert_eq!(source.archive_url(&item, 100, 200), None);
    }

    fn panel_playlist(base: &str) -> SavedPlaylist {
        SavedPlaylist {
            id: "x".into(),
            name: "Panel".into(),
            kind: PlaylistKind::Xtream(XtreamAccount::new(base, "user", "pass").unwrap()),
            expires: None,
            epg_url: String::new(),
        }
    }

    #[test]
    fn a_panel_opens_with_only_its_categories() {
        let source = CatalogSource::open(&panel_playlist(&panel(true, 4)), "test", "m3u8").unwrap();
        assert_eq!(source.expires.as_deref(), Some("2030-01-01"));
        assert_eq!(source.categories(ItemKind::Live)[0].name, "News");
        let movies = source.categories(ItemKind::Movie);
        assert_eq!(movies.len(), 1, "a blank category name is left out");
        assert!(source.categories(ItemKind::Series).is_empty());
    }

    #[test]
    fn a_category_keeps_its_rows_even_from_a_panel_that_ignores_the_filter() {
        for (honours, expected) in [(true, vec!["Mine", "Also"]), (false, vec!["Mine"])] {
            let source = CatalogSource::open(&panel_playlist(&panel(honours, 5)), "test", "m3u8").unwrap();
            let films = &source.categories(ItemKind::Movie)[0];
            let items = source.items(films).unwrap();
            let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
            assert_eq!(titles, expected);
            assert!(items.iter().all(|item| item.group == "Films" && item.kind == ItemKind::Movie));
        }
    }

    #[test]
    fn a_panel_category_is_asked_for_once_and_then_kept() {
        // Exactly one request after opening, so another would find nothing listening.
        let source = CatalogSource::open(&panel_playlist(&panel(true, 5)), "test", "m3u8").unwrap();
        let films = source.categories(ItemKind::Movie).remove(0);
        assert!(source.cached_items(&films).is_none(), "nothing is fetched until it is wanted");
        let first = source.items(&films).unwrap();
        assert_eq!(source.items(&films).unwrap(), first);
        assert_eq!(source.cached_items(&films).unwrap(), first);
    }

    #[test]
    fn two_callers_of_one_panel_category_share_one_request() {
        let source = Arc::new(CatalogSource::open(&panel_playlist(&panel(true, 5)), "test", "m3u8").unwrap());
        let films = source.categories(ItemKind::Movie).remove(0);
        let early = {
            let (source, films) = (source.clone(), films.clone());
            std::thread::spawn(move || source.prefetch(&films))
        };
        assert_eq!(source.items(&films).unwrap().len(), 2);
        early.join().unwrap();
    }

    #[test]
    fn a_failed_panel_category_is_not_kept_and_can_be_tried_again() {
        let source = CatalogSource::open(&panel_playlist(&panel(true, 4)), "test", "m3u8").unwrap();
        let films = source.categories(ItemKind::Movie).remove(0);
        source.prefetch(&films);
        assert!(source.cached_items(&films).is_none());
        assert!(source.items(&films).is_err(), "and the error reaches whoever opens it");
    }

    #[test]
    fn the_panel_cache_forgets_the_oldest_use_and_keeps_the_newest_category() {
        let rows = |count: usize| {
            let item = demo_catalog().remove(0);
            vec![item; count]
        };
        let key = |id: &str| (ItemKind::Movie, id.to_string());
        let mut cache = PanelCache::default();
        cache.put(key("a"), rows(KEPT_PANEL_ROWS / 2));
        cache.put(key("b"), rows(KEPT_PANEL_ROWS / 2));
        assert!(cache.get(&key("a")).is_some(), "so b is now the oldest");
        cache.put(key("c"), rows(10));
        assert!(cache.rows.contains_key(&key("a")) && cache.rows.contains_key(&key("c")));
        assert!(!cache.rows.contains_key(&key("b")));
        cache.put(key("huge"), rows(KEPT_PANEL_ROWS + 1));
        assert_eq!(cache.order, VecDeque::from([key("huge")]));
        assert_eq!(cache.total, KEPT_PANEL_ROWS + 1);
    }

    #[test]
    fn a_whole_list_keeps_its_own_category_order_and_splits_by_kind() {
        let source = CatalogSource::open(&demo_playlist(), "test", "m3u8").unwrap();
        let live = source.categories(ItemKind::Live);
        let names: Vec<&str> = live.iter().map(|category| category.name.as_str()).collect();
        assert_eq!(names, vec!["News", "Sports"]);
        assert!(source.items(&live[0]).unwrap().iter().all(|item| item.group == "News" && item.kind == ItemKind::Live));
        let films = source.categories(ItemKind::Movie).into_iter().find(|category| category.name == "Films").unwrap();
        assert_eq!(source.items(&films).unwrap().len(), 1, "a series with the same group stays out");
    }

    #[test]
    fn a_series_in_a_whole_list_is_its_own_only_episode() {
        let source = CatalogSource::open(&demo_playlist(), "test", "m3u8").unwrap();
        let series = source.categories(ItemKind::Series);
        let item = source.items(&series[0]).unwrap().remove(0);
        let seasons = source.series(&item).unwrap().seasons;
        assert_eq!(seasons.len(), 1);
        assert_eq!(seasons[0].episodes[0].play_url, item.play_url);
    }
}
