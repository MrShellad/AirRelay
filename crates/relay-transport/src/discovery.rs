//! Standard mDNS-SD (`_airrelay._udp.local.`) LAN discovery adapter implementing `DiscoveryPort`.
//!
//! Uses the mature `mdns-sd` crate (RFC 6762 / RFC 6763) for multicast socket sharing
//! (`SO_REUSEADDR` on UDP 5353), automatic NIC address advertisement, TTL expiry, and
//! Goodbye handling, so multiple instances on the same host can discover each other cleanly.
//!
//! Queue capacities and overflow policies:
//! - Command queue (`CMD_QUEUE_CAPACITY = 16`): bounded `sync_channel`; returns
//!   `TransportDiscoveryError::CommandQueueFull` when saturated instead of blocking UI.
//! - Event queue (`EVENT_QUEUE_CAPACITY = 128`): bounded `sync_channel`; when full,
//!   drops the incoming event and increments `dropped_events` rather than stalling mDNS recv.

use std::{
    collections::HashMap,
    fmt,
    net::IpAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use relay_core::discovery::{DiscoveredPeer, DiscoveryEvent, DiscoveryPort, DiscoveryStatus};
use relay_protocol::{
    ProtocolVersion,
    discovery::{
        DeviceId, DeviceKind, DiscoveryAnnouncement, MDNS_SERVICE_TYPE, PeerCapabilities,
        TransportHint,
    },
};

pub use crate::net_info::{
    detect_local_endpoint, detect_local_ipv4, detect_local_transport_hint,
    pick_available_service_port,
};

const CMD_QUEUE_CAPACITY: usize = 16;
const EVENT_QUEUE_CAPACITY: usize = 128;
const BROWSE_POLL_TIMEOUT: Duration = Duration::from_millis(80);

/// Errors returned by the mDNS-SD LAN discovery adapter.
#[derive(Debug)]
pub enum TransportDiscoveryError {
    MdnsDaemon(String),
    CommandQueueFull,
    WorkerStopped,
}

impl fmt::Display for TransportDiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MdnsDaemon(detail) => write!(f, "局域网 mDNS 发现服务初始化失败：{detail}"),
            Self::CommandQueueFull => write!(f, "局域网扫描请求队列已满，请稍后重试"),
            Self::WorkerStopped => write!(f, "局域网发现服务已停止"),
        }
    }
}

impl std::error::Error for TransportDiscoveryError {}

/// Configuration for `LanDiscoveryService`.
#[derive(Clone, Debug)]
pub struct LanDiscoveryConfig {
    pub local_device_id: DeviceId,
    pub local_device_name: String,
    pub local_device_kind: DeviceKind,
    pub service_port: u16,
    pub capabilities: PeerCapabilities,
    pub transport_hint: TransportHint,
    pub scan_duration: Duration,
}

impl LanDiscoveryConfig {
    pub fn for_windows_desktop(
        local_device_id: DeviceId,
        local_device_name: impl Into<String>,
        service_port: u16,
    ) -> Self {
        Self {
            local_device_id,
            local_device_name: local_device_name.into(),
            local_device_kind: DeviceKind::WindowsDesktop,
            service_port,
            capabilities: PeerCapabilities::AUDIO_SEND
                .with(PeerCapabilities::AUDIO_RECV)
                .with(PeerCapabilities::VIDEO_RECV),
            transport_hint: detect_local_transport_hint(),
            scan_duration: Duration::from_millis(1500),
        }
    }
}

enum WorkerCommand {
    TriggerScan,
    Stop,
}

/// Active mDNS-SD LAN discovery handle running on a dedicated non-UI background thread.
pub struct LanDiscoveryService {
    cmd_tx: SyncSender<WorkerCommand>,
    event_rx: Mutex<Receiver<DiscoveryEvent>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    dropped_events: Arc<AtomicU64>,
}

impl LanDiscoveryService {
    /// Starts the `mdns-sd` daemon, registers this host's AirRelay service, and begins browsing.
    pub fn start(config: LanDiscoveryConfig) -> Result<Self, TransportDiscoveryError> {
        let daemon = ServiceDaemon::new()
            .map_err(|err| TransportDiscoveryError::MdnsDaemon(err.to_string()))?;

        let announcement = DiscoveryAnnouncement {
            protocol_version: ProtocolVersion::CURRENT,
            device_id: config.local_device_id.clone(),
            device_name: config.local_device_name.clone(),
            device_kind: config.local_device_kind,
            listen_port: config.service_port,
            capabilities: config.capabilities,
            transport_hint: config.transport_hint,
        };
        let txt_owned = announcement.to_txt_records();
        let txt_refs: Vec<(&str, &str)> = txt_owned.iter().map(|(k, v)| (*k, v.as_str())).collect();

        let host_label = sanitize_mdns_label(config.local_device_id.as_str());
        let host_name = format!("{host_label}.local.");
        let service_info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            config.local_device_id.as_str(),
            &host_name,
            (),
            config.service_port,
            txt_refs.as_slice(),
        )
        .map_err(|err| TransportDiscoveryError::MdnsDaemon(err.to_string()))?
        .enable_addr_auto();
        let my_fullname = service_info.get_fullname().to_string();

        daemon
            .register(service_info)
            .map_err(|err| TransportDiscoveryError::MdnsDaemon(err.to_string()))?;

        let browse_rx = daemon
            .browse(MDNS_SERVICE_TYPE)
            .map_err(|err| TransportDiscoveryError::MdnsDaemon(err.to_string()))?;

        let (cmd_tx, cmd_rx) = mpsc::sync_channel(CMD_QUEUE_CAPACITY);
        let (event_tx, event_rx) = mpsc::sync_channel(EVENT_QUEUE_CAPACITY);
        let dropped_events = Arc::new(AtomicU64::new(0));
        let dropped_for_worker = Arc::clone(&dropped_events);

        let handle = thread::Builder::new()
            .name("airrelay-mdns-discovery".into())
            .spawn(move || {
                run_worker(
                    daemon,
                    browse_rx,
                    my_fullname,
                    config,
                    cmd_rx,
                    event_tx,
                    dropped_for_worker,
                );
            })
            .map_err(|err| TransportDiscoveryError::MdnsDaemon(err.to_string()))?;

        Ok(Self {
            cmd_tx,
            event_rx: Mutex::new(event_rx),
            worker: Mutex::new(Some(handle)),
            dropped_events,
        })
    }

    pub fn dropped_event_count(&self) -> u64 {
        self.dropped_events.load(Ordering::Relaxed)
    }
}

impl DiscoveryPort for LanDiscoveryService {
    type Error = TransportDiscoveryError;

    fn trigger_scan(&self) -> Result<(), Self::Error> {
        match self.cmd_tx.try_send(WorkerCommand::TriggerScan) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(TransportDiscoveryError::CommandQueueFull),
            Err(TrySendError::Disconnected(_)) => Err(TransportDiscoveryError::WorkerStopped),
        }
    }

    fn poll_events(&self, out: &mut Vec<DiscoveryEvent>) {
        if let Ok(rx) = self.event_rx.lock() {
            while let Ok(event) = rx.try_recv() {
                out.push(event);
            }
        }
    }

    fn stop(&self) {
        let _ = self.cmd_tx.try_send(WorkerCommand::Stop);
        if let Ok(mut guard) = self.worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for LanDiscoveryService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_worker(
    daemon: ServiceDaemon,
    mut browse_rx: mdns_sd::Receiver<ServiceEvent>,
    my_fullname: String,
    config: LanDiscoveryConfig,
    cmd_rx: Receiver<WorkerCommand>,
    event_tx: SyncSender<DiscoveryEvent>,
    dropped_events: Arc<AtomicU64>,
) {
    let epoch = Instant::now();
    let mut fullname_to_id: HashMap<String, DeviceId> = HashMap::new();
    let mut last_endpoint = detect_local_endpoint(config.service_port);

    emit_event(
        &event_tx,
        &dropped_events,
        DiscoveryEvent::LocalEndpointUpdated(last_endpoint),
    );
    emit_event(
        &event_tx,
        &dropped_events,
        DiscoveryEvent::StatusChanged(DiscoveryStatus::Scanning),
    );

    let mut scan_deadline: Option<Instant> = Some(Instant::now() + config.scan_duration);

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                WorkerCommand::TriggerScan => {
                    let endpoint = detect_local_endpoint(config.service_port);
                    if endpoint != last_endpoint {
                        last_endpoint = endpoint;
                        emit_event(
                            &event_tx,
                            &dropped_events,
                            DiscoveryEvent::LocalEndpointUpdated(endpoint),
                        );
                    }
                    emit_event(
                        &event_tx,
                        &dropped_events,
                        DiscoveryEvent::StatusChanged(DiscoveryStatus::Scanning),
                    );
                    let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
                    if let Ok(new_rx) = daemon.browse(MDNS_SERVICE_TYPE) {
                        browse_rx = new_rx;
                    }
                    scan_deadline = Some(Instant::now() + config.scan_duration);
                }
                WorkerCommand::Stop => {
                    let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
                    if let Ok(unreg_rx) = daemon.unregister(&my_fullname) {
                        let _ = unreg_rx.recv_timeout(Duration::from_millis(200));
                    }
                    let _ = daemon.shutdown();
                    return;
                }
            }
        }

        if let Ok(event) = browse_rx.recv_timeout(BROWSE_POLL_TIMEOUT) {
            match event {
                ServiceEvent::ServiceResolved(info) => {
                    handle_resolved(
                        &info,
                        &config.local_device_id,
                        epoch,
                        &mut fullname_to_id,
                        &event_tx,
                        &dropped_events,
                    );
                }
                ServiceEvent::ServiceRemoved(_, fullname) => {
                    if let Some(device_id) = fullname_to_id.remove(&fullname) {
                        emit_event(
                            &event_tx,
                            &dropped_events,
                            DiscoveryEvent::PeerLost { device_id },
                        );
                    }
                }
                _ => {}
            }
        }

        if let Some(deadline) = scan_deadline
            && Instant::now() >= deadline
        {
            scan_deadline = None;
            emit_event(&event_tx, &dropped_events, DiscoveryEvent::ScanCompleted);
        }
    }
}

fn handle_resolved(
    info: &ServiceInfo,
    local_device_id: &DeviceId,
    epoch: Instant,
    fullname_to_id: &mut HashMap<String, DeviceId>,
    event_tx: &SyncSender<DiscoveryEvent>,
    dropped_events: &Arc<AtomicU64>,
) {
    let props = info.get_properties();
    let pairs: Vec<(&str, &str)> = props.iter().map(|p| (p.key(), p.val_str())).collect();
    let Ok(announcement) = DiscoveryAnnouncement::from_txt_records(info.get_port(), pairs) else {
        return;
    };
    if &announcement.device_id == local_device_id {
        return;
    }

    let Some(ip) = pick_preferred_ip(info) else {
        return;
    };

    let now_ms = u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
    fullname_to_id.insert(
        info.get_fullname().to_string(),
        announcement.device_id.clone(),
    );
    let peer = DiscoveredPeer::from_announcement(&announcement, ip, None, now_ms);
    emit_event(event_tx, dropped_events, DiscoveryEvent::PeerSeen(peer));
}

fn pick_preferred_ip(info: &ServiceInfo) -> Option<IpAddr> {
    if let Some(v4) = info
        .get_addresses_v4()
        .into_iter()
        .find(|ip| !ip.is_loopback() && !ip.is_unspecified())
    {
        return Some(IpAddr::V4(*v4));
    }
    // Fall back to a routable global or ULA IPv6 address (skipping bare fe80:: link-local
    // addresses that cannot be connected without an OS interface scope_id).
    info.get_addresses().iter().copied().find(|ip| match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_unspecified(),
        IpAddr::V6(v6) => crate::dual_stack::is_routable_ipv6(*v6),
    })
}

fn sanitize_mdns_label(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(48)
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "airrelay-host".into()
    } else {
        trimmed.to_string()
    }
}

fn emit_event(
    tx: &SyncSender<DiscoveryEvent>,
    dropped_events: &Arc<AtomicU64>,
    event: DiscoveryEvent,
) {
    if tx.try_send(event).is_err() {
        dropped_events.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use relay_core::discovery::{DiscoveryPort, DiscoverySnapshot};
    use relay_protocol::discovery::{DeviceId, DeviceKind, PeerCapabilities, TransportHint};

    use super::{LanDiscoveryConfig, LanDiscoveryService, pick_available_service_port};

    #[test]
    fn two_mdns_instances_on_same_host_discover_each_other_and_handle_stop() {
        let port_a = pick_available_service_port(18899);
        let port_b = pick_available_service_port(port_a.saturating_add(1));

        let peer_a = LanDiscoveryService::start(LanDiscoveryConfig {
            local_device_id: DeviceId::new(format!("test-win-a-{}", std::process::id())).unwrap(),
            local_device_name: "AirRelay Peer A".into(),
            local_device_kind: DeviceKind::WindowsDesktop,
            service_port: port_a,
            capabilities: PeerCapabilities::AUDIO_SEND.with(PeerCapabilities::VIDEO_SEND),
            transport_hint: TransportHint::Wifi,
            scan_duration: Duration::from_millis(400),
        })
        .expect("peer A mDNS discovery should start");

        let peer_b_id = format!("test-phone-b-{}", std::process::id());
        let peer_b = LanDiscoveryService::start(LanDiscoveryConfig {
            local_device_id: DeviceId::new(peer_b_id.clone()).unwrap(),
            local_device_name: "AirRelay Peer B".into(),
            local_device_kind: DeviceKind::AndroidPhone,
            service_port: port_b,
            capabilities: PeerCapabilities::AUDIO_SEND.with(PeerCapabilities::VIDEO_SEND),
            transport_hint: TransportHint::Wifi,
            scan_duration: Duration::from_millis(400),
        })
        .expect("peer B mDNS discovery should start");

        let mut snapshot = DiscoverySnapshot::default();
        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            peer_a.poll_events(&mut events);
            for event in events.drain(..) {
                snapshot.apply(event);
            }
            if snapshot
                .peers
                .iter()
                .any(|p| p.device_id.as_str() == peer_b_id)
            {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }

        let found = snapshot
            .peers
            .iter()
            .find(|p| p.device_id.as_str() == peer_b_id)
            .expect("peer A should discover peer B via standard mDNS-SD");
        assert_eq!(found.name, "AirRelay Peer B");
        assert_eq!(found.address.port(), port_b);
        assert!(found.compatible);

        peer_b.stop();
        peer_a.stop();
        assert_eq!(peer_a.dropped_event_count(), 0);
    }
}
