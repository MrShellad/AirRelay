// AirRelay Virtual Microphone — SysVAD WaveRT Capture Integration Shim
//
// Drop this file alongside `RingBufferReader.{h,cpp}` and `include/airrelay_vmic_ipc.h`
// into Microsoft's WDK SysVAD `TabletAudioSample` capture stream implementation
// (`minwavertstream.cpp`, inside `CMiniportWaveRTStream::ReadBytes`).
//
// Lifecycle:
// 1. At `AddDevice` / adapter startup (PASSIVE_LEVEL), call `AirRelayVmicCreateSharedSection()`
//    to create `\BaseNamedObjects\AirRelayVirtualMicRing` (32,832 bytes) with user-mode
//    read/write DACL so the unprivileged AirRelay Desktop app can open and write PCM frames.
// 2. Inside `CMiniportWaveRTStream::ReadBytes` (DISPATCH_LEVEL-safe), call
//    `AirRelayVmicFillCaptureBuffer(pBuffer, ulByteCount, bitsPerSample)`.
// 3. At adapter unload (PASSIVE_LEVEL), call `AirRelayVmicDestroySharedSection()`.

#include "RingBufferReader.h"

namespace {
airrelay::vmic::RingBufferReader g_reader;
} // namespace

extern "C" {

bool AirRelayVmicInitializeHeader(void* mapped_section, size_t section_bytes) {
    if (!mapped_section || section_bytes < AIRRELAY_VMIC_SHM_TOTAL_BYTES) {
        return false;
    }

    auto* hdr = reinterpret_cast<AirRelayVmicRingHeader*>(mapped_section);
    hdr->magic = AIRRELAY_VMIC_MAGIC;
    hdr->version = AIRRELAY_VMIC_VERSION;
    hdr->sample_rate_hz = AIRRELAY_VMIC_SAMPLE_RATE_HZ;
    hdr->channels = AIRRELAY_VMIC_CHANNELS;
    hdr->reserved_u16 = 0;
    hdr->capacity_frames = AIRRELAY_VMIC_CAPACITY_FRAMES;
    hdr->flags = AIRRELAY_VMIC_FLAG_DRIVER_READY;
    hdr->write_frame_pos = 0;
    hdr->read_frame_pos = 0;
    hdr->underrun_count = 0;
    hdr->overflow_count = 0;
    hdr->heartbeat_ms = 0;

    return g_reader.Attach(mapped_section, section_bytes);
}

void AirRelayVmicShutdown() {
    g_reader.Detach();
}

/// Called from SysVAD `CMiniportWaveRTStream::ReadBytes` to supply live audio to Windows
/// capture clients (OBS, Discord, Zoom, Teams, Chrome, etc.).
void AirRelayVmicFillCaptureBuffer(void* dst_buffer, size_t byte_count, uint16_t bits_per_sample) {
    if (!dst_buffer || byte_count == 0) {
        return;
    }

    if (bits_per_sample == 32) {
        const size_t frames = byte_count / (sizeof(float) * AIRRELAY_VMIC_CHANNELS);
        g_reader.ReadInterleavedF32(reinterpret_cast<float*>(dst_buffer), frames);
    } else if (bits_per_sample == 16) {
        const size_t frames = byte_count / (sizeof(int16_t) * AIRRELAY_VMIC_CHANNELS);
        g_reader.ReadInterleavedI16(reinterpret_cast<int16_t*>(dst_buffer), frames);
    }
}

} // extern "C"
