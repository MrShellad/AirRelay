//! Narrow JNI boundary exposed to Kotlin (`com.airrelay.android.core.AirRelayNative`).
//!
//! Decoupling & safety contract:
//! - All session, pairing, protocol, and QUIC/Opus logic lives in `relay-mobile-core` (0% `unsafe`).
//! - `unsafe` in this crate is strictly confined to opaque handle pointer cast (`jlong <-> *mut AirRelayAndroidHandle`)
//!   with explicit null checks; Kotlin owns the handle lifetime and must stop audio threads before `nativeDestroy`.
//! - Hot-path audio calls (`nativePushAudioF32` / `nativePullAudioF32`) touch only the lock-avoiding
//!   `AudioIngestSlot` / `AudioReceiveSlot` using fixed stack chunks (zero heap allocation, never locking the engine).

#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use jni::{
    JNIEnv,
    objects::{JClass, JFloatArray, JObject, JObjectArray, JString},
    sys::{jboolean, jfloat, jint, jlong, jstring},
};
use relay_mobile_core::{
    AudioIngestSlot, AudioPushOutcome, AudioReceiveSlot, MobileAudioEngine, MobileCoreConfig,
};
use relay_protocol::{
    control::{MetadataPayload, RemoteInputDevice},
    discovery::DeviceKind,
};

pub const STATUS_OK: jint = 0;
pub const STATUS_DROPPED_BACKPRESSURE: jint = 1;
pub const STATUS_ERR_INVALID_ARG: jint = -1;
pub const STATUS_ERR_STATE: jint = -2;
pub const STATUS_ERR_LOCK_POISONED: jint = -3;

const AUDIO_STACK_CHUNK_SAMPLES: usize = 2048;

/// Opaque JNI handle owning the safe `MobileAudioEngine` and lock-avoiding TX/RX audio slots.
pub struct AirRelayAndroidHandle {
    engine: Mutex<MobileAudioEngine>,
    ingest_slot: Arc<AudioIngestSlot>,
    receive_slot: Arc<AudioReceiveSlot>,
}

impl AirRelayAndroidHandle {
    pub fn create_from_json(config_json: &str) -> Result<Self, String> {
        let config: MobileCoreConfig = serde_json::from_str(config_json)
            .map_err(|err| format!("解析 Android 核心配置 JSON 失败：{err}"))?;
        let ingest_slot = Arc::new(AudioIngestSlot::new());
        let receive_slot = Arc::new(AudioReceiveSlot::new());
        let engine = MobileAudioEngine::start_with_kind(
            config,
            DeviceKind::AndroidPhone,
            Arc::clone(&ingest_slot),
            Arc::clone(&receive_slot),
        )?;
        Ok(Self {
            engine: Mutex::new(engine),
            ingest_slot,
            receive_slot,
        })
    }
}

fn handle_ref<'a>(handle: jlong) -> Option<&'a AirRelayAndroidHandle> {
    if handle == 0 {
        return None;
    }
    let ptr = handle as *const AirRelayAndroidHandle;
    if ptr.is_null() {
        return None;
    }
    // SAFETY: Caller passes a live handle returned by `nativeCreate` that has not yet been destroyed.
    Some(unsafe { &*ptr })
}

fn read_jstring(env: &mut JNIEnv, input: &JString) -> Result<String, jint> {
    if input.is_null() {
        return Err(STATUS_ERR_INVALID_ARG);
    }
    env.get_string(input)
        .map(|s| s.into())
        .map_err(|_| STATUS_ERR_INVALID_ARG)
}

fn write_err_out(env: &mut JNIEnv, err_out: &JObjectArray, message: &str) {
    if err_out.is_null() {
        return;
    }
    if let Ok(len) = env.get_array_length(err_out)
        && len > 0
        && let Ok(jmsg) = env.new_string(message)
    {
        let _ = env.set_object_array_element(err_out, 0, JObject::from(jmsg));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeCreate(
    mut env: JNIEnv,
    _class: JClass,
    config_json: JString,
    err_out: JObjectArray,
) -> jlong {
    let raw_json = match read_jstring(&mut env, &config_json) {
        Ok(s) => s,
        Err(_) => {
            write_err_out(&mut env, &err_out, "config_json 不能为空且必须为有效 UTF-8");
            return 0;
        }
    };

    match AirRelayAndroidHandle::create_from_json(&raw_json) {
        Ok(handle) => Box::into_raw(Box::new(handle)) as jlong,
        Err(err) => {
            write_err_out(&mut env, &err_out, &err);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeDestroy(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle == 0 {
        return;
    }
    let ptr = handle as *mut AirRelayAndroidHandle;
    if ptr.is_null() {
        return;
    }
    // SAFETY: `handle` was allocated by `Box::into_raw` in `nativeCreate` and is destroyed at most once.
    let boxed = unsafe { Box::from_raw(ptr) };
    if let Ok(mut engine) = boxed.engine.lock() {
        engine.stop_mic_stream();
    }
    drop(boxed);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativePollSnapshotJson(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let Some(h) = handle_ref(handle) else {
        return std::ptr::null_mut();
    };
    let Ok(mut engine) = h.engine.lock() else {
        return std::ptr::null_mut();
    };
    let snapshot = engine.poll_snapshot();
    let Ok(json) = serde_json::to_string(&snapshot) else {
        return std::ptr::null_mut();
    };
    match env.new_string(json) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeUpsertDiscoveredPeer(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    host_ip: JString,
    port: jint,
    txt_records_json: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(port_u16) = u16::try_from(port) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(host) = read_jstring(&mut env, &host_ip) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(txt_json) = read_jstring(&mut env, &txt_records_json) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(txt_records) = serde_json::from_str::<HashMap<String, String>>(&txt_json) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.upsert_discovered_peer(&host, port_u16, &txt_records) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeRemoveDiscoveredPeer(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    device_id: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(id) = read_jstring(&mut env, &device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.remove_discovered_peer(&id);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeBeginPairing(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    device_id: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(id) = read_jstring(&mut env, &device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.begin_pairing(&id) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeBeginManualPairing(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    address: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(addr) = read_jstring(&mut env, &address) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.begin_manual_pairing(&addr) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeConfirmPairing(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.confirm_pairing() {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeRejectPairing(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.reject_pairing();
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeRevokePairing(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    device_id: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(id) = read_jstring(&mut env, &device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.revoke_pairing(&id) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeStartMicStream(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    device_id: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(id) = read_jstring(&mut env, &device_id) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    match engine.start_mic_stream(&id) {
        Ok(()) => STATUS_OK,
        Err(_) => STATUS_ERR_STATE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeStopMicStream(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.stop_mic_stream();
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetBitrateKbps(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    bitrate_kbps: jint,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(kbps) = u16::try_from(bitrate_kbps) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_bitrate_kbps(kbps);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetEncryptedTransport(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    enabled: jboolean,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_encrypted_transport(enabled != 0);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetTestToneEnabled(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    enabled: jboolean,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_test_tone_enabled(enabled != 0);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetPlaybackEnabled(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    enabled: jboolean,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_playback_enabled(enabled != 0);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetPlaybackMuted(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    muted: jboolean,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_playback_muted(muted != 0);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetPlaybackGain(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    gain: jfloat,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_playback_gain(gain);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetDenoiseLevel(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    level: jint,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(level_u8) = u8::try_from(level) else {
        return STATUS_ERR_INVALID_ARG;
    };
    h.ingest_slot.set_denoise_level(level_u8);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeSetInputDevices(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    devices_json: JString,
    selected_input_id: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(devices_str) = read_jstring(&mut env, &devices_json) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(devices) = serde_json::from_str::<Vec<RemoteInputDevice>>(&devices_str) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let selected = if selected_input_id.is_null() {
        None
    } else {
        match read_jstring(&mut env, &selected_input_id) {
            Ok(s) if !s.is_empty() => Some(s),
            Ok(_) => None,
            Err(code) => return code,
        }
    };
    let Ok(mut engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.set_local_input_devices(devices, selected);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativePushMetadataJson(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    payload_json: JString,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(raw) = read_jstring(&mut env, &payload_json) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(payload) = serde_json::from_str::<MetadataPayload>(&raw) else {
        return STATUS_ERR_INVALID_ARG;
    };
    let Ok(engine) = h.engine.lock() else {
        return STATUS_ERR_LOCK_POISONED;
    };
    engine.push_metadata_to_paired_peers(payload);
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativeResetDiagnostics(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    h.ingest_slot.reset_diagnostics();
    h.receive_slot.reset_diagnostics();
    STATUS_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativePushAudioF32(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    samples: JFloatArray,
    sample_count: jint,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return STATUS_ERR_INVALID_ARG;
    };
    if sample_count <= 0 {
        return STATUS_OK;
    }
    if samples.is_null() {
        return STATUS_ERR_INVALID_ARG;
    }
    let total = sample_count as usize;
    let mut stack_buf = [0.0f32; AUDIO_STACK_CHUNK_SAMPLES];
    let mut offset = 0usize;
    let mut dropped = false;
    while offset < total {
        let chunk = (total - offset).min(AUDIO_STACK_CHUNK_SAMPLES);
        if env
            .get_float_array_region(&samples, offset as i32, &mut stack_buf[..chunk])
            .is_err()
        {
            return STATUS_ERR_INVALID_ARG;
        }
        if h.ingest_slot.push_interleaved_f32(&stack_buf[..chunk])
            == AudioPushOutcome::DroppedBackpressure
        {
            dropped = true;
        }
        offset += chunk;
    }
    if dropped {
        STATUS_DROPPED_BACKPRESSURE
    } else {
        STATUS_OK
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_airrelay_android_core_AirRelayNative_nativePullAudioF32(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    out_samples: JFloatArray,
    max_samples: jint,
) -> jint {
    let Some(h) = handle_ref(handle) else {
        return 0;
    };
    if max_samples <= 0 || out_samples.is_null() {
        return 0;
    }
    let total = max_samples as usize;
    let mut stack_buf = [0.0f32; AUDIO_STACK_CHUNK_SAMPLES];
    let mut offset = 0usize;
    let mut live_total = 0usize;
    while offset < total {
        let chunk = (total - offset).min(AUDIO_STACK_CHUNK_SAMPLES);
        let live = h.receive_slot.pull_interleaved_f32(&mut stack_buf[..chunk]);
        if env
            .set_float_array_region(&out_samples, offset as i32, &stack_buf[..chunk])
            .is_err()
        {
            return live_total as jint;
        }
        live_total += live;
        offset += chunk;
    }
    live_total as jint
}

#[cfg(test)]
mod tests {
    use super::AirRelayAndroidHandle;

    #[test]
    fn android_handle_advertises_android_kind_and_prefix() {
        let cfg = r#"{"device_name":"Pixel 9 Pro","storage_path":"","preferred_port":19590,"transport_hint":"wifi"}"#;
        let handle = AirRelayAndroidHandle::create_from_json(cfg).expect("create android handle");
        let snapshot = handle.engine.lock().unwrap().poll_snapshot();
        assert_eq!(snapshot.local_device_name, "Pixel 9 Pro");
        assert!(snapshot.local_device_id.starts_with("android-"));
        assert_eq!(
            snapshot.bonjour_txt_records.get("kind").map(String::as_str),
            Some("android")
        );
    }
}
