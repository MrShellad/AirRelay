#pragma once

#include "../include/airrelay_vmic_ipc.h"
#include <stddef.h>
#include <stdint.h>

namespace airrelay::vmic {

/// Zero-allocation, lock-free SPSC consumer intended for SysVAD's WaveRT capture
/// callback (`CMiniportWaveRTStream::ReadBytes`).
///
/// Safety & real-time guarantees:
/// - Never allocates memory, never acquires locks, and never waits on user-mode events.
/// - On underrun (e.g. AirRelay Desktop closed or paused), smoothly decays the last
///   sample to silence so meeting/recording apps never receive clicks or pops.
class RingBufferReader {
public:
    RingBufferReader() noexcept = default;

    /// Attaches to an already-mapped shared-memory section of at least
    /// `AIRRELAY_VMIC_SHM_TOTAL_BYTES` bytes.
    bool Attach(void* mapped_section, size_t section_bytes) noexcept;
    void Detach() noexcept;

    /// Reads `frame_count` stereo `float` frames into `dst_interleaved_f32`.
    /// Returns the number of frames satisfied from live audio (remainder smoothly faded to 0).
    size_t ReadInterleavedF32(float* dst_interleaved_f32, size_t frame_count) noexcept;

    /// Convenience adapter for 16-bit signed PCM WaveRT capture buffers.
    size_t ReadInterleavedI16(int16_t* dst_interleaved_i16, size_t frame_count) noexcept;

    bool IsAttached() const noexcept { return header_ != nullptr; }

private:
    AirRelayVmicRingHeader* header_ = nullptr;
    const float* samples_ = nullptr;
    uint32_t capacity_mask_ = 0;
    float last_sample_[AIRRELAY_VMIC_CHANNELS] = {0.0f, 0.0f};
};

} // namespace airrelay::vmic
