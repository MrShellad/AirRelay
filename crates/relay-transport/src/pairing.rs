//! Pairing adapters implementing `relay-core` ports:
//! 1. `SystemPairingCodeGenerator` (`rand` OS CSPRNG)
//! 2. `LanPairingTransport` (lightweight TCP + `serde_json` signaling between LAN peers)
//!
//! Queue capacities and overflow policies:
//! - Outbound command queue (`CMD_QUEUE_CAPACITY = 32`): bounded `sync_channel`; returns
//!   `PairingTransportError::CommandQueueFull` when saturated instead of blocking UI.
//! - Inbound event queue (`EVENT_QUEUE_CAPACITY = 64`): bounded `sync_channel`; drops on full
//!   and increments `dropped_events` rather than stalling the listener thread.

use std::{
    fmt,
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use rand::Rng;
use relay_core::pairing::{
    PairingCodeGenerator, PairingTarget, PairingTransportEvent, PairingTransportPort,
};
use relay_protocol::{
    ProtocolVersion,
    discovery::{DEFAULT_SERVICE_PORT, DeviceId, DeviceKind},
    pairing::{PairingCode, PairingId, PairingSignal, PeerFingerprint},
};

const CMD_QUEUE_CAPACITY: usize = 32;
const EVENT_QUEUE_CAPACITY: usize = 64;
const MAX_SIGNAL_BYTES: u64 = 4096;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_SLEEP: Duration = Duration::from_millis(35);
const REBIND_BACKOFF: Duration = Duration::from_secs(1);
/// If a 35 ms `POLL_SLEEP` spans more than this much wall-clock time, the OS suspended the
/// process (e.g. iOS/iPadOS background freeze or device sleep) and may have reclaimed the
/// listening BSD socket (`SO_DEFUNCT`), so we proactively re-bind the listener.
const SUSPEND_DETECT_THRESHOLD: Duration = Duration::from_secs(5);

/// Platform adapter generating uniform, unpredictable 6-digit numeric comparison codes.
#[derive(Default)]
pub struct SystemPairingCodeGenerator;

impl SystemPairingCodeGenerator {
    pub fn new() -> Self {
        Self
    }
}

impl PairingCodeGenerator for SystemPairingCodeGenerator {
    fn next_pairing_id(&mut self) -> PairingId {
        let mut rng = rand::rng();
        loop {
            // Keep within positive 63-bit range so signed-64 JSON/JNI/SQLite consumers never overflow.
            let id: u64 = rng.random::<u64>() & (i64::MAX as u64);
            if id != 0 {
                return PairingId(id);
            }
        }
    }

    fn generate_code(&mut self) -> PairingCode {
        let value = rand::rng().random_range(0..=PairingCode::MAX_VALUE);
        PairingCode::from_digits(value).expect("random_range is bounded by PairingCode::MAX_VALUE")
    }
}

/// Errors returned by `LanPairingTransport`.
#[derive(Debug)]
pub enum PairingTransportError {
    BindFailed(io::Error),
    CommandQueueFull,
    WorkerStopped,
}

impl fmt::Display for PairingTransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BindFailed(err) => write!(f, "无法绑定本地配对监听端口：{err}"),
            Self::CommandQueueFull => write!(f, "配对发送队列已满，请稍后重试"),
            Self::WorkerStopped => write!(f, "配对监听服务已停止"),
        }
    }
}

impl std::error::Error for PairingTransportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::BindFailed(err) => Some(err),
            Self::CommandQueueFull | Self::WorkerStopped => None,
        }
    }
}

enum OutboundCommand {
    Send {
        target_addr: SocketAddr,
        signal: PairingSignal,
    },
    RebindListener,
    Stop,
}

#[derive(Clone, Copy)]
enum ListenerBindMode {
    DualStack(u16),
    #[cfg(test)]
    Loopback(u16),
}

impl ListenerBindMode {
    fn bind(self) -> io::Result<TcpListener> {
        let listener = match self {
            Self::DualStack(port) => crate::dual_stack::bind_dual_stack_tcp(port)?,
            #[cfg(test)]
            Self::Loopback(port) => TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))?,
        };
        listener.set_nonblocking(true)?;
        Ok(listener)
    }
}

/// Lightweight LAN TCP signaling listener & sender for two-sided pairing confirmation.
pub struct LanPairingTransport {
    listen_addr: SocketAddr,
    cmd_tx: SyncSender<OutboundCommand>,
    event_rx: Mutex<Receiver<PairingTransportEvent>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    dropped_events: Arc<AtomicU64>,
}

impl LanPairingTransport {
    /// Binds a persistent TCP listener starting at `preferred_port` (falling back across
    /// `preferred_port..preferred_port+32` and then ephemeral port 0) so multiple local
    /// windows never collide and each advertises its exact bound port via mDNS.
    pub fn bind_available(preferred_port: u16) -> Result<Self, PairingTransportError> {
        let start = if preferred_port == 0 {
            DEFAULT_SERVICE_PORT
        } else {
            preferred_port
        };
        let mut listener = None;
        for offset in 0..32u16 {
            let candidate = start.saturating_add(offset);
            if candidate > 0
                && let Ok(bound) = crate::dual_stack::bind_dual_stack_tcp(candidate)
            {
                listener = Some(bound);
                break;
            }
        }
        let listener = match listener {
            Some(bound) => bound,
            None => crate::dual_stack::bind_dual_stack_tcp(0)
                .map_err(PairingTransportError::BindFailed)?,
        };
        let listen_port = listener
            .local_addr()
            .map_err(PairingTransportError::BindFailed)?
            .port();
        Self::from_listener(listener, ListenerBindMode::DualStack(listen_port))
    }

    #[cfg(test)]
    fn bind_loopback() -> Result<Self, PairingTransportError> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .map_err(PairingTransportError::BindFailed)?;
        let listen_port = listener
            .local_addr()
            .map_err(PairingTransportError::BindFailed)?
            .port();
        Self::from_listener(listener, ListenerBindMode::Loopback(listen_port))
    }

    fn from_listener(
        listener: TcpListener,
        bind_mode: ListenerBindMode,
    ) -> Result<Self, PairingTransportError> {
        let listen_addr = listener
            .local_addr()
            .map_err(PairingTransportError::BindFailed)?;
        listener
            .set_nonblocking(true)
            .map_err(PairingTransportError::BindFailed)?;

        let (cmd_tx, cmd_rx) = mpsc::sync_channel(CMD_QUEUE_CAPACITY);
        let (event_tx, event_rx) = mpsc::sync_channel(EVENT_QUEUE_CAPACITY);
        let dropped_events = Arc::new(AtomicU64::new(0));
        let dropped_for_worker = Arc::clone(&dropped_events);

        let handle = thread::Builder::new()
            .name("airrelay-pairing-signal".into())
            .spawn(move || {
                run_worker(listener, bind_mode, cmd_rx, event_tx, dropped_for_worker);
            })
            .map_err(PairingTransportError::BindFailed)?;

        Ok(Self {
            listen_addr,
            cmd_tx,
            event_rx: Mutex::new(event_rx),
            worker: Mutex::new(Some(handle)),
            dropped_events,
        })
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_addr.port()
    }

    pub fn listen_addr(&self) -> SocketAddr {
        self.listen_addr
    }

    pub fn dropped_event_count(&self) -> u64 {
        self.dropped_events.load(Ordering::Relaxed)
    }

    /// Requests the worker thread to drop and re-bind the listening TCP socket on the same port.
    /// Useful after mobile foreground resume or network interface changes.
    pub fn rebind_listener(&self) {
        let _ = self.cmd_tx.try_send(OutboundCommand::RebindListener);
    }
}

impl PairingTransportPort for LanPairingTransport {
    type Error = PairingTransportError;

    fn send_signal(
        &self,
        target_addr: SocketAddr,
        signal: PairingSignal,
    ) -> Result<(), Self::Error> {
        match self.cmd_tx.try_send(OutboundCommand::Send {
            target_addr,
            signal,
        }) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(PairingTransportError::CommandQueueFull),
            Err(TrySendError::Disconnected(_)) => Err(PairingTransportError::WorkerStopped),
        }
    }

    fn poll_events(&self, out: &mut Vec<PairingTransportEvent>) {
        if let Ok(rx) = self.event_rx.lock() {
            while let Ok(event) = rx.try_recv() {
                out.push(event);
            }
        }
    }

    fn stop(&self) {
        let _ = self.cmd_tx.try_send(OutboundCommand::Stop);
        if let Ok(mut guard) = self.worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for LanPairingTransport {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_worker(
    initial_listener: TcpListener,
    bind_mode: ListenerBindMode,
    cmd_rx: Receiver<OutboundCommand>,
    event_tx: SyncSender<PairingTransportEvent>,
    dropped_events: Arc<AtomicU64>,
) {
    let mut listener: Option<TcpListener> = Some(initial_listener);
    let mut last_rebind_attempt: Option<Instant> = None;

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                OutboundCommand::Send {
                    target_addr,
                    signal,
                } => {
                    let pairing_id = signal_pairing_id(&signal);
                    if let Err(err) = write_signal(target_addr, &signal)
                        && let Some(pairing_id) = pairing_id
                    {
                        emit_event(
                            &event_tx,
                            &dropped_events,
                            PairingTransportEvent::DeliveryFailed {
                                pairing_id,
                                reason: format!("无法连接 {target_addr}（{err}）"),
                            },
                        );
                    }
                }
                OutboundCommand::RebindListener => {
                    listener = None;
                    last_rebind_attempt = None;
                }
                OutboundCommand::Stop => return,
            }
        }

        if listener.is_none() && last_rebind_attempt.is_none_or(|ts| ts.elapsed() >= REBIND_BACKOFF)
        {
            last_rebind_attempt = Some(Instant::now());
            if let Ok(rebound) = bind_mode.bind() {
                listener = Some(rebound);
            }
        }

        let mut accepted_any = false;
        let mut listener_failed = false;
        if let Some(active_listener) = listener.as_ref() {
            loop {
                match active_listener.accept() {
                    Ok((stream, peer_addr)) => {
                        accepted_any = true;
                        if let Some(event) = read_signal(stream, peer_addr) {
                            emit_event(&event_tx, &dropped_events, event);
                        }
                    }
                    Err(err)
                        if matches!(
                            err.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) =>
                    {
                        break;
                    }
                    Err(_) => {
                        // Mobile OSes (notably iOS/iPadOS XNU) reclaim listening BSD sockets
                        // during background suspension (`SO_DEFUNCT` -> ECONNABORTED/EINVAL/EBADF).
                        // Drop the dead listener so the worker re-binds the same port.
                        listener_failed = true;
                        break;
                    }
                }
            }
        }
        if listener_failed {
            listener = None;
            last_rebind_attempt = None;
            continue;
        }

        if !accepted_any {
            let sleep_started = SystemTime::now();
            thread::sleep(POLL_SLEEP);
            if sleep_started
                .elapsed()
                .is_ok_and(|elapsed| elapsed >= SUSPEND_DETECT_THRESHOLD)
            {
                listener = None;
                last_rebind_attempt = None;
            }
        }
    }
}

fn write_signal(target_addr: SocketAddr, signal: &PairingSignal) -> io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&target_addr, IO_TIMEOUT)?;
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut payload = serde_json::to_string(signal)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    payload.push('\n');
    stream.write_all(payload.as_bytes())?;
    stream.flush()
}

fn read_signal(stream: TcpStream, peer_addr: SocketAddr) -> Option<PairingTransportEvent> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let mut line = String::new();
    let mut reader = BufReader::new(stream.take(MAX_SIGNAL_BYTES));
    reader.read_line(&mut line).ok()?;
    let signal: PairingSignal = serde_json::from_str(line.trim()).ok()?;

    match signal {
        PairingSignal::Request {
            protocol_major,
            protocol_minor,
            pairing_id,
            initiator_id,
            initiator_name,
            initiator_kind,
            initiator_service_port,
            transport_badge,
            has_camera,
            code_digits,
        } => {
            let version = ProtocolVersion {
                major: protocol_major,
                minor: protocol_minor,
            };
            if !ProtocolVersion::CURRENT.is_compatible_with(version) || initiator_service_port == 0
            {
                return None;
            }
            let device_id = DeviceId::new(initiator_id).ok()?;
            let code = PairingCode::from_digits(code_digits).ok()?;
            let callback_addr = SocketAddr::new(
                crate::dual_stack::normalize_peer_ip(peer_addr.ip()),
                initiator_service_port,
            );
            Some(PairingTransportEvent::IncomingRequest {
                pairing_id: PairingId(pairing_id),
                target: PairingTarget {
                    device_id,
                    device_name: initiator_name,
                    device_kind: DeviceKind::from_txt_value(&initiator_kind),
                    address: callback_addr.to_string(),
                    transport_badge,
                    has_camera,
                },
                code,
            })
        }
        PairingSignal::Decision {
            pairing_id,
            sender_id,
            sender_name,
            sender_kind,
            sender_transport_badge,
            accepted,
            fingerprint,
        } => {
            let parsed_fp = fingerprint.and_then(|raw| PeerFingerprint::new(raw).ok());
            let parsed_sender = DeviceId::new(sender_id).ok();
            Some(PairingTransportEvent::RemoteDecision {
                pairing_id: PairingId(pairing_id),
                sender_id: parsed_sender,
                sender_name,
                sender_kind: DeviceKind::from_txt_value(&sender_kind),
                sender_transport_badge,
                accepted,
                fingerprint: parsed_fp,
            })
        }
        PairingSignal::Unpaired { sender_id } => {
            let device_id = DeviceId::new(sender_id).ok()?;
            Some(PairingTransportEvent::RemoteUnpaired { device_id })
        }
    }
}

fn signal_pairing_id(signal: &PairingSignal) -> Option<PairingId> {
    match signal {
        PairingSignal::Request { pairing_id, .. } | PairingSignal::Decision { pairing_id, .. } => {
            Some(PairingId(*pairing_id))
        }
        PairingSignal::Unpaired { .. } => None,
    }
}

fn emit_event(
    tx: &SyncSender<PairingTransportEvent>,
    dropped_events: &Arc<AtomicU64>,
    event: PairingTransportEvent,
) {
    if tx.try_send(event).is_err() {
        dropped_events.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        thread,
        time::{Duration, Instant},
    };

    use relay_core::pairing::{PairingCodeGenerator, PairingTransportEvent, PairingTransportPort};
    use relay_protocol::{
        ProtocolVersion,
        pairing::{PairingId, PairingSignal},
    };

    use super::{LanPairingTransport, SystemPairingCodeGenerator};

    #[test]
    fn generates_valid_six_digit_codes_and_unique_ids() {
        let mut generator = SystemPairingCodeGenerator::new();
        let mut ids = HashSet::new();
        let mut codes = HashSet::new();

        for _ in 0..32 {
            let id = generator.next_pairing_id();
            assert_ne!(id.0, 0);
            assert!(ids.insert(id));

            let code = generator.generate_code();
            let grouped = code.display_grouped();
            assert_eq!(grouped.len(), 7);
            assert_eq!(grouped.as_bytes()[3], b' ');
            codes.insert(grouped);
        }

        assert!(codes.len() > 1);
    }

    #[test]
    fn two_peers_exchange_pairing_request_and_decision_over_lan_tcp() {
        let peer_a = LanPairingTransport::bind_loopback().expect("peer A listener");
        let peer_b = LanPairingTransport::bind_loopback().expect("peer B listener");

        peer_a
            .send_signal(
                peer_b.listen_addr(),
                PairingSignal::Request {
                    protocol_major: ProtocolVersion::CURRENT.major,
                    protocol_minor: ProtocolVersion::CURRENT.minor,
                    pairing_id: 777,
                    initiator_id: "win-a".into(),
                    initiator_name: "Window A".into(),
                    initiator_kind: "windows".into(),
                    initiator_service_port: peer_a.listen_port(),
                    transport_badge: "有线局域网".into(),
                    has_camera: false,
                    code_digits: 107,
                },
            )
            .unwrap();

        let mut b_events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && b_events.is_empty() {
            peer_b.poll_events(&mut b_events);
            thread::sleep(Duration::from_millis(20));
        }

        assert_eq!(b_events.len(), 1);
        let callback_addr = match &b_events[0] {
            PairingTransportEvent::IncomingRequest {
                pairing_id,
                target,
                code,
            } => {
                assert_eq!(*pairing_id, PairingId(777));
                assert_eq!(target.device_name, "Window A");
                assert_eq!(code.display_grouped(), "000 107");
                target.address.parse().unwrap()
            }
            other => panic!("unexpected event on B: {other:?}"),
        };

        // Peer B accepts and sends decision back to Peer A's advertised service port.
        peer_b
            .send_signal(
                callback_addr,
                PairingSignal::Decision {
                    pairing_id: 777,
                    sender_id: "win-b".into(),
                    sender_name: Some("Window B".into()),
                    sender_kind: "windows".into(),
                    sender_transport_badge: Some("有线局域网".into()),
                    accepted: true,
                    fingerprint: Some("fp-win-b".into()),
                },
            )
            .unwrap();

        let mut a_events = Vec::new();
        let a_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < a_deadline && a_events.is_empty() {
            peer_a.poll_events(&mut a_events);
            thread::sleep(Duration::from_millis(20));
        }

        assert_eq!(a_events.len(), 1);
        assert!(matches!(
            &a_events[0],
            PairingTransportEvent::RemoteDecision {
                pairing_id: PairingId(777),
                sender_id: Some(_),
                sender_name: Some(_),
                sender_kind: relay_protocol::discovery::DeviceKind::WindowsDesktop,
                sender_transport_badge: Some(_),
                accepted: true,
                fingerprint: Some(_),
            }
        ));

        peer_a.stop();
        peer_b.stop();
        assert_eq!(peer_a.dropped_event_count(), 0);
        assert_eq!(peer_b.dropped_event_count(), 0);
    }

    #[test]
    fn rebind_listener_recovers_same_port_for_incoming_pairing_requests() {
        let peer_a = LanPairingTransport::bind_loopback().expect("peer A listener");
        let peer_b = LanPairingTransport::bind_loopback().expect("peer B listener");
        let original_addr = peer_b.listen_addr();

        peer_b.rebind_listener();
        // Give the worker one poll cycle to drop and re-bind the same port.
        thread::sleep(Duration::from_millis(80));

        peer_a
            .send_signal(
                original_addr,
                PairingSignal::Request {
                    protocol_major: ProtocolVersion::CURRENT.major,
                    protocol_minor: ProtocolVersion::CURRENT.minor,
                    pairing_id: 999,
                    initiator_id: "android-a".into(),
                    initiator_name: "Pixel".into(),
                    initiator_kind: "android".into(),
                    initiator_service_port: peer_a.listen_port(),
                    transport_badge: "局域网".into(),
                    has_camera: true,
                    code_digits: 654_321,
                },
            )
            .unwrap();

        let mut b_events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && b_events.is_empty() {
            peer_b.poll_events(&mut b_events);
            thread::sleep(Duration::from_millis(20));
        }

        assert_eq!(b_events.len(), 1);
        assert!(matches!(
            &b_events[0],
            PairingTransportEvent::IncomingRequest {
                pairing_id: PairingId(999),
                ..
            }
        ));

        peer_a.stop();
        peer_b.stop();
    }
}
