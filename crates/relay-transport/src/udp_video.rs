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
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use openh264::{decoder::Decoder, formats::YUVSource};
use relay_core::video::{VideoFrameReassembler, VideoTelemetry};
use relay_protocol::video::{VideoChunkPacket, video_port_for};

const UDP_RECV_BUF_BYTES: usize = 65_536;
const UDP_POLL_TIMEOUT: Duration = Duration::from_millis(25);
const VIDEO_STALE_TIMEOUT: Duration = Duration::from_millis(2_500);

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
    pub width: u32,
    pub height: u32,
    pub is_screen_broadcast: bool,
    /// Tightly packed BGRA8 (`width * height * 4` bytes) matching GPUI `RenderImage` directly.
    pub bgra_pixels: Vec<u8>,
}

/// Active LAN UDP video receiver & H.264 Annex-B decoder handle.
pub struct UdpVideoReceiver {
    local_addr: SocketAddr,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    latest_frame: Arc<Mutex<Option<DecodedVideoFrame>>>,
    telemetry: Arc<Mutex<VideoTelemetry>>,
    stop_flag: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl UdpVideoReceiver {
    /// Binds `0.0.0.0:video_port_for(service_port)` and starts receiving H.264 Annex-B video.
    pub fn start(
        service_port: u16,
        allowed_peers: impl IntoIterator<Item = String>,
    ) -> Result<Self, UdpVideoError> {
        let port = video_port_for(service_port);
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
        Self::start_on(bind_addr, allowed_peers)
    }

    /// Binds an explicit local UDP address (primarily for deterministic multi-instance tests).
    pub fn start_on(
        bind_addr: SocketAddr,
        allowed_peers: impl IntoIterator<Item = String>,
    ) -> Result<Self, UdpVideoError> {
        let socket =
            UdpSocket::bind(bind_addr).map_err(|err| UdpVideoError::Bind(err.to_string()))?;
        let local_addr = socket
            .local_addr()
            .map_err(|err| UdpVideoError::Bind(err.to_string()))?;
        let _ = socket.set_read_timeout(Some(UDP_POLL_TIMEOUT));

        let decoder =
            Decoder::new().map_err(|err| UdpVideoError::DecoderInit(format!("{err:?}")))?;

        let allowed_peers = Arc::new(RwLock::new(allowed_peers.into_iter().collect()));
        let latest_frame = Arc::new(Mutex::new(None));
        let telemetry = Arc::new(Mutex::new(VideoTelemetry::default()));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let allowed_for_worker = Arc::clone(&allowed_peers);
        let frame_for_worker = Arc::clone(&latest_frame);
        let telemetry_for_worker = Arc::clone(&telemetry);
        let stop_for_worker = Arc::clone(&stop_flag);

        let worker = thread::Builder::new()
            .name("airrelay-udp-video-rx".into())
            .spawn(move || {
                run_video_rx_loop(
                    socket,
                    decoder,
                    allowed_for_worker,
                    frame_for_worker,
                    telemetry_for_worker,
                    stop_for_worker,
                );
            })
            .map_err(|err| UdpVideoError::ThreadSpawn(err.to_string()))?;

        Ok(Self {
            local_addr,
            allowed_peers,
            latest_frame,
            telemetry,
            stop_flag,
            worker: Mutex::new(Some(worker)),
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
        if let Ok(mut guard) = self.worker.lock()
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

fn run_video_rx_loop(
    socket: UdpSocket,
    mut decoder: Decoder,
    allowed_peers: Arc<RwLock<HashSet<String>>>,
    latest_frame: Arc<Mutex<Option<DecodedVideoFrame>>>,
    telemetry: Arc<Mutex<VideoTelemetry>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut recv_buf = vec![0u8; UDP_RECV_BUF_BYTES];
    let mut reassembler = VideoFrameReassembler::new();
    let mut decode_errors: u64 = 0;

    let mut window_start = Instant::now();
    let mut window_bytes: u64 = 0;
    let mut window_frames: u64 = 0;
    let mut last_frame_at: Option<Instant> = None;
    let mut last_peer_id: Option<String> = None;
    let mut last_screen_broadcast = false;
    let mut last_width: u16 = 0;
    let mut last_height: u16 = 0;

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

                window_bytes = window_bytes.saturating_add(len as u64);

                let Some(assembled) = reassembler.push_chunk(pkt) else {
                    continue;
                };

                match decoder.decode(&assembled.annex_b_data) {
                    Ok(Some(yuv)) => {
                        let (w, h) = yuv.dimensions();
                        if w == 0 || h == 0 {
                            continue;
                        }
                        let mut pixels = vec![0u8; w * h * 4];
                        yuv.write_rgba8(&mut pixels);
                        // Convert RGBA -> BGRA in place for zero-copy GPUI RenderImage upload.
                        for px in pixels.chunks_exact_mut(4) {
                            px.swap(0, 2);
                        }

                        last_frame_at = Some(Instant::now());
                        last_peer_id = Some(assembled.device_id.clone());
                        last_screen_broadcast = assembled.is_screen_broadcast;
                        last_width = u16::try_from(w).unwrap_or(assembled.width);
                        last_height = u16::try_from(h).unwrap_or(assembled.height);
                        window_frames = window_frames.saturating_add(1);

                        if let Ok(mut slot) = latest_frame.lock() {
                            *slot = Some(DecodedVideoFrame {
                                device_id: assembled.device_id,
                                frame_id: assembled.frame_id,
                                width: w as u32,
                                height: h as u32,
                                is_screen_broadcast: assembled.is_screen_broadcast,
                                bgra_pixels: pixels,
                            });
                        }
                    }
                    Ok(None) => {}
                    Err(_) => {
                        decode_errors = decode_errors.saturating_add(1);
                    }
                }
            }
            Err(_) => {
                // Read timeout or transient OS error: roll telemetry & check stale timeout.
            }
        }

        let elapsed = window_start.elapsed();
        let active = last_frame_at.is_some_and(|t| t.elapsed() < VIDEO_STALE_TIMEOUT);
        if elapsed >= Duration::from_millis(800) {
            let (fps, bitrate_bps) = if active {
                let secs = elapsed.as_secs_f64().max(0.001);
                (
                    (window_frames as f64 / secs).round().min(240.0) as u16,
                    ((window_bytes * 8) as f64 / secs) as u64,
                )
            } else {
                (0, 0)
            };
            window_start = Instant::now();
            window_bytes = 0;
            window_frames = 0;

            if let Ok(mut guard) = telemetry.lock() {
                *guard = VideoTelemetry {
                    active,
                    peer_device_id: if active { last_peer_id.clone() } else { None },
                    is_screen_broadcast: active && last_screen_broadcast,
                    width: if active { last_width } else { 0 },
                    height: if active { last_height } else { 0 },
                    fps,
                    bitrate_bps,
                    frames_received: reassembler.frames_completed(),
                    frames_dropped: reassembler.frames_dropped(),
                    decode_errors,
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
            guard.width = last_width;
            guard.height = last_height;
            guard.frames_received = reassembler.frames_completed();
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
}
