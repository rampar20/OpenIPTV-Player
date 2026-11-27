//! The programme guide for the active playlist. Nothing is shown unless the
//! playlist has one: the viewer's EPG URL, the URL the M3U declares, or the
//! Xtream panel's own listings.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::epg::{fetch_xmltv, guide_window, EpgData, Programme};
use crate::playlist::{CatalogItem, PlaylistKind, SavedPlaylist};
use crate::xtream::{XtreamAccount, XtreamClient};

/// How long a downloaded guide stays current.
const XMLTV_LIFETIME: Duration = Duration::from_secs(6 * 3600);
const CHANNEL_LIFETIME: Duration = Duration::from_secs(30 * 60);
/// A channel whose guide came back empty, as when the panel failed to answer, is asked again sooner.
const EMPTY_LIFETIME: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
pub enum GuideSource {
    #[default]
    None,
    Xmltv(Vec<String>),
    Xtream(XtreamAccount),
}

/// The viewer's URL wins, then what the playlist declares, then the Xtream panel.
pub fn source_for(playlist: &SavedPlaylist, declared: Option<&str>) -> GuideSource {
    let urls = |text: &str| -> Vec<String> {
        text.split(',')
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(str::to_string)
            .collect()
    };
    let chosen = urls(&playlist.epg_url);
    if !chosen.is_empty() {
        return GuideSource::Xmltv(chosen);
    }
    let declared = urls(declared.unwrap_or(""));
    if !declared.is_empty() {
        return GuideSource::Xmltv(declared);
    }
    match &playlist.kind {
        PlaylistKind::Xtream(account) => GuideSource::Xtream(account.clone()),
        _ => GuideSource::None,
    }
}

enum Answer {
    Xmltv(Option<EpgData>),
    Channel(String, Vec<Programme>),
}

pub struct Guide {
    source: GuideSource,
    user_agent: String,
    /// Answers from a source that was since replaced are ignored.
    generation: u64,
    tx: Sender<(u64, Answer)>,
    rx: Receiver<(u64, Answer)>,
    xmltv: Option<EpgData>,
    xmltv_at: Option<Instant>,
    xmltv_loading: bool,
    channels: HashMap<String, (Vec<Programme>, Instant)>,
    channels_loading: HashSet<String>,
    panel: PanelGuide,
}

impl Default for Guide {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            source: GuideSource::None,
            user_agent: String::new(),
            generation: 0,
            tx,
            rx,
            xmltv: None,
            xmltv_at: None,
            xmltv_loading: false,
            channels: HashMap::new(),
            channels_loading: HashSet::new(),
            panel: PanelGuide::default(),
        }
    }
}

impl Guide {
    pub fn set_source(&mut self, source: GuideSource, user_agent: &str) {
        self.source = source;
        self.user_agent = user_agent.to_string();
        self.generation = self.generation.wrapping_add(1);
        self.xmltv = None;
        self.xmltv_at = None;
        self.xmltv_loading = false;
        self.channels.clear();
        self.channels_loading.clear();
        self.panel = PanelGuide::default();
        self.load_xmltv();
    }

    fn load_xmltv(&mut self) {
        let GuideSource::Xmltv(urls) = &self.source else {
            return;
        };
        self.xmltv_loading = true;
        let urls = urls.clone();
        let user_agent = self.user_agent.clone();
        let tx = self.tx.clone();
        let generation = self.generation;
        thread::spawn(move || {
            let window = guide_window(now());
            let mut merged = None;
            for url in urls {
                if let Ok(data) = fetch_xmltv(&url, &user_agent, window) {
                    merged.get_or_insert_with(EpgData::default).merge(data);
                }
            }
            let _ = tx.send((generation, Answer::Xmltv(merged)));
        });
    }

    /// True when a new answer arrived.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((generation, answer)) = self.rx.try_recv() {
            if generation != self.generation {
                continue;
            }
            changed = true;
            match answer {
                Answer::Xmltv(data) => {
                    self.xmltv_loading = false;
                    self.xmltv_at = Some(Instant::now());
                    // A failed refresh keeps the guide already on screen.
                    if data.is_some() {
                        self.xmltv = data;
                    }
                }
                Answer::Channel(id, programmes) => {
                    self.channels_loading.remove(&id);
                    self.channels.insert(id, (programmes, Instant::now()));
                }
            }
        }
        if !self.xmltv_loading && self.xmltv_at.is_some_and(|at| at.elapsed() > XMLTV_LIFETIME) {
            self.load_xmltv();
        }
        changed
    }

    pub fn available(&self) -> bool {
        !matches!(self.source, GuideSource::None)
    }

    pub fn loading(&self) -> bool {
        self.xmltv_loading || !self.channels_loading.is_empty()
    }

    /// Everything known for this channel, oldest first. An Xtream listing is fetched on first request.
    pub fn programmes(&mut self, item: &CatalogItem) -> Vec<Programme> {
        match self.source.clone() {
            GuideSource::None => Vec::new(),
            GuideSource::Xmltv(_) => self
                .xmltv
                .as_ref()
                .map(|data| data.programmes(item.epg_id.as_deref(), &item.title).to_vec())
                .unwrap_or_default(),
            GuideSource::Xtream(account) => {
                let cached = self.channels.get(&item.id);
                let fresh = |(rows, at): &(Vec<Programme>, Instant)| {
                    at.elapsed() < if rows.is_empty() { EMPTY_LIFETIME } else { CHANNEL_LIFETIME }
                };
                if !cached.is_some_and(fresh) {
                    self.fetch_channel(item, account);
                }
                self.channels.get(&item.id).map(|(rows, _)| rows.clone()).unwrap_or_default()
            }
        }
    }

    fn fetch_channel(&mut self, item: &CatalogItem, account: XtreamAccount) {
        if !item.id.starts_with("live-") || !self.channels_loading.insert(item.id.clone()) {
            return;
        }
        let item = item.clone();
        let tx = self.tx.clone();
        let generation = self.generation;
        let panel = self.panel.clone();
        let user_agent = self.user_agent.clone();
        thread::spawn(move || {
            let rows = XtreamClient::new(account).map(|client| panel.programmes(&client, &item, &user_agent)).unwrap_or_default();
            let _ = tx.send((generation, Answer::Channel(item.id.clone(), rows)));
        });
    }
}

/// How long the panel's whole guide stays current once downloaded, and how soon a failed
/// download is tried again.
const PANEL_GUIDE_LIFETIME: Duration = Duration::from_secs(6 * 3600);
const PANEL_GUIDE_RETRY: Duration = Duration::from_secs(10 * 60);

/// A panel's whole XMLTV guide (`xmltv.php`), for when a channel's own listing
/// (`get_simple_data_table`) has nothing on now or later. Both of the user's panels kept their
/// XMLTV guide current while those listings stopped or came back empty, and one listed TSN 1's
/// programmes there as `ca.tsn1` while its channels said `TSN1.ca`, so the match is looser than
/// an XMLTV guide's own (`PanelGuideCopy::programmes`). Downloaded only when a channel needs it,
/// kept for six hours, and shared by every copy, so channels asking at once wait for one download.
#[derive(Clone, Default)]
pub struct PanelGuide {
    cache: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<PanelGuideCopy>>>>,
}

struct PanelGuideCopy {
    /// The panel and account it came from.
    key: String,
    data: EpgData,
    /// Other spellings of each channel's id: its parts in sorted order, and its letters and
    /// digits alone, which a guide naming channels by name has in common with their titles.
    aliases: HashMap<String, String>,
    at: Instant,
}

/// "TSN1.ca" and "ca.tsn1" alike.
fn sorted_parts(id: &str) -> String {
    let mut parts: Vec<String> = id.split('.').map(|part| part.trim().to_ascii_lowercase()).filter(|part| !part.is_empty()).collect();
    parts.sort();
    format!("parts:{}", parts.join("."))
}

/// "ca.Sportsnet (East) HD" and "[CA] SPORTSNET EAST HD" alike.
fn letters(text: &str) -> String {
    format!("letters:{}", text.chars().filter(|ch| ch.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>())
}

impl PanelGuideCopy {
    fn new(key: String, data: EpgData) -> Self {
        let mut aliases = HashMap::new();
        for id in data.channel_ids() {
            aliases.entry(sorted_parts(id)).or_insert_with(|| id.clone());
            aliases.entry(letters(id)).or_insert_with(|| id.clone());
        }
        Self { key, data, aliases, at: Instant::now() }
    }

    fn programmes(&self, item: &CatalogItem) -> &[Programme] {
        let found = self.data.programmes(item.epg_id.as_deref(), &item.title);
        if !found.is_empty() {
            return found;
        }
        let id = item.epg_id.as_deref().map(str::trim).filter(|id| !id.is_empty());
        let keys = id.into_iter().flat_map(|id| [sorted_parts(id), letters(id)]).chain([letters(&item.title)]);
        for key in keys {
            if let Some(channel) = self.aliases.get(&key) {
                return self.data.programmes_of(channel);
            }
        }
        &[]
    }
}

impl PanelGuide {
    /// This channel's programmes: the panel's own listing, or the panel's XMLTV guide when that
    /// listing has nothing on now or later. Blocks on the network.
    pub fn programmes(&self, client: &XtreamClient, item: &CatalogItem, user_agent: &str) -> Vec<Programme> {
        let Some(stream_id) = item.id.strip_prefix("live-").and_then(|id| id.parse::<u64>().ok()) else {
            return Vec::new();
        };
        let rows = client.channel_epg(stream_id).unwrap_or_default();
        let now = now();
        if rows.iter().any(|row| row.stop > now) {
            return rows;
        }
        let whole = self.whole(client.account(), user_agent);
        let fallback = whole.programmes(item);
        if fallback.iter().any(|row| row.stop > now) {
            fallback.to_vec()
        } else {
            rows
        }
    }

    fn whole(&self, account: &XtreamAccount, user_agent: &str) -> std::sync::Arc<PanelGuideCopy> {
        let key = format!("{}|{}", account.base_url, account.username);
        // Held while downloading, so channels asking meanwhile wait for this copy.
        let mut cache = self.cache.lock().expect("panel guide");
        if let Some(copy) = cache.as_ref().filter(|copy| copy.key == key) {
            let lasts = if copy.data.is_empty() { PANEL_GUIDE_RETRY } else { PANEL_GUIDE_LIFETIME };
            if copy.at.elapsed() < lasts {
                return copy.clone();
            }
        }
        // Only what the live guide shows: the whole window would hold two weeks of every
        // channel, too much for a small TV box.
        let now = now();
        let window = (now - 86_400, now + 2 * 86_400);
        let data = account.xmltv_url().ok().and_then(|url| fetch_xmltv(url.as_str(), user_agent, window).ok()).unwrap_or_default();
        let copy = std::sync::Arc::new(PanelGuideCopy::new(key, data));
        *cache = Some(copy.clone());
        copy
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// What is on now and next.
pub fn upcoming(programmes: &[Programme], now: i64, limit: usize) -> Vec<Programme> {
    programmes.iter().filter(|row| row.stop > now).take(limit).cloned().collect()
}

/// Finished programmes the archive still holds, newest first. A channel with an
/// archive but no guide gets plain hourly slots for the last day, so it can still be played.
pub fn archive_rows(programmes: &[Programme], days: u32, now: i64) -> Vec<Programme> {
    let oldest = now - i64::from(days) * 86_400;
    let mut rows: Vec<Programme> = programmes
        .iter()
        .filter(|row| row.stop <= now && row.start >= oldest)
        .cloned()
        .collect();
    rows.reverse();
    if !rows.is_empty() {
        return rows;
    }
    let this_hour = now - now.rem_euclid(3600);
    (1..=24)
        .map(|back| this_hour - back * 3600)
        .filter(|start| *start >= oldest)
        .map(|start| Programme {
            start,
            stop: start + 3600,
            title: "Recording".into(),
            description: String::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(stream_id: u64, epg_id: &str, title: &str) -> CatalogItem {
        CatalogItem {
            id: format!("live-{stream_id}"),
            title: title.into(),
            group: "Sports".into(),
            kind: crate::playlist::ItemKind::Live,
            poster: None,
            backdrop: None,
            play_url: String::new(),
            user_agent: None,
            referrer: None,
            catchup: false,
            catchup_info: None,
            epg_id: Some(epg_id.into()),
            added: 0,
            rating: 0,
            genres: Vec::new(),
            tmdb: None,
        }
    }

    #[test]
    fn a_panel_whose_listings_stopped_falls_back_to_its_xmltv_guide() {
        use std::io::{BufRead, BufReader, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let now = now();
        let stamp = |at: i64| chrono::DateTime::from_timestamp(at, 0).unwrap().format("%Y%m%d%H%M%S +0000").to_string();
        let show = |channel: &str, title: &str| {
            format!(r#"<programme start="{}" stop="{}" channel="{channel}"><title>{title}</title></programme>"#, stamp(now - 600), stamp(now + 3000))
        };
        // As one of the user's panels: programmes under ids no channel list uses.
        let xmltv = format!(
            "<tv>{}{}{}</tv>",
            show("stale.uk", "On now from XMLTV"),
            show("ca.tsn1", "SportsCentre"),
            show("ca.Sportsnet (East) HD", "Hockey")
        );
        let xmltv_asked = std::sync::Arc::new(AtomicUsize::new(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let counter = xmltv_asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                let body = if path.starts_with("/xmltv.php") {
                    counter.fetch_add(1, Ordering::SeqCst);
                    xmltv.clone()
                } else if path.contains("stream_id=2&") && path.contains("get_simple_data_table") {
                    // A channel whose own listing is current.
                    format!(r#"{{"epg_listings":[{{"title":"Q3VycmVudA==","start_timestamp":{},"stop_timestamp":{}}}]}}"#, now - 60, now + 60)
                } else if path.contains("get_simple_data_table") {
                    // Ended two days ago, as the user's panels did.
                    format!(r#"{{"epg_listings":[{{"title":"T2xk","start_timestamp":{},"stop_timestamp":{}}}]}}"#, now - 3 * 86_400, now - 2 * 86_400)
                } else {
                    r#"{"epg_listings":[]}"#.to_string()
                };
                let mut stream = stream;
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let client = XtreamClient::new(XtreamAccount::new(format!("http://{address}"), "u", "p").unwrap()).unwrap();
        let guide = PanelGuide::default();
        let titles = |rows: Vec<Programme>| rows.into_iter().map(|row| row.title).collect::<Vec<_>>();

        assert_eq!(titles(guide.programmes(&client, &live(1, "stale.uk", "Stale"), "test")), ["On now from XMLTV"]);
        // The same id with its parts the other way round, and a guide id that is a channel name.
        assert_eq!(titles(guide.programmes(&client, &live(3, "TSN1.ca", "[CA] TSN 1 HD"), "test")), ["SportsCentre"]);
        assert_eq!(titles(guide.programmes(&client, &live(5, "SportsnetEast.ca", "CA: Sportsnet (East) HD"), "test")), ["Hockey"]);
        // All of that from one download.
        assert_eq!(xmltv_asked.load(Ordering::SeqCst), 1);
        // A current listing is used as it is.
        assert_eq!(titles(guide.programmes(&client, &live(2, "fresh.uk", "Fresh"), "test")), ["Current"]);
        // Nothing current in either: the panel's own listing, past programmes and all.
        assert_eq!(titles(guide.programmes(&client, &live(4, "nowhere.uk", "Nowhere"), "test")), ["Old"]);
        assert_eq!(xmltv_asked.load(Ordering::SeqCst), 1);
    }

    fn row(start: i64, stop: i64) -> Programme {
        Programme {
            start,
            stop,
            title: format!("{start}"),
            description: String::new(),
        }
    }

    fn playlist(kind: PlaylistKind, epg_url: &str) -> SavedPlaylist {
        SavedPlaylist {
            id: "p".into(),
            name: "P".into(),
            kind,
            expires: None,
            epg_url: epg_url.into(),
        }
    }

    #[test]
    fn the_viewers_url_beats_the_playlist_and_the_panel() {
        let account = XtreamAccount::new("http://p.invalid", "a", "b").unwrap();
        let xtream = PlaylistKind::Xtream(account);
        let m3u = PlaylistKind::M3uUrl("http://m.invalid".into());
        let urls = |source: GuideSource| match source {
            GuideSource::Xmltv(urls) => urls,
            _ => Vec::new(),
        };
        assert_eq!(urls(source_for(&playlist(xtream.clone(), "http://mine"), Some("http://x"))), ["http://mine"]);
        assert_eq!(urls(source_for(&playlist(m3u.clone(), ""), Some("http://x, http://y"))), ["http://x", "http://y"]);
        assert!(matches!(source_for(&playlist(xtream, " "), None), GuideSource::Xtream(_)));
        assert!(matches!(source_for(&playlist(m3u, ""), None), GuideSource::None));
        assert!(matches!(source_for(&playlist(PlaylistKind::M3uText, ""), None), GuideSource::None));
    }

    #[test]
    fn upcoming_starts_with_the_current_programme() {
        let rows = [row(0, 10), row(10, 20), row(20, 30), row(30, 40)];
        let shown = upcoming(&rows, 15, 2);
        assert_eq!(shown, [row(10, 20), row(20, 30)]);
    }

    #[test]
    fn archive_is_newest_first_and_stays_in_range() {
        let now = 100 * 86_400;
        let rows = [
            row(now - 3 * 86_400, now - 3 * 86_400 + 60),
            row(now - 7200, now - 3600),
            row(now - 3600, now - 60),
            row(now - 60, now + 60),
        ];
        let shown = archive_rows(&rows, 2, now);
        assert_eq!(shown, [row(now - 3600, now - 60), row(now - 7200, now - 3600)]);
    }

    #[test]
    fn a_channel_without_a_guide_gets_hourly_slots() {
        let now = 100 * 86_400 + 1800;
        let slots = archive_rows(&[], 7, now);
        assert_eq!(slots.len(), 24);
        assert_eq!(slots[0].stop, now - 1800);
        assert!(slots.iter().all(|slot| slot.stop <= now && slot.stop - slot.start == 3600));
    }
}
