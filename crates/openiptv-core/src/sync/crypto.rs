//! The cryptographic steps of sync: turning an access token, or a login's password, into a
//! shared key, and sealing data with a key.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chacha20poly1305::aead::rand_core::RngCore;
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use argon2::password_hash::{PasswordHash, PasswordHasher, SaltString};
use argon2::{Argon2, Params};
use spake2::{Ed25519Group, Identity, Password, Spake2};

const NONCE_BYTES: usize = 12;
pub(crate) const KEY_BYTES: usize = 32;

const CLIENT_ID: &[u8] = b"openiptv-sync-client";
const SERVER_ID: &[u8] = b"openiptv-sync-server";

pub(crate) fn encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    STANDARD.decode(text.trim()).ok()
}

/// A device's own key, or a server's.
pub(crate) fn new_key() -> Vec<u8> {
    ChaCha20Poly1305::generate_key(&mut OsRng).to_vec()
}

/// Eight digits, because a TV remote has to enter it, and pairing limits how many guesses
/// anyone gets.
pub(crate) fn new_token() -> String {
    format!("{:08}", OsRng.next_u32() % 100_000_000)
}

/// A new token, never the one it replaces, so an old token always stops working.
pub(crate) fn next_token(old: &str) -> String {
    loop {
        let token = new_token();
        if token != old {
            return token;
        }
    }
}

/// What the token is, however it was typed. The admin page shows it with a space.
pub(crate) fn normal_token(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

pub(crate) fn seal(key: &[u8], context: &str, plain: &[u8]) -> Vec<u8> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
    let sealed = cipher
        .encrypt(&nonce, Payload { msg: plain, aad: context.as_bytes() })
        .expect("encrypting in memory cannot fail");
    let mut out = nonce.to_vec();
    out.extend_from_slice(&sealed);
    out
}

/// None means the wrong key, or data that was changed on the way.
pub(crate) fn open(key: &[u8], context: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    if key.len() != KEY_BYTES || sealed.len() < NONCE_BYTES {
        return None;
    }
    let (nonce, body) = sealed.split_at(NONCE_BYTES);
    ChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(Nonce::from_slice(nonce), Payload { msg: body, aad: context.as_bytes() })
        .ok()
}

/// A fingerprint of the settings that means nothing without the device's key.
pub(crate) fn revision(key: &[u8], data: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(data);
    mac.finalize().into_bytes().iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) struct ClientExchange(spake2::Spake2<Ed25519Group>);

/// The client's half of the token exchange. The second value goes to the server.
pub(crate) fn client_start(token: &str) -> (ClientExchange, Vec<u8>) {
    let (state, message) = Spake2::<Ed25519Group>::start_a(
        &Password::new(token.as_bytes()),
        &Identity::new(CLIENT_ID),
        &Identity::new(SERVER_ID),
    );
    (ClientExchange(state), message)
}

impl ClientExchange {
    /// The shared key. A wrong token still gives a key, just a different one from the server's.
    pub(crate) fn finish(self, server_message: &[u8]) -> Option<Vec<u8>> {
        self.0.finish(server_message).ok()
    }
}

/// The server's half: its message for the client, and the shared key.
pub(crate) fn server_exchange(token: &str, client_message: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let (state, message) = Spake2::<Ed25519Group>::start_b(
        &Password::new(token.as_bytes()),
        &Identity::new(CLIENT_ID),
        &Identity::new(SERVER_ID),
    );
    let key = state.finish(client_message).ok()?;
    Some((message, key))
}

/// Signing in with a login's password, the password never travels: both sides run the token
/// exchange on its Argon2 hash instead. The hub holds that hash, and the device works it out
/// from the password and the hash's settings, which the hub sends first. This is that setting
/// (the hash's text without the hash) and the secret, from a hash as the hub saves it.
pub(crate) fn sign_in_setting(saved_hash: &str) -> Option<(String, String)> {
    let parsed = PasswordHash::new(saved_hash).ok()?;
    let secret = parsed.hash?.to_string();
    let mut bare = parsed;
    bare.hash = None;
    Some((bare.to_string(), secret))
}

/// A setting for a login the hub does not have, the same each time for the same name, so that
/// asking does not tell which names exist.
pub(crate) fn decoy_setting(seed: &[u8], login: &str) -> String {
    let mixed = revision(seed, login.trim().to_lowercase().as_bytes());
    let salt = SaltString::encode_b64(&mixed.as_bytes()[..16]).expect("16 bytes make a salt");
    let params = Params::default();
    format!("$argon2id$v=19$m={},t={},p={}${}", params.m_cost(), params.t_cost(), params.p_cost(), salt.as_str())
}

/// The most memory a hub's setting may ask a device to spend, in KiB, so a hostile address
/// cannot exhaust a phone.
const MAX_SIGN_IN_MEMORY: u32 = 256 * 1024;

/// The device's side: the secret from the password and the hub's setting. None for a setting
/// that is not one.
pub(crate) fn sign_in_secret(password: &str, setting: &str) -> Option<String> {
    let parsed = PasswordHash::new(setting).ok()?;
    let params = Params::try_from(&parsed).ok()?;
    if params.m_cost() > MAX_SIGN_IN_MEMORY {
        return None;
    }
    let salt = SaltString::from_b64(parsed.salt?.as_str()).ok()?;
    let hashed = Argon2::default()
        .hash_password_customized(password.as_bytes(), Some(parsed.algorithm), parsed.version, params, &salt)
        .ok()?;
    Some(hashed.hash?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_and_the_setting_give_the_hubs_secret() {
        let salt = SaltString::encode_b64(b"0123456789abcdef").unwrap();
        let saved = Argon2::default().hash_password(b"correct horse", &salt).unwrap().to_string();
        let (setting, secret) = sign_in_setting(&saved).unwrap();
        assert!(!setting.contains(&secret), "the setting does not give the secret away");
        assert_eq!(sign_in_secret("correct horse", &setting).as_deref(), Some(secret.as_str()));
        assert_ne!(sign_in_secret("wrong horse", &setting).as_deref(), Some(secret.as_str()));
    }

    #[test]
    fn a_decoy_setting_is_the_same_for_a_name_and_works_like_a_real_one() {
        let decoy = decoy_setting(b"hub-1", "Nobody");
        assert_eq!(decoy, decoy_setting(b"hub-1", " nobody "));
        assert_ne!(decoy, decoy_setting(b"hub-1", "Somebody"));
        assert!(sign_in_secret("anything", &decoy).is_some());
    }

    #[test]
    fn a_setting_asking_for_too_much_memory_is_refused() {
        let setting = "$argon2id$v=19$m=4194304,t=2,p=1$MDEyMzQ1Njc4OWFiY2RlZg";
        assert_eq!(sign_in_secret("anything", setting), None);
    }

    #[test]
    fn the_same_token_gives_both_sides_the_same_key() {
        let (client, message) = client_start("48217730");
        let (reply, server_key) = server_exchange("48217730", &message).unwrap();
        assert_eq!(client.finish(&reply).unwrap(), server_key);
    }

    #[test]
    fn a_different_token_gives_a_different_key() {
        let (client, message) = client_start("00000000");
        let (reply, server_key) = server_exchange("48217730", &message).unwrap();
        assert_ne!(client.finish(&reply).unwrap(), server_key);
    }

    #[test]
    fn sealed_data_opens_only_with_its_key_and_context_and_unchanged() {
        let key = new_key();
        let sealed = seal(&key, "config", b"secret");
        assert_eq!(open(&key, "config", &sealed).unwrap(), b"secret");
        assert!(!sealed.windows(6).any(|part| part == b"secret"));
        assert!(open(&new_key(), "config", &sealed).is_none());
        assert!(open(&key, "other", &sealed).is_none());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(open(&key, "config", &changed).is_none());
        assert!(open(&key, "config", b"short").is_none());
    }

    #[test]
    fn a_token_is_eight_digits() {
        for _ in 0..200 {
            let token = new_token();
            assert_eq!(token.len(), 8);
            assert!(token.chars().all(|ch| ch.is_ascii_digit()));
        }
        assert_eq!(normal_token(" 4821 7730\n"), "48217730");
        assert_eq!(normal_token("4821-7730"), "48217730");
    }
}
