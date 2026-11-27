use crate::catchup::{Catchup, CatchupSource};
use crate::epg::Programme;
use crate::error::{Error, Result};
use crate::playlist::{format_expiry, CatalogItem, ItemKind, LoadedPlaylist, PendingCategory};
use base64::Engine;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;
use url::Url;

/// Public Xtream Codes-style portal (player_api.php / get.php / xmltv.php).
/// These path names are a widely documented IPTV panel convention, not a
/// vendor-specific private SDK.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XtreamAccount {
    pub base_url: String,
    pub username: String,
    pub password: String,
}

impl XtreamAccount {
    pub fn new(base_url: impl Into<String>, username: impl Into<String>, password: impl Into<String>) -> Result<Self> {
        let account = Self {
            base_url: normalize_base(&base_url.into())?,
            username: username.into(),
            password: password.into(),
        };
        Ok(account)
    }

    pub fn player_api(&self, action: Option<&str>) -> Result<Url> {
        let mut url = Url::parse(&format!("{}/player_api.php", self.base_url))
            .map_err(|e| Error::InvalidUrl(e.to_string()))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("username", &self.username);
            q.append_pair("password", &self.password);
            if let Some(action) = action {
                q.append_pair("action", action);
            }
        }
        Ok(url)
    }

    pub fn m3u_url(&self) -> Result<Url> {
        let mut url = Url::parse(&format!("{}/get.php", self.base_url))
            .map_err(|e| Error::InvalidUrl(e.to_string()))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("username", &self.username);
            q.append_pair("password", &self.password);
            q.append_pair("type", "m3u_plus");
            q.append_pair("output", "ts");
        }
        Ok(url)
    }

    pub fn xmltv_url(&self) -> Result<Url> {
        let mut url = Url::parse(&format!("{}/xmltv.php", self.base_url))
            .map_err(|e| Error::InvalidUrl(e.to_string()))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("username", &self.username);
            q.append_pair("password", &self.password);
        }
        Ok(url)
    }

    pub fn live_stream_url(&self, stream_id: u64, extension: &str) -> String {
        format!(
            "{}/live/{}/{}/{}.{}",
            self.base_url, self.username, self.password, stream_id, extension
        )
    }

    pub fn vod_url(&self, stream_id: u64, extension: &str) -> String {
        format!(
            "{}/movie/{}/{}/{}.{}",
            self.base_url, self.username, self.password, stream_id, extension
        )
    }

    pub fn series_url(&self, episode_id: u64, extension: &str) -> String {
        format!(
            "{}/series/{}/{}/{}.{}",
            self.base_url, self.username, self.password, episode_id, extension
        )
    }

    /// Catch-up / timeshift using the documented timeshift.php query shape.
    pub fn timeshift_url(&self, stream_id: u64, start: &str, duration_minutes: u32) -> Result<Url> {
        let mut url = Url::parse(&format!("{}/streaming/timeshift.php", self.base_url))
            .map_err(|e| Error::InvalidUrl(e.to_string()))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("username", &self.username);
            q.append_pair("password", &self.password);
            q.append_pair("stream", &stream_id.to_string());
            q.append_pair("start", start);
            q.append_pair("duration", &duration_minutes.to_string());
        }
        Ok(url)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XtreamSeriesDetails {
    pub plot: String,
    /// A wide picture for behind the details page, when the panel has one.
    pub backdrop: Option<String>,
    pub seasons: Vec<XtreamSeason>,
    /// The series' id on TMDB, when the panel knows it.
    pub tmdb_id: Option<u64>,
    /// Everything else the panel says about it, for the information window (#79).
    pub facts: Vec<Fact>,
    pub genres: Vec<String>,
}

/// One line of a title's information window (#79), such as "Director" and who it was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

/// What a panel says about one movie beyond its listing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XtreamMovieInfo {
    pub plot: String,
    pub backdrop: Option<String>,
    /// Names only. Panels give no pictures of the cast.
    pub cast: Vec<String>,
    /// The movie's id on TMDB, when the panel knows it.
    pub tmdb_id: Option<u64>,
    /// Everything else the panel says about it, for the information window (#79).
    pub facts: Vec<Fact>,
    pub genres: Vec<String>,
}

/// The first of these keys that has something in it.
fn info_text(info: Option<&serde_json::Value>, keys: &[&str]) -> String {
    let Some(info) = info else {
        return String::new();
    };
    keys.iter().filter_map(|key| info.get(*key)).map(loose_text).find(|text| !text.is_empty() && text != "0").unwrap_or_default()
}

/// The labelled lines a panel gives about a title, in the order the information window shows
/// them (#79). Empty ones are left out.
fn info_facts(info: Option<&serde_json::Value>, title: &str) -> Vec<Fact> {
    let mut facts = Vec::new();
    let mut add = |label: &str, value: String| {
        if !value.trim().is_empty() {
            facts.push(Fact { label: label.into(), value: value.trim().to_string() });
        }
    };
    let original = info_text(info, &["o_name", "original_name"]);
    if !original.is_empty() && !original.eq_ignore_ascii_case(title.trim()) {
        add("Original Title", original);
    }
    add("Genre", crate::genres::split_genres(&info_text(info, &["genre"])).join(", "));
    add("Released", info_text(info, &["releasedate", "releaseDate", "release_date"]));
    let running = info_text(info, &["duration"]);
    let running = if running.is_empty() || running == "00:00:00" {
        let minutes = info_text(info, &["runtime", "episode_run_time"]);
        if minutes.parse::<u32>().is_ok_and(|minutes| minutes > 0) { crate::tf!("{minutes} min", minutes) } else { String::new() }
    } else {
        running
    };
    add("Running Time", running);
    let rating = info_text(info, &["rating"]);
    if rating.parse::<f32>().is_ok_and(|rating| rating > 0.0) {
        add("Rating", format!("{rating} / 10"));
    }
    add("Age Rating", info_text(info, &["age", "mpaa_rating", "certification"]));
    add("Country", info_text(info, &["country"]));
    add("Director", info_text(info, &["director"]));
    add("Cast", info_text(info, &["cast", "actors"]));
    facts
}

/// Panels give TMDB's id as `tmdb_id` or `tmdb`, as a number or text, and "0" or "" for none.
fn info_tmdb(info: Option<&serde_json::Value>) -> Option<u64> {
    let info = info?;
    ["tmdb_id", "tmdb"]
        .iter()
        .filter_map(|key| info.get(*key))
        .find_map(|value| loose_text(value).trim().parse::<u64>().ok().filter(|id| *id > 0))
}

/// Panels give the cast as one line of names, under `cast` or `actors`, sometimes "None".
fn info_cast(info: Option<&serde_json::Value>) -> Vec<String> {
    let Some(info) = info else {
        return Vec::new();
    };
    for key in ["cast", "actors"] {
        let line = info.get(key).map(loose_text).unwrap_or_default();
        let names: Vec<String> = line
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none") && !name.eq_ignore_ascii_case("n/a"))
            .take(12)
            .map(str::to_string)
            .collect();
        if !names.is_empty() {
            return names;
        }
    }
    Vec::new()
}

/// Panels give `backdrop_path` as a list of addresses or as one.
fn info_backdrop(info: Option<&serde_json::Value>) -> Option<String> {
    let value = info?.get("backdrop_path")?;
    let first = match value {
        serde_json::Value::Array(list) => list.iter().filter_map(|entry| entry.as_str()).find(|url| !url.trim().is_empty())?,
        serde_json::Value::String(url) => url.as_str(),
        _ => return None,
    };
    let url = first.trim();
    (url.starts_with("http://") || url.starts_with("https://")).then(|| url.to_string())
}

fn info_plot(info: Option<&serde_json::Value>) -> String {
    info.and_then(|info| info.get("plot").or_else(|| info.get("description")).or_else(|| info.get("overview")))
        .map(loose_text)
        .unwrap_or_default()
}

pub fn parse_movie_info(value: &serde_json::Value) -> XtreamMovieInfo {
    let info = value.get("info");
    let title = info_text(info, &["name"]);
    XtreamMovieInfo {
        plot: info_plot(info),
        backdrop: info_backdrop(info),
        cast: info_cast(info),
        tmdb_id: info_tmdb(info),
        facts: info_facts(info, &title),
        genres: crate::genres::split_genres(&info_text(info, &["genre"])),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XtreamSeason {
    pub number: u32,
    pub episodes: Vec<XtreamEpisode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XtreamEpisode {
    pub id: u64,
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub extension: String,
    pub duration: String,
    pub image: Option<String>,
    /// The episode's own plot, shown in place of the series' while it is picked (#43).
    pub plot: String,
}

pub fn parse_series_info(value: &serde_json::Value) -> XtreamSeriesDetails {
    let plot = info_plot(value.get("info"));
    let backdrop = info_backdrop(value.get("info"));
    let tmdb_id = info_tmdb(value.get("info"));
    let facts = info_facts(value.get("info"), &info_text(value.get("info"), &["name"]));
    let genres = crate::genres::split_genres(&info_text(value.get("info"), &["genre"]));
    let mut grouped: std::collections::BTreeMap<u32, Vec<XtreamEpisode>> = std::collections::BTreeMap::new();
    match value.get("episodes") {
        Some(serde_json::Value::Object(map)) => {
            for (key, episodes) in map {
                let season_no = key.parse::<u32>().unwrap_or(1).max(1);
                let Some(items) = episodes.as_array() else {
                    continue;
                };
                for item in items {
                    if let Some(episode) = parse_episode(item, season_no) {
                        let season = episode.season.max(1);
                        grouped.entry(season).or_default().push(episode);
                    }
                }
            }
        }
        Some(serde_json::Value::Array(items)) => {
            for item in items {
                if let Some(episode) = parse_episode(item, 1) {
                    grouped.entry(episode.season.max(1)).or_default().push(episode);
                }
            }
        }
        _ => {}
    }
    for episodes in grouped.values_mut() {
        episodes.sort_by_key(|episode| episode.number);
    }
    XtreamSeriesDetails {
        plot,
        backdrop,
        tmdb_id,
        facts,
        genres,
        seasons: grouped
            .into_iter()
            .map(|(number, episodes)| XtreamSeason { number, episodes })
            .collect(),
    }
}

fn parse_episode(value: &serde_json::Value, fallback_season: u32) -> Option<XtreamEpisode> {
    let id = value
        .get("id")
        .and_then(loose_u64)
        .or_else(|| value.get("stream_id").and_then(loose_u64))?;
    let number = value
        .get("episode_num")
        .and_then(loose_u64)
        .or_else(|| value.get("episode").and_then(loose_u64))
        .unwrap_or(1) as u32;
    let season = value
        .get("season")
        .and_then(loose_u64)
        .map(|season| season as u32)
        .filter(|season| *season > 0)
        .unwrap_or(fallback_season)
        .max(1);
    let title = value.get("title").map(loose_text).unwrap_or_default();
    let extension = value
        .get("container_extension")
        .map(loose_text)
        .filter(|ext| !ext.is_empty())
        .unwrap_or_else(|| "mp4".into())
        .trim_start_matches('.')
        .to_string();
    let info = value.get("info");
    let duration = info.map(format_duration).unwrap_or_default();
    let image = info
        .and_then(|info| info.get("movie_image"))
        .map(loose_text)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"));
    Some(XtreamEpisode {
        id,
        season,
        number,
        title,
        extension,
        duration,
        image,
        plot: info_plot(info),
    })
}

fn format_duration(info: &serde_json::Value) -> String {
    if let Some(text) = info.get("duration").map(loose_text) {
        if !text.is_empty() && text != "0" && text != "00:00:00" {
            return text;
        }
    }
    let secs = info.get("duration_secs").and_then(loose_u64).unwrap_or(0);
    if secs == 0 {
        return String::new();
    }
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

fn loose_u64(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Number(number) => number.as_u64().or_else(|| number.as_f64().map(|n| n as u64)),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Panels send numbers and numeric strings for the same field.
fn loose_number<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<u64>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(loose_u64))
}

/// Panels return programme text as base64, sometimes without padding.
fn decode_listing_text(value: Option<&serde_json::Value>) -> String {
    let Some(raw) = value.and_then(|value| value.as_str()) else {
        return String::new();
    };
    let raw = raw.trim();
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(raw.trim_end_matches('='))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| raw.to_string())
}

fn parse_epg_listings(value: &serde_json::Value) -> Vec<Programme> {
    let Some(rows) = value.get("epg_listings").and_then(|rows| rows.as_array()) else {
        return Vec::new();
    };
    let mut programmes: Vec<Programme> = rows
        .iter()
        .filter_map(|row| {
            Some(Programme {
                start: row.get("start_timestamp").and_then(loose_u64)? as i64,
                stop: row.get("stop_timestamp").and_then(loose_u64)? as i64,
                title: decode_listing_text(row.get("title")),
                description: decode_listing_text(row.get("description")),
            })
        })
        .collect();
    programmes.sort_by_key(|programme| programme.start);
    programmes
}

fn loose_text(value: &serde_json::Value) -> String {
    let raw = match value {
        serde_json::Value::String(text) => text.trim(),
        serde_json::Value::Number(number) => return number.to_string(),
        _ => return String::new(),
    };
    if raw.is_empty() || raw.eq_ignore_ascii_case("null") || raw.eq_ignore_ascii_case("n/a") {
        return String::new();
    }
    let mut plain = String::new();
    let mut in_tag = false;
    for ch in raw.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' {
            in_tag = false;
            continue;
        }
        if !in_tag {
            plain.push(ch);
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_base(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed = Url::parse(trimmed).map_err(|e| Error::InvalidUrl(e.to_string()))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(Error::InvalidUrl("base URL must be http or https".into()));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct XtreamUserInfo {
    pub username: Option<String>,
    pub status: Option<String>,
    pub exp_date: Option<String>,
    pub is_trial: Option<String>,
    /// Streams the account may play at once, as text or a number.
    #[serde(default)]
    pub max_connections: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct XtreamAuth {
    pub user_info: Option<XtreamUserInfo>,
    #[serde(default)]
    pub server_info: Option<serde_json::Value>,
}

impl XtreamAuth {
    /// Streams the account may play at once. 0 when the panel does not say.
    pub fn max_connections(&self) -> u32 {
        let Some(info) = &self.user_info else {
            return 0;
        };
        match &info.max_connections {
            serde_json::Value::Number(number) => number.as_u64().unwrap_or(0) as u32,
            serde_json::Value::String(text) => text.trim().parse().unwrap_or(0),
            _ => 0,
        }
    }

    /// Seconds east of UTC on the panel, from its clock and its unix time.
    /// Rounded to 15 minutes to drop the time the request took.
    pub fn server_offset(&self) -> i64 {
        let Some(info) = &self.server_info else {
            return 0;
        };
        let Some(unix) = info.get("timestamp_now").and_then(loose_u64) else {
            return 0;
        };
        let Some(clock) = info.get("time_now").and_then(|value| value.as_str()) else {
            return 0;
        };
        let Ok(clock) = chrono::NaiveDateTime::parse_from_str(clock.trim(), "%Y-%m-%d %H:%M:%S") else {
            return 0;
        };
        let raw = clock.and_utc().timestamp() - unix as i64;
        (raw as f64 / 900.0).round() as i64 * 900
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XtreamCategory {
    pub category_id: String,
    pub category_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XtreamLiveStream {
    pub num: Option<u64>,
    pub name: String,
    pub stream_id: u64,
    pub stream_icon: Option<String>,
    pub epg_channel_id: Option<String>,
    pub category_id: Option<String>,
    /// Newer panels list every category a row belongs to here.
    #[serde(default)]
    pub category_ids: serde_json::Value,
    #[serde(default, deserialize_with = "loose_number")]
    pub tv_archive: Option<u64>,
    /// Days the archive reaches back.
    #[serde(default, deserialize_with = "loose_number")]
    pub tv_archive_duration: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XtreamVodStream {
    pub num: Option<u64>,
    pub name: String,
    pub stream_id: u64,
    pub stream_icon: Option<String>,
    pub category_id: Option<String>,
    #[serde(default)]
    pub category_ids: serde_json::Value,
    pub container_extension: Option<String>,
    /// When it was added, in seconds since 1970, as text or a number.
    #[serde(default)]
    pub added: serde_json::Value,
    /// Out of 10, as text or a number.
    #[serde(default)]
    pub rating: serde_json::Value,
    /// Few panels list a movie's genre; series have it more often (#78).
    #[serde(default)]
    pub genre: serde_json::Value,
    /// TMDB's id, as text or a number, used to find a movie's genres (#78).
    #[serde(default)]
    pub tmdb: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XtreamSeries {
    pub num: Option<u64>,
    pub name: String,
    pub series_id: u64,
    pub cover: Option<String>,
    pub category_id: Option<String>,
    #[serde(default)]
    pub category_ids: serde_json::Value,
    /// When it last changed, in seconds since 1970, as text or a number.
    #[serde(default)]
    pub last_modified: serde_json::Value,
    /// Out of 10, as text or a number.
    #[serde(default)]
    pub rating: serde_json::Value,
    /// Such as "Comedy / Drama" (#78).
    #[serde(default)]
    pub genre: serde_json::Value,
    #[serde(default)]
    pub tmdb: serde_json::Value,
}

pub struct XtreamClient {
    account: XtreamAccount,
    http: reqwest::blocking::Client,
}

impl XtreamClient {
    pub fn new(account: XtreamAccount) -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .user_agent("OpenIPTV-Player/0.1")
            .connect_timeout(std::time::Duration::from_secs(20))
            .timeout(std::time::Duration::from_secs(180))
            .build()?;
        Ok(Self { account, http })
    }

    pub fn account(&self) -> &XtreamAccount {
        &self.account
    }

    pub fn authenticate(&self) -> Result<XtreamAuth> {
        let url = self.account.player_api(None)?;
        let auth: XtreamAuth = self.fetch_json(url)?;
        if auth
            .user_info
            .as_ref()
            .and_then(|u| u.status.as_deref())
            .is_some_and(|s| s.eq_ignore_ascii_case("disabled") || s.eq_ignore_ascii_case("expired"))
        {
            return Err(Error::Xtream("account is disabled or expired".into()));
        }
        Ok(auth)
    }

    pub fn live_categories(&self) -> Result<Vec<XtreamCategory>> {
        self.get_rows("get_live_categories")
    }

    pub fn live_streams(&self) -> Result<Vec<XtreamLiveStream>> {
        self.get_rows("get_live_streams")
    }

    pub fn vod_categories(&self) -> Result<Vec<XtreamCategory>> {
        self.get_rows("get_vod_categories")
    }

    pub fn vod_streams(&self) -> Result<Vec<XtreamVodStream>> {
        self.get_rows("get_vod_streams")
    }

    pub fn series_categories(&self) -> Result<Vec<XtreamCategory>> {
        self.get_rows("get_series_categories")
    }

    pub fn series(&self) -> Result<Vec<XtreamSeries>> {
        self.get_rows("get_series")
    }

    pub fn series_info(&self, series_id: u64) -> Result<XtreamSeriesDetails> {
        let mut url = self.account.player_api(Some("get_series_info"))?;
        url.query_pairs_mut()
            .append_pair("series_id", &series_id.to_string());
        let body: serde_json::Value = self.fetch_json(url)?;
        Ok(parse_series_info(&body))
    }

    pub fn vod_info(&self, vod_id: u64) -> Result<XtreamMovieInfo> {
        let mut url = self.account.player_api(Some("get_vod_info"))?;
        url.query_pairs_mut().append_pair("vod_id", &vod_id.to_string());
        let body: serde_json::Value = self.fetch_json(url)?;
        Ok(parse_movie_info(&body))
    }

    /// Everything the panel lists for one channel, past programmes included.
    /// Older panels only answer the short form, which is upcoming programmes.
    pub fn channel_epg(&self, stream_id: u64) -> Result<Vec<Programme>> {
        for action in ["get_simple_data_table", "get_short_epg"] {
            let mut url = self.account.player_api(Some(action))?;
            url.query_pairs_mut().append_pair("stream_id", &stream_id.to_string());
            if let Ok(body) = self.fetch_json::<serde_json::Value>(url) {
                let rows = parse_epg_listings(&body);
                if !rows.is_empty() {
                    return Ok(rows);
                }
            }
        }
        Ok(Vec::new())
    }

    fn get_action<T: for<'de> Deserialize<'de>>(&self, action: &str) -> Result<T> {
        let url = self.account.player_api(Some(action))?;
        self.fetch_json(url)
    }

    fn get_category<T: for<'de> Deserialize<'de>>(&self, action: &str, category_id: &str) -> Result<T> {
        let mut url = self.account.player_api(Some(action))?;
        url.query_pairs_mut().append_pair("category_id", category_id);
        self.fetch_json(url)
    }

    /// A list, read a row at a time: a row the panel got wrong, such as a channel with no name,
    /// is left out rather than losing the whole list with it.
    fn get_rows<T: for<'de> Deserialize<'de>>(&self, action: &str) -> Result<Vec<T>> {
        Ok(readable_rows(self.get_action(action)?))
    }

    fn get_category_rows<T: for<'de> Deserialize<'de>>(&self, action: &str, category_id: &str) -> Result<Vec<T>> {
        Ok(readable_rows(self.get_category(action, category_id)?))
    }

    /// A dropped or reset connection is tried once more after a moment, since on a weak link the
    /// second try usually works. An answer from the panel, even an error, is not asked again.
    fn fetch_json<T: for<'de> Deserialize<'de>>(&self, url: Url) -> Result<T> {
        match self.fetch_json_once(url.clone()) {
            Err(Error::Http(error)) if worth_another_try(&error) => {
                std::thread::sleep(std::time::Duration::from_secs(1));
                self.fetch_json_once(url)
            }
            result => result,
        }
    }

    /// Catalog calls always go back to the portal. A timestamp and no-cache
    /// headers keep a proxy or the player from reusing an older response.
    fn fetch_json_once<T: for<'de> Deserialize<'de>>(&self, mut url: Url) -> Result<T> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis().to_string())
            .unwrap_or_else(|_| "0".into());
        url.query_pairs_mut().append_pair("_", &stamp);
        Ok(self
            .http
            .get(url)
            .header(reqwest::header::CACHE_CONTROL, "no-cache, no-store")
            .header(reqwest::header::PRAGMA, "no-cache")
            .send()?
            .error_for_status()?
            .json()?)
    }
}

/// The connection failed or broke off part way. A timeout is not tried again, since it already
/// waited minutes, nor is anything the panel answered.
fn worth_another_try(error: &reqwest::Error) -> bool {
    error.status().is_none() && !error.is_timeout() && (error.is_connect() || error.is_request() || error.is_body() || error.is_decode())
}

fn category_names(categories: Result<Vec<XtreamCategory>>) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let Ok(categories) = categories else {
        return names;
    };
    for category in categories {
        let name = category.category_name.trim();
        if !name.is_empty() {
            names.insert(category.category_id, name.to_string());
        }
    }
    names
}

fn mapped_group(names: &HashMap<String, String>, category_id: Option<String>, fallback: &str) -> String {
    let Some(id) = category_id.filter(|id| !id.trim().is_empty()) else {
        return fallback.to_string();
    };
    names.get(&id).cloned().unwrap_or(id)
}

/// The rows that read as `T`, leaving out any that do not.
fn readable_rows<T: for<'de> Deserialize<'de>>(rows: Vec<serde_json::Value>) -> Vec<T> {
    rows.into_iter().filter_map(|row| serde_json::from_value(row).ok()).collect()
}

fn load_rows<T>(label: &str, fetch: impl Fn() -> Result<Vec<T>>) -> Result<Vec<T>> {
    let mut last_error = Error::Xtream(crate::tf!("The playlist returned no {label}.", label = crate::i18n::tr(label)));
    for attempt in 0..3 {
        match fetch() {
            Ok(rows) if !rows.is_empty() || attempt == 2 => return Ok(rows),
            Ok(_) => {}
            Err(err) => last_error = err,
        }
        if attempt < 2 {
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }
    Err(last_error)
}

pub(crate) fn live_item(account: &XtreamAccount, s: XtreamLiveStream, group: String, live_extension: &str) -> CatalogItem {
    let archive = s.tv_archive.unwrap_or(0) > 0;
    CatalogItem {
        id: format!("live-{}", s.stream_id),
        title: s.name,
        group,
        kind: ItemKind::Live,
        poster: s.stream_icon,
        backdrop: None,
        play_url: account.live_stream_url(s.stream_id, live_extension),
        user_agent: None,
        referrer: None,
        catchup: archive,
        catchup_info: archive.then(|| Catchup {
            days: s.tv_archive_duration.filter(|days| *days > 0).unwrap_or(7) as u32,
            source: CatchupSource::Xtream { stream_id: s.stream_id },
        }),
        epg_id: s.epg_channel_id,
        added: 0,
        rating: 0,
        genres: Vec::new(),
        tmdb: None,
    }
}

fn movie_item(account: &XtreamAccount, s: XtreamVodStream, group: String) -> CatalogItem {
    let ext = s.container_extension.as_deref().unwrap_or("mp4");
    CatalogItem {
        id: format!("vod-{}", s.stream_id),
        play_url: account.vod_url(s.stream_id, ext),
        title: s.name,
        group,
        kind: ItemKind::Movie,
        poster: s.stream_icon,
        backdrop: None,
        user_agent: None,
        referrer: None,
        catchup: false,
        catchup_info: None,
        epg_id: None,
        added: seconds_of(&s.added),
        rating: tenths_of(&s.rating),
        genres: crate::genres::split_genres(&loose_text(&s.genre)),
        tmdb: tmdb_of(&s.tmdb),
    }
}

fn series_item(s: XtreamSeries, group: String) -> CatalogItem {
    CatalogItem {
        id: format!("series-{}", s.series_id),
        title: s.name,
        group,
        kind: ItemKind::Series,
        poster: s.cover,
        backdrop: None,
        play_url: String::new(),
        user_agent: None,
        referrer: None,
        catchup: false,
        catchup_info: None,
        epg_id: None,
        added: seconds_of(&s.last_modified),
        rating: tenths_of(&s.rating),
        genres: crate::genres::split_genres(&loose_text(&s.genre)),
        tmdb: tmdb_of(&s.tmdb),
    }
}

/// TMDB's id as a panel lists it, text or a number, "0" or "" for none.
fn tmdb_of(value: &serde_json::Value) -> Option<u64> {
    loose_text(value).parse::<u64>().ok().filter(|id| *id > 0)
}

/// A time a panel gives as text or a number of seconds. 0 when it gives none.
fn seconds_of(value: &serde_json::Value) -> u64 {
    loose_text(value).parse::<f64>().ok().filter(|seconds| *seconds > 0.0).map_or(0, |seconds| seconds as u64)
}

/// A rating out of 10 a panel gives as text or a number, in tenths. 0 when it gives none.
fn tenths_of(value: &serde_json::Value) -> u16 {
    loose_text(value).parse::<f32>().ok().filter(|rating| rating.is_finite() && *rating > 0.0).map_or(0, |rating| (rating * 10.0).round().min(100.0) as u16)
}

/// Older panels ignore `category_id` and answer with everything, so check each row.
fn listed_in(category_id: &Option<String>, category_ids: &serde_json::Value, wanted: &str) -> bool {
    category_id.as_deref() == Some(wanted)
        || category_ids.as_array().is_some_and(|ids| ids.iter().any(|id| loose_text(id) == wanted))
}

/// Fetch one category, so a large portal does not have to be held whole.
pub fn load_xtream_category(
    client: &XtreamClient,
    kind: ItemKind,
    category_id: &str,
    group: &str,
    live_extension: &str,
) -> Result<Vec<CatalogItem>> {
    let account = client.account();
    Ok(match kind {
        ItemKind::Live => client
            .get_category_rows::<XtreamLiveStream>("get_live_streams", category_id)?
            .into_iter()
            .filter(|s| listed_in(&s.category_id, &s.category_ids, category_id))
            .map(|s| live_item(account, s, group.to_string(), live_extension))
            .collect(),
        ItemKind::Movie => client
            .get_category_rows::<XtreamVodStream>("get_vod_streams", category_id)?
            .into_iter()
            .filter(|s| listed_in(&s.category_id, &s.category_ids, category_id))
            .map(|s| movie_item(account, s, group.to_string()))
            .collect(),
        ItemKind::Series => client
            .get_category_rows::<XtreamSeries>("get_series", category_id)?
            .into_iter()
            .filter(|s| listed_in(&s.category_id, &s.category_ids, category_id))
            .map(|s| series_item(s, group.to_string()))
            .collect(),
    })
}

/// Fetch a whole portal. `live_extension` is the Live Stream Format setting.
pub fn load_xtream(account: &XtreamAccount, live_extension: &str) -> Result<LoadedPlaylist> {
    let client = XtreamClient::new(account.clone())?;
    let auth = client.authenticate()?;
    let expires = format_expiry(auth.user_info.as_ref().and_then(|u| u.exp_date.as_deref()));
    let live_names = category_names(client.live_categories());
    let movie_names = category_names(client.vod_categories());
    let series_names = category_names(client.series_categories());
    let mut items = Vec::new();
    if let Ok(streams) = client.live_streams() {
        items.reserve(streams.len());
        for mut s in streams {
            let group = mapped_group(&live_names, s.category_id.take(), "Live");
            items.push(live_item(account, s, group, live_extension));
        }
    }
    if let Ok(streams) = load_rows("movies", || client.vod_streams()) {
        items.reserve(streams.len());
        for mut s in streams {
            let group = mapped_group(&movie_names, s.category_id.take(), "Movies");
            items.push(movie_item(account, s, group));
        }
    }
    if let Ok(series) = load_rows("series", || client.series()) {
        items.reserve(series.len());
        for mut s in series {
            let group = mapped_group(&series_names, s.category_id.take(), "Series");
            items.push(series_item(s, group));
        }
    }
    Ok(LoadedPlaylist {
        items,
        expires,
        epg_url: None,
        server_offset: auth.server_offset(),
        connections: auth.max_connections(),
        pending: Vec::new(),
    })
}

/// Live channels in full, and the movie and series categories by name only, which are fetched
/// a category at a time (`load_xtream_category`) as they are opened. A large account's movies
/// and series are most of its titles: one had 216,875.
pub fn load_xtream_live(account: &XtreamAccount, live_extension: &str) -> Result<LoadedPlaylist> {
    let client = XtreamClient::new(account.clone())?;
    let auth = client.authenticate()?;
    let expires = format_expiry(auth.user_info.as_ref().and_then(|u| u.exp_date.as_deref()));
    let live_names = category_names(client.live_categories());
    let mut items = Vec::new();
    if let Ok(streams) = client.live_streams() {
        items.reserve(streams.len());
        for mut s in streams {
            let group = mapped_group(&live_names, s.category_id.take(), "Live");
            items.push(live_item(account, s, group, live_extension));
        }
    }
    let mut pending = Vec::new();
    for (kind, categories) in [(ItemKind::Movie, client.vod_categories()), (ItemKind::Series, client.series_categories())] {
        for category in categories.unwrap_or_default() {
            let name = category.category_name.trim();
            if !name.is_empty() {
                pending.push(PendingCategory { kind, id: category.category_id, name: name.to_string() });
            }
        }
    }
    Ok(LoadedPlaylist {
        items,
        expires,
        epg_url: None,
        server_offset: auth.server_offset(),
        connections: auth.max_connections(),
        pending,
    })
}

/// A panel's movies and series in full, for a search over a catalog loaded by
/// `load_xtream_live`. Slow on a large account.
pub fn load_xtream_titles(account: &XtreamAccount) -> Result<Vec<CatalogItem>> {
    let client = XtreamClient::new(account.clone())?;
    let movie_names = category_names(client.vod_categories());
    let series_names = category_names(client.series_categories());
    let mut items = Vec::new();
    for mut s in load_rows("movies", || client.vod_streams())? {
        let group = mapped_group(&movie_names, s.category_id.take(), "Movies");
        items.push(movie_item(account, s, group));
    }
    for mut s in load_rows("series", || client.series())? {
        let group = mapped_group(&series_names, s.category_id.take(), "Series");
        items.push(series_item(s, group));
    }
    Ok(items)
}

/// Change the Live Stream Format of a loaded Xtream catalog without fetching it again.
pub fn set_live_extension(items: &mut [CatalogItem], extension: &str) {
    for item in items.iter_mut().filter(|item| item.kind == ItemKind::Live) {
        if let Some((base, _)) = item.play_url.rsplit_once('.') {
            item.play_url = format!("{base}.{extension}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_the_panel_got_wrong_is_left_out_not_the_list() {
        // One panel sent three channels out of 6,889 with no name, which lost every channel.
        let rows = vec![
            serde_json::json!({ "num": 1, "name": "News", "stream_id": 10, "category_id": "1" }),
            serde_json::json!({ "num": 2, "name": null, "stream_id": 11, "category_id": "1", "custom_sid": null }),
            serde_json::json!({ "num": 3, "name": "Sport", "stream_id": 12, "category_id": "2" }),
        ];
        let read: Vec<XtreamLiveStream> = readable_rows(rows);
        assert_eq!(read.iter().map(|row| row.stream_id).collect::<Vec<_>>(), [10, 12]);
    }

    #[test]
    fn a_movie_s_details_come_from_its_info() {
        let body = serde_json::json!({ "info": {
            "plot": "A plot.",
            "backdrop_path": ["", "https://example.invalid/wide.jpg"],
            "cast": "None",
            "actors": "Ann One, Bob Two,  , Cy Three,"
        }});
        let info = parse_movie_info(&body);
        assert_eq!(info.plot, "A plot.");
        assert_eq!(info.backdrop.as_deref(), Some("https://example.invalid/wide.jpg"));
        assert_eq!(info.cast, vec!["Ann One", "Bob Two", "Cy Three"]);
        let plain = parse_movie_info(&serde_json::json!({ "info": { "backdrop_path": "not a link" } }));
        assert_eq!((plain.backdrop, plain.cast.len()), (None, 0));
    }

    #[test]
    fn a_title_s_information_window_lists_what_the_panel_says() {
        let movie = parse_movie_info(&serde_json::json!({ "info": {
            "name": "Attack", "o_name": "Attaque", "genre": "Comedy / Documentary", "releasedate": "2021-09-28",
            "duration": "00:59:00", "runtime": 59, "rating": 6.3, "age": "", "country": "United Kingdom",
            "director": "Someone", "cast": "", "actors": "A, B"
        }}));
        let facts: Vec<(&str, &str)> = movie.facts.iter().map(|fact| (fact.label.as_str(), fact.value.as_str())).collect();
        assert_eq!(facts, [
            ("Original Title", "Attaque"),
            ("Genre", "Comedy, Documentary"),
            ("Released", "2021-09-28"),
            ("Running Time", "00:59:00"),
            ("Rating", "6.3 / 10"),
            ("Country", "United Kingdom"),
            ("Director", "Someone"),
            ("Cast", "A, B"),
        ]);
        assert_eq!(movie.genres, ["Comedy", "Documentary"]);
        let series = parse_series_info(&serde_json::json!({ "info": {
            "name": "Show", "genre": "Drama", "rating": "0", "episode_run_time": "42", "releaseDate": "2024-05-31"
        }, "episodes": {} }));
        let facts: Vec<(&str, &str)> = series.facts.iter().map(|fact| (fact.label.as_str(), fact.value.as_str())).collect();
        assert_eq!(facts, [("Genre", "Drama"), ("Released", "2024-05-31"), ("Running Time", "42 min")]);
    }

    #[test]
    fn listed_genres_and_tmdb_ids_reach_the_titles() {
        let account = XtreamAccount::new("http://panel.test", "u", "p").unwrap();
        let row: XtreamSeries = serde_json::from_value(serde_json::json!({
            "name": "Show", "series_id": 7, "genre": "Comedy / Drama", "tmdb": "242876"
        })).unwrap();
        let item = series_item(row, "Shows".into());
        assert_eq!(item.genres, ["Comedy", "Drama"]);
        assert_eq!(item.tmdb, Some(242876));
        let row: XtreamVodStream = serde_json::from_value(serde_json::json!({ "name": "Film", "stream_id": 3, "tmdb": 0 })).unwrap();
        let item = movie_item(&account, row, "Films".into());
        assert!(item.genres.is_empty());
        assert_eq!(item.tmdb, None);
    }

    #[test]
    fn the_panels_tmdb_id_is_read_in_its_several_forms() {
        let id = |info: serde_json::Value| parse_movie_info(&serde_json::json!({ "info": info })).tmdb_id;
        assert_eq!(id(serde_json::json!({ "tmdb_id": "603" })), Some(603));
        assert_eq!(id(serde_json::json!({ "tmdb_id": 603 })), Some(603));
        assert_eq!(id(serde_json::json!({ "tmdb": " 603 " })), Some(603));
        assert_eq!(id(serde_json::json!({ "tmdb_id": "0", "tmdb": "" })), None);
        assert_eq!(id(serde_json::json!({ "tmdb_id": "" , "tmdb": "1399" })), Some(1399));
        assert_eq!(id(serde_json::json!({})), None);
        let series = parse_series_info(&serde_json::json!({ "info": { "tmdb": "1399" }, "episodes": {} }));
        assert_eq!(series.tmdb_id, Some(1399));
    }

    #[test]
    fn a_dropped_connection_is_tried_once_more() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut incoming = listener.incoming();
            // The first connection closes without an answer, as a weak link does.
            let mut first = incoming.next().unwrap().unwrap();
            let _ = first.read(&mut [0; 2048]);
            drop(first);
            let mut second = incoming.next().unwrap().unwrap();
            let _ = second.read(&mut [0; 2048]).unwrap();
            let body = r#"{"user_info":{"status":"Active"}}"#;
            let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            second.write_all(reply.as_bytes()).unwrap();
        });
        let client = XtreamClient::new(XtreamAccount::new(format!("http://{address}"), "u", "p").unwrap()).unwrap();
        assert!(client.authenticate().is_ok());
        server.join().unwrap();
    }

    #[test]
    fn an_answer_from_the_panel_is_not_asked_again() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut stream = listener.incoming().next().unwrap().unwrap();
            let _ = stream.read(&mut [0; 2048]).unwrap();
            stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let client = XtreamClient::new(XtreamAccount::new(format!("http://{address}"), "u", "p").unwrap()).unwrap();
        assert!(client.authenticate().is_err());
        server.join().unwrap();
    }

    #[test]
    fn listings_decode_base64_and_loose_timestamps() {
        let body = serde_json::json!({ "epg_listings": [
            { "title": "TGF0ZXI=", "description": "U2Vjb25k", "start_timestamp": "200", "stop_timestamp": 300 },
            { "title": "RWFybGllcg", "start_timestamp": 100, "stop_timestamp": "200" },
            { "title": "SG9sZQ==", "start_timestamp": "bad", "stop_timestamp": 300 }
        ]});
        let rows = parse_epg_listings(&body);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Earlier");
        assert_eq!(rows[1].title, "Later");
        assert_eq!(rows[1].description, "Second");
        assert_eq!(rows[1].stop, 300);
        assert!(parse_epg_listings(&serde_json::json!({ "user_info": {} })).is_empty());
    }

    #[test]
    fn live_streams_accept_numbers_and_strings_for_the_archive() {
        let row = |archive: serde_json::Value| {
            serde_json::from_value::<XtreamLiveStream>(serde_json::json!({
                "name": "A", "stream_id": 1, "tv_archive": archive, "tv_archive_duration": "5"
            }))
            .unwrap()
        };
        assert_eq!(row(serde_json::json!(1)).tv_archive, Some(1));
        assert_eq!(row(serde_json::json!("1")).tv_archive, Some(1));
        assert_eq!(row(serde_json::json!(null)).tv_archive, None);
        assert_eq!(row(serde_json::json!(0)).tv_archive_duration, Some(5));
    }

    #[test]
    fn server_offset_comes_from_the_panel_clock() {
        let auth = |info: serde_json::Value| XtreamAuth { user_info: None, server_info: Some(info) };
        // 2026-01-01 12:00:00 UTC. The clock reads 07:00:04, so five hours west.
        let west = auth(serde_json::json!({ "timestamp_now": 1_767_268_800u64, "time_now": "2026-01-01 07:00:04" }));
        assert_eq!(west.server_offset(), -5 * 3600);
        let east = auth(serde_json::json!({ "timestamp_now": "1767268800", "time_now": "2026-01-01 17:30:00" }));
        assert_eq!(east.server_offset(), 5 * 3600 + 1800);
        assert_eq!(auth(serde_json::json!({})).server_offset(), 0);
        assert_eq!(XtreamAuth::default().server_offset(), 0);
    }

    #[test]
    fn live_extension_changes_only_live_urls() {
        let item = |kind, play_url: &str| CatalogItem {
            id: "a".into(),
            title: "A".into(),
            group: "G".into(),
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
        };
        let mut items = [
            item(ItemKind::Live, "http://p.invalid:80/live/u/p/7.m3u8"),
            item(ItemKind::Movie, "http://p.invalid:80/movie/u/p/8.mkv"),
        ];
        set_live_extension(&mut items, "ts");
        assert_eq!(items[0].play_url, "http://p.invalid:80/live/u/p/7.ts");
        assert_eq!(items[1].play_url, "http://p.invalid:80/movie/u/p/8.mkv");
    }

    #[test]
    fn builds_public_portal_urls() {
        let account = XtreamAccount::new("https://panel.example:8080/", "alice", "secret").unwrap();
        let api = account.player_api(Some("get_live_streams")).unwrap();
        assert_eq!(api.path(), "/player_api.php");
        assert!(api.query().unwrap().contains("action=get_live_streams"));
        assert_eq!(
            account.live_stream_url(42, "m3u8"),
            "https://panel.example:8080/live/alice/secret/42.m3u8"
        );
        let shift = account.timeshift_url(9, "2026-01-01:12-00", 60).unwrap();
        assert!(shift.path().ends_with("/streaming/timeshift.php"));
    }

    #[test]
    fn parses_series_seasons_and_episodes() {
        let body = serde_json::json!({
            "info": { "plot": "<p>A short story.</p>" },
            "episodes": {
                "1": [{
                    "id": "42",
                    "episode_num": "2",
                    "title": "Second",
                    "container_extension": "mkv",
                    "season": 1,
                    "info": { "duration": "00:57:45", "movie_image": "https://cdn.example/ep.jpg" }
                }, {
                    "id": 7,
                    "episode_num": 1,
                    "title": "First",
                    "container_extension": "mp4",
                    "info": { "duration_secs": 90 }
                }],
                "2": [{
                    "id": 9,
                    "episode_num": 1,
                    "title": "Later",
                    "container_extension": "mkv"
                }]
            }
        });
        let info = parse_series_info(&body);
        assert_eq!(info.plot, "A short story.");
        assert_eq!(info.seasons.len(), 2);
        assert_eq!(info.seasons[0].number, 1);
        assert_eq!(info.seasons[0].episodes[0].number, 1);
        assert_eq!(info.seasons[0].episodes[0].id, 7);
        assert_eq!(info.seasons[0].episodes[0].duration, "00:01:30");
        assert_eq!(info.seasons[0].episodes[1].id, 42);
        assert_eq!(info.seasons[0].episodes[1].duration, "00:57:45");
        assert_eq!(
            info.seasons[0].episodes[1].image.as_deref(),
            Some("https://cdn.example/ep.jpg")
        );
        assert_eq!(info.seasons[1].number, 2);
        assert_eq!(info.seasons[1].episodes[0].extension, "mkv");
    }
}
