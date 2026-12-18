use std::net::IpAddr;

use mdns_sd::{ServiceDaemon, ServiceInfo};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{info, warn};

/// Official LHMC DNS-SD service type on local networks (mDNS/ZeroConf).
pub const MDNS_SERVICE_TYPE: &str = "_lhmc._tcp.local.";

#[derive(Debug, Error)]
pub enum DiscoveryError {
    #[error("mdns daemon error: {0}")]
    Mdns(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryConfig {
    pub server_id: String,
    pub server_name: String,
    pub http_port: u16,
    pub version: String,
    pub mdns_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingInfo {
    pub server_id: String,
    pub server_name: String,
    pub version: String,
    pub mdns_service_type: String,
    pub mdns_active: bool,
    pub local_urls: Vec<String>,
    /// Compact URI suitable for QR code scanning from Mobile / TV clients (zero cloud account).
    pub pairing_uri: String,
}

pub struct DiscoveryHandle {
    daemon: Option<ServiceDaemon>,
    service_fullname: Option<String>,
    pairing: PairingInfo,
}

impl DiscoveryHandle {
    /// Starts local mDNS/ZeroConf service advertisement (`_lhmc._tcp.local.`) and computes
    /// LAN URLs + QR pairing payload for zero-cloud client onboarding.
    pub fn start(cfg: &DiscoveryConfig) -> Self {
        let local_ips = enumerate_lan_ipv4();
        let local_urls: Vec<String> = if local_ips.is_empty() {
            vec![format!("http://127.0.0.1:{}", cfg.http_port)]
        } else {
            local_ips
                .iter()
                .map(|ip| format!("http://{ip}:{}", cfg.http_port))
                .collect()
        };

        let primary_host = local_ips
            .first()
            .cloned()
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let pairing_uri = format!(
            "lhmc://pair?host={}&port={}&id={}&name={}",
            primary_host,
            cfg.http_port,
            cfg.server_id,
            percent_encode_simple(&cfg.server_name)
        );

        let mut daemon = None;
        let mut service_fullname = None;
        let mut mdns_active = false;

        if cfg.mdns_enabled {
            match register_mdns(cfg, &local_ips) {
                Ok((d, fullname)) => {
                    info!(
                        service = %fullname,
                        port = cfg.http_port,
                        urls = ?local_urls,
                        "mDNS local network discovery active (_lhmc._tcp.local.)"
                    );
                    daemon = Some(d);
                    service_fullname = Some(fullname);
                    mdns_active = true;
                }
                Err(e) => {
                    warn!(
                        error = %e,
                        "mDNS advertisement unavailable on this host — direct IP & QR pairing remain active"
                    );
                }
            }
        }

        Self {
            daemon,
            service_fullname,
            pairing: PairingInfo {
                server_id: cfg.server_id.clone(),
                server_name: cfg.server_name.clone(),
                version: cfg.version.clone(),
                mdns_service_type: MDNS_SERVICE_TYPE.to_string(),
                mdns_active,
                local_urls,
                pairing_uri,
            },
        }
    }

    pub fn pairing_info(&self) -> &PairingInfo {
        &self.pairing
    }

    /// Cleanly unregisters the mDNS announcement when the server shuts down.
    pub fn shutdown(mut self) {
        if let (Some(daemon), Some(fullname)) = (self.daemon.take(), self.service_fullname.take()) {
            if let Ok(rx) = daemon.unregister(&fullname) {
                let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
            }
            let _ = daemon.shutdown();
            info!("mDNS discovery service unregistered");
        }
    }
}

fn register_mdns(
    cfg: &DiscoveryConfig,
    local_ips: &[String],
) -> Result<(ServiceDaemon, String), DiscoveryError> {
    let daemon = ServiceDaemon::new().map_err(|e| DiscoveryError::Mdns(e.to_string()))?;

    let instance_name = format!(
        "{}-{}",
        sanitize_mdns_label(&cfg.server_name),
        &cfg.server_id[..cfg.server_id.len().min(8)]
    );
    let host_label = format!("lhmc-{}.local.", &cfg.server_id[..cfg.server_id.len().min(8)]);

    let properties = [
        ("id", cfg.server_id.as_str()),
        ("name", cfg.server_name.as_str()),
        ("ver", cfg.version.as_str()),
        ("api", "/api/v1"),
        ("proto", "http"),
    ];

    let ip_addrs: Vec<&str> = local_ips.iter().map(String::as_str).collect();
    let info = if ip_addrs.is_empty() {
        ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            &instance_name,
            &host_label,
            (),
            cfg.http_port,
            &properties[..],
        )
        .map_err(|e| DiscoveryError::Mdns(e.to_string()))?
        .enable_addr_auto()
    } else {
        ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            &instance_name,
            &host_label,
            ip_addrs.as_slice(),
            cfg.http_port,
            &properties[..],
        )
        .map_err(|e| DiscoveryError::Mdns(e.to_string()))?
    };

    let fullname = info.get_fullname().to_string();
    daemon
        .register(info)
        .map_err(|e| DiscoveryError::Mdns(e.to_string()))?;
    Ok((daemon, fullname))
}

/// Enumerates non-loopback, non-link-local IPv4 addresses on local network interfaces,
/// prioritizing physical LAN/Wi-Fi NICs ahead of virtual/WSL/Docker/ICS adapters.
pub fn enumerate_lan_ipv4() -> Vec<String> {
    let mut candidates: Vec<(u8, String)> = Vec::new();
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (name, ip) in ifaces {
            if let IpAddr::V4(v4) = ip {
                if !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified() {
                    let ip_str = v4.to_string();
                    if candidates.iter().any(|(_, existing)| existing == &ip_str) {
                        continue;
                    }
                    let name_low = name.to_ascii_lowercase();
                    let is_virtual = name_low.contains("vethernet")
                        || name_low.contains("wsl")
                        || name_low.contains("hyper-v")
                        || name_low.contains("docker")
                        || name_low.contains("virtual")
                        || name_low.contains("vmware")
                        || name_low.contains("vbox")
                        || ip_str.starts_with("192.168.137."); // Windows ICS / Hotspot virtual NIC

                    let subnet_rank = if ip_str.starts_with("192.168.") {
                        0
                    } else if ip_str.starts_with("10.") {
                        1
                    } else if ip_str.starts_with("172.") {
                        2
                    } else {
                        3
                    };
                    let prio = if is_virtual { 10 + subnet_rank } else { subnet_rank };
                    candidates.push((prio, ip_str));
                }
            }
        }
    }
    candidates.sort_by_key(|(prio, _)| *prio);
    candidates.into_iter().map(|(_, ip)| ip).collect()
}

fn sanitize_mdns_label(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() {
        "LHMC".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn percent_encode_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_pairing_payload_even_with_mdns_disabled() {
        let handle = DiscoveryHandle::start(&DiscoveryConfig {
            server_id: "12345678-1234-4321-abcd-000000000001".into(),
            server_name: "LHMC Wohnzimmer".into(),
            http_port: 8484,
            version: "0.1.0".into(),
            mdns_enabled: false,
        });

        let info = handle.pairing_info();
        assert!(!info.mdns_active);
        assert_eq!(info.mdns_service_type, MDNS_SERVICE_TYPE);
        assert!(info.pairing_uri.starts_with("lhmc://pair?host="));
        assert!(info.pairing_uri.contains("name=LHMC%20Wohnzimmer"));
        assert!(!info.local_urls.is_empty());
        handle.shutdown();
    }
}
