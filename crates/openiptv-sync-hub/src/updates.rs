//! Keeps the newest Android build for paired devices to update from. With a repository or a
//! token set (`OPENIPTV_UPDATE_REPO`, `OPENIPTV_UPDATE_TOKEN`), the hub reads the releases at
//! start, every six hours, and when a device asks for an update, at most every ten minutes,
//! downloads a newer build into the data folder's `updates`, and keeps only that one. With
//! neither it offers nothing. See core's `update`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openiptv_core::sync::server::HubServer;
use openiptv_core::update::{self, AppUpdate, Repository};

use crate::Hub;

/// How often the releases are read.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// The least time between reads that a device asking brings on. A release published since the
/// last read was otherwise not offered for up to six hours: the device's next ask finds it.
const ASKED_GAP: Duration = Duration::from_secs(10 * 60);
/// What the newest build is described by, beside it.
const DESCRIPTION: &str = "update.json";

/// Where the releases are, and the read-only token for them, empty for a public repository.
#[derive(Clone, Debug)]
pub struct UpdateSource {
    pub repository: Repository,
    pub token: String,
}

/// What the admin page says about updates.
#[derive(Clone, Debug, Default)]
pub struct UpdateStatus {
    /// Updates are checked at all.
    pub on: bool,
    /// The version on offer, if any.
    pub offering: Option<String>,
    /// Why the last check failed, if it did.
    pub problem: Option<String>,
    /// When the releases were last read, in seconds since 1970.
    pub checked_at: Option<u64>,
    /// The page listing the releases read.
    pub releases: Option<String>,
}

pub fn dir_in(data: &Path) -> PathBuf {
    data.join("updates")
}

fn apk_path(dir: &Path, version: &str) -> PathBuf {
    dir.join(format!("OpenIPTV-{version}{}", update::APK_SUFFIX))
}

/// The build kept from before, so a restarted hub offers it straight away. Before 0.1.45 it was
/// named `-androidtv.apk`.
fn saved(dir: &Path) -> Option<(AppUpdate, PathBuf)> {
    let update: AppUpdate = serde_json::from_slice(&std::fs::read(dir.join(DESCRIPTION)).ok()?).ok()?;
    let apk = [apk_path(dir, &update.version), dir.join(format!("OpenIPTV-{}-androidtv.apk", update.version))].into_iter().find(|apk| apk.exists())?;
    Some((update, apk))
}

/// Offers the saved build, then checks for a newer one now, every six hours, and when a device
/// asks, on its own thread.
pub fn start(hub: &Arc<Hub>, dir: PathBuf, source: Option<UpdateSource>) {
    let kept = saved(&dir);
    hub.updates.lock().expect("update status").offering = kept.as_ref().map(|(update, _)| update.version.clone());
    hub.server.offer_update(kept);
    let Some(source) = source else {
        return;
    };
    {
        let mut status = hub.updates.lock().expect("update status");
        status.on = true;
        status.releases = Some(source.repository.releases_page());
    }
    let (asked, asks) = std::sync::mpsc::sync_channel(1);
    hub.server.tell_update_asked(asked);
    let hub = Arc::clone(hub);
    std::thread::spawn(move || loop {
        let server = &hub.server;
        let started = std::time::Instant::now();
        let checked = check(server, &dir, &source);
        {
            let mut status = hub.updates.lock().expect("update status");
            status.checked_at = Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs()));
            match checked {
                Ok(()) => status.problem = None,
                Err(problem) => status.problem = Some(problem),
            }
            status.offering = server.update_offered().map(|update| update.version);
        }
        wait_for_next(&asks, started, CHECK_EVERY, ASKED_GAP);
    });
}

/// Until `every` from the last read, or a device asking once `gap` has passed.
fn wait_for_next(asks: &std::sync::mpsc::Receiver<()>, last: std::time::Instant, every: Duration, gap: Duration) {
    loop {
        let Some(left) = every.checked_sub(last.elapsed()) else {
            return;
        };
        match asks.recv_timeout(left) {
            Ok(()) if last.elapsed() >= gap => return,
            Ok(()) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return,
            // The hub is stopping: no one asks any more, so only the clock is left.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(left);
                return;
            }
        }
    }
}

fn check(server: &HubServer, dir: &Path, source: &UpdateSource) -> Result<(), String> {
    let Some(release) = update::newest_release(&source.repository, &source.token, true).map_err(|err| err.to_string())? else {
        return Ok(());
    };
    let Some(apk_url) = release.apk_url else {
        return Ok(());
    };
    let current = server.update_offered();
    if current.as_ref().is_some_and(|current| !update::is_newer(&release.update.version, &current.version)) {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let apk = apk_path(dir, &release.update.version);
    let size = update::download(&source.repository, &apk_url, &source.token, &apk).map_err(|err| err.to_string())?;
    let offered = AppUpdate { size, ..release.update };
    std::fs::write(dir.join(DESCRIPTION), serde_json::to_vec_pretty(&offered).map_err(|err| err.to_string())?).map_err(|err| err.to_string())?;
    server.offer_update(Some((offered, apk.clone())));
    // Only the newest is kept.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != apk && path.extension().is_some_and(|extension| extension == "apk") {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::wait_for_next;
    use std::time::{Duration, Instant};

    #[test]
    fn a_device_asking_brings_the_next_read_on_after_the_gap() {
        let (asked, asks) = std::sync::mpsc::sync_channel(1);
        let last = Instant::now();
        // Asked straight away: too soon, so it waits for an ask after the gap.
        asked.try_send(()).unwrap();
        let later = asked.clone();
        let asker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            later.try_send(()).unwrap();
        });
        wait_for_next(&asks, last, Duration::from_secs(60), Duration::from_millis(200));
        let waited = last.elapsed();
        asker.join().unwrap();
        assert!(waited >= Duration::from_millis(300) && waited < Duration::from_secs(5), "{waited:?}");
    }

    #[test]
    fn with_no_one_asking_it_reads_again_on_the_clock() {
        let (_asked, asks) = std::sync::mpsc::sync_channel::<()>(1);
        let last = Instant::now();
        wait_for_next(&asks, last, Duration::from_millis(200), Duration::from_secs(60));
        assert!(last.elapsed() >= Duration::from_millis(200));
    }
}
