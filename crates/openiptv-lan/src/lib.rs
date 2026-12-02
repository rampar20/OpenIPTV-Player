//! Sync servers on the local network: announcing one, finding them, and this computer's
//! addresses. The desktop and the web server share this. Android has its own, through `NsdManager`.

use std::sync::{Arc, Mutex};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use openiptv_core::sync;

fn mdns_type() -> String {
    format!("{}.local.", sync::MDNS_SERVICE)
}

/// Announces this server on the local network until dropped. Finding a server this way
/// only saves typing its address: pairing still needs the PIN.
pub struct Announcer(ServiceDaemon);

impl Announcer {
    /// `url` is the hub's address behind a reverse proxy, if it has one (#99), announced beside
    /// its id so a device that finds it can offer that address too. Empty for none.
    pub fn start(name: &str, server_id: &str, port: u16, url: &str) -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        let host: String = name
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '-' })
            .collect();
        let mut properties = vec![("id", server_id)];
        if !url.is_empty() {
            properties.push(("url", url));
        }
        let info = ServiceInfo::new(&mdns_type(), name, &format!("{host}.local."), "", port, &properties[..])
            .ok()?
            .enable_addr_auto();
        daemon.register(info).ok()?;
        Some(Self(daemon))
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct FoundServer {
    /// The hub's id, as it announces it. Empty from one that does not.
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    /// Its address behind a reverse proxy, as its admin set it (#99). Empty for none.
    pub url: String,
}

/// Looks for servers on the local network until dropped.
pub struct Finder {
    daemon: ServiceDaemon,
    found: Arc<Mutex<Vec<FoundServer>>>,
}

impl Finder {
    pub fn start() -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        let events = daemon.browse(&mdns_type()).ok()?;
        let found = Arc::new(Mutex::new(Vec::new()));
        let list = Arc::clone(&found);
        std::thread::spawn(move || {
            while let Ok(event) = events.recv() {
                let ServiceEvent::ServiceResolved(service) = event else {
                    continue;
                };
                let name = service.get_fullname().split('.').next().unwrap_or_default().to_string();
                let id = service.get_property_val_str("id").unwrap_or_default().to_string();
                let url = service.get_property_val_str("url").unwrap_or_default().to_string();
                let mut list = list.lock().expect("found servers");
                for address in service.get_addresses() {
                    let address = address.to_ip_addr();
                    if !address.is_ipv4() || address.is_loopback() {
                        continue;
                    }
                    let server = FoundServer { id: id.clone(), name: name.clone(), host: address.to_string(), port: service.get_port(), url: url.clone() };
                    if !list.contains(&server) {
                        list.push(server);
                    }
                }
            }
        });
        Some(Self { daemon, found })
    }

    pub fn list(&self) -> Vec<FoundServer> {
        self.found.lock().expect("found servers").clone()
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Every address other devices might reach this computer on. A PC can have several, and
/// only some may work: Wi-Fi networks often keep Wi-Fi devices from reaching each other.
pub fn local_addresses() -> Vec<String> {
    let mut addresses: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|interface| !interface.is_loopback() && interface.ip().is_ipv4() && !is_virtual(&interface.name))
        .map(|interface| interface.ip().to_string())
        .filter(|address| !address.starts_with("169.254."))
        .collect();
    addresses.sort();
    addresses.dedup();
    addresses
}

/// Whether an interface is one a container or virtual machine program made, as Docker's
/// `docker0` and `br-...` (172 addresses a TV cannot reach) or Windows' WSL and Hyper-V adapters.
fn is_virtual(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["docker", "br-", "veth", "virbr", "cni", "flannel", "cali", "podman", "lxcbr", "lxdbr", "vmnet", "vboxnet", "vethernet"]
        .iter()
        .any(|start| name.starts_with(start))
        || name.contains("virtualbox")
        || name.contains("vmware")
}

/// How this computer is named to other devices, or `fallback` if it has no name.
pub fn device_name(fallback: &str) -> String {
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default();
    let name = name.trim();
    if name.is_empty() { fallback.to_string() } else { name.to_string() }
}

#[cfg(test)]
mod address_tests {
    use super::is_virtual;

    #[test]
    fn container_and_vm_interfaces_are_left_out() {
        for name in ["docker0", "br-3f2a9c1d", "veth12ab", "virbr0", "vEthernet (WSL)", "vEthernet (Default Switch)", "VirtualBox Host-Only Network", "podman1"] {
            assert!(is_virtual(name), "{name}");
        }
        for name in ["eth0", "enp3s0", "wlan0", "wlp2s0", "Ethernet", "Wi-Fi", "en0", "bridge0"] {
            assert!(!is_virtual(name), "{name}");
        }
    }
}
