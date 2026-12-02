//! Runs settings sync for the desktop: fetching from a Sync Hub while this PC is a client, or
//! running a Sync Hub in the app for other devices. The protocol lives in `openiptv-core`, and
//! the hub in `openiptv-sync-hub`.

use openiptv_core::tf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use openiptv_core::settings::{HubSettings, Persisted, SyncClientState, SyncRole, SyncSettings};
use openiptv_core::sync::client::{self, Fetched};
use openiptv_core::sync::profiles::{ProfileDoc, ProfileSync};
use openiptv_core::sync;
use openiptv_core::Error;
use openiptv_lan::Finder;
use openiptv_sync_hub::{HubOptions, RunningHub};

pub use openiptv_lan::FoundServer;

pub const OFFLINE: &str = "Sync Hub offline. Using local settings.";
const STILL_ON_HUB: &str = "The Sync Hub could not be reached, so it still lists this PC. Remove it on the hub's admin page.";
const UP_TO_DATE: &str = "Up to date.";

enum Work {
    Paired(Box<openiptv_core::Result<SyncClientState>>),
    Fetched(openiptv_core::Result<Fetched>),
    /// The hub did not answer where it paired, and was found at this address instead.
    Moved(String, u16),
}

/// How long to listen for the hub's announcement when it stops answering.
const LOOK_FOR: Duration = Duration::from_secs(4);

/// The paired hub at another address on this network, as its announcement and a sealed reply
/// confirm. Blocks for up to `LOOK_FOR` and then on the network.
fn find_moved_hub(link: &SyncClientState) -> Option<(String, u16)> {
    let finder = Finder::start()?;
    let started = Instant::now();
    let mut tried = Vec::new();
    while started.elapsed() < LOOK_FOR {
        for server in finder.list() {
            if server.id != link.server_id || tried.contains(&server) {
                continue;
            }
            tried.push(server.clone());
            if client::moved_to(link, &server.host, server.port) {
                return Some((server.host, server.port));
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    None
}

/// The options the hub this PC runs takes from its settings (#77): those the hub run on its own
/// takes from its environment, as in Docker, with profiles always offered.
pub fn hub_options(state: &Persisted) -> HubOptions {
    let hub = &state.sync.hub;
    HubOptions {
        data: crate::persist::sync_hub_dir(),
        admin_port: hub.admin_port,
        sync_port: state.sync.port,
        name: Some(hub.name.trim().to_string()).filter(|name| !name.is_empty()),
        admin_login: None,
        bridged: false,
        profiles: true,
        updates: update_source(hub),
        watch: hub.watch,
        public_url: Some(hub.public_url.trim().to_string()).filter(|url| !url.is_empty()),
    }
}

/// Where paired Android devices' updates come from, when offered: the repository given, else
/// the project's own.
fn update_source(hub: &HubSettings) -> Option<openiptv_sync_hub::updates::UpdateSource> {
    use openiptv_core::update::Repository;
    if !hub.updates {
        return None;
    }
    let address = hub.update_repo.trim();
    let repository = if address.is_empty() { Repository::project() } else { Repository::parse(address, None).ok()? };
    Some(openiptv_sync_hub::updates::UpdateSource { repository, token: hub.update_token.trim().to_string() })
}

/// Why a repository address will not do, for the Sync window.
pub fn repository_problem(address: &str) -> Option<String> {
    let address = address.trim();
    if address.is_empty() {
        return None;
    }
    openiptv_core::update::Repository::parse(address, None).err().map(|err| err.to_string())
}

/// The hub this PC runs, as the Sync screen shows it.
#[derive(Default)]
pub struct HubView {
    pub running: bool,
    /// Runs in its own process, which stays after the app closes.
    pub background: bool,
    /// Waiting for its ports, or for the background process to answer.
    pub starting: bool,
    /// Watch, the browser player, is on.
    pub watch: bool,
    /// Why it is not running.
    pub error: String,
    pub name: String,
    /// The admin page on this PC.
    pub admin_url: String,
    /// The same page and the address devices use, from other computers.
    pub addresses: Vec<String>,
    pub sync_port: u16,
    /// Until the admin login is chosen, the token its setup page asks for.
    pub setup_token: Option<String>,
    pub clients: usize,
    pub playlists: usize,
}

/// What the Sync screen shows.
#[derive(Default)]
pub struct SyncView {
    pub role: SyncRole,
    pub error: String,
    pub linked_with: Option<String>,
    pub status: String,
    pub busy: bool,
    pub found: Vec<FoundServer>,
    pub hub: HubView,
    /// The hub this PC could remove (#98), followed or set aside, by name.
    pub removable: Option<String>,
}

/// What finished since the last frame.
pub enum SyncEvent {
    Paired(SyncClientState),
    /// The paired hub answers at this address now. `sync::hub_moved` saves it.
    Moved(String, u16),
    /// The hub answered this client. `sync::understand_fetch` says what it means.
    Fetched(Fetched),
    /// The hub cannot be used, for this reason.
    Unavailable(String),
    /// The hub removed this device, which has to pair again (#77). `sync::revoked` drops the link.
    Removed(String),
    /// The hub this PC runs took it in as a device, which follows it with this link (#83).
    /// `sync::hosted` saves it.
    Hosted(SyncClientState),
}

/// What this PC brings to the hub it runs, the first time (#83): its own playlists, with their
/// categories, locks, and settings, leaving out copies of another hub's playlists.
pub fn host_payload(state: &Persisted) -> sync::SyncPayload {
    let mut payload = sync::SyncPayload::from_state(state);
    let elsewhere: Vec<String> = state.sync.parked.iter().chain(state.sync.client.iter()).flat_map(|link| link.synced_ids.clone()).collect();
    payload.playlists.retain(|playlist| !elsewhere.contains(&playlist.id));
    payload.prefs.retain(|id, _| !elsewhere.contains(id));
    payload
}

/// The link a PC follows the hub it runs with: to itself, on the hub's own port.
fn hosted_link(link: &openiptv_core::sync::server::HostLink, port: u16) -> SyncClientState {
    SyncClientState {
        server_id: link.server_id.clone(),
        server_name: link.server_name.clone(),
        host: "127.0.0.1".into(),
        port,
        device_id: link.device_id.clone(),
        key: link.key.clone(),
        ..SyncClientState::default()
    }
}

#[derive(Default)]
pub struct SyncHost {
    finder: Option<Finder>,
    work: Option<Receiver<Work>>,
    /// A device telling the hub it is going. Nothing waits for it.
    leaving: Option<Receiver<openiptv_core::Result<()>>>,
    next_fetch: Option<Instant>,
    failures: u32,
    status: String,
    error: String,
    /// What the main screen should say about sync, while it is true.
    notice: Option<String>,
    /// The hub this PC runs, while it is one and runs inside the app.
    hub: Option<RunningHub>,
    hub_error: String,
    /// The hub runs in its own process (#77), as the settings last asked.
    background: bool,
    /// What the background hub last said, read every second or so.
    background_status: Option<crate::hub_background::Status>,
    background_read: Option<Instant>,
    /// When the background hub was last started, so it is not started twice while it comes up.
    background_started: Option<Instant>,
    watch: bool,
    /// The link the hub this PC runs made for it, and the hub's port (#83).
    hosted: Option<(openiptv_core::sync::server::HostLink, u16)>,
    /// A profile on its way to the hub, and the hub's merged copy coming back.
    profile: Option<Receiver<(String, openiptv_core::Result<ProfileDoc>)>>,
}

impl SyncHost {
    /// Starts what the settings call for, and stops what they no longer do.
    pub fn start(&mut self, state: &Persisted) {
        self.finder = None;
        self.next_fetch = None;
        self.failures = 0;
        self.status.clear();
        self.error.clear();
        self.notice = None;
        let hub_role = state.sync.role == SyncRole::Hub;
        if !hub_role {
            self.hosted = None;
        }
        self.background = hub_role && state.sync.hub.background;
        self.watch = state.sync.hub.watch;
        if !hub_role || self.background {
            self.hub = None;
            self.hub_error.clear();
        }
        // The background hub stays only while this PC is a hub that runs one.
        if !self.background && self.background_running() {
            if !crate::hub_background::stop() {
                self.hub_error = "The Sync Hub running in the background did not stop.".into();
            }
            self.background_status = None;
        }
        match (state.sync.role, &state.sync.client) {
            (SyncRole::Client, Some(_)) => self.next_fetch = Some(Instant::now()),
            (SyncRole::Client, None) => self.finder = Finder::start(),
            (SyncRole::Hub, client) => {
                if client.is_some() {
                    self.next_fetch = Some(Instant::now());
                }
                if self.background {
                    self.keep_background();
                } else {
                    self.start_hub(state);
                }
            }
            (SyncRole::Off, _) => {}
        }
    }

    /// Stops the hub and starts it again with the settings as they are now, as after its
    /// options change in the Sync window.
    pub fn restart_hub(&mut self, state: &Persisted) {
        self.hub = None;
        if self.background_running() && !crate::hub_background::stop() {
            self.hub_error = "The Sync Hub running in the background did not stop.".into();
        }
        self.background_status = None;
        self.background_read = None;
        self.background_started = None;
        self.start(state);
    }

    /// Changes whether the hub starts in the background at sign-in. Tells why it could not.
    pub fn set_autostart(&mut self, on: bool) {
        if let Err(err) = crate::hub_background::set_autostart(on) {
            self.hub_error = err;
        }
    }

    fn background_running(&mut self) -> bool {
        self.read_background(true);
        self.background_status.as_ref().is_some_and(|status| status.error.is_empty())
    }

    /// Reads the background hub's status, at most every second unless asked now.
    fn read_background(&mut self, now: bool) {
        if !now && self.background_read.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.background_read = Some(Instant::now());
        self.background_status = crate::hub_background::status();
    }

    /// Starts the background hub when it is not running, as at launch or after it stopped.
    fn keep_background(&mut self) {
        self.read_background(false);
        if self.background_status.is_some() || self.background_started.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) {
            return;
        }
        self.background_started = Some(Instant::now());
        if let Err(err) = crate::hub_background::start() {
            self.hub_error = err;
        }
    }

    fn start_hub(&mut self, state: &Persisted) {
        if self.hub.is_some() {
            return;
        }
        let options = hub_options(state);
        // A hub turned off a moment ago may still be letting go of its ports.
        let mut tries = 0;
        loop {
            match RunningHub::start(options.clone()) {
                Ok(hub) => {
                    self.hosted = Some((hub.adopt_host(&host_payload(state), &device_name()), hub.sync_port()));
                    self.hub = Some(hub);
                    self.hub_error.clear();
                    return;
                }
                Err(err) if tries < 5 => {
                    tries += 1;
                    self.hub_error = err;
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(err) => {
                    self.hub_error = tf!("The Sync Hub could not start. {err}", err);
                    return;
                }
            }
        }
    }

    /// Shows a message on the Sync window, as why pairing is needed again.
    pub fn say(&mut self, message: String) {
        self.status = message;
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn pair(&mut self, host: String, port: u16, token: String) {
        if self.work.is_some() {
            return;
        }
        self.status = "Pairing...".into();
        let name = device_name();
        let (tx, rx) = mpsc::channel();
        self.work = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(Work::Paired(Box::new(client::pair_typed(&host, port, &token, &name))));
        });
    }

    /// Tells the hub this device has gone. Run this after `start`, which would clear the error.
    pub fn leave(&mut self, link: SyncClientState) {
        let (tx, rx) = mpsc::channel();
        self.leaving = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(client::leave(&link));
        });
    }

    /// Sends a profile's changes. One at a time: a profile still on its way is not sent twice.
    pub fn send_profile(&mut self, link: SyncClientState, outgoing: ProfileSync) {
        if self.profile.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.profile = Some(rx);
        std::thread::spawn(move || {
            let merged = client::sync_profile(&link, &outgoing);
            let _ = tx.send((outgoing.profile, merged));
        });
    }

    /// The hub's merged copy of a profile, once it arrives. Offline, the changes wait for next time.
    pub fn profile_answer(&mut self) -> Option<(String, ProfileDoc)> {
        let answer = match self.profile.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.profile = None;
                return None;
            }
        };
        self.profile = None;
        match answer {
            (id, Ok(doc)) => Some((id, doc)),
            (_, Err(_)) => None,
        }
    }

    pub fn refresh_now(&mut self) {
        self.next_fetch = Some(Instant::now());
        self.status = "Checking...".into();
    }

    fn start_due_work(&mut self, sync: &SyncSettings) {
        let Some(link) = sync.following().cloned().filter(|_| self.work.is_none()) else {
            return;
        };
        if !self.next_fetch.is_some_and(|due| due <= Instant::now()) {
            return;
        }
        self.next_fetch = None;
        // The profile open here decides which of the hub's playlists come, while it has profiles.
        let profile = sync.profiles.loaded.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let fetched = client::fetch_as(&link, profile.as_deref());
            // A hub that stopped answering may have a new address, as after a new DHCP lease.
            if matches!(fetched, Err(ref err) if !matches!(err, Error::SyncRevoked)) {
                if let Some((host, port)) = find_moved_hub(&link) {
                    let _ = tx.send(Work::Moved(host, port));
                    return;
                }
            }
            let _ = tx.send(Work::Fetched(fetched));
        });
        self.work = Some(rx);
    }

    fn check_leaving(&mut self) {
        let Some(result) = self.leaving.as_ref().and_then(|leaving| leaving.try_recv().ok()) else {
            return;
        };
        self.leaving = None;
        // A hub that has already forgotten this device has nothing left to remove.
        if !matches!(result, Ok(()) | Err(Error::SyncRevoked)) {
            self.error = STILL_ON_HUB.into();
        }
    }

    /// Runs each frame. Fetching happens at launch and on Refresh Settings, and on its own only
    /// to try again after the hub could not be reached.
    pub fn tick(&mut self, sync: &SyncSettings) -> Option<SyncEvent> {
        self.check_leaving();
        if self.background && sync.role == SyncRole::Hub {
            self.keep_background();
            if let Some(status) = self.background_status.as_ref().filter(|status| status.error.is_empty() && !status.starting) {
                if let Some(host) = &status.host {
                    self.hosted = Some((host.clone(), status.sync_port));
                }
            }
        }
        // A PC running a hub follows it (#83), once the hub has taken it in.
        if sync.role == SyncRole::Hub {
            if let Some((link, port)) = &self.hosted {
                let current = sync.client.as_ref().is_some_and(|client| client.device_id == link.device_id && client.server_id == link.server_id && client.port == *port);
                if !current {
                    self.next_fetch = Some(Instant::now());
                    self.failures = 0;
                    return Some(SyncEvent::Hosted(hosted_link(link, *port)));
                }
            }
        }
        self.start_due_work(sync);
        let work = self.work.as_ref()?.try_recv();
        let work = match work {
            Ok(work) => work,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.work = None;
                return None;
            }
        };
        self.work = None;
        match work {
            Work::Paired(paired) => match *paired {
                Ok(link) => {
                    self.status.clear();
                    self.failures = 0;
                    self.finder = None;
                    self.next_fetch = Some(Instant::now());
                    Some(SyncEvent::Paired(link))
                }
                Err(err) => {
                    self.status = err.to_string();
                    None
                }
            },
            Work::Fetched(Ok(fetched)) => {
                self.failures = 0;
                self.notice = None;
                self.status = UP_TO_DATE.into();
                Some(SyncEvent::Fetched(fetched))
            }
            Work::Moved(host, port) => {
                // Fetches again straight away, from the new address.
                self.next_fetch = Some(Instant::now());
                Some(SyncEvent::Moved(host, port))
            }
            Work::Fetched(Err(Error::SyncRevoked)) => {
                let message = Error::SyncRevoked.to_string();
                self.status.clone_from(&message);
                self.notice = Some(message.clone());
                Some(SyncEvent::Removed(message))
            }
            Work::Fetched(Err(err)) => {
                let first = self.failures == 0;
                self.failures += 1;
                self.status = format!("{OFFLINE} {err}");
                self.notice = Some(OFFLINE.to_string());
                self.next_fetch = Some(Instant::now() + sync::retry_delay(self.failures));
                first.then(|| SyncEvent::Unavailable(OFFLINE.to_string()))
            }
        }
    }

    /// How soon this needs another frame, even with no input.
    pub fn next_frame(&self, screen_open: bool) -> Option<Duration> {
        if self.work.is_some() || self.leaving.is_some() || self.profile.is_some() {
            return Some(Duration::from_millis(100));
        }
        if screen_open {
            return Some(Duration::from_secs(1));
        }
        self.next_fetch.map(|due| due.saturating_duration_since(Instant::now()))
    }

    fn hub_view(&self) -> HubView {
        if self.background {
            let Some(status) = self.background_status.as_ref().filter(|status| !status.starting && status.error.is_empty()) else {
                let error = self.background_status.as_ref().map(|status| status.error.clone()).filter(|error| !error.is_empty());
                return HubView {
                    background: true,
                    starting: error.is_none() && self.hub_error.is_empty(),
                    error: error.unwrap_or_else(|| self.hub_error.clone()),
                    ..HubView::default()
                };
            };
            return HubView {
                running: true,
                background: true,
                starting: false,
                watch: self.watch,
                error: self.hub_error.clone(),
                name: status.name.clone(),
                admin_url: format!("http://localhost:{}", status.admin_port),
                addresses: openiptv_lan::local_addresses(),
                sync_port: status.sync_port,
                setup_token: status.setup_token.clone(),
                clients: status.clients,
                playlists: status.playlists,
            };
        }
        let Some(hub) = &self.hub else {
            return HubView { error: self.hub_error.clone(), starting: self.hub_error.is_empty(), ..HubView::default() };
        };
        let admin = hub.admin_port();
        HubView {
            running: true,
            background: false,
            starting: false,
            watch: self.watch,
            error: String::new(),
            name: hub.name(),
            admin_url: format!("http://localhost:{admin}"),
            addresses: openiptv_lan::local_addresses(),
            sync_port: hub.sync_port(),
            setup_token: hub.setup_token(),
            clients: hub.client_count(),
            playlists: hub.playlist_count(),
        }
    }

    pub fn view(&self, state: &Persisted) -> SyncView {
        // A hub with nothing to send answers just as a current one does, and that is not good news.
        let following = state.managed_by().is_some();
        let status = match state.sync_note() {
            Some(note) if self.status == UP_TO_DATE && !following => note,
            _ => self.status.clone(),
        };
        SyncView {
            role: state.sync.role,
            error: self.error.clone(),
            linked_with: state.sync.client.as_ref().map(|link| format!("{} ({}:{})", link.server_name, link.host, link.port)),
            removable: openiptv_core::sync::has_hub(state)
                .then(|| state.sync.client.as_ref().or(state.sync.parked.as_ref()).map(|link| link.server_name.clone()))
                .flatten()
                .map(|name| if name.is_empty() { "Sync Hub".to_string() } else { name }),
            status,
            busy: self.work.is_some(),
            found: self.finder.as_ref().map(Finder::list).unwrap_or_default(),
            hub: self.hub_view(),
        }
    }
}

/// How this computer is named to other devices.
pub fn device_name() -> String {
    openiptv_lan::device_name("OpenIPTV Desktop")
}

/// Opens a page in the viewer's browser.
pub fn open_in_browser(url: &str) {
    #[cfg(target_os = "windows")]
    let opened = std::process::Command::new("explorer").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let opened = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(err) = opened {
        eprintln!("Could not open {url}: {err}");
    }
}
