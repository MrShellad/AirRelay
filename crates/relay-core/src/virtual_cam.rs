//! Platform-independent virtual camera port, status model, and shared-memory IPC contract.
//!
//! Architecture boundary:
//! - `relay-core` defines the IPC ABI constants, status snapshot, and `VirtualCameraSink`
//!   port trait with zero OS, COM, or UI dependencies.
//! - Platform adapters (`relay-windows`, future `relay-macos`) implement `VirtualCameraSink`
//!   using `MFCreateVirtualCamera` (Windows 11 22000+) or CMIOExtension (macOS) and publish
//!   frames into the bounded double-buffered shared-memory IPC section read by the thin
//!   native media source component (`native/virtual-camera`).

/// Magic identifier (`b"ARVC"` in little-endian `u32`) at offset 0 of the shared-memory header.
pub const VCAM_IPC_MAGIC: u32 = u32::from_le_bytes(*b"ARVC");
/// Wire ABI version of the shared-memory frame header between desktop app and COM media source.
pub const VCAM_IPC_VERSION: u32 = 1;
/// Session-local Windows shared-memory section name for double-buffered BGRA32 video frames.
pub const VCAM_SHM_NAME: &str = "Local\\AirRelayVirtualCameraFrame";
/// Friendly device name registered with Windows FrameServer (`MFCreateVirtualCamera`).
pub const VCAM_FRIENDLY_NAME: &str = "AirRelay Camera";
/// COM CLSID string of the Media Foundation custom media source (`native/virtual-camera`).
pub const VCAM_COM_CLSID: &str = "{7A9E4C2B-6F1D-4E8A-B3C5-9D2E1F0A8B4C}";

/// Pixel format tag stored in `AirRelayVcamHeader::pixel_format`: tightly packed BGRA32 (8-bit/ch).
pub const VCAM_PIXEL_FORMAT_BGRA32: u32 = 1;

/// Maximum supported frame dimensions carried over the shared-memory IPC ring.
pub const VCAM_MAX_WIDTH: u32 = 1920;
pub const VCAM_MAX_HEIGHT: u32 = 1080;
/// Number of frame slots for lock-free ping-pong double buffering (zero tearing).
pub const VCAM_SLOT_COUNT: usize = 2;
/// Fixed byte size of the 64-byte aligned IPC header preceding the frame slots.
pub const VCAM_HEADER_BYTES: usize = 64;
/// Maximum byte capacity of a single BGRA32 frame slot (`1920 * 1080 * 4 = 8,294,400` bytes).
pub const VCAM_MAX_SLOT_BYTES: usize = (VCAM_MAX_WIDTH as usize) * (VCAM_MAX_HEIGHT as usize) * 4;
/// Total shared-memory section size: 64-byte header + 2 × 1080p BGRA32 frame slots (~15.8 MiB).
pub const VCAM_SHM_TOTAL_BYTES: usize = VCAM_HEADER_BYTES + VCAM_SLOT_COUNT * VCAM_MAX_SLOT_BYTES;

/// Header flag indicating AirRelay Desktop is actively publishing live video frames.
pub const VCAM_FLAG_ACTIVE: u32 = 0x0000_0001;

/// Runtime lifecycle state of the host virtual camera subsystem.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum VirtualCameraState {
    /// `MFCreateVirtualCamera` is live and forwarding frames to third-party apps.
    Active,
    /// Virtual camera IPC is ready, waiting for video frames or user enable toggle.
    #[default]
    Standby,
    /// `AirRelayVirtualCam.dll` COM media source is not registered on this host yet.
    SourceNotRegistered,
    /// Host OS does not support `MFCreateVirtualCamera` (requires Windows 11 Build 22000+).
    UnsupportedOs,
    /// Recoverable initialization or registration error.
    Error(String),
}

impl VirtualCameraState {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active)
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Active => "虚拟摄像头已激活",
            Self::Standby => "待机就绪",
            Self::SourceNotRegistered => "未注册媒体源 DLL",
            Self::UnsupportedOs => "系统不支持 (需 Win11)",
            Self::Error(_) => "虚拟摄像头异常",
        }
    }
}

/// Immutable status snapshot projected from the platform virtual camera adapter into UI state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VirtualCameraStatusSnapshot {
    pub enabled: bool,
    pub state: VirtualCameraState,
    pub friendly_name: String,
    pub com_source_registered: bool,
    pub active_width: u32,
    pub active_height: u32,
    pub frames_published: u64,
    pub detail: String,
}

impl Default for VirtualCameraStatusSnapshot {
    fn default() -> Self {
        Self {
            enabled: false,
            state: VirtualCameraState::Standby,
            friendly_name: VCAM_FRIENDLY_NAME.to_string(),
            com_source_registered: false,
            active_width: 0,
            active_height: 0,
            frames_published: 0,
            detail: String::new(),
        }
    }
}

/// Platform-neutral port implemented by OS virtual camera adapters (`relay-windows`, etc.).
///
/// Implementations must never block the caller on third-party video consumers or COM callbacks:
/// frame publication overwrites the inactive ping-pong slot and atomically flips the index.
pub trait VirtualCameraSink: Send + Sync {
    /// Enables or disables virtual camera registration (`MFCreateVirtualCamera` Start/Stop).
    fn set_enabled(&mut self, enabled: bool);

    /// Publishes a tightly packed BGRA32 frame (`width * height * 4` bytes) into shared memory.
    /// Returns `true` if accepted into the IPC slot.
    fn publish_bgra_frame(
        &self,
        width: u32,
        height: u32,
        bgra_pixels: &[u8],
        timestamp_us: u64,
    ) -> bool;

    /// Marks the IPC stream as standby so third-party apps render a clean placeholder frame
    /// instead of freezing on the last frame when streaming pauses or disconnects.
    fn clear_to_standby(&self);

    /// Returns the latest non-blocking status snapshot for UI projection.
    fn status(&self) -> VirtualCameraStatusSnapshot;
}

/// Validates frame dimensions and byte length against the shared-memory slot bounds.
pub fn validate_bgra_frame_bounds(width: u32, height: u32, bgra_len: usize) -> bool {
    if width == 0 || height == 0 || width > VCAM_MAX_WIDTH || height > VCAM_MAX_HEIGHT {
        return false;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4));
    matches!(expected, Some(bytes) if bytes <= VCAM_MAX_SLOT_BYTES && bgra_len == bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_constants_are_aligned_and_fit_1080p_double_buffer() {
        assert_eq!(VCAM_IPC_MAGIC, u32::from_le_bytes(*b"ARVC"));
        assert_eq!(VCAM_HEADER_BYTES, 64);
        assert_eq!(VCAM_SLOT_COUNT, 2);
        assert_eq!(VCAM_MAX_SLOT_BYTES, 1920 * 1080 * 4);
        assert_eq!(
            VCAM_SHM_TOTAL_BYTES,
            VCAM_HEADER_BYTES + 2 * 1920 * 1080 * 4
        );
    }

    #[test]
    fn validates_bgra_frame_bounds_strictly() {
        assert!(validate_bgra_frame_bounds(1280, 720, 1280 * 720 * 4));
        assert!(validate_bgra_frame_bounds(1920, 1080, 1920 * 1080 * 4));
        assert!(!validate_bgra_frame_bounds(0, 720, 0));
        assert!(!validate_bgra_frame_bounds(1280, 720, 1280 * 720 * 3));
        assert!(!validate_bgra_frame_bounds(3840, 2160, 3840 * 2160 * 4));
    }
}
