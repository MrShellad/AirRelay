#include "RingBufferReader.h"

#ifdef _MSC_VER
#include <intrin.h>
static inline uint64_t AtomicLoadAcquire64(volatile const uint64_t* ptr) noexcept {
    uint64_t val = *ptr;
    _ReadWriteBarrier();
    return val;
}
static inline void AtomicStoreRelease64(volatile uint64_t* ptr, uint64_t val) noexcept {
    _ReadWriteBarrier();
    *ptr = val;
}
static inline void AtomicAddRelaxed64(volatile uint64_t* ptr, uint64_t delta) noexcept {
    _InterlockedExchangeAdd64(reinterpret_cast<volatile long long*>(const_cast<uint64_t*>(ptr)),
                              static_cast<long long>(delta));
}
#else
static inline uint64_t AtomicLoadAcquire64(volatile const uint64_t* ptr) noexcept {
    return __atomic_load_n(ptr, __ATOMIC_ACQUIRE);
}
static inline void AtomicStoreRelease64(volatile uint64_t* ptr, uint64_t val) noexcept {
    __atomic_store_n(ptr, val, __ATOMIC_RELEASE);
}
static inline void AtomicAddRelaxed64(volatile uint64_t* ptr, uint64_t delta) noexcept {
    __atomic_fetch_add(ptr, delta, __ATOMIC_RELAXED);
}
#endif

namespace airrelay::vmic {

static inline float ClampSample(float v) noexcept {
    if (v > 1.0f) return 1.0f;
    if (v < -1.0f) return -1.0f;
    return v;
}

bool RingBufferReader::Attach(void* mapped_section, size_t section_bytes) noexcept {
    if (!mapped_section || section_bytes < AIRRELAY_VMIC_SHM_TOTAL_BYTES) {
        return false;
    }

    auto* hdr = reinterpret_cast<AirRelayVmicRingHeader*>(mapped_section);
    if (hdr->magic != AIRRELAY_VMIC_MAGIC ||
        hdr->version != AIRRELAY_VMIC_VERSION ||
        hdr->channels != AIRRELAY_VMIC_CHANNELS ||
        hdr->capacity_frames == 0 ||
        (hdr->capacity_frames & (hdr->capacity_frames - 1)) != 0) {
        return false;
    }

    header_ = hdr;
    samples_ = reinterpret_cast<const float*>(
        reinterpret_cast<const uint8_t*>(mapped_section) + AIRRELAY_VMIC_HEADER_BYTES);
    capacity_mask_ = hdr->capacity_frames - 1;
    header_->flags |= AIRRELAY_VMIC_FLAG_DRIVER_READY;
    return true;
}

void RingBufferReader::Detach() noexcept {
    if (header_) {
        header_->flags &= ~AIRRELAY_VMIC_FLAG_DRIVER_READY;
    }
    header_ = nullptr;
    samples_ = nullptr;
    capacity_mask_ = 0;
    last_sample_[0] = 0.0f;
    last_sample_[1] = 0.0f;
}

size_t RingBufferReader::ReadInterleavedF32(float* dst, size_t frame_count) noexcept {
    if (!dst || frame_count == 0) {
        return 0;
    }

    if (!header_ || !samples_) {
        for (size_t i = 0; i < frame_count * AIRRELAY_VMIC_CHANNELS; ++i) {
            dst[i] = 0.0f;
        }
        return 0;
    }

    const uint64_t write_pos = AtomicLoadAcquire64(&header_->write_frame_pos);
    uint64_t read_pos = AtomicLoadAcquire64(&header_->read_frame_pos);

    if (read_pos > write_pos) {
        read_pos = write_pos;
    }

    const uint64_t available = write_pos - read_pos;
    const size_t to_copy = available < frame_count ? static_cast<size_t>(available) : frame_count;

    for (size_t i = 0; i < to_copy; ++i) {
        const size_t slot = static_cast<size_t>((read_pos + i) & capacity_mask_);
        const float l = ClampSample(samples_[slot * 2]);
        const float r = ClampSample(samples_[slot * 2 + 1]);
        dst[i * 2] = l;
        dst[i * 2 + 1] = r;
        last_sample_[0] = l;
        last_sample_[1] = r;
    }

    if (to_copy > 0) {
        AtomicStoreRelease64(&header_->read_frame_pos, read_pos + to_copy);
    }

    if (to_copy < frame_count) {
        AtomicAddRelaxed64(&header_->underrun_count, 1);
        for (size_t i = to_copy; i < frame_count; ++i) {
            last_sample_[0] *= 0.92f;
            last_sample_[1] *= 0.92f;
            if (last_sample_[0] > -1e-5f && last_sample_[0] < 1e-5f) last_sample_[0] = 0.0f;
            if (last_sample_[1] > -1e-5f && last_sample_[1] < 1e-5f) last_sample_[1] = 0.0f;
            dst[i * 2] = last_sample_[0];
            dst[i * 2 + 1] = last_sample_[1];
        }
    }

    return to_copy;
}

size_t RingBufferReader::ReadInterleavedI16(int16_t* dst, size_t frame_count) noexcept {
    if (!dst || frame_count == 0) {
        return 0;
    }

    // Stack-chunked conversion (64 frames = 512 bytes) — zero heap allocation.
    float temp[64 * AIRRELAY_VMIC_CHANNELS];
    size_t live_total = 0;
    size_t offset = 0;
    while (offset < frame_count) {
        const size_t chunk = (frame_count - offset) < 64 ? (frame_count - offset) : 64;
        live_total += ReadInterleavedF32(temp, chunk);
        for (size_t i = 0; i < chunk * AIRRELAY_VMIC_CHANNELS; ++i) {
            const float scaled = ClampSample(temp[i]) * 32767.0f;
            dst[(offset * AIRRELAY_VMIC_CHANNELS) + i] = static_cast<int16_t>(scaled);
        }
        offset += chunk;
    }
    return live_total;
}

} // namespace airrelay::vmic
