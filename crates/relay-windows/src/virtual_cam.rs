//! Windows 11 Media Foundation virtual camera adapter (`MFCreateVirtualCamera`) and
//! lock-free double-buffered shared-memory frame publisher.
//!
//! Architecture boundary:
//! - Implements `relay_core::virtual_cam::VirtualCameraSink`.
//! - Loads `MFCreateVirtualCamera` dynamically from `mfsensorgroup.dll` so AirRelay still
//!   launches cleanly on Windows 10 (reporting `VirtualCameraState::UnsupportedOs`) while
//!   activating the native Windows 11 FrameServer software camera on Build 22000+.
//! - All `unsafe` Win32/COM calls are confined to this module with documented safety invariants.

use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use relay_core::virtual_cam::{
    VCAM_COM_CLSID, VCAM_FLAG_ACTIVE, VCAM_FRIENDLY_NAME, VCAM_HEADER_BYTES, VCAM_IPC_MAGIC,
    VCAM_IPC_VERSION, VCAM_MAX_HEIGHT, VCAM_MAX_SLOT_BYTES, VCAM_MAX_WIDTH,
    VCAM_PIXEL_FORMAT_BGRA32, VCAM_SHM_NAME, VCAM_SHM_TOTAL_BYTES, VCAM_SLOT_COUNT,
    VirtualCameraSink, VirtualCameraState, VirtualCameraStatusSnapshot, validate_bgra_frame_bounds,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE, INVALID_HANDLE_VALUE},
        Media::MediaFoundation::{
            IMFVirtualCamera, MF_VERSION, MFStartup, MFVirtualCameraAccess,
            MFVirtualCameraAccess_CurrentUser, MFVirtualCameraLifetime,
            MFVirtualCameraLifetime_Session, MFVirtualCameraType,
            MFVirtualCameraType_SoftwareCameraSource,
        },
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx},
            LibraryLoader::{GetProcAddress, LoadLibraryW},
            Memory::{
                CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
                PAGE_READWRITE, UnmapViewOfFile,
            },
            Registry::{HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW},
        },
    },
    core::{HRESULT, Interface, PCSTR, PCWSTR},
};

/// Exact 64-byte C ABI layout matching `native/virtual-camera/include/airrelay_vcam_ipc.h`.
#[repr(C)]
struct NativeVcamHeader {
    magic: u32,
    version: u32,
    pixel_format: u32,
    slot_count: u32,
    max_width: u32,
    max_height: u32,
    active_slot: AtomicU32,
    flags: AtomicU32,
    width: AtomicU32,
    height: AtomicU32,
    frame_seq: AtomicU64,
    timestamp_us: AtomicU64,
    heartbeat_ms: AtomicU64,
}

const _: () = assert!(
    std::mem::size_of::<NativeVcamHeader>() == VCAM_HEADER_BYTES,
    "NativeVcamHeader must match 64-byte C ABI header"
);

type FnMFCreateVirtualCamera = unsafe extern "system" fn(
    r#type: MFVirtualCameraType,
    lifetime: MFVirtualCameraLifetime,
    access: MFVirtualCameraAccess,
    friendly_name: PCWSTR,
    source_id: PCWSTR,
    categories: *const windows::core::GUID,
    category_count: u32,
    virtual_camera: *mut *mut std::ffi::c_void,
) -> HRESULT;

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Checks whether the Media Foundation COM media source CLSID (`AirRelayVirtualCam.dll`)
/// is registered in Windows `HKEY_CLASSES_ROOT\CLSID\{...}\InprocServer32`.
#[allow(unsafe_code)]
pub fn is_virtual_camera_com_source_registered() -> bool {
    let subkey = wide_null(&format!("CLSID\\{VCAM_COM_CLSID}\\InprocServer32"));
    let mut hkey = HKEY::default();
    // SAFETY: `subkey` is null-terminated and `hkey` is a valid out-pointer; closed immediately on success.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if status.is_ok() {
        // SAFETY: `hkey` was opened successfully by `RegOpenKeyExW`.
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        true
    } else {
        false
    }
}

/// Checks whether the host OS exposes `MFCreateVirtualCamera` (`mfsensorgroup.dll`, Win11 22000+).
#[allow(unsafe_code)]
pub fn is_mf_virtual_camera_api_supported() -> bool {
    let dll = wide_null("mfsensorgroup.dll");
    // SAFETY: `dll` is null-terminated; library handle is freed before returning.
    let Ok(module) = (unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) }) else {
        return false;
    };
    // SAFETY: `module` is valid and symbol name is null-terminated ASCII.
    let proc = unsafe { GetProcAddress(module, PCSTR(c"MFCreateVirtualCamera".as_ptr().cast())) };
    // SAFETY: `module` was loaded above.
    unsafe {
        let _ = FreeLibrary(module);
    }
    proc.is_some()
}

struct SharedFrameMemory {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

// SAFETY: `handle` and `view` stay mapped for the entire lifetime of `SharedFrameMemory`
// and are unmapped/closed exclusively in `Drop`. Single-writer ping-pong atomic protocol
// matches `native/virtual-camera/src/SharedFrameReader.cpp`.
#[allow(unsafe_code)]
unsafe impl Send for SharedFrameMemory {}
#[allow(unsafe_code)]
unsafe impl Sync for SharedFrameMemory {}

impl SharedFrameMemory {
    #[allow(unsafe_code)]
    fn create_or_open(section_name: &str) -> Result<Self, String> {
        let wide = wide_null(section_name);
        let size_low = (VCAM_SHM_TOTAL_BYTES & 0xFFFF_FFFF) as u32;
        let size_high = ((VCAM_SHM_TOTAL_BYTES as u64) >> 32) as u32;
        // SAFETY: `INVALID_HANDLE_VALUE` requests pagefile-backed named shared memory;
        // `wide` is null-terminated and lives across the Win32 call.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                size_high,
                size_low,
                PCWSTR(wide.as_ptr()),
            )
        }
        .map_err(|err| format!("创建虚拟摄像头共享内存失败 ({section_name})：{err}"))?;

        // SAFETY: `handle` is valid; mapping the full `VCAM_SHM_TOTAL_BYTES` section.
        let view =
            unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, VCAM_SHM_TOTAL_BYTES) };
        if view.Value.is_null() {
            // SAFETY: `handle` was opened above.
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("映射虚拟摄像头共享内存失败 ({section_name})"));
        }

        // SAFETY: `view.Value` is non-null and at least `VCAM_HEADER_BYTES` (64) bytes.
        let header = unsafe { &mut *(view.Value.cast::<NativeVcamHeader>()) };
        header.magic = VCAM_IPC_MAGIC;
        header.version = VCAM_IPC_VERSION;
        header.pixel_format = VCAM_PIXEL_FORMAT_BGRA32;
        header.slot_count = VCAM_SLOT_COUNT as u32;
        header.max_width = VCAM_MAX_WIDTH;
        header.max_height = VCAM_MAX_HEIGHT;
        header.active_slot.store(0, Ordering::Relaxed);
        header.flags.store(0, Ordering::Relaxed);
        header.width.store(0, Ordering::Relaxed);
        header.height.store(0, Ordering::Relaxed);
        header.frame_seq.store(0, Ordering::Relaxed);
        header.timestamp_us.store(0, Ordering::Relaxed);
        header.heartbeat_ms.store(unix_now_ms(), Ordering::Release);

        Ok(Self { handle, view })
    }

    #[allow(unsafe_code)]
    fn header(&self) -> &NativeVcamHeader {
        // SAFETY: `self.view.Value` is mapped for `VCAM_SHM_TOTAL_BYTES >= 64` for `self`'s lifetime.
        unsafe { &*(self.view.Value.cast::<NativeVcamHeader>()) }
    }

    #[allow(unsafe_code)]
    fn write_frame(&self, width: u32, height: u32, bgra_pixels: &[u8], timestamp_us: u64) -> bool {
        if !validate_bgra_frame_bounds(width, height, bgra_pixels.len()) {
            return false;
        }
        let header = self.header();
        let next_slot = 1 - (header.active_slot.load(Ordering::Relaxed) as usize % VCAM_SLOT_COUNT);
        let slot_offset = VCAM_HEADER_BYTES + next_slot * VCAM_MAX_SLOT_BYTES;
        debug_assert!(slot_offset + bgra_pixels.len() <= VCAM_SHM_TOTAL_BYTES);

        // SAFETY: `slot_offset + bgra_pixels.len() <= VCAM_SHM_TOTAL_BYTES`, and only the
        // inactive ping-pong slot is written before publishing `active_slot` with Release ordering.
        unsafe {
            let dst = self.view.Value.cast::<u8>().add(slot_offset);
            std::ptr::copy_nonoverlapping(bgra_pixels.as_ptr(), dst, bgra_pixels.len());
        }

        header.width.store(width, Ordering::Relaxed);
        header.height.store(height, Ordering::Relaxed);
        header.timestamp_us.store(timestamp_us, Ordering::Relaxed);
        header.heartbeat_ms.store(unix_now_ms(), Ordering::Relaxed);
        header
            .active_slot
            .store(next_slot as u32, Ordering::Release);
        header.flags.store(VCAM_FLAG_ACTIVE, Ordering::Release);
        header.frame_seq.fetch_add(1, Ordering::Release);
        true
    }

    fn mark_standby(&self) {
        let header = self.header();
        header.flags.store(0, Ordering::Release);
        header.heartbeat_ms.store(unix_now_ms(), Ordering::Release);
    }
}

impl Drop for SharedFrameMemory {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        self.mark_standby();
        // SAFETY: `self.view` and `self.handle` were created in `create_or_open` and are released once.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

struct ActiveMfVirtualCamera {
    camera: IMFVirtualCamera,
    module: HMODULE,
}

// SAFETY: `IMFVirtualCamera` is an MTA COM proxy initialized under `COINIT_MULTITHREADED`
// and accessed only from `&mut self` lifecycle methods (`start`/`stop`/`drop`).
#[allow(unsafe_code)]
unsafe impl Send for ActiveMfVirtualCamera {}
#[allow(unsafe_code)]
unsafe impl Sync for ActiveMfVirtualCamera {}

impl ActiveMfVirtualCamera {
    #[allow(unsafe_code)]
    fn start(friendly_name: &str, clsid: &str) -> Result<Self, String> {
        // SAFETY: Idempotent COM & Media Foundation initialization for MTA threads.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, 0)
                .map_err(|err| format!("Media Foundation 初始化失败：{err}"))?;
        }

        let dll = wide_null("mfsensorgroup.dll");
        // SAFETY: `dll` is null-terminated; freed on error or in `Drop`.
        let module = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) }.map_err(|err| {
            format!("加载 mfsensorgroup.dll 失败（需要 Windows 11 22000+）：{err}")
        })?;

        // SAFETY: `module` is valid and symbol name is null-terminated ASCII.
        let Some(raw_fn) =
            (unsafe { GetProcAddress(module, PCSTR(c"MFCreateVirtualCamera".as_ptr().cast())) })
        else {
            // SAFETY: `module` was loaded above.
            unsafe {
                let _ = FreeLibrary(module);
            }
            return Err("系统不支持 MFCreateVirtualCamera API（需要 Windows 11 22000+）".into());
        };

        // SAFETY: Symbol signature matches Windows SDK `mfvirtualcamera.h` `MFCreateVirtualCamera`.
        let create_fn: FnMFCreateVirtualCamera = unsafe { std::mem::transmute(raw_fn) };
        let friendly_w = wide_null(friendly_name);
        let clsid_w = wide_null(clsid);
        let mut raw_cam: *mut std::ffi::c_void = std::ptr::null_mut();

        // SAFETY: All pointers are valid null-terminated UTF-16 strings and `raw_cam` is a valid out-pointer.
        let hr = unsafe {
            create_fn(
                MFVirtualCameraType_SoftwareCameraSource,
                MFVirtualCameraLifetime_Session,
                MFVirtualCameraAccess_CurrentUser,
                PCWSTR(friendly_w.as_ptr()),
                PCWSTR(clsid_w.as_ptr()),
                std::ptr::null(),
                0,
                &mut raw_cam,
            )
        };
        if hr.is_err() || raw_cam.is_null() {
            // SAFETY: `module` was loaded above.
            unsafe {
                let _ = FreeLibrary(module);
            }
            return Err(format!("MFCreateVirtualCamera 调用失败：{hr}"));
        }

        // SAFETY: `hr` succeeded and `raw_cam` is an owning `IMFVirtualCamera` COM pointer.
        let camera = unsafe { IMFVirtualCamera::from_raw(raw_cam) };
        // SAFETY: `camera` is a valid `IMFVirtualCamera` instance; `None` requests synchronous start.
        if let Err(err) = unsafe { camera.Start(None) } {
            // SAFETY: Clean up created virtual camera registration and module handle on start failure.
            unsafe {
                let _ = camera.Remove();
                let _ = FreeLibrary(module);
            }
            return Err(format!("启动 Windows 虚拟摄像头失败：{err}"));
        }

        Ok(Self { camera, module })
    }
}

impl Drop for ActiveMfVirtualCamera {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: Stop and remove session virtual camera before unloading `mfsensorgroup.dll`.
        unsafe {
            let _ = self.camera.Stop();
            let _ = self.camera.Remove();
            let _ = FreeLibrary(self.module);
        }
    }
}

/// Windows 11 virtual camera sink combining `MFCreateVirtualCamera` lifecycle control with
/// lock-free ping-pong shared-memory BGRA32 frame publishing (`Local\AirRelayVirtualCameraFrame`).
pub struct WindowsVirtualCameraSink {
    shm: Option<SharedFrameMemory>,
    active_camera: Option<ActiveMfVirtualCamera>,
    api_supported: bool,
    com_registered: bool,
    enabled: AtomicBool,
    active_width: AtomicU32,
    active_height: AtomicU32,
    frames_published: AtomicU64,
    last_error: Option<String>,
}

impl WindowsVirtualCameraSink {
    /// Creates the Windows virtual camera adapter, mapping shared memory and probing host
    /// Windows 11 `MFCreateVirtualCamera` API and COM media source DLL availability.
    pub fn new(initial_enabled: bool) -> Self {
        let api_supported = is_mf_virtual_camera_api_supported();
        let com_registered = is_virtual_camera_com_source_registered();
        let (shm, shm_err) = match SharedFrameMemory::create_or_open(VCAM_SHM_NAME) {
            Ok(mem) => (Some(mem), None),
            Err(err) => (None, Some(err)),
        };

        let mut sink = Self {
            shm,
            active_camera: None,
            api_supported,
            com_registered,
            enabled: AtomicBool::new(false),
            active_width: AtomicU32::new(0),
            active_height: AtomicU32::new(0),
            frames_published: AtomicU64::new(0),
            last_error: shm_err,
        };
        sink.set_enabled(initial_enabled);
        sink
    }

    /// Re-probes COM CLSID registration (e.g., after the user runs `regsvr32 AirRelayVirtualCam.dll`).
    pub fn reprobe(&mut self) {
        self.api_supported = is_mf_virtual_camera_api_supported();
        self.com_registered = is_virtual_camera_com_source_registered();
        let want_enabled = self.enabled.load(Ordering::Acquire);
        if want_enabled && self.active_camera.is_none() {
            self.set_enabled(true);
        }
    }
}

impl VirtualCameraSink for WindowsVirtualCameraSink {
    fn set_enabled(&mut self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
        if !enabled {
            self.active_camera = None;
            if let Some(shm) = self.shm.as_ref() {
                shm.mark_standby();
            }
            return;
        }

        if self.active_camera.is_some() {
            return;
        }
        self.com_registered = is_virtual_camera_com_source_registered();
        if !self.api_supported || !self.com_registered || self.shm.is_none() {
            return;
        }

        match ActiveMfVirtualCamera::start(VCAM_FRIENDLY_NAME, VCAM_COM_CLSID) {
            Ok(cam) => {
                self.active_camera = Some(cam);
                self.last_error = None;
            }
            Err(err) => {
                self.last_error = Some(err);
            }
        }
    }

    fn publish_bgra_frame(
        &self,
        width: u32,
        height: u32,
        bgra_pixels: &[u8],
        timestamp_us: u64,
    ) -> bool {
        if !self.enabled.load(Ordering::Acquire) {
            return false;
        }
        let Some(shm) = self.shm.as_ref() else {
            return false;
        };
        if shm.write_frame(width, height, bgra_pixels, timestamp_us) {
            self.active_width.store(width, Ordering::Relaxed);
            self.active_height.store(height, Ordering::Relaxed);
            self.frames_published.fetch_add(1, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    fn clear_to_standby(&self) {
        if let Some(shm) = self.shm.as_ref() {
            shm.mark_standby();
        }
        self.active_width.store(0, Ordering::Relaxed);
        self.active_height.store(0, Ordering::Relaxed);
    }

    fn status(&self) -> VirtualCameraStatusSnapshot {
        let enabled = self.enabled.load(Ordering::Acquire);
        let (state, detail) = if !self.api_supported {
            (
                VirtualCameraState::UnsupportedOs,
                "需要 Windows 11 (Build 22000+) 以支持 MFCreateVirtualCamera".into(),
            )
        } else if !self.com_registered {
            (
                VirtualCameraState::SourceNotRegistered,
                format!("共享帧通道已就绪；请注册 AirRelayVirtualCam.dll ({VCAM_COM_CLSID})"),
            )
        } else if let Some(err) = self.last_error.as_ref() {
            (VirtualCameraState::Error(err.clone()), err.clone())
        } else if enabled && self.active_camera.is_some() {
            (
                VirtualCameraState::Active,
                format!("已向系统注册「{VCAM_FRIENDLY_NAME}」，可供 OBS / 会议软件直接调用"),
            )
        } else {
            (VirtualCameraState::Standby, "虚拟摄像头已暂停转发".into())
        };

        VirtualCameraStatusSnapshot {
            enabled,
            state,
            friendly_name: VCAM_FRIENDLY_NAME.to_string(),
            com_source_registered: self.com_registered,
            active_width: self.active_width.load(Ordering::Relaxed),
            active_height: self.active_height.load(Ordering::Relaxed),
            frames_published: self.frames_published.load(Ordering::Relaxed),
            detail,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_frame_memory_round_trips_bgra_frame_and_standby_flag() {
        let section = format!(
            "Local\\AirRelayVcamTest_{}_{}",
            std::process::id(),
            unix_now_ms()
        );
        let shm = SharedFrameMemory::create_or_open(&section).expect("create shared memory");
        let frame = vec![0x7Fu8; 320 * 180 * 4];

        assert!(shm.write_frame(320, 180, &frame, 123_456));
        let hdr = shm.header();
        assert_eq!(hdr.magic, VCAM_IPC_MAGIC);
        assert_eq!(hdr.version, VCAM_IPC_VERSION);
        assert_eq!(hdr.width.load(Ordering::Acquire), 320);
        assert_eq!(hdr.height.load(Ordering::Acquire), 180);
        assert_eq!(hdr.frame_seq.load(Ordering::Acquire), 1);
        assert_eq!(hdr.timestamp_us.load(Ordering::Acquire), 123_456);
        assert_eq!(hdr.flags.load(Ordering::Acquire), VCAM_FLAG_ACTIVE);

        shm.mark_standby();
        assert_eq!(hdr.flags.load(Ordering::Acquire), 0);
    }
}
