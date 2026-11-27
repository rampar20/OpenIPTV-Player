//! A backup of this device's own playlists, favourites, history, locks, and settings, in one file
//! sealed with a password the viewer chooses, for a device without a Sync Hub to keep them over a
//! reinstall. The file holds logins, so all of it is sealed, not only the secrets.
//!
//! A Sync Hub's playlists and the pairing itself are left out: the hub sends its playlists again,
//! and a restored device keeps whatever pairing it has.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use serde::{Deserialize, Serialize};

use crate::settings::Persisted;
use crate::sync::crypto;

/// What a backup file starts with, so another file is told apart from a wrong password.
const FORMAT: &str = "openiptv-backup";
const FORMAT_VERSION: u32 = 1;
const CONTEXT: &str = "openiptv-backup-v1";
const SALT_BYTES: usize = 16;
/// The file name's ending.
pub const EXTENSION: &str = "openiptv";
/// The largest file taken back: far more than settings with full histories need.
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackupError {
    #[error("That is not an OpenIPTV backup.")]
    NotABackup,
    #[error("That backup was made by a newer version of OpenIPTV. Update this app first.")]
    TooNew,
    #[error("The password is not right.")]
    WrongPassword,
    #[error("{0}")]
    Password(&'static str),
}

/// The outside of a backup file. Only `created` and `app` can be read without the password.
#[derive(Serialize, Deserialize)]
struct BackupFile {
    format: String,
    version: u32,
    /// The app's version that made it.
    app: String,
    /// Seconds since 1970, UTC.
    created: i64,
    salt: String,
    sealed: String,
}

/// What can be told about a backup before its password is entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    pub app: String,
    /// Seconds since 1970, UTC.
    pub created: i64,
    /// The day it was made, as `YYYY-MM-DD` in UTC, for `DateFormat::show`.
    pub created_day: String,
}

/// Why a password cannot seal a backup. None when it can.
pub fn password_problem(password: &str) -> Option<&'static str> {
    if password.chars().count() < 6 {
        Some("Choose a password of at least 6 characters.")
    } else {
        None
    }
}

/// A file name for a backup made on `day`, `YYYY-MM-DD`.
pub fn file_name(day: &str) -> String {
    format!("OpenIPTV-backup-{day}.{EXTENSION}")
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

fn day_of(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0).map(|time| time.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// Today's date in UTC, `YYYY-MM-DD`, for a file name.
pub fn today() -> String {
    day_of(now_secs())
}

fn key_for(password: &str, salt: &[u8]) -> Option<Vec<u8>> {
    let mut key = vec![0u8; crypto::KEY_BYTES];
    Argon2::default().hash_password_into(password.as_bytes(), salt, &mut key).ok()?;
    Some(key)
}

/// Puts the open playlist's favourites, history, locks, and categories with the others', so
/// every playlist's data is in `playlist_data` and none is at the top.
fn set_aside_open_data(state: &mut Persisted) {
    const NOBODY: &str = "\u{0}backup";
    state.switch_playlist_data(NOBODY);
    state.playlist_data.remove(NOBODY);
    state.data_owner = None;
}

/// This device's own part of `state`: its playlists and their data, and its settings, without
/// the hub's playlists or the pairing.
fn own_part(state: &Persisted) -> Persisted {
    let mut own = state.clone();
    let active_id = own.playlists.get(own.active_playlist).map(|playlist| playlist.id.clone());
    set_aside_open_data(&mut own);
    let from_hub: Vec<String> =
        own.playlists.iter().filter(|playlist| state.playlist_from_hub(&playlist.id)).map(|playlist| playlist.id.clone()).collect();
    own.playlists.retain(|playlist| !from_hub.contains(&playlist.id));
    own.playlist_data.retain(|id, _| !from_hub.contains(id));
    own.active_playlist = active_id.and_then(|id| own.playlists.iter().position(|playlist| playlist.id == id)).unwrap_or(0);
    own.sync = Default::default();
    own
}

/// Seals this device's own part of `state` with `password`. Slow on purpose, as the password is
/// stretched: run it away from the screen's thread.
pub fn export(state: &Persisted, password: &str) -> Result<Vec<u8>, BackupError> {
    if let Some(problem) = password_problem(password) {
        return Err(BackupError::Password(problem));
    }
    let plain = serde_json::to_vec(&own_part(state)).expect("settings always serialize");
    let mut salt = [0u8; SALT_BYTES];
    getrandom_fill(&mut salt);
    let key = key_for(password, &salt).ok_or(BackupError::Password("That password could not be used."))?;
    let file = BackupFile {
        format: FORMAT.into(),
        version: FORMAT_VERSION,
        app: crate::about::VERSION.into(),
        created: now_secs(),
        salt: crypto::encode(&salt),
        sealed: crypto::encode(&crypto::seal(&key, CONTEXT, &plain)),
    };
    Ok(serde_json::to_vec_pretty(&file).expect("a backup always serializes"))
}

fn getrandom_fill(bytes: &mut [u8]) {
    use chacha20poly1305::aead::rand_core::RngCore;
    chacha20poly1305::aead::OsRng.fill_bytes(bytes);
}

fn read_file(bytes: &[u8]) -> Result<BackupFile, BackupError> {
    let file: BackupFile = serde_json::from_slice(bytes).map_err(|_| BackupError::NotABackup)?;
    if file.format != FORMAT {
        return Err(BackupError::NotABackup);
    }
    if file.version > FORMAT_VERSION {
        return Err(BackupError::TooNew);
    }
    Ok(file)
}

/// When and by what a backup was made, without its password.
pub fn peek(bytes: &[u8]) -> Result<BackupInfo, BackupError> {
    let file = read_file(bytes)?;
    Ok(BackupInfo { created_day: day_of(file.created), app: file.app, created: file.created })
}

/// The settings `current` becomes with the backup in `bytes`: the backup's playlists, their
/// data, and its settings, with this device's pairing, and the hub's playlists it has now, kept.
/// Slow, as `export` is.
pub fn restore(current: &Persisted, bytes: &[u8], password: &str) -> Result<Persisted, BackupError> {
    let file = read_file(bytes)?;
    let salt = crypto::decode(&file.salt).ok_or(BackupError::NotABackup)?;
    let sealed = crypto::decode(&file.sealed).ok_or(BackupError::NotABackup)?;
    let key = key_for(password, &salt).ok_or(BackupError::WrongPassword)?;
    let plain = crypto::open(&key, CONTEXT, &sealed).ok_or(BackupError::WrongPassword)?;
    let mut restored: Persisted = serde_json::from_slice(&plain).map_err(|_| BackupError::NotABackup)?;
    let active_id = restored.playlists.get(restored.active_playlist).map(|playlist| playlist.id.clone());

    let mut now = current.clone();
    let open_id = now.playlists.get(now.active_playlist).map(|playlist| playlist.id.clone());
    let hub_open = open_id.as_deref().is_some_and(|id| current.playlist_from_hub(id));
    set_aside_open_data(&mut now);
    for playlist in now.playlists.iter().filter(|playlist| current.playlist_from_hub(&playlist.id)) {
        if restored.playlists.iter().any(|known| known.id == playlist.id) {
            continue;
        }
        restored.playlists.push(playlist.clone());
        if let Some(data) = now.playlist_data.remove(&playlist.id) {
            restored.playlist_data.insert(playlist.id.clone(), data);
        }
    }
    restored.sync = now.sync;
    // A hub's playlist open here stays open. Otherwise open what the backup had open.
    let open = if hub_open { open_id } else { active_id.or(open_id) };
    restored.active_playlist = open.and_then(|id| restored.playlists.iter().position(|playlist| playlist.id == id)).unwrap_or(0);
    restored.data_owner = None;
    if let Some(id) = restored.playlists.get(restored.active_playlist).map(|playlist| playlist.id.clone()) {
        restored.switch_playlist_data(&id);
    }
    Ok(restored)
}

/// An address on this network that other devices can reach this one at, found without sending
/// anything. None without a network.
pub fn local_address() -> Option<std::net::IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}

/// A small web page on this network, for a device without files of its own to reach, such as a
/// TV: a phone or computer opens it to save the backup, or to send one back. Its address has a
/// random part, so only someone shown it finds it. It stops when dropped.
pub struct BackupShare {
    port: u16,
    path: String,
    shared: Arc<ShareState>,
}

#[derive(Default)]
struct ShareState {
    stop: AtomicBool,
    /// The backup to hand out, with its file name.
    offered: Mutex<Option<(String, Vec<u8>)>>,
    /// The last backup sent to this device from the page.
    received: Mutex<Option<Vec<u8>>>,
}

impl BackupShare {
    pub fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], 0)))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let path = crypto::new_token().chars().filter(char::is_ascii_alphanumeric).collect::<String>();
        let shared = Arc::new(ShareState::default());
        let serving = Arc::clone(&shared);
        let prefix = format!("/{path}");
        std::thread::spawn(move || {
            while !serving.stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = Arc::clone(&serving);
                        let prefix = prefix.clone();
                        std::thread::spawn(move || {
                            let _ = answer(stream, &prefix, &state);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(150)),
                }
            }
        });
        Ok(Self { port, path, shared })
    }

    /// The page's address, for the screen to show. None without a network.
    pub fn url(&self) -> Option<String> {
        local_address().map(|address| format!("http://{address}:{}/{}/", self.port, self.path))
    }

    /// Hands out this backup from now on.
    pub fn offer(&self, file_name: String, bytes: Vec<u8>) {
        *self.shared.offered.lock().expect("backup share") = Some((file_name, bytes));
    }

    /// A backup sent from the page since the last call.
    pub fn take_received(&self) -> Option<Vec<u8>> {
        self.shared.received.lock().expect("backup share").take()
    }
}

impl Drop for BackupShare {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn answer(stream: TcpStream, prefix: &str, state: &ShareState) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut out = stream;
    let rest = target.strip_prefix(prefix);
    match (method, rest) {
        ("GET", Some("/" | "")) => reply(&mut out, "200 OK", "text/html; charset=utf-8", None, PAGE.as_bytes()),
        ("GET", Some("/file")) => match state.offered.lock().expect("backup share").clone() {
            Some((name, bytes)) => reply(&mut out, "200 OK", "application/octet-stream", Some(&name), &bytes),
            None => reply(&mut out, "404 Not Found", "text/plain; charset=utf-8", None, NO_BACKUP_YET.as_bytes()),
        },
        ("POST", Some("/restore")) => {
            if length == 0 || length > MAX_FILE_BYTES {
                return reply(&mut out, "413 Payload Too Large", "text/plain; charset=utf-8", None, b"That file is not a backup.");
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body)?;
            if peek(&body).is_err() {
                return reply(&mut out, "400 Bad Request", "text/plain; charset=utf-8", None, b"That file is not an OpenIPTV backup.");
            }
            *state.received.lock().expect("backup share") = Some(body);
            reply(&mut out, "200 OK", "text/plain; charset=utf-8", None, b"Sent. Enter its password in OpenIPTV to restore it.")
        }
        _ => reply(&mut out, "404 Not Found", "text/plain; charset=utf-8", None, b"Not found."),
    }
}

fn reply(out: &mut TcpStream, status: &str, kind: &str, download: Option<&str>, body: &[u8]) -> std::io::Result<()> {
    let disposition = download.map(|name| format!("Content-Disposition: attachment; filename=\"{name}\"\r\n")).unwrap_or_default();
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{disposition}Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    out.write_all(body)?;
    out.flush()
}

const NO_BACKUP_YET: &str = "There is no backup yet. Make one in OpenIPTV first, then try again.";

/// The page a phone or computer sees. It sends a chosen file as the request's body.
const PAGE: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>OpenIPTV Backup</title>
<style>
:root { color-scheme: dark; }
body { margin: 0; background: #0b1220; color: #e8eef7; font: 16px/1.5 system-ui, sans-serif; }
main { max-width: 520px; margin: 0 auto; padding: 32px 16px; }
h1 { font-size: 24px; margin: 0 0 4px; }
h2 { font-size: 18px; margin: 28px 0 8px; }
p { color: #9fb0c7; margin: 0 0 12px; }
a.button, button { display: inline-block; background: #00807f; color: #fff; border: 0; border-radius: 8px; padding: 10px 18px; font: inherit; text-decoration: none; cursor: pointer; }
input[type=file] { display: block; margin: 0 0 12px; color: #e8eef7; }
#said { margin-top: 12px; color: #e8eef7; }
</style></head>
<body><main>
<h1>OpenIPTV Backup</h1>
<p>This page comes from OpenIPTV on your TV, phone, or tablet, and works only while its Backup page is open.</p>
<h2>Save the backup</h2>
<p>Make the backup in OpenIPTV, then save it here. Keep it somewhere safe: it holds your playlists' logins, sealed with the password you chose.</p>
<a class="button" href="file">Save Backup</a>
<h2>Restore a backup</h2>
<p>Choose a backup file and send it to OpenIPTV, then enter its password there.</p>
<input id="file" type="file" accept=".openiptv">
<button id="send" type="button">Send to OpenIPTV</button>
<p id="said"></p>
</main>
<script>
document.getElementById("send").addEventListener("click", async () => {
  const said = document.getElementById("said");
  const file = document.getElementById("file").files[0];
  if (!file) { said.textContent = "Choose a backup file first."; return; }
  said.textContent = "Sending...";
  try {
    const reply = await fetch("restore", { method: "POST", body: file });
    said.textContent = await reply.text();
  } catch (error) {
    said.textContent = "OpenIPTV did not answer. Is its Backup page still open?";
  }
});
</script>
</body></html>
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist::{PlaylistKind, SavedPlaylist};
    use crate::settings::{SyncClientState, SyncRole};
    use crate::xtream::XtreamAccount;

    fn panel(id: &str, password: &str) -> SavedPlaylist {
        SavedPlaylist {
            id: id.into(),
            name: id.into(),
            kind: PlaylistKind::Xtream(XtreamAccount { base_url: "http://panel".into(), username: "user".into(), password: password.into() }),
            expires: None,
            epg_url: String::new(),
        }
    }

    fn device() -> Persisted {
        let mut state = Persisted { playlists: vec![panel("mine", "secret1"), panel("hub", "hubsecret")], ..Persisted::default() };
        state.sync.role = SyncRole::Client;
        state.sync.client = Some(SyncClientState { synced_ids: vec!["hub".into()], key: "pairing-key".into(), ..SyncClientState::default() });
        state.active_playlist = 0;
        state.switch_playlist_data("mine");
        state.favorite_ids = vec!["vod-1".into()];
        state.time_format_24h = true;
        state
    }

    #[test]
    fn a_backup_restores_this_devices_own_part_and_keeps_the_pairing() {
        let before = device();
        let file = export(&before, "correct horse").expect("export");
        let text = String::from_utf8_lossy(&file);
        assert!(!text.contains("secret1") && !text.contains("vod-1"), "everything is sealed");
        assert_eq!(peek(&file).expect("peek").app, crate::about::VERSION);

        // Another device, paired elsewhere, with nothing of its own.
        let mut other = Persisted { playlists: vec![panel("hub2", "x")], ..Persisted::default() };
        other.sync.role = SyncRole::Client;
        other.sync.client = Some(SyncClientState { synced_ids: vec!["hub2".into()], key: "other-key".into(), ..SyncClientState::default() });
        other.switch_playlist_data("hub2");
        other.favorite_ids = vec!["live-9".into()];

        let restored = restore(&other, &file, "correct horse").expect("restore");
        let ids: Vec<&str> = restored.playlists.iter().map(|playlist| playlist.id.as_str()).collect();
        assert_eq!(ids, ["mine", "hub2"], "the backup's own playlist, and this device's hub playlist, not the old hub's");
        // The hub's playlist open here stays open, with its own favourites.
        assert_eq!(restored.active_playlist, 1);
        assert_eq!(restored.favorite_ids, ["live-9"]);
        assert_eq!(restored.playlist_data.get("mine").map(|data| data.favorite_ids.clone()), Some(vec!["vod-1".to_string()]));
        assert!(restored.time_format_24h);
        assert_eq!(restored.sync.client.as_ref().map(|client| client.key.as_str()), Some("other-key"));

        // A new install opens what the backup had open.
        let fresh = restore(&Persisted::default(), &file, "correct horse").expect("restore");
        assert_eq!(fresh.playlists.len(), 1);
        assert_eq!(fresh.favorite_ids, ["vod-1"]);
        assert!(fresh.sync.client.is_none());
        match &restored.playlists[0].kind {
            PlaylistKind::Xtream(account) => assert_eq!(account.password, "secret1"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_wrong_password_or_another_file_is_refused() {
        let file = export(&device(), "correct horse").expect("export");
        assert_eq!(restore(&Persisted::default(), &file, "wrong horse").err(), Some(BackupError::WrongPassword));
        assert_eq!(restore(&Persisted::default(), b"{\"hello\":1}", "x").err(), Some(BackupError::NotABackup));
        assert_eq!(peek(b"not json").err(), Some(BackupError::NotABackup));
        assert!(matches!(export(&device(), "short"), Err(BackupError::Password(_))));
    }

    #[test]
    fn the_page_hands_out_the_backup_and_takes_one_back() {
        let share = BackupShare::start().expect("start");
        let base = format!("http://127.0.0.1:{}/{}/", share.port, share.path);
        let client = reqwest::blocking::Client::new();
        assert!(client.get(&base).send().expect("page").text().expect("text").contains("OpenIPTV Backup"));
        assert_eq!(client.get(format!("{base}file")).send().expect("none").status(), 404);
        let file = export(&device(), "correct horse").expect("export");
        share.offer(file_name("2026-11-10"), file.clone());
        let saved = client.get(format!("{base}file")).send().expect("file");
        assert!(saved.headers()["content-disposition"].to_str().unwrap().contains("OpenIPTV-backup-2026-11-10.openiptv"));
        assert_eq!(saved.bytes().expect("bytes").to_vec(), file);
        assert_eq!(client.post(format!("{base}restore")).body("nonsense").send().expect("bad").status(), 400);
        assert_eq!(client.post(format!("{base}restore")).body(file.clone()).send().expect("good").status(), 200);
        assert_eq!(share.take_received(), Some(file));
        assert_eq!(share.take_received(), None);
        assert_eq!(client.get(format!("http://127.0.0.1:{}/wrong/", share.port)).send().expect("other").status(), 404);
    }
}
