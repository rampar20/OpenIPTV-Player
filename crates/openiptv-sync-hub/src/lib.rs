//! IPTV-Sync Hub: holds a list of playlists and settings for its clients, edited on its admin
//! page, which also manages who is paired. It runs as its own program (`main.rs`, for Docker)
//! or inside the desktop app, through `RunningHub`. See docs/SYNC_HUB.md.

mod admin;
mod auth;
mod backup;
mod http;
mod own;
mod people;
mod store;
pub mod updates;
mod watch;

use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use openiptv_core::sync::server::HubServer;
use openiptv_lan::Announcer;

use auth::Auth;
use http::read_request;

/// The admin page's port in Docker.
pub const DEFAULT_ADMIN_PORT: u16 = 8080;

/// How to run a hub.
#[derive(Clone)]
pub struct HubOptions {
    /// Where its state lives. Made if missing, and readable only by this user.
    pub data: PathBuf,
    pub admin_port: u16,
    pub sync_port: u16,
    /// What devices call it. None keeps the saved name, or the computer's name.
    pub name: Option<String>,
    /// A username and password that replace the setup page.
    pub admin_login: Option<(String, String)>,
    /// In a container with its own network, whose addresses no TV can reach.
    pub bridged: bool,
    /// Roaming profiles, which every hub offers, the desktop's too since 0.1.56 (#77). Off, any
    /// saved profiles stay turned off.
    pub profiles: bool,
    /// Where to read new TV builds from, with the hub's own token. None offers no updates.
    pub updates: Option<updates::UpdateSource>,
    /// Watch, the hub's player for browsers and phones, at /watch/. Off unless asked for, as by
    /// `OPENIPTV_WATCH=true`.
    pub watch: bool,
    /// Its address behind a reverse proxy, such as `hub.example.com` (#99), as by
    /// `OPENIPTV_PUBLIC_URL`. Announced on the network, so a device that finds the hub offers it
    /// beside the local address. None for none.
    pub public_url: Option<String>,
}

pub struct Hub {
    auth: Auth,
    server: HubServer,
    sync_port: u16,
    bridged: bool,
    /// See `HubOptions::profiles`.
    profiles: bool,
    /// Uploaded M3U files, by token. See core's `sync::hub_files`.
    files: PathBuf,
    /// Its data folder, which a backup comes from and is restored into (#102).
    data: PathBuf,
    /// Dropping it stops the announcing. Started again after a restore, which may bring
    /// another name and id.
    announcer: std::sync::Mutex<Option<Announcer>>,
    /// What the admin page says about TV updates.
    updates: std::sync::Mutex<updates::UpdateStatus>,
    /// The hub's own player for browsers. See `watch`.
    watch: watch::Watch,
    /// See `HubOptions::watch`.
    watch_on: bool,
    /// See `HubOptions::public_url`, written out whole, as `https://hub.example.com`.
    public_url: String,
}

impl Hub {
    /// Announces the hub on the network again, under the name and id it has now.
    fn announce(&self) {
        let data = self.server.data();
        let mut announcer = self.announcer.lock().expect("announcer");
        // The old one stops first, so the two do not answer for the same name.
        announcer.take();
        *announcer = Announcer::start(&data.name, &data.hub_id, self.sync_port, &self.public_url);
    }
}

/// The reverse proxy's address as devices use it (#99): `hub.example.com` is
/// `https://hub.example.com`, as a phone signing in takes it. Empty for none, or for one that is
/// not an address, which the log mentions.
pub fn public_address(text: Option<&str>) -> String {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
        return String::new();
    };
    match openiptv_core::sync::client::hub_address(text) {
        Ok(address) => address.url,
        Err(_) => {
            eprintln!("Ignoring the public address \"{text}\": it is not a web address.");
            String::new()
        }
    }
}

/// A hub serving its admin page and devices until it is dropped.
pub struct RunningHub {
    hub: Arc<Hub>,
    admin_port: u16,
    stop: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl RunningHub {
    /// Starts both ports and announces the hub. The error is written for whoever runs it.
    pub fn start(options: HubOptions) -> Result<Self, String> {
        store::prepare(&options.data).map_err(|err| format!("Could not use the data folder {}: {err}", options.data.display()))?;
        let files = store::files_in(&options.data);
        store::prepare(&files).map_err(|err| format!("Could not use the folder {}: {err}", files.display()))?;
        let listener = TcpListener::bind(("0.0.0.0", options.admin_port))
            .map_err(|err| format!("Could not use port {} for the admin page: {err}", options.admin_port))?;
        let admin_port = listener.local_addr().map_err(|err| err.to_string())?.port();
        let path = store::path_in(&options.data);
        let saved = store::load(&path, options.name.as_deref()).map_err(|err| format!("Could not read {}: {err}", path.display()))?;
        let (name, id) = (saved.name.clone(), saved.hub_id.clone());
        let server = HubServer::start(saved, options.sync_port, move |state| store::save(&path, state)).map_err(|err| err.to_string())?;
        let auth = Auth::open(&options.data, options.admin_login);
        // A phone may sign in with the admin's login, as well as a profile's.
        server.set_admin_sign_in(auth.sign_in_login());
        let sync_port = server.port();
        server.serve_files(files.clone());
        if !options.profiles && server.profiles().enabled {
            // Kept, in case this data moves to a hub run on its own.
            let _ = server.edit_profiles(|profiles| {
                profiles.enabled = false;
                Ok(())
            });
        }
        let public_url = public_address(options.public_url.as_deref());
        let hub = Arc::new(Hub {
            auth,
            sync_port,
            bridged: options.bridged,
            profiles: options.profiles,
            files,
            data: options.data.clone(),
            announcer: std::sync::Mutex::new(Announcer::start(&name, &id, sync_port, &public_url)),
            server,
            updates: Default::default(),
            watch: watch::Watch::new(&options.data, options.watch),
            watch_on: options.watch,
            public_url,
        });
        if options.watch {
            watch::start(&hub);
        }
        own::sweep_files(&hub);
        own::keep_expiry(&hub);
        updates::start(&hub, updates::dir_in(&options.data), options.updates.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let (loop_hub, loop_stop) = (Arc::clone(&hub), Arc::clone(&stop));
        let accepting = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if loop_stop.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let hub = Arc::clone(&loop_hub);
                std::thread::spawn(move || handle(stream, &hub));
            }
        });
        Ok(Self { hub, admin_port, stop, accepting: Some(accepting) })
    }

    pub fn admin_port(&self) -> u16 {
        self.admin_port
    }

    pub fn sync_port(&self) -> u16 {
        self.hub.sync_port
    }

    pub fn name(&self) -> String {
        self.hub.server.data().name
    }

    /// While no login is chosen, the token the setup page asks for.
    pub fn setup_token(&self) -> Option<String> {
        self.hub.auth.needs_setup().then(|| self.hub.auth.setup_token().map(str::to_string)).flatten()
    }

    pub fn client_count(&self) -> usize {
        self.hub.server.data().clients.len()
    }

    pub fn playlist_count(&self) -> usize {
        self.hub.server.own_list().map_or(0, |list| list.playlists.len())
    }

    /// Takes in the PC running this hub as one of its devices (#83), and returns what it
    /// follows the hub with. The first time, the PC's own playlists join the hub's list, with
    /// their categories and locks, and a hub with no list yet takes the PC's settings too, so
    /// following it changes nothing on the PC. Playlists the hub already has are left as they are.
    pub fn adopt_host(&self, own: &openiptv_core::sync::SyncPayload, name: &str) -> openiptv_core::sync::server::HostLink {
        let link = self.hub.server.host_device(name);
        if link.new {
            if let Err(err) = import_playlists(&self.hub.server, own) {
                eprintln!("Could not add this PC's playlists to the Sync Hub: {err}");
            }
        }
        link
    }

    /// Blocks until the process ends, for the program on its own.
    pub fn wait(mut self) {
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
    }
}

/// Adds the playlists in `own` that the hub's list lacks, as `adopt_host` does.
fn import_playlists(server: &HubServer, own: &openiptv_core::sync::SyncPayload) -> Result<(), String> {
    let fresh = server.own_list().is_none();
    server.edit_own_list(|list| {
        if fresh {
            list.settings = own.settings.clone();
        }
        for playlist in &own.playlists {
            if list.playlists.iter().any(|known| known.id == playlist.id) {
                continue;
            }
            list.playlists.push(playlist.clone());
            if let Some(prefs) = own.prefs.get(&playlist.id) {
                list.prefs.insert(playlist.id.clone(), prefs.clone());
            }
        }
        Ok(())
    })
}

impl Drop for RunningHub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the accept loop, which then sees it should stop and lets go of the port.
        let _ = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.admin_port).into(), Duration::from_secs(1));
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
    }
}

fn handle(mut stream: TcpStream, hub: &Hub) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let upload = |request: &http::Request| {
        let length: usize = request.header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
        (request.path == admin::UPLOAD_PATH || request.path == admin::RESTORE_PATH) && hub.auth.session_of(request).is_some() || request.path.starts_with("/v1/") && length <= http::MAX_DEVICE_BODY
    };
    if let Some(request) = read_request(&mut stream, upload) {
        admin::route(&mut stream, hub, &request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_lets_go_of_its_ports_when_dropped() {
        let data = std::env::temp_dir().join(format!("openiptv-hub-lib-{}", uuid::Uuid::new_v4()));
        let options = || HubOptions { data: data.clone(), admin_port: 0, sync_port: 0, name: Some("Test Hub".into()), admin_login: None, bridged: false, profiles: true, updates: None, watch: false, public_url: None };
        let hub = RunningHub::start(options()).unwrap();
        assert_eq!(hub.name(), "Test Hub");
        assert!(hub.setup_token().is_some());
        let admin_port = hub.admin_port();
        let page = std::net::TcpStream::connect(("127.0.0.1", admin_port));
        assert!(page.is_ok());
        drop(page);
        drop(hub);
        assert!(TcpListener::bind(("0.0.0.0", admin_port)).is_ok(), "the admin port is free again");
        std::fs::remove_dir_all(data).unwrap();
    }

    /// The PC running the hub follows it (#83): taken in once, bringing its playlists, then kept.
    #[test]
    fn the_host_pc_brings_its_playlists_once_and_cannot_be_removed() {
        use openiptv_core::playlist::{PlaylistKind, SavedPlaylist};
        use openiptv_core::sync::SyncPayload;
        let data = std::env::temp_dir().join(format!("openiptv-hub-lib-{}", uuid::Uuid::new_v4()));
        let options = HubOptions { data: data.clone(), admin_port: 0, sync_port: 0, name: Some("Den".into()), admin_login: None, bridged: false, profiles: true, updates: None, watch: false, public_url: None };
        let hub = RunningHub::start(options).unwrap();
        let mut state = openiptv_core::settings::Persisted {
            playlists: vec![SavedPlaylist { id: "mine".into(), name: "Mine".into(), kind: PlaylistKind::M3uUrl("http://example.com/list.m3u".into()), expires: None, epg_url: String::new() }],
            time_format_24h: true,
            ..Default::default()
        };
        let first = hub.adopt_host(&SyncPayload::from_state(&state), "Den PC");
        assert!(first.new);
        let list = hub.hub.server.own_list().unwrap();
        assert_eq!(list.playlists.iter().map(|playlist| playlist.id.as_str()).collect::<Vec<_>>(), ["mine"]);
        assert!(list.settings.time_format_24h, "a hub with no list takes the PC's settings");
        // Later, the hub's list is left as it is, and the PC is the same device.
        state.playlists[0].id = "other".into();
        let again = hub.adopt_host(&SyncPayload::from_state(&state), "Den PC");
        assert!(!again.new);
        assert_eq!(again.device_id, first.device_id);
        assert_eq!(hub.hub.server.own_list().unwrap().playlists.len(), 1);
        assert!(!hub.hub.server.remove_client(&first.device_id));
        assert_eq!(hub.client_count(), 1);
        drop(hub);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// A renewed account's expiry reaches the hub's list, and a panel giving none keeps the
    /// date it had (#103).
    #[test]
    fn a_new_expiry_from_the_panel_replaces_the_old_one() {
        use openiptv_core::playlist::{PlaylistKind, SavedPlaylist};
        use openiptv_core::sync::SyncPayload;
        let data = std::env::temp_dir().join(format!("openiptv-hub-lib-{}", uuid::Uuid::new_v4()));
        let options = HubOptions { data: data.clone(), admin_port: 0, sync_port: 0, name: None, admin_login: None, bridged: false, profiles: true, updates: None, watch: false, public_url: None };
        let hub = RunningHub::start(options).unwrap();
        let state = openiptv_core::settings::Persisted {
            playlists: vec![SavedPlaylist { id: "mine".into(), name: "Mine".into(), kind: PlaylistKind::M3uUrl("http://example.com/list.m3u".into()), expires: Some("2026-12-01".into()), epg_url: String::new() }],
            ..Default::default()
        };
        hub.adopt_host(&SyncPayload::from_state(&state), "Den PC");
        let expires = || hub.hub.server.own_list().unwrap().playlists[0].expires.clone();
        own::record_expiry(&hub.hub, "mine", None);
        assert_eq!(expires().as_deref(), Some("2026-12-01"));
        own::record_expiry(&hub.hub, "mine", Some("2027-12-01".into()));
        assert_eq!(expires().as_deref(), Some("2027-12-01"));
        drop(hub);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// A backup made on one hub and restored on a new one brings its devices, profiles with
    /// their favourites, admin login, and uploaded files (#102).
    #[test]
    fn a_backup_restores_everything_on_a_new_hub() {
        use openiptv_core::sync::profiles::{ProfileDoc, Stamped};
        let folder = |name: &str| std::env::temp_dir().join(format!("openiptv-hub-backup-{name}-{}", uuid::Uuid::new_v4()));
        let options = |data: &PathBuf| HubOptions { data: data.clone(), admin_port: 0, sync_port: 0, name: None, admin_login: None, bridged: false, profiles: true, updates: None, watch: false, public_url: None };
        let (old_data, new_data) = (folder("old"), folder("new"));
        let old = RunningHub::start(options(&old_data)).unwrap();
        std::fs::write(old_data.join("admin.txt"), "boss
hash
").unwrap();
        std::fs::write(store::files_in(&old_data).join("abc123.m3u"), "#EXTM3U
").unwrap();
        let body = serde_json::json!({ "name": "Ann", "password": "password1" });
        assert!(matches!(people::admin(&old.hub, "enable", &body), own::Done::Status(_)));
        old.hub.server.edit_profiles(|profiles| {
            let mut doc = ProfileDoc::default();
            doc.playlists.entry("p".into()).or_default().favorites = Stamped { at: 5, value: vec!["film".into()] };
            profiles.list[0].doc = doc;
            Ok(())
        }).unwrap();
        let bytes = backup::make(&old.hub, &old_data).unwrap();
        let before = old.hub.server.data();
        drop(old);

        let new = RunningHub::start(options(&new_data)).unwrap();
        assert!(new.setup_token().is_some());
        assert_ne!(new.hub.server.data().hub_id, before.hub_id);
        let unpacked = backup::read(&bytes).unwrap();
        assert!(format!("{unpacked:?}").contains("abc123.m3u"), "uploaded files are in it");
        backup::restore(&new.hub, &new_data, unpacked).unwrap();
        assert_eq!(new.hub.server.data(), before, "the hub's id, devices, and profiles come back");
        assert_eq!(new.hub.server.profiles().list[0].doc.playlists["p"].favorites.value, vec!["film"]);
        assert_eq!(new.hub.auth.admin_name().as_deref(), Some("boss"));
        assert!(!new.hub.auth.needs_setup());
        assert!(!store::files_in(&new_data).join("abc123.m3u").exists(), "a file no playlist uses is swept away");
        let saved = store::load(&store::path_in(&new_data), None).unwrap();
        assert_eq!(saved.profiles, before.profiles, "and it is saved");
        drop(new);
        for data in [old_data, new_data] {
            std::fs::remove_dir_all(data).unwrap();
        }
    }

    /// The desktop's hub syncs playlists and settings only: saved profiles go off, and stay off.
    #[test]
    fn a_hub_without_profiles_turns_them_off_and_will_not_turn_them_on() {
        let data = std::env::temp_dir().join(format!("openiptv-hub-lib-{}", uuid::Uuid::new_v4()));
        let options = |profiles| HubOptions { data: data.clone(), admin_port: 0, sync_port: 0, name: None, admin_login: None, bridged: false, profiles, updates: None, watch: false, public_url: None };
        let hub = RunningHub::start(options(true)).unwrap();
        let body = serde_json::json!({ "name": "Ann", "password": "password1" });
        assert!(matches!(people::admin(&hub.hub, "enable", &body), own::Done::Status(_)));
        assert!(hub.hub.server.profiles().enabled);
        drop(hub);
        let hub = RunningHub::start(options(false)).unwrap();
        let profiles = hub.hub.server.profiles();
        assert!(!profiles.enabled, "turned off on start");
        assert_eq!(profiles.list.len(), 1, "but kept");
        assert!(matches!(people::admin(&hub.hub, "enable", &serde_json::json!({})), own::Done::Refused(_)));
        assert!(people::logins(&hub.hub).is_empty());
        assert_eq!(people::view(&hub.hub)["allowed"], false);
        drop(hub);
        std::fs::remove_dir_all(data).unwrap();
    }
}
