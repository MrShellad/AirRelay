#pragma once

#include <stdint.h>

#ifdef __cplusplus
#include <atomic>
#endif

// Exact 64-byte shared-memory ABI matching `crates/relay-core/src/virtual_cam.rs`
// and `crates/relay-windows/src/virtual_cam.rs`.
#define AIRRELAY_VCAM_IPC_MAGIC      0x4356524Au /* "ARVC" little-endian */
#define AIRRELAY_VCAM_IPC_VERSION    1u
#define AIRRELAY_VCAM_PIXEL_BGRA32   1u
#define AIRRELAY_VCAM_MAX_WIDTH      1920u
#define AIRRELAY_VCAM_MAX_HEIGHT     1080u
#define AIRRELAY_VCAM_SLOT_COUNT     2u
#define AIRRELAY_VCAM_HEADER_BYTES   64u
#define AIRRELAY_VCAM_MAX_SLOT_BYTES (1920u * 1080u * 4u)
#define AIRRELAY_VCAM_SHM_TOTAL_BYTES \
    (AIRRELAY_VCAM_HEADER_BYTES + AIRRELAY_VCAM_SLOT_COUNT * AIRRELAY_VCAM_MAX_SLOT_BYTES)

#define AIRRELAY_VCAM_FLAG_ACTIVE    0x00000001u
#define AIRRELAY_VCAM_SHM_NAME       L"Local\\AirRelayVirtualCameraFrame"
#define AIRRELAY_VCAM_FRIENDLY_NAME  L"AirRelay Camera"
#define AIRRELAY_VCAM_CLSID_STR      L"{7A9E4C2B-6F1D-4E8A-B3C5-9D2E1F0A8B4C}"

#ifdef __cplusplus
struct AirRelayVcamHeader {
    uint32_t magic;
    uint32_t version;
    uint32_t pixel_format;
    uint32_t slot_count;
    uint32_t max_width;
    uint32_t max_height;
    std::atomic<uint32_t> active_slot;
    std::atomic<uint32_t> flags;
    std::atomic<uint32_t> width;
    std::atomic<uint32_t> height;
    std::atomic<uint64_t> frame_seq;
    std::atomic<uint64_t> timestamp_us;
    std::atomic<uint64_t> heartbeat_ms;
};

static_assert(sizeof(AirRelayVcamHeader) == AIRRELAY_VCAM_HEADER_BYTES,
              "AirRelayVcamHeader must be exactly 64 bytes to match Rust ABI");
#endif
