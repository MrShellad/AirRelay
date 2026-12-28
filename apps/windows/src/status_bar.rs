//! Bottom real-time network & mixer telemetry bar (zero borders/dividers).

use gpui::{Context, FontWeight, IntoElement, Rgba, Role, div, prelude::*};
use relay_core::audio::AudioConnectionStatus;
use relay_protocol::media::AudioCodec;

use crate::{
    DesktopView,
    components::button::{Button, ButtonSize, ButtonVariant},
    components::direction::Directional,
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
        let outbound_live_count = if self.ui.master_bus.remote_enabled {
            self.ui
                .audio_streaming_target_ids
                .iter()
                .filter(|id| self.ui.is_remote_output_enabled(id))
                .count()
        } else {
            0
        };
        let inbound_live_count = self.ui.incoming_audio_peers.len();
        let lang = self.ui.language;

        div()
            .id("bottom-status-bar")
            .h(px(layout::STATUS_HEIGHT))
            .px_4()
            .bg(theme.chrome)
            .flex()
            .reading_order(lang)
            .items_center()
            .justify_between()
            .font_family(typography::FONT_MONO)
            .text_size(px(typography::XXS))
            .text_color(theme.text_muted)
            .child(
                div()
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .gap_4()
                    .child(telemetry_item(
                        Icon::SlidersHorizontal,
                        theme.emerald_400,
                        lang.text(Message::MixBus),
                        format!("{active_mix}/{total_mix}"),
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
                        Icon::Broadcast,
                        theme.blue_400,
                        lang.text(Message::LiveBitrateColon),
                        self.ui.live_bitrate_text(),
                        theme.text_primary,
                    )),
            )
            .child(
                div()
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_1()
                            .whitespace_nowrap()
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
                            .px_2()
                            .py(px(2.0))
                            .rounded(px(radius::FULL))
                            .bg(if inbound_live_count > 0 {
                                theme.emerald_tint_bg
                            } else {
                                theme.surface_base
                            })
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_1()
                            .whitespace_nowrap()
                            .text_color(if inbound_live_count > 0 {
                                theme.emerald_400
                            } else {
                                theme.text_muted
                            })
                            .child(icons::render(
                                if inbound_live_count > 0 {
                                    Icon::MicrophoneFill
                                } else {
                                    Icon::Microphone
                                },
                                11.0,
                                if inbound_live_count > 0 {
                                    theme.emerald_400
                                } else {
                                    theme.text_dim
                                },
                            ))
                            .child(format!(
                                "{} {inbound_live_count}",
                                lang.text(Message::ReceivedShort)
                            )),
                    )
                    .child(
                        div()
                            .px_2()
                            .py(px(2.0))
                            .rounded(px(radius::FULL))
                            .bg(if outbound_live_count > 0 {
                                theme.blue_tint_bg
                            } else {
                                theme.surface_base
                            })
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_1()
                            .whitespace_nowrap()
                            .text_color(if outbound_live_count > 0 {
                                theme.blue_300
                            } else {
                                theme.text_muted
                            })
                            .child(icons::render(
                                if outbound_live_count > 0 {
                                    Icon::SpeakerHighFill
                                } else {
                                    Icon::SpeakerHigh
                                },
                                11.0,
                                if outbound_live_count > 0 {
                                    theme.blue_400
                                } else {
                                    theme.text_dim
                                },
                            ))
                            .child(format!(
                                "{} {outbound_live_count}",
                                lang.text(Message::SentShort)
                            )),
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

        let diag = self.ui.effective_diagnostics_counters();
        let network_section = diag_section(lang.text(Message::NetworkTransport), theme)
            .child(diag_row(
                lang.text(Message::LinkStatus),
                status_label,
                theme,
            ))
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
            .children({
                let mut per_peer_rows: Vec<gpui::Div> = Vec::new();
                if self.ui.peer_stream_telemetry.len() > 1 {
                    let mut peers: Vec<_> = self.ui.peer_stream_telemetry.iter().collect();
                    peers.sort_by_key(|(a, _)| *a);
                    for (peer_id, pt) in peers {
                        let name = self
                            .devices
                            .iter()
                            .find(|d| d.id == *peer_id)
                            .map(|d| d.name.clone())
                            .unwrap_or_else(|| peer_id.clone());
                        let lat = pt
                            .latency_ms
                            .map(|ms| format!("{ms}ms"))
                            .unwrap_or_else(|| "—".into());
                        per_peer_rows.push(diag_row(
                            format!("  └ {name}"),
                            format!(
                                "{} · 丢包 {} · {}",
                                lat,
                                pt.packet_loss_text(),
                                pt.bitrate_text()
                            ),
                            theme,
                        ));
                    }
                }
                per_peer_rows
            });

        let audio_section = diag_section(lang.text(Message::AudioEngineBuffers), theme)
            .child(diag_row(
                lang.text(Message::MasterOutputDevice),
                output_name,
                theme,
            ))
            .child(diag_row(
                lang.text(Message::CaptureCounters),
                format!(
                    "{} / {} / {}",
                    diag.capture_frames, diag.capture_discontinuities, diag.capture_dropped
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
            ));

        let quality_section = diag_section(lang.text(Message::QualityLatency), theme)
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
                    crate::view_model::LatencyPingStatus::Idle => {
                        lang.text(Message::Uncalibrated).into()
                    }
                    crate::view_model::LatencyPingStatus::Running => {
                        lang.text(Message::CalibrationRunning).into()
                    }
                    crate::view_model::LatencyPingStatus::Measured {
                        latency_ms,
                        confidence,
                    } => format!(
                        "{latency_ms:.1} ms{}{:.0}%)",
                        lang.text(Message::ConfidencePrefix),
                        confidence * 100.0
                    ),
                    crate::view_model::LatencyPingStatus::Failed(msg) => lang.notice(msg),
                },
                theme,
            ));

        let video_section = {
            let vt = &self.ui.video_telemetry;
            let video_src = if vt.active {
                format!(
                    "{}×{} · {}",
                    vt.width,
                    vt.height,
                    crate::video_bridge::format_video_bitrate(vt.bitrate_bps)
                )
            } else {
                format!(
                    "{} · UDP {}",
                    lang.text(Message::Standby),
                    self.ui.video_listen_port
                )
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
                        vt.chunks_per_sec,
                        lang.text(Message::ChunksPerSecond),
                        vt.assembled_fps,
                        vt.fps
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
        };

        div()
            .id("diagnostics-popover")
            .role(Role::Dialog)
            .aria_label(lang.text(Message::DiagnosticsDialog))
            .occlude()
            .absolute()
            .when(lang.is_rtl(), |panel| panel.left(px(12.0)))
            .when(!lang.is_rtl(), |panel| panel.right(px(12.0)))
            .bottom(px(layout::STATUS_HEIGHT + 8.0))
            .w(px(620.0))
            .p_3()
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
                            .child(icons::render(Icon::Broadcast, 14.0, theme.cyan_400))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::DiagnosticsTitle)),
                            ),
                    )
                    .child(
                        Button::icon_only(
                            "close-diagnostics-btn",
                            Icon::Close,
                            lang.text(Message::CloseDiagnostics),
                        )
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
            // Balanced 2-column grid keeps total popover height compact and prevents top clipping.
            .child(
                div()
                    .id("diagnostics-popover-body")
                    .w_full()
                    .max_h(px(440.0))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(network_section)
                                    .child(quality_section),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(audio_section)
                                    .child(video_section),
                            ),
                    ),
            )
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
        .py_2()
        .rounded(px(radius::concentric(radius::XL, 6.0)))
        .bg(theme.surface_base)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(typography::MICRO))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.cyan_400)
                .child(title),
        )
}

fn diag_row(label: impl Into<gpui::SharedString>, value: String, theme: Theme) -> gpui::Div {
    let label = label.into();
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
