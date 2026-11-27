//! Where this platform keeps the settings: a file in the user's config folder, and
//! secrets in the OS credential store. What is saved, and how, lives in `openiptv-core`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use openiptv_core::store::{load_from, save_to, SecretStore};

pub use openiptv_core::settings::*;

/// A dev-mcp build keeps its own settings and credentials, so driving it from a
/// tool cannot touch the viewer's real playlists.
#[cfg(not(feature = "dev-mcp"))]
pub const APP_DIR: &str = "openiptv-player";
#[cfg(feature = "dev-mcp")]
pub const APP_DIR: &str = "openiptv-player-dev";

/// A dev-mcp build can run twice side by side, to test sync between two apps.
#[cfg(feature = "dev-mcp")]
fn app_dir() -> &'static str {
    static DIR: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| match std::env::var("OPENIPTV_DEV_INSTANCE") {
        Ok(instance) => format!("{APP_DIR}-{instance}"),
        Err(_) => APP_DIR.to_string(),
    });
    &DIR
}
#[cfg(not(feature = "dev-mcp"))]
fn app_dir() -> &'static str {
    APP_DIR
}

/// Movies' genres from TMDB (#78).
pub fn genre_cache_path() -> PathBuf {
    tmdb_cache_path().with_file_name("genre-cache.json")
}

pub fn tmdb_cache_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(app_dir())
        .join("tmdb-cache.json")
}

/// Where the Sync Hub this PC can run keeps its devices, list, and admin login.
pub fn sync_hub_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(app_dir())
        .join("sync-hub")
}

pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(app_dir())
        .join("settings.json")
}

struct Keyring {
    service: &'static str,
}

impl SecretStore for Keyring {
    fn get(&self, name: &str) -> Option<String> {
        keyring::Entry::new(self.service, name).ok()?.get_password().ok()
    }

    fn set(&self, name: &str, value: &str) -> bool {
        let saved = keyring::Entry::new(self.service, name)
            .and_then(|entry| entry.set_password(value))
            .is_ok();
        if !saved {
            STORE_REFUSED.store(true, Ordering::Relaxed);
        }
        saved
    }

    fn delete(&self, name: &str) {
        if let Ok(entry) = keyring::Entry::new(self.service, name) {
            let _ = entry.delete_credential();
        }
    }
}

fn keyring() -> Keyring {
    Keyring { service: app_dir() }
}

/// Secrets the store is known to hold. Only these are ever deleted, so a store that
/// was locked during load cannot lose a password that was not read.
static STORED: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Whether the last save had to leave a secret in the settings file, because the
/// credential store refused it (on Linux, usually no Secret Service running).
static STORE_REFUSED: AtomicBool = AtomicBool::new(false);

pub fn secrets_in_file() -> bool {
    STORE_REFUSED.load(Ordering::Relaxed)
}

/// The second value is a message for the viewer when the saved settings could not be read.
/// The saved settings, read without writing them back, for the background Sync Hub, which must
/// never overwrite what the app saves.
pub fn load_quietly() -> Persisted {
    let mut stored = STORED.lock().expect("secret names");
    load_from(&config_path(), &mut stored, &keyring()).0
}

pub fn load() -> (Persisted, Option<String>) {
    let path = config_path();
    let existed = path.exists();
    let (state, notice) = {
        let mut stored = STORED.lock().expect("secret names");
        load_from(&path, &mut stored, &keyring())
    };
    // Moves secrets left in the file into the store if it is back, and finds out if not.
    if existed && notice.is_none() {
        save(&state);
    }
    (state, notice)
}

pub fn save(state: &Persisted) {
    let mut stored = STORED.lock().expect("secret names");
    STORE_REFUSED.store(false, Ordering::Relaxed);
    save_to(&config_path(), state, &mut stored, &keyring());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn os_credential_store_round_trips() {
        let store = Keyring { service: "openiptv-player-test" };
        assert!(store.set("probe", "value"));
        // A second lookup: a mock backend would forget the value here.
        assert_eq!(store.get("probe").as_deref(), Some("value"));
        store.delete("probe");
        assert_eq!(store.get("probe"), None);
    }
}
