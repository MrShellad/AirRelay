//! Platform-independent virtual microphone backend port, distribution-channel policy,
//! and shared-memory IPC ring-buffer contract.
//!
//! Architecture boundary:
//! - `relay-core` defines the backend enum, status snapshot, IPC ABI constants, and
//!   the `VirtualMicSink` port trait with zero OS or UI dependencies.
//! - Platform adapters (`relay-windows`, future `relay-macos`) implement `VirtualMicSink`
//!   for either a native virtual audio driver (SysVAD / CoreAudio AudioServerPlugIn) or
//!   a third-party virtual cable bridge (VB-Audio Virtual Cable / VoiceMeeter / BlackHole).

use std::fmt;

/// Magic identifier (`b"ARVM"` in little-endian `u32`) stored at offset 0 of the shared-memory ring header.
pub const VMIC_IPC_MAGIC: u32 = u32::from_le_bytes(*b"ARVM");
/// Wire ABI version of the shared-memory ring header between desktop app and native virtual mic driver.
pub const VMIC_IPC_VERSION: u32 = 1;
/// Named Windows shared-memory section exposed by the AirRelay native virtual microphone driver.
pub const VMIC_SHM_GLOBAL_NAME: &str = "Global\\AirRelayVirtualMicRing";
/// Session-local shared-memory fallback name used for user-mode loopback / unprivileged testing.
pub const VMIC_SHM_LOCAL_NAME: &str = "Local\\AirRelayVirtualMicRing";
/// Default virtual microphone format: 48 kHz stereo interleaved `f32`.
pub const VMIC_SAMPLE_RATE_HZ: u32 = 48_000;
pub const VMIC_CHANNELS: u16 = 2;
/// Ring buffer capacity in stereo frames (4096 frames ≈ 85.3 ms at 48 kHz; power of two for lock-free masking).
pub const VMIC_RING_CAPACITY_FRAMES: u32 = 4096;
/// Fixed byte size of the aligned header preceding PCM sample payloads in shared memory.
pub const VMIC_HEADER_BYTES: usize = 64;
/// Total shared-memory section size in bytes: 64-byte header + 4096 * 2 * sizeof(f32).
pub const VMIC_SHM_TOTAL_BYTES: usize =
    VMIC_HEADER_BYTES + (VMIC_RING_CAPACITY_FRAMES as usize) * (VMIC_CHANNELS as usize) * 4;

/// User/distribution-channel selectable virtual microphone backend strategy.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VirtualMicBackendKind {
    /// Prefer AirRelay's native virtual microphone driver when installed; otherwise fall back
    /// seamlessly to detected third-party virtual audio cables (VB-Cable / VoiceMeeter).
    #[default]
    Auto,
    /// AirRelay native virtual microphone driver (`native/virtual-mic`, shared-memory IPC).
    NativeDriver,
    /// Third-party virtual audio cable bridge (VB-Audio Virtual Cable, VoiceMeeter, BlackHole).
    ThirdPartyBridge,
}

impl VirtualMicBackendKind {
    pub const ALL: [Self; 3] = [Self::Auto, Self::NativeDriver, Self::ThirdPartyBridge];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::NativeDriver => "native_driver",
            Self::ThirdPartyBridge => "third_party_bridge",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "native" | "native_driver" | "sysvad" | "airrelay" => Self::NativeDriver,
            "bridge" | "third_party_bridge" | "vbcable" | "vb-cable" => Self::ThirdPartyBridge,
            _ => Self::Auto,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动（优先自有驱动）",
            Self::NativeDriver => "AirRelay 自有驱动",
            Self::ThirdPartyBridge => "第三方虚拟声卡 (VB-Cable)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::NativeDriver => "自有驱动",
            Self::ThirdPartyBridge => "VB-Cable",
        }
    }
}

/// Availability and health status of the active virtual microphone backend.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum VirtualMicDriverState {
    /// Virtual microphone backend is active and ready to feed third-party meeting/recording apps.
    Ready,
    /// Native AirRelay virtual microphone driver is not installed or its IPC ring is not active.
    #[default]
    DriverNotInstalled,
    /// No third-party virtual audio cable (e.g. VB-Cable / VoiceMeeter) was detected on the host.
    BridgeDeviceMissing,
    /// Recoverable backend initialization or I/O error.
    Error(String),
}

impl VirtualMicDriverState {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Ready => "已就绪",
            Self::DriverNotInstalled => "未安装自有驱动",
            Self::BridgeDeviceMissing => "未检测到虚拟声卡",
            Self::Error(_) => "驱动异常",
        }
    }
}

/// Immutable diagnostic & UI status snapshot projected from the platform virtual mic adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VirtualMicStatusSnapshot {
    /// Configured backend preference (`Auto` / `NativeDriver` / `ThirdPartyBridge`).
    pub configured_backend: VirtualMicBackendKind,
    /// Effective active backend chosen at runtime (`NativeDriver` or `ThirdPartyBridge`).
    pub active_backend: VirtualMicBackendKind,
    /// Current availability / readiness state.
    pub state: VirtualMicDriverState,
    /// Whether the AirRelay native SysVAD driver IPC / endpoint was detected on this host.
    pub native_driver_detected: bool,
    /// Number of third-party virtual audio bridge endpoints detected (e.g. VB-Cable / VoiceMeeter).
    pub bridge_device_count: usize,
    /// Human-readable active virtual microphone name shown to users.
    pub endpoint_name: String,
    /// Current audio sample rate in Hz.
    pub sample_rate_hz: u32,
    /// Estimated ring buffer fill depth in milliseconds.
    pub ring_fill_ms: u32,
    /// Cumulative frames pushed into the virtual microphone sink.
    pub frames_written: u64,
    /// Cumulative underrun events observed by the virtual microphone sink/driver.
    pub underruns: u64,
    /// Cumulative overflow/drop events when the ring buffer was full.
    pub overflows: u64,
}

impl Default for VirtualMicStatusSnapshot {
    fn default() -> Self {
        Self {
            configured_backend: VirtualMicBackendKind::Auto,
            active_backend: VirtualMicBackendKind::ThirdPartyBridge,
            state: VirtualMicDriverState::DriverNotInstalled,
            native_driver_detected: false,
            bridge_device_count: 0,
            endpoint_name: "未连接虚拟麦克风".into(),
            sample_rate_hz: VMIC_SAMPLE_RATE_HZ,
            ring_fill_ms: 0,
            frames_written: 0,
            underruns: 0,
            overflows: 0,
        }
    }
}

/// Resolves which concrete backend (`NativeDriver` or `ThirdPartyBridge`) should be activated
/// given the user/channel preference and host probe facts.
pub fn resolve_virtual_mic_backend(
    preferred: VirtualMicBackendKind,
    native_driver_detected: bool,
    bridge_device_count: usize,
) -> (VirtualMicBackendKind, VirtualMicDriverState) {
    match preferred {
        VirtualMicBackendKind::NativeDriver => {
            if native_driver_detected {
                (
                    VirtualMicBackendKind::NativeDriver,
                    VirtualMicDriverState::Ready,
                )
            } else {
                (
                    VirtualMicBackendKind::NativeDriver,
                    VirtualMicDriverState::DriverNotInstalled,
                )
            }
        }
        VirtualMicBackendKind::ThirdPartyBridge => {
            if bridge_device_count > 0 {
                (
                    VirtualMicBackendKind::ThirdPartyBridge,
                    VirtualMicDriverState::Ready,
                )
            } else {
                (
                    VirtualMicBackendKind::ThirdPartyBridge,
                    VirtualMicDriverState::BridgeDeviceMissing,
                )
            }
        }
        VirtualMicBackendKind::Auto => {
            if native_driver_detected {
                (
                    VirtualMicBackendKind::NativeDriver,
                    VirtualMicDriverState::Ready,
                )
            } else if bridge_device_count > 0 {
                (
                    VirtualMicBackendKind::ThirdPartyBridge,
                    VirtualMicDriverState::Ready,
                )
            } else {
                (
                    VirtualMicBackendKind::NativeDriver,
                    VirtualMicDriverState::DriverNotInstalled,
                )
            }
        }
    }
}

/// Real-time lock-free audio sink port implemented by platform virtual microphone adapters.
///
/// Implementations MUST never block, allocate on the heap, or wait on UI/network locks inside
/// `push_interleaved_stereo`.
pub trait VirtualMicSink: Send + Sync {
    /// Which concrete backend this sink represents (`NativeDriver` or `ThirdPartyBridge`).
    fn backend_kind(&self) -> VirtualMicBackendKind;

    /// Human-readable endpoint label (e.g. `"AirRelay Virtual Microphone"` or `"CABLE Input"`).
    fn endpoint_name(&self) -> &str;

    /// Pushes one interleaved 48 kHz stereo `f32` frame into the virtual microphone ring buffer.
    /// Drops oldest/excess frames on overflow rather than blocking the real-time mixer thread.
    fn push_interleaved_stereo(&self, samples: &[f32]);

    /// Updates the sink's target pre-buffer latency in milliseconds when supported.
    fn set_prebuffer_ms(&self, buffer_ms: u16);

    /// Returns a lock-free diagnostic snapshot of ring depth and counters.
    fn telemetry(&self) -> VirtualMicSinkTelemetry;

    /// Stops any background playback/IPC resources cleanly.
    fn stop(&self);
}

/// Lightweight lock-free counters reported by a live `VirtualMicSink`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VirtualMicSinkTelemetry {
    pub ring_fill_ms: u32,
    pub frames_written: u64,
    pub underruns: u64,
    pub overflows: u64,
}

impl fmt::Display for VirtualMicBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        VMIC_HEADER_BYTES, VMIC_IPC_MAGIC, VMIC_RING_CAPACITY_FRAMES, VMIC_SHM_TOTAL_BYTES,
        VirtualMicBackendKind, VirtualMicDriverState, resolve_virtual_mic_backend,
    };

    #[test]
    fn auto_prefers_native_driver_and_falls_back_to_bridge() {
        assert_eq!(
            resolve_virtual_mic_backend(VirtualMicBackendKind::Auto, true, 2),
            (
                VirtualMicBackendKind::NativeDriver,
                VirtualMicDriverState::Ready
            )
        );
        assert_eq!(
            resolve_virtual_mic_backend(VirtualMicBackendKind::Auto, false, 1),
            (
                VirtualMicBackendKind::ThirdPartyBridge,
                VirtualMicDriverState::Ready
            )
        );
        assert_eq!(
            resolve_virtual_mic_backend(VirtualMicBackendKind::Auto, false, 0),
            (
                VirtualMicBackendKind::NativeDriver,
                VirtualMicDriverState::DriverNotInstalled
            )
        );
    }

    #[test]
    fn explicit_backend_reports_exact_missing_state() {
        assert_eq!(
            resolve_virtual_mic_backend(VirtualMicBackendKind::NativeDriver, false, 3),
            (
                VirtualMicBackendKind::NativeDriver,
                VirtualMicDriverState::DriverNotInstalled
            )
        );
        assert_eq!(
            resolve_virtual_mic_backend(VirtualMicBackendKind::ThirdPartyBridge, true, 0),
            (
                VirtualMicBackendKind::ThirdPartyBridge,
                VirtualMicDriverState::BridgeDeviceMissing
            )
        );
    }

    #[test]
    fn backend_kind_string_round_trips() {
        for kind in VirtualMicBackendKind::ALL {
            assert_eq!(VirtualMicBackendKind::from_str_lossy(kind.as_str()), kind);
        }
        assert_eq!(
            VirtualMicBackendKind::from_str_lossy("unknown-future-value"),
            VirtualMicBackendKind::Auto
        );
    }

    #[test]
    fn ipc_constants_are_aligned_and_power_of_two() {
        assert_eq!(VMIC_IPC_MAGIC, 0x4D56_5241); // "ARVM" little-endian
        assert!(VMIC_RING_CAPACITY_FRAMES.is_power_of_two());
        assert_eq!(VMIC_HEADER_BYTES, 64);
        assert_eq!(VMIC_SHM_TOTAL_BYTES, 64 + 4096 * 2 * 4);
    }
}
