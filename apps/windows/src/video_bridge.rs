//! Application orchestration bridge wiring `relay-transport`'s `UdpVideoReceiver`
//! (H.264 Annex-B LAN UDP `b"AV"`, `service_port + 2000`) into GPUI `RenderImage` frames
//! and `MediaUiState` real-time video telemetry.

use std::sync::Arc;

use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};
use relay_core::{
    video::{VideoDecoder, VideoTelemetry},
    virtual_cam::VirtualCameraSink,
};
use relay_protocol::{discovery::DeviceId, video::video_port_for};
use relay_transport::{DecodedVideoFrame, OpenH264Decoder, UdpVideoReceiver};
use relay_windows::{MfH264Decoder, WindowsVirtualCameraSink};
use smallvec::SmallVec;

use crate::view_model::MediaUiState;

/// Application-layer controller for receiving, transforming, presenting, and publishing
/// mobile video streams into the Windows 11 virtual camera (`MFCreateVirtualCamera`).
pub struct VideoBridge {
    receiver: Option<UdpVideoReceiver>,
    vcam_sink: WindowsVirtualCameraSink,
    last_vcam_enabled: bool,
    service_port: u16,
    listen_port: u16,
    current_image: Option<Arc<RenderImage>>,
    stale_images: Vec<Arc<RenderImage>>,
}

impl VideoBridge {
    /// Starts the LAN TCP+UDP video receiver bound to `video_port_for(service_port)`,
    /// preferring Windows D3D11 Media Foundation hardware decoding on `adapter_pref`
    /// (`"auto"`, `"dxgi:<idx>"`, or `"software"`) and falling back to OpenH264.
    pub fn start(service_port: u16, allowed_peers: Vec<DeviceId>, adapter_pref: &str) -> Self {
        let peers: Vec<String> = allowed_peers
            .into_iter()
            .map(|id| id.as_str().to_string())
            .collect();
        let receiver = Self::spawn_receiver(service_port, peers, adapter_pref);
        let listen_port = receiver
            .as_ref()
            .map(|r| r.local_addr().port())
            .unwrap_or_else(|| video_port_for(service_port));
        Self {
            receiver,
            vcam_sink: WindowsVirtualCameraSink::new(true),
            last_vcam_enabled: true,
            service_port,
            listen_port,
            current_image: None,
            stale_images: Vec::new(),
        }
    }

    /// Updates virtual camera forwarding enablement (`MFCreateVirtualCamera` Start/Stop).
    pub fn set_vcam_enabled(&mut self, enabled: bool) {
        self.last_vcam_enabled = enabled;
        self.vcam_sink.set_enabled(enabled);
    }

    /// Re-probes `AirRelayVirtualCam.dll` COM registration on the host.
    #[allow(dead_code)]
    pub fn reprobe_vcam(&mut self) {
        self.vcam_sink.reprobe();
    }

    fn spawn_receiver(
        service_port: u16,
        peers: Vec<String>,
        adapter_pref: &str,
    ) -> Option<UdpVideoReceiver> {
        let decoder: Option<Box<dyn VideoDecoder>> =
            match MfH264Decoder::new_with_adapter(adapter_pref) {
                Ok(mf) => Some(Box::new(mf)),
                Err(_) => OpenH264Decoder::new()
                    .ok()
                    .map(|sw| Box::new(sw) as Box<dyn VideoDecoder>),
            };
        decoder.and_then(|dec| UdpVideoReceiver::start_with_decoder(service_port, peers, dec).ok())
    }

    /// Hot-restarts the video receiver with a newly selected GPU/software decoder adapter.
    pub fn restart_with_adapter(&mut self, adapter_pref: &str, paired_ids: &[String]) {
        if let Some(prev) = self.receiver.take() {
            prev.stop();
        }
        if let Some(prev_img) = self.current_image.take() {
            self.stale_images.push(prev_img);
        }
        self.receiver = Self::spawn_receiver(self.service_port, paired_ids.to_vec(), adapter_pref);
        self.listen_port = self
            .receiver
            .as_ref()
            .map(|r| r.local_addr().port())
            .unwrap_or_else(|| video_port_for(self.service_port));
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_port
    }

    /// Synchronizes the paired-peer allowlist (`NFR-04`) so unpaired senders are dropped immediately.
    pub fn sync_allowed_peers(&self, paired_ids: &[String]) {
        if let Some(rx) = self.receiver.as_ref() {
            rx.set_allowed_peers(paired_ids.iter().cloned());
        }
    }

    /// Current GPU-ready frame for `img(frame)` inside the workspace video stage.
    pub fn current_image(&self) -> Option<Arc<RenderImage>> {
        self.current_image.clone()
    }

    /// Releases replaced GPU image atlas textures on the UI render pass to prevent VRAM growth.
    pub fn drain_stale_images(&mut self, window: &mut Window) {
        for stale in self.stale_images.drain(..) {
            let _ = window.drop_image(stale);
        }
    }

    /// Polls decoded video frames and telemetry without blocking UI.
    /// Always forwards decoded frames into the Windows virtual camera shared-memory IPC when
    /// `ui.vcam_enabled` is true—even while the floating PiP preview overlay is hidden.
    /// Returns `true` when a new frame arrived or telemetry/status changed.
    pub fn poll_and_project(&mut self, ui: &mut MediaUiState) -> bool {
        ui.video_listen_port = self.listen_port;
        let mut changed = false;

        if self.last_vcam_enabled != ui.vcam_enabled {
            self.last_vcam_enabled = ui.vcam_enabled;
            self.vcam_sink.set_enabled(ui.vcam_enabled);
            changed = true;
        }

        let Some(rx) = self.receiver.as_ref() else {
            let status = self.vcam_sink.status();
            if ui.vcam_status != status {
                ui.vcam_status = status;
                changed = true;
            }
            return changed;
        };

        let next_telemetry = rx.telemetry();
        if ui.video_telemetry != next_telemetry {
            ui.video_telemetry = next_telemetry.clone();
            changed = true;
        }

        if !next_telemetry.active {
            self.vcam_sink.clear_to_standby();
            if let Some(prev) = self.current_image.take() {
                self.stale_images.push(prev);
                changed = true;
            }
            let status = self.vcam_sink.status();
            if ui.vcam_status != status {
                ui.vcam_status = status;
                changed = true;
            }
            return changed;
        }

        if let Some(decoded) = rx.take_latest_frame() {
            if let Some((w, h, pixels)) = transform_bgra_frame(
                decoded,
                ui.rotation_deg,
                ui.flip_h,
                ui.flip_v,
                ui.brightness,
                ui.contrast,
            ) {
                if ui.vcam_enabled {
                    let _ = self.vcam_sink.publish_bgra_frame(
                        w,
                        h,
                        &pixels,
                        next_telemetry.frames_received,
                    );
                } else {
                    self.vcam_sink.clear_to_standby();
                }

                // Only build and upload a GPU RenderImage when the floating preview overlay is open.
                if ui.show_video_stage {
                    if let Some(rgba_buf) = RgbaImage::from_raw(w, h, pixels) {
                        let render_img = Arc::new(RenderImage::new(SmallVec::from_elem(
                            Frame::new(rgba_buf),
                            1,
                        )));
                        if let Some(prev) = self.current_image.replace(render_img) {
                            self.stale_images.push(prev);
                        }
                        changed = true;
                    }
                } else if let Some(prev) = self.current_image.take() {
                    self.stale_images.push(prev);
                    changed = true;
                }
            }
        } else if !ui.show_video_stage
            && let Some(prev) = self.current_image.take()
        {
            self.stale_images.push(prev);
            changed = true;
        }

        let status = self.vcam_sink.status();
        if ui.vcam_status != status {
            ui.vcam_status = status;
            changed = true;
        }

        changed
    }
}

impl Drop for VideoBridge {
    fn drop(&mut self) {
        if let Some(rx) = self.receiver.as_ref() {
            rx.stop();
        }
    }
}

fn transform_bgra_frame(
    mut frame: DecodedVideoFrame,
    rotation_deg: u16,
    flip_h: bool,
    flip_v: bool,
    brightness: u16,
    contrast: u16,
) -> Option<(u32, u32, Vec<u8>)> {
    let mut w = frame.width as usize;
    let mut h = frame.height as usize;
    if w == 0 || h == 0 || frame.bgra_pixels.len() != w * h * 4 {
        return None;
    }

    // Fast path: zero extra copy when no geometry or color adjustment is active.
    if brightness != 100 || contrast != 100 {
        let b_scale = f32::from(brightness) / 100.0;
        let c_scale = f32::from(contrast) / 100.0;
        for px in frame.bgra_pixels.chunks_exact_mut(4) {
            for ch in &mut px[0..3] {
                let v =
                    (((f32::from(*ch) / 255.0 - 0.5) * c_scale + 0.5) * b_scale).clamp(0.0, 1.0);
                *ch = (v * 255.0).round() as u8;
            }
        }
    }

    let rot = rotation_deg % 360;
    let pixels = if rot == 0 && !flip_h && !flip_v {
        frame.bgra_pixels
    } else {
        let (out_w, out_h) = if rot == 90 || rot == 270 {
            (h, w)
        } else {
            (w, h)
        };
        let mut dst = vec![0u8; out_w * out_h * 4];
        for y in 0..h {
            for x in 0..w {
                let sx = if flip_h { w - 1 - x } else { x };
                let sy = if flip_v { h - 1 - y } else { y };
                let (dx, dy) = match rot {
                    90 => (h - 1 - sy, sx),
                    180 => (w - 1 - sx, h - 1 - sy),
                    270 => (sy, w - 1 - sx),
                    _ => (sx, sy),
                };
                let src_off = (y * w + x) * 4;
                let dst_off = (dy * out_w + dx) * 4;
                dst[dst_off..dst_off + 4].copy_from_slice(&frame.bgra_pixels[src_off..src_off + 4]);
            }
        }
        w = out_w;
        h = out_h;
        dst
    };

    Some((w as u32, h as u32, pixels))
}

#[allow(dead_code)]
pub fn format_video_bitrate(bps: u64) -> String {
    if bps >= 1_000_000 {
        format!("{:.1} Mbps", bps as f64 / 1_000_000.0)
    } else if bps >= 1_000 {
        format!("{} kbps", bps / 1_000)
    } else {
        "—".into()
    }
}

#[allow(dead_code)]
pub fn video_source_label(telemetry: &VideoTelemetry) -> &'static str {
    if telemetry.is_screen_broadcast {
        "屏幕录制"
    } else {
        "摄像头"
    }
}
