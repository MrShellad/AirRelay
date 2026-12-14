//! Bottom real-time network & mixer telemetry bar (zero borders/dividers).

use gpui::{Context, FontWeight, IntoElement, Rgba, Role, div, prelude::*};
use relay_core::audio::AudioConnectionStatus;
use relay_protocol::media::AudioCodec;

use crate::{
    DesktopView,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        tooltip::{Tooltip, TooltipTone},
    },
    icons::{self, Icon},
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
                        "混音总线:",
                        format!("{active_mix}/{total_mix} 轨活跃"),
                        theme.emerald_400,
                    ))
                    .child(telemetry_item(
                        Icon::WifiHigh,
                        theme.cyan_400,
                        "端到端延迟:",
                        self.ui.live_latency_text(),
                        theme.text_primary,
                    ))
                    .child(telemetry_item(
                        Icon::Refresh,
                        theme.blue_400,
                        "实时码率:",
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
                            .child("丢包率:")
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
                            .child("传输协议:")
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
                            .child("音频链路:")
                            .child({
                                let (label, color) = match self.ui.audio_connection_status {
                                    AudioConnectionStatus::Idle => {
                                        ("Opus 48kHz / 5ms".to_string(), theme.text_secondary)
                                    }
                                    AudioConnectionStatus::Connecting => {
                                        ("正在连接…".to_string(), theme.cyan_400)
                                    }
                                    AudioConnectionStatus::Connected {
                                        codec: AudioCodec::Opus,
                                    } => ("Opus 48kHz / 5ms".to_string(), theme.emerald_400),
                                    AudioConnectionStatus::Connected {
                                        codec: AudioCodec::PcmI16,
                                    } => ("PCM 48kHz / 5ms".to_string(), theme.cyan_400),
                                    AudioConnectionStatus::Connected {
                                        codec: AudioCodec::PcmI24,
                                    } => ("Hi-Res 24-bit / 2.5ms".to_string(), theme.amber_400),
                                    AudioConnectionStatus::Reconnecting { attempt } => {
                                        (format!("自动重连中 (#{attempt})…"), theme.amber_400)
                                    }
                                    AudioConnectionStatus::RejectedUnpaired => {
                                        ("未配对已拦截".to_string(), theme.rose_400)
                                    }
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
                        Button::new("status-diagnostics-btn", "诊断")
                            .variant(if self.ui.show_diagnostics_popover {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Ghost
                            })
                            .size(ButtonSize::Xs)
                            .tooltip(Tooltip::state(
                                "实时诊断",
                                if self.ui.show_diagnostics_popover {
                                    "已展开"
                                } else {
                                    "已收起"
                                },
                                if self.ui.show_diagnostics_popover {
                                    TooltipTone::Info
                                } else {
                                    TooltipTone::Neutral
                                },
                            ))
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
            "仅远端推流".into()
        } else {
            selected_outputs.join(" / ")
        };
        let status_label = match self.ui.audio_connection_status {
            AudioConnectionStatus::Idle => "空闲就绪".to_string(),
            AudioConnectionStatus::Connecting => "正在连接".to_string(),
            AudioConnectionStatus::Connected {
                codec: AudioCodec::Opus,
            } => "已连接 · Opus 48kHz / 5ms".to_string(),
            AudioConnectionStatus::Connected {
                codec: AudioCodec::PcmI16,
            } => "已连接 · PCM 48kHz / 5ms".to_string(),
            AudioConnectionStatus::Connected {
                codec: AudioCodec::PcmI24,
            } => "已连接 · Hi-Res PCM 24-bit / 2.5ms".to_string(),
            AudioConnectionStatus::Reconnecting { attempt } => {
                format!("自动重连中（第 {attempt} 次）")
            }
            AudioConnectionStatus::RejectedUnpaired => "未配对已拦截".to_string(),
        };

        div()
            .id("diagnostics-popover")
            .role(Role::Dialog)
            .aria_label("网络与音频实时诊断")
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
                                    .child("实时网络与音频诊断"),
                            ),
                    )
                    .child(
                        Button::icon_only("close-diagnostics-btn", Icon::Close, "关闭诊断面板")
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
                diag_section("网络与传输", theme)
                    .child(diag_row("链路状态", status_label, theme))
                    .child(diag_row(
                        "本机地址 / 已配对",
                        format!(
                            "{} · {} 台",
                            self.ui
                                .local_address_text()
                                .unwrap_or_else(|| "未获取".into()),
                            self.ui.paired_device_ids.len()
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        "网络单程延迟",
                        self.ui.live_latency_text(),
                        theme,
                    ))
                    .child(diag_row(
                        "实时码率",
                        self.ui.live_bitrate_text(),
                        theme,
                    ))
                    .child(diag_row(
                        "丢包率 / 抖动缓冲",
                        format!("{} / {buffer_text}", self.ui.live_packet_loss_text()),
                        theme,
                    ))
                    .child(diag_row(
                        "发 / 收 / 丢包计数",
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
                diag_section("音频引擎与缓冲", theme)
                    .child(diag_row("主总线输出设备", output_name, theme))
                    .child(diag_row(
                        "采集 帧/断流/丢帧",
                        format!(
                            "{} / {} / {}",
                            diag.capture_frames,
                            diag.capture_discontinuities,
                            diag.capture_dropped
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        "混音输出帧",
                        diag.mixer_frames_out.to_string(),
                        theme,
                    ))
                    .child(diag_row(
                        "远端混音 水位/欠载/裁剪",
                        format!(
                            "{} ms / {} / {}",
                            self.ui.pipeline_debug.remote_mix_fill_ms,
                            diag.remote_mix_underruns,
                            diag.remote_mix_trims
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        "播放 水位/重载/溢出",
                        format!(
                            "{} ms / {} / {}",
                            self.ui.pipeline_debug.playback_ring_fill_ms,
                            diag.playback_rebuffer_count,
                            diag.playback_overflow_count
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        "播放欠载采样",
                        diag.playback_underrun_samples.to_string(),
                        theme,
                    ))
            })
            // 3. Quality & Acoustic Calibration
            .child({
                let diag = self.ui.effective_diagnostics_counters();
                diag_section("质量与延迟校对", theme)
                    .child(diag_row(
                        "削波采样 (发/收)",
                        format!("{} / {}", diag.tx_clipped_samples, diag.rx_clipped_samples),
                        theme,
                    ))
                    .child(diag_row(
                        "解码异常 / PLC / 乱序",
                        format!(
                            "{} / {} / {}",
                            diag.decode_errors, diag.plc_frames, diag.out_of_order_drops
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        "声学实测总延迟",
                        match &self.ui.latency_ping_status {
                            crate::view_model::LatencyPingStatus::Idle => "未校对".into(),
                            crate::view_model::LatencyPingStatus::Running => {
                                "正在发射脉冲并监听...".into()
                            }
                            crate::view_model::LatencyPingStatus::Measured {
                                latency_ms,
                                confidence,
                            } => format!("{latency_ms:.1} ms (置信 {:.0}%)", confidence * 100.0),
                            crate::view_model::LatencyPingStatus::Failed(msg) => msg.clone(),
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
                    format!("待机 · UDP {}", self.ui.video_listen_port)
                };
                let backend_label = if vt.decoder_backend.is_empty() {
                    "未初始化".to_string()
                } else if vt.transport_mode.is_empty() {
                    vt.decoder_backend.clone()
                } else {
                    format!("{} · {}", vt.transport_mode, vt.decoder_backend)
                };
                diag_section("视频管线诊断", theme)
                    .child(diag_row(
                        "解码后端 / 视频源",
                        format!("{backend_label} · {video_src}"),
                        theme,
                    ))
                    .child(diag_row(
                        "收片 / 重组→解码",
                        format!(
                            "{} 片/s · {} → {} FPS",
                            vt.chunks_per_sec, vt.assembled_fps, vt.fps
                        ),
                        theme,
                    ))
                    .child(diag_row(
                        "丢帧 / 队列 / 错 / 耗时",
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
                                        "校对中..."
                                    } else {
                                        "延迟校对"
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
                                        "停止测试音"
                                    } else {
                                        "440Hz 测试音"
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
                                Button::new("reset-diagnostics-btn", "重置")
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
                                Button::new("export-diagnostics-btn", "导出诊断报告")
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
                                                    Some(format!("已导出：{name}"));
                                            }
                                            Err(err) => {
                                                this.ui.diagnostics_export_notice =
                                                    Some(format!("导出失败：{err}"));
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
