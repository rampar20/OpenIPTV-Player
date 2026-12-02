//! Backing the hub up, and restoring it (#102), from the admin page. A backup is one `.tar.gz`
//! holding everything the hub cannot get again: its list, devices, and profiles with their
//! favourites and progress (`hub.json`), the admin's login (`admin.txt`), the admin's own
//! favourites and progress on Watch (`watch-admin.json`), and uploaded M3U files (`files/`).
//! App updates, recordings, and caches are left out, since the hub fetches them again.
//! Nothing is kept on the hub: the backup is made when asked for and downloaded at once.

use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use openiptv_core::about;
use openiptv_core::sync::server::HubData;
use serde_json::json;

use crate::{own, store, Hub};

/// Says what the archive is, so anything else is refused.
const MANIFEST: &str = "openiptv-sync-hub-backup.json";
const FORMAT: u64 = 1;
const STATE: &str = "hub.json";
const ADMIN: &str = "admin.txt";
const WATCH_ADMIN: &str = "watch-admin.json";
const FILES: &str = "files/";
/// The most a backup may unpack to, so a small upload cannot fill the disk.
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

/// The download's name, with the hub's local date and time, as
/// `openiptv-sync-hub-backup-2026-12-02_153012.tar.gz`.
pub fn file_name(now: chrono::DateTime<chrono::Local>) -> String {
    format!("openiptv-sync-hub-backup-{}.tar.gz", now.format("%Y-%m-%d_%H%M%S"))
}

/// An uploaded M3U file's name as the hub keeps it, `<token>.m3u`. Anything else is not one.
fn is_kept_file(name: &str) -> bool {
    name.strip_suffix(".m3u").is_some_and(|token| !token.is_empty() && token.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'))
}

/// The backup of `hub`, whose data folder is `data`.
pub fn make(hub: &Hub, data: &Path) -> std::io::Result<Vec<u8>> {
    let state = hub.server.data();
    let made = chrono::Local::now();
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let manifest = json!({ "format": FORMAT, "version": about::VERSION, "made": made.to_rfc3339(), "hub": state.name });
    add(&mut archive, MANIFEST, &serde_json::to_vec_pretty(&manifest)?, made.timestamp())?;
    add(&mut archive, STATE, &serde_json::to_vec_pretty(&state)?, made.timestamp())?;
    for name in [ADMIN, WATCH_ADMIN] {
        if let Ok(bytes) = fs::read(data.join(name)) {
            add(&mut archive, name, &bytes, made.timestamp())?;
        }
    }
    if let Ok(entries) = fs::read_dir(store::files_in(data)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_kept_file(&name) {
                add(&mut archive, &format!("{FILES}{name}"), &fs::read(entry.path())?, made.timestamp())?;
            }
        }
    }
    archive.into_inner()?.finish()
}

fn add(archive: &mut tar::Builder<GzEncoder<Vec<u8>>>, path: &str, bytes: &[u8], at: i64) -> std::io::Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o600);
    header.set_mtime(at.max(0) as u64);
    header.set_cksum();
    archive.append_data(&mut header, path, bytes)
}

/// What a backup holds, read and checked before anything is replaced.
#[derive(Debug)]
pub struct Unpacked {
    state: HubData,
    admin: Option<Vec<u8>>,
    watch_admin: Option<Vec<u8>>,
    files: Vec<(String, Vec<u8>)>,
}

const NOT_A_BACKUP: &str = "That file is not a Sync Hub backup.";

/// Reads an uploaded backup. Only the files a backup holds are taken, by name, so nothing in
/// it can reach outside the data folder.
pub fn read(bytes: &[u8]) -> Result<Unpacked, String> {
    let mut archive = tar::Archive::new(GzDecoder::new(bytes).take(MAX_UNPACKED));
    let mut manifest = None;
    let mut state = None;
    let mut unpacked = Unpacked { state: HubData::default(), admin: None, watch_admin: None, files: Vec::new() };
    for entry in archive.entries().map_err(|_| NOT_A_BACKUP.to_string())? {
        let mut entry = entry.map_err(|_| NOT_A_BACKUP.to_string())?;
        let path = entry.path().map_err(|_| NOT_A_BACKUP.to_string())?.to_string_lossy().replace('\\', "/");
        let mut contents = Vec::new();
        entry.read_to_end(&mut contents).map_err(|_| "The backup is damaged, or too large.".to_string())?;
        match path.as_str() {
            MANIFEST => manifest = serde_json::from_slice::<serde_json::Value>(&contents).ok(),
            STATE => state = Some(serde_json::from_slice::<HubData>(&contents).map_err(|err| format!("The backup's hub.json could not be read: {err}"))?),
            ADMIN => unpacked.admin = Some(contents),
            WATCH_ADMIN => unpacked.watch_admin = Some(contents),
            other => {
                if let Some(name) = other.strip_prefix(FILES).filter(|name| is_kept_file(name)) {
                    unpacked.files.push((name.to_string(), contents));
                }
            }
        }
    }
    let format = manifest.as_ref().and_then(|manifest| manifest["format"].as_u64()).ok_or_else(|| NOT_A_BACKUP.to_string())?;
    if format > FORMAT {
        return Err("That backup comes from a newer Sync Hub. Update this hub first.".into());
    }
    unpacked.state = state.ok_or_else(|| NOT_A_BACKUP.to_string())?;
    if unpacked.state.hub_id.is_empty() {
        return Err(NOT_A_BACKUP.into());
    }
    Ok(unpacked)
}

/// Puts a backup in place of what the hub holds, while it runs. Everyone logged in to the page
/// is logged out, since the logins may have changed.
pub fn restore(hub: &Hub, data: &Path, unpacked: Unpacked) -> Result<(), String> {
    let saving = |path: &Path, bytes: &[u8]| store::write_private(path, bytes).map_err(|err| format!("Could not write {}: {err}", path.display()));
    for (name, bytes) in &unpacked.files {
        saving(&hub.files.join(name), bytes)?;
    }
    if let Some(admin) = &unpacked.admin {
        saving(&data.join(ADMIN), admin)?;
    }
    if let Some(doc) = &unpacked.watch_admin {
        saving(&data.join(WATCH_ADMIN), doc)?;
    }
    hub.server.replace(unpacked.state);
    if !hub.profiles && hub.server.profiles().enabled {
        let _ = hub.server.edit_profiles(|profiles| {
            profiles.enabled = false;
            Ok(())
        });
    }
    hub.auth.reload();
    hub.server.set_admin_sign_in(hub.auth.sign_in_login());
    hub.watch.reload_admin_doc();
    own::sweep_files(hub);
    hub.announce();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_backups_own_files_are_taken() {
        assert!(is_kept_file("a1b2-c3_d4.m3u"));
        for name in ["../hub.json", "x.m3u/../../etc", ".m3u", "a b.m3u", "list.txt", "sub/a.m3u"] {
            assert!(!is_kept_file(name), "{name}");
        }
        assert!(read(b"not an archive").is_err());
        assert_eq!(file_name(chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 12, 2, 15, 30, 12).unwrap()), "openiptv-sync-hub-backup-2026-12-02_153012.tar.gz");
    }
}
