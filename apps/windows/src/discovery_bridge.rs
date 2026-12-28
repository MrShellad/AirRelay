//! Application orchestration bridge between `relay-core` discovery state,
//! `relay-transport` LAN discovery adapter, and desktop `MediaUiState`.
//!
//! GPUI widgets never open sockets or call transport APIs directly; they read
//! projected view models from `MediaUiState` and invoke methods on this bridge.

use std::time::{Duration, Instant};

use relay_core::discovery::{
    DiscoveredPeer, DiscoveryEvent, DiscoveryPort, DiscoverySnapshot, DiscoveryStatus,
};
use relay_protocol::discovery::DeviceId;
use relay_transport::{LanDiscoveryConfig, LanDiscoveryService, detect_local_endpoint};

use crate::view_model::{DiscoveredDevice, MediaUiState};

const LOCAL_IP_RECHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Application-layer controller for LAN discovery on Windows desktop.
pub struct DiscoveryBridge {
    local_device_id: DeviceId,
    local_device_name: String,
    service_port: u16,
    snapshot: DiscoverySnapshot,
    adapter: Option<LanDiscoveryService>,
    pending_events: Vec<DiscoveryEvent>,
    last_endpoint_check: Instant,
}

impl DiscoveryBridge {
    /// Starts the mDNS-SD LAN discovery adapter using the bound local identity and service port.
    pub fn start_with_identity(
        local_device_id: DeviceId,
        local_device_name: String,
        service_port: u16,
    ) -> Self {
        let config = LanDiscoveryConfig::for_windows_desktop(
            local_device_id.clone(),
            local_device_name.clone(),
            service_port,
        );

        let mut snapshot = DiscoverySnapshot::default();
        snapshot.apply(DiscoveryEvent::LocalEndpointUpdated(detect_local_endpoint(
            service_port,
        )));

        let adapter = match LanDiscoveryService::start(config) {
            Ok(service) => {
                snapshot.apply(DiscoveryEvent::StatusChanged(DiscoveryStatus::Scanning));
                Some(service)
            }
            Err(err) => {
                snapshot.apply(DiscoveryEvent::Error {
                    reason: err.to_string(),
                });
                None
            }
        };

        Self {
            local_device_id,
            local_device_name,
            service_port,
            snapshot,
            adapter,
            pending_events: Vec::with_capacity(16),
            last_endpoint_check: std::time::Instant::now(),
        }
    }

    /// Authoritative live LAN peers (unfiltered) used to sync online/latency metadata of paired cards.
    pub fn live_peers(&self) -> &[DiscoveredPeer] {
        &self.snapshot.peers
    }

    /// Projects the current discovery snapshot into UI state, pre-filtering self and any
    /// already-added/paired devices BEFORE exposing `ui.discovered_devices` to the frontend.
    pub fn project_into(&self, ui: &mut MediaUiState, excluded_device_ids: &[String]) {
        ui.local_ip_text = self.snapshot.local_endpoint.ip_text();
        ui.local_port = self.snapshot.local_endpoint.port;
        ui.is_scanning = self.snapshot.is_scanning();
        ui.discovery_error = self.snapshot.last_error.clone();

        let mut total_remote_peers = 0usize;
        let mut addable = Vec::with_capacity(self.snapshot.peers.len());
        for peer in &self.snapshot.peers {
            let id = peer.device_id.as_str();
            if id == self.local_device_id.as_str() {
                continue;
            }
            total_remote_peers += 1;
            let already_excluded = excluded_device_ids.iter().any(|x| x == id)
                || ui.paired_device_ids.iter().any(|x| x == id);
            if already_excluded {
                continue;
            }
            addable.push(DiscoveredDevice {
                id: id.to_string(),
                name: peer.name.clone(),
                device_kind: peer.device_kind,
                transport_badge: peer.transport_hint.badge_label().into(),
                address: peer.address.to_string(),
                latency_ms: peer.latency_ms,
                compatible: peer.compatible,
                has_camera: peer.capabilities.can_send_video(),
            });
        }
        ui.all_discovered_already_added = total_remote_peers > 0 && addable.is_empty();
        ui.discovered_devices = addable;
    }

    /// Drains non-blocking events from the transport adapter and projects pre-filtered changes into `ui`.
    /// Periodically detects local IP/NIC changes (e.g., Ethernet ↔ Wi-Fi switch) and restarts mDNS
    /// advertisement so mobile peers immediately discover the PC's new IP.
    /// Returns `true` if any discovery state changed.
    pub fn poll_and_project(
        &mut self,
        ui: &mut MediaUiState,
        excluded_device_ids: &[String],
    ) -> bool {
        let mut changed = false;
        let now = Instant::now();
        if now.saturating_duration_since(self.last_endpoint_check) >= LOCAL_IP_RECHECK_INTERVAL {
            self.last_endpoint_check = now;
            let current_endpoint = detect_local_endpoint(self.service_port);
            if current_endpoint != self.snapshot.local_endpoint {
                self.snapshot
                    .apply(DiscoveryEvent::LocalEndpointUpdated(current_endpoint));
                if let Some(prev) = self.adapter.take() {
                    drop(prev);
                }
                let config = LanDiscoveryConfig::for_windows_desktop(
                    self.local_device_id.clone(),
                    self.local_device_name.clone(),
                    self.service_port,
                );
                match LanDiscoveryService::start(config) {
                    Ok(service) => {
                        self.adapter = Some(service);
                        self.snapshot
                            .apply(DiscoveryEvent::StatusChanged(DiscoveryStatus::Scanning));
                    }
                    Err(err) => {
                        self.snapshot.apply(DiscoveryEvent::Error {
                            reason: err.to_string(),
                        });
                    }
                }
                changed = true;
            }
        }

        if let Some(adapter) = self.adapter.as_ref() {
            self.pending_events.clear();
            adapter.poll_events(&mut self.pending_events);
            if !self.pending_events.is_empty() {
                for event in self.pending_events.drain(..) {
                    self.snapshot.apply(event);
                }
                changed = true;
            }
        }
        if changed {
            self.project_into(ui, excluded_device_ids);
        }
        changed
    }

    /// Triggers an active LAN scan without blocking the UI thread.
    pub fn trigger_scan(&mut self, ui: &mut MediaUiState, excluded_device_ids: &[String]) {
        if self.snapshot.is_scanning() {
            self.project_into(ui, excluded_device_ids);
            return;
        }
        if let Some(adapter) = self.adapter.as_ref() {
            match adapter.trigger_scan() {
                Ok(()) => {
                    self.snapshot
                        .apply(DiscoveryEvent::StatusChanged(DiscoveryStatus::Scanning));
                }
                Err(err) => {
                    self.snapshot.apply(DiscoveryEvent::Error {
                        reason: err.to_string(),
                    });
                }
            }
        } else {
            // Re-attempt starting the adapter if initial bind failed.
            *self = Self::start_with_identity(
                self.local_device_id.clone(),
                self.local_device_name.clone(),
                self.service_port,
            );
        }
        self.project_into(ui, excluded_device_ids);
    }
}

impl Drop for DiscoveryBridge {
    fn drop(&mut self) {
        if let Some(adapter) = self.adapter.as_ref() {
            adapter.stop();
        }
    }
}

pub(crate) fn detect_host_name() -> String {
    std::env::var("AIRRELAY_DEVICE_NAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Windows PC".into())
}

pub(crate) fn build_local_device_id(host_name: &str) -> DeviceId {
    let sanitized: String = host_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let candidate = format!(
        "win-{}-{:x}",
        sanitized.trim_matches('-'),
        std::process::id()
    );
    DeviceId::new(candidate)
        .unwrap_or_else(|_| DeviceId::new("win-desktop").expect("static device id is valid"))
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use relay_core::discovery::{
        DiscoveredPeer, DiscoveryEvent, DiscoverySnapshot, DiscoveryStatus, LocalEndpoint,
    };
    use relay_protocol::{
        ProtocolVersion,
        discovery::{DeviceId, DeviceKind, DiscoveryAnnouncement, PeerCapabilities, TransportHint},
    };

    use super::DiscoveryBridge;
    use crate::view_model::MediaUiState;

    #[test]
    fn projects_core_discovery_snapshot_into_ui_state() {
        let mut snapshot = DiscoverySnapshot::default();
        snapshot.apply(DiscoveryEvent::LocalEndpointUpdated(LocalEndpoint {
            ip: Some(IpAddr::V4(Ipv4Addr::new(192, 168, 50, 12))),
            port: 8899,
        }));
        snapshot.apply(DiscoveryEvent::StatusChanged(DiscoveryStatus::Active));
        let ann = DiscoveryAnnouncement {
            protocol_version: ProtocolVersion::CURRENT,
            device_id: DeviceId::new("android-1").unwrap(),
            device_name: "Pixel 9".into(),
            device_kind: DeviceKind::AndroidPhone,
            listen_port: 8899,
            capabilities: PeerCapabilities::AUDIO_SEND.with(PeerCapabilities::VIDEO_SEND),
            transport_hint: TransportHint::Wifi,
        };
        snapshot.apply(DiscoveryEvent::PeerSeen(DiscoveredPeer::from_announcement(
            &ann,
            IpAddr::V4(Ipv4Addr::new(192, 168, 50, 99)),
            Some(14),
            100,
        )));

        let bridge = DiscoveryBridge {
            local_device_id: DeviceId::new("win-test").unwrap(),
            local_device_name: "Test PC".into(),
            service_port: 8899,
            snapshot,
            adapter: None,
            pending_events: Vec::new(),
            last_endpoint_check: std::time::Instant::now(),
        };
        let mut ui = MediaUiState::default();
        bridge.project_into(&mut ui, &[]);

        assert_eq!(ui.local_ip_text.as_deref(), Some("192.168.50.12"));
        assert_eq!(ui.local_port, 8899);
        assert!(!ui.is_scanning);
        assert!(!ui.all_discovered_already_added);
        assert_eq!(ui.discovered_devices.len(), 1);
        assert_eq!(ui.discovered_devices[0].address, "192.168.50.99:8899");
        assert_eq!(ui.discovered_devices[0].latency_ms, Some(14));
        assert!(ui.discovered_devices[0].compatible);
        assert!(ui.discovered_devices[0].has_camera);

        // Pre-filtering excludes already-added devices BEFORE exposing them to UI.
        let excluded = vec!["android-1".to_string()];
        bridge.project_into(&mut ui, &excluded);
        assert!(ui.discovered_devices.is_empty());
        assert!(ui.all_discovered_already_added);
        // Live peer remains intact internally for paired-card metadata sync.
        assert_eq!(bridge.live_peers().len(), 1);

        // Removing the device immediately restores it into the pre-filtered discovery list.
        bridge.project_into(&mut ui, &[]);
        assert_eq!(ui.discovered_devices.len(), 1);
        assert!(!ui.all_discovered_already_added);
    }
}
