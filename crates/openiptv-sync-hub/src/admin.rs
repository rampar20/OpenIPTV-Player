//! The admin page's files and its API. A device's key never comes through here. `own` has the
//! hub's list.

use std::net::TcpStream;

use openiptv_core::about;
use openiptv_core::settings::DateFormat;
use openiptv_core::sync::server::{HubDevice, HubProfile};
use openiptv_lan::local_addresses;
use serde_json::{json, Value};

use crate::auth::Who;
use crate::http::{respond, write_device_reply, write_reply, Request};
use crate::{own, people, watch, Hub};

const PAGE: &str = include_str!("../www/index.html");
const SCRIPT: &str = include_str!("../www/admin.js");
const STYLE: &str = include_str!("../www/admin.css");
const ICON: &str = include_str!("../../../assets/home_icons/OpenIPTV_icon.svg");
/// Where the page sends an M3U file. Only this may be large, and only once logged in.
pub const UPLOAD_PATH: &str = "/api/own/playlist/upload";
/// Where the page sends a backup to restore (#102). Large too, and only for an admin.
pub const RESTORE_PATH: &str = "/api/backup/restore";

pub fn route(stream: &mut TcpStream, hub: &Hub, request: &Request) {
    // Devices, which may reach the hub only through this port, as behind a reverse proxy.
    if request.path.starts_with("/v1/") {
        let reply = hub.server.answer(&request.method, &request.path, request.headers.clone(), request.body.clone());
        return write_device_reply(stream, reply.status, reply.content_type, reply.etag.as_deref(), &reply.body);
    }
    if let Some(path) = request.path.strip_prefix("/api/") {
        return api(stream, hub, request, path);
    }
    if request.path == "/watch" || request.path.starts_with("/watch/") {
        return watch::serve(stream, hub, request);
    }
    if request.method != "GET" {
        return write_reply(stream, 400, "text/plain", "", b"Bad request");
    }
    let (content_type, body) = match request.path.as_str() {
        "/" => ("text/html; charset=utf-8", PAGE),
        "/admin.js" => ("text/javascript; charset=utf-8", SCRIPT),
        "/admin.css" => ("text/css; charset=utf-8", STYLE),
        "/icon.svg" => ("image/svg+xml", ICON),
        _ => return write_reply(stream, 404, "text/plain", "", b"Not found"),
    };
    write_reply(stream, 200, content_type, "Cache-Control: no-cache\r\n", body.as_bytes());
}

fn api(stream: &mut TcpStream, hub: &Hub, request: &Request, path: &str) {
    let session = hub.auth.session_of(request);
    match (request.method.as_str(), path) {
        ("GET", "info") => {
            return respond(stream, 200, &json!({
                "version": about::version_label_in(hub_language(hub)),
                "needs_setup": hub.auth.needs_setup(),
                "logged_in": session.is_some(),
                // "member" sees the page but changes little (#62).
                "role": match session.as_ref().map(|who| access(hub, who)) {
                    Some(Access::Full) => "admin",
                    Some(Access::Member(_)) => "member",
                    Some(Access::Gone) => "profile",
                    None => "",
                },
                // A profile also has its own page.
                "profile": matches!(session, Some(Who::Profile(_))),
                // Whether Watch, the player at /watch/, is turned on (OPENIPTV_WATCH).
                "watch": hub.watch_on,
            }));
        }
        // The words of the admin page and Watch, in the language of the hub's Device Settings.
        // Before any login, since the sign-in page shows them too.
        ("GET", "words") => {
            let language = hub_language(hub);
            return respond(stream, 200, &json!({ "language": language.code(), "words": openiptv_core::i18n::catalog(language) }));
        }
        ("POST", "setup") => {
            hub.auth.setup(stream, request);
            // The admin's login may now sign a phone in.
            return hub.server.set_admin_sign_in(hub.auth.sign_in_login());
        }
        ("POST", "login") => return hub.auth.login(stream, request, &people::logins(hub)),
        ("POST", "logout") => return hub.auth.logout(stream, request),
        _ => {}
    }
    let Some(who) = session else {
        return respond(stream, 401, &json!({ "error": "Log in first." }));
    };
    // Profiles' pictures, by id. The address carries the picture's version, so it may be kept.
    if let (Some(id), "GET") = (path.strip_prefix("picture/"), request.method.as_str()) {
        return match people::picture(hub, id) {
            Some(bytes) => {
                let content_type = if bytes.starts_with(&[0xFF, 0xD8]) { "image/jpeg" } else { "image/png" };
                write_reply(stream, 200, content_type, "Cache-Control: private, max-age=31536000\r\n", &bytes)
            }
            None => write_reply(stream, 404, "text/plain", "", b"Not found"),
        };
    }
    // Watch, the hub's player, for the admin and for each profile.
    if let Some(path) = path.strip_prefix("watch/") {
        return watch::api(stream, hub, request, path, &who);
    }
    let access = access(hub, &who);
    if matches!(access, Access::Gone) {
        return respond(stream, 401, &json!({ "error": "Profiles are turned off on this hub." }));
    }
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    // A profile's own page: its favourites, progress, category order, and login.
    if let Who::Profile(id) = &who {
        let mine = match path {
            "me" => Some(""),
            other => other.strip_prefix("me/"),
        };
        if let Some(mine) = mine {
            return answer_own(stream, hub, people::me(hub, id, mine, &body));
        }
    }
    // A profile that is not an admin sees the page, pairs devices, adds playlists, and changes
    // the playlists it added, and nothing else (#62).
    let member = match &access {
        Access::Member(id) => Some(id.as_str()),
        _ => None,
    };
    if let Some(id) = member {
        if !member_may(hub, id, request, path, &body) {
            return respond(stream, 403, &json!({ "error": "Only an admin can do that." }));
        }
    }
    if request.method == "POST" && request.path == UPLOAD_PATH {
        return answer_own_as(stream, hub, own::upload(hub, request, member), member);
    }
    if let (Some(path), "POST") = (path.strip_prefix("own/"), request.method.as_str()) {
        return answer_own_as(stream, hub, own::act(hub, path, &body, member), member);
    }
    if let (Some(path), "POST") = (path.strip_prefix("profiles/"), request.method.as_str()) {
        return answer_own(stream, hub, people::admin(hub, path, &body));
    }
    match (request.method.as_str(), path) {
        // A backup of everything the hub keeps, downloaded at once (#102). Only an admin gets
        // here: a member's `member_may` refuses both.
        ("GET", "backup") => {
            return match crate::backup::make(hub, &hub.data) {
                Ok(bytes) => {
                    let name = crate::backup::file_name(chrono::Local::now());
                    write_reply(stream, 200, "application/gzip", &format!("Content-Disposition: attachment; filename=\"{name}\"\r\nCache-Control: no-store\r\n"), &bytes)
                }
                Err(err) => respond(stream, 500, &json!({ "error": format!("Could not make the backup: {err}") })),
            };
        }
        ("POST", "backup/restore") => {
            return match crate::backup::read(&request.body).and_then(|unpacked| crate::backup::restore(hub, &hub.data, unpacked)) {
                Ok(()) => respond(stream, 200, &json!({ "ok": true })),
                Err(err) => respond(stream, 400, &json!({ "error": err })),
            };
        }
        ("GET", "status") => {}
        ("POST", "token") => {
            if body.get("open").and_then(Value::as_bool).unwrap_or(false) {
                hub.server.open_pairing();
            } else {
                hub.server.close_pairing();
            }
        }
        ("POST", "clients/remove") => match body.get("id").and_then(Value::as_str) {
            Some(id) => {
                if !hub.server.remove_client(id) {
                    return respond(stream, 400, &json!({ "error": openiptv_core::i18n::tr_in(hub_language(hub), "This is the PC running the Sync Hub. It stays while the hub runs there.") }));
                }
            }
            None => return respond(stream, 400, &json!({ "error": "Which device?" })),
        },
        _ => return respond(stream, 404, &json!({ "error": "Not found." })),
    }
    respond(stream, 200, &status_for(hub, member));
}

/// The language the hub's Device Settings choose, which its pages show. Not set for the whole
/// process, since a desktop running the hub shows its own.
pub fn hub_language(hub: &Hub) -> openiptv_core::i18n::Language {
    hub.server.own_list().map_or_else(Default::default, |list| openiptv_core::i18n::Language::from_setting(&list.settings.language))
}

/// What a login may do on this page (#62).
enum Access {
    /// The admin's login, or a profile marked admin.
    Full,
    /// A profile that is not an admin, by id.
    Member(String),
    /// A profile that is gone, or profiles turned off.
    Gone,
}

fn access(hub: &Hub, who: &Who) -> Access {
    match who {
        Who::Admin => Access::Full,
        Who::Profile(id) => match people::logins(hub).into_iter().find(|profile| &profile.id == id) {
            Some(profile) if profile.admin => Access::Full,
            Some(profile) => Access::Member(profile.id),
            None => Access::Gone,
        },
    }
}

/// What a profile that is not an admin may do (#62): read the page and a playlist's
/// categories, pair a device, add a playlist, and change or remove one it added.
fn member_may(hub: &Hub, profile: &str, request: &Request, path: &str, body: &Value) -> bool {
    let text = |name: &str| body.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
    if request.method == "POST" && request.path == UPLOAD_PATH {
        return own::may_change(hub, profile, &own::header_text(request, "x-playlist-id"));
    }
    match (request.method.as_str(), path) {
        ("GET", "status") | ("POST", "token") | ("POST", "own/categories") => true,
        ("POST", "own/playlist/remove") => !text("id").is_empty() && own::may_change(hub, profile, &text("id")),
        ("POST", "own/playlist/save") => own::may_change(hub, profile, &text("id")),
        ("POST", other) if other.starts_with("own/categor") || other.starts_with("own/section/") => !text("id").is_empty() && own::may_change(hub, profile, &text("id")),
        _ => false,
    }
}

fn answer_own(stream: &mut TcpStream, hub: &Hub, done: own::Done) {
    answer_own_as(stream, hub, done, None)
}

fn answer_own_as(stream: &mut TcpStream, hub: &Hub, done: own::Done, member: Option<&str>) {
    match done {
        own::Done::Status(warning) => {
            let mut answer = status_for(hub, member);
            answer["warning"] = warning.map_or(Value::Null, Value::String);
            respond(stream, 200, &answer)
        }
        own::Done::Answer(answer) => respond(stream, 200, &answer),
        own::Done::Refused(message) => respond(stream, 409, &json!({ "error": message })),
    }
}

fn device_view(device: &HubDevice, playing: &[(String, String)], profiles: &[HubProfile]) -> Value {
    // What it plays from an account with a connection limit, while it says so.
    let title = playing.iter().find(|(id, _)| *id == device.id).map(|(_, title)| title.clone());
    // Who it signed in as, if it did.
    let profile = profiles.iter().find(|profile| !device.profile.is_empty() && profile.id == device.profile).map(|profile| profile.name.clone());
    json!({ "id": device.id, "name": device.name, "paired_at": device.paired_at, "last_seen": device.last_seen, "playing": title, "profile": profile, "host": device.host })
}

/// The hub's time, and its time zone: `TZ` when set, else the computer's own. A container
/// with neither uses the image's, UTC.
/// In the date and time formats chosen in the hub's Device Settings.
fn hub_time(hub: &Hub) -> String {
    use chrono::Datelike;
    let now = chrono::Local::now();
    let (twenty_four, date_format) = hub
        .server
        .own_list()
        .map_or((false, DateFormat::default()), |list| (list.settings.time_format_24h, list.settings.date_format));
    let date = date_format.format_in(hub_language(hub), now.year(), now.month(), now.day());
    let clock = now.format(if twenty_four { "%H:%M" } else { "%-I:%M %p" });
    format!("{date}, {clock} ({})", time_zone_name(&now))
}

fn time_zone_name(now: &chrono::DateTime<chrono::Local>) -> String {
    if let Some(name) = std::env::var("TZ").ok().map(|zone| zone.trim_start_matches(':').trim().to_string()).filter(|zone| !zone.is_empty()) {
        return name;
    }
    // /etc/localtime is a link into the zone files, unless a host's copy is mounted over it.
    if let Ok(target) = std::fs::read_link("/etc/localtime") {
        if let Some((_, name)) = target.to_string_lossy().split_once("zoneinfo/") {
            return name.to_string();
        }
    }
    format!("UTC{}", now.format("%:z"))
}

/// The page's status as this login sees it: a profile that is not an admin (`member`) is told
/// which playlists it may change, and is not sent the usernames of the others (#62).
fn status_for(hub: &Hub, member: Option<&str>) -> Value {
    let mut answer = status(hub);
    let added_by = hub.server.data().added_by;
    if let Some(playlists) = answer["own"]["playlists"].as_array_mut() {
        for playlist in playlists {
            let id = playlist["id"].as_str().unwrap_or_default().to_string();
            let mine = member.is_none_or(|member| added_by.get(&id).is_some_and(|by| by == member));
            playlist["mine"] = json!(mine);
            if !mine {
                if let Some(source) = playlist["source"].as_object_mut() {
                    source.remove("username");
                }
            }
        }
    }
    answer["admin"] = json!(member.is_none());
    answer
}

fn status(hub: &Hub) -> Value {
    let data = hub.server.data();
    let updates = {
        let updates = hub.updates.lock().expect("update status");
        // A release newer than this hub means the hub itself wants updating too, as by rebuilding its image.
        let hub_behind = updates.offering.as_deref().filter(|offering| openiptv_core::update::is_newer(offering, about::VERSION));
        json!({ "on": updates.on, "offering": updates.offering, "problem": updates.problem, "hub_behind": hub_behind, "releases": updates.releases })
    };
    let playing = hub.server.playing();
    json!({
        "hub": {
            "name": data.name,
            "version": about::version_label_in(hub_language(hub)),
            // The hub's own clock and time zone, so whoever runs it can see they are right.
            "time": hub_time(hub),
            "sync_port": hub.sync_port,
            // A container's own addresses are of no use to a TV.
            "addresses": if hub.bridged { Vec::new() } else { local_addresses() },
            // Its address behind a reverse proxy, which devices may use too (#99).
            "public_url": hub.public_url,
        },
        // The TV build paired devices can update to, and whether this hub looks for new ones.
        "updates": updates,
        "own": own::view(hub),
        "profiles": people::view(hub),
        "clients": data.clients.iter().map(|device| device_view(device, &playing, &data.profiles.list)).collect::<Vec<_>>(),
        "token": hub.server.pairing().map(|(code, seconds)| json!({ "code": code, "seconds": seconds })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_view_leaves_out_its_key() {
        let device = HubDevice { id: "t".into(), name: "TV".into(), key: "devicekey".into(), paired_at: 1, last_seen: 2, profile: String::new(), host: false };
        let text = device_view(&device, &[], &[]).to_string();
        assert!(!text.contains("devicekey") && text.contains("TV"), "{text}");
    }
}
