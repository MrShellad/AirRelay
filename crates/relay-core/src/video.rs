//! Platform-independent bounded video chunk reassembler and real-time video telemetry model.
//!
//! Enforces AirRelay real-time video invariants:
//! - Bounded in-flight assembly window drops stale incomplete frames instead of growing memory.
//! - Out-of-order UDP chunks within a frame are reassembled cleanly; expired frames older than
//!   the last completed frame are dropped immediately.

use std::collections::{BTreeMap, VecDeque};

use relay_protocol::video::{VideoChunkPacket, VideoCodec};

const MAX_INFLIGHT_FRAMES: usize = 8;
const MAX_CHUNKS_PER_FRAME: usize = 512;

/// Casting quality preset tuned for smooth TCP screen/camera casting rather than ultra-low-latency UDP.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CastQualityPreset {
    /// 720p @ 30fps, 4 Mbps — low bandwidth / older Wi-Fi.
    Smooth720p30,
    /// 1080p @ 60fps, 12 Mbps — balanced smooth casting (default).
    #[default]
    HdCast1080p60,
    /// 1080p @ 30fps, 16 Mbps — crisp UI text / slide / code casting.
    CrispTextHighBitrate,
}

impl CastQualityPreset {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Smooth720p30 => "流畅 720p30",
            Self::HdCast1080p60 => "高清 1080p60",
            Self::CrispTextHighBitrate => "锐利文字 1080p",
        }
    }

    pub const fn target_resolution(self) -> (u16, u16) {
        match self {
            Self::Smooth720p30 => (1280, 720),
            Self::HdCast1080p60 | Self::CrispTextHighBitrate => (1920, 1080),
        }
    }

    pub const fn target_fps(self) -> u16 {
        match self {
            Self::Smooth720p30 | Self::CrispTextHighBitrate => 30,
            Self::HdCast1080p60 => 60,
        }
    }

    pub const fn target_bitrate_kbps(self) -> u32 {
        match self {
            Self::Smooth720p30 => 4_000,
            Self::HdCast1080p60 => 12_000,
            Self::CrispTextHighBitrate => 16_000,
        }
    }

    pub const fn gop_frames(self) -> u16 {
        // 2-second keyframe interval for high compression efficiency on reliable TCP streams.
        self.target_fps() * 2
    }

    pub const fn target_buffer_ms(self) -> u64 {
        match self {
            Self::Smooth720p30 => 100,
            Self::HdCast1080p60 | Self::CrispTextHighBitrate => 120,
        }
    }
}

/// Mutually exclusive desktop video preview presentation modes.
///
/// Virtual camera fanout runs independently of this mode so background streaming keeps working
/// even when `Hidden` is active.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VideoPresentationMode {
    #[default]
    Hidden,
    Pip,
    StandaloneWindow,
}

impl VideoPresentationMode {
    pub const fn is_visible(self) -> bool {
        !matches!(self, Self::Hidden)
    }
}

/// Content scaling policy inside the standalone large-window cast stage.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CastScaleMode {
    /// Preserve aspect ratio inside the window (letterbox / pillarbox).
    #[default]
    Fit,
    /// Preserve aspect ratio and fill the entire window canvas.
    Fill,
    /// Render at native 1:1 pixel dimensions.
    ActualSize,
}

impl CastScaleMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Fit => Self::Fill,
            Self::Fill => Self::ActualSize,
            Self::ActualSize => Self::Fit,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fit => "适应",
            Self::Fill => "填充",
            Self::ActualSize => "1:1",
        }
    }
}

/// Complete reassembled H.264 Annex-B access unit ready for platform/transport decoding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssembledVideoFrame {
    pub device_id: String,
    pub frame_id: u32,
    pub timestamp_us: u64,
    pub width: u16,
    pub height: u16,
    pub codec: VideoCodec,
    pub is_keyframe: bool,
    pub is_screen_broadcast: bool,
    pub annex_b_data: Vec<u8>,
}

/// Platform-independent decoded BGRA8 video frame returned by any `VideoDecoder` implementation.
#[derive(Clone, Debug)]
pub struct DecodedBgraFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed BGRA8 (`width * height * 4` bytes) matching GPU texture upload order.
    pub bgra_pixels: Vec<u8>,
}

/// Error returned by a platform or software H.264 decoder backend.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VideoDecodeError(pub String);

impl std::fmt::Display for VideoDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VideoDecodeError {}

/// Platform-independent descriptor of a hardware/software video decode adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VideoAdapterInfo {
    /// Stable selector ID persisted in settings (e.g. `"auto"`, `"dxgi:0"`, `"software"`).
    pub id: String,
    /// Human-readable adapter label shown in settings (e.g. `"NVIDIA GeForce RTX 4070"`).
    pub name: String,
}

/// Platform-agnostic H.264 Annex-B video decoder abstraction.
///
/// Implemented by OS hardware adapters (`relay-windows` Media Foundation D3D11, future `relay-macos`
/// VideoToolbox / `relay-linux` VA-API) and the cross-platform `OpenH264` software fallback.
pub trait VideoDecoder: Send {
    /// Human-readable backend identifier shown in diagnostics (e.g. `"D3D11 HW · NVIDIA RTX"` / `"OpenH264 (SW)"`).
    fn backend_name(&self) -> &str;

    /// Feeds one complete Annex-B access unit (SPS/PPS + IDR or P-frame) with its
    /// mobile monotonic capture timestamp in microseconds, and returns a decoded BGRA8 frame.
    fn decode(
        &mut self,
        annex_b: &[u8],
        capture_timestamp_us: u64,
    ) -> Result<Option<DecodedBgraFrame>, VideoDecodeError>;
}

/// Real-time video reception telemetry projected into the desktop UI.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct VideoTelemetry {
    pub active: bool,
    pub peer_device_id: Option<String>,
    pub is_screen_broadcast: bool,
    pub transport_mode: String,
    pub decoder_backend: String,
    pub width: u16,
    pub height: u16,
    pub fps: u16,
    pub assembled_fps: u16,
    pub chunks_per_sec: u32,
    pub bitrate_bps: u64,
    pub frames_received: u64,
    pub frames_dropped: u64,
    pub queue_dropped: u64,
    pub decode_errors: u64,
    pub avg_decode_ms: u16,
}

struct PartialFrame {
    device_id: String,
    timestamp_us: u64,
    width: u16,
    height: u16,
    codec: VideoCodec,
    is_keyframe: bool,
    is_screen_broadcast: bool,
    chunk_count: usize,
    received_count: usize,
    total_bytes: usize,
    chunks: Vec<Option<Vec<u8>>>,
}

/// Bounded per-peer UDP video chunk reassembler.
#[derive(Default)]
pub struct VideoFrameReassembler {
    active_peer_id: Option<String>,
    last_completed_frame_id: Option<u32>,
    inflight: BTreeMap<u32, PartialFrame>,
    frames_completed: u64,
    frames_dropped: u64,
}

impl VideoFrameReassembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn frames_completed(&self) -> u64 {
        self.frames_completed
    }

    pub fn frames_dropped(&self) -> u64 {
        self.frames_dropped
    }

    /// Feeds one decoded UDP `VideoChunkPacket`. Returns `Some(AssembledVideoFrame)` the moment
    /// all chunks for a frame have arrived.
    pub fn push_chunk(&mut self, pkt: VideoChunkPacket) -> Option<AssembledVideoFrame> {
        let chunk_count = usize::from(pkt.chunk_count);
        let chunk_index = usize::from(pkt.chunk_index);
        if chunk_count == 0 || chunk_count > MAX_CHUNKS_PER_FRAME || chunk_index >= chunk_count {
            self.frames_dropped += 1;
            return None;
        }

        // Reset sequence tracking cleanly if a different paired peer takes over the video stage
        // or if the sender restarted its frame counter from 1.
        let peer_changed = self.active_peer_id.as_deref() != Some(pkt.device_id.as_str());
        let counter_restarted = self
            .last_completed_frame_id
            .is_some_and(|last| pkt.frame_id <= 2 && last > 10);
        if peer_changed || counter_restarted {
            self.active_peer_id = Some(pkt.device_id.clone());
            self.last_completed_frame_id = None;
            self.inflight.clear();
        }

        // Drop stale chunks belonging to frames older than the last completed frame.
        if let Some(last) = self.last_completed_frame_id
            && pkt.frame_id <= last
        {
            return None;
        }

        // Fast path for single-chunk frames (common for small P-frames).
        let is_keyframe = pkt.is_keyframe();
        let is_screen_broadcast = pkt.is_screen_broadcast();
        if chunk_count == 1 {
            self.evict_older_than(pkt.frame_id);
            self.last_completed_frame_id = Some(pkt.frame_id);
            self.frames_completed += 1;
            return Some(AssembledVideoFrame {
                device_id: pkt.device_id,
                frame_id: pkt.frame_id,
                timestamp_us: pkt.timestamp_us,
                width: pkt.width,
                height: pkt.height,
                codec: pkt.codec,
                is_keyframe,
                is_screen_broadcast,
                annex_b_data: pkt.payload,
            });
        }

        if !self.inflight.contains_key(&pkt.frame_id) {
            while self.inflight.len() >= MAX_INFLIGHT_FRAMES {
                if let Some((&oldest_id, _)) = self.inflight.first_key_value() {
                    self.inflight.remove(&oldest_id);
                    self.frames_dropped += 1;
                } else {
                    break;
                }
            }
            self.inflight.insert(
                pkt.frame_id,
                PartialFrame {
                    device_id: pkt.device_id,
                    timestamp_us: pkt.timestamp_us,
                    width: pkt.width,
                    height: pkt.height,
                    codec: pkt.codec,
                    is_keyframe,
                    is_screen_broadcast,
                    chunk_count,
                    received_count: 0,
                    total_bytes: 0,
                    chunks: vec![None; chunk_count],
                },
            );
        }

        let entry = self.inflight.get_mut(&pkt.frame_id)?;
        if entry.chunk_count != chunk_count {
            self.inflight.remove(&pkt.frame_id);
            self.frames_dropped += 1;
            return None;
        }
        if entry.chunks[chunk_index].is_none() {
            entry.total_bytes += pkt.payload.len();
            entry.chunks[chunk_index] = Some(pkt.payload);
            entry.received_count += 1;
        }

        if entry.received_count < entry.chunk_count {
            return None;
        }

        let completed = self.inflight.remove(&pkt.frame_id)?;
        self.evict_older_than(pkt.frame_id);
        self.last_completed_frame_id = Some(pkt.frame_id);
        self.frames_completed += 1;

        let mut annex_b_data = Vec::with_capacity(completed.total_bytes);
        for chunk in completed.chunks.into_iter().flatten() {
            annex_b_data.extend_from_slice(&chunk);
        }

        Some(AssembledVideoFrame {
            device_id: completed.device_id,
            frame_id: pkt.frame_id,
            timestamp_us: completed.timestamp_us,
            width: completed.width,
            height: completed.height,
            codec: completed.codec,
            is_keyframe: completed.is_keyframe,
            is_screen_broadcast: completed.is_screen_broadcast,
            annex_b_data,
        })
    }

    fn evict_older_than(&mut self, frame_id: u32) {
        let stale: Vec<u32> = self
            .inflight
            .keys()
            .copied()
            .filter(|&id| id < frame_id)
            .collect();
        for id in stale {
            self.inflight.remove(&id);
            self.frames_dropped += 1;
        }
    }
}

/// Bounded PTS-paced frame buffer for smooth, jitter-free screen/camera casting.
///
/// Trades ~80-150 ms of bounded playout buffer for rock-solid frame cadence and zero
/// UDP-fragmentation artifacts, while keeping memory bounded and preferring to drop
/// stale non-keyframes under decode/network congestion.
pub struct CastFramePacer {
    max_capacity: usize,
    target_buffer_us: u64,
    active_peer_id: Option<String>,
    base_pts_us: Option<u64>,
    base_wall_us: Option<u64>,
    queue: VecDeque<AssembledVideoFrame>,
    dropped_frames: u64,
}

impl Default for CastFramePacer {
    fn default() -> Self {
        Self::new(8, 120_000)
    }
}

impl CastFramePacer {
    pub fn new(max_capacity: usize, target_buffer_us: u64) -> Self {
        Self {
            max_capacity: max_capacity.max(2),
            target_buffer_us,
            active_peer_id: None,
            base_pts_us: None,
            base_wall_us: None,
            queue: VecDeque::with_capacity(max_capacity.max(2)),
            dropped_frames: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }

    pub fn target_buffer_us(&self) -> u64 {
        self.target_buffer_us
    }

    pub fn set_target_buffer_us(&mut self, target_buffer_us: u64) {
        self.target_buffer_us = target_buffer_us;
    }

    pub fn clear(&mut self) {
        self.queue.clear();
        self.base_pts_us = None;
        self.base_wall_us = None;
    }

    /// Enqueues a newly received complete Annex-B frame and returns how many stale frames
    /// were dropped to enforce the bounded queue invariant.
    pub fn push(&mut self, frame: AssembledVideoFrame, now_us: u64) -> u64 {
        let peer_changed = self.active_peer_id.as_deref() != Some(frame.device_id.as_str());
        let pts_jumped_back = self
            .base_pts_us
            .is_some_and(|base| frame.timestamp_us + 1_000_000 < base);

        if peer_changed || pts_jumped_back {
            self.active_peer_id = Some(frame.device_id.clone());
            self.clear();
        }

        if self.base_pts_us.is_none() {
            self.base_pts_us = Some(frame.timestamp_us);
            self.base_wall_us = Some(now_us);
        }

        let mut dropped = 0u64;
        if self.queue.len() >= self.max_capacity {
            if frame.is_keyframe {
                // Fresh IDR arrived while backed up: fast-forward directly to it so we never
                // waste GPU decode cycles on obsolete P-frames.
                dropped += self.queue.len() as u64;
                self.queue.clear();
                self.base_pts_us = Some(frame.timestamp_us);
                self.base_wall_us = Some(now_us);
            } else if let Some(pos) = self.queue.iter().position(|f| !f.is_keyframe) {
                // Preserve queued keyframes when possible; drop the oldest non-keyframe.
                self.queue.remove(pos);
                dropped += 1;
            } else {
                self.queue.pop_front();
                dropped += 1;
            }
        }

        self.dropped_frames = self.dropped_frames.saturating_add(dropped);
        self.queue.push_back(frame);
        dropped
    }

    /// Pops the next frame if its paced presentation deadline has arrived or if the queue
    /// is nearly full and needs to drain to avoid latency buildup.
    pub fn pop_ready(&mut self, now_us: u64) -> Option<AssembledVideoFrame> {
        let front = self.queue.front()?;
        let catch_up = self.queue.len() >= self.max_capacity.saturating_sub(1);
        if catch_up || self.is_frame_due(front, now_us) {
            self.queue.pop_front()
        } else {
            None
        }
    }

    /// Returns how many microseconds to wait before the front frame becomes due.
    /// Returns `Some(0)` if a frame is already ready, or `None` if the queue is empty.
    pub fn next_due_delay_us(&self, now_us: u64) -> Option<u64> {
        let front = self.queue.front()?;
        if self.queue.len() >= self.max_capacity.saturating_sub(1) {
            return Some(0);
        }
        let due_us = self.frame_due_wall_us(front, now_us);
        Some(due_us.saturating_sub(now_us))
    }

    fn is_frame_due(&self, frame: &AssembledVideoFrame, now_us: u64) -> bool {
        now_us >= self.frame_due_wall_us(frame, now_us)
    }

    fn frame_due_wall_us(&self, frame: &AssembledVideoFrame, fallback_now_us: u64) -> u64 {
        let (Some(base_pts), Some(base_wall)) = (self.base_pts_us, self.base_wall_us) else {
            return fallback_now_us;
        };
        let pts_delta = frame.timestamp_us.saturating_sub(base_pts);
        // Guard against wildly discontinuous sender timestamps (> 10s jump without reset).
        if pts_delta > 10_000_000 {
            return fallback_now_us;
        }
        base_wall
            .saturating_add(pts_delta)
            .saturating_add(self.target_buffer_us)
    }
}

#[cfg(test)]
mod tests {
    use relay_protocol::{
        PROTOCOL_MAJOR,
        video::{VIDEO_FLAG_KEYFRAME, VideoChunkPacket, VideoCodec},
    };

    use super::{AssembledVideoFrame, CastFramePacer, VideoFrameReassembler};

    fn make_chunk(frame_id: u32, idx: u16, count: u16, data: &[u8]) -> VideoChunkPacket {
        VideoChunkPacket {
            protocol_major: PROTOCOL_MAJOR,
            frame_id,
            chunk_index: idx,
            chunk_count: count,
            timestamp_us: u64::from(frame_id) * 33_333,
            width: 1280,
            height: 720,
            codec: VideoCodec::H264AnnexB,
            flags: if frame_id == 1 {
                VIDEO_FLAG_KEYFRAME
            } else {
                0
            },
            device_id: "ios-1".into(),
            payload: data.to_vec(),
        }
    }

    fn make_frame(
        device_id: &str,
        frame_id: u32,
        timestamp_us: u64,
        is_keyframe: bool,
    ) -> AssembledVideoFrame {
        AssembledVideoFrame {
            device_id: device_id.into(),
            frame_id,
            timestamp_us,
            width: 1920,
            height: 1080,
            codec: VideoCodec::H264AnnexB,
            is_keyframe,
            is_screen_broadcast: true,
            annex_b_data: vec![0, 0, 0, 1, 0x65],
        }
    }

    #[test]
    fn reassembles_out_of_order_chunks_and_drops_stale_incomplete_frames() {
        let mut r = VideoFrameReassembler::new();
        // Frame 1 arrives in 3 chunks out of order.
        assert!(r.push_chunk(make_chunk(1, 2, 3, b"CCC")).is_none());
        assert!(r.push_chunk(make_chunk(1, 0, 3, b"AAA")).is_none());
        let f1 = r.push_chunk(make_chunk(1, 1, 3, b"BBB")).unwrap();
        assert_eq!(f1.frame_id, 1);
        assert!(f1.is_keyframe);
        assert_eq!(f1.annex_b_data, b"AAABBBCCC");

        // Frame 2 is incomplete when frame 3 finishes -> frame 2 evicted & counted as dropped.
        assert!(r.push_chunk(make_chunk(2, 0, 2, b"XX")).is_none());
        let f3 = r.push_chunk(make_chunk(3, 0, 1, b"ZZZ")).unwrap();
        assert_eq!(f3.frame_id, 3);
        assert_eq!(r.frames_completed(), 2);
        assert_eq!(r.frames_dropped(), 1);

        // Late chunk for frame 2 is ignored cleanly.
        assert!(r.push_chunk(make_chunk(2, 1, 2, b"YY")).is_none());
    }

    #[test]
    fn cast_pacer_releases_frames_on_pts_cadence_after_buffer_delay() {
        let mut pacer = CastFramePacer::new(8, 100_000);
        assert_eq!(
            pacer.push(make_frame("ios-1", 1, 1_000_000, true), 500_000),
            0
        );
        assert_eq!(
            pacer.push(make_frame("ios-1", 2, 1_033_333, false), 510_000),
            0
        );

        // Before target buffer (100ms) elapses, nothing pops yet.
        assert!(pacer.pop_ready(550_000).is_none());
        assert_eq!(pacer.next_due_delay_us(550_000), Some(50_000));

        // At 600ms wall time, frame 1 becomes due; frame 2 still waits 33.3ms.
        let f1 = pacer.pop_ready(600_000).unwrap();
        assert_eq!(f1.frame_id, 1);
        assert!(pacer.pop_ready(610_000).is_none());

        let f2 = pacer.pop_ready(633_333).unwrap();
        assert_eq!(f2.frame_id, 2);
        assert!(pacer.is_empty());
    }

    #[test]
    fn cast_pacer_preserves_keyframes_under_overflow_and_fast_forwards_on_fresh_idr() {
        let mut pacer = CastFramePacer::new(3, 120_000);
        assert_eq!(pacer.push(make_frame("ios-1", 1, 0, true), 0), 0);
        assert_eq!(pacer.push(make_frame("ios-1", 2, 16_666, false), 16_666), 0);
        assert_eq!(pacer.push(make_frame("ios-1", 3, 33_333, false), 33_333), 0);

        // Overflow with P-frame drops oldest P-frame (frame 2) and preserves IDR (frame 1).
        assert_eq!(pacer.push(make_frame("ios-1", 4, 50_000, false), 50_000), 1);
        assert_eq!(pacer.dropped_frames(), 1);
        let f1 = pacer.pop_ready(50_000).unwrap();
        assert_eq!(f1.frame_id, 1);
        assert!(f1.is_keyframe);

        // Refill to capacity then push fresh IDR -> clears stale P-frames and fast-forwards.
        pacer.push(make_frame("ios-1", 5, 66_666, false), 66_666);
        assert_eq!(pacer.len(), 3);
        let dropped = pacer.push(make_frame("ios-1", 6, 83_333, true), 83_333);
        assert_eq!(dropped, 3);
        assert_eq!(pacer.len(), 1);
        let f6 = pacer.pop_ready(203_333).unwrap();
        assert_eq!(f6.frame_id, 6);
        assert!(f6.is_keyframe);
    }
}
