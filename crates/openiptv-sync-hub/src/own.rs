//! The hub's list, for the admin page: playlists, their categories, and the settings devices
//! take. A password, a PIN, a TMDB key, and any URL that can carry a login are written here but
//! never sent back to the page, so it cannot show them to whoever is at the browser or on the
//! network. The rules are in core's `sync::hub_list`.

use openiptv_core::playlist::{ItemKind, PlaylistForm, PlaylistKind, SavedPlaylist};
use openiptv_core::source::CatalogSource;
use openiptv_core::sync::hub_files;
use openiptv_core::settings::{CategoryMove, DateFormat};
use openiptv_core::sync::hub_list::{new_list, selection_to_bottom, step_selection, HubSettingsForm};
use openiptv_core::sync::SyncPayload;
use serde_json::{json, Value};

use crate::http::Request;
use crate::{store, Hub};

const SECTIONS: [(ItemKind, &str, &str); 3] = [(ItemKind::Live, "live", "Live TV"), (ItemKind::Movie, "movie", "Movies"), (ItemKind::Series, "series", "Series")];

pub enum Done {
    /// The page's usual status. The text is something to tell the admin, though the action worked.
    Status(Option<String>),
    Answer(Value),
    Refused(String),
}

/// What the page shows of the list. There is always something to show, even with no list yet.
pub fn view(hub: &Hub) -> Value {
    let data = hub.server.data();
    let (left_out, profile_left_out) = (data.left_out, data.profile_left_out);
    let list = hub.server.own_list();
    let exists = list.is_some();
    let list = list.unwrap_or_else(new_list);
    json!({
        "exists": exists,
        "playlists": list.playlists.iter().map(|playlist| {
            let mut view = playlist_view(&list, playlist);
            // The paired devices that do not get this playlist. Every other device does.
            view["left_out"] = json!(left_out.get(&playlist.id).cloned().unwrap_or_default());
            // While profiles are on, the profiles that do not get it instead.
            view["profile_left_out"] = json!(profile_left_out.get(&playlist.id).cloned().unwrap_or_default());
            view
        }).collect::<Vec<_>>(),
        "settings": settings_view(&list),
    })
}

/// Only where a URL points, because the rest of it can carry a login.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.rsplit_once('@').map_or(authority, |(_, host)| host).to_string()
}

fn playlist_view(list: &SyncPayload, playlist: &SavedPlaylist) -> Value {
    let mut counts = serde_json::Map::new();
    let mut hidden = 0;
    for (kind, name, _) in SECTIONS {
        let categories = list.categories(&playlist.id, kind);
        counts.insert(name.into(), json!(categories.len()));
        hidden += categories.iter().filter(|category| category.hidden).count();
    }
    let source = match &playlist.kind {
        PlaylistKind::Xtream(account) => json!({ "xtream": true, "host": account.base_url, "username": account.username }),
        PlaylistKind::M3uUrl(url) if hub_files::token(url).is_some() => json!({ "xtream": false, "file": hub_files::file_name(url) }),
        PlaylistKind::M3uUrl(url) => json!({ "xtream": false, "url_host": host_of(url) }),
        PlaylistKind::M3uText => json!({ "xtream": false }),
    };
    json!({
        "id": playlist.id,
        "name": playlist.name,
        "source": source,
        "epg_host": (!playlist.epg_url.is_empty()).then(|| host_of(&playlist.epg_url)),
        // In the Date & Time format devices use, as Watch shows it (#103).
        "expires": playlist.expires.as_deref().map(|day| list.settings.date_format.show_in(openiptv_core::i18n::Language::from_setting(&list.settings.language), day)),
        "counts": counts,
        "hidden": hidden,
    })
}

fn settings_view(list: &SyncPayload) -> Value {
    let settings = &list.settings;
    json!({
        "user_agent": settings.user_agent,
        "time_format_24h": settings.time_format_24h,
        "date_format": settings.date_format.key(),
        "date_formats": DateFormat::ALL.iter().map(|format| [format.key(), format.label()]).collect::<Vec<_>>(),
        "live_stream_format": settings.live_stream_format,
        "live_channel_sort": settings.live_channel_sort,
        "auto_update": settings.auto_update,
        "subtitles": settings.subtitles,
        "parental_enabled": settings.parental_enabled,
        "pin_set": !settings.parental_pin_hash.is_empty(),
        "tmdb_set": !settings.tmdb_api_key.is_empty(),
        "still_watching_minutes": settings.still_watching_minutes,
        // Each language by its own name, which the page does not translate.
        "language": openiptv_core::i18n::Language::from_setting(&settings.language).setting(),
        "languages": openiptv_core::i18n::Language::ALL.iter().map(|language| [language.setting(), language.native_name()]).collect::<Vec<_>>(),
    })
}

fn text<'a>(body: &'a Value, name: &str) -> &'a str {
    body.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn flag(body: &Value, name: &str) -> bool {
    body.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn kind_of(body: &Value) -> Result<ItemKind, String> {
    SECTIONS
        .iter()
        .find(|(_, name, _)| *name == text(body, "kind"))
        .map(|(kind, _, _)| *kind)
        .ok_or_else(|| "Which section?".to_string())
}

/// The form as sent, with its secrets as typed. A password is not trimmed, because it may mean it.
fn form_of(body: &Value) -> PlaylistForm {
    PlaylistForm {
        name: text(body, "name").to_string(),
        xtream: flag(body, "xtream"),
        host: text(body, "host").to_string(),
        username: text(body, "username").trim().to_string(),
        password: text(body, "password").to_string(),
        m3u_url: text(body, "m3u_url").to_string(),
        epg_url: text(body, "epg_url").to_string(),
    }
}

/// Asks the playlist for its categories and keeps the admin's order and hiding. Blocks on the
/// network, with nothing locked, so devices are answered meanwhile. Each call reaches the panel,
/// and an M3U downloads whole, so this runs only when the admin asks or the source changes.
fn read_categories(hub: &Hub, id: &str) -> Result<(), String> {
    let list = hub.server.own_list().ok_or("That playlist is no longer on the hub.")?;
    let mut playlist = list.playlists.iter().find(|playlist| playlist.id == id).ok_or("That playlist is no longer on the hub.")?.clone();
    // An uploaded file is read from the hub itself, just as a device downloads it.
    if let Some(token) = hub_files::playlist_token(&playlist).map(str::to_string) {
        playlist.kind = PlaylistKind::M3uUrl(hub_files::download_url(&format!("http://127.0.0.1:{}", hub.sync_port), &token));
    }
    let playlist = &playlist;
    let source = CatalogSource::open(playlist, &list.settings.user_agent, "m3u8").map_err(|err| format!("Could not read this playlist: {err}"))?;
    let found: Vec<(ItemKind, Vec<String>)> = SECTIONS
        .iter()
        .map(|(kind, _, _)| (*kind, source.categories(*kind).into_iter().map(|category| category.name).collect()))
        .collect();
    let expires = source.expires.clone();
    drop(source);
    hub.server.edit_own_list(|list| {
        for (kind, names) in found {
            list.adopt_categories(id, kind, names)?;
        }
        if let Some(playlist) = list.playlists.iter_mut().find(|playlist| playlist.id == id) {
            if expires.is_some() {
                playlist.expires = expires;
            }
        }
        Ok(())
    })
}

/// Keeps a playlist's expiry as the panel last gave it (#103). Saves only a change, since
/// each save makes every device fetch the list again.
pub fn record_expiry(hub: &Hub, id: &str, expires: Option<String>) {
    let Some(expires) = expires else { return };
    let current = hub.server.own_list().and_then(|list| list.playlists.into_iter().find(|playlist| playlist.id == id)).map(|playlist| playlist.expires);
    if current.is_none_or(|current| current.as_deref() == Some(expires.as_str())) {
        return;
    }
    let _ = hub.server.edit_own_list(|list| {
        if let Some(playlist) = list.playlists.iter_mut().find(|playlist| playlist.id == id) {
            playlist.expires = Some(expires);
        }
        Ok(())
    });
}

/// How often the hub asks each Xtream panel when its account expires. Before, it asked only
/// when its categories were read, so a renewed account kept its old date on the hub's page,
/// in Watch, and on devices that take the hub's list (#103).
const EXPIRY_EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

/// Asks each Xtream playlist's panel for its expiry a minute after start, then every six
/// hours, until the hub is dropped. One small request per account.
pub fn keep_expiry(hub: &std::sync::Arc<Hub>) {
    let hub = std::sync::Arc::downgrade(hub);
    std::thread::spawn(move || {
        let mut wait = std::time::Duration::from_secs(60);
        loop {
            std::thread::sleep(wait);
            wait = EXPIRY_EVERY;
            let Some(hub) = hub.upgrade() else { return };
            let accounts: Vec<(String, openiptv_core::xtream::XtreamAccount)> = hub
                .server
                .own_list()
                .map(|list| list.playlists)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|playlist| match playlist.kind {
                    PlaylistKind::Xtream(account) => Some((playlist.id, account)),
                    _ => None,
                })
                .collect();
            for (id, account) in accounts {
                let expires = openiptv_core::xtream::XtreamClient::new(account)
                    .and_then(|client| client.authenticate())
                    .ok()
                    .and_then(|auth| openiptv_core::playlist::format_expiry(auth.user_info.as_ref().and_then(|info| info.exp_date.as_deref())));
                record_expiry(&hub, &id, expires);
            }
        }
    });
}

/// One playlist's categories, for its page.
fn categories_view(hub: &Hub, id: &str) -> Result<Value, String> {
    let list = hub.server.own_list().ok_or("That playlist is no longer on the hub.")?;
    let playlist = list.playlists.iter().find(|playlist| playlist.id == id).ok_or("That playlist is no longer on the hub.")?;
    let sections: Vec<Value> = SECTIONS
        .iter()
        .map(|(kind, name, label)| {
            let categories: Vec<Value> = list
                .categories(id, *kind)
                .iter()
                .map(|category| json!({ "name": category.name, "hidden": category.hidden, "locked": list.category_locked(id, *kind, &category.name) }))
                .collect();
            json!({ "kind": name, "label": label, "categories": categories })
        })
        .collect();
    Ok(json!({ "id": id, "name": playlist.name, "parental": list.settings.parental_enabled, "sections": sections }))
}

/// Changes one playlist's categories, and answers with how they now stand.
fn category_change(hub: &Hub, body: &Value, change: impl FnOnce(&mut SyncPayload, &str, ItemKind) -> Result<(), String>) -> Done {
    let id = text(body, "id");
    let done = kind_of(body)
        .and_then(|kind| hub.server.edit_own_list(|list| change(list, id, kind)))
        .and_then(|()| categories_view(hub, id));
    match done {
        Ok(view) => Done::Answer(view),
        Err(message) => Done::Refused(message),
    }
}

/// The devices, or with `profile_left_out` the profiles, the page left out of a playlist, as
/// ids. Nothing given leaves that setting as it was.
fn left_out_of(body: &Value, field: &str) -> Option<Vec<String>> {
    let list = body.get(field)?.as_array()?;
    Some(list.iter().filter_map(Value::as_str).map(str::to_string).collect())
}

/// Ids from a header, comma-separated, as the upload sends them. None when it is not sent.
fn header_ids(request: &Request, name: &str) -> Option<Vec<String>> {
    request.header(name)?;
    Some(header_text(request, name).split(',').map(str::trim).filter(|id| !id.is_empty()).map(str::to_string).collect())
}

/// Whether a profile that is not an admin may change this playlist: one it added (#62). An
/// empty id is a new playlist, which anyone logged in may add.
pub fn may_change(hub: &Hub, profile: &str, playlist: &str) -> bool {
    playlist.is_empty() || hub.server.data().added_by.get(playlist).is_some_and(|by| by == profile)
}

/// `by` is the profile adding it, when it is not the admin, noted so it may change it later.
fn save_playlist(hub: &Hub, body: &Value, by: Option<&str>) -> Done {
    let id = Some(text(body, "id")).filter(|id| !id.is_empty());
    if hub_files::token(text(body, "m3u_url")).is_some() {
        return Done::Refused("Upload the file instead.".into());
    }
    let saved = hub.server.edit_own_list(|list| list.save_playlist(id, form_of(body), flag(body, "clear_epg")));
    // An address in place of an uploaded file leaves that file unused.
    sweep_files(hub);
    let saved = match saved {
        Ok(saved) => saved,
        Err(message) => return Done::Refused(message),
    };
    if let (None, Some(by)) = (id, by) {
        hub.server.set_added_by(&saved.id, by);
    }
    if let Some(devices) = left_out_of(body, "left_out") {
        hub.server.set_left_out(&saved.id, devices);
    }
    if let Some(profiles) = left_out_of(body, "profile_left_out") {
        hub.server.set_profile_left_out(&saved.id, profiles);
    }
    if !saved.source_changed {
        return Done::Status(None);
    }
    // It is saved either way: the panel may be down for now, and a device can still try it.
    Done::Status(read_categories(hub, &saved.id).err().map(|problem| format!("Saved, but its categories could not be read. {problem}")))
}

/// `by` is the profile acting, when it is not an admin.
pub fn act(hub: &Hub, path: &str, body: &Value, by: Option<&str>) -> Done {
    let id = text(body, "id");
    let name = text(body, "name");
    match path {
        "playlist/save" => save_playlist(hub, body, by),
        "playlist/remove" => match hub.server.edit_own_list(|list| {
            list.remove_playlist(id);
            Ok(())
        }) {
            Ok(()) => {
                sweep_files(hub);
                Done::Status(None)
            }
            Err(message) => Done::Refused(message),
        },
        "categories" => {
            // A list saved before hidden categories went to the bottom (#94) is put in order once.
            if hub.server.own_list().is_some_and(|mut list| list.hidden_categories_last()) {
                let _ = hub.server.edit_own_list(|list| {
                    list.hidden_categories_last();
                    Ok(())
                });
            }
            match categories_view(hub, id) {
                Ok(view) => Done::Answer(view),
                Err(message) => Done::Refused(message),
            }
        }
        "categories/read" => match read_categories(hub, id).and_then(|()| categories_view(hub, id)) {
            Ok(view) => Done::Answer(view),
            Err(message) => Done::Refused(message),
        },
        "category/move" => {
            let to = body.get("to").and_then(Value::as_u64).unwrap_or(0) as usize;
            category_change(hub, body, |list, id, kind| list.move_category_to(id, kind, name, to))
        }
        "category/hide" => category_change(hub, body, |list, id, kind| list.set_category_hidden(id, kind, name, flag(body, "hidden"))),
        "category/lock" => category_change(hub, body, |list, id, kind| list.set_category_locked(id, kind, name, flag(body, "locked"))),
        // Several at once, saved once: `names` in the order they were chosen, and `action`.
        "categories/selected" => {
            let names: Vec<String> = body.get("names").and_then(Value::as_array).map_or_else(Vec::new, |names| names.iter().filter_map(Value::as_str).map(str::to_string).collect());
            let action = text(body, "action");
            category_change(hub, body, |list, id, kind| {
                let step = match action {
                    "up" => Some(CategoryMove::Up),
                    "down" => Some(CategoryMove::Down),
                    "top" => Some(CategoryMove::Top),
                    _ => None,
                };
                if step.is_some() || action == "bottom" {
                    let order: Vec<String> = list.categories(id, kind).iter().map(|pref| pref.name.clone()).collect();
                    let moved = match step {
                        Some(step) => step_selection(&order, &names, step),
                        None => selection_to_bottom(&order, &names),
                    };
                    for (to, name) in moved.iter().enumerate() {
                        list.move_category_to(id, kind, name, to)?;
                    }
                    return Ok(());
                }
                for name in &names {
                    match action {
                        "hide" | "show" => list.set_category_hidden(id, kind, name, action == "hide")?,
                        "lock" | "unlock" => list.set_category_locked(id, kind, name, action == "lock")?,
                        _ => return Err("Not found.".into()),
                    }
                }
                Ok(())
            })
        }
        "section/hide" => category_change(hub, body, |list, id, kind| list.set_section_hidden(id, kind, flag(body, "hidden"))),
        "settings" => {
            let form: HubSettingsForm = match serde_json::from_value(body.clone()) {
                Ok(form) => form,
                Err(_) => return Done::Refused("Those settings could not be read.".into()),
            };
            match hub.server.edit_own_list(|list| list.apply_settings(form)) {
                Ok(()) => Done::Status(None),
                Err(message) => Done::Refused(message),
            }
        }
        // The page asks first. This is here so that nothing else can do it by accident.
        "remove" if flag(body, "confirm") => {
            hub.server.remove_list();
            sweep_files(hub);
            Done::Status(None)
        }
        _ => Done::Refused("The hub does not know that action.".into()),
    }
}

/// A header the page sent through `encodeURIComponent`.
pub fn header_text(request: &Request, name: &str) -> String {
    let raw = request.header(name).unwrap_or_default();
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|byte| (*byte as char).to_digit(16));
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

/// An M3U file from the page, as a new playlist or in place of a playlist's file. The name,
/// file name, guide address, and the playlist's id come in headers, and the file is the body.
/// `by` is the profile adding it, when it is not an admin.
pub fn upload(hub: &Hub, request: &Request, by: Option<&str>) -> Done {
    let text = String::from_utf8_lossy(&request.body);
    if !hub_files::looks_like_m3u(&text) {
        return Done::Refused("That file is not an M3U playlist.".into());
    }
    let token = hub_files::new_token();
    let path = hub.files.join(format!("{token}.m3u"));
    if let Err(err) = store::write_private(&path, &request.body) {
        return Done::Refused(format!("Could not keep the file: {err}"));
    }
    let id = Some(header_text(request, "x-playlist-id")).filter(|id| !id.is_empty());
    let form = PlaylistForm {
        name: header_text(request, "x-playlist-name"),
        xtream: false,
        m3u_url: hub_files::url(&token, &header_text(request, "x-file-name")),
        epg_url: header_text(request, "x-epg-url"),
        ..PlaylistForm::default()
    };
    let saved = hub.server.edit_own_list(|list| list.save_playlist(id.as_deref(), form, false));
    // The playlist's last file, or this one if it was refused, is no longer used.
    sweep_files(hub);
    match saved {
        Ok(saved) => {
            if let (None, Some(by)) = (&id, by) {
                hub.server.set_added_by(&saved.id, by);
            }
            // Device and profile ids, comma-separated, as headers carry them.
            if let Some(devices) = header_ids(request, "x-left-out") {
                hub.server.set_left_out(&saved.id, devices);
            }
            if let Some(profiles) = header_ids(request, "x-profiles-left-out") {
                hub.server.set_profile_left_out(&saved.id, profiles);
            }
            Done::Status(read_categories(hub, &saved.id).err().map(|problem| format!("Saved, but its categories could not be read. {problem}")))
        }
        Err(message) => Done::Refused(message),
    }
}

/// Deletes every uploaded file no playlist uses: one removed, replaced, or turned into an address.
pub fn sweep_files(hub: &Hub) {
    let list = hub.server.own_list();
    let used: Vec<String> = list
        .iter()
        .flat_map(|list| list.playlists.iter())
        .filter_map(|playlist| hub_files::playlist_token(playlist).map(str::to_string))
        .collect();
    let Ok(entries) = std::fs::read_dir(&hub.files) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let token = name.strip_suffix(".m3u").unwrap_or(&name);
        if !used.iter().any(|used| used == token) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openiptv_core::playlist::PlaylistForm;

    #[test]
    fn only_a_urls_host_reaches_the_page() {
        assert_eq!(host_of("http://panel.invalid:8080/get.php?username=me&password=hunter2"), "panel.invalid:8080");
        assert_eq!(host_of("https://me:hunter2@panel.invalid/list.m3u"), "panel.invalid");
        assert_eq!(host_of("panel.invalid?password=hunter2"), "panel.invalid");
    }

    #[test]
    fn the_views_leave_out_every_secret() {
        let mut list = new_list();
        let xtream = PlaylistForm { name: "P".into(), xtream: true, host: "http://panel.invalid".into(), username: "me".into(), password: "hunter2".into(), ..PlaylistForm::default() };
        list.save_playlist(None, xtream, false).unwrap();
        let m3u = PlaylistForm { name: "M".into(), m3u_url: "http://list.invalid/get?password=hunter2".into(), epg_url: "http://guide.invalid/x?password=hunter2".into(), ..PlaylistForm::default() };
        list.save_playlist(None, m3u, false).unwrap();
        list.settings.parental_pin_hash = "pinhash".into();
        list.settings.tmdb_api_key = "tmdbkey".into();
        let shown: Vec<Value> = list.playlists.iter().map(|playlist| playlist_view(&list, playlist)).collect();
        let text = format!("{shown:?} {}", settings_view(&list));
        for secret in ["hunter2", "pinhash", "tmdbkey"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        assert!(text.contains("panel.invalid") && text.contains("list.invalid") && text.contains("guide.invalid"), "{text}");
        assert_eq!(settings_view(&list)["pin_set"], true);
        assert_eq!(settings_view(&list)["tmdb_set"], true);
    }
}
