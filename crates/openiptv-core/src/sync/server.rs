//! The Sync Hub's protocol: a small HTTP service that holds one list of playlists and settings
//! for its clients, edited on the hub's admin page. Everything but `/v1/info` and pairing is
//! encrypted for the one device asking. `openiptv-sync-hub` runs this, and saves what it
//! reports. See docs/SYNC_HUB.md.
//!
//! A desktop could once be a hub's Primary, pushing its own settings. Hubs from then drop that
//! Primary and what it sent when they start, and refuse a desktop that still tries.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::crypto;
use super::hub_files;
use super::hub_list::new_list;
use super::profiles::{self, ProfileDoc, ProfileSummary, ProfileSync};
use super::streams::{Holds, StreamOp, StreamRequest};
use super::{ServerInfo, SyncPayload, NO_PRIMARY, PROTOCOL_VERSION};
use crate::error::{Error, Result};

/// How long an access token works once it is generated. Long enough to walk to a TV.
const TOKEN_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Wrong tries before the token changes, so someone watching the screen is not racing a guesser.
const TOKEN_ATTEMPTS: u32 = 5;
/// Tries before the token stops working. Each try is one guess at eight digits, so this makes
/// a guess about one in seven million likely.
const WINDOW_ATTEMPTS: u32 = 15;
const PENDING_LIFETIME: Duration = Duration::from_secs(30);
/// Signing in with a login's password: tries for one name within this time...
const SIGN_IN_WINDOW: Duration = Duration::from_secs(15 * 60);
/// ...before that name must wait out the rest of it.
const SIGN_IN_TRIES: u32 = 10;
const NONCE_LIFETIME: Duration = Duration::from_secs(30);
/// Unused nonces a device may have at once.
const MAX_NONCES: usize = 4;
const MAX_CONNECTIONS: usize = 16;
const MAX_HEAD: usize = 8 * 1024;
/// The largest command a device may send. A profile's favourites and history are the largest.
const MAX_BODY: usize = 8 * 1024 * 1024;

pub(super) const CONTEXT_PAIR: &str = "openiptv-sync-pair";
pub(super) const CONTEXT_CONFIRM: &str = "openiptv-sync-confirm";
pub(super) const CONFIRM_TEXT: &[u8] = b"paired";

pub(super) fn config_context(device_id: &str) -> String {
    format!("openiptv-sync-config:{device_id}")
}

pub(super) fn command_context(device_id: &str) -> String {
    format!("openiptv-sync-command:{device_id}")
}

/// What the hub seals its answer to a command with, when it has more to say than yes.
pub(super) fn reply_context(device_id: &str) -> String {
    format!("openiptv-sync-reply:{device_id}")
}

/// What a device pairs with the hub to be. Only older desktops ask to be Primary, and are refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PairRole {
    Primary,
    Client,
}

#[derive(Serialize, Deserialize)]
pub(super) struct PairRequest {
    pub device_name: String,
    pub role: PairRole,
    pub message: String,
    /// Signing in: the login whose password the exchange used, instead of an access token. A
    /// profile's name pairs the device as that profile, and the admin's as a plain device.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub login: String,
}

/// Asks for what a device needs to work out a login's secret. See `crypto::sign_in_setting`.
#[derive(Serialize, Deserialize)]
pub(super) struct SignInRequest {
    pub login: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SignInReply {
    pub setting: String,
}

/// The answer to a pairing's confirmation.
#[derive(Serialize, Deserialize)]
pub(super) struct ConfirmReply {
    pub ok: bool,
    /// The profile a device signed in as. Empty for one paired with a token or the admin's login.
    #[serde(default)]
    pub profile: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct PairReply {
    pub pair_id: String,
    pub device_id: String,
    pub server_id: String,
    pub server_name: String,
    pub message: String,
    pub sealed_key: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct ConfirmRequest {
    pub pair_id: String,
    pub proof: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct NonceReply {
    pub nonce: String,
}

/// What a device asks of the hub. It is sealed with the device's key and carries a nonce the
/// hub just gave out, so nobody can send it again from captured traffic. A replayed `leave`
/// would otherwise wipe the hub.
#[derive(Serialize, Deserialize)]
pub(super) struct Command<T> {
    pub nonce: String,
    pub action: CommandAction,
    pub payload: Option<T>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CommandAction {
    /// Sent only by older desktops that were a Primary. Always refused.
    Push,
    Leave,
    /// Sends a profile's changes, with a `ProfileSync`, and gets the merged profile back.
    Profile,
    /// Holds or releases one of an account's connections, with a `StreamRequest`.
    Stream,
    /// The device's name changed (#100), with `{ "name": ... }`. Older hubs refuse it.
    Rename,
}

/// What `GET /v1/config` holds, once opened. All empty while the hub has no list. The names are
/// from when a Primary's settings came here too, and stay so that older apps can still read it:
/// `primary_id` and `primary_name` are the hub's own.
#[derive(Serialize, Deserialize)]
pub(super) struct HubAnswer<T> {
    pub primary_id: String,
    pub primary_name: String,
    pub payload: Option<T>,
    /// The hub's profiles, while it has them turned on. Older apps never read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<Vec<ProfileSummary>>,
}

/// A device paired with the hub. `key` never leaves the hub except to that device, once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubDevice {
    pub id: String,
    pub name: String,
    pub key: String,
    pub paired_at: u64,
    #[serde(default)]
    pub last_seen: u64,
    /// The profile this device signed in as, which it always is. Empty for one paired with an
    /// access token, which shows the profile list instead. Removing the profile removes it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    /// The PC running this hub in its desktop app, which follows it as any device does (#83).
    /// It stays while the hub runs: the admin page cannot remove it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host: bool,
}

/// What a PC running a hub needs to follow it: see `HubServer::host_device`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostLink {
    pub server_id: String,
    pub server_name: String,
    pub device_id: String,
    pub key: String,
    /// The hub took this PC in just now, rather than knowing it already.
    #[serde(default)]
    pub new: bool,
}

/// The hub's list, which devices follow. Kept as plain JSON, so an older hub can hold what a
/// newer admin page writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HubConfig {
    pub payload: serde_json::Value,
    /// When the list last changed.
    pub pushed_at: u64,
}

/// A person's profile on the hub. Their password is for the hub's page, and their PIN for
/// devices. Both are hashes, and either may be empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubProfile {
    pub id: String,
    pub name: String,
    pub password_hash: String,
    pub pin_hash: String,
    /// A small square picture in base64, or empty. See `profiles::picture_problem`.
    pub picture: String,
    /// See `ProfileSummary::hide_locked`.
    pub hide_locked: bool,
    /// Logged in to the hub's page, this profile may do everything the admin's login does
    /// (#62). Any other profile sees the page without changing it, but may pair a device, add a
    /// playlist, and edit or remove the playlists it added.
    pub admin: bool,
    pub doc: ProfileDoc,
}

impl HubProfile {
    pub fn summary(&self) -> ProfileSummary {
        ProfileSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            pin_hash: self.pin_hash.clone(),
            picture: self.picture.clone(),
            hide_locked: self.hide_locked,
        }
    }
}

/// Profiles stay when they are turned off, and come back when they are turned on again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubProfiles {
    pub enabled: bool,
    pub list: Vec<HubProfile>,
}

/// All a hub has to remember. `openiptv-sync-hub` saves it each time it changes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubData {
    pub hub_id: String,
    pub name: String,
    /// Read from a hub that had a Primary, and never written. See `drop_primary`.
    #[serde(skip_serializing)]
    pub primary: Option<HubDevice>,
    pub clients: Vec<HubDevice>,
    pub config: Option<HubConfig>,
    /// By playlist id, the paired devices that may not have it. Every other device does,
    /// including one paired later, so a new device gets every playlist unless left out.
    pub left_out: BTreeMap<String, Vec<String>>,
    /// By playlist id, the profiles that may not have it, used instead of `left_out` while
    /// profiles are on. A profile added later gets every playlist unless left out.
    pub profile_left_out: BTreeMap<String, Vec<String>>,
    pub profiles: HubProfiles,
    /// By playlist id, the profile that added it on the hub's page, which may edit and remove
    /// it without being an admin (#62). Playlists the admin added are not listed.
    pub added_by: BTreeMap<String, String>,
}

impl HubData {
    /// The list as this device may have it: without the playlists it is left out of. While
    /// profiles are on, that is decided by the profile open on the device (`profile`), and a
    /// device with none open, or one the hub does not know, gets only what every profile has.
    pub fn list_for(&self, device_id: &str, profile: Option<&str>) -> Option<serde_json::Value> {
        let mut payload = self.config.as_ref()?.payload.clone();
        let by_profile = self.profiles.enabled && !self.profiles.list.is_empty();
        let profile = profile.filter(|id| self.profiles.list.iter().any(|known| known.id == *id));
        let hidden: Vec<&str> = if by_profile {
            self.profile_left_out
                .iter()
                .filter(|(_, profiles)| match profile {
                    Some(id) => profiles.iter().any(|left| left == id),
                    None => !profiles.is_empty(),
                })
                .map(|(playlist, _)| playlist.as_str())
                .collect()
        } else {
            self.left_out
                .iter()
                .filter(|(_, devices)| devices.iter().any(|device| device == device_id))
                .map(|(playlist, _)| playlist.as_str())
                .collect()
        };
        if hidden.is_empty() {
            return Some(payload);
        }
        if let Some(playlists) = payload.get_mut("playlists").and_then(serde_json::Value::as_array_mut) {
            playlists.retain(|playlist| !playlist.get("id").and_then(serde_json::Value::as_str).is_some_and(|id| hidden.contains(&id)));
        }
        if let Some(prefs) = payload.get_mut("prefs").and_then(serde_json::Value::as_object_mut) {
            prefs.retain(|id, _| !hidden.contains(&id.as_str()));
        }
        Some(payload)
    }

    /// Forgets devices and playlists that are gone, so nothing stale is kept.
    fn tidy_left_out(&mut self) {
        let clients: Vec<String> = self.clients.iter().map(|device| device.id.clone()).collect();
        let playlists: Vec<String> = self
            .config
            .as_ref()
            .and_then(|config| config.payload.get("playlists"))
            .and_then(serde_json::Value::as_array)
            .map(|list| list.iter().filter_map(|playlist| playlist.get("id")?.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        self.left_out.retain(|playlist, devices| {
            devices.retain(|device| clients.contains(device));
            playlists.contains(playlist) && !devices.is_empty()
        });
        let profiles: Vec<String> = self.profiles.list.iter().map(|profile| profile.id.clone()).collect();
        self.profile_left_out.retain(|playlist, left| {
            left.retain(|profile| profiles.contains(profile));
            playlists.contains(playlist) && !left.is_empty()
        });
        self.added_by.retain(|playlist, profile| playlists.contains(playlist) && profiles.contains(profile));
    }
    /// A hub that had a Primary forgets it and everything it sent, and starts with an empty list
    /// for its admin page. Clients stay paired, keep their copies, and find nothing to follow
    /// until the admin adds playlists. True when this changed anything.
    pub fn drop_primary(&mut self) -> bool {
        if self.primary.take().is_none() {
            return false;
        }
        self.config = None;
        true
    }
}

struct TokenWindow {
    token: String,
    until: Instant,
    failures: u32,
    tries_left: u32,
}

struct Pending {
    device_id: String,
    device_name: String,
    device_key: Vec<u8>,
    until: Instant,
    /// The profile it signs in as, and the login it used, for a device signing in.
    profile: String,
    login: String,
}

/// Called with the new state before the device is answered, so what a device was told
/// happened has been saved.
type OnChange = Box<dyn Fn(&HubData) + Send + Sync>;

struct Shared {
    data: HubData,
    window: Option<TokenWindow>,
    pending: HashMap<String, Pending>,
    /// Each device's unused nonces. A few at once, as a device can send a profile and say what
    /// it plays at the same moment.
    nonces: HashMap<String, Vec<(String, Instant)>>,
    /// Who plays what from which account. In memory only.
    holds: Holds,
    on_change: OnChange,
    /// Where uploaded M3U files are, for devices to download. None serves no files.
    files: Option<std::path::PathBuf>,
    /// The newest TV build this hub holds, and its file, for paired devices to update from.
    update: Option<(crate::update::AppUpdate, std::path::PathBuf)>,
    /// Told when a device asks whether there is an update, so the hub can look for one.
    update_asked: Option<std::sync::mpsc::SyncSender<()>>,
    /// The admin's username and password hash, which may sign a device in as well.
    admin_sign_in: Option<(String, String)>,
    /// Each login's sign-in tries, and when they started counting.
    sign_in_tries: HashMap<String, (u32, Instant)>,
    /// Makes the settings for logins that do not exist, so they cannot be told apart.
    decoy_seed: Vec<u8>,
}

impl Shared {
    /// The window, unless it has run out.
    fn window(&mut self) -> Option<&mut TokenWindow> {
        if self.window.as_ref().is_some_and(|window| window.until <= Instant::now()) {
            self.window = None;
        }
        self.window.as_mut()
    }

    fn changed(&self) {
        (self.on_change)(&self.data);
    }

    fn device_key(&self, id: &str) -> Option<Vec<u8>> {
        self.data.clients.iter().find(|device| device.id == id).and_then(|device| crypto::decode(&device.key))
    }

    /// The saved hash for a login, and the profile it signs in as: a profile's name while profiles
    /// are on, else the admin's. Names are matched ignoring case and spaces at the ends.
    fn sign_in_login(&self, login: &str) -> Option<(String, String)> {
        let name = login.trim();
        if name.is_empty() {
            return None;
        }
        if self.data.profiles.enabled {
            let profile = self
                .data
                .profiles
                .list
                .iter()
                .find(|profile| profile.name.trim().eq_ignore_ascii_case(name) && !profile.password_hash.is_empty());
            if let Some(profile) = profile {
                return Some((profile.password_hash.clone(), profile.id.clone()));
            }
        }
        let (admin, hash) = self.admin_sign_in.as_ref()?;
        admin.trim().eq_ignore_ascii_case(name).then(|| (hash.clone(), String::new()))
    }

    fn seen(&mut self, id: &str) {
        let now = unix_now();
        if let Some(device) = self.data.clients.iter_mut().find(|device| device.id == id) {
            device.last_seen = now;
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// Runs until it is dropped.
pub struct HubServer {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    port: u16,
}

impl HubServer {
    /// Port 0 picks a free port, for tests. The error names a port already in use.
    pub fn start(mut data: HubData, port: u16, on_change: impl Fn(&HubData) + Send + Sync + 'static) -> Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", port))
            .map_err(|err| Error::Sync(format!("Could not use port {port}: {err}")))?;
        let port = listener.local_addr().map_err(|err| Error::Sync(err.to_string()))?.port();
        listener.set_nonblocking(true).map_err(|err| Error::Sync(err.to_string()))?;
        if data.drop_primary() {
            on_change(&data);
        }
        let shared = Arc::new(Mutex::new(Shared {
            data,
            window: None,
            pending: HashMap::new(),
            nonces: HashMap::new(),
            holds: Holds::default(),
            on_change: Box::new(on_change),
            files: None,
            update: None,
            update_asked: None,
            admin_sign_in: None,
            sign_in_tries: HashMap::new(),
            decoy_seed: crypto::new_key(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (loop_shared, loop_stop) = (Arc::clone(&shared), Arc::clone(&stop));
        std::thread::spawn(move || serve(listener, loop_shared, loop_stop));
        Ok(Self { shared, stop, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Serves the M3U files uploaded to the admin page from `dir`, by their tokens. See `hub_files`.
    pub fn serve_files(&self, dir: std::path::PathBuf) {
        self.lock().files = Some(dir);
    }

    /// Offers paired devices this TV build, kept at `apk`. None offers nothing.
    pub fn offer_update(&self, update: Option<(crate::update::AppUpdate, std::path::PathBuf)>) {
        self.lock().update = update;
    }

    /// Sends a note here whenever a paired device asks whether there is an update. A note
    /// already waiting is enough, so asking never waits on the receiver.
    pub fn tell_update_asked(&self, asked: std::sync::mpsc::SyncSender<()>) {
        self.lock().update_asked = Some(asked);
    }

    /// The TV build on offer, if any.
    pub fn update_offered(&self) -> Option<crate::update::AppUpdate> {
        self.lock().update.as_ref().map(|(update, _)| update.clone())
    }

    /// The admin's username and saved password hash, so that a phone can sign in with them.
    /// None lets only profiles sign in.
    pub fn set_admin_sign_in(&self, login: Option<(String, String)>) {
        self.lock().admin_sign_in = login;
    }

    /// Answers a device's request that came to another port, such as the admin page's, which a
    /// reverse proxy may put on a public name. The same as on the sync port.
    pub fn answer(&self, method: &str, path: &str, headers: HashMap<String, String>, body: Vec<u8>) -> Reply {
        if body.len() > MAX_BODY {
            return Reply::error("413 Payload Too Large", "too_large");
        }
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        let request = Request { method: method.to_string(), path: path.to_string(), headers, body };
        route(&request, &self.shared)
    }

    /// Generates an access token, replacing any other, and returns it.
    pub fn open_pairing(&self) -> String {
        let token = crypto::new_token();
        self.lock().window = Some(TokenWindow { token: token.clone(), until: Instant::now() + TOKEN_WINDOW, failures: 0, tries_left: WINDOW_ATTEMPTS });
        token
    }

    pub fn close_pairing(&self) {
        self.lock().window = None;
    }

    /// The token to show and the seconds it has left. None when no token is open.
    pub fn pairing(&self) -> Option<(String, u64)> {
        let mut shared = self.lock();
        let window = shared.window()?;
        Some((window.token.clone(), window.until.saturating_duration_since(Instant::now()).as_secs()))
    }

    pub fn data(&self) -> HubData {
        self.lock().data.clone()
    }

    /// Takes everything from a backup in place of what the hub holds (#102), and saves it. Its
    /// devices, as the backup knew them, carry on without pairing again, and any other device
    /// is told it was removed at its next check.
    pub fn replace(&self, mut data: HubData) {
        data.drop_primary();
        let mut shared = self.lock();
        shared.data = data;
        shared.changed();
    }

    /// The PC running this hub, as a device of it (#83): the one it has, or a new one named
    /// `name`, with no pairing, since it is the same computer.
    pub fn host_device(&self, name: &str) -> HostLink {
        let mut shared = self.lock();
        let (server_id, server_name) = (shared.data.hub_id.clone(), shared.data.name.clone());
        if let Some(device) = shared.data.clients.iter().find(|device| device.host) {
            return HostLink { server_id, server_name, device_id: device.id.clone(), key: device.key.clone(), new: false };
        }
        let now = unix_now();
        let device = HubDevice {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.chars().take(80).collect(),
            key: crypto::encode(&crypto::new_key()),
            paired_at: now,
            last_seen: now,
            profile: String::new(),
            host: true,
        };
        let link = HostLink { server_id, server_name, device_id: device.id.clone(), key: device.key.clone(), new: true };
        shared.data.clients.push(device);
        shared.changed();
        link
    }

    /// The client can no longer fetch anything, and would have to pair again. The PC running the
    /// hub stays, and this says false for it.
    pub fn remove_client(&self, id: &str) -> bool {
        let mut shared = self.lock();
        if shared.data.clients.iter().any(|device| device.id == id && device.host) {
            return false;
        }
        shared.data.clients.retain(|device| device.id != id);
        shared.holds.forget_device(id);
        shared.data.tidy_left_out();
        shared.changed();
        true
    }

    /// What paired devices are playing now, as device id and title, for the admin page.
    /// Holds a connection for a viewer on the hub's own web app, as the `stream` command does
    /// for a device. `device_id` names the browser's session, and `profile` its user while
    /// profiles are on. Called again every `HOLD_EVERY` while it plays.
    pub fn web_hold(&self, hold: &str, device_id: &str, device: &str, profile: &str, account: &str, max: u32, title: &str, mine: bool) -> super::streams::HoldAnswer {
        let mut shared = self.lock();
        let found = shared.data.profiles.list.iter().find(|known| known.id == profile).filter(|_| shared.data.profiles.enabled);
        let (user, user_name) = found.map(|known| (known.id.clone(), known.name.clone())).unwrap_or_default();
        let asker = super::streams::Asker { device_id, device, user: &user, user_name: &user_name };
        let request = StreamRequest {
            op: StreamOp::Hold,
            hold: hold.to_string(),
            account: account.to_string(),
            max,
            title: title.to_string(),
            profile: profile.to_string(),
            accounts: Vec::new(),
            mine,
        };
        shared.holds.hold(Instant::now(), &asker, &request)
    }

    /// How full each of these accounts is for a web viewer, as `op: status` tells a device:
    /// the holders other than this viewer's own session (#57).
    pub fn web_status(&self, device_id: &str, profile: &str, accounts: Vec<super::streams::AccountAsk>) -> Vec<super::streams::AccountUse> {
        let mut shared = self.lock();
        let found = shared.data.profiles.list.iter().find(|known| known.id == profile).filter(|_| shared.data.profiles.enabled);
        let (user, user_name) = found.map(|known| (known.id.clone(), known.name.clone())).unwrap_or_default();
        let asker = super::streams::Asker { device_id, device: "", user: &user, user_name: &user_name };
        match shared.holds.status(Instant::now(), &asker, &accounts) {
            super::streams::HoldAnswer::Status { accounts } => accounts,
            _ => Vec::new(),
        }
    }

    /// The connections a profile holds now, for its editor on the admin page (#115).
    pub fn profile_holds(&self, profile: &str) -> Vec<super::streams::UserHold> {
        self.lock().holds.of_user(Instant::now(), profile)
    }

    /// Closes a profile's connections to an account, from its editor on the admin page (#115).
    pub fn close_profile_connection(&self, profile: &str, account: &str) -> bool {
        self.lock().holds.close_user(Instant::now(), profile, account)
    }

    /// Lets go of a web viewer's connection.
    pub fn web_release(&self, hold: &str) {
        self.lock().holds.release(Instant::now(), hold);
    }

    pub fn playing(&self) -> Vec<(String, String)> {
        self.lock().holds.playing(Instant::now())
    }

    /// Removes the whole list. Clients keep their copies, and on their next fetch find that
    /// nothing manages them any more.
    pub fn remove_list(&self) {
        let mut shared = self.lock();
        shared.data.config = None;
        shared.data.tidy_left_out();
        shared.changed();
    }

    /// The paired devices that may not have this playlist. A device that has it already loses
    /// it at its next check, however long that takes.
    /// The profiles that may not have a playlist, while profiles are on.
    pub fn set_profile_left_out(&self, playlist_id: &str, profiles: Vec<String>) {
        let mut shared = self.lock();
        shared.data.profile_left_out.insert(playlist_id.to_string(), profiles);
        shared.data.tidy_left_out();
        shared.changed();
    }

    /// Notes the profile that added a playlist on the hub's page, so it may change it (#62).
    pub fn set_added_by(&self, playlist_id: &str, profile: &str) {
        let mut shared = self.lock();
        shared.data.added_by.insert(playlist_id.to_string(), profile.to_string());
        shared.data.tidy_left_out();
        shared.changed();
    }

    pub fn set_left_out(&self, playlist_id: &str, devices: Vec<String>) {
        let mut shared = self.lock();
        shared.data.left_out.insert(playlist_id.to_string(), devices);
        shared.data.tidy_left_out();
        shared.changed();
    }

    pub fn profiles(&self) -> HubProfiles {
        self.lock().data.profiles.clone()
    }

    /// Changes the profiles. Nothing is saved on an error, which is written for the page.
    pub fn edit_profiles<T>(&self, edit: impl FnOnce(&mut HubProfiles) -> std::result::Result<T, String>) -> std::result::Result<T, String> {
        let mut shared = self.lock();
        let mut profiles = shared.data.profiles.clone();
        let answer = edit(&mut profiles)?;
        // A device signed in as a removed profile is signed out.
        shared.data.clients.retain(|device| device.profile.is_empty() || profiles.list.iter().any(|profile| profile.id == device.profile));
        shared.data.profiles = profiles;
        // A removed profile leaves nothing behind in who may have which playlist.
        shared.data.tidy_left_out();
        shared.changed();
        Ok(answer)
    }

    /// The hub's list. None until something is added.
    pub fn own_list(&self) -> Option<SyncPayload> {
        let shared = self.lock();
        serde_json::from_value(shared.data.config.as_ref()?.payload.clone()).ok()
    }

    /// Changes the hub's list, starting one if there is none. Nothing is saved on an error,
    /// which is written for the admin. Devices get the change at their next check.
    pub fn edit_own_list<T>(&self, edit: impl FnOnce(&mut SyncPayload) -> std::result::Result<T, String>) -> std::result::Result<T, String> {
        let mut shared = self.lock();
        let mut list = match &shared.data.config {
            Some(config) => serde_json::from_value(config.payload.clone()).map_err(|err| format!("Could not read the hub's list: {err}"))?,
            None => new_list(),
        };
        let answer = edit(&mut list)?;
        let payload = serde_json::to_value(&list).map_err(|err| err.to_string())?;
        shared.data.config = Some(HubConfig { payload, pushed_at: unix_now() });
        // A removed playlist takes its list of devices with it.
        shared.data.tidy_left_out();
        shared.changed();
        Ok(answer)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().expect("hub state")
    }
}

impl Drop for HubServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn serve(listener: TcpListener, shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>) {
    let connections = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                if connections.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    continue;
                }
                connections.fetch_add(1, Ordering::Relaxed);
                let (shared, connections) = (Arc::clone(&shared), Arc::clone(&connections));
                std::thread::spawn(move || {
                    let _ = handle(stream, &shared);
                    connections.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

struct Request {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn device(&self) -> &str {
        self.headers.get("x-openiptv-device").map(String::as_str).unwrap_or_default()
    }
}

/// A reply to a device, for whichever port it came to.
pub struct Reply {
    pub status: &'static str,
    pub content_type: &'static str,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

impl Reply {
    fn json(status: &'static str, value: &impl Serialize) -> Self {
        Self { status, content_type: "application/json", etag: None, body: serde_json::to_vec(value).unwrap_or_default() }
    }

    fn error(status: &'static str, code: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": code }))
    }
}

fn handle(mut stream: TcpStream, shared: &Mutex<Shared>) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let reply = match read_request(&mut stream)? {
        Some(request) => route(&request, shared),
        None => Reply::error("400 Bad Request", "bad_request"),
    };
    let etag = reply.etag.map_or(String::new(), |etag| format!("ETag: {etag}\r\n"));
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{etag}Connection: close\r\n\r\n",
        reply.status,
        reply.content_type,
        reply.body.len()
    );
    stream.write_all(head.as_bytes())?;
    // In pieces, so the timeout is for a stalled connection, not for a large file on a slow one,
    // such as an app update going to a TV over Wi-Fi.
    for piece in reply.body.chunks(64 * 1024) {
        stream.write_all(piece)?;
    }
    stream.flush()?;
    // The device closes first, once it has the whole reply, as "Connection: close" asks. Closing
    // here first lost the last few bytes of an app update on the way to the Android emulator, and
    // can on Windows when anything the device sent is still unread.
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut rest = [0_u8; 1024];
    while matches!(stream.read(&mut rest), Ok(read) if read > 0) {}
    Ok(())
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        if let Some(at) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        if data.len() > MAX_HEAD {
            return Ok(None);
        }
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split_whitespace();
    let (Some(method), Some(path)) = (first.next(), first.next()) else {
        return Ok(None);
    };
    let headers: HashMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length: usize = headers.get("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
    if length > MAX_BODY {
        return Ok(None);
    }
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(None);
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    Ok(Some(Request { method: method.to_string(), path: path.to_string(), headers, body }))
}

fn route(request: &Request, shared: &Mutex<Shared>) -> Reply {
    if let ("GET", Some(token)) = (request.method.as_str(), hub_files::requested(&request.path)) {
        // Read with nothing locked, since a list can be large.
        let dir = shared.lock().expect("hub state").files.clone();
        return match dir.and_then(|dir| std::fs::read(dir.join(format!("{token}.m3u"))).ok()) {
            Some(body) => Reply { status: "200 OK", content_type: "audio/x-mpegurl", etag: None, body },
            None => Reply::error("404 Not Found", "not_found"),
        };
    }
    // The TV build on offer, to paired devices only. Its file is read with nothing locked.
    if request.method == "GET" && (request.path == "/v1/update" || request.path == "/v1/update.apk") {
        let offered = {
            let shared = shared.lock().expect("hub state");
            if shared.device_key(request.device()).is_none() {
                return Reply::error("401 Unauthorized", "unknown_device");
            }
            if request.path == "/v1/update" {
                if let Some(asked) = &shared.update_asked {
                    let _ = asked.try_send(());
                }
            }
            shared.update.clone()
        };
        let Some((update, apk)) = offered else {
            return Reply::error("404 Not Found", "no_update");
        };
        if request.path == "/v1/update" {
            return Reply::json("200 OK", &update);
        }
        return match std::fs::read(&apk) {
            Ok(body) => Reply { status: "200 OK", content_type: "application/vnd.android.package-archive", etag: None, body },
            Err(_) => Reply::error("404 Not Found", "no_update"),
        };
    }
    let mut shared = shared.lock().expect("hub state");
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/v1/info") => {
            let pairing_open = shared.window().is_some();
            Reply::json(
                "200 OK",
                &ServerInfo {
                    server_id: shared.data.hub_id.clone(),
                    name: shared.data.name.clone(),
                    protocol: PROTOCOL_VERSION,
                    pairing_open,
                    has_primary: false,
                    has_own_list: shared.data.config.is_some(),
                },
            )
        }
        ("POST", "/v1/sign-in") => sign_in(request, &shared),
        ("POST", "/v1/pair") => pair(request, &mut shared),
        ("POST", "/v1/pair/confirm") => confirm(request, &mut shared),
        ("GET", "/v1/config") => config(request, &mut shared),
        ("GET", "/v1/nonce") => nonce(request, &mut shared),
        ("POST", "/v1/command") => command(request, &mut shared),
        _ => Reply::error("404 Not Found", "not_found"),
    }
}

fn pair(request: &Request, shared: &mut Shared) -> Reply {
    let Ok(pair) = serde_json::from_slice::<PairRequest>(&request.body) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    let Some(message) = crypto::decode(&pair.message) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    if pair.role == PairRole::Primary {
        return Reply::error("409 Conflict", NO_PRIMARY);
    }
    let now = Instant::now();
    shared.pending.retain(|_, pending| pending.until > now);
    if !pair.login.trim().is_empty() {
        return sign_in_pair(&pair, &message, shared);
    }
    let Some(window) = shared.window() else {
        return Reply::error("403 Forbidden", "pairing_closed");
    };
    // Every try counts until it is confirmed, which a wrong token never is.
    window.failures += 1;
    window.tries_left -= 1;
    let token = window.token.clone();
    if window.failures >= TOKEN_ATTEMPTS {
        window.token = crypto::next_token(&token);
        window.failures = 0;
    }
    if window.tries_left == 0 {
        shared.window = None;
    }
    start_pairing(&pair, &token, &message, String::new(), String::new(), shared)
}

/// What a device signing in needs first: the setting of its login's hash, or a decoy's.
fn sign_in(request: &Request, shared: &Shared) -> Reply {
    let Ok(asked) = serde_json::from_slice::<SignInRequest>(&request.body) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    let setting = shared
        .sign_in_login(&asked.login)
        .and_then(|(hash, _)| crypto::sign_in_setting(&hash))
        .map_or_else(|| crypto::decoy_setting(&shared.decoy_seed, &asked.login), |(setting, _)| setting);
    Reply::json("200 OK", &SignInReply { setting })
}

/// Pairs a device that signed in: the exchange runs on its login's secret. A wrong password, or
/// a login that does not exist, fails the same way, at the device, and counts as a try.
fn sign_in_pair(pair: &PairRequest, message: &[u8], shared: &mut Shared) -> Reply {
    let login = pair.login.trim().to_lowercase();
    let now = Instant::now();
    shared.sign_in_tries.retain(|_, (_, since)| *since + SIGN_IN_WINDOW > now);
    let tries = shared.sign_in_tries.entry(login.clone()).or_insert((0, now));
    if tries.0 >= SIGN_IN_TRIES {
        return Reply::error("429 Too Many Requests", "too_many_tries");
    }
    tries.0 += 1;
    let (secret, profile) = shared
        .sign_in_login(&pair.login)
        .and_then(|(hash, profile)| crypto::sign_in_setting(&hash).map(|(_, secret)| (secret, profile)))
        // Nobody knows this, so the device fails as it would with a wrong password.
        .unwrap_or_else(|| (crypto::encode(&crypto::new_key()), String::new()));
    start_pairing(pair, &secret, message, profile, login, shared)
}

fn start_pairing(pair: &PairRequest, secret: &str, message: &[u8], profile: String, login: String, shared: &mut Shared) -> Reply {
    let now = Instant::now();
    let Some((reply_message, shared_key)) = crypto::server_exchange(secret, message) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    let device_key = crypto::new_key();
    let pair_id = uuid::Uuid::new_v4().to_string();
    let device_id = uuid::Uuid::new_v4().to_string();
    let sealed_key = crypto::encode(&crypto::seal(&shared_key, CONTEXT_PAIR, &device_key));
    shared.pending.insert(
        pair_id.clone(),
        Pending {
            device_id: device_id.clone(),
            device_name: pair.device_name.chars().take(80).collect(),
            device_key,
            until: now + PENDING_LIFETIME,
            profile,
            login,
        },
    );
    Reply::json(
        "200 OK",
        &PairReply {
            pair_id,
            device_id,
            server_id: shared.data.hub_id.clone(),
            server_name: shared.data.name.clone(),
            message: crypto::encode(&reply_message),
            sealed_key,
        },
    )
}

fn confirm(request: &Request, shared: &mut Shared) -> Reply {
    let Ok(confirm) = serde_json::from_slice::<ConfirmRequest>(&request.body) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    let Some(pending) = shared.pending.remove(&confirm.pair_id) else {
        return Reply::error("401 Unauthorized", "unknown_pairing");
    };
    let proof = crypto::decode(&confirm.proof).unwrap_or_default();
    if pending.until <= Instant::now() || crypto::open(&pending.device_key, CONTEXT_CONFIRM, &proof).as_deref() != Some(CONFIRM_TEXT) {
        return Reply::error("401 Unauthorized", "bad_proof");
    }
    let now = unix_now();
    shared.data.clients.push(HubDevice {
        id: pending.device_id,
        name: pending.device_name,
        key: crypto::encode(&pending.device_key),
        paired_at: now,
        last_seen: now,
        profile: pending.profile.clone(),
        host: false,
    });
    shared.changed();
    if !pending.login.is_empty() {
        // The right password: that login's tries start again.
        shared.sign_in_tries.remove(&pending.login);
        return Reply::json("200 OK", &ConfirmReply { ok: true, profile: pending.profile });
    }
    // A token that has been seen on a screen pairs one device only.
    if let Some(window) = shared.window() {
        window.token = crypto::next_token(&window.token);
        window.failures = 0;
        window.tries_left += 1;
    }
    Reply::json("200 OK", &ConfirmReply { ok: true, profile: String::new() })
}

fn config(request: &Request, shared: &mut Shared) -> Reply {
    let device_id = request.device();
    let Some(key) = shared.device_key(device_id) else {
        return Reply::error("401 Unauthorized", "unknown_device");
    };
    shared.seen(device_id);
    shared.changed();
    // A device signed in as a profile is always that profile, and sees no other. It opens it
    // by itself, so its PIN is not asked.
    let bound = shared.data.clients.iter().find(|device| device.id == device_id).map(|device| device.profile.clone()).unwrap_or_default();
    // Each device gets the list without the playlists it is left out of.
    let profiles = shared
        .data
        .profiles
        .enabled
        .then(|| {
            shared
                .data
                .profiles
                .list
                .iter()
                .filter(|profile| bound.is_empty() || profile.id == bound)
                .map(|profile| ProfileSummary { pin_hash: if bound.is_empty() { profile.pin_hash.clone() } else { String::new() }, ..profile.summary() })
                .collect::<Vec<_>>()
        })
        .filter(|list| !list.is_empty());
    // The profile open on the device, which decides its playlists while profiles are on.
    let profile = if bound.is_empty() {
        request.headers.get("x-openiptv-profile").map(String::as_str).filter(|id| !id.is_empty())
    } else {
        Some(bound.as_str())
    };
    let answer = match shared.data.list_for(device_id, profile) {
        Some(payload) => HubAnswer { primary_id: shared.data.hub_id.clone(), primary_name: shared.data.name.clone(), payload: Some(payload), profiles },
        None => HubAnswer { primary_id: String::new(), primary_name: String::new(), payload: None, profiles },
    };
    let plain = serde_json::to_vec(&answer).expect("an answer is plain data");
    let revision = crypto::revision(&key, &plain);
    if request.headers.get("if-none-match") == Some(&revision) {
        return Reply { status: "304 Not Modified", content_type: "application/json", etag: Some(revision), body: Vec::new() };
    }
    Reply {
        status: "200 OK",
        content_type: "application/octet-stream",
        etag: Some(revision),
        body: crypto::seal(&key, &config_context(device_id), &plain),
    }
}

fn nonce(request: &Request, shared: &mut Shared) -> Reply {
    let device_id = request.device();
    if shared.device_key(device_id).is_none() {
        return Reply::error("401 Unauthorized", "unknown_device");
    }
    let nonce = uuid::Uuid::new_v4().to_string();
    let now = Instant::now();
    for nonces in shared.nonces.values_mut() {
        nonces.retain(|(_, until)| *until > now);
    }
    shared.nonces.retain(|_, nonces| !nonces.is_empty());
    let nonces = shared.nonces.entry(device_id.to_string()).or_default();
    nonces.push((nonce.clone(), now + NONCE_LIFETIME));
    if nonces.len() > MAX_NONCES {
        nonces.remove(0);
    }
    Reply::json("200 OK", &NonceReply { nonce })
}

fn command(request: &Request, shared: &mut Shared) -> Reply {
    let device_id = request.device();
    let Some(key) = shared.device_key(device_id) else {
        return Reply::error("401 Unauthorized", "unknown_device");
    };
    let Some(plain) = crypto::open(&key, &command_context(device_id), &request.body) else {
        return Reply::error("401 Unauthorized", "bad_seal");
    };
    let Ok(command) = serde_json::from_slice::<Command<serde_json::Value>>(&plain) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    // A nonce works once, whatever the outcome.
    let expected = shared.nonces.get_mut(device_id).and_then(|nonces| {
        let at = nonces.iter().position(|(nonce, _)| *nonce == command.nonce)?;
        Some(nonces.remove(at))
    });
    if !expected.is_some_and(|(_, until)| until > Instant::now()) {
        return Reply::error("409 Conflict", "bad_nonce");
    }
    shared.seen(device_id);
    match command.action {
        // Older apps take this as being unlinked.
        CommandAction::Push => return Reply::error("403 Forbidden", "not_primary"),
        CommandAction::Leave => {
            shared.data.clients.retain(|device| device.id != device_id);
            shared.holds.forget_device(device_id);
        }
        CommandAction::Profile => return profile_sync(shared, device_id, &key, command.payload),
        // Kept in memory, so nothing is saved.
        CommandAction::Stream => return stream(shared, device_id, &key, command.payload),
        CommandAction::Rename => {
            let name: String = command.payload.as_ref().and_then(|payload| payload["name"].as_str()).unwrap_or_default().trim().chars().take(80).collect();
            if name.is_empty() {
                return Reply::error("400 Bad Request", "bad_request");
            }
            match shared.data.clients.iter_mut().find(|device| device.id == device_id) {
                Some(device) if device.name != name => device.name = name,
                _ => return Reply::json("200 OK", &serde_json::json!({ "ok": true })),
            }
        }
    }
    shared.changed();
    Reply::json("200 OK", &serde_json::json!({ "ok": true }))
}

/// Holds or releases a connection, and answers with the outcome, sealed: it names devices and
/// what they play.
fn stream(shared: &mut Shared, device_id: &str, key: &[u8], payload: Option<serde_json::Value>) -> Reply {
    let Some(request) = payload.and_then(|payload| serde_json::from_value::<StreamRequest>(payload).ok()) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    let client = shared.data.clients.iter().find(|device| device.id == device_id);
    let device = client.map(|device| device.name.clone()).unwrap_or_default();
    // The user is the profile: the one a device signed in as, else the one it has open, while
    // profiles are on and the hub knows it. Without one, each device is its own user.
    let bound = client.map(|device| device.profile.clone()).unwrap_or_default();
    let named = if bound.is_empty() { request.profile.as_str() } else { bound.as_str() };
    let profile = shared.data.profiles.list.iter().find(|profile| profile.id == named).filter(|_| shared.data.profiles.enabled);
    let (user, user_name) = profile.map(|profile| (profile.id.clone(), profile.name.clone())).unwrap_or_default();
    let asker = super::streams::Asker { device_id, device: &device, user: &user, user_name: &user_name };
    let answer = match request.op {
        StreamOp::Hold => shared.holds.hold(Instant::now(), &asker, &request),
        StreamOp::Status => shared.holds.status(Instant::now(), &asker, &request.accounts),
        StreamOp::Release => {
            shared.holds.release(Instant::now(), &request.hold);
            super::streams::HoldAnswer::Granted
        }
    };
    let plain = serde_json::to_vec(&answer).expect("an answer is plain data");
    Reply { status: "200 OK", content_type: "application/octet-stream", etag: None, body: crypto::seal(key, &reply_context(device_id), &plain) }
}

/// Merges a device's copy of a profile into the hub's, and answers with the result.
fn profile_sync(shared: &mut Shared, device_id: &str, key: &[u8], payload: Option<serde_json::Value>) -> Reply {
    let Some(sync) = payload.and_then(|payload| serde_json::from_value::<ProfileSync>(payload).ok()) else {
        return Reply::error("400 Bad Request", "bad_request");
    };
    let enabled = shared.data.profiles.enabled;
    // A device signed in as a profile changes that profile only.
    let other = shared.data.clients.iter().find(|device| device.id == device_id).is_some_and(|device| !device.profile.is_empty() && device.profile != sync.profile);
    if other {
        return Reply::error("403 Forbidden", "not_this_profile");
    }
    let Some(profile) = shared.data.profiles.list.iter_mut().find(|profile| profile.id == sync.profile).filter(|_| enabled) else {
        return Reply::error("404 Not Found", "no_profile");
    };
    profile.doc = profiles::merge(&profile.doc, &sync.doc, crate::settings::now_ms());
    let plain = serde_json::to_vec(&profile.doc).expect("a profile is plain data");
    shared.changed();
    Reply { status: "200 OK", content_type: "application/octet-stream", etag: None, body: crypto::seal(key, &reply_context(device_id), &plain) }
}
