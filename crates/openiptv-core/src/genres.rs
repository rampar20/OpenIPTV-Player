//! Genres for Movies' and Series' Genre choice (#78).
//!
//! Panels list a series' genres with it, as "Comedy / Drama", but rarely a movie's, so a movie's
//! come from TMDB when the viewer has a key: `MovieGenres` looks up the titles of the category on
//! screen in the background, a few at a time, and keeps the answers on disk.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::playlist::{CatalogItem, ItemKind};
use crate::tmdb::{authorize, prepare_title};

/// A panel's genre line as separate genres: "Comedy / Drama" or "Comedy, Drama". The same genre
/// written twice counts once.
pub fn split_genres(line: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    if line.trim().eq_ignore_ascii_case("n/a") {
        return Vec::new();
    }
    line.split(['/', ',', '|', ';'])
        .map(|genre| genre.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|genre| !genre.is_empty() && !genre.eq_ignore_ascii_case("n/a") && !genre.eq_ignore_ascii_case("none"))
        .filter(|genre| seen.insert(genre.to_lowercase()))
        .collect()
}

/// Every genre among these titles' genres, A to Z, each once.
pub fn genre_names<'a>(lists: impl IntoIterator<Item = &'a [String]>) -> Vec<String> {
    let mut names: HashMap<String, String> = HashMap::new();
    for list in lists {
        for genre in list {
            names.entry(genre.to_lowercase()).or_insert_with(|| genre.clone());
        }
    }
    let mut names: Vec<String> = names.into_values().collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// True when `genres` holds `wanted`, whatever its case.
pub fn has_genre(genres: &[String], wanted: &str) -> bool {
    genres.iter().any(|genre| genre.eq_ignore_ascii_case(wanted))
}

const API_BASE: &str = "https://api.themoviedb.org/3";
/// Lookups at once. TMDB allows about 50 requests a second; this stays well under.
const WORKERS: usize = 6;
/// Answers kept on disk, the most recently used first.
const MAX_KEPT: usize = 60_000;
/// A lookup that failed is not tried again for this long.
const RETRY_AFTER: Duration = Duration::from_secs(600);

#[derive(Clone, Serialize, Deserialize)]
struct Known {
    genres: Vec<String>,
    /// Milliseconds since 1970 when last wanted.
    used: u64,
}

struct Lookup {
    key: String,
    tmdb: Option<u64>,
    title: String,
}

#[derive(Default)]
struct State {
    known: HashMap<String, Known>,
    queue: VecDeque<Lookup>,
    queued: HashSet<String>,
    working: usize,
    failed: HashMap<String, Instant>,
    /// How many answers have come in, so a screen can tell when to look again.
    answered: u64,
    unsaved: usize,
    started: bool,
    /// TMDB's movie genre names by id, for a title search's answer.
    names: Option<HashMap<u64, String>>,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    key: Mutex<String>,
    base: String,
    cache_path: PathBuf,
}

/// Movies' genres from TMDB, looked up in the background and kept on disk.
#[derive(Clone)]
pub struct MovieGenres {
    shared: Arc<Shared>,
}

/// What a movie is filed under: TMDB's id when the panel gives it, else its title and year.
fn lookup_key(item: &CatalogItem) -> Option<Lookup> {
    if item.kind != ItemKind::Movie {
        return None;
    }
    if let Some(id) = item.tmdb {
        return Some(Lookup { key: format!("id:{id}"), tmdb: Some(id), title: item.title.clone() });
    }
    let (query, year) = prepare_title(&item.title);
    if query.is_empty() {
        return None;
    }
    let key = match year {
        Some(year) => format!("title:{}:{year}", query.to_lowercase()),
        None => format!("title:{}", query.to_lowercase()),
    };
    Some(Lookup { key, tmdb: None, title: item.title.clone() })
}

impl MovieGenres {
    /// `cache_path` is where this platform keeps the answers.
    pub fn new(key: String, cache_path: PathBuf) -> Self {
        Self::start(key, cache_path, API_BASE.to_string())
    }

    fn start(key: String, cache_path: PathBuf, base: String) -> Self {
        let known: HashMap<String, Known> = fs::read_to_string(&cache_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State { known, ..State::default() }),
                wake: Condvar::new(),
                key: Mutex::new(key.trim().to_string()),
                base,
                cache_path,
            }),
        }
    }

    /// A new key tries again what failed with the old one.
    pub fn set_key(&self, key: String) {
        let key = key.trim().to_string();
        let mut slot = self.shared.key.lock().expect("genre key");
        if *slot == key {
            return;
        }
        *slot = key;
        drop(slot);
        self.shared.state.lock().expect("genres").failed.clear();
    }

    pub fn has_key(&self) -> bool {
        !self.shared.key.lock().expect("genre key").is_empty()
    }

    /// This title's genres: the panel's, else TMDB's once known. None while not known yet.
    pub fn genres_of(&self, item: &CatalogItem) -> Option<Vec<String>> {
        if !item.genres.is_empty() {
            return Some(item.genres.clone());
        }
        let Some(lookup) = lookup_key(item) else {
            return Some(Vec::new());
        };
        self.shared.state.lock().expect("genres").known.get(&lookup.key).map(|known| known.genres.clone())
    }

    /// Looks up these titles' genres, in place of any not started yet, so the category on screen
    /// comes first. Titles already known, or whose panel names their genres, are skipped.
    pub fn want<'a>(&self, items: impl IntoIterator<Item = &'a CatalogItem>) {
        if !self.has_key() {
            return;
        }
        let now = crate::settings::now_ms();
        let mut state = self.shared.state.lock().expect("genres");
        state.queue.clear();
        state.queued.clear();
        for item in items {
            if !item.genres.is_empty() {
                continue;
            }
            let Some(lookup) = lookup_key(item) else {
                continue;
            };
            if let Some(known) = state.known.get_mut(&lookup.key) {
                known.used = now;
                continue;
            }
            if state.failed.get(&lookup.key).is_some_and(|when| when.elapsed() < RETRY_AFTER) {
                continue;
            }
            if state.queued.insert(lookup.key.clone()) {
                state.queue.push_back(lookup);
            }
        }
        if !state.queue.is_empty() && !state.started {
            state.started = true;
            for _ in 0..WORKERS {
                let shared = Arc::clone(&self.shared);
                thread::spawn(move || work(shared));
            }
        }
        drop(state);
        self.shared.wake.notify_all();
    }

    /// Lookups still to finish.
    pub fn waiting(&self) -> usize {
        let state = self.shared.state.lock().expect("genres");
        state.queue.len() + state.working
    }

    /// Grows with every answer, so a screen knows to draw its list again.
    pub fn answered(&self) -> u64 {
        self.shared.state.lock().expect("genres").answered
    }

    /// Forgets every answer, as Clear Cache does.
    pub fn clear(&self) {
        let mut state = self.shared.state.lock().expect("genres");
        state.known.clear();
        state.failed.clear();
        state.answered += 1;
        drop(state);
        let _ = fs::remove_file(&self.shared.cache_path);
    }
}

enum Answer {
    Genres(Vec<String>),
    /// Too many requests: wait, then try again.
    Busy,
    Failed,
}

fn work(shared: Arc<Shared>) {
    let http = reqwest::blocking::Client::builder()
        .user_agent("OpenIPTV-Player/0.1")
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()
        .expect("genre client");
    loop {
        let lookup = {
            let mut state = shared.state.lock().expect("genres");
            loop {
                if let Some(lookup) = state.queue.pop_front() {
                    state.queued.remove(&lookup.key);
                    state.working += 1;
                    break lookup;
                }
                state = shared.wake.wait(state).expect("genres");
            }
        };
        let key = shared.key.lock().expect("genre key").clone();
        let answer = if key.is_empty() { Answer::Failed } else { ask(&shared, &http, &key, &lookup) };
        let mut state = shared.state.lock().expect("genres");
        state.working -= 1;
        match answer {
            Answer::Genres(genres) => {
                state.known.insert(lookup.key, Known { genres, used: crate::settings::now_ms() });
                state.answered += 1;
                state.unsaved += 1;
            }
            Answer::Busy => {
                if state.queued.insert(lookup.key.clone()) {
                    state.queue.push_back(lookup);
                }
                drop(state);
                thread::sleep(Duration::from_secs(2));
                continue;
            }
            Answer::Failed => {
                state.failed.insert(lookup.key, Instant::now());
            }
        }
        let finished = state.queue.is_empty() && state.working == 0;
        if state.unsaved > 0 && (state.unsaved >= 100 || finished) {
            state.unsaved = 0;
            let mut kept: Vec<(String, Known)> = state.known.iter().map(|(key, known)| (key.clone(), known.clone())).collect();
            drop(state);
            if kept.len() > MAX_KEPT {
                kept.sort_by_key(|(_, known)| std::cmp::Reverse(known.used));
                kept.truncate(MAX_KEPT);
                let keep: HashSet<&String> = kept.iter().map(|(key, _)| key).collect();
                shared.state.lock().expect("genres").known.retain(|key, _| keep.contains(key));
            }
            let map: HashMap<String, Known> = kept.into_iter().collect();
            if let Ok(text) = serde_json::to_string(&map) {
                if let Some(folder) = shared.cache_path.parent() {
                    let _ = fs::create_dir_all(folder);
                }
                let temporary = shared.cache_path.with_extension("json.new");
                if fs::write(&temporary, text).is_ok() {
                    let _ = fs::rename(&temporary, &shared.cache_path);
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct Details {
    #[serde(default)]
    genres: Vec<Named>,
}

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    genre_ids: Vec<u64>,
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    results: Vec<Found>,
}

#[derive(Deserialize)]
struct GenreList {
    #[serde(default)]
    genres: Vec<Named>,
}

fn get(shared: &Shared, http: &reqwest::blocking::Client, key: &str, path: &str) -> reqwest::blocking::RequestBuilder {
    authorize(http.get(format!("{}/{path}", shared.base)), key)
}

fn ask(shared: &Shared, http: &reqwest::blocking::Client, key: &str, lookup: &Lookup) -> Answer {
    if let Some(id) = lookup.tmdb {
        let Ok(response) = get(shared, http, key, &format!("movie/{id}")).send() else {
            return Answer::Failed;
        };
        match response.status().as_u16() {
            200 => {
                return match response.json::<Details>() {
                    Ok(details) => Answer::Genres(details.genres.into_iter().map(|genre| genre.name).filter(|name| !name.is_empty()).collect()),
                    Err(_) => Answer::Failed,
                };
            }
            429 => return Answer::Busy,
            // An id TMDB does not know: the title is searched for instead.
            404 => {}
            _ => return Answer::Failed,
        }
    }
    let (query, year) = prepare_title(&lookup.title);
    if query.is_empty() {
        return Answer::Genres(Vec::new());
    }
    let mut request = get(shared, http, key, "search/movie").query(&[("query", query.as_str()), ("include_adult", "false")]);
    if let Some(year) = year {
        request = request.query(&[("year", year.to_string())]);
    }
    let Ok(response) = request.send() else {
        return Answer::Failed;
    };
    match response.status().as_u16() {
        200 => {}
        429 => return Answer::Busy,
        _ => return Answer::Failed,
    }
    let Ok(search) = response.json::<Search>() else {
        return Answer::Failed;
    };
    let Some(first) = search.results.into_iter().next() else {
        return Answer::Genres(Vec::new());
    };
    let Some(names) = genre_list(shared, http, key) else {
        return Answer::Failed;
    };
    Answer::Genres(first.genre_ids.iter().filter_map(|id| names.get(id).cloned()).collect())
}

/// TMDB's movie genre names by id, asked for once.
fn genre_list(shared: &Shared, http: &reqwest::blocking::Client, key: &str) -> Option<HashMap<u64, String>> {
    if let Some(names) = shared.state.lock().expect("genres").names.clone() {
        return Some(names);
    }
    let response = get(shared, http, key, "genre/movie/list").send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let list: GenreList = response.json().ok()?;
    let names: HashMap<u64, String> = list.genres.into_iter().map(|genre| (genre.id, genre.name)).collect();
    shared.state.lock().expect("genres").names = Some(names.clone());
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn a_panel_s_genre_line_splits_into_genres() {
        assert_eq!(split_genres("Comedy / Drama"), ["Comedy", "Drama"]);
        assert_eq!(split_genres("Action & Adventure /  Sci-Fi & Fantasy"), ["Action & Adventure", "Sci-Fi & Fantasy"]);
        assert_eq!(split_genres("Drama, drama, Crime"), ["Drama", "Crime"]);
        assert!(split_genres("").is_empty());
        assert!(split_genres(" N/A ").is_empty());
    }

    #[test]
    fn genre_names_are_listed_once_a_to_z() {
        let lists = [vec!["Drama".to_string(), "Comedy".into()], vec!["comedy".into(), "Animation".into()]];
        assert_eq!(genre_names(lists.iter().map(Vec::as_slice)), ["Animation", "Comedy", "Drama"]);
        assert!(has_genre(&lists[1], "COMEDY"));
        assert!(!has_genre(&lists[1], "Drama"));
    }

    fn movie(id: &str, title: &str, tmdb: Option<u64>) -> CatalogItem {
        CatalogItem {
            id: id.into(),
            title: title.into(),
            group: "Films".into(),
            kind: ItemKind::Movie,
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
            tmdb,
        }
    }

    /// Answers like TMDB: movie 603 by id, a search for "Comedy Film", and the genre list.
    fn fake_tmdb() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/3", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut stream = stream;
                    let mut head = [0u8; 4096];
                    let read = stream.read(&mut head).unwrap_or(0);
                    let line = String::from_utf8_lossy(&head[..read]).lines().next().unwrap_or_default().to_string();
                    let (status, body) = if line.contains("/movie/603") {
                        ("200 OK", r#"{"genres":[{"id":28,"name":"Action"},{"id":878,"name":"Science Fiction"}]}"#)
                    } else if line.contains("/search/movie") && line.contains("Comedy") {
                        ("200 OK", r#"{"results":[{"id":9,"genre_ids":[35]}]}"#)
                    } else if line.contains("/search/movie") {
                        ("200 OK", r#"{"results":[]}"#)
                    } else if line.contains("/genre/movie/list") {
                        ("200 OK", r#"{"genres":[{"id":35,"name":"Comedy"},{"id":28,"name":"Action"}]}"#)
                    } else {
                        ("404 Not Found", r#"{"status_code":34}"#)
                    };
                    let reply = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(reply.as_bytes());
                });
            }
        });
        base
    }

    fn settle(genres: &MovieGenres) {
        let started = Instant::now();
        while genres.waiting() > 0 && started.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn movies_genres_come_from_tmdb_by_id_or_title_and_stay_on_disk() {
        let folder = std::env::temp_dir().join(format!("openiptv-genres-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let cache = folder.join("genres.json");
        let base = fake_tmdb();
        let genres = MovieGenres::start("key".into(), cache.clone(), base.clone());
        let by_id = movie("vod-1", "The Matrix", Some(603));
        let by_title = movie("vod-2", "EN - Comedy Film (2020)", None);
        let unknown_id = movie("vod-3", "Nothing Like It", Some(999));
        let mut series = movie("series-1", "A Show", None);
        series.kind = ItemKind::Series;
        series.genres = vec!["Drama".into()];
        assert_eq!(genres.genres_of(&by_id), None, "not known before it is looked up");
        assert_eq!(genres.genres_of(&series), Some(vec!["Drama".to_string()]), "the panel's genres need no lookup");
        genres.want([&by_id, &by_title, &unknown_id, &series]);
        settle(&genres);
        assert_eq!(genres.genres_of(&by_id), Some(vec!["Action".to_string(), "Science Fiction".into()]));
        assert_eq!(genres.genres_of(&by_title), Some(vec!["Comedy".to_string()]));
        // An id TMDB does not know is searched by title, which finds nothing: known, no genres.
        assert_eq!(genres.genres_of(&unknown_id), Some(Vec::new()));
        assert!(genres.answered() >= 3);
        // A new start reads the answers back from disk without asking again.
        let again = MovieGenres::start("key".into(), cache, "http://127.0.0.1:9/3".into());
        assert_eq!(again.genres_of(&by_title), Some(vec!["Comedy".to_string()]));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn without_a_key_nothing_is_looked_up() {
        let folder = std::env::temp_dir().join(format!("openiptv-genres-nokey-{}", std::process::id()));
        let genres = MovieGenres::start(String::new(), folder.join("genres.json"), "http://127.0.0.1:9/3".into());
        genres.want([&movie("vod-1", "The Matrix", Some(603))]);
        assert_eq!(genres.waiting(), 0);
        let _ = fs::remove_dir_all(&folder);
    }
}
