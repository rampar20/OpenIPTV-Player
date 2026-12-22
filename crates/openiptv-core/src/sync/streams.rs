//! Sharing a provider's connection limit among the devices paired to one Sync Hub.
//!
//! An Xtream account allows so many streams at once (`max_connections`). Before a device plays
//! anything from such an account, it asks the hub for one of them, and while it plays it says so
//! again every `HOLD_EVERY`. The hub counts what devices hold, per account, and when the account
//! is full refuses, with who is watching what, so the device can say so and suggest another
//! playlist. A stream playing is never stopped for another user, but a user may take their own
//! (#40): with profiles on, a profile is a user, and without them each device is its own. The
//! device that lost its connection hears so at its next hold, and stops.
//! Before playing, a device can also ask how full its accounts are (`StreamOp::Status`), to open
//! a playlist with a connection free at launch and to say who uses each on its Playlists page.
//! A device that stops saying so, as a TV switched off at the wall, loses its hold after
//! `HOLD_LASTS`, so nothing stays stuck.
//!
//! A connection stays with its user for `IDLE_LASTS` after they stop (#64): released, or no
//! longer said, a hold turns idle. Another user still finds it in use and cannot have it, while
//! any of the same user's devices takes it back without asking. Then it is free.
//!
//! The hub keeps this in memory only: after a restart, devices simply hold again. Devices name
//! an account by `account_key`, a hash of its address and username, so the hub never learns
//! the username, and two playlists with the same login count as one account.
//!
//! The admin may close a profile's connection to a playlist (#115): what it plays stops, as a
//! taken one does (`Taken` with no device), and the hub refuses that profile on that account
//! for `CLOSED_LASTS` (`Closed`), so a preview that starts by itself does not take it back.
//!
//! When the hub cannot be asked (none paired, away, or too old to know this), a device plays
//! anyway. Only devices paired to the hub are counted.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::settings::SyncClientState;
use crate::xtream::XtreamAccount;

/// How often a device playing something says so.
pub const HOLD_EVERY: Duration = Duration::from_secs(10);
/// How long a hold lasts without being said again: three missed, plus a little.
pub const HOLD_LASTS: Duration = Duration::from_secs(35);
/// After the hub could not be reached, how long to play without asking again, so a hub that is
/// away does not hold up every channel change.
const AWAY_PAUSE: Duration = Duration::from_secs(60);
/// How long a connection stays with its user after they stop playing (#64).
pub const IDLE_LASTS: Duration = Duration::from_secs(120);
/// How long the hub refuses a profile on an account after the admin closed its connection (#115).
pub const CLOSED_LASTS: Duration = Duration::from_secs(120);

/// Names an account without its username: two playlists with the same login are one account.
pub fn account_key(account: &XtreamAccount) -> String {
    let address = account.base_url.trim().trim_end_matches('/').to_ascii_lowercase();
    let digest = Sha256::digest(format!("{address}\n{}", account.username.trim()).as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StreamOp {
    Hold,
    Release,
    /// How full the accounts in `accounts` are, holding nothing.
    Status,
}

/// An account asked about with `Status`, with its limit when this device knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountAsk {
    pub account: String,
    pub max: u32,
}

/// What a device sends with the `stream` command.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct StreamRequest {
    pub op: StreamOp,
    /// Chosen by the device, one per stretch of playing.
    pub hold: String,
    pub account: String,
    /// The account's limit, from its login. 0 for none known, which never fills.
    pub max: u32,
    /// What is playing, to show another device that finds the account full.
    pub title: String,
    /// The profile open on the device, which is the user while profiles are on. Empty for none.
    #[serde(default)]
    pub profile: String,
    /// For `Status`: the accounts to say about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<AccountAsk>,
    /// The viewer chose to play this, so it may take this user's own connection from another
    /// of their devices. A preview the app starts by itself never does. (Not `take`, which
    /// 0.1.22 sent as a hold's id.)
    #[serde(default)]
    pub mine: bool,
}

/// One device's hold, as another device is shown it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamHolder {
    pub hold: String,
    pub device: String,
    pub title: String,
    /// The profile's name, while profiles are on. Empty otherwise.
    #[serde(default)]
    pub user: String,
    /// Nothing plays: the connection is kept for its user until `IDLE_LASTS` passes (#64).
    #[serde(default)]
    pub idle: bool,
}

/// How full one account is, for `Status`: its limit (0 when unknown) and who holds what, other
/// than the device asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountUse {
    pub account: String,
    pub max: u32,
    pub holders: Vec<StreamHolder>,
    /// This device's user holds one of them, which it may take.
    #[serde(default)]
    pub own: bool,
}

impl AccountUse {
    /// No connection is free for this user: every one is held, none of them by this user.
    pub fn full_for_me(&self) -> bool {
        self.max > 0 && self.holders.len() >= self.max as usize && !self.own
    }
}

/// The hub's answer to a hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum HoldAnswer {
    Granted,
    /// Every connection is held. These are who holds them.
    Full { max: u32, holders: Vec<StreamHolder> },
    /// This hold was taken by the same user on another device, named here. Stop playing. No
    /// device means the hub's admin closed it (#115).
    Taken { device: String },
    /// The hub's admin closed this user's connection to the account a moment ago (#115).
    Closed,
    /// The answer to `Status`.
    Status { accounts: Vec<AccountUse> },
}

/// Who asks: the device, and its user, which is its profile while profiles are on.
pub(super) struct Asker<'a> {
    pub device_id: &'a str,
    pub device: &'a str,
    /// The profile's id, or empty.
    pub user: &'a str,
    /// The profile's name, or empty.
    pub user_name: &'a str,
}

impl Asker<'_> {
    /// One user: the same profile, or without one, the same device.
    fn same_user(&self, held: &Hold) -> bool {
        if self.user.is_empty() { held.user.is_empty() && held.device_id == self.device_id } else { held.user == self.user }
    }
}

struct Hold {
    id: String,
    device_id: String,
    device: String,
    title: String,
    user: String,
    user_name: String,
    until: Instant,
    /// Released or no longer said: kept for the same user until `until` (#64).
    idle: bool,
}

impl Hold {
    fn holder(&self) -> StreamHolder {
        StreamHolder { hold: self.id.clone(), device: self.device.clone(), title: self.title.clone(), user: self.user_name.clone(), idle: self.idle }
    }
}

/// The hub's count of holds, per account. In memory only.
#[derive(Default)]
pub(super) struct Holds {
    accounts: HashMap<String, Vec<Hold>>,
    /// Holds a user took for another of their devices, with that device's name, until the one
    /// that lost it hears so or would have run out.
    taken: HashMap<String, (String, Instant)>,
    /// Each account's limit, as the last device to hold one said, for `Status` from a device
    /// that has not opened that playlist.
    limits: HashMap<String, u32>,
    /// (account, profile id) the admin closed, refused until the time given (#115).
    closed: HashMap<(String, String), Instant>,
}

/// One connection a profile holds, for its editor on the admin page (#115).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserHold {
    pub account: String,
    pub device: String,
    pub title: String,
    pub idle: bool,
}

impl Holds {
    pub(super) fn hold(&mut self, now: Instant, asker: &Asker, request: &StreamRequest) -> HoldAnswer {
        self.forget_old(now);
        if let Some((device, _)) = self.taken.remove(&request.hold) {
            return HoldAnswer::Taken { device };
        }
        if request.max > 0 {
            self.limits.insert(request.account.clone(), request.max);
        }
        if !asker.user.is_empty() && self.closed.contains_key(&(request.account.clone(), asker.user.to_string())) {
            return HoldAnswer::Closed;
        }
        let holds = self.accounts.entry(request.account.clone()).or_default();
        if let Some(held) = holds.iter_mut().find(|held| held.id == request.hold && !held.idle) {
            held.until = now + HOLD_LASTS;
            held.title = request.title.clone();
            return HoldAnswer::Granted;
        }
        // A device plays one thing at a time, so a hold of its own it forgot about is let go.
        // Nor does a user need asking to have back the connection they stopped with.
        holds.retain(|held| held.device_id != asker.device_id && !(held.idle && asker.same_user(held)));
        if request.max > 0 && holds.len() >= request.max as usize {
            // A user who chose to play may take their own connection from another of their
            // devices (#40), but what another user plays is never stopped.
            let Some(at) = holds.iter().position(|held| request.mine && asker.same_user(held)) else {
                return HoldAnswer::Full { max: request.max, holders: holds.iter().map(Hold::holder).collect() };
            };
            let lost = holds.remove(at);
            self.taken.insert(lost.id, (asker.device.to_string(), now + HOLD_LASTS));
        }
        holds.push(Hold {
            id: request.hold.clone(),
            device_id: asker.device_id.to_string(),
            device: asker.device.to_string(),
            title: request.title.clone(),
            user: asker.user.to_string(),
            user_name: asker.user_name.to_string(),
            until: now + HOLD_LASTS,
            idle: false,
        });
        HoldAnswer::Granted
    }

    /// How full each account asked about is, leaving out the asking device's own hold.
    pub(super) fn status(&mut self, now: Instant, asker: &Asker, asks: &[AccountAsk]) -> HoldAnswer {
        self.forget_old(now);
        let accounts = asks
            .iter()
            .map(|ask| {
                let holds = self.accounts.get(&ask.account).map(Vec::as_slice).unwrap_or_default();
                let others: Vec<&Hold> = holds.iter().filter(|held| held.device_id != asker.device_id).collect();
                AccountUse {
                    account: ask.account.clone(),
                    max: if ask.max > 0 { ask.max } else { self.limits.get(&ask.account).copied().unwrap_or(0) },
                    own: others.iter().any(|held| asker.same_user(held)),
                    holders: others.iter().map(|held| held.holder()).collect(),
                }
            })
            .collect();
        HoldAnswer::Status { accounts }
    }

    /// Nothing plays on this hold any more: it stays with its user for `IDLE_LASTS` (#64).
    pub(super) fn release(&mut self, now: Instant, hold: &str) {
        for held in self.accounts.values_mut().flatten().filter(|held| held.id == hold && !held.idle) {
            held.idle = true;
            held.until = now + IDLE_LASTS;
        }
    }

    /// The connections a profile holds, playing or idle (#115).
    pub(super) fn of_user(&mut self, now: Instant, user: &str) -> Vec<UserHold> {
        self.forget_old(now);
        let mut found: Vec<UserHold> = self
            .accounts
            .iter()
            .flat_map(|(account, holds)| holds.iter().map(move |held| (account, held)))
            .filter(|(_, held)| held.user == user)
            .map(|(account, held)| UserHold { account: account.clone(), device: held.device.clone(), title: held.title.clone(), idle: held.idle })
            .collect();
        found.sort_by(|a, b| (&a.account, &a.device).cmp(&(&b.account, &b.device)));
        found
    }

    /// The admin closes a profile's connections to an account (#115): what plays hears `Taken`
    /// with no device at its next hold, and the profile is refused there for `CLOSED_LASTS`.
    /// True when it held any.
    pub(super) fn close_user(&mut self, now: Instant, user: &str, account: &str) -> bool {
        self.forget_old(now);
        let mut closed = false;
        if let Some(holds) = self.accounts.get_mut(account) {
            for held in holds.iter().filter(|held| held.user == user) {
                closed = true;
                if !held.idle {
                    self.taken.insert(held.id.clone(), (String::new(), now + HOLD_LASTS));
                }
            }
            holds.retain(|held| held.user != user);
        }
        self.accounts.retain(|_, holds| !holds.is_empty());
        self.closed.insert((account.to_string(), user.to_string()), now + CLOSED_LASTS);
        closed
    }

    /// A device that leaves or is removed holds nothing.
    pub(super) fn forget_device(&mut self, device_id: &str) {
        for holds in self.accounts.values_mut() {
            holds.retain(|held| held.device_id != device_id);
        }
        self.accounts.retain(|_, holds| !holds.is_empty());
    }

    /// What each device is playing now, by device id, for the admin page.
    pub(super) fn playing(&mut self, now: Instant) -> Vec<(String, String)> {
        self.forget_old(now);
        self.accounts.values().flatten().filter(|held| !held.idle).map(|held| (held.device_id.clone(), held.title.clone())).collect()
    }

    fn forget_old(&mut self, now: Instant) {
        // A hold no longer said, as a TV switched off, turns idle from when it was last said.
        for held in self.accounts.values_mut().flatten().filter(|held| !held.idle && held.until <= now) {
            held.idle = true;
            held.until = held.until - HOLD_LASTS + IDLE_LASTS;
        }
        for holds in self.accounts.values_mut() {
            holds.retain(|held| held.until > now);
        }
        self.accounts.retain(|_, holds| !holds.is_empty());
        self.taken.retain(|_, (_, until)| *until > now);
        self.closed.retain(|_, until| *until > now);
    }
}

/// What a device asks before playing: the account, its limit, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamAsk {
    pub account: String,
    pub max: u32,
    pub title: String,
    /// The profile open on this device, or empty.
    pub profile: String,
    /// The viewer chose this, so it may take the user's own connection elsewhere. False for a
    /// preview the app started by itself.
    pub take: bool,
}

/// What to do about playing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Begin {
    /// Go ahead: the hub counted it, or could not be asked.
    Play,
    /// Every connection is held, by these. The viewer is told to choose another playlist.
    Full { max: u32, holders: Vec<StreamHolder> },
    /// The hub's admin closed this user's connection to this playlist a moment ago (#115).
    Closed,
}

struct Held {
    hold: String,
    ask: StreamAsk,
    hub: SyncClientState,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct SlotState {
    held: Option<Held>,
    away_since: Option<Instant>,
    /// The device that took this one's connection, until the screens hear of it.
    taken_by: Option<String>,
}

/// This device's one connection: held while it plays, released when it stops. Shared between
/// the screens and the thread that keeps the hold.
#[derive(Clone, Default)]
pub struct StreamSlot {
    state: Arc<Mutex<SlotState>>,
}

impl StreamSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks before playing `ask`. Holding the same account already, it only changes the title.
    /// Blocks for at most a few seconds, and answers Play when the hub cannot be asked. `hub` is
    /// None when this device is not paired.
    pub fn begin(&self, hub: Option<&SyncClientState>, ask: StreamAsk) -> Begin {
        let Some(hub) = hub.filter(|_| ask.max > 0) else {
            self.end();
            return Begin::Play;
        };
        {
            let mut state = self.state.lock().expect("stream slot");
            if let Some(held) = state.held.as_mut().filter(|held| held.ask.account == ask.account) {
                held.ask = ask;
                return Begin::Play;
            }
            if state.away_since.is_some_and(|since| since.elapsed() < AWAY_PAUSE) {
                return Begin::Play;
            }
        }
        self.end();
        let hold = uuid::Uuid::new_v4().to_string();
        let request = StreamRequest {
            op: StreamOp::Hold,
            hold: hold.clone(),
            account: ask.account.clone(),
            max: ask.max,
            title: ask.title.clone(),
            profile: ask.profile.clone(),
            accounts: Vec::new(),
            mine: ask.take,
        };
        match super::client::stream(hub, &request) {
            Ok(HoldAnswer::Granted) => {
                let stop = Arc::new(AtomicBool::new(false));
                {
                    let mut state = self.state.lock().expect("stream slot");
                    state.away_since = None;
                    state.held = Some(Held { hold: hold.clone(), ask, hub: hub.clone(), stop: Arc::clone(&stop) });
                }
                self.keep(hub.clone(), hold, stop);
                Begin::Play
            }
            Ok(HoldAnswer::Full { max, holders }) => Begin::Full { max, holders },
            Ok(HoldAnswer::Closed) => Begin::Closed,
            // Not an answer to a new hold.
            Ok(HoldAnswer::Taken { .. } | HoldAnswer::Status { .. }) => Begin::Play,
            Err(_) => {
                self.state.lock().expect("stream slot").away_since = Some(Instant::now());
                Begin::Play
            }
        }
    }

    /// Lets the connection go, when nothing plays any more.
    pub fn end(&self) {
        let held = self.state.lock().expect("stream slot").held.take();
        if let Some(held) = held {
            held.stop.store(true, Ordering::Relaxed);
            let request = StreamRequest {
                op: StreamOp::Release,
                hold: held.hold,
                account: held.ask.account,
                max: held.ask.max,
                title: String::new(),
                profile: held.ask.profile,
                accounts: Vec::new(),
                mine: false,
            };
            // Off the screen's thread: the hub may be slow or away.
            std::thread::spawn(move || {
                let _ = super::client::stream(&held.hub, &request);
            });
        }
    }

    /// True while a connection is held.
    pub fn holding(&self) -> bool {
        self.state.lock().expect("stream slot").held.is_some()
    }

    /// The device that took this one's connection, once: playing should stop and say so. Empty
    /// when the hub's admin closed it (#115).
    pub fn taken(&self) -> Option<String> {
        self.state.lock().expect("stream slot").taken_by.take()
    }

    fn keep(&self, hub: SyncClientState, hold: String, stop: Arc<AtomicBool>) {
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || loop {
            let started = Instant::now();
            while started.elapsed() < HOLD_EVERY {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            let title = match &state.lock().expect("stream slot").held {
                Some(held) if held.hold == hold => held.ask.clone(),
                _ => return,
            };
            let request = StreamRequest {
                op: StreamOp::Hold,
                hold: hold.clone(),
                account: title.account,
                max: title.max,
                title: title.title,
                profile: title.profile,
                accounts: Vec::new(),
                mine: false,
            };
            // What plays keeps playing whatever the answer, even if the hub restarted and
            // another device was let in meanwhile, unless the same user took it elsewhere.
            let device = match super::client::stream(&hub, &request) {
                Ok(HoldAnswer::Taken { device }) => device,
                Ok(HoldAnswer::Closed) => String::new(),
                _ => continue,
            };
            let mut state = state.lock().expect("stream slot");
            if state.held.as_ref().is_some_and(|held| held.hold == hold) {
                state.held = None;
                state.taken_by = Some(device);
            }
            return;
        });
    }
}

/// How full these accounts are, other than this device's own hold. Errors when the hub cannot
/// be asked or is too old to know.
pub fn status(hub: &SyncClientState, profile: &str, accounts: Vec<AccountAsk>) -> crate::Result<Vec<AccountUse>> {
    let request = StreamRequest {
        op: StreamOp::Status,
        hold: String::new(),
        account: String::new(),
        max: 0,
        title: String::new(),
        profile: profile.to_string(),
        accounts,
        mine: false,
    };
    match super::client::stream(hub, &request)? {
        HoldAnswer::Status { accounts } => Ok(accounts),
        _ => Err(crate::Error::Sync("The Sync Hub is too old to say which playlists are in use.".into())),
    }
}

/// The playlist to open at launch when the one open has no connection free for this user (#40):
/// the next one after it, round the list, whose account has one, or that has no limit. `uses`
/// answers for the Xtream playlists by index, and the others are always free. `skip` is left
/// out, as the demo is chosen only when nothing else is free. None when the open one is fine,
/// `Some(None)` when nothing is free.
pub fn pick_free(count: usize, open: usize, uses: &HashMap<usize, AccountUse>, skip: Option<usize>) -> Option<Option<usize>> {
    if !uses.get(&open).is_some_and(AccountUse::full_for_me) {
        return None;
    }
    let next = (1..count)
        .map(|step| (open + step) % count)
        .find(|index| Some(*index) != skip && !uses.get(index).is_some_and(AccountUse::full_for_me));
    Some(next)
}

/// What to open at launch, by `launch_choice`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchChoice {
    /// The open playlist has a connection free for this user, or the hub cannot say.
    Keep,
    /// Open this playlist instead: the open one is in use by these.
    Switch { to: usize, in_use_by: Vec<String> },
    /// Every playlist is in use. Open the demo, when there is one.
    AllInUse { demo: Option<usize> },
}

/// The profile this device's user is, for the hub: the open one, or empty.
pub fn user_profile(state: &crate::settings::Persisted) -> String {
    super::profiles::current(state).map(|profile| profile.id.clone()).unwrap_or_default()
}

/// How full each Xtream playlist's account is, by playlist index, other than this device's own
/// hold. `open_max` is the open playlist's limit from its login. None when not paired or the hub
/// cannot say. Blocks for at most a few seconds.
pub fn playlist_uses(state: &crate::settings::Persisted, open_max: u32) -> Option<HashMap<usize, AccountUse>> {
    use crate::playlist::PlaylistKind;
    let hub = state.sync.following()?;
    let xtream: Vec<(usize, AccountAsk)> = state
        .playlists
        .iter()
        .enumerate()
        .filter_map(|(index, playlist)| match &playlist.kind {
            PlaylistKind::Xtream(account) => Some((
                index,
                AccountAsk { account: account_key(account), max: if index == state.active_playlist { open_max } else { 0 } },
            )),
            _ => None,
        })
        .collect();
    if xtream.is_empty() {
        return Some(HashMap::new());
    }
    let asks = xtream.iter().map(|(_, ask)| ask.clone()).collect();
    let answered = status(hub, &user_profile(state), asks).ok()?;
    Some(
        xtream
            .into_iter()
            .filter_map(|(index, ask)| Some((index, answered.iter().find(|used| used.account == ask.account)?.clone())))
            .collect(),
    )
}

/// At launch, whether the open playlist can be watched by this user, and if not which to open
/// (#40). Blocks for at most a few seconds.
pub fn launch_choice(state: &crate::settings::Persisted, open_max: u32) -> LaunchChoice {
    let Some(uses) = playlist_uses(state, open_max) else {
        return LaunchChoice::Keep;
    };
    let demo = state.playlists.iter().position(|playlist| playlist.id == "demo");
    match pick_free(state.playlists.len(), state.active_playlist, &uses, demo) {
        None => LaunchChoice::Keep,
        Some(Some(to)) => {
            let in_use_by = uses.get(&state.active_playlist).map(|used| used.holders.iter().map(holder_label).collect()).unwrap_or_default();
            LaunchChoice::Switch { to, in_use_by }
        }
        Some(None) => LaunchChoice::AllInUse { demo: demo.filter(|demo| *demo != state.active_playlist) },
    }
}

/// "Kid on Living Room TV", or only the device without profiles: who uses a playlist.
pub fn holder_label(holder: &StreamHolder) -> String {
    if holder.user.is_empty() { holder.device.clone() } else { format!("{} on {}", holder.user, holder.device) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(hold: &str, max: u32) -> StreamRequest {
        StreamRequest { op: StreamOp::Hold, hold: hold.into(), account: "acct".into(), max, title: format!("Title {hold}"), profile: String::new(), accounts: Vec::new(), mine: true }
    }

    fn quietly(hold: &str) -> StreamRequest {
        StreamRequest { mine: false, ..ask(hold, 1) }
    }

    fn device<'a>(id: &'a str, name: &'a str) -> Asker<'a> {
        Asker { device_id: id, device: name, user: "", user_name: "" }
    }

    fn person<'a>(id: &'a str, name: &'a str, user: &'a str) -> Asker<'a> {
        Asker { device_id: id, device: name, user, user_name: user }
    }

    #[test]
    fn the_admin_closes_a_profiles_connection_and_it_stays_closed_a_while() {
        let mut holds = Holds::default();
        let now = Instant::now();
        assert_eq!(holds.hold(now, &person("tv", "TV", "Kid"), &ask("a", 1)), HoldAnswer::Granted);
        assert_eq!(holds.of_user(now, "Kid").len(), 1);
        assert!(holds.close_user(now, "Kid", "acct"));
        assert!(holds.of_user(now, "Kid").is_empty());
        // What played hears it was closed, then the profile is refused, even its own new ask.
        assert_eq!(holds.hold(now, &person("tv", "TV", "Kid"), &ask("a", 1)), HoldAnswer::Taken { device: String::new() });
        assert_eq!(holds.hold(now, &person("tv", "TV", "Kid"), &quietly("b")), HoldAnswer::Closed);
        // Another user has the connection now.
        assert_eq!(holds.hold(now, &person("phone", "Phone", "Parent"), &ask("c", 1)), HoldAnswer::Granted);
        let later = now + CLOSED_LASTS + Duration::from_secs(1);
        assert_eq!(holds.hold(later, &person("tv", "TV", "Kid"), &quietly("d")), HoldAnswer::Granted);
    }

    #[test]
    fn a_user_takes_their_own_connection_but_never_anothers() {
        let mut holds = Holds::default();
        let now = Instant::now();
        assert_eq!(holds.hold(now, &person("tv", "TV", "Kid"), &ask("a", 1)), HoldAnswer::Granted);
        // Another user finds it full, and is told who has it.
        let HoldAnswer::Full { holders, .. } = holds.hold(now, &person("pc", "PC", "Dad"), &ask("b", 1)) else { panic!("full") };
        assert_eq!(holder_label(&holders[0]), "Kid on TV");
        // A preview the phone starts by itself does not take it.
        assert!(matches!(holds.hold(now, &person("phone", "Phone", "Kid"), &quietly("q")), HoldAnswer::Full { .. }));
        // The same user choosing to play on another device takes it, and the TV hears so at its next hold.
        assert_eq!(holds.hold(now, &person("phone", "Phone", "Kid"), &ask("c", 1)), HoldAnswer::Granted);
        assert_eq!(holds.hold(now, &person("tv", "TV", "Kid"), &ask("a", 1)), HoldAnswer::Taken { device: "Phone".into() });
        // Kid taking it back on the TV is the same again, the other way.
        assert_eq!(holds.hold(now, &person("tv", "TV", "Kid"), &ask("a2", 1)), HoldAnswer::Granted);
        assert_eq!(holds.hold(now, &person("phone", "Phone", "Kid"), &ask("c", 1)), HoldAnswer::Taken { device: "TV".into() });
    }

    #[test]
    fn without_profiles_each_device_is_its_own_user() {
        let mut holds = Holds::default();
        let now = Instant::now();
        holds.hold(now, &device("tv", "TV"), &ask("a", 1));
        assert!(matches!(holds.hold(now, &device("pc", "PC"), &ask("b", 1)), HoldAnswer::Full { .. }));
    }

    #[test]
    fn status_says_how_full_each_account_is_for_this_user() {
        let mut holds = Holds::default();
        let now = Instant::now();
        holds.hold(now, &person("tv", "TV", "Kid"), &ask("a", 1));
        let asks = vec![AccountAsk { account: "acct".into(), max: 0 }, AccountAsk { account: "other".into(), max: 2 }];
        let HoldAnswer::Status { accounts } = holds.status(now, &person("pc", "PC", "Dad"), &asks) else { panic!("status") };
        assert_eq!(accounts[0].max, 1, "the limit a holder gave");
        assert!(accounts[0].full_for_me());
        assert!(!accounts[1].full_for_me());
        let HoldAnswer::Status { accounts } = holds.status(now, &person("phone", "Phone", "Kid"), &asks) else { panic!("status") };
        assert!(accounts[0].own && !accounts[0].full_for_me(), "Kid may take Kid's own");
        let HoldAnswer::Status { accounts } = holds.status(now, &person("tv", "TV", "Kid"), &asks) else { panic!("status") };
        assert!(accounts[0].holders.is_empty(), "a device's own hold is left out");
    }

    #[test]
    fn launch_picks_the_next_playlist_with_a_connection_free() {
        let full = AccountUse { account: "x".into(), max: 1, holders: vec![StreamHolder { hold: "h".into(), device: "TV".into(), title: String::new(), user: String::new(), idle: false }], own: false };
        let free = AccountUse { holders: Vec::new(), ..full.clone() };
        let uses = HashMap::from([(1, full.clone()), (2, full.clone()), (3, free)]);
        assert_eq!(pick_free(4, 0, &uses, Some(0)), None, "the open one is free");
        assert_eq!(pick_free(4, 1, &uses, Some(0)), Some(Some(3)));
        let uses = HashMap::from([(1, full.clone()), (2, full)]);
        assert_eq!(pick_free(3, 1, &uses, Some(0)), Some(None), "only the demo is left");
        assert_eq!(pick_free(3, 1, &uses, None), Some(Some(0)), "an M3U playlist has no limit");
    }

    #[test]
    fn an_account_fills_and_says_who_holds_it() {
        let mut holds = Holds::default();
        let now = Instant::now();
        assert_eq!(holds.hold(now, &device("tv", "TV"), &ask("a", 2)), HoldAnswer::Granted);
        assert_eq!(holds.hold(now, &device("pc", "PC"), &ask("b", 2)), HoldAnswer::Granted);
        let HoldAnswer::Full { max, holders } = holds.hold(now, &device("box", "Box"), &ask("c", 2)) else { panic!("should be full") };
        assert_eq!(max, 2);
        assert_eq!(holders.iter().map(|holder| holder.device.as_str()).collect::<Vec<_>>(), ["TV", "PC"]);
        assert_eq!(holders[0].title, "Title a");
        // Saying so again keeps a hold, and a release frees one.
        assert_eq!(holds.hold(now, &device("tv", "TV"), &ask("a", 2)), HoldAnswer::Granted);
        holds.release(now, "b");
        assert!(matches!(holds.hold(now, &device("box", "Box"), &ask("c", 2)), HoldAnswer::Full { .. }), "kept for PC's user (#64)");
        assert_eq!(holds.hold(now + IDLE_LASTS + Duration::from_secs(1), &device("box", "Box"), &ask("c", 2)), HoldAnswer::Granted);
    }

    #[test]
    fn a_hold_not_said_again_runs_out() {
        let mut holds = Holds::default();
        let now = Instant::now();
        holds.hold(now, &device("tv", "TV"), &ask("a", 1));
        assert!(matches!(holds.hold(now, &device("pc", "PC"), &ask("b", 1)), HoldAnswer::Full { .. }));
        // It stays with the TV's user for two minutes from when it was last said (#64).
        assert!(matches!(holds.hold(now + HOLD_LASTS + Duration::from_secs(1), &device("pc", "PC"), &ask("b", 1)), HoldAnswer::Full { .. }));
        assert_eq!(holds.hold(now + IDLE_LASTS + Duration::from_secs(1), &device("pc", "PC"), &ask("b", 1)), HoldAnswer::Granted);
    }

    #[test]
    fn a_stopped_connection_stays_with_its_user_for_two_minutes() {
        let mut holds = Holds::default();
        let now = Instant::now();
        holds.hold(now, &person("tv", "TV", "Kid"), &ask("a", 1));
        holds.release(now, "a");
        assert!(holds.playing(now).is_empty(), "nothing plays");
        // Another user finds it in use, and is told it is idle.
        let HoldAnswer::Full { holders, .. } = holds.hold(now, &person("pc", "PC", "Dad"), &quietly("b")) else { panic!("full") };
        assert!(holders[0].idle);
        let HoldAnswer::Status { accounts } = holds.status(now, &person("pc", "PC", "Dad"), &[AccountAsk { account: "acct".into(), max: 0 }]) else { panic!("status") };
        assert!(accounts[0].full_for_me());
        // Kid has it back on another device, without taking anything.
        assert_eq!(holds.hold(now, &person("phone", "Phone", "Kid"), &quietly("c")), HoldAnswer::Granted);
        holds.release(now, "c");
        // After two minutes it is free for anyone.
        let later = now + IDLE_LASTS + Duration::from_secs(1);
        assert_eq!(holds.hold(later, &person("pc", "PC", "Dad"), &quietly("b")), HoldAnswer::Granted);
    }

    #[test]
    fn a_full_account_never_stops_what_plays_elsewhere() {
        let mut holds = Holds::default();
        let now = Instant::now();
        holds.hold(now, &device("tv", "TV"), &ask("a", 1));
        // An older app may still send a hold to take over. It is ignored.
        let older = serde_json::json!({ "op": "hold", "hold": "b", "account": "acct", "max": 1, "title": "Film", "take": "a" });
        let request: StreamRequest = serde_json::from_value(older).unwrap();
        assert!(matches!(holds.hold(now, &device("pc", "Office PC"), &request), HoldAnswer::Full { .. }));
        assert_eq!(holds.hold(now, &device("tv", "TV"), &ask("a", 1)), HoldAnswer::Granted);
    }

    #[test]
    fn a_device_holds_one_at_a_time_and_no_limit_never_fills() {
        let mut holds = Holds::default();
        let now = Instant::now();
        holds.hold(now, &device("tv", "TV"), &ask("a", 1));
        // The TV's next stream replaces a hold it forgot to release.
        assert_eq!(holds.hold(now, &device("tv", "TV"), &ask("a2", 1)), HoldAnswer::Granted);
        assert_eq!(holds.playing(now).len(), 1);
        for n in 0..5 {
            let id = format!("d{n}");
            assert_eq!(holds.hold(now, &device(&id, "D"), &ask(&format!("h{n}"), 0)), HoldAnswer::Granted);
        }
        holds.forget_device("tv");
        assert_eq!(holds.playing(now).len(), 5);
    }

    #[test]
    fn an_account_is_named_without_its_username() {
        let account = XtreamAccount::new("http://Panel.example:8080/", "alice", "secret").unwrap();
        let key = account_key(&account);
        assert!(!key.contains("alice"));
        assert_eq!(key, account_key(&XtreamAccount::new("http://panel.example:8080", "alice", "other").unwrap()));
        assert_ne!(key, account_key(&XtreamAccount::new("http://panel.example:8080", "bob", "secret").unwrap()));
    }
}
