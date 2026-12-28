#include "SharedFrameReader.h"

#include <algorithm>
#include <cstring>

namespace airrelay {

SharedFrameReader::~SharedFrameReader() {
    Unmap();
}

bool SharedFrameReader::EnsureMapped() {
    if (view_ != nullptr) {
        return true;
    }
    mapping_ = OpenFileMappingW(FILE_MAP_READ, FALSE, AIRRELAY_VCAM_SHM_NAME);
    if (mapping_ == nullptr) {
        return false;
    }
    view_ = static_cast<uint8_t*>(
        MapViewOfFile(mapping_, FILE_MAP_READ, 0, 0, AIRRELAY_VCAM_SHM_TOTAL_BYTES));
    if (view_ == nullptr) {
        CloseHandle(mapping_);
        mapping_ = nullptr;
        return false;
    }
    return true;
}

void SharedFrameReader::Unmap() {
    if (view_ != nullptr) {
        UnmapViewOfFile(view_);
        view_ = nullptr;
    }
    if (mapping_ != nullptr) {
        CloseHandle(mapping_);
        mapping_ = nullptr;
    }
}

static void FillStandbyFrameBgra32(uint32_t width, uint32_t height, uint8_t* dst) {
    // Deep studio slate (#0E1726) matching AirRelay dark theme so third-party apps never freeze.
    const uint32_t total_px = width * height;
    for (uint32_t i = 0; i < total_px; ++i) {
        dst[i * 4 + 0] = 0x26; // B
        dst[i * 4 + 1] = 0x17; // G
        dst[i * 4 + 2] = 0x0E; // R
        dst[i * 4 + 3] = 0xFF; // A
    }
}

bool SharedFrameReader::ReadFrameBgra32(uint32_t target_width,
                                        uint32_t target_height,
                                        uint8_t* out_bgra,
                                        uint64_t& out_timestamp_us) {
    out_timestamp_us = 0;
    if (!EnsureMapped()) {
        FillStandbyFrameBgra32(target_width, target_height, out_bgra);
        return false;
    }

    const auto* hdr = reinterpret_cast<const AirRelayVcamHeader*>(view_);
    if (hdr->magic != AIRRELAY_VCAM_IPC_MAGIC || hdr->version != AIRRELAY_VCAM_IPC_VERSION) {
        FillStandbyFrameBgra32(target_width, target_height, out_bgra);
        return false;
    }

    const uint32_t flags = hdr->flags.load(std::memory_order_acquire);
    if ((flags & AIRRELAY_VCAM_FLAG_ACTIVE) == 0) {
        FillStandbyFrameBgra32(target_width, target_height, out_bgra);
        return false;
    }

    const uint32_t slot = hdr->active_slot.load(std::memory_order_acquire) % AIRRELAY_VCAM_SLOT_COUNT;
    const uint32_t src_w = hdr->width.load(std::memory_order_relaxed);
    const uint32_t src_h = hdr->height.load(std::memory_order_relaxed);
    out_timestamp_us = hdr->timestamp_us.load(std::memory_order_relaxed);

    if (src_w == 0 || src_h == 0 || src_w > AIRRELAY_VCAM_MAX_WIDTH || src_h > AIRRELAY_VCAM_MAX_HEIGHT) {
        FillStandbyFrameBgra32(target_width, target_height, out_bgra);
        return false;
    }

    const uint8_t* src = view_ + AIRRELAY_VCAM_HEADER_BYTES + slot * AIRRELAY_VCAM_MAX_SLOT_BYTES;
    if (src_w == target_width && src_h == target_height) {
        std::memcpy(out_bgra, src, static_cast<size_t>(target_width) * target_height * 4);
        return true;
    }

    // Nearest-neighbor aspect-preserving fit into target output dimensions.
    FillStandbyFrameBgra32(target_width, target_height, out_bgra);
    const double scale = std::min(static_cast<double>(target_width) / src_w,
                                  static_cast<double>(target_height) / src_h);
    const uint32_t draw_w = std::max<uint32_t>(1, static_cast<uint32_t>(src_w * scale));
    const uint32_t draw_h = std::max<uint32_t>(1, static_cast<uint32_t>(src_h * scale));
    const uint32_t off_x = (target_width - draw_w) / 2;
    const uint32_t off_y = (target_height - draw_h) / 2;

    for (uint32_t y = 0; y < draw_h; ++y) {
        const uint32_t sy = std::min(src_h - 1, (y * src_h) / draw_h);
        const uint8_t* src_row = src + static_cast<size_t>(sy) * src_w * 4;
        uint8_t* dst_row = out_bgra + (static_cast<size_t>(off_y + y) * target_width + off_x) * 4;
        for (uint32_t x = 0; x < draw_w; ++x) {
            const uint32_t sx = std::min(src_w - 1, (x * src_w) / draw_w);
            std::memcpy(dst_row + x * 4, src_row + sx * 4, 4);
        }
    }
    return true;
}

} // namespace airrelay
