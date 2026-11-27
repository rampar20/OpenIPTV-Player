//! Where the desktop keeps backup files (#29), and finding them to restore. Core's `backup`
//! makes and opens them.

use std::path::{Path, PathBuf};

use openiptv_core::backup;

/// A backup file found on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundBackup {
    pub path: PathBuf,
    pub name: String,
    /// The day it was made, `YYYY-MM-DD`.
    pub day: String,
}

/// Where a new backup goes: a folder of its own in Documents.
#[cfg(not(feature = "dev-mcp"))]
pub fn folder() -> PathBuf {
    dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("OpenIPTV Backups")
}

/// A testing build keeps its backups beside its own settings, away from the viewer's files.
#[cfg(feature = "dev-mcp")]
pub fn folder() -> PathBuf {
    crate::persist::config_path().with_file_name("backups")
}

/// Backups in that folder, Downloads, Documents, and the Desktop, newest first.
pub fn find() -> Vec<FoundBackup> {
    #[cfg(not(feature = "dev-mcp"))]
    let places = [Some(folder()), dirs::download_dir(), dirs::document_dir(), dirs::desktop_dir()];
    #[cfg(feature = "dev-mcp")]
    let places = [Some(folder())];
    let mut found: Vec<(std::time::SystemTime, FoundBackup)> = Vec::new();
    for place in places.into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&place) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some(backup::EXTENSION) || found.iter().any(|(_, known)| known.path == path) {
                continue;
            }
            let Some(info) = read_small(&path).and_then(|bytes| backup::peek(&bytes).ok()) else {
                continue;
            };
            let modified = entry.metadata().and_then(|meta| meta.modified()).unwrap_or(std::time::UNIX_EPOCH);
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            found.push((modified, FoundBackup { path, name, day: info.created_day }));
        }
    }
    found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    found.into_iter().take(12).map(|(_, backup)| backup).collect()
}

/// A file's bytes, unless it is too big to be a backup.
pub fn read_small(path: &Path) -> Option<Vec<u8>> {
    let size = std::fs::metadata(path).ok()?.len();
    (size as usize <= backup::MAX_FILE_BYTES).then(|| std::fs::read(path).ok()).flatten()
}

/// A path for a backup made today that does not replace another.
pub fn new_path() -> PathBuf {
    let dir = folder();
    let name = backup::file_name(&backup::today());
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let stem = name.trim_end_matches(&format!(".{}", backup::EXTENSION)).to_string();
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}).{}", backup::EXTENSION)))
        .find(|path| !path.exists())
        .expect("some number is free")
}

/// Writes a backup to a new file in the folder.
pub fn save(bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder())?;
    let path = new_path();
    std::fs::write(&path, bytes)?;
    Ok(path)
}
