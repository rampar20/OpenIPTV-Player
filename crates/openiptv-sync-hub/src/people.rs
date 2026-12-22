//! Profiles on the admin page, and each profile's own page. The admin turns profiles on, adds
//! them, and sets their passwords and PINs. A person logged in as a profile sees only their own:
//! favourites, watch progress, and category order, for the hub's playlists. Hashes never reach
//! either page. The rules of a profile's data are in core's `sync::profiles`.

use openiptv_core::parental::{hash_pin, new_pin_problem};
use openiptv_core::playlist::{ItemKind, PlaylistKind};
use openiptv_core::sync::streams::account_key;
use openiptv_core::settings::{now_ms, CategoryMove, WatchKind};
use openiptv_core::sync::hub_list::new_list;
use openiptv_core::sync::profiles::{self, categories_seen, picture_problem, CategoryEdit, OwnCategories, ProfileDoc};
use openiptv_core::sync::server::{HubProfile, HubProfiles};
use serde_json::{json, Value};

use crate::auth::{hash_password, verify, MIN_PASSWORD};
use crate::own::Done;
use crate::Hub;

const SECTIONS: [(ItemKind, &str, &str); 3] = [(ItemKind::Live, "live", "Live TV"), (ItemKind::Movie, "movie", "Movies"), (ItemKind::Series, "series", "Series")];

fn text<'a>(body: &'a Value, name: &str) -> &'a str {
    body.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn flag(body: &Value, name: &str) -> bool {
    body.get(name).and_then(Value::as_bool).unwrap_or(false)
}

/// Names a picture's version, so the page fetches it again only once it changes. None for none.
pub fn picture_version(picture: &str) -> Option<String> {
    use std::hash::{Hash, Hasher};
    if picture.is_empty() {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    picture.hash(&mut hasher);
    Some(format!("{:016x}", hasher.finish()))
}

/// A new picture, an empty one to remove it, or None to keep the saved one.
fn picture_change(body: &Value) -> Result<Option<String>, String> {
    if flag(body, "clear_picture") {
        return Ok(Some(String::new()));
    }
    let picture = text(body, "picture").trim();
    if picture.is_empty() {
        return Ok(None);
    }
    match picture_problem(picture) {
        Some(problem) => Err(problem.into()),
        None => Ok(Some(picture.to_string())),
    }
}

/// A profile's picture, for the page to show. Anyone logged in may see any profile's.
pub fn picture(hub: &Hub, id: &str) -> Option<Vec<u8>> {
    let profile = hub.server.profiles().list.into_iter().find(|profile| profile.id == id)?;
    profile.summary().picture_bytes()
}

/// The hub's Xtream playlists as (account key, playlist name), to name what a profile holds.
fn accounts(hub: &Hub) -> Vec<(String, String)> {
    hub.server
        .own_list()
        .map(|list| {
            list.playlists
                .iter()
                .filter_map(|playlist| match &playlist.kind {
                    PlaylistKind::Xtream(account) => Some((account_key(account), playlist.name.clone())),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The connections a profile holds now, each named by its playlist, for its editor (#115).
fn connections(hub: &Hub, id: &str, accounts: &[(String, String)]) -> Vec<Value> {
    hub.server
        .profile_holds(id)
        .into_iter()
        .map(|held| {
            let playlist = accounts.iter().find(|(key, _)| *key == held.account).map(|(_, name)| name.clone()).unwrap_or_default();
            json!({ "account": held.account, "playlist": playlist, "device": held.device, "title": held.title, "idle": held.idle })
        })
        .collect()
}

/// What the admin page shows of the profiles.
pub fn view(hub: &Hub) -> Value {
    let profiles = hub.server.profiles();
    let accounts = accounts(hub);
    json!({
        "allowed": hub.profiles,
        "enabled": profiles.enabled,
        "list": profiles.list.iter().map(|profile| json!({
            "id": profile.id,
            "name": profile.name,
            "has_pin": !profile.pin_hash.is_empty(),
            "picture": picture_version(&profile.picture),
            "hide_locked": profile.hide_locked,
            "admin": profile.admin,
            "connections": connections(hub, &profile.id, &accounts),
        })).collect::<Vec<_>>(),
    })
}

/// The profiles that may log in to the page: none while profiles are off.
pub fn logins(hub: &Hub) -> Vec<HubProfile> {
    let profiles = hub.server.profiles();
    if hub.profiles && profiles.enabled {
        profiles.list
    } else {
        Vec::new()
    }
}

fn name_problem(hub: &Hub, profiles: &HubProfiles, name: &str, id: Option<&str>) -> Option<String> {
    if name.is_empty() {
        return Some("Enter a name.".into());
    }
    if name.chars().count() > 40 {
        return Some("Use a shorter name, up to 40 characters.".into());
    }
    if hub.auth.admin_name().is_some_and(|admin| admin.trim().eq_ignore_ascii_case(name)) {
        return Some("That is the admin's username. Choose another name.".into());
    }
    let taken = profiles.list.iter().any(|profile| Some(profile.id.as_str()) != id && profile.name.trim().eq_ignore_ascii_case(name));
    taken.then(|| format!("There is already a profile called {name}."))
}

fn password_problem(password: &str) -> Option<String> {
    (password.chars().count() < MIN_PASSWORD).then(|| format!("Use a password of at least {MIN_PASSWORD} characters."))
}

/// A new PIN's hash, an empty one to clear it, or None to keep the saved one.
fn pin_change(body: &Value) -> Result<Option<String>, String> {
    if flag(body, "clear_pin") {
        return Ok(Some(String::new()));
    }
    let pin = text(body, "pin").trim();
    if pin.is_empty() {
        return Ok(None);
    }
    if let Some(problem) = new_pin_problem(pin) {
        return Err(problem.into());
    }
    Ok(Some(hash_pin(pin)))
}

/// Adds a profile, or changes one's name, password, or PIN. A new profile needs a password.
fn save(hub: &Hub, profiles: &mut HubProfiles, body: &Value) -> Result<String, String> {
    let id = text(body, "id");
    let name = text(body, "name").trim().to_string();
    let existing = (!id.is_empty()).then_some(id);
    if let Some(problem) = name_problem(hub, profiles, &name, existing) {
        return Err(problem);
    }
    let password = text(body, "password");
    let password_hash = match (password.is_empty(), existing) {
        (true, Some(_)) => None,
        (true, None) => return Err("Enter a password, so they can log in to their page.".into()),
        (false, _) => {
            if let Some(problem) = password_problem(password) {
                return Err(problem);
            }
            Some(hash_password(password).ok_or("Could not use that password.")?)
        }
    };
    let pin = pin_change(body)?;
    let picture = picture_change(body)?;
    let profile = match existing {
        Some(id) => profiles.list.iter_mut().find(|profile| profile.id == id).ok_or("That profile is gone.")?,
        None => {
            profiles.list.push(HubProfile { id: uuid::Uuid::new_v4().to_string(), ..HubProfile::default() });
            profiles.list.last_mut().expect("just added")
        }
    };
    profile.name = name;
    profile.hide_locked = flag(body, "hide_locked");
    // Is Admin (#62). Left alone when the page did not send it, as when turning profiles on.
    if let Some(admin) = body.get("admin").and_then(Value::as_bool) {
        profile.admin = admin;
    }
    if let Some(hash) = password_hash {
        profile.password_hash = hash;
    }
    if let Some(hash) = pin {
        profile.pin_hash = hash;
    }
    if let Some(picture) = picture {
        profile.picture = picture;
    }
    Ok(profile.id.clone())
}

/// The editor's ticked playlists for one profile (#32): each playlist leaves out the profile, or
/// stops leaving it out, as the playlist's own editor would. Nothing sent leaves them as they are.
fn set_accessible(hub: &Hub, profile: &str, body: &Value) {
    let Some(allowed) = body.get("playlists").and_then(Value::as_array) else {
        return;
    };
    let allowed: Vec<&str> = allowed.iter().filter_map(Value::as_str).collect();
    let Some(list) = hub.server.own_list() else {
        return;
    };
    let left_out = hub.server.data().profile_left_out;
    for playlist in &list.playlists {
        let mut left: Vec<String> = left_out.get(&playlist.id).cloned().unwrap_or_default();
        let had = left.iter().any(|id| id == profile);
        let wanted_out = !allowed.contains(&playlist.id.as_str());
        if had == wanted_out {
            continue;
        }
        if wanted_out {
            left.push(profile.to_string());
        } else {
            left.retain(|id| id != profile);
        }
        hub.server.set_profile_left_out(&playlist.id, left);
    }
}

/// Why a hub started without profiles refuses them. Every hub has them since 0.1.56 (#77).
const PROFILES_NEED_OWN_HUB: &str = "This Sync Hub was started without profiles.";

/// The admin's profile actions, under `/api/profiles/`.
pub fn admin(hub: &Hub, path: &str, body: &Value) -> Done {
    if !hub.profiles {
        return Done::Refused(PROFILES_NEED_OWN_HUB.into());
    }
    let done = match path {
        // Turning profiles on needs at least one profile, so the first is made here if there is none.
        "enable" => hub.server.edit_profiles(|profiles| {
            if profiles.list.is_empty() {
                save(hub, profiles, body)?;
            }
            profiles.enabled = true;
            Ok(())
        }),
        "disable" => hub.server.edit_profiles(|profiles| {
            profiles.enabled = false;
            Ok(())
        }),
        "save" => {
            let changed_password = !text(body, "password").is_empty();
            hub.server.edit_profiles(|profiles| save(hub, profiles, body)).map(|id| {
                if changed_password {
                    hub.auth.end_sessions_of(&id);
                }
                set_accessible(hub, &id, body);
            })
        }
        "remove" => {
            let id = text(body, "id").to_string();
            hub.server
                .edit_profiles(|profiles| {
                    if profiles.enabled && profiles.list.len() == 1 {
                        return Err("Profiles need at least one profile. Turn profiles off first, or add another.".into());
                    }
                    let before = profiles.list.len();
                    profiles.list.retain(|profile| profile.id != id);
                    if profiles.list.len() == before {
                        return Err("That profile is gone.".into());
                    }
                    Ok(())
                })
                .map(|()| hub.auth.end_sessions_of(&id))
        }
        // Closes a profile's connection to one playlist's account (#115).
        "close" => {
            let account = text(body, "account");
            if account.is_empty() {
                return Done::Refused("Which connection?".into());
            }
            hub.server.close_profile_connection(text(body, "id"), account);
            Ok(())
        }
        _ => return Done::Refused("Not found.".into()),
    };
    match done {
        Ok(()) => Done::Status(None),
        Err(message) => Done::Refused(message),
    }
}

// ---- A profile's own page ----

fn kind_of(body: &Value) -> Result<ItemKind, String> {
    SECTIONS
        .iter()
        .find(|(_, name, _)| *name == text(body, "kind"))
        .map(|(kind, _, _)| *kind)
        .ok_or_else(|| "Which section?".to_string())
}

fn step_of(body: &Value) -> Result<CategoryMove, String> {
    match text(body, "step") {
        "up" => Ok(CategoryMove::Up),
        "down" => Ok(CategoryMove::Down),
        "top" => Ok(CategoryMove::Top),
        _ => Err("Which way?".into()),
    }
}

/// The hub's own category order for a playlist, as a profile starts from.
fn hub_order(hub: &Hub, playlist: &str) -> OwnCategories {
    let list = hub.server.own_list().unwrap_or_else(new_list);
    OwnCategories {
        live: list.categories(playlist, ItemKind::Live).to_vec(),
        movie: list.categories(playlist, ItemKind::Movie).to_vec(),
        series: list.categories(playlist, ItemKind::Series).to_vec(),
    }
}

fn kind_name(kind: WatchKind) -> &'static str {
    match kind {
        WatchKind::Movie => "Movie",
        WatchKind::Episode => "Episode",
        WatchKind::Series => "Series",
        WatchKind::Channel => "Channel",
    }
}

/// What a profile's page shows: each of the hub's playlists, with this profile's favourites,
/// progress, and categories.
pub fn me_view(hub: &Hub, id: &str) -> Value {
    let Some(profile) = hub.server.profiles().list.into_iter().find(|profile| profile.id == id) else {
        return json!({ "gone": true });
    };
    let list = hub.server.own_list().unwrap_or_else(new_list);
    let playlists: Vec<Value> = list
        .playlists
        .iter()
        .map(|playlist| {
            let doc = profile.doc.playlists.get(&playlist.id).cloned().unwrap_or_default();
            let favourites: Vec<Value> = doc
                .favorites
                .value
                .iter()
                .map(|favourite| {
                    let item = doc.items.get(favourite);
                    json!({
                        "id": favourite,
                        "title": item.map_or(favourite.as_str(), |item| item.title.as_str()),
                        "kind": item.map(|item| match item.kind { ItemKind::Live => "Channel", ItemKind::Movie => "Movie", ItemKind::Series => "Series" }),
                    })
                })
                .collect();
            let mut watched: Vec<_> = doc.history.values().filter_map(|entry| entry.value.clone().map(|value| (entry.at, value))).collect();
            watched.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
            let progress: Vec<Value> = watched
                .iter()
                .map(|(at, entry)| {
                    let series = (!entry.parent_id.is_empty()).then(|| doc.items.get(&entry.parent_id)).flatten();
                    json!({
                        "id": entry.id,
                        "title": series.map_or(entry.title.clone(), |series| format!("{}: {}", series.title, entry.title)),
                        "kind": kind_name(entry.kind),
                        "completed": entry.completed,
                        "percent": (entry.duration_secs > 0.0).then(|| (entry.position_secs / entry.duration_secs * 100.0).round().clamp(0.0, 100.0)),
                        "at": at / 1000,
                    })
                })
                .collect();
            let (categories, own) = categories_seen(&profile.doc, &playlist.id, &hub_order(hub, &playlist.id));
            let sections: Vec<Value> = SECTIONS
                .iter()
                .map(|(kind, name, label)| {
                    let prefs = match kind {
                        ItemKind::Live => &categories.live,
                        ItemKind::Movie => &categories.movie,
                        ItemKind::Series => &categories.series,
                    };
                    json!({ "kind": name, "label": label, "categories": prefs })
                })
                .collect();
            json!({ "id": playlist.id, "name": playlist.name, "favourites": favourites, "progress": progress, "sections": sections, "own": own })
        })
        .collect();
    json!({ "id": profile.id, "name": profile.name, "has_pin": !profile.pin_hash.is_empty(), "picture": picture_version(&profile.picture), "playlists": playlists })
}

fn edit_doc(hub: &Hub, id: &str, edit: impl FnOnce(&mut ProfileDoc, u64) -> Result<bool, String>) -> Result<(), String> {
    hub.server.edit_profiles(|profiles| {
        let profile = profiles.list.iter_mut().find(|profile| profile.id == id).ok_or("Your profile is gone.")?;
        edit(&mut profile.doc, now_ms())?;
        Ok(())
    })
}

/// A profile's own actions, under `/api/me/`.
pub fn me(hub: &Hub, id: &str, path: &str, body: &Value) -> Done {
    let playlist = text(body, "playlist").to_string();
    let done = match path {
        "" => return Done::Answer(me_view(hub, id)),
        "favourite/move" => step_of(body).and_then(|step| edit_doc(hub, id, |doc, now| Ok(profiles::move_favorite(doc, &playlist, text(body, "id"), step, now)))),
        "favourite/remove" => edit_doc(hub, id, |doc, now| Ok(profiles::remove_favorite(doc, &playlist, text(body, "id"), now))),
        "progress/clear" => {
            let title = text(body, "id");
            edit_doc(hub, id, |doc, now| Ok(profiles::clear_progress(doc, &playlist, (!title.is_empty()).then_some(title), now)))
        }
        "category/move" | "category/hide" => kind_of(body).and_then(|kind| {
            let edit = if path == "category/move" { step_of(body).map(CategoryEdit::Move)? } else { CategoryEdit::Hide(flag(body, "hidden")) };
            let order = hub_order(hub, &playlist);
            edit_doc(hub, id, |doc, now| Ok(profiles::edit_category(doc, &playlist, &order, kind, text(body, "name"), edit, now)))
        }),
        "categories/hub" => edit_doc(hub, id, |doc, now| Ok(profiles::use_hub_order(doc, &playlist, now))),
        "password" => hub.server.edit_profiles(|profiles| {
            let profile = profiles.list.iter_mut().find(|profile| profile.id == id).ok_or("Your profile is gone.")?;
            if !verify(text(body, "current"), &profile.password_hash) {
                return Err("Your current password is not right.".into());
            }
            let password = text(body, "password");
            if let Some(problem) = password_problem(password) {
                return Err(problem);
            }
            profile.password_hash = hash_password(password).ok_or("Could not use that password.")?;
            Ok(())
        }),
        "pin" => pin_change(body).and_then(|pin| {
            hub.server.edit_profiles(|profiles| {
                let profile = profiles.list.iter_mut().find(|profile| profile.id == id).ok_or("Your profile is gone.")?;
                if let Some(hash) = pin {
                    profile.pin_hash = hash;
                }
                Ok(())
            })
        }),
        "picture" => picture_change(body).and_then(|picture| {
            hub.server.edit_profiles(|profiles| {
                let profile = profiles.list.iter_mut().find(|profile| profile.id == id).ok_or("Your profile is gone.")?;
                if let Some(picture) = picture {
                    profile.picture = picture;
                }
                Ok(())
            })
        }),
        _ => return Done::Refused("Not found.".into()),
    };
    match done {
        Ok(()) => Done::Answer(me_view(hub, id)),
        Err(message) => Done::Refused(message),
    }
}
