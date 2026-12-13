//! Platform-independent LAN discovery state machine and adapter port.
//!
//! `relay-core` defines the discovery domain model and the `DiscoveryPort` trait.
//! Concrete network adapters (such as `relay-transport`'s LAN UDP/mDNS implementation)
//! implement this port without introducing reverse dependencies into `relay-core`.

use std::net::{IpAddr, SocketAddr};

use relay_protocol::{
    ProtocolVersion,
    discovery::{
        DEFAULT_SERVICE_PORT, DeviceId, DeviceKind, DiscoveryAnnouncement, PeerCapabilities,
        TransportHint,
    },
};

/// Local network endpoint advertised to peers on the same LAN.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalEndpoint {
    pub ip: Option<IpAddr>,
    pub port: u16,
}

impl Default for LocalEndpoint {
    fn default() -> Self {
        Self {
            ip: None,
            port: DEFAULT_SERVICE_PORT,
        }
    }
}

impl LocalEndpoint {
    pub fn ip_text(&self) -> Option<String> {
        self.ip.map(|ip| ip.to_string())
    }

    pub fn address_text(&self) -> Option<String> {
        self.ip.map(|ip| format!("{ip}:{}", self.port))
    }
}

/// Lifecycle state of the LAN discovery subsystem.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiscoveryStatus {
    Idle,
    Scanning,
    Active,
    Failed { reason: String },
}

/// A peer discovered on the local network.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredPeer {
    pub device_id: DeviceId,
    pub name: String,
    pub device_kind: DeviceKind,
    pub address: SocketAddr,
    pub protocol_version: ProtocolVersion,
    pub capabilities: PeerCapabilities,
    pub transport_hint: TransportHint,
    pub latency_ms: Option<u32>,
    pub last_seen_ms: u64,
    pub compatible: bool,
}

impl DiscoveredPeer {
    pub fn from_announcement(
        announcement: &DiscoveryAnnouncement,
        source_ip: IpAddr,
        latency_ms: Option<u32>,
        now_ms: u64,
    ) -> Self {
        Self {
            device_id: announcement.device_id.clone(),
            name: announcement.device_name.clone(),
            device_kind: announcement.device_kind,
            address: SocketAddr::new(source_ip, announcement.listen_port),
            protocol_version: announcement.protocol_version,
            capabilities: announcement.capabilities,
            transport_hint: announcement.transport_hint,
            latency_ms,
            last_seen_ms: now_ms,
            compatible: ProtocolVersion::CURRENT.is_compatible_with(announcement.protocol_version),
        }
    }
}

/// Facts emitted by a discovery adapter toward the core snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiscoveryEvent {
    LocalEndpointUpdated(LocalEndpoint),
    StatusChanged(DiscoveryStatus),
    PeerSeen(DiscoveredPeer),
    PeerLost { device_id: DeviceId },
    ScanCompleted,
    Error { reason: String },
}

/// Immutable-to-UI snapshot of LAN discovery state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoverySnapshot {
    pub status: DiscoveryStatus,
    pub local_endpoint: LocalEndpoint,
    pub peers: Vec<DiscoveredPeer>,
    pub last_error: Option<String>,
}

impl Default for DiscoverySnapshot {
    fn default() -> Self {
        Self {
            status: DiscoveryStatus::Idle,
            local_endpoint: LocalEndpoint::default(),
            peers: Vec::new(),
            last_error: None,
        }
    }
}

impl DiscoverySnapshot {
    pub fn is_scanning(&self) -> bool {
        matches!(self.status, DiscoveryStatus::Scanning)
    }

    pub fn apply(&mut self, event: DiscoveryEvent) {
        match event {
            DiscoveryEvent::LocalEndpointUpdated(endpoint) => {
                self.local_endpoint = endpoint;
            }
            DiscoveryEvent::StatusChanged(status) => {
                match &status {
                    DiscoveryStatus::Failed { reason } => {
                        self.last_error = Some(reason.clone());
                    }
                    DiscoveryStatus::Scanning | DiscoveryStatus::Active => {
                        self.last_error = None;
                    }
                    DiscoveryStatus::Idle => {}
                }
                self.status = status;
            }
            DiscoveryEvent::PeerSeen(mut peer) => {
                if let Some(existing) = self
                    .peers
                    .iter_mut()
                    .find(|p| p.device_id == peer.device_id)
                {
                    if peer.latency_ms.is_none() {
                        peer.latency_ms = existing.latency_ms;
                    }
                    *existing = peer;
                } else {
                    self.peers.push(peer);
                }
                self.sort_peers();
            }
            DiscoveryEvent::PeerLost { device_id } => {
                self.peers.retain(|p| p.device_id != device_id);
            }
            DiscoveryEvent::ScanCompleted => {
                if matches!(self.status, DiscoveryStatus::Scanning) {
                    self.status = DiscoveryStatus::Active;
                }
            }
            DiscoveryEvent::Error { reason } => {
                self.last_error = Some(reason.clone());
                self.status = DiscoveryStatus::Failed { reason };
            }
        }
    }

    /// Removes peers whose `last_seen_ms` is older than `ttl_ms` relative to `now_ms`.
    pub fn prune_expired(&mut self, now_ms: u64, ttl_ms: u64) -> usize {
        let before = self.peers.len();
        self.peers
            .retain(|peer| now_ms.saturating_sub(peer.last_seen_ms) <= ttl_ms);
        before - self.peers.len()
    }

    fn sort_peers(&mut self) {
        self.peers.sort_by(|a, b| {
            b.compatible
                .cmp(&a.compatible)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.device_id.cmp(&b.device_id))
        });
    }
}

/// Core-defined port implemented by transport-layer LAN discovery adapters.
pub trait DiscoveryPort: Send {
    type Error: std::error::Error + Send + Sync + 'static;

    /// Initiates an active LAN discovery scan.
    fn trigger_scan(&self) -> Result<(), Self::Error>;

    /// Drains all pending discovery events without blocking the caller.
    fn poll_events(&self, out: &mut Vec<DiscoveryEvent>);

    /// Gracefully stops background discovery and announces departure if possible.
    fn stop(&self);
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use relay_protocol::{
        ProtocolVersion,
        discovery::{DeviceId, DeviceKind, DiscoveryAnnouncement, PeerCapabilities, TransportHint},
    };

    use super::{DiscoveredPeer, DiscoveryEvent, DiscoverySnapshot, DiscoveryStatus};

    fn sample_peer(
        id: &str,
        name: &str,
        version: ProtocolVersion,
        latency_ms: Option<u32>,
        now_ms: u64,
    ) -> DiscoveredPeer {
        let ann = DiscoveryAnnouncement {
            protocol_version: version,
            device_id: DeviceId::new(id).unwrap(),
            device_name: name.into(),
            device_kind: DeviceKind::AndroidPhone,
            listen_port: 8899,
            capabilities: PeerCapabilities::AUDIO_SEND.with(PeerCapabilities::VIDEO_SEND),
            transport_hint: TransportHint::Wifi,
        };
        DiscoveredPeer::from_announcement(
            &ann,
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)),
            latency_ms,
            now_ms,
        )
    }

    #[test]
    fn upserts_preserves_measured_latency_and_sorts_compatible_first() {
        let mut snapshot = DiscoverySnapshot::default();
        let incompat = sample_peer(
            "peer-old",
            "Alpha Old",
            ProtocolVersion {
                major: ProtocolVersion::CURRENT.major + 1,
                minor: 0,
            },
            Some(12),
            100,
        );
        let compat = sample_peer(
            "peer-ok",
            "Zeta Phone",
            ProtocolVersion::CURRENT,
            Some(18),
            100,
        );

        snapshot.apply(DiscoveryEvent::PeerSeen(incompat));
        snapshot.apply(DiscoveryEvent::PeerSeen(compat));
        assert_eq!(snapshot.peers.len(), 2);
        assert_eq!(snapshot.peers[0].device_id.as_str(), "peer-ok");
        assert!(snapshot.peers[0].compatible);
        assert!(!snapshot.peers[1].compatible);

        // Subsequent unsolicited announcement without RTT keeps previous latency measurement.
        let refresh = sample_peer("peer-ok", "Zeta Phone", ProtocolVersion::CURRENT, None, 200);
        snapshot.apply(DiscoveryEvent::PeerSeen(refresh));
        assert_eq!(snapshot.peers[0].latency_ms, Some(18));
        assert_eq!(snapshot.peers[0].last_seen_ms, 200);
    }

    #[test]
    fn prune_expired_and_peer_lost_remove_stale_peers() {
        let mut snapshot = DiscoverySnapshot::default();
        snapshot.apply(DiscoveryEvent::PeerSeen(sample_peer(
            "p1",
            "Phone 1",
            ProtocolVersion::CURRENT,
            None,
            1_000,
        )));
        snapshot.apply(DiscoveryEvent::PeerSeen(sample_peer(
            "p2",
            "Phone 2",
            ProtocolVersion::CURRENT,
            None,
            12_000,
        )));

        let removed = snapshot.prune_expired(18_000, 15_000);
        assert_eq!(removed, 1);
        assert_eq!(snapshot.peers.len(), 1);
        assert_eq!(snapshot.peers[0].device_id.as_str(), "p2");

        snapshot.apply(DiscoveryEvent::PeerLost {
            device_id: DeviceId::new("p2").unwrap(),
        });
        assert!(snapshot.peers.is_empty());
    }

    #[test]
    fn scan_completed_only_transitions_from_scanning() {
        let mut snapshot = DiscoverySnapshot::default();
        snapshot.apply(DiscoveryEvent::StatusChanged(DiscoveryStatus::Scanning));
        snapshot.apply(DiscoveryEvent::ScanCompleted);
        assert_eq!(snapshot.status, DiscoveryStatus::Active);

        snapshot.apply(DiscoveryEvent::Error {
            reason: "multicast blocked".into(),
        });
        snapshot.apply(DiscoveryEvent::ScanCompleted);
        assert!(matches!(snapshot.status, DiscoveryStatus::Failed { .. }));
    }
}
