#pragma once

// Shared-memory lock-free SPSC ring-buffer ABI between AirRelay Desktop (Rust user-mode)
// and AirRelayVirtualMic.sys (Windows SysVAD WaveRT virtual microphone driver).
//
// MUST stay byte-for-byte identical to `crates/relay-core/src/virtual_mic.rs`.

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define AIRRELAY_VMIC_MAGIC            0x4D565241u /* "ARVM" little-endian */
#define AIRRELAY_VMIC_VERSION          1u
#define AIRRELAY_VMIC_SAMPLE_RATE_HZ   48000u
#define AIRRELAY_VMIC_CHANNELS         2u
#define AIRRELAY_VMIC_CAPACITY_FRAMES  4096u       /* Power of two (~85.3 ms @ 48 kHz) */
#define AIRRELAY_VMIC_HEADER_BYTES     64u

#define AIRRELAY_VMIC_SHM_KERNEL_NAME  L"\\BaseNamedObjects\\AirRelayVirtualMicRing"
#define AIRRELAY_VMIC_SHM_GLOBAL_NAME  L"Global\\AirRelayVirtualMicRing"
#define AIRRELAY_VMIC_SHM_LOCAL_NAME   L"Local\\AirRelayVirtualMicRing"

/* Header flags */
#define AIRRELAY_VMIC_FLAG_DRIVER_READY 0x00000001u
#define AIRRELAY_VMIC_FLAG_WRITER_ACTIVE 0x00000002u

#pragma pack(push, 1)
typedef struct AirRelayVmicRingHeader {
    uint32_t magic;            /* offset  0: AIRRELAY_VMIC_MAGIC */
    uint32_t version;          /* offset  4: AIRRELAY_VMIC_VERSION */
    uint32_t sample_rate_hz;   /* offset  8: 48000 */
    uint16_t channels;         /* offset 12: 2 (stereo interleaved f32) */
    uint16_t reserved_u16;     /* offset 14: 0 */
    uint32_t capacity_frames;  /* offset 16: 4096 (power of two) */
    uint32_t flags;            /* offset 20: AIRRELAY_VMIC_FLAG_* bitmask */
    uint64_t write_frame_pos;  /* offset 24: monotonic frame index written by Rust app */
    uint64_t read_frame_pos;   /* offset 32: monotonic frame index read by SysVAD driver */
    uint64_t underrun_count;   /* offset 40: incremented by driver on empty read */
    uint64_t overflow_count;   /* offset 48: incremented by app on full ring drop */
    uint64_t heartbeat_ms;     /* offset 56: monotonic writer heartbeat (ms) */
} AirRelayVmicRingHeader;
#pragma pack(pop)

#ifdef __cplusplus
static_assert(sizeof(AirRelayVmicRingHeader) == AIRRELAY_VMIC_HEADER_BYTES,
              "AirRelayVmicRingHeader must remain exactly 64 bytes");
#endif

/* Total section byte length: 64-byte header + 4096 stereo f32 frames = 32832 bytes */
#define AIRRELAY_VMIC_SHM_TOTAL_BYTES \
    (AIRRELAY_VMIC_HEADER_BYTES + (AIRRELAY_VMIC_CAPACITY_FRAMES * AIRRELAY_VMIC_CHANNELS * sizeof(float)))

#ifdef __cplusplus
}
#endif
