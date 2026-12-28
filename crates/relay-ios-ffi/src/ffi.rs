//! Narrow C-ABI boundary exposed to Swift (`include/airrelay_ios.h`).
//!
//! Safety & ownership contract:
//! - Every `unsafe` block is confined to pointer validation / C string conversion in this file.
//! - Returned `char *` strings are allocated via `CString::into_raw` and MUST be freed by calling
//!   `airrelay_ios_free_string`.
//! - `AirRelayIosHandle` is owned by Swift until `airrelay_ios_destroy` is called on a thread
//!   with exclusive access (after stopping audio capture callbacks).
//! - `airrelay_ios_push_audio_f32` only touches the lock-avoiding `AudioIngestSlot`, never locking
//!   the main engine mutex.

#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char},
    ptr, slice,
    sync::{Arc, Mutex},
};

use crate::engine::{
    AudioIngestSlot, AudioPushOutcome, AudioReceiveSlot, IosAudioEngine, IosCoreConfig,
};

pub const STATUS_OK: i32 = 0;
pub const STATUS_DROPPED_BACKPRESSURE: i32 = 1;
pub const STATUS_ERR_INVALID_ARG: i32 = -1;
pub const STATUS_ERR_STATE: i32 = -2;
pub const STATUS_ERR_LOCK_POISONED: i32 = -3;

/// Opaque FFI handle owning the safe `IosAudioEngine` and lock-avoiding TX/RX audio slots.
pub struct AirRelayIosHandle {
    engine: Mutex<IosAudioEngine>,
    ingest_slot: Arc<AudioIngestSlot>,
    receive_slot: Arc<AudioReceiveSlot>,
}

fn c_str_to_str<'a>(ptr: *const c_char) -> Result<&'a str, i32> {
    if ptr.is_null() {
        return Err(STATUS_ERR_INVALID_ARG);
    }
    // SAFETY: Caller passes a valid NUL-terminated UTF-8 C string for the duration of the FFI call.
    let cstr = unsafe { CStr::from_ptr(ptr) };
    cstr.to_str().map_err(|_| STATUS_ERR_INVALID_ARG)
}

fn into_owned_c_string(text: String) -> *mut c_char {
    let sanitized = if text.contains('\0') {
        text.replace('\0', "")
    } else {
        text
    };
    CString::new(sanitized)
        .map(CString::into_raw)
        .unwrap_or(ptr::null_mut())
}

fn write_err_out(err_out: *mut *mut c_char, message: String) {
    if !err_out.is_null() {
        // SAFETY: Caller provided a valid writable pointer slot for an owned error string.
        unsafe {
            *err_out = into_owned_c_string(message);
        }
    }
}

/// # Safety
/// `config_json` must be a valid NUL-terminated UTF-8 C string; `err_out`, if non-null, must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_create(
    config_json: *const c_char,
    err_out: *mut *mut c_char,
) -> *mut AirRelayIosHandle {
    if !err_out.is_null() {
        // SAFETY: Initialize out-parameter to NULL before any fallible step.
        unsafe {
            *err_out = ptr::null_mut();
        }
    }

    let raw_json = match c_str_to_str(config_json) {
        Ok(s) => s,
        Err(_) => {
            write_err_out(err_out, "config_json 不能为空且必须为有效 UTF-8".into());
            return ptr::null_mut();
        }
    };

    let config: IosCoreConfig = match serde_json::from_str(raw_json) {
        Ok(cfg) => cfg,
        Err(err) => {
            write_err_out(err_out, format!("解析 iOS 核心配置 JSON 失败：{err}"));
            return ptr::null_mut();
        }
    };

    let ingest_slot = Arc::new(AudioIngestSlot::new());
    let receive_slot = Arc::new(AudioReceiveSlot::new());
    match IosAudioEngine::start(config, Arc::clone(&ingest_slot), Arc::clone(&receive_slot)) {
        Ok(engine) => Box::into_raw(Box::new(AirRelayIosHandle {
            engine: Mutex::new(engine),
            ingest_slot,
            receive_slot,
        })),
        Err(err) => {
            write_err_out(err_out, err);
            ptr::null_mut()
        }
    }
}

/// # Safety
/// `handle` must be null or a pointer returned by `airrelay_ios_create` that is no longer used concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_destroy(handle: *mut AirRelayIosHandle) {
    if handle.is_null() {
        return;
    }
    // SAFETY: `handle` was allocated by `Box::into_raw` in `airrelay_ios_create` and is destroyed once.
    let boxed = unsafe { Box::from_raw(handle) };
    if let Ok(mut engine) = boxed.engine.lock() {
        engine.stop_mic_stream();
    }
    drop(boxed);
}

/// # Safety
/// `ptr` must be null or an owned string returned by this library and freed at most once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_free_string(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: `ptr` was created by `CString::into_raw` in this library and has not been freed yet.
    unsafe {
        drop(CString::from_raw(ptr));
    }
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_poll_snapshot_json(
    handle: *mut AirRelayIosHandle,
) -> *mut c_char {
    if handle.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return ptr::null_mut();
    };
    let snapshot = engine.poll_snapshot();
    drop(engine);
    match serde_json::to_string(&snapshot) {
        Ok(json) => into_owned_c_string(json),
        Err(_) => ptr::null_mut(),
    }
}

/// # Safety
/// `handle` must be live and `host_ip` / `txt_records_json` must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_upsert_discovered_peer(
    handle: *mut AirRelayIosHandle,
    host_ip: *const c_char,
    port: u16,
    txt_records_json: *const c_char,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    let Ok(host_ip) = c_str_to_str(host_ip) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(txt_json) = c_str_to_str(txt_records_json) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(txt_records) = serde_json::from_str::<HashMap<String, String>>(txt_json) else {
        return STATUS_ERR_INVALID_ARG;
    };

    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.upsert_discovered_peer(host_ip, port, &txt_records) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

/// # Safety
/// `handle` must be live and `device_id` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_remove_discovered_peer(
    handle: *mut AirRelayIosHandle,
    device_id: *const c_char,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    let Ok(device_id) = c_str_to_str(device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.remove_discovered_peer(device_id);
    STATUS_OK
}

/// # Safety
/// `handle` must be live and `device_id` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_begin_pairing(
    handle: *mut AirRelayIosHandle,
    device_id: *const c_char,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    let Ok(device_id) = c_str_to_str(device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.begin_pairing(device_id) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

/// # Safety
/// `handle` must be live and `address` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_begin_manual_pairing(
    handle: *mut AirRelayIosHandle,
    address: *const c_char,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    let Ok(address) = c_str_to_str(address) else {
        return STATUS_ERR_INVALID_ARG;
    };
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.begin_manual_pairing(address) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_confirm_pairing(handle: *mut AirRelayIosHandle) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.confirm_pairing() {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_reject_pairing(handle: *mut AirRelayIosHandle) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.reject_pairing();
    STATUS_OK
}

/// # Safety
/// `handle` must be live and `device_id` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_revoke_pairing(
    handle: *mut AirRelayIosHandle,
    device_id: *const c_char,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    let Ok(device_id) = c_str_to_str(device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.revoke_pairing(device_id) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

/// # Safety
/// `handle` must be live and `device_id` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_start_mic_stream(
    handle: *mut AirRelayIosHandle,
    device_id: *const c_char,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    let Ok(device_id) = c_str_to_str(device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.start_mic_stream(device_id) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_stop_mic_stream(handle: *mut AirRelayIosHandle) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.stop_mic_stream();
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_bitrate_kbps(
    handle: *mut AirRelayIosHandle,
    bitrate_kbps: u16,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_bitrate_kbps(bitrate_kbps);
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_encrypted_transport(
    handle: *mut AirRelayIosHandle,
    enabled: bool,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_encrypted_transport(enabled);
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_test_tone_enabled(
    handle: *mut AirRelayIosHandle,
    enabled: bool,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_test_tone_enabled(enabled);
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_playback_enabled(
    handle: *mut AirRelayIosHandle,
    enabled: bool,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_playback_enabled(enabled);
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_playback_muted(
    handle: *mut AirRelayIosHandle,
    muted: bool,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_playback_muted(muted);
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_playback_gain(
    handle: *mut AirRelayIosHandle,
    gain: f32,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_playback_gain(gain);
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_denoise_level(
    handle: *mut AirRelayIosHandle,
    level: u8,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    handle_ref.ingest_slot.set_denoise_level(level);
    STATUS_OK
}

/// # Safety
/// `handle` must be null or a live pointer returned by `airrelay_ios_create`.
/// `devices_json` must be a valid NUL-terminated UTF-8 JSON array string; `selected_input_id`
/// may be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_set_input_devices(
    handle: *mut AirRelayIosHandle,
    devices_json: *const c_char,
    selected_input_id: *const c_char,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let devices_str = match c_str_to_str(devices_json) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let devices: Vec<relay_protocol::control::RemoteInputDevice> =
        match serde_json::from_str(devices_str) {
            Ok(list) => list,
            Err(_) => return STATUS_ERR_INVALID_ARG,
        };
    let selected = if selected_input_id.is_null() {
        None
    } else {
        match c_str_to_str(selected_input_id) {
            Ok(s) if !s.is_empty() => Some(s.to_string()),
            Ok(_) => None,
            Err(code) => return code,
        }
    };
    let Ok(mut engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_local_input_devices(devices, selected);
    STATUS_OK
}

/// Pushes a JSON-encoded `MetadataPayload` over the unified QUIC metadata channel to paired peers.
///
/// # Safety
/// `handle` must be live and `payload_json` must be a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_push_metadata_json(
    handle: *mut AirRelayIosHandle,
    payload_json: *const c_char,
) -> i32 {
    if handle.is_null() || payload_json.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `payload_json` is a valid NUL-terminated UTF-8 C string.
    let Ok(raw) = unsafe { CStr::from_ptr(payload_json) }.to_str() else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(payload) = serde_json::from_str::<relay_protocol::control::MetadataPayload>(raw) else {
        return STATUS_ERR_INVALID_ARG;
    };
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    let Ok(engine) = handle_ref.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.push_metadata_to_paired_peers(payload);
    STATUS_OK
}

/// Resets accumulated TX/RX audio diagnostic counters without interrupting active streams.
///
/// # Safety
/// `handle` must be a live pointer returned by `airrelay_ios_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_reset_diagnostics(handle: *mut AirRelayIosHandle) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live for the duration of this call.
    let handle_ref = unsafe { &*handle };
    handle_ref.ingest_slot.reset_diagnostics();
    handle_ref.receive_slot.reset_diagnostics();
    STATUS_OK
}

/// # Safety
/// `handle` must be live and `out_samples` must point to at least `max_samples` writable `f32` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_pull_audio_f32(
    handle: *mut AirRelayIosHandle,
    out_samples: *mut f32,
    max_samples: usize,
) -> usize {
    if handle.is_null() || out_samples.is_null() || max_samples == 0 {
        return 0;
    }
    // SAFETY: Caller guarantees `handle` is live and `out_samples` points to `max_samples` writable floats.
    let handle_ref = unsafe { &*handle };
    let dst = unsafe { slice::from_raw_parts_mut(out_samples, max_samples) };
    handle_ref.receive_slot.pull_interleaved_f32(dst)
}

/// # Safety
/// `handle` must be live and `samples` must point to at least `sample_count` readable `f32` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airrelay_ios_push_audio_f32(
    handle: *mut AirRelayIosHandle,
    samples: *const f32,
    sample_count: usize,
) -> i32 {
    if handle.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    if sample_count == 0 {
        return STATUS_OK;
    }
    if samples.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    // SAFETY: Caller guarantees `handle` is live and `samples` points to `sample_count` readable `f32` values.
    let handle_ref = unsafe { &*handle };
    let slice = unsafe { slice::from_raw_parts(samples, sample_count) };
    match handle_ref.ingest_slot.push_interleaved_f32(slice) {
        AudioPushOutcome::Accepted => STATUS_OK,
        AudioPushOutcome::DroppedBackpressure => STATUS_DROPPED_BACKPRESSURE,
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::{CStr, CString},
        ptr,
    };

    use super::{
        STATUS_ERR_INVALID_ARG, STATUS_OK, airrelay_ios_create, airrelay_ios_destroy,
        airrelay_ios_free_string, airrelay_ios_poll_snapshot_json, airrelay_ios_push_audio_f32,
        airrelay_ios_set_bitrate_kbps, airrelay_ios_set_encrypted_transport,
    };

    #[test]
    fn c_abi_lifecycle_snapshot_and_audio_push_are_memory_safe() {
        let cfg = CString::new(
            r#"{"device_name":"FFI Test iPhone","storage_path":"","preferred_port":19490,"transport_hint":"wifi"}"#,
        )
        .unwrap();
        let mut err_ptr = ptr::null_mut();
        // SAFETY: `cfg` and `samples` are valid stack/owned buffers and `handle` is live until destroyed.
        unsafe {
            let handle = airrelay_ios_create(cfg.as_ptr(), &mut err_ptr);
            assert!(err_ptr.is_null());
            assert!(!handle.is_null());

            let snap_ptr = airrelay_ios_poll_snapshot_json(handle);
            assert!(!snap_ptr.is_null());
            let snap_json = CStr::from_ptr(snap_ptr).to_str().unwrap();
            let parsed: serde_json::Value = serde_json::from_str(snap_json).unwrap();
            assert_eq!(parsed["local_device_name"], "FFI Test iPhone");
            assert_eq!(parsed["bonjour_service_type"], "_airrelay._udp");
            assert_eq!(parsed["bonjour_txt_records"]["kind"], "ios");
            airrelay_ios_free_string(snap_ptr);

            assert_eq!(airrelay_ios_set_bitrate_kbps(handle, 192), STATUS_OK);
            assert_eq!(
                airrelay_ios_set_encrypted_transport(handle, true),
                STATUS_OK
            );
            assert_eq!(
                airrelay_ios_set_encrypted_transport(handle, false),
                STATUS_OK
            );
            let samples = [0.1f32; 480];
            assert_eq!(
                airrelay_ios_push_audio_f32(handle, samples.as_ptr(), samples.len()),
                STATUS_OK
            );
            assert_eq!(
                airrelay_ios_push_audio_f32(ptr::null_mut(), samples.as_ptr(), samples.len()),
                STATUS_ERR_INVALID_ARG
            );

            airrelay_ios_destroy(handle);
            airrelay_ios_destroy(ptr::null_mut());
        }
    }
}
