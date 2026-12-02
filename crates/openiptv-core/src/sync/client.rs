//! The device side of the Sync Hub. These calls block on the network, with short timeouts so
//! an unreachable hub is reported quickly. Nothing here changes saved settings.

use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::StatusCode;

use super::crypto;
use super::server::{
    command_context, config_context, reply_context, Command, CommandAction, ConfirmReply, ConfirmRequest, HubAnswer, NonceReply, PairReply, PairRequest,
    PairRole, SignInReply, SignInRequest, CONFIRM_TEXT, CONTEXT_CONFIRM, CONTEXT_PAIR,
};
use super::profiles::{ProfileDoc, ProfileSummary, ProfileSync};
use super::{ServerInfo, SyncPayload, DEFAULT_PORT, PROTOCOL_VERSION, SCHEMA_VERSION};
use crate::error::{Error, Result};
use crate::settings::SyncClientState;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(20);
/// Asking for a connection holds up playing, so a hub that is away is given up on quickly.
const STREAM_CONNECT_TIMEOUT: Duration = Duration::from_millis(1200);
const STREAM_TIMEOUT: Duration = Duration::from_secs(3);

fn http() -> Result<Client> {
    Ok(Client::builder().connect_timeout(CONNECT_TIMEOUT).timeout(TOTAL_TIMEOUT).build()?)
}

fn base(host: &str, port: u16) -> String {
    format!("http://{}:{port}", host.trim())
}

/// Where this device reaches its hub: the whole address it signed in with, or its network address.
fn base_of(state: &SyncClientState) -> String {
    if state.url.is_empty() {
        base(&state.host, state.port)
    } else {
        state.url.trim_end_matches('/').to_string()
    }
}

/// The hub's address as the viewer knows it, for messages.
pub fn address_of(state: &SyncClientState) -> String {
    if state.url.is_empty() {
        format!("{}:{}", state.host, state.port)
    } else {
        state.url.clone()
    }
}

/// A failure the viewer can act on, without the request's address.
fn unreachable(place: &str, err: reqwest::Error) -> Error {
    if err.is_connect() || err.is_timeout() {
        return Error::Sync(crate::tf!("Could not reach a Sync Hub at {place}.", place));
    }
    Error::from(err)
}

/// A hub's address as typed: a name behind a reverse proxy, such as `hub.example.com` (HTTPS
/// unless `http://` is given), or a network address, such as `192.168.1.20` or
/// `192.168.1.20:8080` (HTTP, on the sync port unless another is given). Either of a hub's ports
/// answers devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubAddress {
    pub url: String,
    pub host: String,
    pub port: u16,
}

pub fn hub_address(text: &str) -> Result<HubAddress> {
    let text = text.trim().trim_end_matches('/');
    let bad = || Error::Sync("Enter the Sync Hub's address, such as hub.example.com or 192.168.1.20.".into());
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return Err(bad());
    }
    let typed_scheme = text.contains("://");
    let with_scheme = if typed_scheme {
        text.to_string()
    } else {
        // Names are not case-sensitive, and a phone's keyboard may start one with a capital.
        let host = text.split(['/', ':']).next().unwrap_or_default().to_ascii_lowercase();
        let has_port = text.rsplit_once(':').is_some_and(|(_, port)| !port.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()));
        let local = host.parse::<std::net::IpAddr>().is_ok() || !host.contains('.') || host.ends_with(".local") || host.ends_with(".lan");
        if local || has_port {
            format!("http://{text}")
        } else {
            format!("https://{text}")
        }
    };
    let parsed = url::Url::parse(&with_scheme).map_err(|_| bad())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(bad());
    }
    let host = parsed.host_str().ok_or_else(bad)?.to_string();
    // A network address with no port is the sync port, as on the hub's admin page.
    let port = match parsed.port() {
        Some(port) => port,
        None if !typed_scheme && parsed.scheme() == "http" => DEFAULT_PORT,
        None => parsed.port_or_known_default().unwrap_or(80),
    };
    let shown_port = if parsed.port_or_known_default() == Some(port) && parsed.port().is_none() { String::new() } else { format!(":{port}") };
    let path = parsed.path().trim_end_matches('/');
    Ok(HubAddress { url: format!("{}://{host}{shown_port}{path}", parsed.scheme()), host, port })
}

pub fn server_info(host: &str, port: u16) -> Result<ServerInfo> {
    info_at(&base(host, port), &format!("{host}:{port}"))
}

fn info_at(url: &str, place: &str) -> Result<ServerInfo> {
    let reply = http()?.get(format!("{url}/v1/info")).send().map_err(|err| unreachable(place, err))?;
    if !reply.status().is_success() {
        return Err(Error::Sync("That address did not answer like a Sync Hub.".into()));
    }
    reply.json().map_err(|_| Error::Sync("That address did not answer like a Sync Hub.".into()))
}

/// The TV build the hub offers, whatever its version. None when it offers none. Blocks on the
/// network.
pub fn update_offered(state: &SyncClientState) -> Result<Option<crate::update::AppUpdate>> {
    let reply = http()?
        .get(format!("{}/v1/update", base_of(state)))
        .header("x-openiptv-device", &state.device_id)
        .send()
        .map_err(|err| unreachable(&address_of(state), err))?;
    match reply.status() {
        StatusCode::NOT_FOUND => Ok(None),
        StatusCode::UNAUTHORIZED => Err(Error::SyncRevoked),
        _ => Ok(Some(reply.error_for_status()?.json()?)),
    }
}

/// Where a paired device downloads the hub's TV build.
pub fn update_apk_url(state: &SyncClientState) -> String {
    format!("{}/v1/update.apk", base_of(state))
}

/// True when the hub this device paired with answers at `host` and `port` instead of where it
/// paired: the same hub id, and a reply sealed with this device's key, which only that hub
/// holds. Blocks on the network.
pub fn moved_to(state: &SyncClientState, host: &str, port: u16) -> bool {
    // One signed in to by its whole address, as behind a reverse proxy, stays there.
    if (host == state.host && port == state.port) || state.server_id.is_empty() || !state.url.is_empty() {
        return false;
    }
    let Ok(info) = server_info(host, port) else {
        return false;
    };
    if info.server_id != state.server_id {
        return false;
    }
    let trial = SyncClientState { host: host.to_string(), port, revision: String::new(), ..state.clone() };
    matches!(fetch(&trial), Ok(Fetched::Updated(_) | Fetched::NoList { .. }))
}

/// Pairs with a hub using an access token from its admin page. The result is saved by the caller.
pub fn pair(host: &str, port: u16, token: &str, device_name: &str) -> Result<SyncClientState> {
    let info = server_info(host, port)?;
    if info.protocol != PROTOCOL_VERSION {
        return Err(Error::Sync("This app and the Sync Hub are different versions. Update them both.".into()));
    }
    if !info.pairing_open {
        return Err(Error::Sync("No access token is open. Generate one on the Sync Hub's admin page.".into()));
    }
    let place = format!("{host}:{port}");
    let (exchange, message) = crypto::client_start(&crypto::normal_token(token));
    let request = PairRequest { device_name: device_name.to_string(), role: PairRole::Client, message: crypto::encode(&message), login: String::new() };
    let paired = exchange_pairing(&base(host, port), &place, request, exchange, "That access token is not right.")?;
    Ok(SyncClientState { host: host.trim().to_string(), port, ..paired })
}

/// Pairs with a hub by its whole address, as behind a reverse proxy (#99), using an access
/// token. The device then always uses that address, as one signed in by it does. `address` is
/// what `hub_address` takes, such as `https://hub.example.com`.
pub fn pair_at(address: &str, token: &str, device_name: &str) -> Result<SyncClientState> {
    let address = hub_address(address)?;
    let url = address.url.as_str();
    let info = info_at(url, url)?;
    if info.protocol != PROTOCOL_VERSION {
        return Err(Error::Sync("This app and the Sync Hub are different versions. Update them both.".into()));
    }
    if !info.pairing_open {
        return Err(Error::Sync("No access token is open. Generate one on the Sync Hub's admin page.".into()));
    }
    let (exchange, message) = crypto::client_start(&crypto::normal_token(token));
    let request = PairRequest { device_name: device_name.to_string(), role: PairRole::Client, message: crypto::encode(&message), login: String::new() };
    let paired = exchange_pairing(url, url, request, exchange, "That access token is not right.")?;
    Ok(SyncClientState { url: address.url.clone(), host: address.host, port: address.port, ..paired })
}

/// Whether a typed address says all that is needed to reach the hub, so no port is asked for
/// (#99): a web address (`https://hub.example.com`), a name on the internet (`hub.example.com`,
/// which is HTTPS behind a reverse proxy, the proxy choosing the port), or anything with its
/// own port (`192.168.1.20:8080`). A network address alone (`192.168.1.20`, `nas.local`) takes
/// the port beside it.
pub fn is_whole_address(text: &str) -> bool {
    let text = text.trim().trim_end_matches('/');
    if text.contains("://") {
        return true;
    }
    let has_port = text.rsplit_once(':').is_some_and(|(_, port)| !port.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()));
    hub_address(text).is_ok_and(|address| has_port || address.url.starts_with("https://"))
}

/// Pairs by a typed address: a whole address (`is_whole_address`) through `pair_at`, else a
/// network address and port through `pair`.
pub fn pair_typed(host: &str, port: u16, token: &str, device_name: &str) -> Result<SyncClientState> {
    if is_whole_address(host) {
        pair_at(host, token, device_name)
    } else {
        pair(host, port, token, device_name)
    }
}

/// Signs in to a hub with a login, instead of an access token: a profile's name and password,
/// which makes this device that profile, or the admin's. `address` is as `hub_address` reads it.
/// The password never leaves this device. Slow, as working out the secret takes a moment.
pub fn sign_in(address: &str, login: &str, password: &str, device_name: &str) -> Result<SyncClientState> {
    let address = hub_address(address)?;
    let (url, place) = (address.url.as_str(), address.url.as_str());
    let info = info_at(url, place)?;
    if info.protocol != PROTOCOL_VERSION {
        return Err(Error::Sync("This app and the Sync Hub are different versions. Update them both.".into()));
    }
    let wrong = "That username or password is not right.";
    if login.trim().is_empty() || password.is_empty() {
        return Err(Error::Sync("Enter your username and password for the Sync Hub.".into()));
    }
    let client = http()?;
    let reply = client
        .post(format!("{url}/v1/sign-in"))
        .json(&SignInRequest { login: login.trim().to_string() })
        .send()
        .map_err(|err| unreachable(place, err))?;
    if reply.status() == StatusCode::NOT_FOUND {
        return Err(Error::Sync("This Sync Hub is too old to sign in to. Update it, or pair with an access token.".into()));
    }
    let setting = reply.error_for_status()?.json::<SignInReply>().map_err(|_| Error::Sync("That address did not answer like a Sync Hub.".into()))?.setting;
    let secret = crypto::sign_in_secret(password, &setting).ok_or_else(|| Error::Sync(wrong.into()))?;
    let (exchange, message) = crypto::client_start(&secret);
    let request = PairRequest { device_name: device_name.to_string(), role: PairRole::Client, message: crypto::encode(&message), login: login.trim().to_string() };
    let paired = exchange_pairing(url, place, request, exchange, wrong)?;
    Ok(SyncClientState { url: address.url.clone(), host: address.host, port: address.port, ..paired })
}

/// The rest of pairing, whether by token or by signing in. `wrong` says what a failed exchange
/// means. The address is the caller's to fill in.
fn exchange_pairing(url: &str, place: &str, request: PairRequest, exchange: crypto::ClientExchange, wrong: &str) -> Result<SyncClientState> {
    let client = http()?;
    let name = request.device_name.clone();
    let reply = client.post(format!("{url}/v1/pair")).json(&request).send().map_err(|err| unreachable(place, err))?;
    match reply.status() {
        StatusCode::FORBIDDEN => return Err(Error::Sync("No access token is open. Generate one on the Sync Hub's admin page.".into())),
        StatusCode::TOO_MANY_REQUESTS => return Err(Error::Sync("Too many wrong tries for that username. Wait 15 minutes, then try again.".into())),
        _ => {}
    }
    let reply: PairReply = reply
        .error_for_status()?
        .json()
        .map_err(|_| Error::Sync("That address did not answer like a Sync Hub.".into()))?;
    let failed = || Error::Sync(wrong.to_string());
    let server_message = crypto::decode(&reply.message).ok_or_else(failed)?;
    let sealed = crypto::decode(&reply.sealed_key).ok_or_else(failed)?;
    let shared = exchange.finish(&server_message).ok_or_else(failed)?;
    let device_key = crypto::open(&shared, CONTEXT_PAIR, &sealed).ok_or_else(failed)?;
    let proof = crypto::encode(&crypto::seal(&device_key, CONTEXT_CONFIRM, CONFIRM_TEXT));
    let confirmed = client
        .post(format!("{url}/v1/pair/confirm"))
        .json(&ConfirmRequest { pair_id: reply.pair_id, proof })
        .send()
        .map_err(|err| unreachable(place, err))?;
    // An older hub answers only `ok`.
    let confirmed: ConfirmReply = confirmed.error_for_status()?.json().unwrap_or(ConfirmReply { ok: true, profile: String::new() });
    Ok(SyncClientState {
        server_id: reply.server_id,
        server_name: reply.server_name,
        device_id: reply.device_id,
        key: crypto::encode(&device_key),
        profile: confirmed.profile,
        name,
        ..SyncClientState::default()
    })
}

/// The hub's list, as it sent it.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub revision: String,
    /// Who the list comes from: the hub itself, named so that a device can tell when it changes.
    pub source_id: String,
    pub source_name: String,
    pub payload: Box<SyncPayload>,
    /// The hub's profiles. None while it has them off.
    pub profiles: Option<Vec<ProfileSummary>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fetched {
    NotModified,
    /// The hub has no list.
    NoList { revision: String, profiles: Option<Vec<ProfileSummary>> },
    Updated(Offer),
}

fn device_key(state: &SyncClientState) -> Result<Vec<u8>> {
    crypto::decode(&state.key).ok_or_else(|| Error::Sync("This device's sync key is damaged. Pair it again.".into()))
}

/// Asks the hub for its settings, if they are newer than what this device has.
pub fn fetch(state: &SyncClientState) -> Result<Fetched> {
    fetch_as(state, None)
}

/// The same, for the profile open on this device, whose playlists the hub sends while it has
/// profiles on.
pub fn fetch_as(state: &SyncClientState, profile: Option<&str>) -> Result<Fetched> {
    let key = device_key(state)?;
    let mut request = http()?
        .get(format!("{}/v1/config", base_of(state)))
        .header("x-openiptv-device", &state.device_id);
    if let Some(profile) = profile {
        request = request.header("x-openiptv-profile", profile);
    }
    if !state.revision.is_empty() {
        request = request.header("if-none-match", &state.revision);
    }
    let reply = request.send().map_err(|err| unreachable(&address_of(state), err))?;
    match reply.status() {
        StatusCode::NOT_MODIFIED => return Ok(Fetched::NotModified),
        StatusCode::UNAUTHORIZED => return Err(Error::SyncRevoked),
        _ => {}
    }
    let sealed = reply.error_for_status()?.bytes()?;
    let plain = crypto::open(&key, &config_context(&state.device_id), &sealed)
        .ok_or_else(|| Error::Sync("The Sync Hub's reply could not be read.".into()))?;
    let answer: HubAnswer<SyncPayload> = serde_json::from_slice(&plain)
        .map_err(|_| Error::Sync("The Sync Hub sent settings this app cannot read. Update the app.".into()))?;
    // Worked out here, since the ETag header is not protected and could pin this device
    // to old settings by making it ask for "anything newer than" the wrong revision.
    let revision = crypto::revision(&key, &plain);
    let Some(mut payload) = answer.payload else {
        return Ok(Fetched::NoList { revision, profiles: answer.profiles });
    };
    // An M3U file uploaded to the hub is downloaded from the hub this device paired with.
    super::hub_files::resolve(&mut payload, &base_of(state));
    if payload.schema > SCHEMA_VERSION {
        return Err(Error::Sync("The Sync Hub holds settings from a newer app. Update this one.".into()));
    }
    Ok(Fetched::Updated(Offer {
        revision,
        source_id: answer.primary_id,
        source_name: answer.primary_name,
        payload: Box::new(payload),
        profiles: answer.profiles,
    }))
}

/// Sends something only this device could have sent, and only once. Returns the answer's body,
/// which for a profile is sealed.
fn send_command<T: serde::Serialize>(state: &SyncClientState, action: CommandAction, payload: Option<T>) -> Result<Vec<u8>> {
    send_command_with(&http()?, state, action, payload)
}

fn send_command_with<T: serde::Serialize>(client: &Client, state: &SyncClientState, action: CommandAction, payload: Option<T>) -> Result<Vec<u8>> {
    let key = device_key(state)?;
    let url = base_of(state);
    let place = address_of(state);
    let reply = client
        .get(format!("{url}/v1/nonce"))
        .header("x-openiptv-device", &state.device_id)
        .send()
        .map_err(|err| unreachable(&place, err))?;
    if reply.status() == StatusCode::UNAUTHORIZED {
        return Err(Error::SyncRevoked);
    }
    let nonce = reply.error_for_status()?.json::<NonceReply>()?.nonce;
    let plain = serde_json::to_vec(&Command { nonce, action, payload }).expect("a command is plain data");
    let reply = client
        .post(format!("{url}/v1/command"))
        .header("x-openiptv-device", &state.device_id)
        .header("content-type", "application/octet-stream")
        .body(crypto::seal(&key, &command_context(&state.device_id), &plain))
        .send()
        .map_err(|err| unreachable(&place, err))?;
    match reply.status() {
        StatusCode::UNAUTHORIZED => return Err(Error::SyncRevoked),
        StatusCode::NOT_FOUND if action == CommandAction::Profile => {
            return Err(Error::Sync("The Sync Hub no longer has this profile.".into()));
        }
        _ => {}
    }
    Ok(reply.error_for_status()?.bytes()?.to_vec())
}

/// Holds or releases a connection. Quick to give up, since a viewer is waiting to watch.
pub(super) fn stream(state: &SyncClientState, request: &super::streams::StreamRequest) -> Result<super::streams::HoldAnswer> {
    let key = device_key(state)?;
    let quick = Client::builder().connect_timeout(STREAM_CONNECT_TIMEOUT).timeout(STREAM_TIMEOUT).build()?;
    let sealed = send_command_with(&quick, state, CommandAction::Stream, Some(request))?;
    let plain = crypto::open(&key, &reply_context(&state.device_id), &sealed)
        .ok_or_else(|| Error::Sync("The Sync Hub's reply could not be read.".into()))?;
    serde_json::from_slice(&plain).map_err(|_| Error::Sync("The Sync Hub's reply could not be read.".into()))
}

/// Tells the hub this device's name, as when the viewer renamed it, or it paired under its
/// model's name before the device's own name was used (#100). Blocks on the network.
pub fn rename(state: &SyncClientState, name: &str) -> Result<()> {
    send_command(state, CommandAction::Rename, Some(serde_json::json!({ "name": name }))).map(|_| ())
}

/// Tells the hub this device is gone.
pub fn leave(state: &SyncClientState) -> Result<()> {
    send_command::<()>(state, CommandAction::Leave, None).map(|_| ())
}

/// Sends a profile's changes, and returns the hub's merged copy of it.
pub fn sync_profile(state: &SyncClientState, sync: &ProfileSync) -> Result<ProfileDoc> {
    let key = device_key(state)?;
    let sealed = send_command(state, CommandAction::Profile, Some(sync))?;
    let plain = crypto::open(&key, &reply_context(&state.device_id), &sealed)
        .ok_or_else(|| Error::Sync("The Sync Hub's reply could not be read.".into()))?;
    serde_json::from_slice(&plain).map_err(|_| Error::Sync("The Sync Hub sent a profile this app cannot read. Update the app.".into()))
}

#[cfg(test)]
mod tests {
    use super::super::server::{HubData, HubDevice, HubServer};
    use super::super::NO_PRIMARY;
    use super::*;

    fn start() -> HubServer {
        let data = HubData { hub_id: "hub-1".into(), name: "Sync Hub".into(), ..HubData::default() };
        HubServer::start(data, 0, |_| {}).unwrap()
    }

    fn add_playlist(hub: &HubServer, name: &str) {
        hub.edit_own_list(|list| {
            let form = crate::playlist::PlaylistForm { name: name.into(), m3u_url: "http://x.invalid/a.m3u?password=hunter2".into(), ..Default::default() };
            list.save_playlist(None, form, false).map(|_| ())
        })
        .unwrap();
    }

    fn hub_with_own_list() -> HubServer {
        let hub = start();
        add_playlist(&hub, "Mine");
        hub
    }

    fn pair_as(hub: &HubServer, name: &str) -> SyncClientState {
        let token = hub.pairing().map_or_else(|| hub.open_pairing(), |(token, _)| token);
        pair("127.0.0.1", hub.port(), &token, name).unwrap()
    }

    /// A device pairs under its name and may tell the hub a new one (#100), as one paired
    /// under its model's name does once it uses the device's own.
    #[test]
    fn a_device_keeps_its_name_and_can_change_it() {
        let hub = start();
        let device = pair_as(&hub, "SHIELD Android TV");
        assert_eq!(device.name, "SHIELD Android TV");
        let mut state = crate::settings::Persisted::default();
        crate::sync::paired(&mut state, device.clone());
        assert_eq!(crate::sync::name_to_tell(&state, "SHIELD Android TV"), None);
        let name = crate::sync::name_to_tell(&state, " Living Room ").unwrap();
        rename(&device, &name).unwrap();
        crate::sync::told_name(&mut state, &name);
        assert_eq!(crate::sync::name_to_tell(&state, "Living Room"), None);
        assert_eq!(hub.data().clients[0].name, "Living Room");
        assert!(rename(&device, " ").is_err(), "a blank name is refused");
        assert_eq!(hub.data().clients[0].name, "Living Room");
    }

    #[test]
    fn a_hub_offers_its_tv_build_to_paired_devices_only() {
        let hub = hub_with_own_list();
        let device = pair_as(&hub, "TV");
        assert_eq!(update_offered(&device).unwrap(), None, "nothing on offer yet");
        let dir = std::env::temp_dir().join(format!("openiptv-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let apk = dir.join("OpenIPTV-9.0.0-android.apk");
        std::fs::write(&apk, b"apk bytes").unwrap();
        let offered = crate::update::AppUpdate { version: "9.0.0".into(), notes: "## New".into(), size: 9, page: String::new() };
        hub.offer_update(Some((offered.clone(), apk)));
        assert_eq!(update_offered(&device).unwrap(), Some(offered));
        let body = reqwest::blocking::Client::new().get(update_apk_url(&device)).header("x-openiptv-device", &device.device_id).send().unwrap();
        assert_eq!(body.bytes().unwrap().as_ref(), b"apk bytes");
        // Not to anyone else.
        let stranger = reqwest::blocking::get(update_apk_url(&device)).unwrap();
        assert_eq!(stranger.status(), StatusCode::UNAUTHORIZED);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hub_found_at_a_new_address_is_taken_only_when_it_is_the_same_hub() {
        let hub = hub_with_own_list();
        let paired = pair_as(&hub, "TV");
        // As if it had paired at an address the hub has since left.
        let old = SyncClientState { host: "192.0.2.1".into(), ..paired.clone() };
        assert!(moved_to(&old, "127.0.0.1", hub.port()));
        assert!(!moved_to(&paired, "127.0.0.1", hub.port()), "the same address is not a move");

        // Another hub on the network is not this one.
        let other = hub_with_own_list();
        assert!(!moved_to(&old, "127.0.0.1", other.port()));
        // Nor is one that only claims its id, which cannot seal a reply for this device.
        let impostor = SyncClientState { key: SyncClientState::default().key, ..old.clone() };
        assert!(!moved_to(&impostor, "127.0.0.1", hub.port()));

        let mut device = crate::settings::Persisted::default();
        crate::sync::paired(&mut device, SyncClientState { revision: "seen".into(), ..old });
        assert!(crate::sync::hub_moved(&mut device, "127.0.0.1", hub.port()));
        let client = device.sync.client.as_ref().unwrap();
        assert_eq!((client.host.as_str(), client.port, client.revision.as_str()), ("127.0.0.1", hub.port(), ""));
    }

    #[test]
    fn a_device_gets_the_hubs_list_from_the_hub_itself() {
        let hub = hub_with_own_list();
        let client = pair_as(&hub, "TV");
        assert_eq!(client.server_name, "Sync Hub");
        let Fetched::Updated(offer) = fetch(&client).unwrap() else {
            panic!("the list should arrive");
        };
        assert_eq!(offer.source_id, "hub-1");
        assert_eq!(offer.source_name, "Sync Hub");
        assert_eq!(offer.payload.playlists[0].name, "Mine");
        assert_eq!(hub.data().clients[0].name, "TV");

        // Nothing changed, so nothing is sent again.
        let again = SyncClientState { revision: offer.revision.clone(), ..client.clone() };
        assert_eq!(fetch(&again).unwrap(), Fetched::NotModified);
        add_playlist(&hub, "Second");
        assert!(matches!(fetch(&again).unwrap(), Fetched::Updated(_)), "an edit on the page reaches it");
    }

    #[test]
    fn a_profile_roams_between_devices_through_the_hub() {
        use super::super::profiles::Stamped;
        use super::super::server::HubProfile;
        let hub = hub_with_own_list();
        hub.edit_profiles(|profiles| {
            profiles.enabled = true;
            profiles.list.push(HubProfile { id: "a".into(), name: "Ann".into(), ..HubProfile::default() });
            Ok(())
        })
        .unwrap();
        let tv = pair_as(&hub, "TV");
        let Fetched::Updated(offer) = fetch(&tv).unwrap() else {
            panic!("the list should arrive");
        };
        assert_eq!(offer.profiles.unwrap()[0].name, "Ann");

        let mut doc = ProfileDoc::default();
        doc.playlists.entry("p".into()).or_default().favorites = Stamped { at: 5, value: vec!["x".into()] };
        let merged = sync_profile(&tv, &ProfileSync { profile: "a".into(), doc }).unwrap();
        assert_eq!(merged.playlists["p"].favorites.value, vec!["x"]);
        let pc = pair_as(&hub, "PC");
        let there = sync_profile(&pc, &ProfileSync { profile: "a".into(), doc: ProfileDoc::default() }).unwrap();
        assert_eq!(there, merged, "another device gets it");
        assert_eq!(hub.profiles().list[0].doc, merged, "and the hub keeps it");

        hub.edit_profiles(|profiles| {
            profiles.enabled = false;
            Ok(())
        })
        .unwrap();
        assert!(sync_profile(&pc, &ProfileSync { profile: "a".into(), doc: ProfileDoc::default() }).is_err());
        let Fetched::Updated(offer) = fetch(&tv).unwrap() else {
            panic!("turning profiles off is news");
        };
        assert!(offer.profiles.is_none());
        assert_eq!(hub.profiles().list.len(), 1, "turned off, not deleted");
    }

    #[test]
    fn removing_the_list_leaves_clients_paired_with_nothing_to_follow() {
        let hub = hub_with_own_list();
        let client = pair_as(&hub, "TV");
        hub.remove_list();
        assert!(hub.own_list().is_none());
        assert_eq!(hub.data().clients.len(), 1, "clients stay paired");
        assert!(matches!(fetch(&client).unwrap(), Fetched::NoList { .. }));
    }

    #[test]
    fn an_older_desktop_asking_to_be_primary_is_refused() {
        let hub = start();
        let token = hub.open_pairing();
        let (_, message) = crypto::client_start(&token);
        let reply = reqwest::blocking::Client::new()
            .post(format!("http://127.0.0.1:{}/v1/pair", hub.port()))
            .json(&PairRequest { device_name: "Old PC".into(), role: PairRole::Primary, message: crypto::encode(&message), login: String::new() })
            .send()
            .unwrap();
        assert_eq!(reply.status(), StatusCode::CONFLICT);
        assert!(reply.text().unwrap().contains(NO_PRIMARY));
        assert!(hub.data().clients.is_empty());
        assert_eq!(hub.pairing().unwrap().0, token, "refusing it costs the token nothing");
    }

    /// A command sealed by this device, with a fresh nonce.
    fn command(hub: &HubServer, device: &SyncClientState, action: CommandAction) -> StatusCode {
        let http = reqwest::blocking::Client::new();
        let url = format!("http://127.0.0.1:{}", hub.port());
        let nonce = http.get(format!("{url}/v1/nonce")).header("x-openiptv-device", &device.device_id).send().unwrap().json::<NonceReply>().unwrap().nonce;
        let key = crypto::decode(&device.key).unwrap();
        let plain = serde_json::to_vec(&Command::<SyncPayload> { nonce, action, payload: Some(SyncPayload::from_state(&crate::settings::tests::with_playlists())) }).unwrap();
        http.post(format!("{url}/v1/command"))
            .header("x-openiptv-device", &device.device_id)
            .body(crypto::seal(&key, &command_context(&device.device_id), &plain))
            .send()
            .unwrap()
            .status()
    }

    #[test]
    fn no_device_can_change_the_list() {
        let hub = hub_with_own_list();
        let client = pair_as(&hub, "TV");
        let before = hub.own_list();
        assert_eq!(command(&hub, &client, CommandAction::Push), StatusCode::FORBIDDEN);
        assert_eq!(hub.own_list(), before);
    }

    #[test]
    fn a_hub_that_had_a_primary_starts_again_with_an_empty_list() {
        let primary = HubDevice { id: "p".into(), name: "PC".into(), key: crypto::encode(&crypto::new_key()), paired_at: 1, last_seen: 1, profile: String::new(), host: false };
        let tv = HubDevice { id: "t".into(), name: "TV".into(), ..primary.clone() };
        let old = serde_json::json!({
            "hub_id": "hub-1", "name": "Sync Hub",
            "primary": primary, "clients": [tv],
            "config": { "payload": { "schema": 1 }, "pushed_at": 3 },
        });
        let data: HubData = serde_json::from_value(old).unwrap();
        let saved = std::sync::Arc::new(std::sync::Mutex::new(None));
        let copy = std::sync::Arc::clone(&saved);
        let hub = HubServer::start(data, 0, move |data| *copy.lock().unwrap() = Some(data.clone())).unwrap();
        let after = hub.data();
        assert!(after.primary.is_none() && after.config.is_none());
        assert_eq!(after.clients.len(), 1, "clients stay paired");
        let written = serde_json::to_string(saved.lock().unwrap().as_ref().expect("saved straight away")).unwrap();
        assert!(!written.contains("\"primary\""), "{written}");

        // The old Primary's key opens nothing now.
        let old_link = SyncClientState { host: "127.0.0.1".into(), port: hub.port(), device_id: "p".into(), key: primary.key, ..SyncClientState::default() };
        assert!(matches!(fetch(&old_link), Err(Error::SyncRevoked)));
    }

    #[test]
    fn a_captured_command_cannot_be_sent_again() {
        let hub = start();
        let client = pair_as(&hub, "TV");
        let http = reqwest::blocking::Client::new();
        let url = format!("http://127.0.0.1:{}", hub.port());
        let key = crypto::decode(&client.key).unwrap();
        let nonce = |http: &reqwest::blocking::Client| {
            http.get(format!("{url}/v1/nonce"))
                .header("x-openiptv-device", &client.device_id)
                .send()
                .unwrap()
                .json::<NonceReply>()
                .unwrap()
                .nonce
        };
        let seal = |nonce: String| {
            let plain = serde_json::to_vec(&Command::<SyncPayload> { nonce, action: CommandAction::Leave, payload: None }).unwrap();
            crypto::seal(&key, &command_context(&client.device_id), &plain)
        };
        let post = |body: Vec<u8>| http.post(format!("{url}/v1/command")).header("x-openiptv-device", &client.device_id).body(body).send().unwrap().status();

        // Sealed with the right key for an old nonce, while a newer one is waiting.
        let stale = seal("not-the-nonce".into());
        nonce(&http);
        assert_eq!(post(stale), StatusCode::CONFLICT);
        assert_eq!(hub.data().clients.len(), 1);
        // Garbage from a stranger who knows the device's id.
        assert_eq!(post(b"not sealed with the key".to_vec()), StatusCode::UNAUTHORIZED);
        let captured = seal(nonce(&http));
        assert_eq!(post(captured.clone()), StatusCode::OK);
        assert!(hub.data().clients.is_empty());
        assert_eq!(post(captured), StatusCode::UNAUTHORIZED, "the same bytes again");
    }

    #[test]
    fn a_wrong_token_is_refused_and_adds_no_device() {
        let hub = start();
        let token = hub.open_pairing();
        let wrong = if token == "00000000" { "11111111" } else { "00000000" };
        let err = pair("127.0.0.1", hub.port(), wrong, "TV").unwrap_err();
        assert_eq!(err.to_string(), "That access token is not right.");
        assert!(hub.data().clients.is_empty());
    }

    #[test]
    fn a_token_pairs_by_a_whole_address_and_keeps_it() {
        let hub = start();
        let token = hub.open_pairing();
        let address = format!("http://127.0.0.1:{}", hub.port());
        let tv = pair_typed(&address, hub.port(), &token, "TV").unwrap();
        assert_eq!(tv.url, address, "the device keeps using the address it paired by");
        assert_eq!(hub.data().clients.len(), 1);
        assert!(matches!(fetch(&tv), Ok(Fetched::Updated(_) | Fetched::NoList { .. })));
    }

    #[test]
    fn a_token_can_be_typed_with_its_space() {
        let hub = start();
        let token = hub.open_pairing();
        let spaced = format!("{} {}", &token[..4], &token[4..]);
        assert!(pair("127.0.0.1", hub.port(), &spaced, "TV").is_ok());
    }

    #[test]
    fn pairing_needs_a_token_open() {
        let hub = start();
        let err = pair("127.0.0.1", hub.port(), "12345678", "TV").unwrap_err();
        assert!(err.to_string().contains("No access token"));
        let token = hub.open_pairing();
        hub.close_pairing();
        assert!(pair("127.0.0.1", hub.port(), &token, "TV").is_err());
    }

    fn wrong_try(hub: &HubServer) {
        let token = hub.pairing().unwrap().0;
        let wrong = if token == "00000000" { "11111111" } else { "00000000" };
        assert!(pair("127.0.0.1", hub.port(), wrong, "TV").is_err());
    }

    #[test]
    fn a_token_pairs_one_device_only() {
        let hub = start();
        let token = hub.open_pairing();
        pair("127.0.0.1", hub.port(), &token, "TV").unwrap();
        assert_ne!(hub.pairing().unwrap().0, token);
        assert!(pair("127.0.0.1", hub.port(), &token, "Other TV").is_err());
        assert_eq!(hub.data().clients.len(), 1);
    }

    #[test]
    fn wrong_tries_change_the_token_and_then_close_pairing() {
        let hub = start();
        let token = hub.open_pairing();
        for _ in 0..4 {
            wrong_try(&hub);
        }
        assert_eq!(hub.pairing().unwrap().0, token);
        wrong_try(&hub);
        assert_ne!(hub.pairing().unwrap().0, token);
        for _ in 0..10 {
            wrong_try(&hub);
        }
        assert!(hub.pairing().is_none(), "no more guesses");
        assert!(!server_info("127.0.0.1", hub.port()).unwrap().pairing_open);
    }

    #[test]
    fn devices_share_an_accounts_connections_through_the_hub() {
        use super::super::streams::{Begin, StreamAsk, StreamSlot};
        let hub = start();
        let tv = pair_as(&hub, "Living room TV");
        let pc = pair_as(&hub, "Office PC");
        let ask = |title: &str| StreamAsk { account: "acct".into(), max: 1, title: title.into(), profile: String::new(), take: true };
        let (tv_slot, pc_slot) = (StreamSlot::new(), StreamSlot::new());
        assert_eq!(tv_slot.begin(Some(&tv), ask("News")), Begin::Play);
        assert!(tv_slot.holding());
        // Changing channel on the same account keeps the hold.
        assert_eq!(tv_slot.begin(Some(&tv), ask("Sport")), Begin::Play);
        let Begin::Full { max, holders } = pc_slot.begin(Some(&pc), ask("Film")) else { panic!("should be full") };
        assert_eq!((max, holders.len(), holders[0].device.as_str(), holders[0].title.as_str()), (1, 1, "Living room TV", "News"));
        // The new title reaches the hub at the next word, within HOLD_EVERY.
        assert_eq!(hub.playing(), [(tv.device_id.clone(), "News".to_string())]);
        // Once the TV stops, the PC may play.
        tv_slot.end();
        let released = std::time::Instant::now();
        while !hub.playing().is_empty() && released.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(hub.playing().is_empty(), "released");
        // It stays with the TV for two minutes after it stops (#64), and the TV has it back.
        let Begin::Full { holders, .. } = pc_slot.begin(Some(&pc), ask("Film")) else { panic!("kept for the TV") };
        assert!(holders[0].idle);
        assert_eq!(tv_slot.begin(Some(&tv), ask("News")), Begin::Play);
        // No hub, or no limit: play without asking.
        assert_eq!(StreamSlot::new().begin(None, ask("x")), Begin::Play);
    }

    #[test]
    fn a_hub_that_is_away_does_not_stop_playing() {
        use super::super::streams::{Begin, StreamAsk, StreamSlot};
        let hub = start();
        let mut tv = pair_as(&hub, "TV");
        tv.port = 1;
        let slot = StreamSlot::new();
        let started = std::time::Instant::now();
        assert_eq!(slot.begin(Some(&tv), StreamAsk { account: "a".into(), max: 1, title: "t".into(), profile: String::new(), take: true }), Begin::Play);
        assert!(started.elapsed() < Duration::from_secs(4));
        assert!(!slot.holding());
    }

    #[test]
    fn a_removed_client_is_told_to_pair_again() {
        let hub = start();
        let client = pair_as(&hub, "TV");
        hub.remove_client(&client.device_id);
        assert!(matches!(fetch(&client), Err(Error::SyncRevoked)));
    }

    #[test]
    fn a_client_leaving_is_taken_off_the_list_and_nothing_else_happens() {
        let hub = hub_with_own_list();
        let client = pair_as(&hub, "TV");
        let other = pair_as(&hub, "Other TV");
        leave(&client).unwrap();
        assert_eq!(hub.data().clients.len(), 1);
        assert!(hub.own_list().is_some(), "the list stays");
        assert!(matches!(fetch(&client), Err(Error::SyncRevoked)));
        assert!(fetch(&other).is_ok());
    }

    #[test]
    fn the_settings_are_unreadable_without_the_device_key() {
        let hub = hub_with_own_list();
        let client = pair_as(&hub, "TV");
        let body = reqwest::blocking::Client::new()
            .get(format!("http://127.0.0.1:{}/v1/config", hub.port()))
            .header("x-openiptv-device", &client.device_id)
            .send()
            .unwrap()
            .bytes()
            .unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(serde_json::to_string(&hub.own_list()).unwrap().contains("hunter2"), "should be in what is sent");
        for secret in ["hunter2", "x.invalid"] {
            assert!(!text.contains(secret), "{secret} crossed the network readable");
        }
        // A stranger gets nothing at all.
        let stranger = reqwest::blocking::Client::new()
            .get(format!("http://127.0.0.1:{}/v1/config", hub.port()))
            .header("x-openiptv-device", "not-a-device")
            .send()
            .unwrap();
        assert_eq!(stranger.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn a_wrong_key_cannot_read_the_settings() {
        let hub = hub_with_own_list();
        let mut client = pair_as(&hub, "TV");
        client.key = crypto::encode(&crypto::new_key());
        assert!(fetch(&client).is_err());
    }

    #[test]
    fn what_changes_is_reported_before_the_device_hears_of_it() {
        let saved = std::sync::Arc::new(std::sync::Mutex::new(HubData::default()));
        let copy = std::sync::Arc::clone(&saved);
        let hub = HubServer::start(HubData::default(), 0, move |data| *copy.lock().unwrap() = data.clone()).unwrap();
        let client = pair_as(&hub, "TV");
        assert_eq!(saved.lock().unwrap().clients[0].name, "TV");
        add_playlist(&hub, "Mine");
        assert!(saved.lock().unwrap().config.is_some());
        leave(&client).unwrap();
        assert!(saved.lock().unwrap().clients.is_empty());
    }

    #[test]
    fn a_device_downloads_an_uploaded_file_from_its_hub_and_strangers_get_nothing_else() {
        use super::super::hub_files;
        let dir = std::env::temp_dir().join(format!("openiptv-hub-files-{}", hub_files::new_token()));
        std::fs::create_dir_all(&dir).unwrap();
        let token = hub_files::new_token();
        std::fs::write(dir.join(format!("{token}.m3u")), "#EXTM3U
#EXTINF:-1,A
http://a.invalid/1.ts
").unwrap();
        std::fs::write(dir.join("../secret.m3u"), "secret").ok();
        let hub = start();
        hub.serve_files(dir.clone());
        hub.edit_own_list(|list| {
            let form = crate::playlist::PlaylistForm { name: "Uploaded".into(), m3u_url: hub_files::url(&token, "mine.m3u"), ..Default::default() };
            list.save_playlist(None, form, false).map(|_| ())
        })
        .unwrap();
        let client = pair_as(&hub, "TV");
        let Fetched::Updated(offer) = fetch(&client).unwrap() else {
            panic!("the list should arrive");
        };
        let crate::playlist::PlaylistKind::M3uUrl(address) = &offer.payload.playlists[0].kind else {
            panic!("an M3U address");
        };
        assert_eq!(address, &format!("http://127.0.0.1:{}/v1/files/{token}.m3u", hub.port()));
        let body = reqwest::blocking::get(address).unwrap().text().unwrap();
        assert!(body.contains("#EXTINF"));
        // As a device's playlist loader asks for it.
        let loaded = crate::playlist::load_m3u(address, "test").unwrap();
        assert_eq!(loaded.items.len(), 1);
        let base = format!("http://127.0.0.1:{}/v1/files", hub.port());
        for path in ["secret.m3u", "..%2Fsecret.m3u", &format!("{}.m3u", hub_files::new_token())] {
            assert_eq!(reqwest::blocking::get(format!("{base}/{path}")).unwrap().status(), StatusCode::NOT_FOUND, "{path}");
        }
        let _ = std::fs::remove_file(dir.join("../secret.m3u"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn with_profiles_on_a_playlist_follows_the_profile_not_the_device() {
        use super::super::server::HubProfile;
        let hub = hub_with_own_list();
        add_playlist(&hub, "Kids");
        let kids = hub.own_list().unwrap().playlists.iter().find(|playlist| playlist.name == "Kids").unwrap().id.clone();
        let tv = pair_as(&hub, "Lounge TV");
        hub.edit_profiles(|profiles| {
            profiles.enabled = true;
            profiles.list = vec![
                HubProfile { id: "ann".into(), name: "Ann".into(), ..HubProfile::default() },
                HubProfile { id: "bob".into(), name: "Bob".into(), ..HubProfile::default() },
            ];
            Ok(())
        })
        .unwrap();
        // A device's own left-out setting no longer applies while profiles are on.
        hub.set_left_out(&kids, vec![tv.device_id.clone()]);
        hub.set_profile_left_out(&kids, vec!["ann".into()]);
        let names = |profile: Option<&str>| match fetch_as(&tv, profile).unwrap() {
            Fetched::Updated(offer) => offer.payload.playlists.iter().map(|playlist| playlist.name.clone()).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(names(Some("bob")), ["Mine", "Kids"], "Bob has it on the same TV");
        assert_eq!(names(Some("ann")), ["Mine"], "Ann does not");
        assert_eq!(names(None), ["Mine"], "no profile open: only what every profile has");
        assert_eq!(names(Some("someone")), ["Mine"], "nor for a profile the hub does not know");

        // Profiles off, the device's own setting is back. A removed profile is forgotten.
        hub.edit_profiles(|profiles| {
            profiles.enabled = false;
            Ok(())
        })
        .unwrap();
        assert_eq!(names(Some("bob")), ["Mine"]);
        hub.edit_profiles(|profiles| {
            profiles.enabled = true;
            profiles.list.retain(|profile| profile.id != "ann");
            Ok(())
        })
        .unwrap();
        assert!(hub.data().profile_left_out.is_empty());
        assert_eq!(names(None), ["Mine", "Kids"]);
    }

    #[test]
    fn a_device_left_out_of_a_playlist_loses_it_and_others_keep_it() {
        let hub = hub_with_own_list();
        add_playlist(&hub, "Kids");
        let kids = hub.own_list().unwrap().playlists.iter().find(|playlist| playlist.name == "Kids").unwrap().id.clone();
        let lounge = pair_as(&hub, "Lounge TV");
        let bedroom = pair_as(&hub, "Bedroom TV");
        let names = |client: &SyncClientState| match fetch(client).unwrap() {
            Fetched::Updated(offer) => offer.payload.playlists.iter().map(|playlist| playlist.name.clone()).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(names(&bedroom), ["Mine", "Kids"], "every device by default");

        // The bedroom TV already has it, and loses it at its next check.
        let mut device = crate::settings::Persisted::default();
        crate::sync::paired(&mut device, bedroom.clone());
        let Fetched::Updated(first) = fetch(&bedroom).unwrap() else { panic!() };
        crate::sync::apply_fetched(&mut device, &first);
        assert!(device.playlists.iter().any(|playlist| playlist.id == kids));

        hub.set_left_out(&kids, vec![bedroom.device_id.clone()]);
        let again = SyncClientState { revision: first.revision.clone(), ..bedroom.clone() };
        let Fetched::Updated(next) = fetch(&again).unwrap() else { panic!("a change for this device") };
        assert!(!next.payload.prefs.contains_key(&kids));
        crate::sync::apply_fetched(&mut device, &next);
        assert!(!device.playlists.iter().any(|playlist| playlist.id == kids), "removed from the player");
        assert_eq!(names(&lounge), ["Mine", "Kids"], "the other device keeps it");

        // A device paired later gets it, and removing a device or the playlist forgets the setting.
        let later = pair_as(&hub, "Office PC");
        assert_eq!(names(&later), ["Mine", "Kids"]);
        hub.remove_client(&bedroom.device_id);
        assert!(hub.data().left_out.is_empty());
        hub.set_left_out(&kids, vec![lounge.device_id.clone()]);
        hub.edit_own_list(|list| {
            list.remove_playlist(&kids);
            Ok(())
        })
        .unwrap();
        assert!(hub.data().left_out.is_empty());
    }

    fn saved_hash(password: &str) -> String {
        use argon2::password_hash::{PasswordHasher, SaltString};
        let salt = SaltString::encode_b64(uuid::Uuid::new_v4().as_bytes()).unwrap();
        argon2::Argon2::default().hash_password(password.as_bytes(), &salt).unwrap().to_string()
    }

    /// A hub with profiles Ann (who may not have "Kids", and has a PIN) and Bob.
    fn hub_with_profiles() -> HubServer {
        use super::super::server::HubProfile;
        let hub = hub_with_own_list();
        add_playlist(&hub, "Kids");
        let kids = hub.own_list().unwrap().playlists.iter().find(|playlist| playlist.name == "Kids").unwrap().id.clone();
        hub.edit_profiles(|profiles| {
            profiles.enabled = true;
            profiles.list = vec![
                HubProfile { id: "ann".into(), name: "Ann".into(), password_hash: saved_hash("ann password"), pin_hash: "pin".into(), ..HubProfile::default() },
                HubProfile { id: "bob".into(), name: "Bob".into(), password_hash: saved_hash("bob password"), ..HubProfile::default() },
            ];
            Ok(())
        })
        .unwrap();
        hub.set_profile_left_out(&kids, vec!["ann".into()]);
        hub
    }

    #[test]
    fn a_phone_signs_in_as_a_profile_and_is_that_profile_only() {
        let hub = hub_with_profiles();
        hub.close_pairing();
        let address = format!("127.0.0.1:{}", hub.port());
        // No access token is needed, and the name's case does not matter.
        let phone = sign_in(&address, " ann ", "ann password", "Pixel").unwrap();
        assert_eq!(phone.profile, "ann");
        assert_eq!(phone.url, format!("http://127.0.0.1:{}", hub.port()));
        assert_eq!(hub.data().clients.last().unwrap().profile, "ann");
        let Fetched::Updated(offer) = fetch(&phone).unwrap() else { panic!() };
        let names: Vec<_> = offer.payload.playlists.iter().map(|playlist| playlist.name.as_str()).collect();
        assert_eq!(names, ["Mine"], "Ann's playlists, without asking for them");
        let profiles = offer.profiles.unwrap();
        assert_eq!(profiles.len(), 1, "no other profile is offered");
        assert_eq!((profiles[0].id.as_str(), profiles[0].pin_hash.as_str()), ("ann", ""), "nor is her PIN asked");
        // Asking as another profile changes nothing.
        let Fetched::Updated(offer) = fetch_as(&phone, Some("bob")).unwrap() else { panic!() };
        assert_eq!(offer.payload.playlists.len(), 1);
        let bob = super::super::profiles::ProfileSync { profile: "bob".into(), doc: Default::default() };
        assert!(sync_profile(&phone, &bob).is_err(), "nor may it change Bob");
        let ann = super::super::profiles::ProfileSync { profile: "ann".into(), doc: Default::default() };
        assert!(sync_profile(&phone, &ann).is_ok());

        // Removing Ann signs the phone out.
        hub.edit_profiles(|profiles| {
            profiles.list.retain(|profile| profile.id != "ann");
            Ok(())
        })
        .unwrap();
        assert!(matches!(fetch(&phone), Err(Error::SyncRevoked)));
    }

    #[test]
    fn a_wrong_password_and_an_unknown_name_fail_alike_and_tries_run_out() {
        let hub = hub_with_profiles();
        let address = format!("127.0.0.1:{}", hub.port());
        let wrong = sign_in(&address, "Bob", "not it", "Pixel").unwrap_err().to_string();
        let nobody = sign_in(&address, "Nobody", "not it", "Pixel").unwrap_err().to_string();
        assert_eq!(wrong, nobody);
        assert!(wrong.contains("not right"), "{wrong}");
        assert_eq!(hub.data().clients.len(), 0);
        for _ in 0..9 {
            assert!(sign_in(&address, "bob", "not it", "Pixel").is_err());
        }
        let waiting = sign_in(&address, "Bob", "bob password", "Pixel").unwrap_err().to_string();
        assert!(waiting.contains("Wait 15 minutes"), "{waiting}");
        // Another name is not held up.
        assert!(sign_in(&address, "Ann", "ann password", "Pixel").is_ok());
    }

    #[test]
    fn the_admins_login_signs_in_a_plain_device() {
        let hub = hub_with_own_list();
        let address = format!("127.0.0.1:{}", hub.port());
        assert!(sign_in(&address, "admin", "admin password", "Pixel").is_err(), "not until the hub knows it");
        hub.set_admin_sign_in(Some(("Admin".into(), saved_hash("admin password"))));
        let phone = sign_in(&address, "admin", "admin password", "Pixel").unwrap();
        assert_eq!(phone.profile, "");
        assert!(matches!(fetch(&phone).unwrap(), Fetched::Updated(_)));
    }

    /// Another port that hands everything to the hub's `answer`, as the hub's admin port does.
    fn serve_through(hub: std::sync::Arc<HubServer>) -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut data = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, body) = loop {
                    let read = stream.read(&mut chunk).unwrap();
                    data.extend_from_slice(&chunk[..read]);
                    if let Some(at) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&data[..at]).to_string();
                        let length: usize = head
                            .lines()
                            .find_map(|line| line.to_lowercase().strip_prefix("content-length:").map(|value| value.trim().parse().unwrap()))
                            .unwrap_or(0);
                        while data.len() < at + 4 + length {
                            let read = stream.read(&mut chunk).unwrap();
                            data.extend_from_slice(&chunk[..read]);
                        }
                        break (head, data[at + 4..at + 4 + length].to_vec());
                    }
                };
                let mut lines = head.lines();
                let mut first = lines.next().unwrap().split_whitespace();
                let (method, path) = (first.next().unwrap().to_string(), first.next().unwrap().to_string());
                let headers = lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim().to_lowercase(), value.trim().to_string())).collect();
                let reply = hub.answer(&method, &path, headers, body);
                let etag = reply.etag.map_or(String::new(), |etag| format!("ETag: {etag}\r\n"));
                let head = format!("HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{etag}Connection: close\r\n\r\n", reply.status, reply.content_type, reply.body.len());
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&reply.body).unwrap();
            }
        });
        port
    }

    #[test]
    fn a_hub_is_reached_through_another_port_as_through_a_reverse_proxy() {
        let hub = std::sync::Arc::new(hub_with_profiles());
        let port = serve_through(std::sync::Arc::clone(&hub));
        let phone = sign_in(&format!("http://127.0.0.1:{port}"), "Bob", "bob password", "Pixel").unwrap();
        assert_eq!(phone.url, format!("http://127.0.0.1:{port}"));
        let Fetched::Updated(offer) = fetch(&phone).unwrap() else { panic!() };
        assert_eq!(offer.payload.playlists.len(), 2, "Bob has Kids too");
        let bob = super::super::profiles::ProfileSync { profile: "bob".into(), doc: Default::default() };
        assert!(sync_profile(&phone, &bob).is_ok(), "commands go the same way");
        // The hub announcing itself elsewhere does not move it.
        assert!(!moved_to(&phone, "127.0.0.1", hub.port()));
    }

    #[test]
    fn addresses_are_read_as_people_type_them() {
        let read = |text: &str| hub_address(text).map(|address| (address.url, address.host, address.port)).unwrap();
        let owned = |url: &str, host: &str, port: u16| (url.to_string(), host.to_string(), port);
        assert_eq!(read("hub.example.com"), owned("https://hub.example.com", "hub.example.com", 443));
        assert_eq!(read(" https://hub.example.com/ "), owned("https://hub.example.com", "hub.example.com", 443));
        assert_eq!(read("https://example.com/iptv/"), owned("https://example.com/iptv", "example.com", 443));
        assert_eq!(read("http://hub.example.com"), owned("http://hub.example.com", "hub.example.com", 80));
        assert_eq!(read("192.168.1.20"), owned("http://192.168.1.20:47810", "192.168.1.20", 47810));
        assert_eq!(read("192.168.1.20:8080"), owned("http://192.168.1.20:8080", "192.168.1.20", 8080));
        assert_eq!(read("nas.local"), owned("http://nas.local:47810", "nas.local", 47810));
        assert_eq!(read("Nas.Local"), owned("http://nas.local:47810", "nas.local", 47810), "as a phone's keyboard may type it");
        assert_eq!(read("hub.example.com:8443"), owned("http://hub.example.com:8443", "hub.example.com", 8443));
        assert!(hub_address("").is_err());
        assert!(hub_address("ftp://hub.example.com").is_err());
        assert!(hub_address("my hub").is_err());
        // A name behind a reverse proxy needs no port (#99); a network address alone does.
        for whole in ["hub.example.com", "https://hub.example.com/", "http://hub.example.com", "192.168.1.20:8080", "Hub.Example.com"] {
            assert!(is_whole_address(whole), "{whole}");
        }
        for partial in ["192.168.1.20", "nas.local", "mybox", "", "my hub"] {
            assert!(!is_whole_address(partial), "{partial}");
        }
    }

    #[test]
    fn an_edit_that_fails_saves_nothing() {
        let hub = start();
        assert!(hub.edit_own_list(|_| Err::<(), _>("no".to_string())).is_err());
        assert!(hub.data().config.is_none(), "so the hub still has no list of its own");
    }

    #[test]
    fn an_unreachable_hub_fails_quickly_and_plainly() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let started = std::time::Instant::now();
        let err = server_info("127.0.0.1", port).unwrap_err();
        assert!(err.to_string().contains("Could not reach"));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn info_says_who_it_is_without_pairing() {
        let hub = hub_with_own_list();
        hub.close_pairing();
        let info = server_info("127.0.0.1", hub.port()).unwrap();
        assert_eq!(info.name, "Sync Hub");
        assert_eq!(info.protocol, PROTOCOL_VERSION);
        assert!(!info.pairing_open);
        assert!(info.has_own_list && !info.has_primary);
    }
}
