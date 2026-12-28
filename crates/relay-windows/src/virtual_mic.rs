//! Windows virtual microphone adapters implementing `relay_core::virtual_mic::VirtualMicSink`.
//!
//! Supports two pluggable backends selectable by user or distribution channel:
//! 1. `NativeDriverVirtualMicSink`: lock-free SPSC shared-memory writer communicating with
//!    AirRelay's SysVAD kernel driver (`native/virtual-mic`, `Global\AirRelayVirtualMicRing`).
//! 2. `ThirdPartyBridgeVirtualMicSink`: WASAPI render bridge into installed virtual audio cables
//!    such as VB-Audio Virtual Cable or VoiceMeeter.

use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use relay_core::{
    audio::{AudioOutputDeviceEntry, AudioPlaybackSink},
    virtual_mic::{
        VMIC_CHANNELS, VMIC_HEADER_BYTES, VMIC_IPC_MAGIC, VMIC_IPC_VERSION,
        VMIC_RING_CAPACITY_FRAMES, VMIC_SAMPLE_RATE_HZ, VMIC_SHM_GLOBAL_NAME, VMIC_SHM_LOCAL_NAME,
        VMIC_SHM_TOTAL_BYTES, VirtualMicBackendKind, VirtualMicDriverState, VirtualMicSink,
        VirtualMicSinkTelemetry, VirtualMicStatusSnapshot, resolve_virtual_mic_backend,
    },
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::Memory::{
            FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
            UnmapViewOfFile,
        },
    },
    core::PCWSTR,
};

use crate::playback::WasapiAudioPlayback;

/// Header bit indicating AirRelay Desktop is actively pushing frames into the IPC ring.
const FLAG_WRITER_ACTIVE: u32 = 0x0000_0002;

/// Exact C ABI layout of `AirRelayVmicRingHeader` (`native/virtual-mic/include/airrelay_vmic_ipc.h`).
#[repr(C)]
struct NativeRingHeader {
    magic: u32,
    version: u32,
    sample_rate_hz: u32,
    channels: u16,
    reserved_u16: u16,
    capacity_frames: u32,
    flags: u32,
    write_frame_pos: AtomicU64,
    read_frame_pos: AtomicU64,
    underrun_count: AtomicU64,
    overflow_count: AtomicU64,
    heartbeat_ms: AtomicU64,
}

const _: () = assert!(
    std::mem::size_of::<NativeRingHeader>() == VMIC_HEADER_BYTES,
    "NativeRingHeader must match 64-byte C ABI header"
);

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Lock-free shared-memory writer feeding AirRelay's SysVAD virtual microphone driver.
pub struct NativeDriverVirtualMicSink {
    endpoint_name: String,
    mapping_handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    capacity_frames: usize,
    frames_written: AtomicU64,
    stopped: AtomicBool,
}

// SAFETY: `mapping_handle` and `view` remain valid for the entire lifetime of
// `NativeDriverVirtualMicSink` and are released exclusively inside `Drop`.
// Hot-path writes follow single-producer atomic Release/Acquire ordering matching
// `native/virtual-mic/driver/RingBufferReader.cpp`.
#[allow(unsafe_code)]
unsafe impl Send for NativeDriverVirtualMicSink {}
#[allow(unsafe_code)]
unsafe impl Sync for NativeDriverVirtualMicSink {}

impl NativeDriverVirtualMicSink {
    /// Opens the shared-memory section exposed by `AirRelayVirtualMic.sys`
    /// (`Global\AirRelayVirtualMicRing`, with `Local\AirRelayVirtualMicRing` fallback).
    pub fn open_default() -> Result<Self, String> {
        Self::open_named(VMIC_SHM_GLOBAL_NAME).or_else(|_| Self::open_named(VMIC_SHM_LOCAL_NAME))
    }

    /// Opens a specific named Windows shared-memory section and validates its ABI header.
    #[allow(unsafe_code)]
    pub fn open_named(section_name: &str) -> Result<Self, String> {
        let wide = wide_null(section_name);
        // SAFETY: `wide` is null-terminated and lives across the Win32 call.
        let handle =
            unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(wide.as_ptr())) }
                .map_err(|err| format!("未检测到自有虚拟麦克风共享内存 ({section_name})：{err}"))?;

        // SAFETY: `handle` is a valid file-mapping handle; requesting `VMIC_SHM_TOTAL_BYTES`.
        let view =
            unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, VMIC_SHM_TOTAL_BYTES) };
        if view.Value.is_null() {
            // SAFETY: `handle` was successfully opened above and is not leaked.
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("映射虚拟麦克风共享内存失败 ({section_name})"));
        }

        // SAFETY: `view.Value` points to at least `VMIC_SHM_TOTAL_BYTES >= 64` readable/writable bytes.
        let header = unsafe { &mut *(view.Value.cast::<NativeRingHeader>()) };
        let valid = header.magic == VMIC_IPC_MAGIC
            && header.version == VMIC_IPC_VERSION
            && header.channels == VMIC_CHANNELS
            && header.capacity_frames == VMIC_RING_CAPACITY_FRAMES
            && header.capacity_frames.is_power_of_two();
        if !valid {
            // SAFETY: Unmap and close handles on validation failure.
            unsafe {
                let _ = UnmapViewOfFile(view);
                let _ = CloseHandle(handle);
            }
            return Err(format!(
                "虚拟麦克风共享内存头校验失败 (magic={:#x}, version={})",
                header.magic, header.version
            ));
        }

        header.flags |= FLAG_WRITER_ACTIVE;
        Ok(Self {
            endpoint_name: "AirRelay Virtual Microphone".into(),
            mapping_handle: handle,
            view,
            capacity_frames: header.capacity_frames as usize,
            frames_written: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
        })
    }

    #[allow(unsafe_code)]
    #[inline]
    fn header(&self) -> &NativeRingHeader {
        // SAFETY: `self.view.Value` is non-null, aligned to page boundary (4 KiB), and valid until `Drop`.
        unsafe { &*(self.view.Value.cast::<NativeRingHeader>()) }
    }

    #[allow(unsafe_code)]
    #[inline]
    fn samples_ptr(&self) -> *mut f32 {
        // SAFETY: `VMIC_HEADER_BYTES` (64) is a multiple of `align_of::<f32>()` (4) and within `VMIC_SHM_TOTAL_BYTES`.
        unsafe {
            self.view
                .Value
                .cast::<u8>()
                .add(VMIC_HEADER_BYTES)
                .cast::<f32>()
        }
    }
}

impl VirtualMicSink for NativeDriverVirtualMicSink {
    fn backend_kind(&self) -> VirtualMicBackendKind {
        VirtualMicBackendKind::NativeDriver
    }

    fn endpoint_name(&self) -> &str {
        &self.endpoint_name
    }

    #[allow(unsafe_code)]
    fn push_interleaved_stereo(&self, samples: &[f32]) {
        if self.stopped.load(Ordering::Acquire) || samples.len() < 2 {
            return;
        }
        let frame_count = samples.len() / usize::from(VMIC_CHANNELS);
        if frame_count == 0 {
            return;
        }

        let header = self.header();
        let write_pos = header.write_frame_pos.load(Ordering::Relaxed);
        let read_pos = header.read_frame_pos.load(Ordering::Acquire);
        let used = write_pos.saturating_sub(read_pos) as usize;
        let free = self.capacity_frames.saturating_sub(used);

        let to_write = frame_count.min(free);
        if to_write < frame_count {
            header
                .overflow_count
                .fetch_add((frame_count - to_write) as u64, Ordering::Relaxed);
        }
        if to_write == 0 {
            return;
        }

        let mask = self.capacity_frames - 1;
        let base_ptr = self.samples_ptr();
        for i in 0..to_write {
            let slot = ((write_pos as usize).wrapping_add(i)) & mask;
            let src_idx = i * 2;
            let dst_idx = slot * 2;
            // SAFETY: `slot < self.capacity_frames`, so `dst_idx + 1 < capacity_frames * 2`,
            // strictly inside the mapped shared-memory payload; single producer owns the write region
            // until `write_frame_pos` is published with `Release` below.
            unsafe {
                *base_ptr.add(dst_idx) = samples[src_idx].clamp(-1.0, 1.0);
                *base_ptr.add(dst_idx + 1) = samples[src_idx + 1].clamp(-1.0, 1.0);
            }
        }

        header
            .write_frame_pos
            .store(write_pos.wrapping_add(to_write as u64), Ordering::Release);
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        header.heartbeat_ms.store(now_ms, Ordering::Relaxed);
        self.frames_written
            .fetch_add(to_write as u64, Ordering::Relaxed);
    }

    fn set_prebuffer_ms(&self, _buffer_ms: u16) {}

    fn telemetry(&self) -> VirtualMicSinkTelemetry {
        let header = self.header();
        let write_pos = header.write_frame_pos.load(Ordering::Acquire);
        let read_pos = header.read_frame_pos.load(Ordering::Acquire);
        let queued_frames = write_pos.saturating_sub(read_pos);
        let ring_fill_ms = ((queued_frames * 1000) / u64::from(VMIC_SAMPLE_RATE_HZ)) as u32;
        VirtualMicSinkTelemetry {
            ring_fill_ms,
            frames_written: self.frames_written.load(Ordering::Relaxed),
            underruns: header.underrun_count.load(Ordering::Relaxed),
            overflows: header.overflow_count.load(Ordering::Relaxed),
        }
    }

    #[allow(unsafe_code)]
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        // SAFETY: `self.view.Value` is valid for the lifetime of `self`.
        unsafe {
            let header = &mut *(self.view.Value.cast::<NativeRingHeader>());
            header.flags &= !FLAG_WRITER_ACTIVE;
        }
    }
}

impl Drop for NativeDriverVirtualMicSink {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        self.stop();
        // SAFETY: Both `view` and `mapping_handle` were created by `MapViewOfFile`/`OpenFileMappingW`
        // and are released exactly once here.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping_handle);
        }
    }
}

/// Third-party virtual audio cable bridge (e.g. VB-Audio Virtual Cable, VoiceMeeter)
/// adapting `WasapiAudioPlayback` to `relay_core::virtual_mic::VirtualMicSink`.
pub struct ThirdPartyBridgeVirtualMicSink {
    endpoint_name: String,
    playback: Arc<WasapiAudioPlayback>,
    frames_written: AtomicU64,
}

impl ThirdPartyBridgeVirtualMicSink {
    pub fn new(endpoint_name: impl Into<String>, playback: Arc<WasapiAudioPlayback>) -> Self {
        Self {
            endpoint_name: endpoint_name.into(),
            playback,
            frames_written: AtomicU64::new(0),
        }
    }
}

impl VirtualMicSink for ThirdPartyBridgeVirtualMicSink {
    fn backend_kind(&self) -> VirtualMicBackendKind {
        VirtualMicBackendKind::ThirdPartyBridge
    }

    fn endpoint_name(&self) -> &str {
        &self.endpoint_name
    }

    fn push_interleaved_stereo(&self, samples: &[f32]) {
        self.playback.push_interleaved_stereo(samples);
        self.frames_written.fetch_add(
            (samples.len() / usize::from(VMIC_CHANNELS)) as u64,
            Ordering::Relaxed,
        );
    }

    fn set_prebuffer_ms(&self, buffer_ms: u16) {
        self.playback.set_prebuffer_ms(buffer_ms);
    }

    fn telemetry(&self) -> VirtualMicSinkTelemetry {
        let stats = self.playback.debug_stats();
        VirtualMicSinkTelemetry {
            ring_fill_ms: stats.ring_fill_ms,
            frames_written: self.frames_written.load(Ordering::Relaxed),
            underruns: stats.rebuffer_count,
            overflows: stats.overflow_count,
        }
    }

    fn stop(&self) {
        self.playback.stop();
    }
}

/// Checks whether AirRelay's native SysVAD virtual microphone driver shared-memory IPC
/// is currently active on this Windows host.
pub fn is_native_driver_ipc_present() -> bool {
    NativeDriverVirtualMicSink::open_default().is_ok()
}

/// Probes the host's virtual microphone environment and builds an immutable status snapshot
/// for UI projection and diagnostics.
pub fn probe_virtual_mic_status(
    preferred: VirtualMicBackendKind,
    output_devices: &[AudioOutputDeviceEntry],
    active_native_sink: Option<&dyn VirtualMicSink>,
    active_bridge_names: &[String],
) -> VirtualMicStatusSnapshot {
    let native_detected = active_native_sink.is_some() || is_native_driver_ipc_present();
    let bridge_devices: Vec<&AudioOutputDeviceEntry> =
        output_devices.iter().filter(|d| d.is_virtual).collect();
    let (active_backend, state) =
        resolve_virtual_mic_backend(preferred, native_detected, bridge_devices.len());

    let (endpoint_name, telemetry) = match (active_backend, &state) {
        (VirtualMicBackendKind::NativeDriver, VirtualMicDriverState::Ready) => {
            if let Some(sink) = active_native_sink {
                (sink.endpoint_name().to_string(), sink.telemetry())
            } else {
                (
                    "AirRelay Virtual Microphone".into(),
                    VirtualMicSinkTelemetry::default(),
                )
            }
        }
        (VirtualMicBackendKind::ThirdPartyBridge, VirtualMicDriverState::Ready) => {
            let name = if !active_bridge_names.is_empty() {
                active_bridge_names.join(" / ")
            } else {
                bridge_devices
                    .first()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "第三方虚拟声卡".into())
            };
            (name, VirtualMicSinkTelemetry::default())
        }
        (VirtualMicBackendKind::NativeDriver, _) => (
            "AirRelay Virtual Microphone（未安装）".into(),
            VirtualMicSinkTelemetry::default(),
        ),
        (VirtualMicBackendKind::ThirdPartyBridge, _) | (VirtualMicBackendKind::Auto, _) => (
            "未检测到虚拟麦克风设备".into(),
            VirtualMicSinkTelemetry::default(),
        ),
    };

    VirtualMicStatusSnapshot {
        configured_backend: preferred,
        active_backend,
        state,
        native_driver_detected: native_detected,
        bridge_device_count: bridge_devices.len(),
        endpoint_name,
        sample_rate_hz: VMIC_SAMPLE_RATE_HZ,
        ring_fill_ms: telemetry.ring_fill_ms,
        frames_written: telemetry.frames_written,
        underruns: telemetry.underruns,
        overflows: telemetry.overflows,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use relay_core::virtual_mic::{
        VMIC_CHANNELS, VMIC_HEADER_BYTES, VMIC_IPC_MAGIC, VMIC_IPC_VERSION,
        VMIC_RING_CAPACITY_FRAMES, VMIC_SAMPLE_RATE_HZ, VMIC_SHM_TOTAL_BYTES, VirtualMicSink,
    };
    use windows::{
        Win32::{
            Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
            System::Memory::{
                CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE,
                UnmapViewOfFile,
            },
        },
        core::PCWSTR,
    };

    use super::{NativeDriverVirtualMicSink, NativeRingHeader, wide_null};

    #[test]
    #[allow(unsafe_code)]
    fn native_shared_memory_ring_round_trips_frames_and_reports_telemetry() {
        let name = format!("Local\\AirRelayVmicTestRing-{}", std::process::id());
        let wide = wide_null(&name);

        // Simulate SysVAD kernel driver creating and initializing the named shared-memory section.
        let section = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                VMIC_SHM_TOTAL_BYTES as u32,
                PCWSTR(wide.as_ptr()),
            )
            .expect("create local test file mapping")
        };
        let view =
            unsafe { MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, VMIC_SHM_TOTAL_BYTES) };
        assert!(!view.Value.is_null());

        unsafe {
            let hdr = &mut *(view.Value.cast::<NativeRingHeader>());
            hdr.magic = VMIC_IPC_MAGIC;
            hdr.version = VMIC_IPC_VERSION;
            hdr.sample_rate_hz = VMIC_SAMPLE_RATE_HZ;
            hdr.channels = VMIC_CHANNELS;
            hdr.reserved_u16 = 0;
            hdr.capacity_frames = VMIC_RING_CAPACITY_FRAMES;
            hdr.flags = 1;
            hdr.write_frame_pos.store(0, Ordering::Relaxed);
            hdr.read_frame_pos.store(0, Ordering::Relaxed);
            hdr.underrun_count.store(0, Ordering::Relaxed);
            hdr.overflow_count.store(0, Ordering::Relaxed);
            hdr.heartbeat_ms.store(0, Ordering::Relaxed);
        }

        let sink = NativeDriverVirtualMicSink::open_named(&name)
            .expect("open native driver shared-memory sink");
        let pcm = [0.25_f32, -0.25, 0.5, -0.5, 0.75, -0.75];
        sink.push_interleaved_stereo(&pcm);

        let tel = sink.telemetry();
        assert_eq!(tel.frames_written, 3);
        assert_eq!(tel.overflows, 0);

        unsafe {
            let hdr = &*(view.Value.cast::<NativeRingHeader>());
            assert_eq!(hdr.write_frame_pos.load(Ordering::Acquire), 3);
            let payload = view.Value.cast::<u8>().add(VMIC_HEADER_BYTES).cast::<f32>();
            assert!((*payload.add(0) - 0.25).abs() < 1e-6);
            assert!((*payload.add(1) + 0.25).abs() < 1e-6);
            assert!((*payload.add(4) - 0.75).abs() < 1e-6);
            assert!((*payload.add(5) + 0.75).abs() < 1e-6);
        }

        drop(sink);
        unsafe {
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(section);
        }
    }
}
