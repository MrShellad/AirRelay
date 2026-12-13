//! Platform-neutral local network endpoint inspection helpers.
//!
//! Kept separate from `mdns-sd` so mobile targets (such as iOS using Apple's native
//! `Network.framework` Bonjour API) can compile `relay-transport` without the `mdns-rs` feature.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};

use relay_core::discovery::LocalEndpoint;
use relay_protocol::discovery::{DEFAULT_SERVICE_PORT, TransportHint};

/// Picks an available local service port starting from `preferred` (e.g. `8899` -> `8900`..)
/// so multiple instances on the same host advertise distinct service ports.
pub fn pick_available_service_port(preferred: u16) -> u16 {
    let start = if preferred == 0 {
        DEFAULT_SERVICE_PORT
    } else {
        preferred
    };
    for offset in 0..32u16 {
        let candidate = start.saturating_add(offset);
        if candidate > 0 && TcpListener::bind((Ipv4Addr::UNSPECIFIED, candidate)).is_ok() {
            return candidate;
        }
    }
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|addr| addr.port())
        .unwrap_or(start)
}

/// Detects the primary outbound local IPv4 address using the OS routing table.
/// No packets are transmitted on the wire.
pub fn detect_local_ipv4() -> Option<Ipv4Addr> {
    const PROBE_TARGETS: [&str; 3] = ["192.0.2.1:80", "10.255.255.254:80", "172.16.0.1:80"];
    for target in PROBE_TARGETS {
        let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
            continue;
        };
        if socket.connect(target).is_err() {
            continue;
        }
        if let Ok(SocketAddr::V4(v4)) = socket.local_addr() {
            let ip = *v4.ip();
            if !ip.is_unspecified() && !ip.is_loopback() {
                return Some(ip);
            }
        }
    }
    None
}

/// Detects the local IPv4 endpoint paired with the configured AirRelay service port.
pub fn detect_local_endpoint(service_port: u16) -> LocalEndpoint {
    let port = if service_port == 0 {
        DEFAULT_SERVICE_PORT
    } else {
        service_port
    };
    LocalEndpoint {
        ip: detect_local_ipv4().map(IpAddr::V4),
        port,
    }
}

/// Detects the active local host network link type (Ethernet / Wi-Fi / USB tethering)
/// by inspecting the OS adapter owning the active outbound IPv4 address.
#[cfg(windows)]
pub fn detect_local_transport_hint() -> TransportHint {
    let active_ip = detect_local_ipv4().map(IpAddr::V4);
    let Ok(adapters) = ipconfig::get_adapters() else {
        return TransportHint::Unknown;
    };

    let matched = active_ip
        .and_then(|ip| adapters.iter().find(|a| a.ip_addresses().contains(&ip)))
        .or_else(|| {
            adapters.iter().find(|a| {
                a.oper_status() == ipconfig::OperStatus::IfOperStatusUp
                    && matches!(
                        a.if_type(),
                        ipconfig::IfType::Ieee80211 | ipconfig::IfType::EthernetCsmacd
                    )
                    && a.ip_addresses()
                        .iter()
                        .any(|ip| matches!(ip, IpAddr::V4(v4) if !v4.is_loopback()))
            })
        });

    let Some(adapter) = matched else {
        return TransportHint::Unknown;
    };

    classify_windows_adapter(
        adapter.if_type(),
        adapter.friendly_name(),
        adapter.description(),
    )
}

#[cfg(windows)]
fn classify_windows_adapter(
    if_type: ipconfig::IfType,
    friendly_name: &str,
    description: &str,
) -> TransportHint {
    let combined = format!("{friendly_name} {description}").to_ascii_lowercase();
    if combined.contains("usb")
        || combined.contains("rndis")
        || combined.contains("tethering")
        || combined.contains("apple mobile")
        || combined.contains("android")
    {
        return TransportHint::UsbTethering;
    }
    match if_type {
        ipconfig::IfType::Ieee80211 => TransportHint::Wifi,
        ipconfig::IfType::EthernetCsmacd => TransportHint::Ethernet,
        _ => {
            if combined.contains("wi-fi")
                || combined.contains("wifi")
                || combined.contains("wlan")
                || combined.contains("wireless")
            {
                TransportHint::Wifi
            } else if combined.contains("ethernet") || combined.contains("以太网") {
                TransportHint::Ethernet
            } else {
                TransportHint::Unknown
            }
        }
    }
}

#[cfg(not(windows))]
pub fn detect_local_transport_hint() -> TransportHint {
    TransportHint::Unknown
}
