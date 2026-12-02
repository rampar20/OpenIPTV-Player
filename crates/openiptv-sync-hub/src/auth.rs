//! The admin login, and each profile's. Whoever gets in as the admin can pair devices, and a
//! paired device receives every playlist's login, so only the sign-in page answers without one.
//! The first login is chosen with a setup token from the hub's log, so the first stranger to find
//! the page cannot take it. A profile's login reaches only that profile's own page.

use std::collections::HashMap;
use std::fs;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use serde_json::{json, Value};
use uuid::Uuid;

use openiptv_core::sync::server::HubProfile;

use crate::http::{respond, respond_with, Request};

const COOKIE: &str = "iptv_sync_hub_session";
const SESSION_LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const MIN_PASSWORD: usize = 8;
/// Wrong tries in a row before each one has to wait.
const FREE_TRIES: u32 = 5;
const WAIT: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct Admin {
    username: String,
    hash: String,
}

/// Who a session belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Admin,
    /// A profile, by id, which may use only its own page.
    Profile(String),
}

#[derive(Default)]
struct Sessions {
    until: HashMap<String, (Instant, Who)>,
    failures: u32,
    locked_until: Option<Instant>,
}

impl Sessions {
    fn wrong_try(&mut self) {
        self.failures += 1;
        if self.failures >= FREE_TRIES {
            self.locked_until = Some(Instant::now() + WAIT);
        }
    }

    fn seconds_to_wait(&self) -> Option<u64> {
        let left = self.locked_until?.checked_duration_since(Instant::now())?;
        Some(left.as_secs() + 1)
    }
}

pub struct Auth {
    path: PathBuf,
    /// The login came from outside (`OPENIPTV_ADMIN_PASSWORD`), so `admin.txt` is not used.
    given: bool,
    /// None until the login is chosen.
    admin: Mutex<Option<Admin>>,
    /// Only while there is no login. It is printed once, and a restart makes another.
    setup_token: Option<String>,
    sessions: Mutex<Sessions>,
}

pub fn hash_password(password: &str) -> Option<String> {
    let salt = SaltString::encode_b64(Uuid::new_v4().as_bytes()).ok()?;
    Argon2::default().hash_password(password.as_bytes(), &salt).ok().map(|hash| hash.to_string())
}

pub fn verify(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
}

fn session_cookie(token: &str, lifetime: u64) -> String {
    // Strict, so that another site's page cannot make this browser use its login here.
    format!("Set-Cookie: {COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={lifetime}\r\n")
}

fn field(request: &Request, name: &str) -> String {
    serde_json::from_slice::<Value>(&request.body)
        .ok()
        .and_then(|body| body.get(name).and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

fn token_in(request: &Request) -> Option<String> {
    request.header("cookie")?.split(';').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name.trim() == COOKIE).then(|| value.trim().to_string())
    })
}

/// Two lines: the username, then the password's hash.
fn read_admin(path: &Path) -> Option<Admin> {
    let text = fs::read_to_string(path).ok()?;
    let (username, hash) = text.trim().split_once('\n')?;
    Some(Admin { username: username.trim().to_string(), hash: hash.trim().to_string() })
}

fn write_admin(path: &Path, admin: &Admin) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    std::io::Write::write_all(&mut options.open(path)?, format!("{}\n{}\n", admin.username, admin.hash).as_bytes())
}

impl Auth {
    /// `given` is a username and password set from outside, which replace the setup page.
    pub fn open(data: &Path, given: Option<(String, String)>) -> Self {
        let path = data.join("admin.txt");
        let given = given.and_then(|(username, password)| Some(Admin { username: username.trim().to_string(), hash: hash_password(&password)? }));
        let from_outside = given.is_some();
        let admin = given.or_else(|| read_admin(&path));
        let setup_token = admin.is_none().then(|| Uuid::new_v4().simple().to_string());
        Self { path, given: from_outside, admin: Mutex::new(admin), setup_token, sessions: Mutex::default() }
    }

    /// After a restore (#102): the login is read again, unless it comes from outside, and
    /// everyone logs in again, since the backup may have other logins.
    pub fn reload(&self) {
        if !self.given {
            if let Some(admin) = read_admin(&self.path) {
                *self.admin.lock().expect("login") = Some(admin);
            }
        }
        self.sessions.lock().expect("sessions").until.clear();
    }

    /// What the log has to show, while there is no login.
    pub fn setup_token(&self) -> Option<&str> {
        self.setup_token.as_deref()
    }

    /// The admin's username and saved password hash, with which a phone may sign in.
    pub fn sign_in_login(&self) -> Option<(String, String)> {
        self.admin.lock().expect("login").as_ref().map(|admin| (admin.username.clone(), admin.hash.clone()))
    }

    pub fn needs_setup(&self) -> bool {
        self.admin.lock().expect("login").is_none()
    }

    pub fn session_of(&self, request: &Request) -> Option<Who> {
        let token = token_in(request)?;
        let mut sessions = self.sessions.lock().expect("sessions");
        let now = Instant::now();
        sessions.until.retain(|_, (until, _)| *until > now);
        sessions.until.get(&token).map(|(_, who)| who.clone())
    }

    /// The login's own token, for what lasts as long as one login, as a PIN entered on Watch.
    pub fn session_key(&self, request: &Request) -> Option<String> {
        self.session_of(request)?;
        token_in(request)
    }

    /// The admin's username, which no profile may take.
    pub fn admin_name(&self) -> Option<String> {
        self.admin.lock().expect("login").as_ref().map(|admin| admin.username.clone())
    }

    /// Ends a profile's sessions, when it is removed or its password changes elsewhere.
    pub fn end_sessions_of(&self, profile: &str) {
        self.sessions.lock().expect("sessions").until.retain(|_, (_, who)| *who != Who::Profile(profile.to_string()));
    }

    fn start_session(&self, stream: &mut TcpStream, who: Who) {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        self.sessions.lock().expect("sessions").until.insert(token.clone(), (Instant::now() + SESSION_LIFETIME, who));
        respond_with(stream, 200, &session_cookie(&token, SESSION_LIFETIME.as_secs()), &json!({ "ok": true }));
    }

    fn refuse_if_waiting(&self, stream: &mut TcpStream) -> bool {
        match self.sessions.lock().expect("sessions").seconds_to_wait() {
            Some(seconds) => {
                respond(stream, 429, &json!({ "error": format!("Too many wrong tries. Wait {seconds} seconds.") }));
                true
            }
            None => false,
        }
    }

    /// Chooses the login, given the token from the log. After that, this does nothing.
    pub fn setup(&self, stream: &mut TcpStream, request: &Request) {
        if self.refuse_if_waiting(stream) {
            return;
        }
        let mut stored = self.admin.lock().expect("login");
        if stored.is_some() {
            return respond(stream, 403, &json!({ "error": "A login is already set." }));
        }
        if self.setup_token.as_deref() != Some(field(request, "setup_token").trim()) {
            self.sessions.lock().expect("sessions").wrong_try();
            return respond(stream, 401, &json!({ "error": "That setup token is not right. It is in the hub's log." }));
        }
        let (username, password) = (field(request, "username").trim().to_string(), field(request, "password"));
        if username.is_empty() || username.contains(['\r', '\n']) {
            return respond(stream, 400, &json!({ "error": "Enter a username." }));
        }
        if password.chars().count() < MIN_PASSWORD {
            return respond(stream, 400, &json!({ "error": format!("Use at least {MIN_PASSWORD} characters.") }));
        }
        let Some(hash) = hash_password(&password) else {
            return respond(stream, 400, &json!({ "error": "Could not use that password." }));
        };
        let admin = Admin { username, hash };
        if let Err(err) = write_admin(&self.path, &admin) {
            return respond(stream, 400, &json!({ "error": format!("Could not save it: {err}") }));
        }
        *stored = Some(admin);
        drop(stored);
        self.start_session(stream, Who::Admin);
    }

    /// The admin, or with profiles on, a profile by its name and password.
    pub fn login(&self, stream: &mut TcpStream, request: &Request, profiles: &[HubProfile]) {
        if self.refuse_if_waiting(stream) {
            return;
        }
        let admin = self.admin.lock().expect("login").clone();
        let (username, password) = (field(request, "username").trim().to_string(), field(request, "password"));
        // Slow on purpose, so outside any lock. It runs for a wrong username too, so that the
        // time taken does not say which one was wrong.
        let right_password = admin.as_ref().is_some_and(|admin| verify(&password, &admin.hash));
        let right_name = admin.is_some_and(|admin| admin.username == username);
        let who = if right_password && right_name {
            Some(Who::Admin)
        } else {
            profiles
                .iter()
                .find(|profile| !profile.password_hash.is_empty() && profile.name.trim().eq_ignore_ascii_case(&username))
                .filter(|profile| verify(&password, &profile.password_hash))
                .map(|profile| Who::Profile(profile.id.clone()))
        };
        let mut sessions = self.sessions.lock().expect("sessions");
        let Some(who) = who else {
            sessions.wrong_try();
            return respond(stream, 401, &json!({ "error": "That username or password is not right." }));
        };
        sessions.failures = 0;
        sessions.locked_until = None;
        drop(sessions);
        self.start_session(stream, who);
    }

    pub fn logout(&self, stream: &mut TcpStream, request: &Request) {
        if let Some(token) = token_in(request) {
            self.sessions.lock().expect("sessions").until.remove(&token);
        }
        respond_with(stream, 200, &session_cookie("", 0), &json!({ "ok": true }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_checks_against_its_hash_only() {
        let hash = hash_password("correct horse").unwrap();
        assert!(!hash.contains("correct horse"));
        assert!(verify("correct horse", &hash));
        assert!(!verify("wrong horse", &hash));
        assert!(!verify("correct horse", "not a hash"));
    }

    #[test]
    fn the_session_comes_from_its_own_cookie() {
        let request = |cookie: &str| Request {
            method: "GET".into(),
            path: "/".into(),
            headers: HashMap::from([("cookie".to_string(), cookie.to_string())]),
            body: Vec::new(),
        };
        assert_eq!(token_in(&request(&format!("a=1; {COOKIE}=abc; b=2"))).as_deref(), Some("abc"));
        assert_eq!(token_in(&request("a=1; other_session=abc")), None);
    }

    #[test]
    fn the_login_survives_a_restart_and_needs_no_new_setup_token() {
        let folder = std::env::temp_dir().join(format!("openiptv-hub-auth-{}", Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let auth = Auth::open(&folder, None);
        assert!(auth.needs_setup() && auth.setup_token().is_some());
        write_admin(&auth.path, &Admin { username: "me".into(), hash: hash_password("long enough").unwrap() }).unwrap();
        let again = Auth::open(&folder, None);
        assert!(!again.needs_setup() && again.setup_token().is_none());
        assert_eq!(again.admin.lock().unwrap().as_ref().unwrap().username, "me");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn wrong_tries_end_up_waiting() {
        let mut sessions = Sessions::default();
        for _ in 0..FREE_TRIES - 1 {
            sessions.wrong_try();
        }
        assert!(sessions.seconds_to_wait().is_none());
        sessions.wrong_try();
        assert!(sessions.seconds_to_wait().unwrap() <= WAIT.as_secs() + 1);
    }
}
