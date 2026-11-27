//! The hub's state on disk: one JSON file, replaced whole so that a crash leaves the old one.
//! It holds the playlists with their logins and every device's key, so only the hub's own user
//! may read it. It is not encrypted, because the key would have to sit beside it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use openiptv_core::sync::server::HubData;
use openiptv_lan::device_name;

/// Makes the folder, which only the hub's own user may enter.
pub fn prepare(data: &Path) -> std::io::Result<()> {
    fs::create_dir_all(data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(data, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn path_in(data: &Path) -> PathBuf {
    data.join("hub.json")
}

/// Where uploaded M3U files are kept, each as `<token>.m3u`.
pub fn files_in(data: &Path) -> PathBuf {
    data.join("files")
}

/// Writes an uploaded file that only the hub's own user may read.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(bytes)
}

/// What was saved, with an identity if there is none, and `name` if given. A damaged file is an
/// error, because starting empty would forget every device, and they would all have to pair again.
pub fn load(path: &Path, name: Option<&str>) -> Result<HubData, String> {
    let mut state: HubData = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|err| err.to_string())?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => HubData::default(),
        Err(err) => return Err(err.to_string()),
    };
    if state.hub_id.is_empty() {
        state.hub_id = uuid::Uuid::new_v4().to_string();
    }
    if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
        state.name = name.trim().chars().take(80).collect();
    } else if state.name.is_empty() {
        state.name = device_name("Sync Hub");
    }
    write_file(path, &state).map_err(|err| err.to_string())?;
    Ok(state)
}

/// Runs each time the state changes. It cannot do anything more about a failure than say so.
pub fn save(path: &Path, state: &HubData) {
    if let Err(err) = write_file(path, state) {
        eprintln!("Could not save {}: {err}", path.display());
    }
}

fn write_file(path: &Path, state: &HubData) -> std::io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(state)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openiptv_core::sync::server::{HubConfig, HubDevice};

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("openiptv-hub-store-{name}-{}", uuid::Uuid::new_v4()));
        prepare(&folder).unwrap();
        folder
    }

    #[test]
    fn what_is_saved_comes_back_with_the_same_identity() {
        let folder = folder("round");
        let path = path_in(&folder);
        let mut state = load(&path, None).unwrap();
        assert!(!state.hub_id.is_empty() && !state.name.is_empty());
        state.clients.push(HubDevice { id: "t".into(), name: "TV".into(), key: "k".into(), paired_at: 1, last_seen: 2, profile: String::new(), host: false });
        state.config = Some(HubConfig { payload: serde_json::json!({ "schema": 1 }), pushed_at: 3 });
        save(&path, &state);
        assert_eq!(load(&path, None).unwrap(), state);
        assert_eq!(load(&path, Some(" Den ")).unwrap().name, "Den");
        assert!(!path.with_extension("json.tmp").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_file_stops_the_hub_instead_of_forgetting_every_device() {
        let folder = folder("damaged");
        let path = path_in(&folder);
        fs::write(&path, "{ not json").unwrap();
        assert!(load(&path, None).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json", "and leaves it for someone to look at");
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_the_hubs_user_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("private");
        let path = path_in(&folder);
        load(&path, None).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        fs::remove_dir_all(folder).unwrap();
    }
}
