//! Seasons and episodes for the open series page. Loaded when that series is opened.

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Condvar, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::Result;
use crate::playlist::{CatalogItem, ItemKind};
use crate::xtream::{Fact, XtreamAccount, XtreamClient, XtreamMovieInfo};

#[derive(Clone)]
pub struct EpisodeChoice {
    pub code: String,
    pub title: String,
    pub duration: String,
    pub image: Option<String>,
    pub play_url: String,
    /// The panel's plot for this episode, empty when it has none.
    pub plot: String,
}

#[derive(Clone)]
pub struct SeasonChoice {
    pub number: u32,
    pub episodes: Vec<EpisodeChoice>,
}

struct SeriesReady {
    item_id: String,
    plot: String,
    backdrop: Option<String>,
    tmdb_id: Option<u64>,
    facts: Vec<Fact>,
    genres: Vec<String>,
    seasons: Vec<SeasonChoice>,
    error: Option<String>,
}

/// A series' plot, backdrop, and episodes.
#[derive(Clone, Default)]
pub struct SeriesDetails {
    pub plot: String,
    pub backdrop: Option<String>,
    /// The series' id on TMDB, when the panel knows it.
    pub tmdb_id: Option<u64>,
    /// What else the panel says, for the information window (#79).
    pub facts: Vec<Fact>,
    pub genres: Vec<String>,
    pub seasons: Vec<SeasonChoice>,
}

#[derive(Default)]
pub struct SeriesGuide {
    pub item_id: Option<String>,
    pub loading: bool,
    pub plot: String,
    pub backdrop: Option<String>,
    pub tmdb_id: Option<u64>,
    pub facts: Vec<Fact>,
    pub genres: Vec<String>,
    pub error: Option<String>,
    pub seasons: Vec<SeasonChoice>,
    pub season: usize,
    pub episode: usize,
    rx: Option<Receiver<SeriesReady>>,
}

impl SeriesGuide {
    /// `tmdb_key` is the viewer's own, for the episodes' plots the panel leaves out (#87).
    pub fn ensure(&mut self, item: &CatalogItem, account: Option<XtreamAccount>, tmdb_key: &str) {
        if item.kind != ItemKind::Series || self.item_id.as_deref() == Some(item.id.as_str()) {
            return;
        }
        *self = Self {
            item_id: Some(item.id.clone()),
            ..Self::default()
        };
        let Some(series_id) = item.id.strip_prefix("series-").and_then(|id| id.parse().ok()) else {
            self.seasons = local_season(item);
            return;
        };
        let Some(account) = account else {
            self.seasons = local_season(item);
            return;
        };
        self.loading = true;
        let item_id = item.id.clone();
        let poster = item.poster.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let tmdb_key = tmdb_key.to_string();
        let language = crate::i18n::language();
        thread::spawn(move || {
            let fetched = fetch_series(&account, series_id, poster).map(|mut details| {
                add_episode_plots(&mut details, &tmdb_key, language);
                details
            });
            let ready = match fetched {
                Ok(details) => SeriesReady {
                    item_id,
                    plot: details.plot,
                    backdrop: details.backdrop,
                    tmdb_id: details.tmdb_id,
                    facts: details.facts,
                    genres: details.genres,
                    seasons: details.seasons,
                    error: None,
                },
                Err(_) => SeriesReady {
                    item_id,
                    plot: String::new(),
                    backdrop: None,
                    tmdb_id: None,
                    facts: Vec::new(),
                    genres: Vec::new(),
                    seasons: Vec::new(),
                    error: Some("Could not load episodes for this series.".into()),
                },
            };
            let _ = tx.send(ready);
        });
    }

    pub fn poll(&mut self) -> bool {
        let ready = match self.rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(ready)) => ready,
            Some(Err(TryRecvError::Disconnected)) => SeriesReady {
                item_id: self.item_id.clone().unwrap_or_default(),
                plot: String::new(),
                backdrop: None,
                tmdb_id: None,
                facts: Vec::new(),
                genres: Vec::new(),
                seasons: Vec::new(),
                error: Some("Could not load episodes for this series.".into()),
            },
            _ => return false,
        };
        self.rx = None;
        self.loading = false;
        if self.item_id.as_deref() != Some(ready.item_id.as_str()) {
            return false;
        }
        self.plot = ready.plot;
        self.backdrop = ready.backdrop;
        self.tmdb_id = ready.tmdb_id;
        self.facts = ready.facts;
        self.genres = ready.genres;
        self.seasons = ready.seasons;
        self.error = ready.error;
        self.season = 0;
        self.episode = 0;
        true
    }

    pub fn selected(&self) -> Option<&EpisodeChoice> {
        self.seasons.get(self.season)?.episodes.get(self.episode)
    }

    /// The episode after the selected one, into the next season, without moving to it.
    pub fn next(&self) -> Option<&EpisodeChoice> {
        let season = self.seasons.get(self.season)?;
        if let Some(next) = season.episodes.get(self.episode + 1) {
            return Some(next);
        }
        self.seasons.get(self.season + 1)?.episodes.first()
    }

    /// Move to the previous or next episode, including the neighbouring season.
    pub fn step(&mut self, delta: isize) -> Option<EpisodeChoice> {
        if self.seasons.is_empty() || delta == 0 {
            return None;
        }
        let current = self.seasons.get(self.season)?.episodes.len();
        if current == 0 {
            return None;
        }
        let target = self.episode as isize + delta;
        if target >= 0 && (target as usize) < current {
            self.episode = target as usize;
            return self.selected().cloned();
        }
        if delta > 0 && self.season + 1 < self.seasons.len() {
            self.season += 1;
            self.episode = 0;
            return self.selected().cloned();
        }
        if delta < 0 && self.season > 0 {
            self.season -= 1;
            let len = self.seasons[self.season].episodes.len();
            if len == 0 {
                return None;
            }
            self.episode = len - 1;
            return self.selected().cloned();
        }
        None
    }

    pub fn select_season(&mut self, index: usize) {
        if index == self.season || index >= self.seasons.len() {
            return;
        }
        self.season = index;
        self.episode = 0;
    }
}

/// Series details kept in memory, so opening one again asks the panel nothing. A slow link
/// took over 30 seconds for a long series. Few, since a long series runs to hundreds of episodes.
const KEPT_SERIES: usize = 30;
/// A series gains episodes, and a TV stays open for days.
const SERIES_FRESH_FOR: Duration = Duration::from_secs(30 * 60);

type SeriesKey = (String, String, u64);

#[derive(Default)]
struct SeriesCache {
    /// Oldest first.
    kept: VecDeque<(SeriesKey, Instant, SeriesDetails)>,
    /// Being fetched now. Opening a series that is being fetched ahead waits for that answer.
    fetching: HashSet<SeriesKey>,
}

static SERIES_CACHE: LazyLock<(Mutex<SeriesCache>, Condvar)> = LazyLock::new(Default::default);

/// The plot and seasons of one series on a panel. Blocks on the network, unless the series was
/// fetched lately or is being fetched already.
pub fn fetch_series(account: &XtreamAccount, series_id: u64, poster: Option<String>) -> Result<SeriesDetails> {
    let key = (account.base_url.clone(), account.username.clone(), series_id);
    let (lock, answered) = &*SERIES_CACHE;
    let mut cache = lock.lock().expect("series cache");
    loop {
        cache.kept.retain(|(_, when, _)| when.elapsed() < SERIES_FRESH_FOR);
        if let Some((_, _, details)) = cache.kept.iter().find(|(kept, _, _)| *kept == key) {
            return Ok(details.clone());
        }
        if !cache.fetching.contains(&key) {
            break;
        }
        cache = answered.wait(cache).expect("series cache");
    }
    cache.fetching.insert(key.clone());
    drop(cache);
    let fetched = fetch_series_now(account, series_id, poster);
    let mut cache = lock.lock().expect("series cache");
    cache.fetching.remove(&key);
    if let Ok(details) = &fetched {
        cache.kept.push_back((key, Instant::now(), details.clone()));
        while cache.kept.len() > KEPT_SERIES {
            cache.kept.pop_front();
        }
    }
    answered.notify_all();
    fetched
}

fn fetch_series_now(account: &XtreamAccount, series_id: u64, poster: Option<String>) -> Result<SeriesDetails> {
    let info = XtreamClient::new(account.clone())?.series_info(series_id)?;
    let seasons = info
        .seasons
        .into_iter()
        .map(|season| SeasonChoice {
            number: season.number,
            episodes: season
                .episodes
                .into_iter()
                .map(|episode| EpisodeChoice {
                    code: format!("S{:02}E{:02}", season.number, episode.number),
                    title: episode.title,
                    duration: episode.duration,
                    image: episode.image.or_else(|| poster.clone()),
                    play_url: account.series_url(episode.id, &episode.extension),
                    plot: episode.plot,
                })
                .collect(),
        })
        .collect();
    Ok(SeriesDetails { plot: info.plot, backdrop: info.backdrop, tmdb_id: info.tmdb_id, facts: info.facts, genres: info.genres, seasons })
}

/// The first episode not watched to the end, as (season, episode) positions, so a series page
/// starts where the viewer is. With every episode watched, the first of all. `codes` lists each
/// season's episode codes in order.
pub fn first_unfinished(codes: &[Vec<&str>], finished: impl Fn(&str) -> bool) -> (usize, usize) {
    for (season, episodes) in codes.iter().enumerate() {
        if let Some(episode) = episodes.iter().position(|code| !finished(code)) {
            return (season, episode);
        }
    }
    (0, 0)
}

/// A movie's plot and backdrop from its panel. Blocks on the network.
pub fn fetch_movie_info(account: &XtreamAccount, vod_id: u64) -> Result<XtreamMovieInfo> {
    XtreamClient::new(account.clone())?.vod_info(vod_id)
}

/// Fetches a movie's plot and backdrop from its panel while its details page is open.
#[derive(Default)]
pub struct MovieGuide {
    pub item_id: Option<String>,
    pub info: XtreamMovieInfo,
    pub loading: bool,
    rx: Option<Receiver<(String, XtreamMovieInfo)>>,
}

impl MovieGuide {
    pub fn ensure(&mut self, item: &CatalogItem, account: Option<XtreamAccount>) {
        if item.kind != ItemKind::Movie || self.item_id.as_deref() == Some(item.id.as_str()) {
            return;
        }
        *self = Self { item_id: Some(item.id.clone()), ..Self::default() };
        let (Some(vod_id), Some(account)) = (item.id.strip_prefix("vod-").and_then(|id| id.parse().ok()), account) else {
            return;
        };
        self.loading = true;
        let item_id = item.id.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            // A panel without the details still shows the page, only plainer.
            let _ = tx.send((item_id, fetch_movie_info(&account, vod_id).unwrap_or_default()));
        });
    }

    /// True when the details arrived.
    pub fn poll(&mut self) -> bool {
        let Some(Ok((item_id, info))) = self.rx.as_ref().map(|rx| rx.try_recv()) else {
            return false;
        };
        self.rx = None;
        self.loading = false;
        if self.item_id.as_deref() != Some(item_id.as_str()) {
            return false;
        }
        self.info = info;
        true
    }
}

/// A playlist without episode data treats the entry itself as the only episode.
pub fn local_season(item: &CatalogItem) -> Vec<SeasonChoice> {
    if item.play_url.is_empty() {
        return Vec::new();
    }
    vec![SeasonChoice {
        number: 1,
        episodes: vec![EpisodeChoice {
            code: "S01E01".into(),
            title: item.title.clone(),
            duration: String::new(),
            image: item.poster.clone(),
            play_url: item.play_url.clone(),
            plot: String::new(),
        }],
    }]
}

/// "Series - S01E02 Name", for a player's title. Panels often name an episode with its series
/// and code already, and then that name is used as it is.
pub fn episode_label(series: &str, code: &str, name: &str) -> String {
    let name = name.trim();
    let lower = name.to_lowercase();
    if name.is_empty() || name == code {
        format!("{series} - {code}")
    } else if !series.is_empty() && lower.starts_with(&series.to_lowercase()) {
        name.to_string()
    } else if lower.contains(&code.to_lowercase()) {
        format!("{series} - {name}")
    } else {
        format!("{series} - {code} {name}")
    }
}

/// TMDB's address, for episode plots.
const TMDB_BASE: &str = "https://api.themoviedb.org/3";
/// How long a season's plots are kept in memory, and a failed lookup before it is tried again.
const PLOTS_FRESH_FOR: Duration = Duration::from_secs(6 * 3600);
const PLOTS_RETRY_AFTER: Duration = Duration::from_secs(10 * 60);
const KEPT_SEASON_PLOTS: usize = 200;

/// Seasons' episode plots from TMDB, by (series, season, language): each episode number's plot,
/// and until when it holds.
type SeasonPlots = std::collections::HashMap<u32, String>;
type KeptPlots = std::collections::HashMap<(u64, u32, &'static str), (Instant, SeasonPlots)>;
static SEASON_PLOTS: LazyLock<Mutex<KeptPlots>> = LazyLock::new(Default::default);

/// Fills in the plots the panel left out from TMDB (#87). Panels' episode lists nearly always
/// carry no plot, only the series' TMDB id, so with the viewer's own TMDB key each season the panel
/// has is asked for once, in the viewer's language, then in English for any plot still missing.
/// Blocks on the network, a season at a time in parallel; does nothing without a key or an id.
pub fn add_episode_plots(details: &mut SeriesDetails, api_key: &str, language: crate::i18n::Language) {
    add_episode_plots_from(details, api_key, language, TMDB_BASE);
}

fn add_episode_plots_from(details: &mut SeriesDetails, api_key: &str, language: crate::i18n::Language, base: &str) {
    let key = api_key.trim();
    let Some(series) = details.tmdb_id.filter(|_| !key.is_empty()) else {
        return;
    };
    let mut tags = vec![tmdb_language(language)];
    if language != crate::i18n::Language::English {
        tags.push(tmdb_language(crate::i18n::Language::English));
    }
    let Ok(http) = reqwest::blocking::Client::builder()
        .user_agent("OpenIPTV-Player/0.1")
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(10))
        .build()
    else {
        return;
    };
    for tag in tags {
        let wanted: Vec<u32> = details
            .seasons
            .iter()
            .filter(|season| season.episodes.iter().any(|episode| episode.plot.trim().is_empty()))
            .map(|season| season.number)
            .take(40)
            .collect();
        if wanted.is_empty() {
            return;
        }
        let found: Vec<(u32, SeasonPlots)> = thread::scope(|scope| {
            let asks: Vec<_> = wanted.iter().map(|&season| (season, {
                let http = &http;
                scope.spawn(move || season_plots(http, base, key, series, season, tag))
            })).collect();
            asks.into_iter().map(|(season, ask)| (season, ask.join().unwrap_or_default())).collect()
        });
        for (number, plots) in found {
            let Some(season) = details.seasons.iter_mut().find(|season| season.number == number) else {
                continue;
            };
            for episode in season.episodes.iter_mut().filter(|episode| episode.plot.trim().is_empty()) {
                if let Some(plot) = episode_number(&episode.code).and_then(|number| plots.get(&number)) {
                    episode.plot = plot.clone();
                }
            }
        }
    }
}

fn tmdb_language(language: crate::i18n::Language) -> &'static str {
    match language {
        crate::i18n::Language::English => "en-US",
        crate::i18n::Language::French => "fr-FR",
        crate::i18n::Language::Spanish => "es-ES",
    }
}

/// The episode number in a code such as "S01E02".
fn episode_number(code: &str) -> Option<u32> {
    code.rsplit_once(['E', 'e']).and_then(|(_, number)| number.parse().ok())
}

/// One season's plots, from memory or TMDB. Empty when TMDB has none or could not be reached.
fn season_plots(http: &reqwest::blocking::Client, base: &str, key: &str, series: u64, season: u32, tag: &'static str) -> SeasonPlots {
    let slot = (series, season, tag);
    if let Some((until, plots)) = SEASON_PLOTS.lock().expect("season plots").get(&slot) {
        if *until > Instant::now() {
            return plots.clone();
        }
    }
    #[derive(serde::Deserialize)]
    struct Season {
        #[serde(default)]
        episodes: Vec<Episode>,
    }
    #[derive(serde::Deserialize)]
    struct Episode {
        #[serde(default)]
        episode_number: u32,
        #[serde(default)]
        overview: Option<String>,
    }
    let request = crate::tmdb::authorize(http.get(format!("{base}/tv/{series}/season/{season}")), key).query(&[("language", tag)]);
    let answer = request.send().ok().filter(|reply| reply.status().is_success()).and_then(|reply| reply.json::<Season>().ok());
    let (lasts, plots) = match answer {
        Some(found) => (
            PLOTS_FRESH_FOR,
            found
                .episodes
                .into_iter()
                .filter_map(|episode| Some((episode.episode_number, episode.overview?.trim().to_string())))
                .filter(|(_, plot)| !plot.is_empty())
                .collect(),
        ),
        None => (PLOTS_RETRY_AFTER, SeasonPlots::new()),
    };
    let mut kept = SEASON_PLOTS.lock().expect("season plots");
    if kept.len() >= KEPT_SEASON_PLOTS {
        let now = Instant::now();
        kept.retain(|_, (until, _)| *until > now);
        if kept.len() >= KEPT_SEASON_PLOTS {
            kept.clear();
        }
    }
    kept.insert(slot, (Instant::now() + lasts, plots.clone()));
    plots
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Answers `answers` requests, then stops listening, so another request fails.
    fn panel(answers: usize) -> (XtreamAccount, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming().take(answers) {
                let mut stream = stream.unwrap();
                let mut buffer = [0; 2048];
                let _ = stream.read(&mut buffer).unwrap();
                let body = r#"{"info":{"plot":"A plot"},"episodes":{"1":[{"id":"7","episode_num":1,"title":"One","container_extension":"mkv"}]}}"#;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        (XtreamAccount::new(format!("http://{address}"), "user", "pass").unwrap(), server)
    }

    /// Answers like TMDB for series 99: season 1 has two plots in English and one in French.
    fn fake_tmdb_seasons() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/3", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut head = [0u8; 4096];
                let read = stream.read(&mut head).unwrap_or(0);
                let line = String::from_utf8_lossy(&head[..read]).lines().next().unwrap_or_default().to_string();
                let body = if !line.contains("/tv/99/season/1") {
                    r#"{"status_code":34}"#
                } else if line.contains("fr-FR") {
                    r#"{"episodes":[{"episode_number":1,"overview":"Le début."},{"episode_number":2,"overview":""}]}"#
                } else {
                    r#"{"episodes":[{"episode_number":1,"overview":"The start."},{"episode_number":2,"overview":"The middle."}]}"#
                };
                let status = if body.contains("status_code") { "404 Not Found" } else { "200 OK" };
                let reply = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        base
    }

    fn episode(code: &str, plot: &str) -> EpisodeChoice {
        EpisodeChoice { code: code.into(), title: code.into(), duration: String::new(), image: None, play_url: String::new(), plot: plot.into() }
    }

    #[test]
    fn episode_plots_come_from_tmdb_in_the_language_then_english() {
        let base = fake_tmdb_seasons();
        let mut details = SeriesDetails {
            tmdb_id: Some(99),
            seasons: vec![
                SeasonChoice { number: 1, episodes: vec![episode("S01E01", ""), episode("S01E02", ""), episode("S01E03", "The panel's own.")] },
                SeasonChoice { number: 2, episodes: vec![episode("S02E01", "")] },
            ],
            ..Default::default()
        };
        add_episode_plots_from(&mut details, "key", crate::i18n::Language::French, &base);
        let plots: Vec<&str> = details.seasons.iter().flat_map(|season| season.episodes.iter().map(|episode| episode.plot.as_str())).collect();
        assert_eq!(plots, ["Le début.", "The middle.", "The panel's own.", ""]);
    }

    #[test]
    fn episode_plots_need_a_key_and_an_id() {
        let mut details = SeriesDetails { tmdb_id: None, seasons: vec![SeasonChoice { number: 1, episodes: vec![episode("S01E01", "")] }], ..Default::default() };
        add_episode_plots_from(&mut details, "key", crate::i18n::Language::English, "http://127.0.0.1:9");
        details.tmdb_id = Some(98);
        add_episode_plots_from(&mut details, " ", crate::i18n::Language::English, "http://127.0.0.1:9");
        assert_eq!(details.seasons[0].episodes[0].plot, "");
        assert_eq!(episode_number("S01E12"), Some(12));
    }

    #[test]
    fn a_series_is_asked_for_once_and_then_kept() {
        let (account, server) = panel(1);
        let details = fetch_series(&account, 4242, None).unwrap();
        server.join().unwrap();
        assert_eq!(details.plot, "A plot");
        assert!(details.seasons[0].episodes[0].play_url.ends_with("/series/user/pass/7.mkv"));
        // Nothing listens now, so this comes from memory or fails.
        assert_eq!(fetch_series(&account, 4242, None).unwrap().plot, "A plot");
    }

    #[test]
    fn a_series_starts_on_the_first_episode_not_finished() {
        let codes = vec![vec!["S01E01", "S01E02"], vec!["S02E01", "S02E02"]];
        assert_eq!(first_unfinished(&codes, |code| code == "S01E01"), (0, 1));
        assert_eq!(first_unfinished(&codes, |code| code.starts_with("S01")), (1, 0));
        assert_eq!(first_unfinished(&codes, |_| true), (0, 0), "all watched starts again at the first");
        assert_eq!(first_unfinished(&[], |_| false), (0, 0));
    }

    #[test]
    fn two_openings_of_one_series_share_one_request() {
        let (account, server) = panel(1);
        let early = {
            let account = account.clone();
            std::thread::spawn(move || fetch_series(&account, 4343, None).map(|details| details.plot))
        };
        let late = fetch_series(&account, 4343, None).map(|details| details.plot);
        assert_eq!(early.join().unwrap().unwrap(), "A plot");
        assert_eq!(late.unwrap(), "A plot");
        server.join().unwrap();
    }

    #[test]
    fn an_episode_label_names_the_series_once() {
        use super::episode_label;
        assert_eq!(episode_label("Show", "S01E02", ""), "Show - S01E02");
        assert_eq!(episode_label("Show", "S01E02", "S01E02"), "Show - S01E02");
        assert_eq!(episode_label("Show", "S01E02", "The Pilot"), "Show - S01E02 The Pilot");
        assert_eq!(episode_label("Show", "S01E02", "show - S01E02 - The Pilot"), "show - S01E02 - The Pilot");
        assert_eq!(episode_label("Show", "S01E02", "S01E02 - The Pilot"), "Show - S01E02 - The Pilot");
    }
}
