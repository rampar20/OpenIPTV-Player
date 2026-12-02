//! IPTV-Sync Hub as its own program, for Docker or any computer. See docs/SYNC_HUB.md.
//!
//! OPENIPTV_HUB_PORT       the admin page's port, 8080 by default
//! OPENIPTV_SYNC_PORT      the port devices use, 47810 by default
//! OPENIPTV_DATA           where the hub's state lives, ./sync-hub-data by default
//! OPENIPTV_HUB_NAME       what the admin page and devices call this hub, the computer's name by
//!                         default. SYNC_HOST_NAME is taken too, when this is not set
//! OPENIPTV_ADMIN_USER     with OPENIPTV_ADMIN_PASSWORD, sets the login instead of the setup page
//! OPENIPTV_ADMIN_PASSWORD
//! OPENIPTV_BRIDGED        set in a container with its own network, whose addresses no TV can reach
//! OPENIPTV_UPDATE_REPO    the repository whose releases paired Android devices update from, by
//!                         its web address, as https://github.com/owner/OpenIPTV. Gitea, Forgejo,
//!                         GitHub, and GitLab are understood. OPENIPTV_UPDATE_URL is taken too
//! OPENIPTV_UPDATE_FORGE   gitea, github, or gitlab, for a site whose address does not say
//! OPENIPTV_UPDATE_TOKEN   a read-only token for the releases, which a private repository needs.
//!                         With neither this nor a repository, the hub offers no updates

use std::path::PathBuf;

use openiptv_core::about;
use openiptv_sync_hub::{HubOptions, RunningHub, DEFAULT_ADMIN_PORT};

fn env_port(name: &str, fallback: u16) -> u16 {
    std::env::var(name).ok().and_then(|port| port.parse().ok()).unwrap_or(fallback)
}

/// A value as written in a compose file's list form, `- NAME="Sync Hub"`, keeps its quotes, so
/// one matching pair around the whole value comes off.
fn unquoted(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote)) {
            return inner.trim().to_string();
        }
    }
    value.to_string()
}

fn env_text(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| unquoted(&value)).filter(|value| !value.is_empty())
}

/// Where paired devices' updates come from: on once a repository or a token is set.
fn update_source() -> Option<openiptv_sync_hub::updates::UpdateSource> {
    use openiptv_core::update::{Forge, Repository};
    let token = env_text("OPENIPTV_UPDATE_TOKEN");
    let address = env_text("OPENIPTV_UPDATE_REPO").or_else(|| env_text("OPENIPTV_UPDATE_URL"));
    if token.is_none() && address.is_none() {
        return None;
    }
    let forge = env_text("OPENIPTV_UPDATE_FORGE").and_then(|name| {
        let forge = Forge::named(&name);
        if forge.is_none() {
            eprintln!("OPENIPTV_UPDATE_FORGE is \"{name}\", which is not gitea, github, or gitlab, so it is worked out from the address.");
        }
        forge
    });
    let repository = match address.as_deref().map(|address| Repository::parse(address, forge)) {
        None => Repository::project(),
        Some(Ok(repository)) => repository,
        Some(Err(err)) => {
            eprintln!("{err} No updates are offered.");
            return None;
        }
    };
    println!("Updates for paired devices come from {}", repository.releases_page());
    Some(openiptv_sync_hub::updates::UpdateSource { repository, token: token.unwrap_or_default() })
}

/// A setting that is on only when set to true, yes, on, or 1. Missing, or anything else, is off.
fn env_flag(name: &str) -> bool {
    std::env::var(name).ok().is_some_and(|value| flag_on(&value))
}

fn flag_on(value: &str) -> bool {
    matches!(unquoted(value).trim().to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1" | "enable" | "enabled")
}

fn main() {
    let admin_login = std::env::var("OPENIPTV_ADMIN_PASSWORD").ok().filter(|password| !password.is_empty()).map(|password| {
        let username = std::env::var("OPENIPTV_ADMIN_USER").ok().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "admin".into());
        (username, password)
    });
    let options = HubOptions {
        data: std::env::var_os("OPENIPTV_DATA").map_or_else(|| PathBuf::from("sync-hub-data"), PathBuf::from),
        admin_port: env_port("OPENIPTV_HUB_PORT", DEFAULT_ADMIN_PORT),
        sync_port: env_port("OPENIPTV_SYNC_PORT", openiptv_core::sync::DEFAULT_PORT),
        name: ["OPENIPTV_HUB_NAME", "SYNC_HOST_NAME"].iter().find_map(|name| std::env::var(name).ok().map(|value| unquoted(&value)).filter(|value| !value.is_empty())),
        admin_login,
        bridged: std::env::var_os("OPENIPTV_BRIDGED").is_some(),
        profiles: true,
        updates: update_source(),
        watch: env_flag("OPENIPTV_WATCH"),
        public_url: std::env::var("OPENIPTV_PUBLIC_URL").ok().map(|value| unquoted(&value)).filter(|value| !value.is_empty()),
    };
    let options_watch = options.watch;
    let hub = RunningHub::start(options).unwrap_or_else(|err| {
        eprintln!("{err} Set OPENIPTV_HUB_PORT or OPENIPTV_SYNC_PORT to another one if it is in use.");
        std::process::exit(1);
    });
    println!("IPTV-Sync Hub {} admin page: http://localhost:{}", about::version_label(), hub.admin_port());
    if options_watch {
        println!("Watch, the player for browsers and phones: http://localhost:{}/watch/", hub.admin_port());
    } else {
        println!("Watch is off. Set OPENIPTV_WATCH=true to turn it on.");
    }
    if let Some(token) = hub.setup_token() {
        println!("First-time setup token: {token}");
        println!("The admin page asks for it, so that only you can choose the login.");
    }
    hub.wait();
}

#[cfg(test)]
mod tests {
    use super::unquoted;

    #[test]
    fn watch_is_on_only_when_asked_for() {
        for on in ["true", "TRUE", "yes", "on", "1", "\"true\"", "enabled"] {
            assert!(super::flag_on(on), "{on}");
        }
        for off in ["", "false", "0", "no", "off", "disable", "maybe"] {
            assert!(!super::flag_on(off), "{off}");
        }
    }

    #[test]
    fn a_quoted_name_loses_its_quotes() {
        assert_eq!(unquoted("\"Test name\""), "Test name");
        assert_eq!(unquoted("'Family Hub'"), "Family Hub");
        assert_eq!(unquoted("  Plain  "), "Plain");
        assert_eq!(unquoted("Bob's Hub"), "Bob's Hub");
        assert_eq!(unquoted("\"half"), "\"half");
    }
}
