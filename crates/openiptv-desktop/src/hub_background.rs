//! The Sync Hub in its own process (#77). `openiptv --sync-hub` runs the hub this computer's
//! settings describe, with no window, so remote devices can still reach it after the app closes,
//! and an entry starts it again when the viewer signs in.
//!
//! It writes how it is to `background.json` in the hub's folder every few seconds, and stops once
//! `background.stop` appears there, which the app writes when it wants it gone.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use openiptv_sync_hub::RunningHub;
use serde::{Deserialize, Serialize};

use crate::persist;
use openiptv_core::tf;

/// The command-line flag that runs the hub instead of the window.
pub const FLAG: &str = "--sync-hub";
/// How often the running hub writes its status.
const WRITE_EVERY: Duration = Duration::from_secs(3);
/// A status older than this is from a hub that is no longer running.
const FRESH_FOR: u64 = 12;

/// What the background hub says about itself.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Status {
    pub pid: u32,
    /// Seconds since 1970 when it was written.
    pub written: u64,
    pub name: String,
    pub admin_port: u16,
    pub sync_port: u16,
    /// Until the admin login is chosen, the token its setup page asks for.
    pub setup_token: Option<String>,
    pub clients: usize,
    pub playlists: usize,
    /// Why it could not start, if it could not.
    pub error: String,
    /// Still waiting for its ports.
    pub starting: bool,
    /// What this PC follows the hub with (#83).
    #[serde(default)]
    pub host: Option<openiptv_core::sync::server::HostLink>,
}

fn status_path() -> PathBuf {
    persist::sync_hub_dir().join("background.json")
}

fn stop_path() -> PathBuf {
    persist::sync_hub_dir().join("background.stop")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

fn write_status(status: &Status) {
    let path = status_path();
    let Ok(text) = serde_json::to_string(status) else {
        return;
    };
    // Written beside it and moved over it, so the app never reads half a file.
    let temporary = path.with_extension("json.new");
    if fs::write(&temporary, text).is_ok() {
        let _ = fs::rename(&temporary, &path);
    }
}

/// What the background hub last wrote, while it is running or has just failed to start.
pub fn status() -> Option<Status> {
    let text = fs::read_to_string(status_path()).ok()?;
    let status: Status = serde_json::from_str(&text).ok()?;
    (now().saturating_sub(status.written) <= FRESH_FOR).then_some(status)
}

/// Runs the hub until the app asks it to stop. Called instead of opening the window.
pub fn run() {
    let _ = fs::create_dir_all(persist::sync_hub_dir());
    if status().is_some_and(|other| other.error.is_empty()) {
        // One is running already.
        return;
    }
    let _ = fs::remove_file(stop_path());
    let state = persist::load_quietly();
    let options = crate::sync_host::hub_options(&state);
    // The app's own hub may still be letting go of the ports.
    let started = Instant::now();
    let hub = loop {
        match RunningHub::start(options.clone()) {
            Ok(hub) => break hub,
            Err(_) if started.elapsed() < Duration::from_secs(15) && !stop_path().exists() => {
                write_status(&Status { pid: std::process::id(), written: now(), starting: true, ..Status::default() });
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(err) => {
                write_status(&Status { pid: std::process::id(), written: now(), error: tf!("The Sync Hub could not start. {err}", err), ..Status::default() });
                let _ = fs::remove_file(stop_path());
                return;
            }
        }
    };
    let host = hub.adopt_host(&crate::sync_host::host_payload(&state), &crate::sync_host::device_name());
    let mut last_write: Option<Instant> = None;
    loop {
        if stop_path().exists() {
            break;
        }
        if last_write.is_none_or(|at| at.elapsed() >= WRITE_EVERY) {
            write_status(&Status {
                pid: std::process::id(),
                written: now(),
                name: hub.name(),
                admin_port: hub.admin_port(),
                sync_port: hub.sync_port(),
                setup_token: hub.setup_token(),
                clients: hub.client_count(),
                playlists: hub.playlist_count(),
                error: String::new(),
                starting: false,
                host: Some(host.clone()),
            });
            last_write = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    drop(hub);
    let _ = fs::remove_file(status_path());
    let _ = fs::remove_file(stop_path());
}

/// Starts the background hub as its own process, with no window.
pub fn start() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let _ = fs::create_dir_all(persist::sync_hub_dir());
    let _ = fs::remove_file(stop_path());
    let mut command = std::process::Command::new(exe);
    command.arg(FLAG).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Its own process group, with no console, so closing the app leaves it running.
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own session, so closing the app's terminal leaves it running.
        command.process_group(0);
    }
    command.spawn().map(|_| ()).map_err(|err| tf!("The Sync Hub could not start in the background. {err}", err))
}

/// Asks the background hub to stop, and waits up to a few seconds for it to go. False when it
/// was still running when the wait ended.
pub fn stop() -> bool {
    if status().is_none() {
        return true;
    }
    let _ = fs::write(stop_path(), b"stop");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if !status_path().exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The name of the sign-in entry. A dev-mcp build has its own, so testing never replaces the
/// real one.
fn entry_name() -> &'static str {
    if cfg!(feature = "dev-mcp") {
        "OpenIPTV Sync Hub (dev)"
    } else {
        "OpenIPTV Sync Hub"
    }
}

/// Starts the background hub when the viewer signs in to this computer, or stops doing so.
pub fn set_autostart(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let mut command = std::process::Command::new("reg");
        if on {
            let exe = std::env::current_exe().map_err(|err| err.to_string())?;
            let line = format!("\"{}\" {FLAG}", exe.display());
            command.args(["add", RUN, "/v", entry_name(), "/t", "REG_SZ", "/d", &line, "/f"]);
        } else {
            command.args(["delete", RUN, "/v", entry_name(), "/f"]);
        }
        let done = command.creation_flags(CREATE_NO_WINDOW).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        return match done {
            Ok(status) if status.success() || !on => Ok(()),
            Ok(_) => Err("Windows did not let the Sync Hub start at sign-in.".into()),
            Err(err) => Err(err.to_string()),
        };
    }
    #[cfg(target_os = "linux")]
    {
        let Some(folder) = dirs::config_dir().map(|config| config.join("autostart")) else {
            return Err("No autostart folder.".into());
        };
        let file = folder.join(format!("{}.desktop", entry_name().to_lowercase().replace([' ', '(', ')'], "-").trim_end_matches('-')));
        if !on {
            let _ = fs::remove_file(&file);
            return Ok(());
        }
        // An AppImage is started through itself, and a Flatpak through flatpak.
        let exec = if let Ok(id) = std::env::var("FLATPAK_ID") {
            format!("flatpak run {id} {FLAG}")
        } else if let Some(image) = std::env::var_os("APPIMAGE") {
            format!("\"{}\" {FLAG}", PathBuf::from(image).display())
        } else {
            let exe = std::env::current_exe().map_err(|err| err.to_string())?;
            format!("\"{}\" {FLAG}", exe.display())
        };
        let text = format!("[Desktop Entry]\nType=Application\nName={}\nComment=Keeps the OpenIPTV Sync Hub running for this computer's other devices\nExec={exec}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n", entry_name());
        fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
        return fs::write(&file, text).map_err(|err| err.to_string());
    }
    #[allow(unreachable_code)]
    {
        let _ = on;
        Ok(())
    }
}
