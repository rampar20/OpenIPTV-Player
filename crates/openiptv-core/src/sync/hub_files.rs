//! M3U files uploaded to a hub's admin page. The hub keeps each one under a random token, and
//! a playlist names it `hubfile://<token>/<file name>`. A device turns that into the hub's own
//! address when it fetches the list, so the file comes from the hub it paired with, wherever
//! that is. The token is the only way to ask for a file, so it is long and random.

use crate::playlist::{PlaylistKind, SavedPlaylist};

use super::SyncPayload;

pub const SCHEME: &str = "hubfile://";
/// Where the hub serves its files on the sync port.
pub const PATH: &str = "/v1/files/";

/// A new token for a file: 32 lowercase hex digits.
pub fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn is_token(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The address a playlist holds for an uploaded file. The name is only for showing.
pub fn url(token: &str, file_name: &str) -> String {
    let name: String = file_name
        .chars()
        .filter(|ch| !ch.is_control() && !matches!(ch, '/' | '\\' | '?' | '#'))
        .take(120)
        .collect();
    format!("{SCHEME}{token}/{}", name.trim())
}

/// The token of an uploaded file's address, if it is one.
pub fn token(url: &str) -> Option<&str> {
    let rest = url.strip_prefix(SCHEME)?;
    let token = rest.split('/').next()?;
    is_token(token).then_some(token)
}

/// The file name shown for an uploaded file's address.
pub fn file_name(url: &str) -> Option<&str> {
    token(url)?;
    let name = url.strip_prefix(SCHEME)?.split_once('/').map_or("", |(_, name)| name);
    Some(if name.is_empty() { "uploaded.m3u" } else { name })
}

/// The token of a playlist that is an uploaded file.
pub fn playlist_token(playlist: &SavedPlaylist) -> Option<&str> {
    match &playlist.kind {
        PlaylistKind::M3uUrl(url) => token(url),
        _ => None,
    }
}

/// Where a device downloads a file from the hub at `base`, such as `http://192.0.2.5:47810`.
pub fn download_url(base: &str, token: &str) -> String {
    format!("{}{PATH}{token}.m3u", base.trim().trim_end_matches('/'))
}

/// Points every uploaded file in a list at the hub it came from.
pub fn resolve(payload: &mut SyncPayload, base: &str) {
    for playlist in &mut payload.playlists {
        if let PlaylistKind::M3uUrl(url) = &mut playlist.kind {
            if let Some(token) = token(url).map(str::to_string) {
                *url = download_url(base, &token);
            }
        }
    }
}

/// The token in a request for a file on the sync port, from a path such as `/v1/files/<token>.m3u`.
/// A query is ignored, as playlist downloads add one so that no cache answers instead.
pub fn requested(path: &str) -> Option<&str> {
    let path = path.split_once('?').map_or(path, |(path, _)| path);
    let token = path.strip_prefix(PATH)?.strip_suffix(".m3u")?;
    is_token(token).then_some(token)
}

/// Whether uploaded text looks like an M3U playlist.
pub fn looks_like_m3u(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with("#EXTM3U") || text.contains("#EXTINF")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_uploaded_files_address_holds_its_token_and_name() {
        let token = new_token();
        let address = url(&token, "My List/../x?.m3u");
        assert_eq!(super::token(&address), Some(token.as_str()));
        assert_eq!(file_name(&address), Some("My List..x.m3u"));
        assert_eq!(super::token("http://example.invalid/list.m3u"), None);
        assert_eq!(super::token("hubfile://../../etc/passwd"), None);
    }

    #[test]
    fn a_device_downloads_it_from_the_hub_it_paired_with() {
        let token = new_token();
        let mut payload = super::super::hub_list::new_list();
        let form = crate::playlist::PlaylistForm { name: "File".into(), m3u_url: url(&token, "a.m3u"), ..Default::default() };
        payload.save_playlist(None, form, false).unwrap();
        resolve(&mut payload, "http://192.0.2.5:47810");
        let PlaylistKind::M3uUrl(address) = &payload.playlists[0].kind else { panic!() };
        assert_eq!(address, &format!("http://192.0.2.5:47810/v1/files/{token}.m3u"));
        assert_eq!(requested(&format!("/v1/files/{token}.m3u")), Some(token.as_str()));
        assert_eq!(requested(&format!("/v1/files/{token}.m3u?_=1793724000")), Some(token.as_str()));
        assert_eq!(requested("/v1/files/../hub.json"), None);
    }

    #[test]
    fn only_m3u_text_is_taken() {
        assert!(looks_like_m3u("\u{feff}#EXTM3U\n#EXTINF:-1,A\nhttp://a"));
        assert!(looks_like_m3u("#EXTINF:-1,A\nhttp://a"));
        assert!(!looks_like_m3u("<html>not a list</html>"));
    }
}
