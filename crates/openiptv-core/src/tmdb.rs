//! Lazy TMDB artwork. Only titles on screen are looked up, and answers are cached on disk.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::playlist::ItemKind;

/// The viewer's own TMDB credential. Empty means no lookups: this project ships no key.
pub fn effective_key(override_key: &str) -> String {
    override_key.trim().to_string()
}

#[derive(Clone)]
struct Job {
    id: String,
    title: String,
    kind: ItemKind,
    urgent: bool,
    generation: u64,
    /// TMDB's id for the title, from the panel. Looked up before the title is searched for.
    tmdb_id: Option<u64>,
}

#[derive(Clone)]
pub struct CastCredit {
    pub name: String,
    pub profile: Option<String>,
}

pub struct Artwork {
    pub id: String,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub overview: Option<String>,
    pub cast: Vec<CastCredit>,
    pub cast_ready: bool,
    pub resolved: bool,
    generation: u64,
    /// Asked for by a details page, which wants the cast too.
    urgent: bool,
}

enum Msg {
    Lookup(Job),
    Clear,
    /// Drop queued lookups from the previous catalog. Cached artwork stays on disk.
    DropQueue,
}

pub struct TmdbBus {
    tx: Sender<Msg>,
    rx: Receiver<Artwork>,
    inflight: HashSet<String>,
    /// Details pages waiting for a title's cast. Kept apart from `inflight`, or a page opened
    /// while its poster was still being looked up would never get the cast.
    inflight_cast: HashSet<String>,
    settled: HashSet<String>,
    cast_done: HashSet<String>,
    retry_after: HashMap<String, Instant>,
    key: Arc<Mutex<String>>,
    generation: u64,
}

impl TmdbBus {
    /// `cache_path` is where this platform keeps the artwork cache file.
    pub fn new(key: String, cache_path: PathBuf) -> Self {
        Self::start(key, cache_path, API_BASE.to_string())
    }

    /// `api_base` stands in for TMDB's address, so tests can answer for it.
    fn start(key: String, cache_path: PathBuf, api_base: String) -> Self {
        let key = Arc::new(Mutex::new(key));
        let (job_tx, job_rx) = mpsc::channel();
        let (art_tx, art_rx) = mpsc::channel();
        let worker_key = Arc::clone(&key);
        thread::spawn(move || serve(job_rx, art_tx, worker_key, cache_path, api_base));
        Self {
            tx: job_tx,
            rx: art_rx,
            inflight: HashSet::new(),
            inflight_cast: HashSet::new(),
            settled: HashSet::new(),
            cast_done: HashSet::new(),
            retry_after: HashMap::new(),
            key,
            generation: 0,
        }
    }

    pub fn set_key(&mut self, key: String) {
        let mut slot = self.key.lock().expect("tmdb key");
        if *slot == key {
            return;
        }
        *slot = key;
        drop(slot);
        self.forget();
    }

    pub fn clear(&mut self) {
        self.forget();
    }

    /// The catalog was replaced, so in-memory lookups must run again.
    /// Disk cache stays, and artwork still in flight for the old catalog is ignored.
    pub fn catalog_changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.settled.clear();
        self.inflight.clear();
        self.inflight_cast.clear();
        self.cast_done.clear();
        self.retry_after.clear();
        let _ = self.tx.send(Msg::DropQueue);
    }

    fn forget(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.settled.clear();
        self.inflight.clear();
        self.inflight_cast.clear();
        self.cast_done.clear();
        self.retry_after.clear();
        let _ = self.tx.send(Msg::Clear);
    }

    /// `tmdb_id` is the title's id on TMDB as its panel gives it, which is used first. Without
    /// one, or when TMDB does not know it, the title is searched for.
    pub fn request(&mut self, id: &str, title: &str, kind: ItemKind, urgent: bool, tmdb_id: Option<u64>) {
        if !matches!(kind, ItemKind::Movie | ItemKind::Series) {
            return;
        }
        if self.inflight_cast.contains(id) {
            return;
        }
        if urgent {
            if self.cast_done.contains(id) {
                return;
            }
        } else if self.inflight.contains(id) || self.settled.contains(id) {
            return;
        }
        if !urgent && self.inflight.len() >= 40 {
            return;
        }
        if self.retry_after.get(id).is_some_and(|when| *when > Instant::now()) {
            return;
        }
        let job = Job {
            id: id.to_string(),
            title: title.to_string(),
            kind,
            urgent,
            generation: self.generation,
            tmdb_id,
        };
        if self.tx.send(Msg::Lookup(job)).is_ok() {
            if urgent {
                self.inflight_cast.insert(id.to_string());
            } else {
                self.inflight.insert(id.to_string());
            }
        }
    }

    pub fn poll(&mut self) -> Vec<Artwork> {
        let mut ready = Vec::new();
        while let Ok(art) = self.rx.try_recv() {
            if art.urgent {
                self.inflight_cast.remove(&art.id);
            } else {
                self.inflight.remove(&art.id);
            }
            if art.generation != self.generation {
                continue;
            }
            if art.resolved {
                self.settled.insert(art.id.clone());
                if art.cast_ready {
                    self.cast_done.insert(art.id.clone());
                }
                self.retry_after.remove(&art.id);
            } else {
                self.retry_after
                    .insert(art.id.clone(), Instant::now() + Duration::from_secs(30));
            }
            ready.push(art);
        }
        ready
    }

    pub fn pending(&self) -> bool {
        !self.inflight.is_empty() || !self.inflight_cast.is_empty()
    }
}

const API_BASE: &str = "https://api.themoviedb.org/3";

/// TMDB's API, at its address or a test's.
struct Api {
    http: reqwest::blocking::Client,
    base: String,
}

impl Api {
    fn get(&self, path: &str) -> reqwest::blocking::RequestBuilder {
        self.http.get(format!("{}/{path}", self.base))
    }
}

fn serve(rx: Receiver<Msg>, tx: Sender<Artwork>, key: Arc<Mutex<String>>, cache_path: PathBuf, base: String) {
    let http = reqwest::blocking::Client::builder()
        .user_agent("OpenIPTV-Player/0.1")
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()
        .expect("tmdb client");
    let client = Api { http, base };
    let mut cache = DiskCache::load(cache_path);
    let mut urgent = VecDeque::new();
    let mut normal = VecDeque::new();
    let mut dirty = 0u32;
    loop {
        let incoming = if urgent.is_empty() && normal.is_empty() {
            match rx.recv() {
                Ok(msg) => Some(msg),
                Err(_) => break,
            }
        } else {
            rx.try_recv().ok()
        };
        if let Some(msg) = incoming {
            match msg {
                Msg::Clear => {
                    cache.entries.clear();
                    cache.save();
                    dirty = 0;
                    urgent.clear();
                    normal.clear();
                }
                Msg::DropQueue => {
                    urgent.clear();
                    normal.clear();
                }
                Msg::Lookup(job) => {
                    if job.urgent {
                        urgent.push_back(job);
                    } else {
                        normal.push_back(job);
                    }
                }
            }
            continue;
        }
        let Some(job) = urgent.pop_front().or_else(|| normal.pop_front()) else {
            continue;
        };
        let networked = finish_job(&client, &key, &mut cache, &tx, job);
        if networked {
            dirty += 1;
            if dirty >= 12 {
                cache.save();
                dirty = 0;
            }
            thread::sleep(Duration::from_millis(280));
        }
    }
    if dirty > 0 {
        cache.save();
    }
}

fn finish_job(
    client: &Api,
    key: &Mutex<String>,
    cache: &mut DiskCache,
    tx: &Sender<Artwork>,
    job: Job,
) -> bool {
    let (query, year) = prepare_title(&job.title);
    // The panel's id names the title exactly, so its answer is kept apart from a title's.
    let cache_key = match job.tmdb_id {
        Some(id) => format!("{:?}:tmdb:{id}", job.kind),
        None => format!("{:?}:{query}:{year:?}", job.kind),
    };
    if query.is_empty() && job.tmdb_id.is_none() {
        let _ = tx.send(empty_art(job, true));
        return false;
    }
    let mut networked = false;
    let api_key = key.lock().expect("tmdb key").clone();
    let no_key = api_key.is_empty();
    let mut hit = if let Some(existing) = cache.entries.get(&cache_key).cloned() {
        existing
    } else if no_key {
        let mut art = empty_art(job, true);
        art.cast_ready = true;
        let _ = tx.send(art);
        return false;
    } else {
        let by_id = match job.tmdb_id {
            Some(id) => {
                networked = true;
                lookup_id(client, &api_key, job.kind, id).ok()
            }
            None => None,
        };
        match by_id {
            Some(found) => found,
            // No id from the panel, or one TMDB does not know: the title is searched for.
            None if query.is_empty() => {
                let _ = tx.send(empty_art(job, true));
                return networked;
            }
            None => match lookup_art(client, &api_key, job.kind, &query, year) {
                Ok(found) => {
                    networked = true;
                    found
                }
                Err(()) => {
                    let _ = tx.send(empty_art(job, false));
                    return true;
                }
            },
        }
    };
    let mut cast_ready = hit.cast_loaded || no_key;
        if !no_key && job.urgent && hit.overview.as_deref().unwrap_or("").trim().is_empty() {
            if hit.tmdb_id.is_none() {
                if let Ok(found) = lookup_art(client, &api_key, job.kind, &query, year) {
                    networked = true;
                    if hit.poster.is_none() {
                        hit.poster = found.poster;
                    }
                    if hit.backdrop.is_none() {
                        hit.backdrop = found.backdrop;
                    }
                    if hit.overview.is_none() {
                        hit.overview = found.overview.clone();
                    }
                    hit.tmdb_id = found.tmdb_id;
                }
            }
            if let Some(id) = hit.tmdb_id {
                if let Some(overview) = fetch_overview(client, &api_key, job.kind, id) {
                    hit.overview = Some(overview);
                    networked = true;
                }
            }
        }
        if !no_key && job.urgent && !hit.cast_loaded {
        if hit.tmdb_id.is_none() {
            if let Ok(found) = lookup_art(client, &api_key, job.kind, &query, year) {
                networked = true;
                if hit.poster.is_none() {
                    hit.poster = found.poster;
                }
                if hit.backdrop.is_none() {
                    hit.backdrop = found.backdrop;
                }
                if hit.overview.as_deref().unwrap_or("").trim().is_empty() {
                    hit.overview = found.overview;
                }
                hit.tmdb_id = found.tmdb_id;
            }
        }
        if let Some(id) = hit.tmdb_id {
            match fetch_cast(client, &api_key, job.kind, id) {
                Ok(cast) => {
                    hit.cast = cast;
                    hit.cast_loaded = true;
                    cast_ready = true;
                    networked = true;
                }
                Err(()) => cast_ready = true,
            }
        } else {
            hit.cast_loaded = true;
            cast_ready = true;
        }
    }
    let cast = hit
        .cast
        .iter()
        .map(|person| CastCredit {
            name: person.name.clone(),
            profile: person.profile.clone(),
        })
        .collect();
    hit.used = crate::settings::now_ms();
    cache.entries.insert(cache_key, hit.clone());
    let _ = tx.send(Artwork {
        id: job.id,
        poster: hit.poster,
        backdrop: hit.backdrop,
        overview: hit.overview,
        cast,
        cast_ready,
        resolved: true,
        generation: job.generation,
        urgent: job.urgent,
    });
    networked
}

fn empty_art(job: Job, resolved: bool) -> Artwork {
    Artwork {
        id: job.id,
        poster: None,
        backdrop: None,
        overview: None,
        cast: Vec::new(),
        cast_ready: false,
        resolved,
        generation: job.generation,
        urgent: job.urgent,
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct CachedCast {
    name: String,
    profile: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct CachedArt {
    poster: Option<String>,
    backdrop: Option<String>,
    #[serde(default)]
    tmdb_id: Option<u64>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    cast: Vec<CachedCast>,
    #[serde(default)]
    cast_loaded: bool,
    /// When this title was last looked at, in milliseconds. The oldest go first.
    #[serde(default)]
    used: u64,
}

/// Raised when earlier answers should be asked for again, as after a lookup bug.
const CACHE_VERSION: u32 = 4;

/// Titles kept on disk. A large account has hundreds of thousands, and the whole file is
/// rewritten as lookups come in, so it stays at a few megabytes.
const MAX_CACHED_TITLES: usize = 5_000;

#[derive(Serialize, Deserialize)]
struct DiskCache {
    #[serde(default)]
    version: u32,
    entries: HashMap<String, CachedArt>,
    #[serde(skip)]
    path: PathBuf,
}

impl Default for DiskCache {
    fn default() -> Self {
        Self {
            version: CACHE_VERSION,
            entries: HashMap::new(),
            path: PathBuf::new(),
        }
    }
}

impl DiskCache {
    fn load(path: PathBuf) -> Self {
        let mut cache: Self = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(|cache: &Self| cache.version == CACHE_VERSION)
            .unwrap_or_default();
        cache.path = path;
        cache
    }

    fn save(&mut self) {
        self.trim(MAX_CACHED_TITLES);
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = fs::write(&self.path, bytes);
        }
    }

    /// Keep the `limit` titles looked at most recently.
    fn trim(&mut self, limit: usize) {
        if self.entries.len() <= limit {
            return;
        }
        let mut ages: Vec<(u64, String)> = self.entries.iter().map(|(key, art)| (art.used, key.clone())).collect();
        ages.sort_unstable();
        let excess = self.entries.len() - limit;
        for (_, key) in ages.into_iter().take(excess) {
            self.entries.remove(&key);
        }
    }
}

fn lookup_art(
    client: &Api,
    api_key: &str,
    kind: ItemKind,
    query: &str,
    year: Option<u16>,
) -> Result<CachedArt, ()> {
    if let Some(year) = year {
        let dated = search(client, api_key, kind, query, Some(year))?;
        if dated.poster.is_some() || dated.backdrop.is_some() {
            return Ok(dated);
        }
        thread::sleep(Duration::from_millis(280));
    }
    search(client, api_key, kind, query, None)
}

fn search(
    client: &Api,
    api_key: &str,
    kind: ItemKind,
    query: &str,
    year: Option<u16>,
) -> Result<CachedArt, ()> {
    let path = if kind == ItemKind::Series {
        "search/tv"
    } else {
        "search/movie"
    };
    let mut request = authorize(
        client.get(path),
        api_key,
    )
    .query(&[("query", query), ("include_adult", "false")]);
    if let Some(year) = year {
        let year = year.to_string();
        let name = if kind == ItemKind::Series {
            "first_air_date_year"
        } else {
            "year"
        };
        request = request.query(&[(name, year.as_str())]);
    }
    let response = request.send().map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let body = response.text().map_err(|_| ())?;
    let parsed: SearchResponse = serde_json::from_str(&body).map_err(|_| ())?;
    let Some(hit) = parsed.results.into_iter().find(|hit| {
        hit.poster_path.as_ref().is_some_and(|path| !path.is_empty())
            || hit.backdrop_path.as_ref().is_some_and(|path| !path.is_empty())
    }) else {
        return Ok(CachedArt::default());
    };
    Ok(CachedArt {
        poster: hit.poster_path.as_deref().map(|path| image_url(path, "w342")),
        backdrop: hit.backdrop_path.as_deref().map(|path| image_url(path, "w780")),
        tmdb_id: hit.id,
        overview: clean_overview(hit.overview),
        cast: Vec::new(),
        cast_loaded: false,
        used: 0,
    })
}

/// What TMDB has for one id. An error for an id it does not know, so the title is searched for.
fn lookup_id(client: &Api, api_key: &str, kind: ItemKind, tmdb_id: u64) -> Result<CachedArt, ()> {
    let path = if kind == ItemKind::Series { format!("tv/{tmdb_id}") } else { format!("movie/{tmdb_id}") };
    let response = authorize(client.get(&path), api_key).send().map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let parsed: DetailsResponse = serde_json::from_str(&response.text().map_err(|_| ())?).map_err(|_| ())?;
    Ok(CachedArt {
        poster: parsed.poster_path.as_deref().filter(|path| !path.is_empty()).map(|path| image_url(path, "w342")),
        backdrop: parsed.backdrop_path.as_deref().filter(|path| !path.is_empty()).map(|path| image_url(path, "w780")),
        tmdb_id: Some(tmdb_id),
        overview: clean_overview(parsed.overview),
        cast: Vec::new(),
        cast_loaded: false,
        used: 0,
    })
}

fn fetch_overview(
    client: &Api,
    api_key: &str,
    kind: ItemKind,
    tmdb_id: u64,
) -> Option<String> {
    let path = if kind == ItemKind::Series {
        format!("tv/{tmdb_id}")
    } else {
        format!("movie/{tmdb_id}")
    };
    let response = authorize(
        client.get(&path),
        api_key,
    )
    .send()
    .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body = response.text().ok()?;
    let parsed: DetailsResponse = serde_json::from_str(&body).ok()?;
    clean_overview(parsed.overview)
}

fn clean_overview(text: Option<String>) -> Option<String> {
    let text = text.unwrap_or_default();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn fetch_cast(
    client: &Api,
    api_key: &str,
    kind: ItemKind,
    tmdb_id: u64,
) -> Result<Vec<CachedCast>, ()> {
    let path = if kind == ItemKind::Series {
        format!("tv/{tmdb_id}/credits")
    } else {
        format!("movie/{tmdb_id}/credits")
    };
    let request = authorize(
        client.get(&path),
        api_key,
    );
    let response = request.send().map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let body = response.text().map_err(|_| ())?;
    let parsed: CreditsResponse = serde_json::from_str(&body).map_err(|_| ())?;
    Ok(parsed
        .cast
        .into_iter()
        .filter_map(|person| {
            let name = person.name.unwrap_or_default().trim().to_string();
            if name.is_empty() {
                return None;
            }
            Some(CachedCast {
                name,
                profile: person
                    .profile_path
                    .filter(|path| !path.is_empty())
                    .map(|path| image_url(&path, "w185")),
            })
        })
        .take(20)
        .collect())
}

pub(crate) fn authorize(
    builder: reqwest::blocking::RequestBuilder,
    api_key: &str,
) -> reqwest::blocking::RequestBuilder {
    let builder = builder.header("accept", "application/json");
    if api_key.starts_with("eyJ") {
        builder.bearer_auth(api_key)
    } else {
        builder.query(&[("api_key", api_key)])
    }
}

fn image_url(path: &str, size: &str) -> String {
    format!("https://image.tmdb.org/t/p/{size}{path}")
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    results: Vec<SearchHit>,
}

#[derive(Deserialize)]
struct SearchHit {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    backdrop_path: Option<String>,
    #[serde(default)]
    overview: Option<String>,
}

#[derive(Deserialize)]
struct DetailsResponse {
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    backdrop_path: Option<String>,
}

#[derive(Deserialize)]
struct CreditsResponse {
    #[serde(default)]
    cast: Vec<CreditPerson>,
}

#[derive(Deserialize)]
struct CreditPerson {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    profile_path: Option<String>,
}

pub fn prepare_title(raw: &str) -> (String, Option<u16>) {
    let mut text = without_language_tag(raw).replace(['.', '_'], " ");
    while let Some(start) = text.find('[') {
        let Some(end) = text[start..].find(']') else {
            break;
        };
        text.replace_range(start..start + end + 1, " ");
    }
    let chars: Vec<char> = text.chars().collect();
    let mut cleaned = String::new();
    let mut year = None;
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '(' {
            if let Some(rel) = chars[index + 1..].iter().position(|ch| *ch == ')') {
                let inner: String = chars[index + 1..index + 1 + rel].iter().collect();
                if let Some(found) = four_digit_year(inner.trim()) {
                    year = Some(found);
                }
                index += rel + 2;
                cleaned.push(' ');
                continue;
            }
        }
        cleaned.push(chars[index]);
        index += 1;
    }
    let mut words = Vec::new();
    for token in cleaned.split_whitespace() {
        let bare = token.trim_matches(|ch: char| !ch.is_ascii_alphanumeric());
        if bare.is_empty() {
            continue;
        }
        if let Some(found) = four_digit_year(bare) {
            year = Some(found);
            continue;
        }
        if QUALITY.contains(&bare.to_ascii_lowercase().as_str()) {
            continue;
        }
        words.push(bare);
    }
    while words
        .first()
        .is_some_and(|word| is_source_tag(word))
    {
        words.remove(0);
    }
    (words.join(" "), year)
}

/// Panels often start a title with a language or quality tag, as in "EN - The Matrix",
/// "|EN| The Matrix", "EN: The Matrix", or "4K-EN - The Matrix". TMDB finds nothing with it.
/// A tag is a short run of capitals and digits followed by `-`, `|`, or `:`.
fn without_language_tag(raw: &str) -> &str {
    let text = raw.trim_start().trim_start_matches('|').trim_start();
    let end = text
        .find(|ch: char| !(ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '-'))
        .unwrap_or(text.len());
    let tag = text[..end].trim_end_matches('-');
    let rest = text[tag.len()..].trim_start();
    let tagged = (2..=8).contains(&tag.len())
        && tag.chars().any(|ch| ch.is_ascii_uppercase())
        && rest.starts_with(['-', '|', ':']);
    if !tagged {
        return raw;
    }
    let title = rest.trim_start_matches(['-', '|', ':', ' ']);
    if title.is_empty() { raw } else { title }
}

fn is_source_tag(token: &str) -> bool {
    token.chars().all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
        && SOURCE_TAGS.contains(&token.to_ascii_lowercase().as_str())
}

fn four_digit_year(token: &str) -> Option<u16> {
    if token.len() != 4 || !token.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let year = token.parse::<u16>().ok()?;
    (1900..=2035).contains(&year).then_some(year)
}

const SOURCE_TAGS: &[&str] = &[
    "top", "nf", "amzn", "amz", "dsnp", "hulu", "apv", "atvp", "pmtp", "max", "hbo", "starz", "sky",
    "hmax", "pcok", "prime", "disney", "netflix", "apple", "mubi", "epix", "zee5", "hotstar", "vix",
];

const QUALITY: &[&str] = &[
    "1080p", "720p", "2160p", "480p", "576p", "4k", "uhd", "hdr", "hdr10", "bluray", "blu", "bdrip",
    "brrip", "webrip", "web", "hdtv", "dvdrip", "hdrip", "x264", "x265", "h264", "h265", "hevc",
    "aac", "dts", "yts", "rarbg", "extended", "remux", "proper", "repack", "amzn", "dsnp", "dubbed",
    "subbed",
];

#[cfg(test)]
mod tests {
    use super::{effective_key, finish_job, prepare_title, Api, CachedArt, DiskCache, Job, TmdbBus};
    use crate::playlist::ItemKind;
    use std::io::{Read, Write};
    use std::sync::{mpsc, Mutex};
    use std::time::{Duration, Instant};

    #[test]
    fn cache_keeps_the_titles_looked_at_last() {
        let mut cache = DiskCache::default();
        for (key, used) in [("old", 1), ("newest", 9), ("unstamped", 0), ("middle", 5)] {
            cache.entries.insert(key.into(), CachedArt { used, ..CachedArt::default() });
        }
        cache.trim(2);
        let mut kept: Vec<_> = cache.entries.keys().cloned().collect();
        kept.sort();
        assert_eq!(kept, ["middle", "newest"]);
        cache.trim(5);
        assert_eq!(cache.entries.len(), 2);
    }

    /// Answers like TMDB for one movie, slowly for a search, as a real network can be.
    fn fake_tmdb() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/3", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut head = [0u8; 4096];
                    let read = stream.read(&mut head).unwrap_or(0);
                    let line = String::from_utf8_lossy(&head[..read]).lines().next().unwrap_or_default().to_string();
                    let (status, body) = if line.contains("/search/movie") {
                        std::thread::sleep(Duration::from_millis(600));
                        // A title search can pick the wrong film, as here for "Wrong".
                        if line.contains("Wrong") {
                            ("200 OK", r#"{"results":[{"id":604,"poster_path":"/other.jpg"}]}"#)
                        } else {
                            ("200 OK", r#"{"results":[{"id":603,"poster_path":"/poster.jpg","overview":"Neo learns."}]}"#)
                        }
                    } else if line.contains("/movie/603/credits") {
                        ("200 OK", r#"{"cast":[{"name":"Keanu Reeves","profile_path":"/keanu.jpg"}]}"#)
                    } else if line.contains("/movie/604/credits") {
                        ("200 OK", r#"{"cast":[{"name":"Someone Else","profile_path":"/else.jpg"}]}"#)
                    } else if line.contains("/movie/603") || line.contains("/movie/604") {
                        ("200 OK", r#"{"overview":"Neo learns.","poster_path":"/poster.jpg"}"#)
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

    /// The cast a details page gets, after `ask` sends its requests.
    fn cast_for(name: &str, ask: impl FnOnce(&mut TmdbBus)) -> Vec<super::CastCredit> {
        let cache = std::env::temp_dir().join(format!("openiptv-tmdb-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cache);
        let mut bus = TmdbBus::start("key".into(), cache.clone(), fake_tmdb());
        ask(&mut bus);
        let until = Instant::now() + Duration::from_secs(10);
        let mut cast = None;
        while cast.is_none() && Instant::now() < until {
            for art in bus.poll() {
                if art.cast_ready && !art.cast.is_empty() {
                    cast = Some(art.cast);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_file(&cache);
        cast.expect("the details page got no cast")
    }

    #[test]
    fn opening_a_movie_while_its_poster_is_looked_up_still_brings_the_cast() {
        let cast = cast_for("busy", |bus| {
            // The grid asks for the poster, and the viewer opens the movie before it arrives.
            bus.request("vod-603", "The Matrix (1999)", ItemKind::Movie, false, None);
            bus.request("vod-603", "The Matrix (1999)", ItemKind::Movie, true, None);
        });
        assert_eq!(cast[0].name, "Keanu Reeves");
        assert_eq!(cast[0].profile.as_deref(), Some("https://image.tmdb.org/t/p/w185/keanu.jpg"));
    }

    #[test]
    fn the_panels_tmdb_id_comes_before_the_title() {
        // Searching this title finds the wrong film. The panel's id finds the right one.
        let cast = cast_for("panel", |bus| bus.request("vod-1", "Wrong Title (1999)", ItemKind::Movie, true, Some(603)));
        assert_eq!(cast[0].name, "Keanu Reeves");
    }

    #[test]
    fn an_id_tmdb_does_not_know_falls_back_to_the_title() {
        let cast = cast_for("unknown", |bus| bus.request("vod-1", "The Matrix (1999)", ItemKind::Movie, true, Some(999)));
        assert_eq!(cast[0].name, "Keanu Reeves");
    }

    #[test]
    fn only_the_viewers_own_key_is_used() {
        assert_eq!(effective_key("  "), "");
        assert_eq!(effective_key(" personal-key "), "personal-key");
    }

    #[test]
    fn no_key_settles_without_touching_the_network() {
        let client = Api { http: reqwest::blocking::Client::new(), base: "http://127.0.0.1:9".into() };
        let (tx, rx) = mpsc::channel();
        let job = Job {
            id: "vod-1".into(),
            title: "Inception (2010)".into(),
            kind: ItemKind::Movie,
            urgent: true,
            generation: 0,
            tmdb_id: None,
        };
        let networked = finish_job(&client, &Mutex::new(String::new()), &mut DiskCache::default(), &tx, job);
        assert!(!networked);
        let art = rx.recv().unwrap();
        assert!(art.resolved && art.cast_ready && art.poster.is_none());
    }

    #[test]
    fn titles_drop_quality_and_keep_the_year() {
        assert_eq!(
            prepare_title("The.Matrix.1999.1080p.BluRay.x264"),
            ("The Matrix".into(), Some(1999))
        );
        assert_eq!(prepare_title("Inception (2010)"), ("Inception".into(), Some(2010)));
        assert_eq!(
            prepare_title("Big Buck Bunny (demo)"),
            ("Big Buck Bunny".into(), None)
        );
        assert_eq!(
            prepare_title("TOP When the Light Breaks (2024)"),
            ("When the Light Breaks".into(), Some(2024))
        );
        assert_eq!(
            prepare_title("NF The Silent Sea 2021"),
            ("The Silent Sea".into(), Some(2021))
        );
        assert_eq!(prepare_title("Top Gun (1986)"), ("Top Gun".into(), Some(1986)));
    }

    #[test]
    fn a_panels_language_tag_is_not_searched_for() {
        for raw in ["EN - The Matrix (1999)", "|EN| The Matrix (1999)", "EN: The Matrix (1999)", "EN| The Matrix (1999)", "4K-EN - The Matrix (1999)", "MULTI - The Matrix 1999"] {
            assert_eq!(prepare_title(raw), ("The Matrix".into(), Some(1999)), "{raw}");
        }
        // Titles that only look like it keep their words.
        assert_eq!(prepare_title("X-Men: First Class (2011)"), ("X-Men First Class".into(), Some(2011)));
        assert_eq!(prepare_title("WALL-E (2008)"), ("WALL-E".into(), Some(2008)));
        assert_eq!(prepare_title("Up (2009)"), ("Up".into(), Some(2009)));
    }
}
