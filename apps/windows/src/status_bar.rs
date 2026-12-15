//! Bottom real-time network & mixer telemetry bar (zero borders/dividers).

use gpui::{Context, FontWeight, IntoElement, Rgba, Role, div, prelude::*};
use relay_core::audio::AudioConnectionStatus;
use relay_protocol::media::AudioCodec;

use crate::{
    DesktopView,
    components::button::{Button, ButtonSize, ButtonVariant},
    icons::{self, Icon},
    localization::Message,
    settings,
    theme::{Theme, layout, radius, sp as px, typography},
};

impl DesktopView {
    pub(crate) fn render_status_bar(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_mix = self.ui.active_virtual_mic_track_count();
        let total_mix = self.ui.mixer_tracks.len();
        let lang = self.ui.language;

        div()
            .id("bottom-status-bar")
            .h(px(layout::STATUS_HEIGHT))
            .px_4()
            .bg(theme.chrome)
            .flex()
            .items_center()
            .justify_between()
            .font_family(typography::FONT_MONO)
            .text_size(px(typography::XXS))
            .text_color(theme.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_6()
                    .child(telemetry_item(
                        Icon::DeviceMobile,
                        theme.emerald_400,
                        lang.text(Message::MixBus),
                        format!(
                            "{active_mix}/{total_mix} {}",
                            lang.text(Message::ActiveTracks)
                        ),
                        theme.emerald_400,
                    ))
                    .child(telemetry_item(
                        Icon::WifiHigh,
                        theme.cyan_400,
                        lang.text(Message::EndToEndLatency),
                        self.ui.live_latency_text(),
                        theme.text_primary,
                    ))
                    .child(telemetry_item(
                        Icon::Refresh,
                        theme.blue_400,
                        lang.text(Message::LiveBitrateColon),
                        self.ui.live_bitrate_text(),
                        theme.text_primary,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(theme.text_dim)
                            .child(lang.text(Message::PacketLossColon))
                            .child(
                                div()
                                    .text_color(theme.text_secondary)
                                    .child(self.ui.live_packet_loss_text()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(theme.text_dim)
                            .child(lang.text(Message::TransportProtocol))
                            .child(
                                div()
                                    .text_color(theme.text_secondary)
                                    .child("QUIC Datagram"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(theme.text_dim)
                            .child(lang.text(Message::AudioLink))
                            .child({
                                let (label, color) = match self.ui.audio_connection_status {
                                    AudioConnectionStatus::Idle => {
                                        ("Opus 48kHz / 5ms".to_string(), theme.text_secondary)
                                    }
                                    AudioConnectionStatus::Connecting => (
                                        format!("{}…", lang.text(Message::Connecting)),
                                        theme.cyan_400,
                                    ),
                                    AudioConnectionStatus::Connected {
                                        codec: AudioCodec::Opus,
                                    } => ("Opus 48kHz / 5ms".to_string(), theme.emerald_400),
                                    AudioConnectionStatus::Connected {
                                        codec: AudioCodec::PcmI16,
                                    } => ("PCM 48kHz / 5ms".to_string(), theme.cyan_400),
                                    AudioConnectionStatus::Connected {
                                        codec: AudioCodec::PcmI24,
                                    } => ("Hi-Res 24-bit / 2.5ms".to_string(), theme.amber_400),
                                    AudioConnectionStatus::Reconnecting { attempt } => (
                                        format!(
                                            "{}{attempt})…",
                                            lang.text(Message::ReconnectingShortPrefix)
                                        ),
                                        theme.amber_400,
                                    ),
                                    AudioConnectionStatus::RejectedUnpaired => (
                                        lang.text(Message::UnpairedBlocked).to_string(),
                                        theme.rose_400,
                                    ),
                                };
                                let is_hires_live = matches!(
                                    self.ui.audio_connection_status,
                                    AudioConnectionStatus::Connected {
                                        codec: AudioCodec::PcmI24
                                    }
                                );
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .when(is_hires_live, |row| {
                                        row.child(icons::render(
                                            Icon::HiResBadge,
                                            14.0,
                                            theme.amber_400,
                                        ))
                                    })
                                    .text_color(color)
                                    .child(label)
                            }),
                    )
                    .child(
                        Button::new("status-diagnostics-btn", lang.text(Message::Diagnostics))
                            .variant(if self.ui.show_diagnostics_popover {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Ghost
                            })
                            .size(ButtonSize::Xs)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.show_diagnostics_popover =
                                    !this.ui.show_diagnostics_popover;
                                if !this.ui.show_diagnostics_popover {
                                    this.ui.diagnostics_export_notice = None;
                                }
                                cx.notify();
                            }))
                            .render(theme),
                    ),
            )
    }

    /// Upward-anchored real-time network & audio diagnostics popover with privacy-safe JSON export.
    pub(crate) fn render_diagnostics_popover(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.ui.language;
        let buffer_text = self
            .ui
            .live_buffer_depth_ms
            .map(|ms| format!("{ms} ms"))
            .unwrap_or_else(|| "—".into());
        let selected_outputs: Vec<&str> = self
            .ui
            .master_output_device_ids
            .iter()
            .filter_map(|id| {
                self.ui
                    .output_devices
                    .iter()
                    .find(|d| &d.id == id)
                    .map(|d| d.name.as_str())
            })
            .collect();
        let output_name = if selected_outputs.is_empty() {
            lang.text(Message::RemoteOnly).into()
        } else {
            selected_outputs.join(" / ")
        };
        let status_label = match self.ui.audio_connection_status {
            AudioConnectionStatus::Idle => lang.text(Message::IdleReady).to_string(),
            AudioConnectionStatus::Connecting => lang.text(Message::Connecting).to_string(),
            AudioConnectionStatus::Connected {
                codec: AudioCodec::Opus,
            } => lang.text(Message::ConnectedOpus).to_string(),
            AudioConnectionStatus::Connected {
                codec: AudioCodec::PcmI16,
            } => lang.text(Message::ConnectedPcm16).to_string(),
            AudioConnectionStatus::Connected {
                codec: AudioCodec::PcmI24,
            } => lang.text(Message::ConnectedPcm24).to_string(),
            AudioConnectionStatus::Reconnecting { attempt } => {
                format!(
                    "{}{attempt}{}",
                    lang.text(Message::ReconnectingPrefix),
                    lang.text(Message::ReconnectingSuffix)
                )
            }
            AudioConnectionStatus::RejectedUnpaired => {
                lang.text(Message::UnpairedBlocked).to_string()
            }
        };

        div()
            .id("diagnostics-popover")
            .role(Role::Dialog)
            .aria_label(lang.text(Message::DiagnosticsDialog))
            .occlude()
            .absolute()
            .right(px(12.0))
            .bottom(px(layout::STATUS_HEIGHT + 8.0))
            .w(px(396.0))
            .p_4()
            .rounded(px(radius::XL))
            .bg(theme.popover_bg)
            .shadow(theme.shadow_floating())
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap_2p5()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icons::render(Icon::WifiHigh, 14.0, theme.cyan_400))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::DiagnosticsTitle)),
                            ),
                    )
                    .child(
                        Button::icon_only("close-diagnostics-btn", Icon::Close, lang.text(Message::CloseDiagnostics))
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Xs)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.show_diagnostics_popover = false;
                                this.ui.diagnostics_export_notice = None;
                                cx.notify();
                            }))
                            .render(theme),
                    ),
            )
            // 1. Network & Transport
            .child({
                let diag = self.ui.effective_diagnostics_counters();
                diag_section(lang.text(Message::NetworkTransport), theme)
                    .child(diag_row(lang.text(Message::LinkStatus), status_label, theme))
                    .child(diag_row(
                        lang.text(Message::LocalAddressPaired),
                        format!(
                            "{} · {}{}",
                            self.ui
                                .local_address_text()
                                .unwrap_or_else(|| lang.text(Message::NotAvailable).into()),
                            self.ui.paired_device_ids.len(),
                            lang.text(Message::DeviceCountSuffix)
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::OneWayLatency),
                        self.ui.live_latency_text(),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::LiveBitrate),
                        self.ui.live_bitrate_text(),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::PacketLossBuffer),
                        format!("{} / {buffer_text}", self.ui.live_packet_loss_text()),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::PacketCounters),
                        format!(
                            "{} / {} / {}",
                            diag.packets_sent, diag.packets_received, diag.packets_dropped
                        ),
                        theme,
                    ))
            })
            // 2. Audio Engine & Buffers
            .child({
                let diag = self.ui.effective_diagnostics_counters();
                diag_section(lang.text(Message::AudioEngineBuffers), theme)
                    .child(diag_row(lang.text(Message::MasterOutputDevice), output_name, theme))
                    .child(diag_row(
                        lang.text(Message::CaptureCounters),
                        format!(
                            "{} / {} / {}",
                            diag.capture_frames,
                            diag.capture_discontinuities,
                            diag.capture_dropped
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::MixerOutputFrames),
                        diag.mixer_frames_out.to_string(),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::RemoteMixCounters),
                        format!(
                            "{} ms / {} / {}",
                            self.ui.pipeline_debug.remote_mix_fill_ms,
                            diag.remote_mix_underruns,
                            diag.remote_mix_trims
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::PlaybackCounters),
                        format!(
                            "{} ms / {} / {}",
                            self.ui.pipeline_debug.playback_ring_fill_ms,
                            diag.playback_rebuffer_count,
                            diag.playback_overflow_count
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::PlaybackUnderrun),
                        diag.playback_underrun_samples.to_string(),
                        theme,
                    ))
            })
            // 3. Quality & Acoustic Calibration
            .child({
                let diag = self.ui.effective_diagnostics_counters();
                diag_section(lang.text(Message::QualityLatency), theme)
                    .child(diag_row(
                        lang.text(Message::ClippedSamples),
                        format!("{} / {}", diag.tx_clipped_samples, diag.rx_clipped_samples),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::DecodeCounters),
                        format!(
                            "{} / {} / {}",
                            diag.decode_errors, diag.plc_frames, diag.out_of_order_drops
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::AcousticLatency),
                        match &self.ui.latency_ping_status {
                            crate::view_model::LatencyPingStatus::Idle => lang.text(Message::Uncalibrated).into(),
                            crate::view_model::LatencyPingStatus::Running => {
                                lang.text(Message::CalibrationRunning).into()
                            }
                            crate::view_model::LatencyPingStatus::Measured {
                                latency_ms,
                                confidence,
                            } => format!("{latency_ms:.1} ms{}{:.0}%)", lang.text(Message::ConfidencePrefix), confidence * 100.0),
                            crate::view_model::LatencyPingStatus::Failed(msg) => lang.notice(msg),
                        },
                        theme,
                    ))
            })
            // 4. Video Pipeline Debug Telemetry
            .child({
                let diag = self.ui.effective_diagnostics_counters();
                let vt = &self.ui.video_telemetry;
                let video_src = if vt.active {
                    format!(
                        "{}×{} · {}",
                        vt.width,
                        vt.height,
                        crate::video_bridge::format_video_bitrate(vt.bitrate_bps)
                    )
                } else {
                    format!("{} · UDP {}", lang.text(Message::Standby), self.ui.video_listen_port)
                };
                let backend_label = if vt.decoder_backend.is_empty() {
                    lang.text(Message::Uninitialized).to_string()
                } else if vt.transport_mode.is_empty() {
                    vt.decoder_backend.clone()
                } else {
                    format!("{} · {}", vt.transport_mode, vt.decoder_backend)
                };
                diag_section(lang.text(Message::VideoDiagnostics), theme)
                    .child(diag_row(
                        lang.text(Message::DecoderSource),
                        format!("{backend_label} · {video_src}"),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::ChunksDecode),
                        format!(
                            "{}{} · {} → {} FPS",
                            vt.chunks_per_sec, lang.text(Message::ChunksPerSecond), vt.assembled_fps, vt.fps
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        lang.text(Message::VideoDropCounters),
                        format!(
                            "{} / {} / {} · {} ms",
                            diag.video_frames_dropped,
                            diag.video_queue_dropped,
                            diag.video_decode_errors,
                            vt.avg_decode_ms
                        ),
                        theme,
                    ))
            })
            .when_some(self.ui.diagnostics_export_notice.clone(), |col, notice| {
                col.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(radius::MD))
                        .bg(theme.emerald_tint_bg)
                        .text_size(px(typography::MICRO))
                        .text_color(theme.emerald_400)
                        .child(notice),
                )
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new(
                                    "latency-ping-diag-btn",
                                    if matches!(
                                        self.ui.latency_ping_status,
                                        crate::view_model::LatencyPingStatus::Running
                                    ) {
                                        lang.text(Message::Calibrating)
                                    } else {
                                        lang.text(Message::CalibrateLatency)
                                    },
                                )
                                .variant(
                                    if matches!(
                                        self.ui.latency_ping_status,
                                        crate::view_model::LatencyPingStatus::Running
                                    ) {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                )
                                .size(ButtonSize::Xs)
                                .disabled(matches!(
                                    self.ui.latency_ping_status,
                                    crate::view_model::LatencyPingStatus::Running
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.audio.start_latency_ping(&mut this.ui);
                                    cx.notify();
                                }))
                                .render(theme),
                            )
                            .child(
                                Button::new(
                                    "toggle-test-tone-btn",
                                    if self.ui.test_tone_active {
                                        lang.text(Message::StopTestTone)
                                    } else {
                                        lang.text(Message::TestTone)
                                    },
                                )
                                .variant(if self.ui.test_tone_active {
                                    ButtonVariant::Danger
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .size(ButtonSize::Xs)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.audio.toggle_test_tone(&mut this.ui);
                                    cx.notify();
                                }))
                                .render(theme),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("reset-diagnostics-btn", lang.text(Message::Reset))
                                    .icon(Icon::Refresh)
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.reset_diagnostics_counters();
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new("export-diagnostics-btn", lang.text(Message::ExportDiagnostics))
                                    .variant(ButtonVariant::Tinted)
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let diag = this.ui.effective_diagnostics_counters();
                                        let payload = serde_json::json!({
                                            "app": "AirRelay Desktop",
                                            "version": env!("CARGO_PKG_VERSION"),
                                            "local_address": this.ui.local_address_text(),
                                            "paired_device_count": this.ui.paired_device_ids.len(),
                                            "mixer_track_count": this.ui.mixer_tracks.len(),
                                            "active_virtual_mic_tracks": this.ui.active_virtual_mic_track_count(),
                                            "audio_status": format!("{:?}", this.ui.audio_connection_status),
                                            "latency_ms": this.ui.live_latency_ms,
                                            "bitrate_bps": this.ui.live_bitrate_bps,
                                            "packet_loss_ratio": this.ui.live_packet_loss_ratio,
                                            "buffer_depth_ms": this.ui.live_buffer_depth_ms,
                                            "packets_sent": diag.packets_sent,
                                            "packets_received": diag.packets_received,
                                            "packets_dropped": diag.packets_dropped,
                                            "master_limiter_enabled": this.ui.master_bus.limiter_enabled,
                                            "master_sample_rate_khz": this.ui.master_bus.sample_rate_khz,
                                            "master_output_buffer_ms": this.ui.master_bus.output_buffer_ms,
                                            "pipeline_debug": {
                                                "capture_frames": diag.capture_frames,
                                                "capture_discontinuities": diag.capture_discontinuities,
                                                "capture_dropped": diag.capture_dropped,
                                                "mixer_frames_out": diag.mixer_frames_out,
                                                "remote_mix_fill_ms": this.ui.pipeline_debug.remote_mix_fill_ms,
                                                "remote_mix_underruns": diag.remote_mix_underruns,
                                                "remote_mix_trims": diag.remote_mix_trims,
                                                "playback_ring_fill_ms": this.ui.pipeline_debug.playback_ring_fill_ms,
                                                "playback_underrun_samples": diag.playback_underrun_samples,
                                                "playback_rebuffer_count": diag.playback_rebuffer_count,
                                                "playback_overflow_count": diag.playback_overflow_count,
                                            },
                                        });
                                        match settings::export_diagnostics_json(&payload) {
                                            Ok(path) => {
                                                let name = path
                                                    .file_name()
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("diagnostics.json");
                                                this.ui.diagnostics_export_notice =
                                                    Some(format!("{}{name}", this.ui.language.text(Message::ExportedPrefix)));
                                            }
                                            Err(err) => {
                                                this.ui.diagnostics_export_notice =
                                                    Some(format!("{}{err}", this.ui.language.text(Message::ExportFailedPrefix)));
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            ),
                    ),
            )
    }
}

fn diag_section(title: &'static str, theme: Theme) -> gpui::Div {
    div()
        .w_full()
        .px_3()
        .py_2p5()
        .rounded(px(radius::concentric(radius::XL, 6.0)))
        .bg(theme.surface_base)
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .text_size(px(typography::MICRO))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.cyan_400)
                .child(title),
        )
}

fn diag_row(label: &'static str, value: String, theme: Theme) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .font_family(typography::FONT_MONO)
        .text_size(px(typography::MICRO))
        .child(
            div()
                .flex_shrink_0()
                .text_color(theme.text_muted)
                .child(label),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_right()
                .text_color(theme.text_primary)
                .truncate()
                .child(value),
        )
}

fn telemetry_item(
    icon: Icon,
    icon_color: Rgba,
    label: &'static str,
    value: String,
    value_color: Rgba,
) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(icons::render(icon, 13.0, icon_color))
        .child(label)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(value),
        )
}
