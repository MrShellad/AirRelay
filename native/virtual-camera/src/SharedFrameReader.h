#pragma once

#include <windows.h>
#include <stdint.h>
#include <vector>

#include "../include/airrelay_vcam_ipc.h"

namespace airrelay {

/// Lock-free consumer for `Local\AirRelayVirtualCameraFrame` ping-pong BGRA32 frames.
/// Never blocks Media Foundation FrameServer callbacks; emits a dark standby frame when
/// AirRelay Desktop is paused, disconnected, or not running.
class SharedFrameReader {
public:
    SharedFrameReader() = default;
    ~SharedFrameReader();

    SharedFrameReader(const SharedFrameReader&) = delete;
    SharedFrameReader& operator=(const SharedFrameReader&) = delete;

    bool EnsureMapped();
    void Unmap();

    /// Copies the latest complete BGRA32 frame (or a clean standby frame if inactive) into `out_bgra`,
    /// scaling/letterboxing or matching `target_width x target_height`.
    /// Returns `true` if a live AirRelay frame was read, `false` if standby placeholder was emitted.
    bool ReadFrameBgra32(uint32_t target_width,
                         uint32_t target_height,
                         uint8_t* out_bgra,
                         uint64_t& out_timestamp_us);

private:
    HANDLE mapping_ = nullptr;
    uint8_t* view_ = nullptr;
};

} // namespace airrelay
