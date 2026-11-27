//! Reads and writes the settings file. Passwords and PINs go to a `SecretStore`, which
//! each platform provides from its own credential service.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::playlist::PlaylistKind;
use crate::settings::Persisted;

/// Where passwords and PINs live when the OS has a credential store.
pub trait SecretStore {
    fn get(&self, name: &str) -> Option<String>;
    fn set(&self, name: &str, value: &str) -> bool;
    fn delete(&self, name: &str);
}

/// Each secret field with its store name. A playlist has its password, or its M3U
/// URL, which often has the login in it, and its guide URL.
fn secret_slots(state: &mut Persisted) -> Vec<(String, &mut String)> {
    let mut slots = vec![
        ("parental_pin".to_string(), &mut state.parental_pin),
        ("tmdb_api_key".to_string(), &mut state.tmdb_api_key),
    ];
    for playlist in &mut state.playlists {
        let name = format!("playlist:{}", playlist.id);
        match &mut playlist.kind {
            PlaylistKind::Xtream(account) => slots.push((name, &mut account.password)),
            PlaylistKind::M3uUrl(url) => slots.push((name, url)),
            PlaylistKind::M3uText => {}
        }
        // A panel's guide URL carries the same login as its streams.
        slots.push((format!("playlist-epg:{}", playlist.id), &mut playlist.epg_url));
    }
    for device in &mut state.sync.devices {
        slots.push((format!("sync-device:{}", device.id), &mut device.key));
    }
    if let Some(client) = &mut state.sync.client {
        slots.push(("sync-client-key".to_string(), &mut client.key));
    }
    if let Some(parked) = &mut state.sync.parked {
        slots.push(("sync-parked-key".to_string(), &mut parked.key));
    }
    slots.push(("sync-hub-update-token".to_string(), &mut state.sync.hub.update_token));
    slots
}

/// Fill blank fields from the store. A value still in the file wins, and moves to the store on save.
fn restore_secrets(state: &mut Persisted, stored: &mut BTreeMap<String, String>, store: &impl SecretStore) {
    for (name, slot) in secret_slots(state) {
        if !slot.is_empty() {
            continue;
        }
        if let Some(value) = store.get(&name) {
            *slot = value.clone();
            stored.insert(name, value);
        }
    }
}

/// Move secrets out of the copy that goes to disk. If the store refuses one (no
/// credential service, or too long for it), it stays in the file so it is not lost.
fn stash_secrets(state: &mut Persisted, stored: &mut BTreeMap<String, String>, store: &impl SecretStore) {
    let mut live = BTreeSet::new();
    for (name, slot) in secret_slots(state) {
        if slot.is_empty() {
            continue;
        }
        live.insert(name.clone());
        if stored.get(&name) == Some(&*slot) {
            slot.clear();
        } else if store.set(&name, slot) {
            stored.insert(name, std::mem::take(slot));
        }
    }
    stored.retain(|name, _| {
        let keep = live.contains(name);
        if !keep {
            store.delete(name);
        }
        keep
    });
}

/// The second value is a message for the viewer when the saved settings could not be read.
pub fn load_from(
    path: &Path,
    stored: &mut BTreeMap<String, String>,
    store: &impl SecretStore,
) -> (Persisted, Option<String>) {
    let Ok(bytes) = fs::read(path) else {
        return (Persisted::default(), None);
    };
    let mut state: Persisted = match serde_json::from_slice(&bytes) {
        Ok(state) => state,
        Err(_) => return (Persisted::default(), Some(set_aside(path))),
    };
    if let Some(demo) = state.playlists.iter_mut().find(|p| p.id == "demo") {
        demo.name = "Demo".into();
        demo.expires = None;
    }
    state.migrate_unscoped();
    state.language = crate::i18n::Language::from_setting(&state.language).setting().to_string();
    crate::i18n::set_language(state.shown_language());
    restore_secrets(&mut state, stored, store);
    state.migrate_pin();
    (state, None)
}

/// Keep an unreadable file beside the new one, so the next save does not destroy it.
fn set_aside(path: &Path) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let backup = path.with_file_name(format!("settings.unreadable-{stamp}.json"));
    match fs::rename(path, &backup) {
        Ok(()) => crate::tf!("Saved settings could not be read and were reset. The old file is at {path}.", path = backup.display()),
        Err(err) => crate::tf!("Saved settings could not be read or set aside: {err}.", err),
    }
}

pub fn save_to(path: &Path, state: &Persisted, stored: &mut BTreeMap<String, String>, store: &impl SecretStore) {
    let mut on_disk = state.clone();
    stash_secrets(&mut on_disk, stored, store);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(json) = serde_json::to_string_pretty(&on_disk) else {
        return;
    };
    // Replace the file in one step, so a crash mid-write cannot leave half of it.
    let temp = path.with_extension("json.tmp");
    if fs::write(&temp, json).is_ok() {
        let _ = fs::rename(&temp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::tests::with_playlists;
    use std::cell::RefCell;
    use std::path::PathBuf;

    #[derive(Default)]
    struct MemoryStore {
        items: RefCell<BTreeMap<String, String>>,
        refuse: bool,
        locked: std::cell::Cell<bool>,
    }

    impl SecretStore for MemoryStore {
        fn get(&self, name: &str) -> Option<String> {
            if self.locked.get() {
                return None;
            }
            self.items.borrow().get(name).cloned()
        }

        fn set(&self, name: &str, value: &str) -> bool {
            if !self.refuse {
                self.items.borrow_mut().insert(name.to_string(), value.to_string());
            }
            !self.refuse
        }

        fn delete(&self, name: &str) {
            self.items.borrow_mut().remove(name);
        }
    }

    fn temp_settings(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("openiptv-test-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn secrets_stay_out_of_the_file_and_come_back_on_load() {
        let path = temp_settings("secrets");
        let store = MemoryStore::default();
        let state = with_playlists();
        save_to(&path, &state, &mut BTreeMap::new(), &store);
        let text = fs::read_to_string(&path).unwrap();
        for secret in ["hunter2", "hunter3", "hunter4", "tmdbsecret"] {
            assert!(!text.contains(secret), "{secret} reached the file");
        }
        let (loaded, notice) = load_from(&path, &mut BTreeMap::new(), &store);
        assert!(notice.is_none());
        assert_eq!(loaded.playlists, state.playlists);
        assert_eq!(loaded.tmdb_api_key, "tmdbsecret");
    }

    #[test]
    fn sync_keys_stay_out_of_the_file_and_come_back_on_load() {
        use crate::settings::SyncClientState;
        let path = temp_settings("sync");
        let store = MemoryStore::default();
        let mut state = with_playlists();
        state.sync.client = Some(SyncClientState {
            server_id: "s".into(),
            server_name: "PC".into(),
            host: "192.0.2.1".into(),
            port: 47810,
            device_id: "me".into(),
            key: "clientkey1".into(),
            ..SyncClientState::default()
        });
        save_to(&path, &state, &mut BTreeMap::new(), &store);
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("clientkey1"));
        let (loaded, _) = load_from(&path, &mut BTreeMap::new(), &store);
        assert_eq!(loaded.sync.client.unwrap().key, "clientkey1");
    }

    #[test]
    fn the_keys_of_devices_from_when_this_was_a_server_are_removed() {
        use crate::settings::SyncDevice;
        let path = temp_settings("old-server");
        let store = MemoryStore::default();
        let mut stored = BTreeMap::new();
        let mut state = with_playlists();
        state.sync.devices.push(SyncDevice { id: "d1".into(), name: "TV".into(), key: "devicekey1".into() });
        save_to(&path, &state, &mut stored, &store);
        assert!(store.items.borrow().contains_key("sync-device:d1"));

        let mut stored = BTreeMap::new();
        let (mut loaded, _) = load_from(&path, &mut stored, &store);
        assert!(crate::sync::forget_old_server(&mut loaded));
        save_to(&path, &loaded, &mut stored, &store);
        assert!(!store.items.borrow().contains_key("sync-device:d1"));
    }

    #[test]
    fn a_plaintext_file_migrates_on_save() {
        let path = temp_settings("migrate");
        fs::write(&path, serde_json::to_string(&with_playlists()).unwrap()).unwrap();
        let store = MemoryStore::default();
        let mut stored = BTreeMap::new();
        let (loaded, _) = load_from(&path, &mut stored, &store);
        assert_eq!(loaded.tmdb_api_key, "tmdbsecret");
        save_to(&path, &loaded, &mut stored, &store);
        assert!(!fs::read_to_string(&path).unwrap().contains("hunter2"));
        assert_eq!(store.items.borrow().get("playlist:x").map(String::as_str), Some("hunter2"));
    }

    #[test]
    fn a_refusing_store_keeps_secrets_in_the_file() {
        let path = temp_settings("refuse");
        let store = MemoryStore { refuse: true, ..Default::default() };
        save_to(&path, &with_playlists(), &mut BTreeMap::new(), &store);
        let (loaded, _) = load_from(&path, &mut BTreeMap::new(), &store);
        assert_eq!(loaded.playlists, with_playlists().playlists);
    }

    #[test]
    fn a_deleted_playlist_loses_its_secret_but_a_locked_store_loses_nothing() {
        let path = temp_settings("delete");
        let store = MemoryStore::default();
        let mut stored = BTreeMap::new();
        let mut state = with_playlists();
        save_to(&path, &state, &mut stored, &store);
        state.playlists.retain(|playlist| playlist.id != "x");
        save_to(&path, &state, &mut stored, &store);
        assert!(!store.items.borrow().contains_key("playlist:x"));

        store.locked.set(true);
        let mut after_restart = BTreeMap::new();
        let (locked, _) = load_from(&path, &mut after_restart, &store);
        assert_eq!(locked.tmdb_api_key, "");
        save_to(&path, &locked, &mut after_restart, &store);
        store.locked.set(false);
        assert_eq!(store.items.borrow().get("tmdb_api_key").map(String::as_str), Some("tmdbsecret"));
        assert!(store.items.borrow().contains_key("playlist:m"));
    }

    /// Writes to the real OS credential store under a throwaway service name.
    /// Run with `cargo test -p openiptv-desktop -- --ignored os_credential_store`.

    #[test]
    fn an_old_plain_pin_becomes_a_hash_everywhere() {
        let path = temp_settings("pin");
        let store = MemoryStore::default();
        store.items.borrow_mut().insert("parental_pin".into(), "4821".into());
        fs::write(&path, serde_json::to_string(&Persisted::default()).unwrap()).unwrap();
        let mut stored = BTreeMap::new();
        let (state, _) = load_from(&path, &mut stored, &store);
        assert_eq!(state.parental_pin, "");
        assert_eq!(crate::parental::check_pin("4821", &state.parental_pin_hash), crate::parental::PinCheck::Correct);
        save_to(&path, &state, &mut stored, &store);
        assert!(!store.items.borrow().contains_key("parental_pin"), "the plain PIN must leave the store");
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("4821") && !text.contains("\"parental_pin\""));
    }

    #[test]
    fn unreadable_settings_are_set_aside_not_overwritten() {
        let path = temp_settings("corrupt");
        fs::write(&path, b"{ not json").unwrap();
        let (state, notice) = load_from(&path, &mut BTreeMap::new(), &MemoryStore::default());
        assert_eq!(state, Persisted::default());
        assert!(notice.unwrap().contains("settings.unreadable-"));
        assert!(!path.exists());
        let kept: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().flatten().collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(kept[0].path()).unwrap(), b"{ not json");
    }

    #[test]
    fn a_missing_field_does_not_reset_the_file() {
        let path = temp_settings("missing");
        let mut value = serde_json::to_value(with_playlists()).unwrap();
        value.as_object_mut().unwrap().remove("language");
        fs::write(&path, value.to_string()).unwrap();
        let (state, notice) = load_from(&path, &mut BTreeMap::new(), &MemoryStore::default());
        assert!(notice.is_none());
        assert_eq!(state.playlists.len(), 3);
        assert_eq!(state.language, "English");
    }

    #[test]
    fn a_language_in_the_file_is_kept_when_there_is_a_translation() {
        let load = |language: &str| {
            let path = temp_settings("language");
            let mut value = serde_json::to_value(with_playlists()).unwrap();
            value.as_object_mut().unwrap().insert("language".into(), language.into());
            fs::write(&path, value.to_string()).unwrap();
            load_from(&path, &mut BTreeMap::new(), &MemoryStore::default()).0.language
        };
        assert_eq!(load("French"), "French");
        assert_eq!(load("es"), "Spanish");
        assert_eq!(load("German"), "English");
    }
}
