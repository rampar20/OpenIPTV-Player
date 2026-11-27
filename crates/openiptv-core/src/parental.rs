//! Parental lock. Locked content stays listed with a padlock, and one correct PIN
//! opens everything until the app closes. This deters a child at the screen. It
//! does not stop someone who can edit the settings file.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use crate::playlist::{CatalogItem, ItemKind};
use crate::settings::Persisted;

/// Accepted at any PIN prompt. It deletes the saved PIN, so a forgotten PIN never
/// strands the viewer. The lock marks stay and apply again once a new PIN is set.
const OVERRIDE_CODE: &str = "010203";

pub fn hash_pin(pin: &str) -> String {
    let salt = SaltString::encode_b64(uuid::Uuid::new_v4().as_bytes()).expect("a uuid fits a salt");
    Argon2::default()
        .hash_password(pin.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .unwrap_or_default()
}

#[derive(Debug, PartialEq, Eq)]
pub enum PinCheck {
    Correct,
    Override,
    Wrong,
}

pub fn check_pin(entry: &str, saved_hash: &str) -> PinCheck {
    let entry = entry.trim();
    if entry == OVERRIDE_CODE {
        return PinCheck::Override;
    }
    let matches = PasswordHash::new(saved_hash)
        .is_ok_and(|hash| Argon2::default().verify_password(entry.as_bytes(), &hash).is_ok());
    if matches {
        PinCheck::Correct
    } else {
        PinCheck::Wrong
    }
}

pub fn new_pin_problem(pin: &str) -> Option<&'static str> {
    if !(4..=8).contains(&pin.len()) || !pin.chars().all(|ch| ch.is_ascii_digit()) {
        return Some("The PIN must be 4 to 8 digits.");
    }
    if pin == OVERRIDE_CODE {
        return Some("That code is reserved. Choose another PIN.");
    }
    None
}

/// Category names worth offering to lock when a PIN is first set.
pub fn looks_adult(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["adult", "xxx", "18+", "porn", "erotic"].iter().any(|word| lower.contains(word))
}

/// The same category name can exist under Live, Movies, and Series.
pub fn category_key(kind: ItemKind, name: &str) -> String {
    format!("{kind:?}:{name}")
}

/// Waits grow after the third wrong PIN.
#[derive(Default)]
pub struct Attempts {
    failures: u32,
    until: Option<Instant>,
}

impl Attempts {
    pub fn note_failure(&mut self) {
        self.failures += 1;
        if self.failures >= 3 {
            let seconds = (5u64 << (self.failures - 3).min(4)).min(60);
            self.until = Some(Instant::now() + Duration::from_secs(seconds));
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn remaining_secs(&self) -> u64 {
        self.until
            .map(|until| until.saturating_duration_since(Instant::now()))
            .map_or(0, |left| left.as_secs() + u64::from(left.subsec_nanos() > 0))
    }
}

/// The active playlist's locks, ready for lookups while drawing long lists.
#[derive(Default)]
pub struct Locks {
    items: HashSet<String>,
    categories: HashSet<String>,
    armed: bool,
    unlocked: bool,
    /// The open profile leaves locked content out instead of asking for the PIN.
    hides: bool,
}

impl Locks {
    pub fn new(state: &Persisted, unlocked: bool) -> Self {
        Self {
            items: state.locked_items.iter().cloned().collect(),
            categories: state.locked_categories.iter().cloned().collect(),
            armed: state.parental_enabled && !state.parental_pin_hash.is_empty(),
            unlocked,
            hides: crate::sync::profiles::current(state).is_some_and(|profile| profile.hide_locked),
        }
    }

    /// Left out of every list, for a profile that hides locked content. The PIN does not
    /// bring it back: another profile does.
    pub fn hidden(&self, item: &CatalogItem) -> bool {
        self.hides && self.armed && self.listed(item)
    }

    pub fn category_hidden(&self, kind: ItemKind, name: &str) -> bool {
        self.hides && self.category_marked(kind, name)
    }

    /// Whether anything at all is being left out.
    pub fn hiding(&self) -> bool {
        self.hides && self.armed
    }

    /// A PIN must be entered before locked content or lock settings open.
    pub fn blocking(&self) -> bool {
        self.armed && !self.unlocked
    }

    /// On the lock list, whether or not the lock is in force.
    pub fn listed(&self, item: &CatalogItem) -> bool {
        self.items.contains(&item.id) || self.categories.contains(&category_key(item.kind, &item.group))
    }

    pub fn category_listed(&self, item: &CatalogItem) -> bool {
        self.categories.contains(&category_key(item.kind, &item.group))
    }

    /// Draw a padlock on this.
    pub fn marked(&self, item: &CatalogItem) -> bool {
        self.armed && self.listed(item)
    }

    pub fn category_marked(&self, kind: ItemKind, name: &str) -> bool {
        self.armed && self.categories.contains(&category_key(kind, name))
    }

    /// Needs the PIN to open. Its artwork and guide stay hidden too.
    pub fn blocked(&self, item: &CatalogItem) -> bool {
        self.blocking() && self.listed(item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: ItemKind, group: &str) -> CatalogItem {
        CatalogItem {
            id: id.into(),
            title: id.into(),
            group: group.into(),
            kind,
            poster: None,
            backdrop: None,
            play_url: String::new(),
            user_agent: None,
            referrer: None,
            catchup: false,
            catchup_info: None,
            epg_id: None,
            added: 0,
            rating: 0,
            genres: Vec::new(),
            tmdb: None,
        }
    }

    #[test]
    fn a_pin_is_hashed_and_checked() {
        let hash = hash_pin("4821");
        assert!(!hash.contains("4821"));
        assert_ne!(hash, hash_pin("4821"), "each hash has its own salt");
        assert_eq!(check_pin("4821", &hash), PinCheck::Correct);
        assert_eq!(check_pin(" 4821 ", &hash), PinCheck::Correct);
        assert_eq!(check_pin("4822", &hash), PinCheck::Wrong);
        assert_eq!(check_pin("", &hash), PinCheck::Wrong);
        assert_eq!(check_pin("4821", ""), PinCheck::Wrong);
    }

    #[test]
    fn the_override_works_against_any_pin_and_cannot_be_chosen() {
        assert_eq!(check_pin("010203", &hash_pin("4821")), PinCheck::Override);
        assert_eq!(check_pin("010203", ""), PinCheck::Override);
        assert!(new_pin_problem("010203").is_some());
    }

    #[test]
    fn new_pins_must_be_short_and_numeric() {
        assert_eq!(new_pin_problem("1234"), None);
        assert_eq!(new_pin_problem("12345678"), None);
        assert!(new_pin_problem("123").is_some());
        assert!(new_pin_problem("123456789").is_some());
        assert!(new_pin_problem("12a4").is_some());
    }

    #[test]
    fn waits_start_at_the_third_failure_and_grow() {
        let mut attempts = Attempts::default();
        attempts.note_failure();
        attempts.note_failure();
        assert_eq!(attempts.remaining_secs(), 0);
        attempts.note_failure();
        assert_eq!(attempts.remaining_secs(), 5);
        attempts.note_failure();
        assert_eq!(attempts.remaining_secs(), 10);
        for _ in 0..10 {
            attempts.note_failure();
        }
        assert_eq!(attempts.remaining_secs(), 60);
        attempts.reset();
        assert_eq!(attempts.remaining_secs(), 0);
    }

    #[test]
    fn adult_names_are_offered() {
        for name in ["Adult", "XXX Movies", "18+ Only", "ADULTS"] {
            assert!(looks_adult(name), "{name}");
        }
        assert!(!looks_adult("Sports"));
    }

    #[test]
    fn locks_follow_the_pin_the_switch_and_the_session() {
        let mut state = Persisted {
            locked_items: vec!["one".into()],
            locked_categories: vec![category_key(ItemKind::Live, "News")],
            ..Persisted::default()
        };
        let single = item("one", ItemKind::Movie, "Films");
        let in_category = item("two", ItemKind::Live, "News");
        let same_name_other_kind = item("three", ItemKind::Movie, "News");
        let open = item("four", ItemKind::Live, "Sports");

        // No PIN yet: the marks are saved but do nothing.
        let unarmed = Locks::new(&state, false);
        assert!(!unarmed.blocking() && !unarmed.marked(&single) && !unarmed.blocked(&single));
        assert!(unarmed.listed(&single));

        state.parental_pin_hash = "hash".into();
        state.parental_enabled = true;
        let armed = Locks::new(&state, false);
        assert!(armed.blocking());
        assert!(armed.blocked(&single) && armed.blocked(&in_category));
        assert!(!armed.blocked(&same_name_other_kind) && !armed.blocked(&open));
        assert!(armed.category_marked(ItemKind::Live, "News"));
        assert!(!armed.category_marked(ItemKind::Movie, "News"));

        // Unlocked: padlocks stay, but everything opens.
        let unlocked = Locks::new(&state, true);
        assert!(!unlocked.blocking() && !unlocked.blocked(&single) && unlocked.marked(&single));

        state.parental_enabled = false;
        assert!(!Locks::new(&state, false).blocking());
    }

    #[test]
    fn a_profile_can_hide_locked_content_even_once_unlocked() {
        let mut state = Persisted {
            locked_items: vec!["one".into()],
            locked_categories: vec![category_key(ItemKind::Live, "News")],
            parental_pin_hash: "hash".into(),
            parental_enabled: true,
            ..Persisted::default()
        };
        let kid = crate::sync::profiles::ProfileSummary { id: "kid".into(), name: "Kid".into(), hide_locked: true, ..Default::default() };
        state.sync.profiles.list = vec![kid];
        let single = item("one", ItemKind::Movie, "Films");
        let in_category = item("two", ItemKind::Live, "News");
        let open = item("four", ItemKind::Live, "Sports");

        // Not open yet: locks ask for the PIN as usual.
        assert!(!Locks::new(&state, false).hidden(&single));

        state.sync.profiles.loaded = Some("kid".into());
        state.sync.profiles.chosen = true;
        for unlocked in [false, true] {
            let locks = Locks::new(&state, unlocked);
            assert!(locks.hiding() && locks.hidden(&single) && locks.hidden(&in_category) && !locks.hidden(&open));
            assert!(locks.category_hidden(ItemKind::Live, "News") && !locks.category_hidden(ItemKind::Live, "Sports"));
        }

        // Parental control off: nothing is locked, so nothing hides.
        state.parental_enabled = false;
        assert!(!Locks::new(&state, false).hiding());
    }
}
