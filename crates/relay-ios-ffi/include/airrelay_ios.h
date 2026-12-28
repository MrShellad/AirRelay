#ifndef AIRRELAY_IOS_H
#define AIRRELAY_IOS_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Opaque handle owning the iOS AirRelay orchestration engine and QUIC/pairing workers. */
typedef struct AirRelayIosHandle AirRelayIosHandle;

/** Status codes returned by C-ABI calls. */
enum AirRelayIosStatus {
    AIRRELAY_IOS_OK = 0,
    AIRRELAY_IOS_DROPPED_BACKPRESSURE = 1,
    AIRRELAY_IOS_ERR_INVALID_ARG = -1,
    AIRRELAY_IOS_ERR_STATE = -2,
    AIRRELAY_IOS_ERR_LOCK_POISONED = -3,
};

/**
 * Creates and starts an AirRelay iOS engine from a UTF-8 JSON configuration string.
 * On failure returns NULL and, if `err_out` is non-NULL, writes an owned UTF-8 error message
 * that must be freed with `airrelay_ios_free_string`.
 */
AirRelayIosHandle *airrelay_ios_create(const char *config_json, char **err_out);

/** Stops all background workers and frees the handle. Safe to call with NULL. */
void airrelay_ios_destroy(AirRelayIosHandle *handle);

/** Frees any UTF-8 string previously returned by this library. Safe to call with NULL. */
void airrelay_ios_free_string(char *ptr);

/**
 * Polls pairing, remote-control, and telemetry queues without blocking and returns an owned
 * UTF-8 JSON snapshot (`IosCoreSnapshot`). Free with `airrelay_ios_free_string`.
 */
char *airrelay_ios_poll_snapshot_json(AirRelayIosHandle *handle);

/**
 * Feeds a Bonjour-discovered LAN peer (`host_ip`, `port`, and JSON map of TXT key/value strings)
 * into the shared `relay-protocol` parser.
 */
int32_t airrelay_ios_upsert_discovered_peer(
    AirRelayIosHandle *handle,
    const char *host_ip,
    uint16_t port,
    const char *txt_records_json
);

/** Removes a previously discovered LAN peer when Bonjour reports it disappeared. */
int32_t airrelay_ios_remove_discovered_peer(AirRelayIosHandle *handle, const char *device_id);

/** Initiates first-time 6-digit numeric comparison pairing with a discovered peer. */
int32_t airrelay_ios_begin_pairing(AirRelayIosHandle *handle, const char *device_id);

/** Initiates first-time pairing directly against a manual `ip:port` address (mDNS fallback). */
int32_t airrelay_ios_begin_manual_pairing(AirRelayIosHandle *handle, const char *address);

/** Confirms the active 6-digit pairing code ("codes match"). */
int32_t airrelay_ios_confirm_pairing(AirRelayIosHandle *handle);

/** Rejects or cancels the active pairing attempt. */
int32_t airrelay_ios_reject_pairing(AirRelayIosHandle *handle);

/** Revokes an existing paired device and notifies the peer if reachable. */
int32_t airrelay_ios_revoke_pairing(AirRelayIosHandle *handle, const char *device_id);

/** Starts streaming 48 kHz stereo microphone frames over QUIC to a paired device. */
int32_t airrelay_ios_start_mic_stream(AirRelayIosHandle *handle, const char *device_id);

/** Stops any active outbound microphone QUIC stream. */
int32_t airrelay_ios_stop_mic_stream(AirRelayIosHandle *handle);

/** Updates target outbound audio bitrate in kbps (`0` = lossless PCM, `64/128/192/320` = Opus). */
int32_t airrelay_ios_set_bitrate_kbps(AirRelayIosHandle *handle, uint16_t bitrate_kbps);

/** Toggles optional QUIC TLS 1.3 encryption for outbound LAN audio (`false` = plain LAN UDP). */
int32_t airrelay_ios_set_encrypted_transport(AirRelayIosHandle *handle, bool enabled);

/** Toggles built-in 440 Hz stereo sine test tone for isolating mic capture vs network/playback. */
int32_t airrelay_ios_set_test_tone_enabled(AirRelayIosHandle *handle, bool enabled);

/** Enables or disables receiving and playing back audio streamed from paired PCs. */
int32_t airrelay_ios_set_playback_enabled(AirRelayIosHandle *handle, bool enabled);

/** Mutes or unmutes incoming PC audio playback. */
int32_t airrelay_ios_set_playback_muted(AirRelayIosHandle *handle, bool muted);

/** Updates incoming PC audio playback gain (`0.0..=2.0`). */
int32_t airrelay_ios_set_playback_gain(AirRelayIosHandle *handle, float gain);

/** Updates outbound neural voice denoise level (`0` = Off, `1` = Standard, `2` = Strong). */
int32_t airrelay_ios_set_denoise_level(AirRelayIosHandle *handle, uint8_t level);

/**
 * Publishes available local microphone inputs (JSON array of `{id, name, is_default}`)
 * and the currently selected input ID (nullable) to paired PCs for remote mic selection.
 */
int32_t airrelay_ios_set_input_devices(
    AirRelayIosHandle *handle,
    const char *devices_json,
    const char *selected_input_id
);

/**
 * Broadcasts a JSON-encoded `MetadataPayload` (`device_health`, `camera_telemetry`, or `custom`)
 * over the authenticated QUIC metadata channel to all paired peers.
 */
int32_t airrelay_ios_push_metadata_json(
    AirRelayIosHandle *handle,
    const char *payload_json
);

/**
 * Resets accumulated TX/RX diagnostic counters (dropped frames, RX overflow drops)
 * without interrupting active audio streaming or playback.
 */
int32_t airrelay_ios_reset_diagnostics(AirRelayIosHandle *handle);

/**
 * Hot-path non-blocking pull for incoming 48 kHz interleaved stereo `float` PC audio.
 * Writes up to `max_samples` floats into `out_samples` (zero-filling any shortfall) and returns
 * the number of live samples written. Never blocks CoreAudio's output render thread.
 */
size_t airrelay_ios_pull_audio_f32(
    AirRelayIosHandle *handle,
    float *out_samples,
    size_t max_samples
);

/**
 * Hot-path audio ingest for interleaved 48 kHz stereo `float` (`-1.0..=1.0`) microphone samples.
 * Never blocks on network I/O or UI polling; drops excess frames on backpressure and returns
 * `AIRRELAY_IOS_DROPPED_BACKPRESSURE`.
 */
int32_t airrelay_ios_push_audio_f32(
    AirRelayIosHandle *handle,
    const float *samples,
    size_t sample_count
);

#ifdef __cplusplus
}
#endif

#endif /* AIRRELAY_IOS_H */
