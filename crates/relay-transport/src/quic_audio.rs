//! Encrypted real-time audio streaming over QUIC Datagrams (`quinn` + `rustls` TLS 1.3).
//!
//! Runs a dedicated current-thread Tokio runtime on a background OS thread so neither
//! GPUI rendering nor WASAPI real-time audio callbacks ever block on async network I/O.
//!
//! Queue capacities and overflow policies:
//! - Telemetry queue (`TELEMETRY_QUEUE_CAPACITY = 64`): bounded `sync_channel`; drops on
//!   saturation and increments `dropped_telemetry` rather than stalling QUIC datagram recv.
//! - Outbound command channel (`CMD_QUEUE_CAPACITY = 16`): bounded Tokio `mpsc`.

use std::{
    collections::{HashMap, HashSet},
    fmt,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use bytes::Bytes;
use quinn::{ClientConfig, Endpoint, ServerConfig, TransportConfig};
use relay_core::audio::{
    AudioConnectionStatus, AudioFrame, AudioJitterBuffer, AudioMetrics, AudioPlaybackSink,
    AudioTelemetryUpdate, compute_stereo_levels,
};
use relay_protocol::{
    PROTOCOL_MAJOR, SessionId, StreamId,
    control::{MAX_CONTROL_PACKET_BYTES, RemoteControlPacket},
    discovery::DeviceId,
    media::{
        AudioCodec, AudioDatagram, AudioDatagramHeader, AudioSessionAck, AudioSessionHello,
        DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE_HZ, HIRES_PCM24_BITRATE_BPS, PCM_FRAME_DURATION_MS,
        PlainAudioPacket, PlainPingPacket, PlainPongPacket, decode_pcm_i16_to_f32,
        decode_pcm_i24_to_f32, encode_pcm_f32_to_i16, encode_pcm_f32_to_i24, plain_udp_port_for,
    },
};

use crate::opus_codec::{DEFAULT_OPUS_BITRATE_BPS, OpusAudioDecoder, OpusAudioEncoder};
use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
};
use tokio::{net::UdpSocket as TokioUdpSocket, sync::mpsc as tokio_mpsc};

const CMD_QUEUE_CAPACITY: usize = 32;
const TELEMETRY_QUEUE_CAPACITY: usize = 64;
const CONTROL_QUEUE_CAPACITY: usize = 32;
const JITTER_BUFFER_MAX_FRAMES: usize = 16;
const TELEMETRY_INTERVAL: Duration = Duration::from_millis(50);
const HEARTBEAT_TELEMETRY_INTERVAL: Duration = Duration::from_millis(250);
const PLAIN_RTT_PING_INTERVAL: Duration = Duration::from_millis(500);
const PLAIN_DISCONNECT_MISSED_PONGS: u32 = 6;
const PLAIN_PEER_IDLE_EVICT: Duration = Duration::from_secs(30);
const AUTH_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PLC_CONCEAL_FRAMES: u32 = 3;
const RECONNECT_BASE_DELAY_MS: u64 = 500;
const RECONNECT_MAX_DELAY_MS: u64 = 4_000;

/// Errors returned by `QuinnAudioTransport`.
#[derive(Debug)]
pub enum QuicAudioError {
    TlsSetup(String),
    EndpointBind(String),
    CommandQueueFull,
    WorkerStopped,
}

impl fmt::Display for QuicAudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TlsSetup(msg) => write!(f, "QUIC TLS 证书初始化失败：{msg}"),
            Self::EndpointBind(msg) => write!(f, "无法绑定 QUIC 音频端口：{msg}"),
            Self::CommandQueueFull => write!(f, "音频控制队列已满，请稍后重试"),
            Self::WorkerStopped => write!(f, "QUIC 音频传输服务已停止"),
        }
    }
}

impl std::error::Error for QuicAudioError {}

/// Lock-free real-time streaming quality diagnostic counters for isolating distortion/clipping/PLC.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StreamDebugStats {
    pub tx_clipped_samples: u64,
    pub rx_clipped_samples: u64,
    pub decode_errors: u64,
    pub plc_frames: u64,
    pub out_of_order_drops: u64,
}

#[derive(Default)]
struct StreamDebugCounters {
    tx_clipped_samples: AtomicU64,
    rx_clipped_samples: AtomicU64,
    decode_errors: AtomicU64,
    plc_frames: AtomicU64,
    out_of_order_drops: AtomicU64,
}

impl StreamDebugCounters {
    fn snapshot(&self) -> StreamDebugStats {
        StreamDebugStats {
            tx_clipped_samples: self.tx_clipped_samples.load(Ordering::Relaxed),
            rx_clipped_samples: self.rx_clipped_samples.load(Ordering::Relaxed),
            decode_errors: self.decode_errors.load(Ordering::Relaxed),
            plc_frames: self.plc_frames.load(Ordering::Relaxed),
            out_of_order_drops: self.out_of_order_drops.load(Ordering::Relaxed),
        }
    }
}

/// Verified remote-control packet received over an authenticated QUIC bidirectional stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteControlInbound {
    pub peer_device_id: String,
    pub peer_addr: SocketAddr,
    pub packet: RemoteControlPacket,
}

enum AudioCommand {
    StartSending {
        target_addr: SocketAddr,
        frame_rx: Receiver<Vec<f32>>,
        stop_sender: Arc<AtomicBool>,
    },
    StopSending,
    StopSendingTo {
        target_addr: SocketAddr,
    },
    SendControl {
        target_addr: SocketAddr,
        packet: RemoteControlPacket,
    },
    Shutdown,
}

/// Active QUIC Datagram audio transport (server + client on the same UDP port).
///
/// Enforces M1 invariants:
/// - Default pure-Rust Opus low-delay encoding with PCM fallback and PLC on packet loss.
/// - Paired-peer allowlist verification on session handshake (`NFR-04`).
/// - Automatic exponential-backoff reconnection on transient network drop (`CON-04`).
/// - Reliable authenticated QUIC control streams isolated from 5 ms audio datagrams.
pub struct QuinnAudioTransport {
    local_addr: SocketAddr,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    target_bitrate_bps: Arc<AtomicU32>,
    encrypted_transport: Arc<AtomicBool>,
    cmd_tx: tokio_mpsc::Sender<AudioCommand>,
    telemetry_rx: Mutex<Receiver<AudioTelemetryUpdate>>,
    control_rx: Mutex<Receiver<RemoteControlInbound>>,
    active_senders: Mutex<HashMap<SocketAddr, Arc<AtomicBool>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    dropped_telemetry: Arc<AtomicU64>,
    dropped_control: Arc<AtomicU64>,
    debug_counters: Arc<StreamDebugCounters>,
}

impl QuinnAudioTransport {
    /// Starts a QUIC endpoint bound to UDP `0.0.0.0:<bind_port>` (use `0` for ephemeral port).
    pub fn start(
        bind_port: u16,
        local_device_id: DeviceId,
        allowed_peers: Vec<DeviceId>,
        playback_sink: Option<Arc<dyn AudioPlaybackSink>>,
    ) -> Result<Self, QuicAudioError> {
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), bind_port);
        Self::start_on(bind_addr, local_device_id, allowed_peers, playback_sink)
    }

    /// Starts a QUIC endpoint on an explicit `SocketAddr` (useful for loopback tests).
    pub fn start_on(
        bind_addr: SocketAddr,
        local_device_id: DeviceId,
        allowed_peers: Vec<DeviceId>,
        playback_sink: Option<Arc<dyn AudioPlaybackSink>>,
    ) -> Result<Self, QuicAudioError> {
        let (server_cfg, client_cfg) = build_quic_configs()?;
        let (cmd_tx, cmd_rx) = tokio_mpsc::channel(CMD_QUEUE_CAPACITY);
        let (telemetry_tx, telemetry_rx) = mpsc::sync_channel(TELEMETRY_QUEUE_CAPACITY);
        let (control_tx, control_rx) = mpsc::sync_channel(CONTROL_QUEUE_CAPACITY);
        let dropped_telemetry = Arc::new(AtomicU64::new(0));
        let dropped_for_worker = Arc::clone(&dropped_telemetry);
        let dropped_control = Arc::new(AtomicU64::new(0));
        let dropped_control_for_worker = Arc::clone(&dropped_control);
        let debug_counters = Arc::new(StreamDebugCounters::default());
        let debug_for_worker = Arc::clone(&debug_counters);
        let allowed_set: HashSet<String> = allowed_peers
            .into_iter()
            .map(|id| id.as_str().to_string())
            .collect();
        let allowed_peers = Arc::new(RwLock::new(allowed_set));
        let allowed_for_worker = Arc::clone(&allowed_peers);
        let target_bitrate_bps = Arc::new(AtomicU32::new(DEFAULT_OPUS_BITRATE_BPS as u32));
        let bitrate_for_worker = Arc::clone(&target_bitrate_bps);
        let encrypted_transport = Arc::new(AtomicBool::new(false));
        let encrypted_for_worker = Arc::clone(&encrypted_transport);
        let local_id_str = local_device_id.as_str().to_string();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<SocketAddr, String>>(1);

        let worker = thread::Builder::new()
            .name("airrelay-quic-audio".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = init_tx.send(Err(err.to_string()));
                        return;
                    }
                };
                rt.block_on(run_quic_worker(
                    bind_addr,
                    local_id_str,
                    allowed_for_worker,
                    bitrate_for_worker,
                    encrypted_for_worker,
                    server_cfg,
                    client_cfg,
                    playback_sink,
                    cmd_rx,
                    telemetry_tx,
                    control_tx,
                    dropped_for_worker,
                    dropped_control_for_worker,
                    debug_for_worker,
                    init_tx,
                ));
            })
            .map_err(|err| QuicAudioError::EndpointBind(err.to_string()))?;

        let local_addr = match init_rx.recv() {
            Ok(Ok(addr)) => addr,
            Ok(Err(err)) => {
                let _ = worker.join();
                return Err(QuicAudioError::EndpointBind(err));
            }
            Err(_) => {
                let _ = worker.join();
                return Err(QuicAudioError::EndpointBind(
                    "QUIC 音频线程初始化异常退出".into(),
                ));
            }
        };

        Ok(Self {
            local_addr,
            allowed_peers,
            target_bitrate_bps,
            encrypted_transport,
            cmd_tx,
            telemetry_rx: Mutex::new(telemetry_rx),
            control_rx: Mutex::new(control_rx),
            active_senders: Mutex::new(HashMap::new()),
            worker: Mutex::new(Some(worker)),
            dropped_telemetry,
            dropped_control,
            debug_counters,
        })
    }

    /// Toggles optional QUIC TLS 1.3 encryption for outbound LAN audio streams (`false` = fast plain LAN UDP).
    /// Receivers always accept both encrypted QUIC and paired plain LAN UDP seamlessly.
    pub fn set_encrypted_transport(&self, enabled: bool) {
        self.encrypted_transport.store(enabled, Ordering::Release);
    }

    /// Returns whether outbound LAN audio currently uses encrypted QUIC TLS 1.3 transport.
    pub fn is_encrypted_transport(&self) -> bool {
        self.encrypted_transport.load(Ordering::Acquire)
    }

    /// Replaces the paired-peer allowlist checked on every incoming QUIC audio handshake.
    pub fn set_allowed_peers(&self, peers: impl IntoIterator<Item = String>) {
        if let Ok(mut guard) = self.allowed_peers.write() {
            guard.clear();
            guard.extend(peers);
        }
    }

    /// Updates the target streaming bitrate in bits/sec atomically (applied live).
    /// - `0` switches to uncompressed 48 kHz 16-bit lossless PCM (`AudioCodec::PcmI16`).
    /// - `HIRES_PCM24_BITRATE_BPS` (`2_304_000`) switches to Hi-Res 48 kHz 24-bit lossless PCM (`AudioCodec::PcmI24`).
    pub fn set_target_bitrate_bps(&self, bitrate_bps: u32) {
        let value = if bitrate_bps == 0 {
            0
        } else if bitrate_bps >= HIRES_PCM24_BITRATE_BPS {
            HIRES_PCM24_BITRATE_BPS
        } else {
            bitrate_bps.clamp(32_000, 510_000)
        };
        self.target_bitrate_bps.store(value, Ordering::Relaxed);
    }

    /// Returns a lock-free snapshot of streaming distortion/clipping/PLC diagnostic counters.
    pub fn debug_stats(&self) -> StreamDebugStats {
        self.debug_counters.snapshot()
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn dropped_telemetry_count(&self) -> u64 {
        self.dropped_telemetry.load(Ordering::Relaxed)
    }

    pub fn dropped_control_count(&self) -> u64 {
        self.dropped_control.load(Ordering::Relaxed)
    }

    /// Sends a reliable authenticated remote-control packet to a paired peer over QUIC.
    pub fn send_control(
        &self,
        target_addr: SocketAddr,
        packet: RemoteControlPacket,
    ) -> Result<(), QuicAudioError> {
        self.cmd_tx
            .try_send(AudioCommand::SendControl {
                target_addr,
                packet,
            })
            .map_err(|err| match err {
                tokio_mpsc::error::TrySendError::Full(_) => QuicAudioError::CommandQueueFull,
                tokio_mpsc::error::TrySendError::Closed(_) => QuicAudioError::WorkerStopped,
            })
    }

    /// Drains inbound authenticated remote-control packets without blocking UI.
    pub fn poll_control_events(&self, out: &mut Vec<RemoteControlInbound>) {
        if let Ok(rx) = self.control_rx.lock() {
            while let Ok(item) = rx.try_recv() {
                out.push(item);
            }
        }
    }

    /// Starts streaming 5 ms 48 kHz stereo `f32` frames from `frame_rx` to `target_addr` over QUIC,
    /// replacing any previous outbound stream (single-target convenience wrapper).
    pub fn start_sending(
        &self,
        target_addr: SocketAddr,
        frame_rx: Receiver<Vec<f32>>,
    ) -> Result<(), QuicAudioError> {
        self.stop_sending();
        self.start_sending_to(target_addr, frame_rx)
    }

    /// Starts streaming 5 ms 48 kHz stereo `f32` frames to `target_addr` concurrently alongside
    /// any other active outbound targets (multi-device fan-out).
    pub fn start_sending_to(
        &self,
        target_addr: SocketAddr,
        frame_rx: Receiver<Vec<f32>>,
    ) -> Result<(), QuicAudioError> {
        self.stop_sending_to(target_addr);
        let stop_sender = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.active_senders.lock() {
            guard.insert(target_addr, Arc::clone(&stop_sender));
        }
        self.cmd_tx
            .try_send(AudioCommand::StartSending {
                target_addr,
                frame_rx,
                stop_sender,
            })
            .map_err(|err| match err {
                tokio_mpsc::error::TrySendError::Full(_) => QuicAudioError::CommandQueueFull,
                tokio_mpsc::error::TrySendError::Closed(_) => QuicAudioError::WorkerStopped,
            })
    }

    /// Stops only the outbound audio stream targeting `target_addr`, keeping other targets active.
    pub fn stop_sending_to(&self, target_addr: SocketAddr) {
        if let Ok(mut guard) = self.active_senders.lock()
            && let Some(flag) = guard.remove(&target_addr)
        {
            flag.store(true, Ordering::Release);
        }
        let _ = self
            .cmd_tx
            .try_send(AudioCommand::StopSendingTo { target_addr });
    }

    /// Stops all active outbound audio streams.
    pub fn stop_sending(&self) {
        if let Ok(mut guard) = self.active_senders.lock() {
            for (_, flag) in guard.drain() {
                flag.store(true, Ordering::Release);
            }
        }
        let _ = self.cmd_tx.try_send(AudioCommand::StopSending);
    }

    /// Drains rate-limited real-time audio telemetry updates without blocking UI.
    pub fn poll_telemetry(&self, out: &mut Vec<AudioTelemetryUpdate>) {
        if let Ok(rx) = self.telemetry_rx.lock() {
            while let Ok(update) = rx.try_recv() {
                out.push(update);
            }
        }
    }

    pub fn stop(&self) {
        self.stop_sending();
        let _ = self.cmd_tx.try_send(AudioCommand::Shutdown);
        if let Ok(mut guard) = self.worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for QuinnAudioTransport {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_quic_worker(
    bind_addr: SocketAddr,
    local_device_id: String,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    target_bitrate_bps: Arc<AtomicU32>,
    encrypted_transport: Arc<AtomicBool>,
    server_cfg: ServerConfig,
    client_cfg: ClientConfig,
    playback_sink: Option<Arc<dyn AudioPlaybackSink>>,
    mut cmd_rx: tokio_mpsc::Receiver<AudioCommand>,
    telemetry_tx: SyncSender<AudioTelemetryUpdate>,
    control_tx: SyncSender<RemoteControlInbound>,
    dropped_telemetry: Arc<AtomicU64>,
    dropped_control: Arc<AtomicU64>,
    debug_counters: Arc<StreamDebugCounters>,
    init_tx: SyncSender<Result<SocketAddr, String>>,
) {
    let mut endpoint = if bind_addr.ip().is_unspecified() {
        let std_udp = match crate::dual_stack::bind_dual_stack_udp(bind_addr.port(), None) {
            Ok(sock) => sock,
            Err(err) => {
                let _ = init_tx.send(Err(err.to_string()));
                return;
            }
        };
        let Some(runtime) = quinn::default_runtime() else {
            let _ = init_tx.send(Err("QUIC 运行时初始化失败".into()));
            return;
        };
        match Endpoint::new(
            quinn::EndpointConfig::default(),
            Some(server_cfg),
            std_udp,
            runtime,
        ) {
            Ok(ep) => ep,
            Err(err) => {
                let _ = init_tx.send(Err(err.to_string()));
                return;
            }
        }
    } else {
        match Endpoint::server(server_cfg, bind_addr) {
            Ok(ep) => ep,
            Err(err) => {
                let _ = init_tx.send(Err(err.to_string()));
                return;
            }
        }
    };
    endpoint.set_default_client_config(client_cfg.clone());
    let local_addr = match endpoint.local_addr() {
        Ok(addr) => addr,
        Err(err) => {
            let _ = init_tx.send(Err(err.to_string()));
            return;
        }
    };
    let plain_port = plain_udp_port_for(local_addr.port());
    let plain_rx_socket = if bind_addr.ip().is_unspecified() {
        crate::dual_stack::bind_dual_stack_udp(plain_port, None)
            .ok()
            .and_then(|s| {
                s.set_nonblocking(true).ok()?;
                TokioUdpSocket::from_std(s).ok()
            })
    } else {
        TokioUdpSocket::bind(SocketAddr::new(bind_addr.ip(), plain_port))
            .await
            .ok()
    };
    let _ = init_tx.send(Ok(local_addr));

    let accept_endpoint = endpoint.clone();
    let accept_allowed = Arc::clone(&allowed_peers);
    let accept_sink = playback_sink.clone();
    let accept_telemetry = telemetry_tx.clone();
    let accept_control = control_tx.clone();
    let accept_dropped = Arc::clone(&dropped_telemetry);
    let accept_dropped_control = Arc::clone(&dropped_control);
    let accept_debug = Arc::clone(&debug_counters);
    let accept_task = tokio::spawn(async move {
        while let Some(incoming) = accept_endpoint.accept().await {
            let allowed = Arc::clone(&accept_allowed);
            let sink = accept_sink.clone();
            let tx = accept_telemetry.clone();
            let ctrl_tx = accept_control.clone();
            let dropped = Arc::clone(&accept_dropped);
            let dropped_ctrl = Arc::clone(&accept_dropped_control);
            let dbg = Arc::clone(&accept_debug);
            tokio::spawn(async move {
                if let Ok(conn) = incoming.await {
                    handle_incoming_connection(
                        conn,
                        allowed,
                        sink,
                        tx,
                        ctrl_tx,
                        dropped,
                        dropped_ctrl,
                        dbg,
                    )
                    .await;
                }
            });
        }
    });

    let plain_rx_task = plain_rx_socket.map(|socket| {
        let allowed = Arc::clone(&allowed_peers);
        let sink = playback_sink.clone();
        let tx = telemetry_tx.clone();
        let dropped = Arc::clone(&dropped_telemetry);
        let dbg = Arc::clone(&debug_counters);
        tokio::spawn(async move {
            run_plain_udp_receiver(socket, allowed, sink, tx, dropped, dbg).await;
        })
    });

    let mut active_send_tasks: HashMap<SocketAddr, tokio::task::JoinHandle<()>> = HashMap::new();

    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            AudioCommand::StartSending {
                target_addr,
                frame_rx,
                stop_sender,
            } => {
                if let Some(prev) = active_send_tasks.remove(&target_addr) {
                    prev.abort();
                }
                let ep = endpoint.clone();
                let cli_cfg = client_cfg.clone();
                let local_id = local_device_id.clone();
                let bitrate = Arc::clone(&target_bitrate_bps);
                let encrypted = Arc::clone(&encrypted_transport);
                let tx = telemetry_tx.clone();
                let dropped = Arc::clone(&dropped_telemetry);
                let dbg = Arc::clone(&debug_counters);
                active_send_tasks.insert(
                    target_addr,
                    tokio::spawn(async move {
                        run_sender_with_reconnect(
                            ep,
                            cli_cfg,
                            local_id,
                            target_addr,
                            frame_rx,
                            stop_sender,
                            bitrate,
                            encrypted,
                            tx,
                            dropped,
                            dbg,
                        )
                        .await;
                    }),
                );
            }
            AudioCommand::StopSendingTo { target_addr } => {
                if let Some(prev) = active_send_tasks.remove(&target_addr) {
                    prev.abort();
                }
            }
            AudioCommand::StopSending => {
                for (_, task) in active_send_tasks.drain() {
                    task.abort();
                }
            }
            AudioCommand::SendControl {
                target_addr,
                packet,
            } => {
                let ep = endpoint.clone();
                let local_id = local_device_id.clone();
                tokio::spawn(async move {
                    send_control_packet(ep, local_id, target_addr, packet).await;
                });
            }
            AudioCommand::Shutdown => {
                for (_, task) in active_send_tasks.drain() {
                    task.abort();
                }
                break;
            }
        }
    }

    if let Some(task) = plain_rx_task {
        task.abort();
    }
    accept_task.abort();
    endpoint.close(0u32.into(), b"shutdown");
}

async fn send_control_packet(
    endpoint: Endpoint,
    local_device_id: String,
    target_addr: SocketAddr,
    packet: RemoteControlPacket,
) {
    let Ok(payload) = serde_json::to_vec(&packet) else {
        return;
    };
    if payload.len() > MAX_CONTROL_PACKET_BYTES {
        return;
    }
    let ep_is_v6 = endpoint.local_addr().map(|a| a.is_ipv6()).unwrap_or(false);
    let dial_target = crate::dual_stack::adapt_target_for_socket(ep_is_v6, target_addr);
    let Ok(connecting) = endpoint.connect(dial_target, "airrelay.local") else {
        return;
    };
    let Ok(conn) = tokio::time::timeout(Duration::from_secs(2), connecting)
        .await
        .unwrap_or(Err(quinn::ConnectionError::TimedOut))
    else {
        return;
    };
    if !matches!(
        perform_client_auth_handshake(&conn, &local_device_id).await,
        Ok(AudioSessionAck::Accepted)
    ) {
        conn.close(403u32.into(), b"control_rejected");
        return;
    }
    if let Ok(Ok((mut send, mut recv))) =
        tokio::time::timeout(AUTH_HANDSHAKE_TIMEOUT, conn.open_bi()).await
        && send.write_all(&payload).await.is_ok()
    {
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_secs(1), recv.read_to_end(8)).await;
    }
    conn.close(0u32.into(), b"control_done");
}

async fn perform_client_auth_handshake(
    conn: &quinn::Connection,
    local_device_id: &str,
) -> Result<AudioSessionAck, ()> {
    let (mut send, mut recv) = tokio::time::timeout(AUTH_HANDSHAKE_TIMEOUT, conn.open_bi())
        .await
        .map_err(|_| ())?
        .map_err(|_| ())?;
    let hello = AudioSessionHello {
        protocol_major: PROTOCOL_MAJOR,
        device_id: local_device_id.to_string(),
    };
    send.write_all(&hello.encode()).await.map_err(|_| ())?;
    let _ = send.finish();

    match tokio::time::timeout(AUTH_HANDSHAKE_TIMEOUT, recv.read_to_end(16)).await {
        Ok(Ok(ack_bytes)) => AudioSessionAck::decode(&ack_bytes).map_err(|_| ()),
        _ => {
            if matches!(
                conn.close_reason(),
                Some(quinn::ConnectionError::ApplicationClosed(close))
                    if close.error_code == 403u32.into()
            ) {
                Ok(AudioSessionAck::RejectedUnpaired)
            } else {
                Err(())
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_sender_with_reconnect(
    endpoint: Endpoint,
    client_cfg: ClientConfig,
    local_device_id: String,
    target_addr: SocketAddr,
    mut frame_rx: Receiver<Vec<f32>>,
    stop_sender: Arc<AtomicBool>,
    target_bitrate_bps: Arc<AtomicU32>,
    encrypted_transport: Arc<AtomicBool>,
    telemetry_tx: SyncSender<AudioTelemetryUpdate>,
    dropped_telemetry: Arc<AtomicU64>,
    debug_counters: Arc<StreamDebugCounters>,
) {
    let mut attempt: u32 = 0;

    while !stop_sender.load(Ordering::Acquire) {
        if !encrypted_transport.load(Ordering::Acquire) {
            let rejected = run_plain_udp_sender(
                &local_device_id,
                target_addr,
                &mut frame_rx,
                &stop_sender,
                &target_bitrate_bps,
                &encrypted_transport,
                &telemetry_tx,
                &dropped_telemetry,
                &debug_counters,
            )
            .await;
            if rejected || stop_sender.load(Ordering::Acquire) {
                return;
            }
            attempt = 0;
            continue;
        }

        let status = if attempt == 0 {
            AudioConnectionStatus::Connecting
        } else {
            AudioConnectionStatus::Reconnecting { attempt }
        };
        emit_status(&telemetry_tx, &dropped_telemetry, target_addr, status);

        if attempt > 0 {
            let shift = (attempt - 1).min(4);
            let delay_ms = (RECONNECT_BASE_DELAY_MS << shift).min(RECONNECT_MAX_DELAY_MS);
            let deadline = Instant::now() + Duration::from_millis(delay_ms);
            while Instant::now() < deadline && !stop_sender.load(Ordering::Acquire) {
                if !encrypted_transport.load(Ordering::Acquire) {
                    break;
                }
                // Drop stale queued PCM frames while waiting so reconnect stays real-time.
                while frame_rx.try_recv().is_ok() {}
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if stop_sender.load(Ordering::Acquire) {
                break;
            }
            if !encrypted_transport.load(Ordering::Acquire) {
                attempt = 0;
                continue;
            }
        }

        // On retry (e.g. after iOS Local Network permission is granted post-launch),
        // create a fresh ephemeral client endpoint so a pre-permission UDP socket cannot stall forever.
        let mut owned_retry_ep: Option<Endpoint> = None;
        let dial_ep = if attempt > 0 {
            let retry_bind = if target_addr.is_ipv6() {
                SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), 0)
            } else {
                SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
            };
            if let Ok(mut fresh) = Endpoint::client(retry_bind) {
                fresh.set_default_client_config(client_cfg.clone());
                owned_retry_ep = Some(fresh);
            }
            owned_retry_ep.as_ref().unwrap_or(&endpoint)
        } else {
            &endpoint
        };

        let dial_is_v6 = dial_ep.local_addr().map(|a| a.is_ipv6()).unwrap_or(false);
        let dial_target = crate::dual_stack::adapt_target_for_socket(dial_is_v6, target_addr);
        let Ok(connecting) = dial_ep.connect(dial_target, "airrelay.local") else {
            attempt = attempt.saturating_add(1);
            continue;
        };
        let Ok(conn) = tokio::time::timeout(Duration::from_secs(3), connecting)
            .await
            .unwrap_or(Err(quinn::ConnectionError::TimedOut))
        else {
            attempt = attempt.saturating_add(1);
            continue;
        };

        match perform_client_auth_handshake(&conn, &local_device_id).await {
            Ok(AudioSessionAck::Accepted) => {
                attempt = 0;
            }
            Ok(AudioSessionAck::RejectedUnpaired) => {
                conn.close(403u32.into(), b"unpaired");
                emit_status(
                    &telemetry_tx,
                    &dropped_telemetry,
                    target_addr,
                    AudioConnectionStatus::RejectedUnpaired,
                );
                return;
            }
            Ok(AudioSessionAck::RejectedIncompatibleVersion) | Err(()) => {
                conn.close(0u32.into(), b"handshake_failed");
                attempt = attempt.saturating_add(1);
                continue;
            }
        }

        // Fresh Opus encoder per connection so decoder state starts cleanly after reconnect.
        let mut applied_bitrate_bps = target_bitrate_bps.load(Ordering::Relaxed);
        let init_opus_bps =
            if applied_bitrate_bps == 0 || applied_bitrate_bps == HIRES_PCM24_BITRATE_BPS {
                DEFAULT_OPUS_BITRATE_BPS as u32
            } else {
                applied_bitrate_bps
            };
        let mut opus_encoder = OpusAudioEncoder::new_low_delay_with_bitrate(init_opus_bps).ok();
        let mut active_codec = if applied_bitrate_bps == HIRES_PCM24_BITRATE_BPS {
            AudioCodec::PcmI24
        } else if applied_bitrate_bps == 0 || opus_encoder.is_none() {
            AudioCodec::PcmI16
        } else {
            AudioCodec::Opus
        };
        emit_status(
            &telemetry_tx,
            &dropped_telemetry,
            target_addr,
            AudioConnectionStatus::Connected {
                codec: active_codec,
            },
        );

        let epoch = Instant::now();
        let session_id = SessionId(rand::random::<u64>().max(1));
        let stream_id = StreamId(1);
        let mut seq: u32 = 0;
        let mut packets_sent: u64 = 0;
        let mut bytes_window: u64 = 0;
        let mut last_telemetry = Instant::now();
        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;
        let mut disconnected = false;
        let mut switched_mode = false;

        while !stop_sender.load(Ordering::Acquire) {
            if !encrypted_transport.load(Ordering::Acquire) {
                switched_mode = true;
                break;
            }
            if conn.close_reason().is_some() {
                disconnected = true;
                break;
            }
            let mut sent_any = false;
            while let Ok(samples) = frame_rx.try_recv() {
                if stop_sender.load(Ordering::Acquire) {
                    break;
                }
                sent_any = true;
                let (l, r) = compute_stereo_levels(&samples, DEFAULT_CHANNELS);
                peak_l = peak_l.max(l);
                peak_r = peak_r.max(r);
                let tx_clips = samples.iter().filter(|s| s.abs() >= 0.99).count() as u64;
                if tx_clips > 0 {
                    debug_counters
                        .tx_clipped_samples
                        .fetch_add(tx_clips, Ordering::Relaxed);
                }

                let desired_bitrate = target_bitrate_bps.load(Ordering::Relaxed);
                if desired_bitrate != applied_bitrate_bps {
                    if desired_bitrate > 0
                        && desired_bitrate != HIRES_PCM24_BITRATE_BPS
                        && let Some(enc) = opus_encoder.as_mut()
                    {
                        enc.set_bitrate_bps(desired_bitrate);
                    }
                    applied_bitrate_bps = desired_bitrate;
                }

                // Hi-Res 24-bit PCM splits a 5 ms stereo frame into two 2.5 ms MTU-safe datagrams (720 B each).
                let payloads: Vec<(AudioCodec, Vec<u8>)> =
                    if desired_bitrate == HIRES_PCM24_BITRATE_BPS {
                        let half = (samples.len() / 2) & !1;
                        if half > 0 && half < samples.len() {
                            vec![
                                (AudioCodec::PcmI24, encode_pcm_f32_to_i24(&samples[..half])),
                                (AudioCodec::PcmI24, encode_pcm_f32_to_i24(&samples[half..])),
                            ]
                        } else {
                            vec![(AudioCodec::PcmI24, encode_pcm_f32_to_i24(&samples))]
                        }
                    } else if desired_bitrate == 0 {
                        vec![(AudioCodec::PcmI16, encode_pcm_f32_to_i16(&samples))]
                    } else {
                        match opus_encoder
                            .as_mut()
                            .and_then(|enc| enc.encode_frame(&samples).ok())
                        {
                            Some(opus_bytes) => vec![(AudioCodec::Opus, opus_bytes)],
                            None => vec![(AudioCodec::PcmI16, encode_pcm_f32_to_i16(&samples))],
                        }
                    };

                for (codec, payload) in payloads {
                    active_codec = codec;
                    let dgram = AudioDatagram {
                        header: AudioDatagramHeader {
                            protocol_major: PROTOCOL_MAJOR,
                            session_id,
                            stream_id,
                            sequence: seq,
                            capture_timestamp_us: u64::try_from(epoch.elapsed().as_micros())
                                .unwrap_or(u64::MAX),
                            codec,
                            channels: DEFAULT_CHANNELS,
                            sample_rate_khz: (DEFAULT_SAMPLE_RATE_HZ / 1000) as u8,
                            flags: 0,
                        },
                        payload,
                    };
                    let encoded = dgram.encode();
                    let byte_len = encoded.len() as u64;
                    if conn.send_datagram(Bytes::from(encoded)).is_err() {
                        disconnected = true;
                        break;
                    }
                    seq = seq.wrapping_add(1);
                    packets_sent += 1;
                    bytes_window += byte_len;
                }
                if disconnected {
                    break;
                }
            }

            if disconnected {
                break;
            }

            let elapsed = last_telemetry.elapsed();
            let should_emit = (elapsed >= TELEMETRY_INTERVAL && packets_sent > 0)
                || elapsed >= HEARTBEAT_TELEMETRY_INTERVAL;
            if should_emit {
                let bitrate_bps = if bytes_window > 0 {
                    Some(((bytes_window * 8) as f64 / elapsed.as_secs_f64()) as u64)
                } else {
                    None
                };
                let one_way_ms = u32::try_from(conn.rtt().as_millis() / 2).unwrap_or(u32::MAX);
                emit_telemetry(
                    &telemetry_tx,
                    &dropped_telemetry,
                    AudioTelemetryUpdate {
                        peer_addr: target_addr,
                        peer_device_id: None,
                        is_incoming: false,
                        status: AudioConnectionStatus::Connected {
                            codec: active_codec,
                        },
                        level_l: peak_l,
                        level_r: peak_r,
                        metrics: AudioMetrics {
                            latency_ms: Some(one_way_ms),
                            bitrate_bps,
                            packet_loss_ratio: None,
                            buffer_depth_ms: None,
                            packets_sent,
                            packets_received: 0,
                            packets_dropped: 0,
                        },
                    },
                );
                bytes_window = 0;
                peak_l = 0.0;
                peak_r = 0.0;
                last_telemetry = Instant::now();
            }

            if !sent_any {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        }

        if stop_sender.load(Ordering::Acquire) {
            conn.close(0u32.into(), b"stop");
            break;
        }
        if switched_mode {
            conn.close(0u32.into(), b"switch_plain_udp");
            attempt = 0;
            continue;
        }
        if disconnected {
            attempt = attempt.saturating_add(1);
        }
    }
}

/// Optional unencrypted LAN UDP sender (0 ms connect wait, fresh ephemeral socket per session).
/// Returns `true` if the peer explicitly rejected this device as unpaired.
#[allow(clippy::too_many_arguments)]
async fn run_plain_udp_sender(
    local_device_id: &str,
    target_addr: SocketAddr,
    frame_rx: &mut Receiver<Vec<f32>>,
    stop_sender: &Arc<AtomicBool>,
    target_bitrate_bps: &Arc<AtomicU32>,
    encrypted_transport: &Arc<AtomicBool>,
    telemetry_tx: &SyncSender<AudioTelemetryUpdate>,
    dropped_telemetry: &Arc<AtomicU64>,
    debug_counters: &Arc<StreamDebugCounters>,
) -> bool {
    let bind_ip = match target_addr.ip() {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
    };
    let Ok(socket) = TokioUdpSocket::bind(SocketAddr::new(bind_ip, 0)).await else {
        tokio::time::sleep(Duration::from_millis(200)).await;
        return false;
    };
    let plain_target = SocketAddr::new(target_addr.ip(), plain_udp_port_for(target_addr.port()));

    let mut applied_bitrate_bps = target_bitrate_bps.load(Ordering::Relaxed);
    let init_opus_bps = if applied_bitrate_bps == 0 {
        DEFAULT_OPUS_BITRATE_BPS as u32
    } else {
        applied_bitrate_bps
    };
    let mut opus_encoder = OpusAudioEncoder::new_low_delay_with_bitrate(init_opus_bps).ok();
    let mut active_codec = if applied_bitrate_bps == 0 || opus_encoder.is_none() {
        AudioCodec::PcmI16
    } else {
        AudioCodec::Opus
    };

    emit_status(
        telemetry_tx,
        dropped_telemetry,
        target_addr,
        AudioConnectionStatus::Connected {
            codec: active_codec,
        },
    );

    let epoch = Instant::now();
    let session_id = SessionId(rand::random::<u64>().max(1));
    let stream_id = StreamId(1);
    let mut seq: u32 = 0;
    let mut packets_sent: u64 = 0;
    let mut bytes_window: u64 = 0;
    let mut last_telemetry = Instant::now();
    let mut last_ping_sent: Option<Instant> = None;
    let mut missed_pongs: u32 = 0;
    let mut reconnect_attempt: u32 = 0;
    let mut measured_one_way_ms: Option<u32> = None;
    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;
    let mut ack_buf = [0u8; 32];

    while !stop_sender.load(Ordering::Acquire) {
        if encrypted_transport.load(Ordering::Acquire) {
            return false;
        }

        // Check for RTT pong echoes or unpaired rejection acks sent back by the plain UDP receiver.
        while let Ok((n, _)) = socket.try_recv_from(&mut ack_buf) {
            let slice = &ack_buf[..n];
            if let Ok(pong) = PlainPongPacket::decode(slice) {
                let now_us = u64::try_from(epoch.elapsed().as_micros()).unwrap_or(u64::MAX);
                if now_us >= pong.sent_us {
                    let rtt_us = now_us - pong.sent_us;
                    let sample_one_way_ms =
                        u32::try_from((rtt_us + 1_000) / 2_000).unwrap_or(u32::MAX);
                    measured_one_way_ms = Some(match measured_one_way_ms {
                        Some(prev) => (prev * 3 + sample_one_way_ms + 2) / 4,
                        None => sample_one_way_ms,
                    });
                }
                missed_pongs = 0;
                if reconnect_attempt > 0 {
                    reconnect_attempt = 0;
                    emit_status(
                        telemetry_tx,
                        dropped_telemetry,
                        target_addr,
                        AudioConnectionStatus::Connected {
                            codec: active_codec,
                        },
                    );
                }
                continue;
            }
            if matches!(
                AudioSessionAck::decode(slice),
                Ok(AudioSessionAck::RejectedUnpaired)
            ) {
                emit_status(
                    telemetry_tx,
                    dropped_telemetry,
                    target_addr,
                    AudioConnectionStatus::RejectedUnpaired,
                );
                return true;
            }
        }

        // Periodically send a tiny 12-byte RTT ping; back off and stop blasting audio on peer loss.
        let ping_interval = if reconnect_attempt == 0 {
            PLAIN_RTT_PING_INTERVAL
        } else {
            let shift = (reconnect_attempt - 1).min(2);
            Duration::from_millis((1_000u64 << shift).min(RECONNECT_MAX_DELAY_MS))
        };
        if last_ping_sent.is_none_or(|ts| ts.elapsed() >= ping_interval) {
            if last_ping_sent.is_some() {
                missed_pongs = missed_pongs.saturating_add(1);
                if missed_pongs >= PLAIN_DISCONNECT_MISSED_PONGS {
                    reconnect_attempt = reconnect_attempt.saturating_add(1);
                    measured_one_way_ms = None;
                    emit_status(
                        telemetry_tx,
                        dropped_telemetry,
                        target_addr,
                        AudioConnectionStatus::Reconnecting {
                            attempt: reconnect_attempt,
                        },
                    );
                }
            }
            let sent_us = u64::try_from(epoch.elapsed().as_micros()).unwrap_or(u64::MAX);
            let ping = PlainPingPacket {
                sent_us,
                sender_one_way_ms: measured_one_way_ms.and_then(|ms| u16::try_from(ms).ok()),
            };
            let _ = socket.send_to(&ping.encode(), plain_target).await;
            last_ping_sent = Some(Instant::now());
        }

        // While disconnected/reconnecting, drop stale frames and sleep longer to prevent CPU spin.
        if reconnect_attempt > 0 {
            while frame_rx.try_recv().is_ok() {}
            tokio::time::sleep(Duration::from_millis(30)).await;
            continue;
        }

        let mut sent_any = false;
        while let Ok(samples) = frame_rx.try_recv() {
            if stop_sender.load(Ordering::Acquire) {
                break;
            }
            sent_any = true;
            let (l, r) = compute_stereo_levels(&samples, DEFAULT_CHANNELS);
            peak_l = peak_l.max(l);
            peak_r = peak_r.max(r);
            let tx_clips = samples.iter().filter(|s| s.abs() >= 0.99).count() as u64;
            if tx_clips > 0 {
                debug_counters
                    .tx_clipped_samples
                    .fetch_add(tx_clips, Ordering::Relaxed);
            }

            let desired_bitrate = target_bitrate_bps.load(Ordering::Relaxed);
            if desired_bitrate != applied_bitrate_bps {
                if desired_bitrate > 0
                    && desired_bitrate != HIRES_PCM24_BITRATE_BPS
                    && let Some(enc) = opus_encoder.as_mut()
                {
                    enc.set_bitrate_bps(desired_bitrate);
                }
                applied_bitrate_bps = desired_bitrate;
            }

            let payloads: Vec<(AudioCodec, Vec<u8>)> = if desired_bitrate == HIRES_PCM24_BITRATE_BPS
            {
                let half = (samples.len() / 2) & !1;
                if half > 0 && half < samples.len() {
                    vec![
                        (AudioCodec::PcmI24, encode_pcm_f32_to_i24(&samples[..half])),
                        (AudioCodec::PcmI24, encode_pcm_f32_to_i24(&samples[half..])),
                    ]
                } else {
                    vec![(AudioCodec::PcmI24, encode_pcm_f32_to_i24(&samples))]
                }
            } else if desired_bitrate == 0 {
                vec![(AudioCodec::PcmI16, encode_pcm_f32_to_i16(&samples))]
            } else {
                match opus_encoder
                    .as_mut()
                    .and_then(|enc| enc.encode_frame(&samples).ok())
                {
                    Some(opus_bytes) => vec![(AudioCodec::Opus, opus_bytes)],
                    None => vec![(AudioCodec::PcmI16, encode_pcm_f32_to_i16(&samples))],
                }
            };

            for (codec, payload) in payloads {
                active_codec = codec;
                let packet = PlainAudioPacket {
                    protocol_major: PROTOCOL_MAJOR,
                    device_id: local_device_id.to_string(),
                    datagram: AudioDatagram {
                        header: AudioDatagramHeader {
                            protocol_major: PROTOCOL_MAJOR,
                            session_id,
                            stream_id,
                            sequence: seq,
                            capture_timestamp_us: u64::try_from(epoch.elapsed().as_micros())
                                .unwrap_or(u64::MAX),
                            codec,
                            channels: DEFAULT_CHANNELS,
                            sample_rate_khz: (DEFAULT_SAMPLE_RATE_HZ / 1000) as u8,
                            flags: 0,
                        },
                        payload,
                    },
                };
                let encoded = packet.encode();
                let byte_len = encoded.len() as u64;
                if socket.send_to(&encoded, plain_target).await.is_ok() {
                    seq = seq.wrapping_add(1);
                    packets_sent += 1;
                    bytes_window += byte_len;
                }
            }
        }

        let elapsed = last_telemetry.elapsed();
        let should_emit = (elapsed >= TELEMETRY_INTERVAL && packets_sent > 0)
            || elapsed >= HEARTBEAT_TELEMETRY_INTERVAL;
        if should_emit {
            let bitrate_bps = if bytes_window > 0 {
                Some(((bytes_window * 8) as f64 / elapsed.as_secs_f64()) as u64)
            } else {
                None
            };
            emit_telemetry(
                telemetry_tx,
                dropped_telemetry,
                AudioTelemetryUpdate {
                    peer_addr: target_addr,
                    peer_device_id: None,
                    is_incoming: false,
                    status: AudioConnectionStatus::Connected {
                        codec: active_codec,
                    },
                    level_l: peak_l,
                    level_r: peak_r,
                    metrics: AudioMetrics {
                        latency_ms: measured_one_way_ms,
                        bitrate_bps,
                        packet_loss_ratio: None,
                        buffer_depth_ms: None,
                        packets_sent,
                        packets_received: 0,
                        packets_dropped: 0,
                    },
                },
            );
            bytes_window = 0;
            peak_l = 0.0;
            peak_r = 0.0;
            last_telemetry = Instant::now();
        }

        if !sent_any {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    false
}

struct PlainPeerDecoderState {
    session_id: SessionId,
    last_addr: SocketAddr,
    measured_one_way_ms: Option<u32>,
    opus_decoder: Option<OpusAudioDecoder>,
    jitter: AudioJitterBuffer,
    last_played_seq: Option<u32>,
    bytes_window: u64,
    last_telemetry: Instant,
    last_seen: Instant,
    peak_l: f32,
    peak_r: f32,
}

impl PlainPeerDecoderState {
    fn new(session_id: SessionId, addr: SocketAddr, now: Instant) -> Self {
        Self {
            session_id,
            last_addr: addr,
            measured_one_way_ms: None,
            opus_decoder: OpusAudioDecoder::new().ok(),
            jitter: AudioJitterBuffer::new(JITTER_BUFFER_MAX_FRAMES),
            last_played_seq: None,
            bytes_window: 0,
            last_telemetry: now,
            last_seen: now,
            peak_l: 0.0,
            peak_r: 0.0,
        }
    }
}

/// Receives unencrypted LAN UDP audio packets from any number of paired peers concurrently,
/// isolating decoder/jitter state per `device_id` and tagging decoded audio with `peer_device_id`.
async fn run_plain_udp_receiver(
    socket: TokioUdpSocket,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    playback_sink: Option<Arc<dyn AudioPlaybackSink>>,
    telemetry_tx: SyncSender<AudioTelemetryUpdate>,
    dropped_telemetry: Arc<AtomicU64>,
    debug_counters: Arc<StreamDebugCounters>,
) {
    let mut buf = vec![0u8; 2_048];
    let mut peers: HashMap<String, PlainPeerDecoderState> = HashMap::new();
    let mut last_evict = Instant::now();

    loop {
        let (len, peer_addr) = match socket.recv_from(&mut buf).await {
            Ok(pair) => pair,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                // Yield briefly on Windows WSAECONNRESET so the single-threaded Tokio
                // runtime never starves shutdown/control commands.
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            }
            Err(_) => break,
        };
        // Echo lightweight 12-byte RTT ping packets immediately and capture sender's one-way ms.
        if let Ok(ping) = PlainPingPacket::decode(&buf[..len]) {
            let pong = PlainPongPacket {
                sent_us: ping.sent_us,
            };
            let _ = socket.send_to(&pong.encode(), peer_addr).await;
            if let Some(ow_ms) = ping.sender_one_way_ms {
                for st in peers.values_mut() {
                    if st.last_addr == peer_addr {
                        st.measured_one_way_ms = Some(u32::from(ow_ms));
                    }
                }
            }
            continue;
        }

        let Ok(packet) = PlainAudioPacket::decode(&buf[..len]) else {
            debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
            continue;
        };

        let is_allowed = allowed_peers
            .read()
            .map(|set| set.contains(&packet.device_id))
            .unwrap_or(false);
        if !is_allowed {
            let _ = socket
                .send_to(&AudioSessionAck::RejectedUnpaired.encode(), peer_addr)
                .await;
            continue;
        }

        let now = Instant::now();
        if last_evict.elapsed() >= Duration::from_secs(5) {
            peers.retain(|_, st| {
                now.saturating_duration_since(st.last_seen) < PLAIN_PEER_IDLE_EVICT
            });
            last_evict = now;
        }

        let dgram = packet.datagram;
        let state = peers
            .entry(packet.device_id.clone())
            .or_insert_with(|| PlainPeerDecoderState::new(dgram.header.session_id, peer_addr, now));
        if state.session_id != dgram.header.session_id {
            let prev_latency = state.measured_one_way_ms;
            *state = PlainPeerDecoderState::new(dgram.header.session_id, peer_addr, now);
            state.measured_one_way_ms = prev_latency;
        }
        state.last_addr = peer_addr;
        state.last_seen = now;
        state.bytes_window += len as u64;

        if let Some(prev_seq) = state.last_played_seq
            && dgram.header.sequence <= prev_seq
        {
            debug_counters
                .out_of_order_drops
                .fetch_add(1, Ordering::Relaxed);
            continue;
        }

        if dgram.header.codec == AudioCodec::Opus
            && let Some(prev_seq) = state.last_played_seq
            && let Some(dec) = state.opus_decoder.as_mut()
        {
            let gap = dgram
                .header
                .sequence
                .saturating_sub(prev_seq.saturating_add(1));
            for _ in 0..gap.min(MAX_PLC_CONCEAL_FRAMES) {
                if let Ok(plc_samples) = dec.conceal_frame() {
                    debug_counters.plc_frames.fetch_add(1, Ordering::Relaxed);
                    if let Some(sink) = playback_sink.as_ref() {
                        let _ = sink.push_peer_interleaved_stereo(&packet.device_id, &plc_samples);
                    }
                }
            }
        }

        let samples = match dgram.header.codec {
            AudioCodec::Opus => {
                let Some(dec) = state.opus_decoder.as_mut() else {
                    debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                };
                match dec.decode_frame(&dgram.payload) {
                    Ok(pcm) => pcm,
                    Err(_) => {
                        debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                }
            }
            AudioCodec::PcmI16 => match decode_pcm_i16_to_f32(&dgram.payload) {
                Ok(pcm) => pcm,
                Err(_) => {
                    debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            },
            AudioCodec::PcmI24 => match decode_pcm_i24_to_f32(&dgram.payload) {
                Ok(pcm) => pcm,
                Err(_) => {
                    debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            },
        };

        let rx_clips = samples.iter().filter(|s| s.abs() >= 0.99).count() as u64;
        if rx_clips > 0 {
            debug_counters
                .rx_clipped_samples
                .fetch_add(rx_clips, Ordering::Relaxed);
        }
        let last_codec = dgram.header.codec;

        state.jitter.push(AudioFrame {
            sequence: dgram.header.sequence,
            capture_timestamp_us: dgram.header.capture_timestamp_us,
            sample_rate_hz: u32::from(dgram.header.sample_rate_khz) * 1000,
            channels: dgram.header.channels,
            samples,
        });

        while let Some(frame) = state.jitter.pop_next() {
            state.last_played_seq = Some(frame.sequence);
            let (l, r) = compute_stereo_levels(&frame.samples, frame.channels);
            state.peak_l = state.peak_l.max(l);
            state.peak_r = state.peak_r.max(r);
            if let Some(sink) = playback_sink.as_ref() {
                let _ = sink.push_peer_interleaved_stereo(&packet.device_id, &frame.samples);
            }
        }

        let elapsed = state.last_telemetry.elapsed();
        if elapsed >= TELEMETRY_INTERVAL {
            let bitrate_bps = ((state.bytes_window * 8) as f64 / elapsed.as_secs_f64()) as u64;
            emit_telemetry(
                &telemetry_tx,
                &dropped_telemetry,
                AudioTelemetryUpdate {
                    peer_addr,
                    peer_device_id: Some(packet.device_id.clone()),
                    is_incoming: true,
                    status: AudioConnectionStatus::Connected { codec: last_codec },
                    level_l: state.peak_l,
                    level_r: state.peak_r,
                    metrics: AudioMetrics {
                        latency_ms: state.measured_one_way_ms,
                        bitrate_bps: Some(bitrate_bps),
                        packet_loss_ratio: state.jitter.packet_loss_ratio(),
                        buffer_depth_ms: Some(state.jitter.buffer_depth_ms(PCM_FRAME_DURATION_MS)),
                        packets_sent: 0,
                        packets_received: state.jitter.packets_received(),
                        packets_dropped: state.jitter.packets_dropped(),
                    },
                },
            );
            state.bytes_window = 0;
            state.peak_l = 0.0;
            state.peak_r = 0.0;
            state.last_telemetry = Instant::now();
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_incoming_connection(
    conn: quinn::Connection,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    playback_sink: Option<Arc<dyn AudioPlaybackSink>>,
    telemetry_tx: SyncSender<AudioTelemetryUpdate>,
    control_tx: SyncSender<RemoteControlInbound>,
    dropped_telemetry: Arc<AtomicU64>,
    dropped_control: Arc<AtomicU64>,
    debug_counters: Arc<StreamDebugCounters>,
) {
    let raw_peer_addr = conn.remote_address();
    let peer_addr = SocketAddr::new(
        crate::dual_stack::normalize_peer_ip(raw_peer_addr.ip()),
        raw_peer_addr.port(),
    );

    // Enforce paired-peer allowlist on the first bidirectional control stream (`NFR-04`).
    let Ok(Ok((mut send, mut recv))) =
        tokio::time::timeout(AUTH_HANDSHAKE_TIMEOUT, conn.accept_bi()).await
    else {
        conn.close(401u32.into(), b"auth_timeout");
        return;
    };
    let Ok(Ok(hello_bytes)) =
        tokio::time::timeout(AUTH_HANDSHAKE_TIMEOUT, recv.read_to_end(256)).await
    else {
        conn.close(401u32.into(), b"auth_read_failed");
        return;
    };
    let Ok(hello) = AudioSessionHello::decode(&hello_bytes) else {
        conn.close(400u32.into(), b"invalid_hello");
        return;
    };
    if hello.protocol_major != PROTOCOL_MAJOR {
        let _ = send
            .write_all(&AudioSessionAck::RejectedIncompatibleVersion.encode())
            .await;
        let _ = send.finish();
        conn.close(400u32.into(), b"incompatible_version");
        return;
    }
    let is_allowed = allowed_peers
        .read()
        .map(|set| set.contains(&hello.device_id))
        .unwrap_or(false);
    if !is_allowed {
        let _ = send
            .write_all(&AudioSessionAck::RejectedUnpaired.encode())
            .await;
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_millis(100), send.stopped()).await;
        conn.close(403u32.into(), b"unpaired");
        return;
    }
    if send
        .write_all(&AudioSessionAck::Accepted.encode())
        .await
        .is_err()
    {
        return;
    }
    let _ = send.finish();

    let mut opus_decoder = OpusAudioDecoder::new().ok();
    let mut jitter = AudioJitterBuffer::new(JITTER_BUFFER_MAX_FRAMES);
    let mut last_played_seq: Option<u32> = None;
    let mut bytes_window: u64 = 0;
    let mut last_telemetry = Instant::now();
    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;

    let ctrl_conn = conn.clone();
    let ctrl_allowed = Arc::clone(&allowed_peers);
    let ctrl_peer_id = hello.device_id.clone();
    let ctrl_tx = control_tx.clone();
    let ctrl_dropped = Arc::clone(&dropped_control);
    let ctrl_task = tokio::spawn(async move {
        while let Ok((mut ctrl_send, mut ctrl_recv)) = ctrl_conn.accept_bi().await {
            let still_allowed = ctrl_allowed
                .read()
                .map(|set| set.contains(&ctrl_peer_id))
                .unwrap_or(false);
            if !still_allowed {
                ctrl_conn.close(403u32.into(), b"unpaired");
                return;
            }
            if let Ok(Ok(bytes)) = tokio::time::timeout(
                AUTH_HANDSHAKE_TIMEOUT,
                ctrl_recv.read_to_end(MAX_CONTROL_PACKET_BYTES),
            )
            .await
                && let Ok(packet) = serde_json::from_slice::<RemoteControlPacket>(&bytes)
            {
                if ctrl_tx
                    .try_send(RemoteControlInbound {
                        peer_device_id: ctrl_peer_id.clone(),
                        peer_addr,
                        packet,
                    })
                    .is_err()
                {
                    ctrl_dropped.fetch_add(1, Ordering::Relaxed);
                }
                let _ = ctrl_send.write_all(b"K").await;
                let _ = ctrl_send.finish();
            }
        }
    });

    while let Ok(raw) = conn.read_datagram().await {
        // Re-check allowlist in case the peer was unpaired mid-session.
        let still_allowed = allowed_peers
            .read()
            .map(|set| set.contains(&hello.device_id))
            .unwrap_or(false);
        if !still_allowed {
            ctrl_task.abort();
            conn.close(403u32.into(), b"unpaired");
            return;
        }

        bytes_window += raw.len() as u64;
        let Ok(dgram) = AudioDatagram::decode(&raw) else {
            debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
            continue;
        };

        // Drop late/duplicate packets BEFORE touching stateful Opus decoder.
        if let Some(prev_seq) = last_played_seq
            && dgram.header.sequence <= prev_seq
        {
            debug_counters
                .out_of_order_drops
                .fetch_add(1, Ordering::Relaxed);
            continue;
        }

        // Synthesize Opus PLC frames BEFORE decoding the newly arrived packet so the
        // Opus decoder's overlap-add state remains phase-continuous across packet gaps.
        if dgram.header.codec == AudioCodec::Opus
            && let Some(prev_seq) = last_played_seq
            && let Some(dec) = opus_decoder.as_mut()
        {
            let gap = dgram
                .header
                .sequence
                .saturating_sub(prev_seq.saturating_add(1));
            for _ in 0..gap.min(MAX_PLC_CONCEAL_FRAMES) {
                if let Ok(plc_samples) = dec.conceal_frame() {
                    debug_counters.plc_frames.fetch_add(1, Ordering::Relaxed);
                    if let Some(sink) = playback_sink.as_ref() {
                        let _ = sink.push_peer_interleaved_stereo(&hello.device_id, &plc_samples);
                    }
                }
            }
        }

        let samples = match dgram.header.codec {
            AudioCodec::Opus => {
                let Some(dec) = opus_decoder.as_mut() else {
                    debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                };
                match dec.decode_frame(&dgram.payload) {
                    Ok(pcm) => pcm,
                    Err(_) => {
                        debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                }
            }
            AudioCodec::PcmI16 => match decode_pcm_i16_to_f32(&dgram.payload) {
                Ok(pcm) => pcm,
                Err(_) => {
                    debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            },
            AudioCodec::PcmI24 => match decode_pcm_i24_to_f32(&dgram.payload) {
                Ok(pcm) => pcm,
                Err(_) => {
                    debug_counters.decode_errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            },
        };
        let rx_clips = samples.iter().filter(|s| s.abs() >= 0.99).count() as u64;
        if rx_clips > 0 {
            debug_counters
                .rx_clipped_samples
                .fetch_add(rx_clips, Ordering::Relaxed);
        }
        let last_codec = dgram.header.codec;

        jitter.push(AudioFrame {
            sequence: dgram.header.sequence,
            capture_timestamp_us: dgram.header.capture_timestamp_us,
            sample_rate_hz: u32::from(dgram.header.sample_rate_khz) * 1000,
            channels: dgram.header.channels,
            samples,
        });

        while let Some(frame) = jitter.pop_next() {
            last_played_seq = Some(frame.sequence);

            let (l, r) = compute_stereo_levels(&frame.samples, frame.channels);
            peak_l = peak_l.max(l);
            peak_r = peak_r.max(r);
            if let Some(sink) = playback_sink.as_ref() {
                let _ = sink.push_peer_interleaved_stereo(&hello.device_id, &frame.samples);
            }
        }

        let elapsed = last_telemetry.elapsed();
        if elapsed >= TELEMETRY_INTERVAL {
            let bitrate_bps = ((bytes_window * 8) as f64 / elapsed.as_secs_f64()) as u64;
            let one_way_ms = u32::try_from(conn.rtt().as_millis() / 2).unwrap_or(u32::MAX);
            emit_telemetry(
                &telemetry_tx,
                &dropped_telemetry,
                AudioTelemetryUpdate {
                    peer_addr,
                    peer_device_id: Some(hello.device_id.clone()),
                    is_incoming: true,
                    status: AudioConnectionStatus::Connected { codec: last_codec },
                    level_l: peak_l,
                    level_r: peak_r,
                    metrics: AudioMetrics {
                        latency_ms: Some(one_way_ms),
                        bitrate_bps: Some(bitrate_bps),
                        packet_loss_ratio: jitter.packet_loss_ratio(),
                        buffer_depth_ms: Some(jitter.buffer_depth_ms(PCM_FRAME_DURATION_MS)),
                        packets_sent: 0,
                        packets_received: jitter.packets_received(),
                        packets_dropped: jitter.packets_dropped(),
                    },
                },
            );
            bytes_window = 0;
            peak_l = 0.0;
            peak_r = 0.0;
            last_telemetry = Instant::now();
        }
    }

    ctrl_task.abort();
}

fn emit_status(
    tx: &SyncSender<AudioTelemetryUpdate>,
    dropped: &Arc<AtomicU64>,
    peer_addr: SocketAddr,
    status: AudioConnectionStatus,
) {
    emit_telemetry(
        tx,
        dropped,
        AudioTelemetryUpdate {
            peer_addr,
            peer_device_id: None,
            is_incoming: false,
            status,
            level_l: 0.0,
            level_r: 0.0,
            metrics: AudioMetrics::default(),
        },
    );
}

fn emit_telemetry(
    tx: &SyncSender<AudioTelemetryUpdate>,
    dropped: &Arc<AtomicU64>,
    update: AudioTelemetryUpdate,
) {
    if tx.try_send(update).is_err() {
        dropped.fetch_add(1, Ordering::Relaxed);
    }
}

#[allow(
    deprecated,
    reason = "ring crypto provider used for pure-Rust cross-platform builds"
)]
fn build_quic_configs() -> Result<(ServerConfig, ClientConfig), QuicAudioError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let certified = rcgen::generate_simple_self_signed(vec!["airrelay.local".into()])
        .map_err(|err| QuicAudioError::TlsSetup(err.to_string()))?;
    let cert_der = CertificateDer::from(certified.cert);
    let key_der =
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der()));

    let mut transport = TransportConfig::default();
    transport.datagram_receive_buffer_size(Some(65_536));
    transport.keep_alive_interval(Some(Duration::from_secs(2)));
    if let Ok(idle) = Duration::from_secs(12).try_into() {
        transport.max_idle_timeout(Some(idle));
    }
    let transport = Arc::new(transport);

    let server_tls = rustls::ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|err| QuicAudioError::TlsSetup(err.to_string()))?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)
        .map_err(|err| QuicAudioError::TlsSetup(err.to_string()))?;
    let quic_server_crypto = quinn::crypto::rustls::QuicServerConfig::try_from(server_tls)
        .map_err(|err| QuicAudioError::TlsSetup(err.to_string()))?;
    let mut server_cfg = ServerConfig::with_crypto(Arc::new(quic_server_crypto));
    server_cfg.transport_config(Arc::clone(&transport));

    let client_tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| QuicAudioError::TlsSetup(err.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(LanSelfSignedVerifier))
        .with_no_client_auth();
    let quic_client_crypto = quinn::crypto::rustls::QuicClientConfig::try_from(client_tls)
        .map_err(|err| QuicAudioError::TlsSetup(err.to_string()))?;
    let mut client_cfg = ClientConfig::new(Arc::new(quic_client_crypto));
    client_cfg.transport_config(transport);

    Ok((server_cfg, client_cfg))
}

/// Accepts local LAN self-signed certificates for ephemeral P2P QUIC sessions;
/// peer trust is enforced by AirRelay's numeric comparison pairing layer.
#[derive(Debug)]
struct LanSelfSignedVerifier;

impl ServerCertVerifier for LanSelfSignedVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    #[allow(
        deprecated,
        reason = "ring crypto provider used for pure-Rust cross-platform builds"
    )]
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        net::{IpAddr, Ipv4Addr, SocketAddr},
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };

    use relay_core::audio::{AudioConnectionStatus, AudioPlaybackSink};
    use relay_protocol::{
        discovery::DeviceId,
        media::{AudioCodec, DEFAULT_CHANNELS, PCM_SAMPLES_PER_CHANNEL},
    };

    use super::QuinnAudioTransport;

    struct CountingSink {
        samples_received: AtomicUsize,
    }

    impl AudioPlaybackSink for CountingSink {
        fn push_interleaved_stereo(&self, samples: &[f32]) -> bool {
            self.samples_received
                .fetch_add(samples.len(), Ordering::Relaxed);
            true
        }

        fn set_gain(&self, _gain: f32) {}
        fn set_muted(&self, _muted: bool) {}
    }

    #[test]
    fn streams_encrypted_opus_audio_frames_between_paired_peers() {
        let sender_id = DeviceId::new("win-sender").unwrap();
        let receiver_id = DeviceId::new("win-receiver").unwrap();
        let sink = Arc::new(CountingSink {
            samples_received: AtomicUsize::new(0),
        });
        let receiver = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            receiver_id.clone(),
            vec![sender_id.clone()],
            Some(Arc::clone(&sink) as Arc<dyn AudioPlaybackSink>),
        )
        .expect("receiver QUIC endpoint");

        let sender = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            sender_id,
            vec![receiver_id],
            None,
        )
        .expect("sender QUIC endpoint");
        sender.set_encrypted_transport(true);

        let (frame_tx, frame_rx) = mpsc::sync_channel::<Vec<f32>>(32);
        sender
            .start_sending(receiver.local_addr(), frame_rx)
            .expect("start_sending");

        // Feed 15 synthetic 5 ms stereo sine frames (75 ms total).
        let frame_len = PCM_SAMPLES_PER_CHANNEL * usize::from(DEFAULT_CHANNELS);
        let mut sine = Vec::with_capacity(frame_len);
        for i in 0..PCM_SAMPLES_PER_CHANNEL {
            let v = (std::f32::consts::TAU * 440.0 * (i as f32 / 48_000.0)).sin() * 0.5;
            sine.push(v);
            sine.push(v);
        }
        for _ in 0..15 {
            let _ = frame_tx.send(sine.clone());
            thread::sleep(Duration::from_millis(5));
        }

        let mut telemetry = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            receiver.poll_telemetry(&mut telemetry);
            if !telemetry.is_empty()
                && sink.samples_received.load(Ordering::Relaxed) >= frame_len * 5
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        assert!(
            sink.samples_received.load(Ordering::Relaxed) >= frame_len * 5,
            "expected decoded Opus frames at receiver playback sink"
        );
        let latest = telemetry
            .last()
            .expect("receiver should emit rate-limited audio telemetry");
        assert_eq!(
            latest.status,
            AudioConnectionStatus::Connected {
                codec: AudioCodec::Opus
            }
        );
        assert!(latest.metrics.bitrate_bps.unwrap_or(0) > 0);
        assert!(latest.metrics.packets_received >= 5);

        sender.stop();
        receiver.stop();
    }

    #[test]
    fn rejects_unpaired_peer_without_delivering_audio() {
        let rogue_id = DeviceId::new("win-rogue").unwrap();
        let receiver_id = DeviceId::new("win-receiver").unwrap();
        let sink = Arc::new(CountingSink {
            samples_received: AtomicUsize::new(0),
        });
        let receiver = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            receiver_id,
            vec![], // empty allowlist: no paired peers
            Some(Arc::clone(&sink) as Arc<dyn AudioPlaybackSink>),
        )
        .expect("receiver QUIC endpoint");

        let sender = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            rogue_id,
            vec![],
            None,
        )
        .expect("sender QUIC endpoint");

        let (frame_tx, frame_rx) = mpsc::sync_channel::<Vec<f32>>(16);
        sender
            .start_sending(receiver.local_addr(), frame_rx)
            .expect("start_sending");
        let frame_len = PCM_SAMPLES_PER_CHANNEL * usize::from(DEFAULT_CHANNELS);
        let _ = frame_tx.send(vec![0.5f32; frame_len]);

        let mut sender_telemetry = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            sender.poll_telemetry(&mut sender_telemetry);
            if sender_telemetry
                .iter()
                .any(|u| u.status == AudioConnectionStatus::RejectedUnpaired)
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        assert!(
            sender_telemetry
                .iter()
                .any(|u| u.status == AudioConnectionStatus::RejectedUnpaired),
            "unpaired sender should receive RejectedUnpaired status"
        );
        assert_eq!(
            sink.samples_received.load(Ordering::Relaxed),
            0,
            "unpaired peer must never deliver audio to playback sink"
        );

        sender.stop();
        receiver.stop();
    }

    #[test]
    fn exchanges_authenticated_remote_control_packets_and_rejects_unpaired() {
        use relay_protocol::control::RemoteControlPacket;

        let peer_a_id = DeviceId::new("pc-alpha").unwrap();
        let peer_b_id = DeviceId::new("pc-beta").unwrap();
        let rogue_id = DeviceId::new("pc-rogue").unwrap();

        let peer_b = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            peer_b_id.clone(),
            vec![peer_a_id.clone()],
            None,
        )
        .expect("peer B QUIC endpoint");

        let peer_a = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            peer_a_id.clone(),
            vec![peer_b_id],
            None,
        )
        .expect("peer A QUIC endpoint");

        let rogue = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            rogue_id,
            vec![],
            None,
        )
        .expect("rogue QUIC endpoint");

        // Unpaired rogue control packet must be rejected silently by peer B.
        rogue
            .send_control(
                peer_b.local_addr(),
                RemoteControlPacket::ApplyRole {
                    requester_listen_port: rogue.local_addr().port(),
                    want_peer_send: false,
                    want_peer_play: true,
                },
            )
            .expect("enqueue rogue control");

        // Paired peer A sends ApplyRole (switch peer B into OutputSpeaker / temporary speaker).
        let expected_packet = RemoteControlPacket::ApplyRole {
            requester_listen_port: peer_a.local_addr().port(),
            want_peer_send: false,
            want_peer_play: true,
        };
        peer_a
            .send_control(peer_b.local_addr(), expected_packet.clone())
            .expect("enqueue paired control");

        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            peer_b.poll_control_events(&mut received);
            if !received.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        assert_eq!(received.len(), 1);
        assert_eq!(received[0].peer_device_id, peer_a_id.as_str());
        assert_eq!(received[0].packet, expected_packet);

        peer_a.stop();
        peer_b.stop();
        rogue.stop();
    }

    #[test]
    fn streams_plain_lan_udp_from_two_concurrent_peers_independently() {
        use std::collections::HashMap;
        use std::sync::Mutex;

        struct PerPeerCountingSink {
            counts: Mutex<HashMap<String, usize>>,
        }

        impl AudioPlaybackSink for PerPeerCountingSink {
            fn push_interleaved_stereo(&self, _samples: &[f32]) -> bool {
                true
            }

            fn push_peer_interleaved_stereo(&self, peer_device_id: &str, samples: &[f32]) -> bool {
                if let Ok(mut guard) = self.counts.lock() {
                    *guard.entry(peer_device_id.to_string()).or_insert(0) += samples.len();
                }
                true
            }

            fn set_gain(&self, _gain: f32) {}
            fn set_muted(&self, _muted: bool) {}
        }

        let peer_a_id = DeviceId::new("ios-iphone-a").unwrap();
        let peer_b_id = DeviceId::new("win-laptop-b").unwrap();
        let receiver_id = DeviceId::new("win-studio-rx").unwrap();
        let sink = Arc::new(PerPeerCountingSink {
            counts: Mutex::new(HashMap::new()),
        });

        let receiver = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            receiver_id.clone(),
            vec![peer_a_id.clone(), peer_b_id.clone()],
            Some(Arc::clone(&sink) as Arc<dyn AudioPlaybackSink>),
        )
        .expect("receiver endpoint");

        let sender_a = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            peer_a_id.clone(),
            vec![receiver_id.clone()],
            None,
        )
        .expect("sender A");
        let sender_b = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            peer_b_id.clone(),
            vec![receiver_id],
            None,
        )
        .expect("sender B");

        assert!(!sender_a.is_encrypted_transport());
        assert!(!sender_b.is_encrypted_transport());

        let (tx_a, rx_a) = mpsc::sync_channel::<Vec<f32>>(32);
        let (tx_b, rx_b) = mpsc::sync_channel::<Vec<f32>>(32);
        sender_a.start_sending(receiver.local_addr(), rx_a).unwrap();
        sender_b.start_sending(receiver.local_addr(), rx_b).unwrap();

        let frame_len = PCM_SAMPLES_PER_CHANNEL * usize::from(DEFAULT_CHANNELS);
        let frame_a = vec![0.3f32; frame_len];
        let frame_b = vec![-0.3f32; frame_len];
        for _ in 0..15 {
            let _ = tx_a.send(frame_a.clone());
            let _ = tx_b.send(frame_b.clone());
            thread::sleep(Duration::from_millis(5));
        }

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let ok = sink.counts.lock().is_ok_and(|m| {
                m.get(peer_a_id.as_str()).copied().unwrap_or(0) >= frame_len * 5
                    && m.get(peer_b_id.as_str()).copied().unwrap_or(0) >= frame_len * 5
            });
            if ok {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        let counts = sink.counts.lock().unwrap();
        assert!(
            counts.get(peer_a_id.as_str()).copied().unwrap_or(0) >= frame_len * 5,
            "peer A plain UDP audio must arrive independently"
        );
        assert!(
            counts.get(peer_b_id.as_str()).copied().unwrap_or(0) >= frame_len * 5,
            "peer B plain UDP audio must arrive independently"
        );

        sender_a.stop();
        sender_b.stop();
        receiver.stop();
    }
}
