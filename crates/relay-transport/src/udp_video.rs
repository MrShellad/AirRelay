//! LAN UDP video receiver and H.264 Annex-B software decoder (`openh264`) for AirRelay PC.
//!
//! Receives MTU-safe `VideoChunkPacket` (`b"AV"`, `service_port + 2000`) datagrams emitted by
//! mobile camera capture or ReplayKit screen broadcast, enforces the paired-peer allowlist
//! (`NFR-04`), reassembles frames via `relay_core::video::VideoFrameReassembler`, decodes
//! H.264 Annex-B into BGRA8 on a dedicated background thread, and publishes only the latest
//! decoded frame to a non-blocking single-slot mailbox.

use std::{
    collections::HashSet,
    fmt,
    io::{ErrorKind, Read},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use openh264::{decoder::Decoder, formats::YUVSource};
use relay_core::video::{
    AssembledVideoFrame, CastFramePacer, DecodedBgraFrame, VideoDecodeError, VideoDecoder,
    VideoFrameReassembler, VideoTelemetry,
};
use relay_protocol::video::{
    VIDEO_FLAG_KEYFRAME, VIDEO_FLAG_SCREEN_BROADCAST, VIDEO_STREAM_HEADER_LEN, VideoChunkPacket,
    VideoStreamFrame, video_port_for,
};
use socket2::{Domain, Protocol, SockRef, Socket, Type};

const UDP_RECV_BUF_BYTES: usize = 65_536;
const UDP_SOCKET_RCVBUF_BYTES: usize = 4 * 1024 * 1024;
/// Bounded cast pacer queue depth: 8 frames (~133 ms at 60 fps) with keyframe-preserving
/// backpressure so reliable TCP streams play smoothly without unbounded latency buildup.
const DECODER_QUEUE_CAPACITY: usize = 8;
const TCP_CAST_BUFFER_US: u64 = 100_000;
const UDP_POLL_TIMEOUT: Duration = Duration::from_millis(25);
const DECODER_POLL_TIMEOUT: Duration = Duration::from_millis(40);
const VIDEO_STALE_TIMEOUT: Duration = Duration::from_millis(2_500);

type SharedPacer = Arc<(Mutex<CastFramePacer>, Condvar)>;

/// Errors returned when starting the LAN UDP video receiver.
#[derive(Debug)]
pub enum UdpVideoError {
    Bind(String),
    DecoderInit(String),
    ThreadSpawn(String),
}

impl fmt::Display for UdpVideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bind(msg) => write!(f, "UDP 视频接收端口绑定失败：{msg}"),
            Self::DecoderInit(msg) => write!(f, "H.264 解码器初始化失败：{msg}"),
            Self::ThreadSpawn(msg) => write!(f, "视频接收线程启动失败：{msg}"),
        }
    }
}

impl std::error::Error for UdpVideoError {}

/// Latest decoded video frame in native BGRA8 pixel order ready for GPU upload.
#[derive(Clone, Debug)]
pub struct DecodedVideoFrame {
    pub device_id: String,
    pub frame_id: u32,
    /// Capture time on the sender's monotonic media clock, in microseconds.
    pub capture_timestamp_us: u64,
    pub width: u32,
    pub height: u32,
    pub is_screen_broadcast: bool,
    /// Tightly packed BGRA8 (`width * height * 4` bytes) matching GPUI `RenderImage` directly.
    pub bgra_pixels: Vec<u8>,
}

/// Lock-free RX-side counters shared between the TCP/UDP receive threads and decoder thread.
#[derive(Default)]
struct VideoRxCounters {
    chunks_total: AtomicU64,
    bytes_total: AtomicU64,
    frames_assembled_total: AtomicU64,
    frames_dropped_total: AtomicU64,
    decoder_gap_total: AtomicU64,
    queue_dropped_total: AtomicU64,
    last_rx_was_tcp: AtomicBool,
}

/// Cross-platform software H.264 Annex-B decoder fallback powered by `openh264`.
pub struct OpenH264Decoder {
    inner: Decoder,
}

impl OpenH264Decoder {
    pub fn new() -> Result<Self, VideoDecodeError> {
        let inner = Decoder::new().map_err(|err| VideoDecodeError(format!("{err:?}")))?;
        Ok(Self { inner })
    }
}

impl VideoDecoder for OpenH264Decoder {
    fn backend_name(&self) -> &str {
        "OpenH264 (SW)"
    }

    fn decode(
        &mut self,
        annex_b: &[u8],
        _capture_timestamp_us: u64,
    ) -> Result<Option<DecodedBgraFrame>, VideoDecodeError> {
        match self.inner.decode(annex_b) {
            Ok(Some(yuv)) => {
                let (w, h) = yuv.dimensions();
                if w == 0 || h == 0 {
                    return Ok(None);
                }
                let mut pixels = vec![0u8; w * h * 4];
                yuv.write_rgba8(&mut pixels);
                for px in pixels.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                Ok(Some(DecodedBgraFrame {
                    width: w as u32,
                    height: h as u32,
                    bgra_pixels: pixels,
                }))
            }
            Ok(None) => Ok(None),
            Err(err) => Err(VideoDecodeError(format!("{err:?}"))),
        }
    }
}

/// Active LAN dual-stack (reliable TCP `b"AVS1"` + legacy UDP `b"AV"`) video receiver
/// and H.264 Annex-B decoder handle.
pub struct UdpVideoReceiver {
    local_addr: SocketAddr,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    latest_frame: Arc<Mutex<Option<DecodedVideoFrame>>>,
    telemetry: Arc<Mutex<VideoTelemetry>>,
    pacer: SharedPacer,
    stop_flag: Arc<AtomicBool>,
    rx_worker: Mutex<Option<JoinHandle<()>>>,
    tcp_worker: Mutex<Option<JoinHandle<()>>>,
    dec_worker: Mutex<Option<JoinHandle<()>>>,
}

impl UdpVideoReceiver {
    /// Binds `0.0.0.0:video_port_for(service_port)` with the default `OpenH264Decoder` fallback.
    pub fn start(
        service_port: u16,
        allowed_peers: impl IntoIterator<Item = String>,
    ) -> Result<Self, UdpVideoError> {
        let decoder = OpenH264Decoder::new().map_err(|err| UdpVideoError::DecoderInit(err.0))?;
        Self::start_with_decoder(service_port, allowed_peers, Box::new(decoder))
    }

    /// Binds `0.0.0.0:video_port_for(service_port)` with an injected platform or software decoder.
    pub fn start_with_decoder(
        service_port: u16,
        allowed_peers: impl IntoIterator<Item = String>,
        decoder: Box<dyn VideoDecoder>,
    ) -> Result<Self, UdpVideoError> {
        let port = video_port_for(service_port);
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
        Self::start_on_with_decoder(bind_addr, allowed_peers, decoder)
    }

    /// Binds an explicit local UDP address with the default `OpenH264Decoder` fallback.
    pub fn start_on(
        bind_addr: SocketAddr,
        allowed_peers: impl IntoIterator<Item = String>,
    ) -> Result<Self, UdpVideoError> {
        let decoder = OpenH264Decoder::new().map_err(|err| UdpVideoError::DecoderInit(err.0))?;
        Self::start_on_with_decoder(bind_addr, allowed_peers, Box::new(decoder))
    }

    /// Binds an explicit local UDP address with an injected `VideoDecoder` implementation.
    pub fn start_on_with_decoder(
        bind_addr: SocketAddr,
        allowed_peers: impl IntoIterator<Item = String>,
        decoder: Box<dyn VideoDecoder>,
    ) -> Result<Self, UdpVideoError> {
        let socket: UdpSocket = if bind_addr.ip().is_unspecified() {
            crate::dual_stack::bind_dual_stack_udp(bind_addr.port(), Some(UDP_SOCKET_RCVBUF_BYTES))
                .map_err(|err| UdpVideoError::Bind(err.to_string()))?
        } else {
            let domain = match bind_addr {
                SocketAddr::V4(_) => Domain::IPV4,
                SocketAddr::V6(_) => Domain::IPV6,
            };
            let raw_socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))
                .map_err(|err| UdpVideoError::Bind(err.to_string()))?;
            let _ = raw_socket.set_recv_buffer_size(UDP_SOCKET_RCVBUF_BYTES);
            raw_socket
                .bind(&bind_addr.into())
                .map_err(|err| UdpVideoError::Bind(err.to_string()))?;
            raw_socket.into()
        };
        let local_addr = socket
            .local_addr()
            .map_err(|err| UdpVideoError::Bind(err.to_string()))?;
        let _ = socket.set_read_timeout(Some(UDP_POLL_TIMEOUT));

        let backend_name = decoder.backend_name().to_string();
        let allowed_peers = Arc::new(RwLock::new(allowed_peers.into_iter().collect()));
        let latest_frame = Arc::new(Mutex::new(None));
        let telemetry = Arc::new(Mutex::new(VideoTelemetry {
            decoder_backend: backend_name,
            ..VideoTelemetry::default()
        }));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let counters = Arc::new(VideoRxCounters::default());
        let clock_epoch = Instant::now();
        let pacer: SharedPacer = Arc::new((
            Mutex::new(CastFramePacer::new(
                DECODER_QUEUE_CAPACITY,
                TCP_CAST_BUFFER_US,
            )),
            Condvar::new(),
        ));

        let allowed_for_rx = Arc::clone(&allowed_peers);
        let counters_for_rx = Arc::clone(&counters);
        let stop_for_rx = Arc::clone(&stop_flag);
        let pacer_for_rx = Arc::clone(&pacer);
        let rx_worker = thread::Builder::new()
            .name("airrelay-udp-video-rx".into())
            .spawn(move || {
                run_video_rx_thread(
                    socket,
                    allowed_for_rx,
                    pacer_for_rx,
                    clock_epoch,
                    counters_for_rx,
                    stop_for_rx,
                );
            })
            .map_err(|err| UdpVideoError::ThreadSpawn(err.to_string()))?;

        let tcp_listener_res = if bind_addr.ip().is_unspecified() {
            crate::dual_stack::bind_dual_stack_tcp(local_addr.port())
        } else {
            TcpListener::bind(local_addr)
        };
        let tcp_worker = match tcp_listener_res {
            Ok(listener) => {
                let _ = listener.set_nonblocking(true);
                let allowed_for_tcp = Arc::clone(&allowed_peers);
                let counters_for_tcp = Arc::clone(&counters);
                let stop_for_tcp = Arc::clone(&stop_flag);
                let pacer_for_tcp = Arc::clone(&pacer);
                thread::Builder::new()
                    .name("airrelay-tcp-video-rx".into())
                    .spawn(move || {
                        run_video_tcp_accept_thread(
                            listener,
                            allowed_for_tcp,
                            pacer_for_tcp,
                            clock_epoch,
                            counters_for_tcp,
                            stop_for_tcp,
                        );
                    })
                    .ok()
            }
            Err(_) => None,
        };

        let frame_for_dec = Arc::clone(&latest_frame);
        let telemetry_for_dec = Arc::clone(&telemetry);
        let counters_for_dec = Arc::clone(&counters);
        let stop_for_dec = Arc::clone(&stop_flag);
        let pacer_for_dec = Arc::clone(&pacer);
        let dec_worker = thread::Builder::new()
            .name("airrelay-udp-video-dec".into())
            .spawn(move || {
                run_video_decode_thread(
                    decoder,
                    pacer_for_dec,
                    clock_epoch,
                    frame_for_dec,
                    telemetry_for_dec,
                    counters_for_dec,
                    stop_for_dec,
                );
            })
            .map_err(|err| {
                stop_flag.store(true, Ordering::Release);
                pacer.1.notify_all();
                UdpVideoError::ThreadSpawn(err.to_string())
            })?;

        Ok(Self {
            local_addr,
            allowed_peers,
            latest_frame,
            telemetry,
            pacer,
            stop_flag,
            rx_worker: Mutex::new(Some(rx_worker)),
            tcp_worker: Mutex::new(tcp_worker),
            dec_worker: Mutex::new(Some(dec_worker)),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Replaces the paired-peer allowlist checked on every incoming video chunk (`NFR-04`).
    pub fn set_allowed_peers(&self, peers: impl IntoIterator<Item = String>) {
        if let Ok(mut guard) = self.allowed_peers.write() {
            guard.clear();
            guard.extend(peers);
        }
    }

    /// Non-blocking take of the newest decoded BGRA8 frame, if one has arrived since last poll.
    pub fn take_latest_frame(&self) -> Option<DecodedVideoFrame> {
        self.latest_frame
            .try_lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    /// Non-blocking snapshot of real-time video reception telemetry.
    pub fn telemetry(&self) -> VideoTelemetry {
        self.telemetry
            .try_lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Release);
        self.pacer.1.notify_all();
        if let Ok(mut guard) = self.rx_worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
        if let Ok(mut guard) = self.tcp_worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
        if let Ok(mut guard) = self.dec_worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for UdpVideoReceiver {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Dedicated UDP receive & chunk reassembly thread — never blocked by H.264 decoding.
fn run_video_rx_thread(
    socket: UdpSocket,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    pacer: SharedPacer,
    clock_epoch: Instant,
    counters: Arc<VideoRxCounters>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut recv_buf = vec![0u8; UDP_RECV_BUF_BYTES];
    let mut reassembler = VideoFrameReassembler::new();

    while !stop_flag.load(Ordering::Acquire) {
        match socket.recv_from(&mut recv_buf) {
            Ok((len, _src_addr)) => {
                let Ok(pkt) = VideoChunkPacket::decode(&recv_buf[..len]) else {
                    continue;
                };
                let is_allowed = allowed_peers
                    .read()
                    .map(|set| set.contains(&pkt.device_id))
                    .unwrap_or(false);
                if !is_allowed {
                    continue;
                }

                counters.last_rx_was_tcp.store(false, Ordering::Relaxed);
                counters.chunks_total.fetch_add(1, Ordering::Relaxed);
                counters
                    .bytes_total
                    .fetch_add(len as u64, Ordering::Relaxed);

                let assembled = reassembler.push_chunk(pkt);
                counters
                    .frames_dropped_total
                    .store(reassembler.frames_dropped(), Ordering::Relaxed);

                if let Some(frame) = assembled {
                    counters
                        .frames_assembled_total
                        .fetch_add(1, Ordering::Relaxed);
                    let now_us = clock_epoch.elapsed().as_micros() as u64;
                    if let Ok(mut guard) = pacer.0.lock() {
                        // Legacy UDP path prioritizes minimal playout delay.
                        guard.set_target_buffer_us(0);
                        let dropped = guard.push(frame, now_us);
                        if dropped > 0 {
                            counters
                                .queue_dropped_total
                                .fetch_add(dropped, Ordering::Relaxed);
                        }
                        pacer.1.notify_one();
                    }
                }
            }
            Err(_) => {
                // Read timeout or transient OS error: loop and recheck stop_flag.
            }
        }
    }
}

/// Reliable LAN TCP video stream listener (`b"AVS1"` length-prefixed frames) eliminating
/// wireless UDP chunk loss and H.264 macroblock smearing.
fn run_video_tcp_accept_thread(
    listener: TcpListener,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    pacer: SharedPacer,
    clock_epoch: Instant,
    counters: Arc<VideoRxCounters>,
    stop_flag: Arc<AtomicBool>,
) {
    while !stop_flag.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _peer_addr)) => {
                handle_video_tcp_stream(
                    stream,
                    &allowed_peers,
                    &pacer,
                    clock_epoch,
                    &counters,
                    &stop_flag,
                );
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn handle_video_tcp_stream(
    mut stream: TcpStream,
    allowed_peers: &Arc<RwLock<HashSet<String>>>,
    pacer: &SharedPacer,
    clock_epoch: Instant,
    counters: &Arc<VideoRxCounters>,
    stop_flag: &Arc<AtomicBool>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = SockRef::from(&stream).set_recv_buffer_size(UDP_SOCKET_RCVBUF_BYTES);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));

    let mut header_buf = [0u8; VIDEO_STREAM_HEADER_LEN];
    let mut id_buf = Vec::with_capacity(64);

    while !stop_flag.load(Ordering::Acquire) {
        if !read_exact_interruptible(&mut stream, &mut header_buf, stop_flag) {
            break;
        }
        let Ok(header) = VideoStreamFrame::decode_header(&header_buf) else {
            break;
        };
        id_buf.resize(header.device_id_len, 0);
        if !read_exact_interruptible(&mut stream, &mut id_buf, stop_flag) {
            break;
        }
        let Ok(device_id) = String::from_utf8(id_buf.clone()) else {
            break;
        };
        let is_allowed = allowed_peers
            .read()
            .map(|set| set.contains(&device_id))
            .unwrap_or(false);
        if !is_allowed {
            break;
        }

        let mut payload = vec![0u8; header.payload_len];
        if !read_exact_interruptible(&mut stream, &mut payload, stop_flag) {
            break;
        }

        let wire_bytes =
            (VIDEO_STREAM_HEADER_LEN + header.device_id_len + header.payload_len) as u64;
        counters.last_rx_was_tcp.store(true, Ordering::Relaxed);
        counters.chunks_total.fetch_add(1, Ordering::Relaxed);
        counters
            .bytes_total
            .fetch_add(wire_bytes, Ordering::Relaxed);
        counters
            .frames_assembled_total
            .fetch_add(1, Ordering::Relaxed);

        let assembled = AssembledVideoFrame {
            device_id,
            frame_id: header.frame_id,
            timestamp_us: header.timestamp_us,
            width: header.width,
            height: header.height,
            codec: header.codec,
            is_keyframe: (header.flags & VIDEO_FLAG_KEYFRAME) != 0,
            is_screen_broadcast: (header.flags & VIDEO_FLAG_SCREEN_BROADCAST) != 0,
            annex_b_data: payload,
        };
        let now_us = clock_epoch.elapsed().as_micros() as u64;
        if let Ok(mut guard) = pacer.0.lock() {
            // Reliable TCP cast stream uses bounded PTS pacing (~100 ms) for smooth cadence.
            guard.set_target_buffer_us(TCP_CAST_BUFFER_US);
            let dropped = guard.push(assembled, now_us);
            if dropped > 0 {
                counters
                    .queue_dropped_total
                    .fetch_add(dropped, Ordering::Relaxed);
            }
            pacer.1.notify_one();
        }
    }
}

fn read_exact_interruptible(
    stream: &mut TcpStream,
    mut buf: &mut [u8],
    stop_flag: &Arc<AtomicBool>,
) -> bool {
    while !buf.is_empty() {
        if stop_flag.load(Ordering::Acquire) {
            return false;
        }
        match stream.read(buf) {
            Ok(0) => return false,
            Ok(n) => buf = &mut buf[n..],
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => return false,
        }
    }
    true
}

/// Dedicated H.264 Annex-B decoder & telemetry publisher thread.
fn run_video_decode_thread(
    mut decoder: Box<dyn VideoDecoder>,
    pacer: SharedPacer,
    clock_epoch: Instant,
    latest_frame: Arc<Mutex<Option<DecodedVideoFrame>>>,
    telemetry: Arc<Mutex<VideoTelemetry>>,
    counters: Arc<VideoRxCounters>,
    stop_flag: Arc<AtomicBool>,
) {
    let backend_name = decoder.backend_name().to_string();
    let mut decode_errors: u64 = 0;
    let mut last_fed_peer: Option<String> = None;
    let mut last_fed_frame_id: Option<u32> = None;
    let mut awaiting_keyframe = false;

    let mut window_start = Instant::now();
    let mut prev_chunks: u64 = 0;
    let mut prev_bytes: u64 = 0;
    let mut prev_assembled: u64 = 0;
    let mut window_decoded_frames: u64 = 0;
    let mut window_decode_us: u64 = 0;
    let mut last_frame_at: Option<Instant> = None;
    let mut last_peer_id: Option<String> = None;
    let mut last_screen_broadcast = false;
    let mut last_width: u16 = 0;
    let mut last_height: u16 = 0;

    while !stop_flag.load(Ordering::Acquire) {
        let next_frame = {
            let Ok(mut guard) = pacer.0.lock() else {
                break;
            };
            let now_us = clock_epoch.elapsed().as_micros() as u64;
            if let Some(frame) = guard.pop_ready(now_us) {
                Some(frame)
            } else {
                let wait_dur = guard
                    .next_due_delay_us(now_us)
                    .map(|us| Duration::from_micros(us).min(DECODER_POLL_TIMEOUT))
                    .unwrap_or(DECODER_POLL_TIMEOUT);
                let Ok((mut guard, _)) = pacer.1.wait_timeout(guard, wait_dur) else {
                    break;
                };
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let now_us = clock_epoch.elapsed().as_micros() as u64;
                guard.pop_ready(now_us)
            }
        };

        if let Some(assembled) = next_frame {
            // Enforce H.264 reference-chain integrity: never feed a P-frame after a frame gap
            // (network drop or queue drop), otherwise motion vectors smear/corrupt moving scenes.
            let peer_changed = last_fed_peer.as_deref() != Some(assembled.device_id.as_str());
            let counter_restarted =
                last_fed_frame_id.is_some_and(|prev| assembled.frame_id <= 2 && prev > 10);
            if peer_changed || counter_restarted {
                last_fed_peer = Some(assembled.device_id.clone());
                last_fed_frame_id = None;
                awaiting_keyframe = !assembled.is_keyframe;
                if awaiting_keyframe {
                    counters.decoder_gap_total.fetch_add(1, Ordering::Relaxed);
                }
            } else if let Some(prev_id) = last_fed_frame_id
                && assembled.frame_id != prev_id.wrapping_add(1)
                && !assembled.is_keyframe
            {
                if !awaiting_keyframe {
                    counters.decoder_gap_total.fetch_add(1, Ordering::Relaxed);
                }
                awaiting_keyframe = true;
            }

            if awaiting_keyframe {
                if assembled.is_keyframe {
                    awaiting_keyframe = false;
                } else {
                    continue;
                }
            }
            last_fed_frame_id = Some(assembled.frame_id);

            let dec_start = Instant::now();
            match decoder.decode(&assembled.annex_b_data, assembled.timestamp_us) {
                Ok(Some(decoded)) => {
                    if decoded.width == 0 || decoded.height == 0 {
                        continue;
                    }
                    let dec_us = dec_start.elapsed().as_micros() as u64;
                    window_decode_us = window_decode_us.saturating_add(dec_us);
                    window_decoded_frames = window_decoded_frames.saturating_add(1);

                    last_frame_at = Some(Instant::now());
                    last_peer_id = Some(assembled.device_id.clone());
                    last_screen_broadcast = assembled.is_screen_broadcast;
                    last_width = u16::try_from(decoded.width).unwrap_or(assembled.width);
                    last_height = u16::try_from(decoded.height).unwrap_or(assembled.height);

                    if let Ok(mut slot) = latest_frame.lock() {
                        *slot = Some(DecodedVideoFrame {
                            device_id: assembled.device_id,
                            frame_id: assembled.frame_id,
                            capture_timestamp_us: assembled.timestamp_us,
                            width: decoded.width,
                            height: decoded.height,
                            is_screen_broadcast: assembled.is_screen_broadcast,
                            bgra_pixels: decoded.bgra_pixels,
                        });
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    decode_errors = decode_errors.saturating_add(1);
                }
            }
        }

        let elapsed = window_start.elapsed();
        let active = last_frame_at.is_some_and(|t| t.elapsed() < VIDEO_STALE_TIMEOUT);
        let cur_chunks = counters.chunks_total.load(Ordering::Relaxed);
        let cur_bytes = counters.bytes_total.load(Ordering::Relaxed);
        let cur_assembled = counters.frames_assembled_total.load(Ordering::Relaxed);
        let cur_dropped = counters
            .frames_dropped_total
            .load(Ordering::Relaxed)
            .saturating_add(counters.decoder_gap_total.load(Ordering::Relaxed));
        let cur_queue_dropped = counters.queue_dropped_total.load(Ordering::Relaxed);

        if elapsed >= Duration::from_millis(800) {
            let secs = elapsed.as_secs_f64().max(0.001);
            let delta_chunks = cur_chunks.saturating_sub(prev_chunks);
            let delta_bytes = cur_bytes.saturating_sub(prev_bytes);
            let delta_assembled = cur_assembled.saturating_sub(prev_assembled);

            let chunks_per_sec = (delta_chunks as f64 / secs).round().min(u32::MAX as f64) as u32;
            let assembled_fps = (delta_assembled as f64 / secs).round().min(240.0) as u16;
            let (fps, bitrate_bps, avg_decode_ms) = if active {
                let avg_ms = (window_decode_us
                    .checked_div(window_decoded_frames)
                    .unwrap_or(0)
                    / 1000)
                    .min(u16::MAX as u64) as u16;
                (
                    (window_decoded_frames as f64 / secs).round().min(240.0) as u16,
                    ((delta_bytes * 8) as f64 / secs) as u64,
                    avg_ms,
                )
            } else {
                (0, ((delta_bytes * 8) as f64 / secs) as u64, 0)
            };

            window_start = Instant::now();
            prev_chunks = cur_chunks;
            prev_bytes = cur_bytes;
            prev_assembled = cur_assembled;
            window_decoded_frames = 0;
            window_decode_us = 0;

            let transport_mode = if counters.last_rx_was_tcp.load(Ordering::Relaxed) {
                "TCP".to_string()
            } else {
                "UDP".to_string()
            };
            if let Ok(mut guard) = telemetry.lock() {
                *guard = VideoTelemetry {
                    active,
                    peer_device_id: if active { last_peer_id.clone() } else { None },
                    is_screen_broadcast: active && last_screen_broadcast,
                    transport_mode,
                    decoder_backend: backend_name.clone(),
                    width: if active { last_width } else { 0 },
                    height: if active { last_height } else { 0 },
                    fps,
                    assembled_fps,
                    chunks_per_sec,
                    bitrate_bps,
                    frames_received: cur_assembled,
                    frames_dropped: cur_dropped,
                    queue_dropped: cur_queue_dropped,
                    decode_errors,
                    avg_decode_ms,
                };
            }
        } else if active
            && let Ok(mut guard) = telemetry.lock()
            && !guard.active
        {
            // Publish immediately on the very first decoded frame without waiting 800 ms.
            guard.active = true;
            guard.peer_device_id = last_peer_id.clone();
            guard.is_screen_broadcast = last_screen_broadcast;
            guard.decoder_backend = backend_name.clone();
            guard.width = last_width;
            guard.height = last_height;
            guard.frames_received = cur_assembled;
            guard.frames_dropped = cur_dropped;
            guard.queue_dropped = cur_queue_dropped;
            guard.decode_errors = decode_errors;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
        thread,
        time::{Duration, Instant},
    };

    use openh264::{
        encoder::Encoder,
        formats::{RgbSliceU8, YUVBuffer},
    };
    use relay_protocol::{
        PROTOCOL_MAJOR,
        video::{VIDEO_FLAG_KEYFRAME, VIDEO_FLAG_SCREEN_BROADCAST, VideoChunkPacket, VideoCodec},
    };

    use super::UdpVideoReceiver;

    #[test]
    fn receives_chunked_h264_annexb_over_udp_and_rejects_unpaired_peer() {
        let receiver = UdpVideoReceiver::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            vec!["ios-paired".to_string()],
        )
        .expect("video receiver starts");
        let target_addr = receiver.local_addr();

        // Encode a real 128x96 green frame to H.264 Annex-B via OpenH264.
        let (w, h) = (128usize, 96usize);
        let mut rgb = vec![0u8; w * h * 3];
        for px in rgb.chunks_exact_mut(3) {
            px[0] = 20;
            px[1] = 210;
            px[2] = 40;
        }
        let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(&rgb, (w, h)));
        let mut encoder = Encoder::new().expect("encoder init");
        let bitstream = encoder.encode(&yuv).expect("encode frame");
        let annex_b = bitstream.to_vec();
        assert!(!annex_b.is_empty());

        let sender = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .expect("sender socket");

        // 1. Unpaired sender must be dropped silently.
        let unpaired_pkt = VideoChunkPacket {
            protocol_major: PROTOCOL_MAJOR,
            frame_id: 1,
            chunk_index: 0,
            chunk_count: 1,
            timestamp_us: 1_000,
            width: w as u16,
            height: h as u16,
            codec: VideoCodec::H264AnnexB,
            flags: VIDEO_FLAG_KEYFRAME,
            device_id: "ios-intruder".into(),
            payload: annex_b.clone(),
        };
        sender
            .send_to(&unpaired_pkt.encode(), target_addr)
            .expect("send unpaired");
        thread::sleep(Duration::from_millis(60));
        assert!(receiver.take_latest_frame().is_none());

        // 2. Paired sender splits into MTU-safe chunks (matching iOS VideoUdpSender) and decodes to BGRA8.
        let chunk_size = 512usize;
        let chunks: Vec<&[u8]> = annex_b.chunks(chunk_size).collect();
        let chunk_count = chunks.len() as u16;
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let pkt = VideoChunkPacket {
                protocol_major: PROTOCOL_MAJOR,
                frame_id: 2,
                chunk_index: idx as u16,
                chunk_count,
                timestamp_us: 33_333,
                width: w as u16,
                height: h as u16,
                codec: VideoCodec::H264AnnexB,
                flags: VIDEO_FLAG_KEYFRAME | VIDEO_FLAG_SCREEN_BROADCAST,
                device_id: "ios-paired".into(),
                payload: chunk.to_vec(),
            };
            sender
                .send_to(&pkt.encode(), target_addr)
                .expect("send paired chunk");
        }

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut decoded = None;
        while Instant::now() < deadline {
            if let Some(frame) = receiver.take_latest_frame() {
                decoded = Some(frame);
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }

        let frame = decoded.expect("should decode paired H.264 frame over UDP");
        assert_eq!(frame.device_id, "ios-paired");
        assert_eq!(frame.capture_timestamp_us, 33_333);
        assert_eq!(frame.width, w as u32);
        assert_eq!(frame.height, h as u32);
        assert!(frame.is_screen_broadcast);
        assert_eq!(frame.bgra_pixels.len(), w * h * 4);
        // Verify center pixel is green in BGRA order (G >> R and G >> B).
        let center = ((h / 2) * w + (w / 2)) * 4;
        let (b, g, r, a) = (
            frame.bgra_pixels[center],
            frame.bgra_pixels[center + 1],
            frame.bgra_pixels[center + 2],
            frame.bgra_pixels[center + 3],
        );
        assert_eq!(a, 255);
        assert!(
            g > 150 && g > r + 80 && g > b + 80,
            "unexpected BGRA: {b},{g},{r}"
        );

        receiver.stop();
    }

    #[test]
    fn receives_reliable_tcp_cast_stream_with_pts_pacing() {
        use relay_protocol::video::VideoStreamFrame;
        use std::{io::Write, net::TcpStream};

        let receiver = UdpVideoReceiver::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            vec!["ios-cast".to_string()],
        )
        .expect("video receiver starts");
        let target_addr = receiver.local_addr();

        let (w, h) = (128usize, 96usize);
        let mut rgb = vec![0u8; w * h * 3];
        for px in rgb.chunks_exact_mut(3) {
            px[0] = 30;
            px[1] = 120;
            px[2] = 220;
        }
        let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(&rgb, (w, h)));
        let mut encoder = Encoder::new().expect("encoder init");
        let annex_b = encoder.encode(&yuv).expect("encode frame").to_vec();

        let mut stream = TcpStream::connect(target_addr).expect("tcp cast connect");
        let frame = VideoStreamFrame {
            protocol_major: PROTOCOL_MAJOR,
            frame_id: 1,
            timestamp_us: 100_000,
            width: w as u16,
            height: h as u16,
            codec: VideoCodec::H264AnnexB,
            flags: VIDEO_FLAG_KEYFRAME | VIDEO_FLAG_SCREEN_BROADCAST,
            device_id: "ios-cast".into(),
            payload: annex_b,
        };
        stream.write_all(&frame.encode()).expect("write tcp frame");
        stream.flush().expect("flush tcp frame");

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut decoded = None;
        while Instant::now() < deadline {
            if let Some(f) = receiver.take_latest_frame() {
                decoded = Some(f);
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }

        let decoded = decoded.expect("should decode reliable TCP cast frame");
        assert_eq!(decoded.device_id, "ios-cast");
        assert_eq!(decoded.width, w as u32);
        assert_eq!(decoded.height, h as u32);
        assert!(decoded.is_screen_broadcast);

        receiver.stop();
    }
}
