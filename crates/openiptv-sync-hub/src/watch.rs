//! Watch: the hub's own player, for any browser, and for phones that install it from the
//! browser as an app (a PWA). Core runs here on the hub, as on a TV, so the page is sent lists
//! and guide entries and never a playlist's login or address.
//!
//! Streams come through the hub too. A browser will not load a panel's plain-HTTP address from
//! an HTTPS page, nor read another site's answer that does not allow it, and panels allow
//! neither. A live MPEG-TS channel goes through core's recorder, which serves it as HLS, the
//! one live format an iPhone plays, with pausing and going back thrown in. Anything else is
//! passed on as it comes, with HLS playlists rewritten to come through here as well.
//!
//! What the page asks for is under `/api/watch/` and needs a login (the admin, or a profile
//! while profiles are on). Streams and posters are under `/watch/s/` and `/watch/img/`, at
//! addresses only this hub can make: a stream's is a random token that ends with playing, and
//! a poster's is signed. So they work without the login cookie, which iPhone's video player
//! does not always send. See docs/WATCH.md.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use openiptv_core::parental::{category_key, check_pin, PinCheck};
use openiptv_core::playlist::{CatalogItem, ItemKind, PlaylistKind, SavedPlaylist};
use openiptv_core::settings::{now_ms, PlaybackReport, Persisted, SavedItem, WatchKind};
use openiptv_core::source::{BrowseCategory, CatalogSource};
use openiptv_core::sync::streams::{account_key, holder_label, AccountAsk, HoldAnswer, HOLD_EVERY};
use openiptv_core::sync::profiles::{self, ProfileDoc};
use openiptv_core::sync::{hub_files, SyncPayload};
use openiptv_core::timeshift::{recordable, Limits, Timeshift};
use base64::Engine;
use reqwest::Url;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::auth::Who;
use crate::http::{respond, write_reply_secured, Request, WATCH_SECURITY};
use crate::Hub;

const PAGE: &str = include_str!("../www/watch/index.html");
const SCRIPT: &str = include_str!("../www/watch/watch.js");
const STYLE: &str = include_str!("../www/watch/watch.css");
const WORKER: &str = include_str!("../www/watch/sw.js");
const MANIFEST: &str = include_str!("../www/watch/manifest.webmanifest");
/// The same hls.js the desktop's player uses, for browsers without HLS of their own.
const HLS: &str = include_str!("../../openiptv-desktop/vendor/hls.min.js");
const MARK: &str = include_str!("../../../assets/home_icons/OpenIPTV_icon.svg");
const LIVE_ICON: &str = include_str!("../../../assets/home_icons/LiveTV.svg");
const MOVIES_ICON: &str = include_str!("../../../assets/home_icons/Movies.svg");
const SERIES_ICON: &str = include_str!("../../../assets/home_icons/Series.svg");
const PLAYLIST_ICON: &str = include_str!("../../../assets/home_icons/Playlist.svg");
const CATCHUP_ICON: &str = include_str!("../../../assets/home_icons/Catchup.svg");
const FAVOURITES_ICON: &str = include_str!("../../../assets/home_icons/Favorites.svg");
/// From `cargo test -p openiptv-desktop export_web_app_icons -- --ignored`.
const ICON_180: &[u8] = include_bytes!("../www/watch/icon-180.png");
const ICON_192: &[u8] = include_bytes!("../www/watch/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../www/watch/icon-512.png");

/// What `/watch/` shows while Watch is turned off.
const OFF_PAGE: &str = "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>OpenIPTV</title><body><h1>Watch is turned off</h1><p>Whoever runs this Sync Hub can turn it on by setting <code>OPENIPTV_WATCH=true</code> in its Docker compose file, or for <code>docker run</code>, and starting it again.</p>";

/// A playlist is opened again after this long, as a TV's Playlist Refresh would.
const REOPEN_AFTER: Duration = Duration::from_secs(6 * 60 * 60);
/// A playlist nobody has asked about for this long is let go, since a large one holds memory.
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);
/// The page says it is still playing every 10 seconds. Silent this long, playing has ended:
/// the tab closed, or the phone put the app away.
const PLAYING_LASTS: Duration = Duration::from_secs(45);
/// What one recorded channel keeps. Several viewers can each have one.
const RECORDED_BYTES: u64 = 256 * 1024 * 1024;
const RECORDED_SECS: f64 = 30.0 * 60.0;
/// Wrong PINs before each one has to wait.
const FREE_PIN_TRIES: u32 = 5;
const PIN_WAIT: Duration = Duration::from_secs(30);
/// How often a viewing's place is kept while it plays, besides when it stops.
const SAVE_EVERY: Duration = Duration::from_secs(60);

pub struct Watch {
    /// Recordings, emptied at every start.
    recordings: PathBuf,
    /// Signs poster and stream addresses, so the hub fetches only what it gave out.
    secret: Vec<u8>,
    client: reqwest::blocking::Client,
    sources: Mutex<HashMap<String, Arc<Opened>>>,
    streams: Mutex<HashMap<String, Arc<Playing>>>,
    /// Streams the same user took on another device, by token, with that device's name and when,
    /// so the page's next ping hears why it stopped, and does not start again and take it back.
    taken: Mutex<HashMap<String, (String, Instant)>>,
    /// Logins that entered the PIN, by a hash of their session.
    unlocked: Mutex<HashSet<String>>,
    wrong_pins: Mutex<(u32, Option<Instant>)>,
    /// The admin's own favourites and history on Watch, as a profile's would be.
    admin_doc: Mutex<ProfileDoc>,
    admin_doc_path: PathBuf,
    /// Movies' genres from TMDB, with the hub list's key, for the Genre choice (#78).
    genres: openiptv_core::genres::MovieGenres,
    /// The hub list's TMDB key, for episodes' plots the panel leaves out (#87).
    tmdb_key: Mutex<String>,
}

struct Opened {
    /// The playlist as it was opened, to notice when the admin changes it.
    print: String,
    at: Instant,
    used: Mutex<Instant>,
    source: CatalogSource,
}

struct Playing {
    /// Which login plays this, as a hold's device.
    viewer: String,
    title: String,
    user_agent: String,
    referrer: Option<String>,
    recorder: Option<Timeshift>,
    hold: Option<Hold>,
    last: Mutex<Instant>,
    /// The same user played on another device, named here, which took the connection.
    taken: Mutex<Option<String>>,
    /// What to keep in the login's history, and None for a preview that started by itself.
    viewing: Option<Viewing>,
    /// Where the page last said it was, and how long the title is, in seconds.
    position: Mutex<(f64, f64)>,
}

impl Playing {
    /// Takes the position the page sends with each ping and when it stops.
    fn heard(&self, body: &Value) {
        if let (Some(position), Some(duration)) = (body["position"].as_f64(), body["duration"].as_f64()) {
            if position.is_finite() && duration.is_finite() {
                *self.position.lock().expect("watch") = (position.max(0.0), duration.max(0.0));
            }
        }
    }
}

/// A title being watched, as the login's history will keep it.
struct Viewing {
    who: Who,
    playlist: String,
    watch_id: String,
    title: String,
    /// None for a live channel, which adds up time instead.
    kind: Option<WatchKind>,
    parent_id: String,
    poster: Option<String>,
    /// How to list it again: the title, and for an episode its series too.
    saved: Vec<SavedItem>,
    saved_at: Mutex<Instant>,
}

struct Hold {
    id: String,
    account: String,
    max: u32,
    profile: String,
    device: String,
}

impl Watch {
    /// `on` is whether Watch is turned on; off, it keeps no folder for recordings.
    pub fn new(data: &Path, on: bool) -> Self {
        let recordings = data.join("watch");
        let _ = std::fs::remove_dir_all(&recordings);
        if on {
            let _ = std::fs::create_dir_all(&recordings);
        }
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(None::<Duration>)
            .build()
            .expect("an HTTP client");
        let admin_doc_path = data.join("watch-admin.json");
        let genres = openiptv_core::genres::MovieGenres::new(String::new(), data.join("watch-genres.json"));
        let admin_doc = std::fs::read(&admin_doc_path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self {
            recordings,
            secret: secret_in(data),
            admin_doc: Mutex::new(admin_doc),
            genres,
            tmdb_key: Mutex::default(),
            admin_doc_path,
            client,
            sources: Mutex::default(),
            streams: Mutex::default(),
            taken: Mutex::default(),
            unlocked: Mutex::default(),
            wrong_pins: Mutex::default(),
        }
    }

    /// Reads the admin's favourites and progress again, as after a restore (#102).
    pub fn reload_admin_doc(&self) {
        let doc = std::fs::read(&self.admin_doc_path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        *self.admin_doc.lock().expect("watch") = doc;
    }

    fn sign(&self, scope: &str, address: &str) -> String {
        let mut digest = Sha256::new();
        digest.update(&self.secret);
        digest.update(scope.as_bytes());
        digest.update(b"\n");
        digest.update(address.as_bytes());
        hex(&digest.finalize()[..16])
    }

    /// A title as the page names it to the hub: its saved form, which holds no stream address,
    /// signed, so the page cannot name one it was not given, as from a locked category.
    fn seal(&self, playlist: &str, saved: &SavedItem) -> String {
        let text = serde_json::to_string(saved).unwrap_or_default();
        format!("{}.{}", self.sign(&format!("ref|{playlist}"), &text), base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text))
    }

    fn unseal(&self, playlist: &str, sealed: &str) -> Option<SavedItem> {
        let (signature, encoded) = sealed.split_once('.')?;
        let text = String::from_utf8(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded).ok()?).ok()?;
        (self.sign(&format!("ref|{playlist}"), &text) == signature).then(|| serde_json::from_str(&text).ok()).flatten()
    }

    /// A poster's address on this hub, relative to Watch's page.
    fn poster(&self, address: Option<&str>) -> Option<String> {
        let address = address.filter(|address| address.starts_with("http://") || address.starts_with("https://"))?;
        Some(format!("img/{}/{}", self.sign("img", address), hex(address.as_bytes())))
    }

    /// Opens a playlist, or gives the copy already open.
    fn open(&self, hub: &Hub, list: &SyncPayload, id: &str) -> Result<Arc<Opened>, String> {
        let mut playlist = list.playlists.iter().find(|playlist| playlist.id == id).cloned().ok_or("That playlist is not on this hub any more.")?;
        // An uploaded file comes from the hub's own sync port, as a paired device fetches it.
        if let PlaylistKind::M3uUrl(address) = &playlist.kind {
            if let Some(token) = hub_files::token(address) {
                playlist.kind = PlaylistKind::M3uUrl(hub_files::download_url(&format!("http://127.0.0.1:{}", hub.sync_port), token));
            }
        }
        // The expiry is left out of the print: recording a new one must not reopen the playlist.
        let print = serde_json::to_string(&SavedPlaylist { expires: None, ..playlist.clone() }).unwrap_or_default();
        self.genres.set_key(openiptv_core::tmdb::effective_key(&list.settings.tmdb_api_key));
        *self.tmdb_key.lock().expect("watch") = openiptv_core::tmdb::effective_key(&list.settings.tmdb_api_key);
        if let Some(open) = self.sources.lock().expect("watch").get(id).filter(|open| open.print == print && open.at.elapsed() < REOPEN_AFTER) {
            *open.used.lock().expect("watch") = Instant::now();
            return Ok(Arc::clone(open));
        }
        let format = list.settings.live_stream_format.extension();
        let source = CatalogSource::open(&playlist, &user_agent(list), format).map_err(|err| err.to_string())?;
        crate::own::record_expiry(hub, id, source.expires.clone());
        let open = Arc::new(Opened { print, at: Instant::now(), used: Mutex::new(Instant::now()), source });
        self.sources.lock().expect("watch").insert(id.to_string(), Arc::clone(&open));
        Ok(open)
    }

    fn is_unlocked(&self, session: &str) -> bool {
        self.unlocked.lock().expect("watch").contains(session)
    }

    fn stop_viewer(&self, hub: &Hub, viewer: &str) {
        let gone: Vec<Arc<Playing>> = {
            let mut streams = self.streams.lock().expect("watch");
            let tokens: Vec<String> = streams.iter().filter(|(_, playing)| playing.viewer == viewer).map(|(token, _)| token.clone()).collect();
            tokens.iter().filter_map(|token| streams.remove(token)).collect()
        };
        for playing in gone {
            end(hub, &playing, false);
        }
    }
}

/// Keeps holds going and lets go of what nobody uses, until the hub is dropped.
pub fn start(hub: &Arc<Hub>) {
    let hub: Weak<Hub> = Arc::downgrade(hub);
    std::thread::spawn(move || loop {
        std::thread::sleep(HOLD_EVERY);
        let Some(hub) = hub.upgrade() else { return };
        let watch = &hub.watch;
        let ended: Vec<(String, Arc<Playing>)> = {
            let mut streams = watch.streams.lock().expect("watch");
            let tokens: Vec<String> = streams
                .iter()
                .filter(|(_, playing)| playing.last.lock().expect("watch").elapsed() > PLAYING_LASTS || playing.taken.lock().expect("watch").is_some())
                .map(|(token, _)| token.clone())
                .collect();
            tokens.into_iter().filter_map(|token| streams.remove(&token).map(|playing| (token, playing))).collect()
        };
        for (token, playing) in ended {
            if let Some(device) = playing.taken.lock().expect("watch").clone() {
                watch.taken.lock().expect("watch").insert(token, (device, Instant::now()));
            }
            end(&hub, &playing, false);
        }
        watch.taken.lock().expect("watch").retain(|_, (_, at)| at.elapsed() < Duration::from_secs(10 * 60));
        let playing: Vec<Arc<Playing>> = watch.streams.lock().expect("watch").values().cloned().collect();
        for playing in playing {
            let Some(hold) = &playing.hold else { continue };
            // Only the viewer's own choice takes a connection, never this refresh.
            // No device: the admin closed it (#115).
            match hub.server.web_hold(&hold.id, &playing.viewer, &hold.device, &hold.profile, &hold.account, hold.max, &playing.title, false) {
                HoldAnswer::Taken { device } => *playing.taken.lock().expect("watch") = Some(device),
                HoldAnswer::Closed => *playing.taken.lock().expect("watch") = Some(String::new()),
                _ => {}
            }
        }
        watch.sources.lock().expect("watch").retain(|_, open| open.used.lock().expect("watch").elapsed() < FORGET_AFTER);
    });
}

fn release(hub: &Hub, playing: &Playing) {
    if let Some(hold) = &playing.hold {
        hub.server.web_release(&hold.id);
    }
}

/// Watch's files, streams, and posters, under `/watch`.
pub fn serve(stream: &mut TcpStream, hub: &Hub, request: &Request) {
    if !hub.watch_on {
        return write_reply_secured(stream, 404, "text/html; charset=utf-8", "Cache-Control: no-store\r\n", WATCH_SECURITY, OFF_PAGE.as_bytes());
    }
    if request.method != "GET" && request.method != "HEAD" {
        return write_reply_secured(stream, 400, "text/plain", "", WATCH_SECURITY, b"Bad request");
    }
    // The page's own addresses are relative, so they work under any path a reverse proxy gives it.
    if request.path == "/watch" {
        return write_reply_secured(stream, 301, "text/plain", "Location: watch/\r\n", WATCH_SECURITY, b"");
    }
    let path = request.path.strip_prefix("/watch/").unwrap_or("");
    if let Some(rest) = path.strip_prefix("s/") {
        return serve_stream(stream, hub, request, rest);
    }
    if let Some(rest) = path.strip_prefix("img/") {
        return serve_poster(stream, hub, rest);
    }
    let (content_type, body): (&str, &[u8]) = match path {
        "" | "index.html" => ("text/html; charset=utf-8", PAGE.as_bytes()),
        "watch.js" => ("text/javascript; charset=utf-8", SCRIPT.as_bytes()),
        "watch.css" => ("text/css; charset=utf-8", STYLE.as_bytes()),
        "sw.js" => ("text/javascript; charset=utf-8", WORKER.as_bytes()),
        "hls.min.js" => ("text/javascript; charset=utf-8", HLS.as_bytes()),
        "manifest.webmanifest" => ("application/manifest+json", MANIFEST.as_bytes()),
        "mark.svg" => ("image/svg+xml", MARK.as_bytes()),
        "live.svg" => ("image/svg+xml", LIVE_ICON.as_bytes()),
        "movies.svg" => ("image/svg+xml", MOVIES_ICON.as_bytes()),
        "series.svg" => ("image/svg+xml", SERIES_ICON.as_bytes()),
        "playlist.svg" => ("image/svg+xml", PLAYLIST_ICON.as_bytes()),
        "catchup.svg" => ("image/svg+xml", CATCHUP_ICON.as_bytes()),
        "favourites.svg" => ("image/svg+xml", FAVOURITES_ICON.as_bytes()),
        "icon-180.png" => ("image/png", ICON_180),
        "icon-192.png" => ("image/png", ICON_192),
        "icon-512.png" => ("image/png", ICON_512),
        _ => return write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"Not found"),
    };
    // Checked each time, so a new hub version's page arrives at once.
    write_reply_secured(stream, 200, content_type, "Cache-Control: no-cache\r\n", WATCH_SECURITY, body);
}

/// The recorder's playlist as an iPhone's own player takes it. The recorder keeps 8 seconds
/// behind live (`HOLD-BACK`), which the apps' players accept, but Apple's rules ask at least three
/// target durations, so here the line goes and every player keeps its own distance.
fn for_apple(playlist: &str) -> String {
    playlist.lines().filter(|line| !line.starts_with("#EXT-X-SERVER-CONTROL")).flat_map(|line| [line, "\n"]).collect()
}

fn serve_stream(stream: &mut TcpStream, hub: &Hub, request: &Request, rest: &str) {
    let (token, file) = rest.split_once('/').unwrap_or((rest, ""));
    let Some(playing) = hub.watch.streams.lock().expect("watch").get(token).cloned() else {
        return write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"This has stopped playing.");
    };
    *playing.last.lock().expect("watch") = Instant::now();
    if let Some(recorder) = &playing.recorder {
        return match recorder.read(file) {
            Some((content_type, bytes)) if file == "live.m3u8" => {
                let text = for_apple(&String::from_utf8_lossy(&bytes));
                write_reply_secured(stream, 200, content_type, "Cache-Control: no-store\r\n", WATCH_SECURITY, text.as_bytes())
            }
            Some((content_type, bytes)) => write_reply_secured(stream, 200, content_type, "Cache-Control: no-store\r\n", WATCH_SECURITY, &bytes),
            None => write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"Gone."),
        };
    }
    // p/<signature>/<address in hex>: the stream, or anything its playlists name.
    let mut parts = file.splitn(3, '/');
    let (Some("p"), Some(signature), Some(encoded)) = (parts.next(), parts.next(), parts.next()) else {
        return write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"Not found");
    };
    let Some(address) = unhex(encoded).and_then(|bytes| String::from_utf8(bytes).ok()) else {
        return write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"Not found");
    };
    if hub.watch.sign(token, &address) != signature {
        return write_reply_secured(stream, 403, "text/plain", "", WATCH_SECURITY, b"Not this address.");
    }
    relay(stream, hub, &playing, token, &address, request);
}

/// Fetches an address for the player and passes the answer on, honouring its Range so movies
/// seek. HLS playlists are rewritten so that what they name comes through here too.
fn relay(stream: &mut TcpStream, hub: &Hub, playing: &Playing, token: &str, address: &str, request: &Request) {
    let mut ask = hub.watch.client.get(address).header(reqwest::header::USER_AGENT, &playing.user_agent);
    if let Some(referrer) = &playing.referrer {
        ask = ask.header(reqwest::header::REFERER, referrer);
    }
    if let Some(range) = request.header("range") {
        ask = ask.header(reqwest::header::RANGE, range);
    }
    let mut answer = match ask.send() {
        Ok(answer) => answer,
        Err(_) => return write_reply_secured(stream, 502, "text/plain", "", WATCH_SECURITY, b"The stream did not answer."),
    };
    let status = answer.status();
    let header = |name: reqwest::header::HeaderName| answer.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string);
    let content_type = header(reqwest::header::CONTENT_TYPE).unwrap_or_else(|| "application/octet-stream".into());
    let landed = answer.url().clone();
    let listed = content_type.to_ascii_lowercase().contains("mpegurl") || landed.path().to_ascii_lowercase().ends_with(".m3u8");
    if listed && status.is_success() {
        let text = answer.text().unwrap_or_default();
        if text.trim_start().starts_with("#EXTM3U") {
            let rewritten = rewrite_playlist(&text, &landed, |target| format!("../{}/{}", hub.watch.sign(token, target), hex(target.as_bytes())));
            return write_reply_secured(stream, 200, "application/vnd.apple.mpegurl", "Cache-Control: no-store\r\n", WATCH_SECURITY, rewritten.as_bytes());
        }
        return write_reply_secured(stream, status.as_u16(), &content_type, "Cache-Control: no-store\r\n", WATCH_SECURITY, text.as_bytes());
    }
    let mut extra = String::from("Cache-Control: no-store\r\n");
    for name in [reqwest::header::CONTENT_LENGTH, reqwest::header::CONTENT_RANGE, reqwest::header::ACCEPT_RANGES] {
        if let Some(value) = header(name.clone()) {
            extra.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {content_type}\r\n{extra}{WATCH_SECURITY}Connection: close\r\n\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("OK")
    );
    if stream.write_all(head.as_bytes()).is_err() || request.method == "HEAD" {
        return;
    }
    // Ends when the player hangs up, as when it seeks elsewhere.
    let _ = std::io::copy(&mut answer, stream);
}

/// Points each address in an HLS playlist, and each `URI="..."`, through `link`.
fn rewrite_playlist(text: &str, base: &Url, link: impl Fn(&str) -> String) -> String {
    let through = |target: &str| match base.join(target) {
        Ok(full) if matches!(full.scheme(), "http" | "https") => link(full.as_str()),
        _ => target.to_string(),
    };
    let mut out = String::with_capacity(text.len() * 2);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with('#') {
            out.push_str(&through(line));
        } else if let Some(start) = line.find("URI=\"") {
            let after = &line[start + 5..];
            match after.find('"') {
                Some(end) => out.push_str(&format!("{}URI=\"{}{}", &line[..start], through(&after[..end]), &after[end..])),
                None => out.push_str(line),
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn serve_poster(stream: &mut TcpStream, hub: &Hub, rest: &str) {
    let (signature, encoded) = rest.split_once('/').unwrap_or((rest, ""));
    let Some(address) = unhex(encoded).and_then(|bytes| String::from_utf8(bytes).ok()) else {
        return write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"Not found");
    };
    if hub.watch.sign("img", &address) != signature {
        return write_reply_secured(stream, 403, "text/plain", "", WATCH_SECURITY, b"Not this address.");
    }
    // Some image hosts, such as Wikimedia's, refuse a request that does not name its program.
    let agent = Persisted::default().user_agent;
    let fetched = hub.watch.client.get(&address).header(reqwest::header::USER_AGENT, agent).timeout(Duration::from_secs(20)).send().ok().filter(|answer| answer.status().is_success());
    let Some(answer) = fetched else {
        return write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"No picture.");
    };
    let content_type = answer.headers().get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or("image/jpeg").to_string();
    if !content_type.starts_with("image/") {
        return write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"No picture.");
    }
    match answer.bytes() {
        Ok(bytes) if bytes.len() <= 8 * 1024 * 1024 => write_reply_secured(stream, 200, &content_type, "Cache-Control: private, max-age=86400\r\n", WATCH_SECURITY, &bytes),
        _ => write_reply_secured(stream, 404, "text/plain", "", WATCH_SECURITY, b"No picture."),
    }
}

/// What the page asks, under `/api/watch/`, once logged in.
pub fn api(stream: &mut TcpStream, hub: &Hub, request: &Request, path: &str, who: &Who) {
    if !hub.watch_on {
        return respond(stream, 404, &json!({ "error": "Watch is turned off on this Sync Hub." }));
    }
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    let session = hub.auth.session_key(request).map(|key| hex(&Sha256::digest(key.as_bytes())[..8])).unwrap_or_default();
    let answer = match (request.method.as_str(), path) {
        ("POST", "home") => Ok(home(hub, who, &session)),
        ("POST", "unlock") => return unlock(stream, hub, &session, &body),
        ("POST", "ping") => Ok(ping(hub, &body)),
        ("POST", "stop") => {
            if let Some(playing) = body["token"].as_str().and_then(|token| hub.watch.streams.lock().expect("watch").remove(token)) {
                playing.heard(&body);
                end(hub, &playing, body["ended"].as_bool().unwrap_or(false));
            }
            Ok(json!({ "ok": true }))
        }
        ("POST", action) => match Asked::read(hub, who, &session, &body) {
            Ok(asked) => match action {
                "categories" => asked.categories(),
                "items" => asked.items(),
                "search" => asked.search(),
                "found" => asked.found(),
                "guide" => asked.guide(),
                "details" => asked.details(),
                "favourite" => asked.favourite(),
                "watched" => asked.watched(),
                "play" => asked.play(request),
                _ => Err((404, "Not found.".into())),
            },
            Err(problem) => Err(problem),
        },
        _ => Err((404, "Not found.".into())),
    };
    match answer {
        Ok(value) => respond(stream, 200, &value),
        Err((status, message)) => respond(stream, status, &json!({ "error": message, "locked": status == 423 })),
    }
}

/// The playlists this login may watch: every one of the hub's for the admin, and a profile's
/// own while profiles are on.
fn list_of(hub: &Hub, who: &Who) -> Option<SyncPayload> {
    match who {
        Who::Admin => hub.server.own_list(),
        Who::Profile(id) => hub.server.data().list_for("watch", Some(id)).and_then(|value| serde_json::from_value(value).ok()),
    }
}

fn user_agent(list: &SyncPayload) -> String {
    let given = list.settings.user_agent.trim();
    if given.is_empty() { Persisted::default().user_agent } else { given.to_string() }
}

/// This login's favourites and history: a profile's, which the hub keeps and its devices share,
/// or for the admin, Watch's own.
fn doc_of(hub: &Hub, who: &Who) -> ProfileDoc {
    match who {
        Who::Profile(id) => hub.server.profiles().list.into_iter().find(|profile| &profile.id == id).map(|profile| profile.doc).unwrap_or_default(),
        Who::Admin => hub.watch.admin_doc.lock().expect("watch").clone(),
    }
}

/// One playlist's favourites and history, as a device's settings, to read.
fn settings_of(hub: &Hub, who: &Who, playlist: &str) -> Persisted {
    profiles::as_settings(&doc_of(hub, who), playlist)
}

/// Changes one playlist's favourites or history by a device's rules, and keeps the result.
/// A profile's devices get it at their next check. None when the profile has gone.
fn change<R>(hub: &Hub, who: &Who, playlist: &str, change: impl FnOnce(&mut Persisted) -> R) -> Option<R> {
    match who {
        Who::Profile(id) => {
            let mut outcome = None;
            let _ = hub.server.edit_profiles(|profiles| {
                let profile = profiles.list.iter_mut().find(|profile| &profile.id == id).ok_or("That profile is gone.")?;
                let mut state = profiles::as_settings(&profile.doc, playlist);
                outcome = Some(change(&mut state));
                profile.doc = profiles::from_settings(&state, &profile.doc, now_ms());
                Ok(())
            });
            outcome
        }
        Who::Admin => {
            let mut doc = hub.watch.admin_doc.lock().expect("watch");
            let mut state = profiles::as_settings(&doc, playlist);
            let outcome = change(&mut state);
            *doc = profiles::from_settings(&state, &doc, now_ms());
            if let Ok(text) = serde_json::to_vec(&*doc) {
                let _ = crate::store::write_private(&hub.watch.admin_doc_path, &text);
            }
            Some(outcome)
        }
    }
}

fn home(hub: &Hub, who: &Who, session: &str) -> Value {
    use chrono::Datelike;
    let data = hub.server.data();
    let (name, picture) = match who {
        Who::Admin => (hub.auth.admin_name().unwrap_or_default(), None),
        Who::Profile(id) => data
            .profiles
            .list
            .iter()
            .find(|profile| &profile.id == id)
            .map(|profile| (profile.name.clone(), (!profile.picture.is_empty()).then(|| format!("../api/picture/{}", profile.id))))
            .unwrap_or_default(),
    };
    let list = list_of(hub, who);
    let dates = list.as_ref().map(|list| list.settings.date_format).unwrap_or_default();
    // The hub's own language, which its pages show.
    let language = crate::admin::hub_language(hub);
    // Who else is using each Xtream account, for the red pill the apps show (#57).
    let accounts: Vec<(String, String)> = list
        .iter()
        .flat_map(|list| &list.playlists)
        .filter_map(|playlist| match &playlist.kind {
            PlaylistKind::Xtream(account) => Some((playlist.id.clone(), account_key(account))),
            _ => None,
        })
        .collect();
    let profile = match who {
        Who::Profile(id) => id.clone(),
        Who::Admin => String::new(),
    };
    let uses = if accounts.is_empty() {
        Vec::new()
    } else {
        let asks = accounts.iter().map(|(_, account)| AccountAsk { account: account.clone(), max: 0 }).collect();
        hub.server.web_status(session, &profile, asks)
    };
    let in_use = |id: &str| {
        let account = &accounts.iter().find(|(playlist, _)| playlist == id)?.1;
        let used = uses.iter().find(|used| &used.account == account).filter(|used| !used.holders.is_empty())?;
        Some(json!({
            "users": used.holders.iter().map(holder_label).collect::<Vec<_>>().join(", "),
            "names": used.holders.iter().map(|holder| if holder.user.is_empty() { holder.device.clone() } else { holder.user.clone() }).collect::<Vec<_>>().join(", "),
            "full": used.full_for_me(),
        }))
    };
    let playlists: Vec<Value> = list
        .iter()
        .flat_map(|list| &list.playlists)
        .map(|playlist| json!({ "id": playlist.id, "name": playlist.name, "expires": playlist.expires.as_deref().map(|day| dates.show_in(language, day)), "in_use": in_use(&playlist.id) }))
        .collect();
    let today = chrono::Local::now();
    json!({
        "hub": data.name,
        "version": openiptv_core::about::version_label_in(language),
        "name": name,
        "picture": picture,
        // Everything on the hub's page, not only what a profile may change there (#62).
        "admin": match who {
            Who::Admin => true,
            Who::Profile(id) => data.profiles.list.iter().any(|profile| &profile.id == id && profile.admin),
        },
        "playlists": playlists,
        "clock24": list.as_ref().is_some_and(|list| list.settings.time_format_24h),
        "today": dates.format_in(language, today.year(), today.month(), today.day()),
    })
}

fn unlock(stream: &mut TcpStream, hub: &Hub, session: &str, body: &Value) {
    {
        let tries = hub.watch.wrong_pins.lock().expect("watch");
        if let Some(left) = tries.1.and_then(|until| until.checked_duration_since(Instant::now())) {
            return respond(stream, 429, &json!({ "error": format!("Too many wrong PINs. Wait {} seconds.", left.as_secs() + 1) }));
        }
    }
    let Some(list) = list_of(hub, &Who::Admin) else {
        return respond(stream, 404, &json!({ "error": "This hub has no list." }));
    };
    // The override code that clears a forgotten PIN on a TV does nothing here, since this page
    // cannot change the hub's settings.
    let pin = body["pin"].as_str().unwrap_or("");
    if check_pin(pin, &list.settings.parental_pin_hash) == PinCheck::Correct {
        *hub.watch.wrong_pins.lock().expect("watch") = (0, None);
        hub.watch.unlocked.lock().expect("watch").insert(session.to_string());
        return respond(stream, 200, &json!({ "ok": true }));
    }
    let mut tries = hub.watch.wrong_pins.lock().expect("watch");
    tries.0 += 1;
    if tries.0 >= FREE_PIN_TRIES {
        tries.1 = Some(Instant::now() + PIN_WAIT);
    }
    respond(stream, 403, &json!({ "error": "That PIN is not right." }))
}

fn ping(hub: &Hub, body: &Value) -> Value {
    let token = body["token"].as_str().unwrap_or("");
    if let Some((device, _)) = hub.watch.taken.lock().expect("watch").remove(token) {
        return json!({ "gone": true, "closed": device.is_empty(), "taken": device });
    }
    let Some(playing) = hub.watch.streams.lock().expect("watch").get(token).cloned() else {
        return json!({ "gone": true });
    };
    *playing.last.lock().expect("watch") = Instant::now();
    playing.heard(body);
    // Kept every minute too, so a phone that puts the app away does not lose its place.
    if playing.viewing.as_ref().is_some_and(|viewing| viewing.saved_at.lock().expect("watch").elapsed() >= SAVE_EVERY) {
        record(hub, &playing, false);
    }
    let taken = playing.taken.lock().expect("watch").clone();
    json!({ "ok": true, "closed": taken.as_deref() == Some(""), "taken": taken })
}

/// Saves where a viewing got to, as a device does when its player stops.
fn record(hub: &Hub, playing: &Playing, ended: bool) {
    let Some(viewing) = &playing.viewing else { return };
    let (position, duration) = *playing.position.lock().expect("watch");
    let since = {
        let mut saved_at = viewing.saved_at.lock().expect("watch");
        let since = saved_at.elapsed().as_secs_f64();
        *saved_at = Instant::now();
        since
    };
    change(hub, &viewing.who, &viewing.playlist, |state| {
        match viewing.kind {
            None => state.add_channel_time(&viewing.watch_id, &viewing.title, viewing.poster.clone(), since),
            Some(kind) => {
                let report = PlaybackReport {
                    watch_id: viewing.watch_id.clone(),
                    title: viewing.title.clone(),
                    kind,
                    parent_id: viewing.parent_id.clone(),
                    poster: viewing.poster.clone(),
                    position,
                    duration,
                    ended,
                };
                if state.record_playback(report).is_none() {
                    return;
                }
            }
        }
        state.move_to_recent(&viewing.watch_id);
        for saved in &viewing.saved {
            state.saved_items.retain(|known| known.id != saved.id);
            state.saved_items.push(saved.clone());
        }
        state.prune_saved_items();
    });
}

/// Playing has stopped: what it got to is kept, and its connection let go.
fn end(hub: &Hub, playing: &Playing, ended: bool) {
    record(hub, playing, ended);
    release(hub, playing);
}

/// One question about a playlist, with the rules for this login.
struct Asked<'a> {
    hub: &'a Hub,
    who: &'a Who,
    session: &'a str,
    body: &'a Value,
    list: SyncPayload,
    playlist: String,
    open: Arc<Opened>,
    kind: ItemKind,
    locks: Locks,
}

type Answer = Result<Value, (u16, String)>;

impl<'a> Asked<'a> {
    fn read(hub: &'a Hub, who: &'a Who, session: &'a str, body: &'a Value) -> Result<Self, (u16, String)> {
        let list = list_of(hub, who).ok_or((404, "This hub has no playlists yet.".to_string()))?;
        let playlist = body["playlist"].as_str().unwrap_or("").to_string();
        if !list.playlists.iter().any(|known| known.id == playlist) {
            return Err((404, "That playlist is not on this hub any more.".into()));
        }
        let open = hub.watch.open(hub, &list, &playlist).map_err(|err| (502, err))?;
        let kind = match body["kind"].as_str() {
            Some("movie") => ItemKind::Movie,
            Some("series") => ItemKind::Series,
            _ => ItemKind::Live,
        };
        let locks = Locks::new(hub, who, &list, &playlist, hub.watch.is_unlocked(session));
        Ok(Self { hub, who, session, body, list, playlist, open, kind, locks })
    }

    /// A category the hub hides, or this login's locks leave out.
    fn hides(&self, kind: ItemKind, name: &str) -> bool {
        let prefs = self.list.prefs.get(&self.playlist);
        let order = prefs.map(|prefs| match kind {
            ItemKind::Live => &prefs.live_categories,
            ItemKind::Movie => &prefs.movie_categories,
            ItemKind::Series => &prefs.series_categories,
        });
        order.is_some_and(|order| order.iter().any(|pref| pref.name == name && pref.hidden)) || self.locks.category_hidden(kind, name)
    }

    /// The section's categories in the hub's order, without those it hides.
    fn listed_categories(&self) -> Vec<BrowseCategory> {
        let prefs = self.list.prefs.get(&self.playlist);
        let order = prefs.map(|prefs| match self.kind {
            ItemKind::Live => &prefs.live_categories,
            ItemKind::Movie => &prefs.movie_categories,
            ItemKind::Series => &prefs.series_categories,
        });
        let mut categories = self.open.source.categories(self.kind);
        if let Some(order) = order.filter(|order| !order.is_empty()) {
            let place = |name: &str| order.iter().position(|pref| pref.name == name).unwrap_or(usize::MAX);
            categories.sort_by_key(|category| place(&category.name));
        }
        categories.retain(|category| !self.hides(self.kind, &category.name));
        categories
    }

    fn category(&self) -> Result<BrowseCategory, (u16, String)> {
        let id = self.body["category"].as_str().unwrap_or("");
        let category = self.listed_categories().into_iter().find(|category| category.id == id).ok_or((404, "That category is not here any more.".to_string()))?;
        if self.locks.category_blocked(self.kind, &category.name) {
            return Err((423, "Enter the PIN to open this.".into()));
        }
        Ok(category)
    }

    fn titles(&self, category: &BrowseCategory) -> Result<Vec<CatalogItem>, (u16, String)> {
        let items = self.open.source.items(category).map_err(|err| (502, err.to_string()))?;
        Ok(items.into_iter().filter(|item| !self.locks.hidden(item)).collect())
    }

    /// Saved titles of this section, rebuilt, without those hidden.
    fn rebuilt(&self, saved: Vec<SavedItem>) -> Vec<CatalogItem> {
        saved
            .iter()
            .filter(|saved| saved.kind == self.kind)
            .filter_map(|saved| self.open.source.resolve(saved).map(|mut item| {
                // A panel's title comes back with the saved category, which a list keeps.
                if item.group.is_empty() {
                    item.group = saved.group.clone();
                }
                item
            }))
            .filter(|item| !self.locks.hidden(item) && !self.hides(item.kind, &item.group))
            .collect()
    }

    /// The title the page names by the reference it was given.
    fn item(&self) -> Result<CatalogItem, (u16, String)> {
        let saved = self.hub.watch.unseal(&self.playlist, self.body["ref"].as_str().unwrap_or("")).ok_or((404, "That title is not here any more.".to_string()))?;
        let mut item = self.open.source.resolve(&saved).ok_or((404, "That title is not here any more.".to_string()))?;
        if item.group.is_empty() {
            item.group = saved.group.clone();
        }
        if self.locks.hidden(&item) || self.hides(item.kind, &item.group) {
            return Err((404, "That title is not here any more.".into()));
        }
        if self.locks.blocked(&item) {
            return Err((423, "Enter the PIN to open this.".into()));
        }
        Ok(item)
    }

    /// Titles as the page lists them, each with the reference that names it to the hub.
    fn listed(&self, items: &[CatalogItem]) -> Vec<Value> {
        let state = settings_of(self.hub, self.who, &self.playlist);
        let continuing = state.continuing();
        items
            .iter()
            .map(|item| {
                let blocked = self.locks.blocked(item);
                json!({
                    "ref": self.hub.watch.seal(&self.playlist, &SavedItem::from_item(item)),
                    "id": item.id,
                    "title": item.title,
                    "poster": if blocked { None } else { self.hub.watch.poster(item.poster.as_deref()) },
                    "locked": blocked,
                    "added": item.added,
                    "rating": item.rating,
                    // The panel's or TMDB's, empty while not known yet (#78).
                    "genres": self.hub.watch.genres.genres_of(item).unwrap_or_default(),
                    "favourite": state.is_favorite(&item.id),
                    "continuing": continuing.contains(&item.id),
                })
            })
            .collect()
    }

    fn categories(&self) -> Answer {
        let state = settings_of(self.hub, self.who, &self.playlist);
        let categories: Vec<Value> = self
            .listed_categories()
            .iter()
            .map(|category| json!({ "id": category.id, "name": category.name, "locked": self.locks.category_blocked(self.kind, &category.name) }))
            .collect();
        Ok(json!({
            "categories": categories,
            "favourites": self.rebuilt(state.favorite_items(self.kind)).len(),
            "recent": self.rebuilt(state.recent_items(self.kind)).len(),
        }))
    }

    fn items(&self) -> Answer {
        let items = match self.body["category"].as_str() {
            Some(FAVOURITES) => self.rebuilt(settings_of(self.hub, self.who, &self.playlist).favorite_items(self.kind)),
            Some(RECENT) => self.rebuilt(settings_of(self.hub, self.who, &self.playlist).recent_items(self.kind)),
            _ => {
                let titles = self.titles(&self.category()?)?;
                // A category's movies' genres are asked for as it opens, and the page asks again
                // while some are still to come (#78).
                if self.kind == ItemKind::Movie {
                    self.hub.watch.genres.want(titles.iter());
                }
                titles
            }
        };
        let waiting = if self.kind == ItemKind::Movie { self.hub.watch.genres.waiting() } else { 0 };
        Ok(json!({ "items": self.listed(&items), "genres_waiting": waiting }))
    }

    /// Which sections hold titles matching the text, as Home's search box lists them. The first
    /// search of a panel downloads its whole lists, which the hub keeps until the playlist closes.
    fn search(&self) -> Answer {
        let query = self.body["query"].as_str().unwrap_or("");
        let sections = self.open.source.search_sections(query, |kind, group| self.hides(kind, group)).map_err(|err| (502, err.to_string()))?;
        let sections: Vec<Value> = sections
            .iter()
            .map(|section| json!({ "kind": kind_name(section.kind), "count": section.count }))
            .collect();
        Ok(json!({ "sections": sections }))
    }

    /// One section's titles matching the text, each once.
    fn found(&self) -> Answer {
        let query = self.body["query"].as_str().unwrap_or("");
        let items = self.open.source.search_titles(self.kind, query, None, |kind, group| self.hides(kind, group), 2_000).map_err(|err| (502, err.to_string()))?;
        let items: Vec<CatalogItem> = items.into_iter().filter(|item| !self.locks.hidden(item)).collect();
        Ok(json!({ "items": self.listed(&items) }))
    }

    /// A channel's programmes from now, or for the TV Guide from `from` (seconds) up to `until`.
    fn guide(&self) -> Answer {
        let item = self.item()?;
        let now = chrono::Utc::now().timestamp();
        let from = self.body["from"].as_i64().unwrap_or(now);
        let until = self.body["until"].as_i64();
        let programmes: Vec<Value> = self
            .open
            .source
            .programmes(&item)
            .iter()
            .filter(|programme| programme.stop > from && until.is_none_or(|until| programme.start < until))
            .take(if until.is_some() { 48 } else { 8 })
            .map(|programme| json!({ "start": programme.start, "stop": programme.stop, "title": programme.title, "description": programme.description }))
            .collect();
        Ok(json!({ "programmes": programmes }))
    }

    /// A movie's or series' page: its plot and picture, whether it is a favourite, and where to
    /// carry on, with a series' episodes and which of them are watched.
    fn details(&self) -> Answer {
        let item = self.item()?;
        let state = settings_of(self.hub, self.who, &self.playlist);
        let poster = self.hub.watch.poster(item.poster.as_deref());
        let base = json!({ "title": item.title, "genre": item.group, "poster": poster, "favourite": state.is_favorite(&item.id), "ref": self.body["ref"] });
        let mut answer = base;
        if item.kind == ItemKind::Series {
            let mut details = self.open.source.series(&item).map_err(|err| (502, err.to_string()))?;
            let tmdb_key = self.hub.watch.tmdb_key.lock().expect("watch").clone();
            openiptv_core::series::add_episode_plots(&mut details, &tmdb_key, crate::admin::hub_language(self.hub));
            let codes: Vec<Vec<&str>> = details.seasons.iter().map(|season| season.episodes.iter().map(|episode| episode.code.as_str()).collect()).collect();
            let (season_at, episode_at) = state.first_unfinished(&item.id, &codes);
            let seasons: Vec<Value> = details
                .seasons
                .iter()
                .map(|season| {
                    let episodes: Vec<Value> = season
                        .episodes
                        .iter()
                        .map(|episode| {
                            let resume = state.resumable(&format!("{}|{}", item.id, episode.code)).map(|entry| entry.position_secs);
                            json!({
                                "code": episode.code,
                                "title": episode.title,
                                "duration": episode.duration,
                                "plot": episode.plot,
                                "image": self.hub.watch.poster(episode.image.as_deref()),
                                "watched": state.episode_watched(&item.id, &episode.code) && resume.is_none(),
                                "resume": resume,
                            })
                        })
                        .collect();
                    json!({ "number": season.number, "episodes": episodes })
                })
                .collect();
            answer["plot"] = json!(details.plot);
            answer["facts"] = json!(details.facts);
            if !details.genres.is_empty() {
                answer["genre"] = json!(details.genres.join(", "));
            }
            answer["backdrop"] = json!(self.hub.watch.poster(details.backdrop.as_deref()));
            answer["seasons"] = json!(seasons);
            answer["start"] = json!([season_at, episode_at]);
        } else {
            // A panel gives the plot and cast; an M3U has neither.
            if let Some(genres) = self.hub.watch.genres.genres_of(&item).filter(|genres| !genres.is_empty()) {
                answer["genre"] = json!(genres.join(", "));
            }
            if let Ok(info) = self.open.source.movie_info(&item) {
                answer["plot"] = json!(info.plot);
                answer["facts"] = json!(info.facts);
                if !info.genres.is_empty() {
                    answer["genre"] = json!(info.genres.join(", "));
                }
                answer["cast"] = json!(info.cast);
                answer["backdrop"] = json!(self.hub.watch.poster(info.backdrop.as_deref()));
            }
            answer["resume"] = json!(state.resumable(&item.id).map(|entry| entry.position_secs));
        }
        Ok(answer)
    }

    fn favourite(&self) -> Answer {
        let item = self.item()?;
        let now = change(self.hub, self.who, &self.playlist, |state| state.toggle_favorite(SavedItem::from_item(&item))).ok_or((404, "This profile is gone.".to_string()))?;
        Ok(json!({ "favourite": now }))
    }

    /// Marks a movie, or one episode, watched without playing it, from the resume choice (#66).
    /// That takes it out of Continue Watching. Something already watched stays so.
    fn watched(&self) -> Answer {
        let item = self.item()?;
        let marked = match self.body["episode"].as_str() {
            Some(code) => {
                let details = self.open.source.series(&item).map_err(|err| (502, err.to_string()))?;
                let episodes: Vec<(String, String, Option<String>)> =
                    details.seasons.iter().flat_map(|season| &season.episodes).map(|episode| (episode.code.clone(), episode.title.clone(), episode.image.clone())).collect();
                change(self.hub, self.who, &self.playlist, |state| state.mark_episode_watched(&item.id, &item.title, item.poster.clone(), code, &episodes))
            }
            None => change(self.hub, self.who, &self.playlist, |state| {
                if !state.is_completed(&item.id) {
                    state.toggle_movie_watched(&item.id, &item.title, item.poster.clone());
                }
            }),
        };
        marked.ok_or((404, "This profile is gone.".to_string()))?;
        Ok(json!({ "watched": true }))
    }

    fn play(&self, request: &Request) -> Answer {
        let item = self.item()?;
        let (address, title, viewing) = match self.body["episode"].as_str() {
            Some(code) => {
                let details = self.open.source.series(&item).map_err(|err| (502, err.to_string()))?;
                let episode = details
                    .seasons
                    .iter()
                    .flat_map(|season| &season.episodes)
                    .find(|episode| episode.code == code)
                    .ok_or((404, "That episode is not here any more.".to_string()))?;
                // As a device keeps it: listed under its series, playing from its own file.
                let mut own = item.clone();
                own.id = format!("{}|{code}", item.id);
                own.title = format!("{} - {code}", item.title);
                own.play_url = episode.play_url.clone();
                let viewing = Viewing {
                    who: self.who.clone(),
                    playlist: self.playlist.clone(),
                    watch_id: own.id.clone(),
                    title: openiptv_core::series::episode_label(&item.title, &episode.code, &episode.title),
                    kind: Some(WatchKind::Episode),
                    parent_id: item.id.clone(),
                    poster: episode.image.clone().or_else(|| item.poster.clone()),
                    saved: vec![SavedItem::from_item(&item), SavedItem::from_item(&own)],
                    saved_at: Mutex::new(Instant::now()),
                };
                (episode.play_url.clone(), viewing.title.clone(), Some(viewing))
            }
            None => {
                // A channel that previews by itself is not history, as on a TV; one chosen is.
                let remembered = item.kind != ItemKind::Live || self.body["chosen"].as_bool().unwrap_or(false);
                let viewing = remembered.then(|| Viewing {
                    who: self.who.clone(),
                    playlist: self.playlist.clone(),
                    watch_id: item.id.clone(),
                    title: item.title.clone(),
                    kind: match item.kind {
                        ItemKind::Live => None,
                        ItemKind::Movie => Some(WatchKind::Movie),
                        ItemKind::Series => Some(WatchKind::Series),
                    },
                    parent_id: String::new(),
                    poster: item.poster.clone(),
                    saved: vec![SavedItem::from_item(&item)],
                    saved_at: Mutex::new(Instant::now()),
                });
                (item.play_url.clone(), item.title.clone(), viewing)
            }
        };
        let viewer = format!("web-{}", self.session);
        // One login plays one thing, as one TV does, so its last stream ends here.
        self.hub.watch.stop_viewer(self.hub, &viewer);
        let hold = self.hold(&viewer, &title, request)?;
        let user_agent = item.user_agent.clone().unwrap_or_else(|| user_agent(&self.list));
        let live = item.kind == ItemKind::Live;
        let recorder = if live && recordable(&address) {
            let limits = Limits { max_bytes: RECORDED_BYTES, max_secs: RECORDED_SECS };
            Timeshift::start(&address, Some(&user_agent), item.referrer.as_deref(), &self.hub.watch.recordings, limits).ok()
        } else {
            None
        };
        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let (src, hls) = match &recorder {
            Some(_) => (format!("s/{token}/live.m3u8"), true),
            None => {
                let path = address.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
                (format!("s/{token}/p/{}/{}", self.hub.watch.sign(&token, &address), hex(address.as_bytes())), path.ends_with(".m3u8") || path.ends_with(".m3u"))
            }
        };
        let playing = Playing {
            viewer,
            title: title.clone(),
            user_agent,
            referrer: item.referrer.clone(),
            recorder,
            hold,
            last: Mutex::new(Instant::now()),
            taken: Mutex::new(None),
            viewing,
            position: Mutex::new((0.0, 0.0)),
        };
        let recorded = playing.recorder.is_some();
        self.hub.watch.streams.lock().expect("watch").insert(token.clone(), Arc::new(playing));
        Ok(json!({ "token": token, "src": src, "hls": hls, "live": live, "recorded": recorded, "title": title }))
    }

    /// Asks the hub's own count for a connection, as a TV asks before it plays.
    fn hold(&self, viewer: &str, title: &str, request: &Request) -> Result<Option<Hold>, (u16, String)> {
        let Some(playlist) = self.list.playlists.iter().find(|playlist| playlist.id == self.playlist) else { return Ok(None) };
        let PlaylistKind::Xtream(account) = &playlist.kind else { return Ok(None) };
        let max = self.open.source.connections;
        if max == 0 {
            return Ok(None);
        }
        let profile = match self.who {
            Who::Profile(id) => id.clone(),
            Who::Admin => String::new(),
        };
        let hold = Hold { id: uuid::Uuid::new_v4().simple().to_string(), account: account_key(account), max, profile, device: device_name(request) };
        match self.hub.server.web_hold(&hold.id, viewer, &hold.device, &hold.profile, &hold.account, max, title, true) {
            HoldAnswer::Full { max, holders } => {
                let who: Vec<String> = holders.iter().map(|holder| format!("{} ({})", holder_label(holder), holder.title)).collect();
                Err((409, format!("All {max} connections for this playlist are in use: {}.", who.join(", "))))
            }
            HoldAnswer::Closed => Err((409, "The Sync Hub's admin closed your connection to this playlist.".to_string())),
            _ => Ok(Some(hold)),
        }
    }
}

/// The page's names for the two lists every section starts with.
const FAVOURITES: &str = "@favourites";
const RECENT: &str = "@recent";

fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Live => "live",
        ItemKind::Movie => "movie",
        ItemKind::Series => "series",
    }
}

/// Parental locks, as core's `Locks` has them on a device, from the hub's list.
struct Locks {
    items: HashSet<String>,
    categories: HashSet<String>,
    armed: bool,
    unlocked: bool,
    hides: bool,
}

impl Locks {
    fn new(hub: &Hub, who: &Who, list: &SyncPayload, playlist: &str, unlocked: bool) -> Self {
        let prefs = list.prefs.get(playlist);
        let hides = match who {
            Who::Profile(id) => hub.server.data().profiles.list.iter().any(|profile| &profile.id == id && profile.hide_locked),
            Who::Admin => false,
        };
        Self {
            items: prefs.map(|prefs| prefs.locked_items.iter().cloned().collect()).unwrap_or_default(),
            categories: prefs.map(|prefs| prefs.locked_categories.iter().cloned().collect()).unwrap_or_default(),
            armed: list.settings.parental_enabled && !list.settings.parental_pin_hash.is_empty(),
            unlocked,
            hides,
        }
    }

    fn listed(&self, item: &CatalogItem) -> bool {
        self.items.contains(&item.id) || self.categories.contains(&category_key(item.kind, &item.group))
    }

    fn hidden(&self, item: &CatalogItem) -> bool {
        self.hides && self.armed && self.listed(item)
    }

    fn blocked(&self, item: &CatalogItem) -> bool {
        self.armed && !self.unlocked && self.listed(item)
    }

    fn category_marked(&self, kind: ItemKind, name: &str) -> bool {
        self.armed && self.categories.contains(&category_key(kind, name))
    }

    fn category_hidden(&self, kind: ItemKind, name: &str) -> bool {
        self.hides && self.category_marked(kind, name)
    }

    fn category_blocked(&self, kind: ItemKind, name: &str) -> bool {
        !self.unlocked && self.category_marked(kind, name)
    }
}

/// What the admin page and other devices call this viewer, from the browser's own name.
fn device_name(request: &Request) -> String {
    let agent = request.header("user-agent").unwrap_or("");
    let kind = ["iPhone", "iPad", "Android", "Macintosh", "Windows", "CrOS", "Linux"]
        .iter()
        .find(|name| agent.contains(*name))
        .map(|name| match *name {
            "Macintosh" => "Mac",
            "CrOS" => "Chromebook",
            other => other,
        })
        .unwrap_or("browser");
    format!("Watch on {kind}")
}

fn secret_in(data: &Path) -> Vec<u8> {
    let path = data.join("watch.key");
    if let Some(saved) = std::fs::read_to_string(&path).ok().and_then(|text| unhex(text.trim())).filter(|bytes| bytes.len() == 32) {
        return saved;
    }
    let fresh: Vec<u8> = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()].iter().flat_map(|id| id.as_bytes().to_vec()).collect();
    let _ = crate::store::write_private(&path, hex(&fresh).as_bytes());
    fresh
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_iphone_gets_no_hold_back_shorter_than_apple_allows() {
        let recorded = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:5\n#EXT-X-SERVER-CONTROL:HOLD-BACK=8.0\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2.000,\n0.ts\n";
        let served = super::for_apple(recorded);
        assert!(!served.contains("HOLD-BACK"), "{served}");
        assert!(served.starts_with("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n"), "{served}");
        assert!(served.ends_with("#EXTINF:2.000,\n0.ts\n"), "{served}");
    }

    use super::*;

    #[test]
    fn hex_goes_both_ways() {
        let address = "http://panel.example:8080/live/a/b/1.ts?x=1";
        assert_eq!(unhex(&hex(address.as_bytes())).unwrap(), address.as_bytes());
        assert!(unhex("abc").is_none());
        assert!(unhex("zz").is_none());
    }

    #[test]
    fn a_playlist_names_everything_through_the_hub() {
        let text = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXT-X-MAP:URI=\"https://cdn.example/init.mp4\"\n#EXTINF:6,\nseg1.ts\n\n#EXTINF:6,\n/abs/seg2.ts?t=1\nhttps://other.example/seg3.ts\n";
        let base = Url::parse("http://panel.example/live/chan/index.m3u8").unwrap();
        let out = rewrite_playlist(text, &base, |target| format!("<{target}>"));
        assert!(out.contains("URI=\"<http://panel.example/live/chan/key.bin>\""), "{out}");
        assert!(out.contains("URI=\"<https://cdn.example/init.mp4>\""), "{out}");
        assert!(out.contains("\n<http://panel.example/live/chan/seg1.ts>\n"), "{out}");
        assert!(out.contains("\n<http://panel.example/abs/seg2.ts?t=1>\n"), "{out}");
        assert!(out.contains("\n<https://other.example/seg3.ts>\n"), "{out}");
        assert!(out.starts_with("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,"), "{out}");
    }

    #[test]
    fn a_signature_covers_its_address_and_scope() {
        let data = std::env::temp_dir().join(format!("openiptv-watch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        let watch = Watch::new(&data, true);
        let signed = watch.sign("token", "http://a/1.ts");
        assert_eq!(signed, watch.sign("token", "http://a/1.ts"));
        assert_ne!(signed, watch.sign("token", "http://a/2.ts"));
        assert_ne!(signed, watch.sign("other", "http://a/1.ts"));
        // The key is kept, so posters' addresses last over a restart.
        assert_eq!(Watch::new(&data, true).sign("token", "http://a/1.ts"), signed);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn devices_are_named_from_the_browser() {
        let request = |agent: &str| Request { method: "GET".into(), path: "/".into(), headers: [("user-agent".to_string(), agent.to_string())].into(), body: Vec::new() };
        assert_eq!(device_name(&request("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)")), "Watch on iPhone");
        assert_eq!(device_name(&request("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")), "Watch on Windows");
        assert_eq!(device_name(&request("curl/8")), "Watch on browser");
    }
}
