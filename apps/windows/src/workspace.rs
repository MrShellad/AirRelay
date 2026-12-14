//! Central workspace using unified Button and ResizableHandle components:
//! 1. Upper Video Preview Stage with collapsible in-viewport Camera Drawer
//! 2. Vertical ResizableHandle for adjusting mixer height
//! 3. Lower OBS-style Multi-Track Audio Mixer + pinned Master Bus

use gpui::{
    Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ObjectFit, Rgba,
    Role, ScrollEvent, div, img, prelude::*, relative,
};

use crate::{
    ActiveFaderDrag, DesktopView, FaderTarget,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        button_group::{ButtonGroup, ButtonGroupItem},
        popover::{Popover, PopoverPlacement},
        tooltip::{TOOLTIP_SHOW_DELAY, Tooltip, TooltipTone},
    },
    icons::{self, Icon},
    theme::{Theme, radius, sp as px, typography},
    view_model::{
        AudioSourceKind, InspectorPanelTab, InspectorTarget, MixerTab, MixerTrack,
        OutputRoutesFilter, VideoPipPosition,
    },
};

impl DesktopView {
    pub(crate) fn render_workspace(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("central-workspace")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme.surface_base)
            .flex()
            .gap_0()
            // Left: Full-height OBS-style Multi-Track Audio Mixer
            .child(self.render_mixer_tracks_panel(theme, cx))
            // Right: Parallel full-height Output Routes + Master Bus Console (unified background)
            .child(
                div()
                    .id("stage-output-console-group")
                    .flex_shrink_0()
                    .h_full()
                    .min_h_0()
                    .bg(theme.surface_base)
                    .flex()
                    .gap_0()
                    .child(self.render_output_routes_panel(theme, cx))
                    .child(self.render_master_bus_panel(theme, cx)),
            )
            // Temporary floating video inspection overlay (completely unmounted when hidden)
            .when(self.ui.show_video_stage, |ws| {
                ws.child(self.render_floating_video_overlay(theme, cx))
            })
    }

    /// Temporary Picture-in-Picture (PiP) floating video preview supporting 9 placements
    /// (center, 4 corners, left/right vertical docks, top/bottom horizontal docks) without
    /// blocking interaction on the surrounding mixer console.
    fn render_floating_video_overlay(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let pip_pos = self.ui.video_pip_position;
        let pip_grid_popover = div()
            .id("pip-position-grid-popover")
            .occlude()
            .absolute()
            .top(px(34.0))
            .right_0()
            .p_2()
            .rounded(px(radius::XL))
            .bg(theme.popover_bg)
            .shadow(theme.shadow_floating())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(px(2.0))
                    .text_size(px(typography::MICRO))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_muted)
                    .whitespace_nowrap()
                    .child(format!("画中画 · {}", pip_pos.label())),
            )
            .children(VideoPipPosition::GRID_3X3.into_iter().map(|row| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(row.into_iter().map(|pos| {
                        let active = pos == pip_pos;
                        div()
                            .id(format!("pip-pos-{}", pos.as_str()))
                            .role(Role::Button)
                            .aria_label(pos.label())
                            .w(px(30.0))
                            .h(px(22.0))
                            .rounded(px(radius::MD))
                            .bg(if active {
                                theme.blue_600
                            } else {
                                theme.surface_control
                            })
                            .hover(move |s| {
                                if active {
                                    s.bg(theme.blue_500)
                                } else {
                                    s.bg(theme.surface_hover)
                                }
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .tooltip(Tooltip::text(pos.label()).build(theme))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ui.video_pip_position = pos;
                                this.ui.show_pip_position_picker = false;
                                cx.notify();
                            }))
                            .child(pip_position_mini_glyph(pos, active, theme))
                    }))
            }));
        let video_telemetry = &self.ui.video_telemetry;
        let live_video_frame = if self.ui.vcam_enabled {
            self.video.current_image()
        } else {
            None
        };
        let video_active = video_telemetry.active && live_video_frame.is_some();

        let status_label = if !self.ui.vcam_enabled {
            "已暂停".to_string()
        } else if video_active {
            format!(
                "{}×{} · {} FPS",
                video_telemetry.width, video_telemetry.height, video_telemetry.fps
            )
        } else {
            "等待画面".to_string()
        };
        let live_dot_color = if !self.ui.vcam_enabled {
            theme.text_dim
        } else if video_active {
            theme.emerald_500
        } else {
            theme.amber_400
        };

        let active_camera_meta = if video_active {
            video_telemetry
                .peer_device_id
                .as_deref()
                .and_then(|id| self.ui.peer_metadata.get(id))
                .and_then(|meta| meta.camera.clone())
        } else {
            None
        };
        let camera_lens_badge = active_camera_meta.as_ref().map(|cam| {
            let zoom = f32::from(cam.zoom_tenths.max(10)) / 10.0;
            if cam.lens_label.is_empty() {
                format!("{zoom:.1}x")
            } else {
                format!("{} · {zoom:.1}x", cam.lens_label)
            }
        });
        let camera_locked_badge = active_camera_meta
            .as_ref()
            .filter(|cam| cam.ae_af_locked)
            .map(|_| "AE/AF 锁定".to_string());

        // In-viewport collapsible camera control drawer
        let camera_drawer = div()
            .id("camera-control-drawer")
            .mx_3()
            .mb_3()
            .p_3()
            .rounded(px(radius::XL))
            .bg(theme.overlay_bg)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_wrap()
                            .child(
                                Button::new("btn-rotate", "旋转 90°")
                                    .variant(if self.ui.rotation_deg != 0 {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.rotation_deg = (this.ui.rotation_deg + 90) % 360;
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new("btn-flip-h", "水平镜像")
                                    .variant(if self.ui.flip_h {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.flip_h = !this.ui.flip_h;
                                        this.push_remote_video_config();
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new("btn-flip-v", "垂直翻转")
                                    .variant(if self.ui.flip_v {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.flip_v = !this.ui.flip_v;
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new("btn-grid", "参考线")
                                    .variant(if self.ui.show_grid {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.show_grid = !this.ui.show_grid;
                                        cx.notify();
                                    }))
                                    .render(theme),
                            ),
                    )
                    .child(
                        Button::new("btn-reset-video", "重置画面")
                            .icon(Icon::Refresh)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.reset_video_adjustments();
                                this.push_remote_video_config();
                                cx.notify();
                            }))
                            .render(theme),
                    ),
            )
            .child(
                div()
                    .p_3()
                    .rounded(px(radius::LG))
                    .bg(theme.chrome)
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(slider_control(
                        "slider-brightness",
                        "画面亮度",
                        format!("{}%", self.ui.brightness),
                        f32::from(self.ui.brightness - 50) / 100.0,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.ui.brightness = if this.ui.brightness >= 150 {
                                60
                            } else {
                                this.ui.brightness + 10
                            };
                            cx.notify();
                        }),
                    ))
                    .child(slider_control(
                        "slider-contrast",
                        "对比度",
                        format!("{}%", self.ui.contrast),
                        f32::from(self.ui.contrast - 60) / 80.0,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.ui.contrast = if this.ui.contrast >= 140 {
                                60
                            } else {
                                this.ui.contrast + 10
                            };
                            cx.notify();
                        }),
                    ))
                    .child(slider_control(
                        "slider-zoom",
                        "数码裁切缩放",
                        self.ui.zoom_text(),
                        f32::from(self.ui.zoom_tenths - 10) / 15.0,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.ui.zoom_tenths = if this.ui.zoom_tenths >= 25 {
                                10
                            } else {
                                this.ui.zoom_tenths + 3
                            };
                            this.push_remote_video_config();
                            cx.notify();
                        }),
                    )),
            );

        // 1. Upper Video Preview Stage + Right Output Routes Side Panel
        let video_selected = self.ui.inspector_target == InspectorTarget::VideoStage;
        let preview_stage = div()
            .id("video-preview-stage")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme.preview_bg)
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_between()
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.inspector_target = InspectorTarget::VideoStage;
                cx.notify();
            }))
            .when_some(live_video_frame, |view, frame| {
                view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(frame).size_full().object_fit(ObjectFit::Contain)),
                )
            })
            .when(self.ui.show_grid && self.ui.vcam_enabled, |view| {
                view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(0.333))
                                .w(px(1.0))
                                .bg(theme.grid_line),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(0.666))
                                .w(px(1.0))
                                .bg(theme.grid_line),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(relative(0.333))
                                .h(px(1.0))
                                .bg(theme.grid_line),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(relative(0.666))
                                .h(px(1.0))
                                .bg(theme.grid_line),
                        ),
                )
            })
            .when(self.ui.vcam_enabled && !video_active, |view| {
                view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            div()
                                .size(px(40.0))
                                .rounded(px(radius::XL))
                                .bg(theme.surface_raised)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::render(Icon::MonitorPlay, 20.0, theme.cyan_400)),
                        )
                        .child(
                            div()
                                .text_size(px(typography::XS))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_muted)
                                .child("等待移动端视频推流"),
                        ),
                )
            })
            .when(!self.ui.vcam_enabled, |view| {
                view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(theme.chrome)
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            div()
                                .size(px(40.0))
                                .rounded(px(radius::FULL))
                                .bg(theme.surface_raised)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::render(Icon::DeviceMobile, 18.0, theme.text_dim)),
                        )
                        .child(
                            div()
                                .text_size(px(typography::XS))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_secondary)
                                .child("视频流输出已暂停"),
                        ),
                )
            })
            .child(
                div()
                    .p_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(radius::FULL))
                            .bg(if video_selected {
                                theme.surface_selected
                            } else {
                                theme.overlay_bg
                            })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .font_family(typography::FONT_MONO)
                            .text_size(px(typography::MICRO))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_white)
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .size(px(7.0))
                                    .rounded(px(radius::FULL))
                                    .bg(live_dot_color)
                                    .when(video_active, |dot| {
                                        dot.shadow(theme.glow(live_dot_color, 8.0, 0.55))
                                    }),
                            )
                            .child(status_label)
                            .when_some(camera_lens_badge, |row, badge| {
                                row.child(
                                    div()
                                        .ml_1()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(theme.surface_control)
                                        .font_family(typography::FONT_MONO)
                                        .text_size(px(typography::MICRO))
                                        .text_color(theme.text_secondary)
                                        .child(badge),
                                )
                            })
                            .when_some(camera_locked_badge, |row, badge| {
                                row.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(theme.surface_control)
                                        .font_family(typography::FONT_MONO)
                                        .text_size(px(typography::MICRO))
                                        .text_color(theme.amber_400)
                                        .child(badge),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .relative()
                                    .child(
                                        Button::icon_only(
                                            "pip-position-picker-btn",
                                            Icon::SquaresFour,
                                            "切换画中画停靠位置（居中 / 四角 / 两侧）",
                                        )
                                        .variant(if self.ui.show_pip_position_picker {
                                            ButtonVariant::Selected
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .size(ButtonSize::Xs)
                                        .tooltip(Tooltip::state(
                                            "画中画停靠位置",
                                            pip_pos.label(),
                                            TooltipTone::Info,
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.show_pip_position_picker =
                                                !this.ui.show_pip_position_picker;
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    )
                                    .when(self.ui.show_pip_position_picker, |anchor| {
                                        anchor.child(pip_grid_popover)
                                    }),
                            )
                            .child(
                                Button::icon_only(
                                    "close-floating-video-preview",
                                    Icon::Close,
                                    "关闭临时画面预览（虚拟摄像头保持后台转发）",
                                )
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Xs)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ui.show_video_stage = false;
                                    this.ui.show_pip_position_picker = false;
                                    cx.notify();
                                }))
                                .render(theme),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when(self.ui.vcam_enabled, |col| {
                        let label = if self.ui.show_camera_drawer {
                            "收起调节"
                        } else {
                            "画面调节"
                        };
                        col.child(
                            div()
                                .px_2()
                                .py_1p5()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .id("camera-drawer-toggle")
                                        .focusable()
                                        .tab_stop(true)
                                        .role(Role::Button)
                                        .aria_label(label)
                                        .px_2p5()
                                        .py(px(3.0))
                                        .rounded(px(radius::FULL))
                                        .bg(if self.ui.show_camera_drawer {
                                            theme.surface_selected
                                        } else {
                                            theme.overlay_bg
                                        })
                                        .hover(move |style| {
                                            style
                                                .bg(theme.surface_hover)
                                                .text_color(theme.text_white)
                                        })
                                        .focus_visible(move |style| {
                                            style
                                                .bg(theme.focus_surface)
                                                .text_color(theme.text_white)
                                        })
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .font_family(typography::FONT_SANS)
                                        .text_size(px(typography::MICRO))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if self.ui.show_camera_drawer {
                                            theme.blue_300
                                        } else {
                                            theme.text_primary
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.show_camera_drawer =
                                                !this.ui.show_camera_drawer;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .w(px(16.0))
                                                .h(px(2.5))
                                                .rounded(px(radius::FULL))
                                                .bg(if self.ui.show_camera_drawer {
                                                    theme.cyan_400
                                                } else {
                                                    theme.text_muted
                                                }),
                                        )
                                        .child(label),
                                ),
                        )
                    })
                    .when(self.ui.vcam_enabled && self.ui.show_camera_drawer, |col| {
                        col.child(camera_drawer)
                    }),
            );

        let pip_card = div()
            .id("floating-video-preview-card")
            .occlude()
            .rounded(px(radius::XXL))
            .bg(theme.preview_bg)
            .shadow(theme.shadow_floating())
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(preview_stage);

        match pip_pos {
            VideoPipPosition::Center => div()
                .id("floating-video-pip-host")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(pip_card.w(px(640.0)).h(px(360.0))),
            VideoPipPosition::TopLeft => pip_card
                .absolute()
                .top(px(14.0))
                .left(px(14.0))
                .w(px(384.0))
                .h(px(216.0)),
            VideoPipPosition::TopRight => pip_card
                .absolute()
                .top(px(14.0))
                .right(px(14.0))
                .w(px(384.0))
                .h(px(216.0)),
            VideoPipPosition::BottomLeft => pip_card
                .absolute()
                .bottom(px(14.0))
                .left(px(14.0))
                .w(px(384.0))
                .h(px(216.0)),
            VideoPipPosition::BottomRight => pip_card
                .absolute()
                .bottom(px(14.0))
                .right(px(14.0))
                .w(px(384.0))
                .h(px(216.0)),
            VideoPipPosition::DockLeft => div()
                .id("floating-video-pip-host")
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(14.0))
                .flex()
                .items_center()
                .child(pip_card.w(px(270.0)).h(px(480.0))),
            VideoPipPosition::DockRight => div()
                .id("floating-video-pip-host")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(14.0))
                .flex()
                .items_center()
                .child(pip_card.w(px(270.0)).h(px(480.0))),
            VideoPipPosition::DockTop => div()
                .id("floating-video-pip-host")
                .absolute()
                .left_0()
                .right_0()
                .top(px(14.0))
                .flex()
                .justify_center()
                .child(pip_card.w(px(480.0)).h(px(270.0))),
            VideoPipPosition::DockBottom => div()
                .id("floating-video-pip-host")
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(14.0))
                .flex()
                .justify_center()
                .child(pip_card.w(px(480.0)).h(px(270.0))),
        }
    }

    /// Dedicated Output Routes side panel beside the video preview stage.
    /// Lists all available output paths (Virtual Mics, Headphones/Speakers, Paired Devices)
    /// with distinct per-type Phosphor icons and one-click pause/resume.
    fn render_output_routes_panel(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let virtual_devices: Vec<_> = self
            .ui
            .output_devices
            .iter()
            .filter(|d| d.is_virtual)
            .cloned()
            .collect();
        let physical_devices: Vec<_> = self
            .ui
            .output_devices
            .iter()
            .filter(|d| !d.is_virtual)
            .cloned()
            .collect();
        let paired_devices = self.devices.clone();

        let active_vmic_count = virtual_devices
            .iter()
            .filter(|d| self.ui.master_output_device_ids.contains(&d.id))
            .count();
        let active_local_spk_count = physical_devices
            .iter()
            .filter(|d| self.ui.master_output_device_ids.contains(&d.id))
            .count();
        let total_routes = virtual_devices.len() + physical_devices.len() + paired_devices.len();
        let active_local_count = self.ui.master_output_device_ids.len();
        let active_remote_count = self.ui.audio_streaming_target_ids.len();
        let active_total = active_local_count + active_remote_count;
        let has_saved_resume = !self.last_virtual_mic_ids.is_empty()
            || !self.last_local_speaker_ids.is_empty()
            || !self.last_remote_stream_ids.is_empty();
        let active_filter = self.ui.output_routes_filter;

        let mut items: Vec<gpui::Stateful<gpui::Div>> = Vec::with_capacity(total_routes);

        // 1. Virtual Microphones
        if matches!(
            active_filter,
            OutputRoutesFilter::Selected | OutputRoutesFilter::VirtualMic
        ) {
            for (idx, dev) in virtual_devices.into_iter().enumerate() {
                let active = self.ui.master_output_device_ids.contains(&dev.id);
                if active_filter == OutputRoutesFilter::Selected && !active {
                    continue;
                }
                let dev_id = dev.id.clone();
                items.push(output_route_item_card(
                    format!("stage-route-vmic-{idx}"),
                    dev.name,
                    "虚拟麦克风".to_string(),
                    if active {
                        Icon::MicrophoneFill
                    } else {
                        Icon::Microphone
                    },
                    active,
                    false,
                    theme.cyan_400,
                    theme.cyan_tint_bg,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        this.audio
                            .toggle_master_output_device(dev_id.clone(), &mut this.ui);
                        cx.notify();
                    }),
                ));
            }
        }

        // 2. Local Headphones & Speakers
        if matches!(
            active_filter,
            OutputRoutesFilter::Selected | OutputRoutesFilter::LocalAudio
        ) {
            for (idx, dev) in physical_devices.into_iter().enumerate() {
                let active = self.ui.master_output_device_ids.contains(&dev.id);
                if active_filter == OutputRoutesFilter::Selected && !active {
                    continue;
                }
                let dev_id = dev.id.clone();
                let is_hp = is_headphone_device(&dev.name);
                let kind_label = if is_hp {
                    "本机耳机"
                } else {
                    "本机扬声器"
                };
                let default_tag = if dev.is_default { " · 默认" } else { "" };
                let icon = match (is_hp, active) {
                    (true, true) => Icon::HeadphonesFill,
                    (true, false) => Icon::Headphones,
                    (false, true) => Icon::SpeakerHighFill,
                    (false, false) => Icon::SpeakerHigh,
                };
                items.push(output_route_item_card(
                    format!("stage-route-local-{idx}"),
                    dev.name,
                    format!("{kind_label}{default_tag}"),
                    icon,
                    active,
                    false,
                    theme.emerald_400,
                    theme.emerald_tint_bg,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        this.audio
                            .toggle_master_output_device(dev_id.clone(), &mut this.ui);
                        cx.notify();
                    }),
                ));
            }
        }

        // 3. Paired Remote Devices (distinct icon per device OS/kind)
        if matches!(
            active_filter,
            OutputRoutesFilter::Selected | OutputRoutesFilter::PairedDevices
        ) {
            for (idx, dev) in paired_devices.into_iter().enumerate() {
                let active = self.ui.is_streaming_to(&dev.id);
                if active_filter == OutputRoutesFilter::Selected && !active {
                    continue;
                }
                let offline = !dev.is_online && !active;
                let dev_id = dev.id.clone();
                let dev_addr = dev.address.clone();
                let sublabel = if offline {
                    format!("{} · 离线", dev.transport_badge)
                } else {
                    dev.transport_badge
                };
                let resolved_icon = icons::for_device_icon(self.ui.resolved_device_icon(
                    &dev_id,
                    dev.device_kind,
                    &dev.name,
                ));
                items.push(output_route_item_card(
                    format!("stage-route-peer-{idx}"),
                    dev.name,
                    sublabel,
                    resolved_icon,
                    active,
                    offline,
                    theme.blue_400,
                    theme.blue_tint_bg,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        if this.audio.is_sending_to(&dev_id) {
                            this.audio.stop_sending_to(&dev_id, &mut this.ui);
                        } else if let Ok(addr) = dev_addr.parse() {
                            this.audio.start_sending_to(&dev_id, addr, &mut this.ui);
                        }
                        cx.notify();
                    }),
                ));
            }
        }

        div()
            .id("stage-output-routes-panel")
            .w(px(276.0))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .bg(theme.surface_base)
            .overflow_hidden()
            .flex()
            .flex_col()
            // Panel header
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(icons::render(Icon::Broadcast, 14.0, theme.cyan_400))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("输出路径"),
                            )
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(radius::FULL))
                                    .bg(if active_total > 0 {
                                        theme.emerald_tint_bg
                                    } else {
                                        theme.surface_control
                                    })
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active_total > 0 {
                                        theme.emerald_400
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(format!("{active_total}/{total_routes}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(active_total > 0 || has_saved_resume, |row| {
                                let is_pause = active_total > 0;
                                row.child(
                                    Button::icon_only(
                                        "stage-routes-pause-all",
                                        if is_pause {
                                            Icon::PauseFill
                                        } else {
                                            Icon::PlayFill
                                        },
                                        if is_pause {
                                            "一键暂停全部输出"
                                        } else {
                                            "一键恢复上次输出"
                                        },
                                    )
                                    .variant(if is_pause {
                                        ButtonVariant::Danger
                                    } else {
                                        ButtonVariant::Tinted
                                    })
                                    .size(ButtonSize::Xs)
                                    .tooltip(Tooltip::state(
                                        if is_pause {
                                            "暂停全部输出路径"
                                        } else {
                                            "恢复上次输出路径"
                                        },
                                        if is_pause {
                                            format!("当前 {active_total} 路活跃")
                                        } else {
                                            "已全部暂停".into()
                                        },
                                        if is_pause {
                                            TooltipTone::Warning
                                        } else {
                                            TooltipTone::Info
                                        },
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_pause {
                                            this.last_virtual_mic_ids = this
                                                .ui
                                                .output_devices
                                                .iter()
                                                .filter(|d| {
                                                    d.is_virtual
                                                        && this
                                                            .ui
                                                            .master_output_device_ids
                                                            .contains(&d.id)
                                                })
                                                .map(|d| d.id.clone())
                                                .collect();
                                            this.last_local_speaker_ids = this
                                                .ui
                                                .output_devices
                                                .iter()
                                                .filter(|d| {
                                                    !d.is_virtual
                                                        && this
                                                            .ui
                                                            .master_output_device_ids
                                                            .contains(&d.id)
                                                })
                                                .map(|d| d.id.clone())
                                                .collect();
                                            this.last_remote_stream_ids =
                                                this.ui.audio_streaming_target_ids.clone();
                                            this.audio.clear_master_output_devices_by_virtual(
                                                true,
                                                &mut this.ui,
                                            );
                                            this.audio.clear_master_output_devices_by_virtual(
                                                false,
                                                &mut this.ui,
                                            );
                                            this.audio.stop_sending(&mut this.ui);
                                        } else {
                                            let local_ids: Vec<String> = this
                                                .last_virtual_mic_ids
                                                .iter()
                                                .chain(this.last_local_speaker_ids.iter())
                                                .filter(|id| {
                                                    this.ui
                                                        .output_devices
                                                        .iter()
                                                        .any(|d| &d.id == *id)
                                                })
                                                .cloned()
                                                .collect();
                                            for id in local_ids {
                                                if !this.ui.master_output_device_ids.contains(&id) {
                                                    this.audio.toggle_master_output_device(
                                                        id,
                                                        &mut this.ui,
                                                    );
                                                }
                                            }
                                            let remote_targets: Vec<(String, String)> = this
                                                .last_remote_stream_ids
                                                .iter()
                                                .filter_map(|id| {
                                                    this.devices
                                                        .iter()
                                                        .find(|d| &d.id == id && d.is_online)
                                                        .map(|d| (d.id.clone(), d.address.clone()))
                                                })
                                                .collect();
                                            for (dev_id, addr_str) in remote_targets {
                                                if let Ok(addr) = addr_str.parse() {
                                                    this.audio.start_sending_to(
                                                        &dev_id,
                                                        addr,
                                                        &mut this.ui,
                                                    );
                                                }
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                                )
                            })
                            .child(
                                Button::icon_only(
                                    "stage-routes-refresh",
                                    Icon::Refresh,
                                    "刷新可用输出设备",
                                )
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs)
                                .tooltip(Tooltip::text("刷新音频输出设备"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_output_devices_async(cx);
                                }))
                                .render(theme),
                            ),
                    ),
            )
            // Segmented control for output type filtering (All / Virtual Mic / Local Audio / Paired Devices)
            .child(
                div().w_full().flex_shrink_0().px_2p5().pb_2().child(
                    div()
                        .w_full()
                        .p(px(2.0))
                        .rounded(px(radius::LG))
                        .bg(theme.segmented_track)
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(route_filter_segment(
                            "route-filter-selected",
                            "已选择的输出路径",
                            None,
                            Some("已选择"),
                            active_filter == OutputRoutesFilter::Selected,
                            active_total > 0,
                            theme.emerald_400,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.ui.output_routes_filter = OutputRoutesFilter::Selected;
                                cx.notify();
                            }),
                        ))
                        .child(route_filter_segment(
                            "route-filter-vmic",
                            "虚拟麦克风",
                            Some(Icon::MicrophoneFill),
                            None,
                            active_filter == OutputRoutesFilter::VirtualMic,
                            active_vmic_count > 0,
                            theme.cyan_400,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.ui.output_routes_filter = OutputRoutesFilter::VirtualMic;
                                cx.notify();
                            }),
                        ))
                        .child(route_filter_segment(
                            "route-filter-local",
                            "本机扬声器 / 耳机",
                            Some(Icon::SpeakerHighFill),
                            None,
                            active_filter == OutputRoutesFilter::LocalAudio,
                            active_local_spk_count > 0,
                            theme.emerald_400,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.ui.output_routes_filter = OutputRoutesFilter::LocalAudio;
                                cx.notify();
                            }),
                        ))
                        .child(route_filter_segment(
                            "route-filter-peers",
                            "已配对设备推流",
                            Some(Icon::BroadcastFill),
                            None,
                            active_filter == OutputRoutesFilter::PairedDevices,
                            active_remote_count > 0,
                            theme.blue_400,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.ui.output_routes_filter = OutputRoutesFilter::PairedDevices;
                                cx.notify();
                            }),
                        )),
                ),
            )
            // Scrollable list of all output routes
            .child(
                div()
                    .id("stage-output-routes-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_2p5()
                    .pb_2p5()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .pt(px(6.0))
                            .pb(px(8.0))
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .when(items.is_empty(), |col| {
                                col.child(
                                    div()
                                        .p_3()
                                        .rounded(px(radius::LG))
                                        .bg(theme.surface_raised)
                                        .text_size(px(typography::XXS))
                                        .text_color(theme.text_muted)
                                        .text_center()
                                        .child(if active_filter == OutputRoutesFilter::Selected {
                                            "暂无已启用的输出路径，可切换到右侧分类一键启用"
                                        } else {
                                            "暂未检测到该分类下的可用输出设备"
                                        }),
                                )
                            })
                            .children(items),
                    ),
            )
    }

    /// Compact quick-toggle audio output port icons (reserved for compact toolbar modes).
    #[allow(dead_code, reason = "retained for optional compact toolbar layout")]
    fn render_quick_output_port_dock(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let active_vmic_names: Vec<&str> = self
            .ui
            .output_devices
            .iter()
            .filter(|d| d.is_virtual && self.ui.master_output_device_ids.contains(&d.id))
            .map(|d| d.name.as_str())
            .collect();
        let active_spk_names: Vec<&str> = self
            .ui
            .output_devices
            .iter()
            .filter(|d| !d.is_virtual && self.ui.master_output_device_ids.contains(&d.id))
            .map(|d| d.name.as_str())
            .collect();
        let active_peer_names: Vec<&str> = self
            .ui
            .audio_streaming_target_ids
            .iter()
            .filter_map(|id| self.devices.iter().find(|d| &d.id == id))
            .map(|d| d.name.as_str())
            .collect();

        let vmic_active = !active_vmic_names.is_empty();
        let spk_active = !active_spk_names.is_empty();
        let peer_active = !active_peer_names.is_empty();

        let vmic_tip_status = match active_vmic_names.len() {
            0 => "未启用 · 点击快捷启用（右键更多）".to_string(),
            1 => format!("已启用 · {}（点击停用）", active_vmic_names[0]),
            n => format!("已启用 {n} 路（点击停用）"),
        };
        let spk_tip_status = match active_spk_names.len() {
            0 => "未启用 · 点击快捷启用（右键更多）".to_string(),
            1 => format!("已启用 · {}（点击停用）", active_spk_names[0]),
            n => format!("已启用 {n} 路（点击停用）"),
        };
        let peer_tip_status = match active_peer_names.len() {
            0 => "未推流 · 点击快捷推流（右键更多）".to_string(),
            1 => format!("推流中 · {}（点击停用）", active_peer_names[0]),
            n => format!("同时推流 {n} 台设备（点击停用）"),
        };

        let open_output_inspector = |this: &mut Self| {
            this.ui.inspector_panel_tab = InspectorPanelTab::Output;
            this.inspector_override = Some(true);
        };

        div()
            .p(px(2.0))
            .rounded(px(radius::LG))
            .bg(theme.chrome)
            .flex()
            .items_center()
            .gap(px(2.0))
            // 1. Virtual Microphone quick port
            .child(quick_output_port_icon(
                "quick-port-virtual-mic",
                "虚拟麦克风输出",
                if vmic_active {
                    Icon::MicrophoneFill
                } else {
                    Icon::Microphone
                },
                vmic_active,
                active_vmic_names.len(),
                theme.cyan_400,
                theme.cyan_tint_bg,
                Tooltip::state(
                    "虚拟麦克风",
                    vmic_tip_status,
                    if vmic_active {
                        TooltipTone::Info
                    } else {
                        TooltipTone::Neutral
                    },
                ),
                theme,
                cx.listener(move |this, _, _, cx| {
                    let active_ids: Vec<String> = this
                        .ui
                        .output_devices
                        .iter()
                        .filter(|d| {
                            d.is_virtual && this.ui.master_output_device_ids.contains(&d.id)
                        })
                        .map(|d| d.id.clone())
                        .collect();
                    if !active_ids.is_empty() {
                        this.last_virtual_mic_ids = active_ids;
                        this.audio
                            .clear_master_output_devices_by_virtual(true, &mut this.ui);
                    } else {
                        let available: Vec<String> = this
                            .ui
                            .output_devices
                            .iter()
                            .filter(|d| d.is_virtual)
                            .map(|d| d.id.clone())
                            .collect();
                        let to_enable: Vec<String> = this
                            .last_virtual_mic_ids
                            .iter()
                            .filter(|id| available.contains(id))
                            .cloned()
                            .collect();
                        let targets = if !to_enable.is_empty() {
                            to_enable
                        } else {
                            available.into_iter().take(1).collect()
                        };
                        if targets.is_empty() {
                            open_output_inspector(this);
                        } else {
                            for id in targets {
                                this.audio.toggle_master_output_device(id, &mut this.ui);
                            }
                        }
                    }
                    cx.notify();
                }),
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    open_output_inspector(this);
                    cx.notify();
                }),
            ))
            // 2. Local Speakers / Headphones quick port
            .child(quick_output_port_icon(
                "quick-port-local-speakers",
                "本机扬声器 / 耳机输出",
                if spk_active {
                    Icon::SpeakerHighFill
                } else {
                    Icon::SpeakerHigh
                },
                spk_active,
                active_spk_names.len(),
                theme.emerald_400,
                theme.emerald_tint_bg,
                Tooltip::state(
                    "本机扬声器 / 耳机",
                    spk_tip_status,
                    if spk_active {
                        TooltipTone::Success
                    } else {
                        TooltipTone::Neutral
                    },
                ),
                theme,
                cx.listener(move |this, _, _, cx| {
                    let active_ids: Vec<String> = this
                        .ui
                        .output_devices
                        .iter()
                        .filter(|d| {
                            !d.is_virtual && this.ui.master_output_device_ids.contains(&d.id)
                        })
                        .map(|d| d.id.clone())
                        .collect();
                    if !active_ids.is_empty() {
                        this.last_local_speaker_ids = active_ids;
                        this.audio
                            .clear_master_output_devices_by_virtual(false, &mut this.ui);
                    } else {
                        let available: Vec<String> = this
                            .ui
                            .output_devices
                            .iter()
                            .filter(|d| !d.is_virtual)
                            .map(|d| d.id.clone())
                            .collect();
                        let to_enable: Vec<String> = this
                            .last_local_speaker_ids
                            .iter()
                            .filter(|id| available.contains(id))
                            .cloned()
                            .collect();
                        let targets = if !to_enable.is_empty() {
                            to_enable
                        } else {
                            this.ui
                                .output_devices
                                .iter()
                                .find(|d| !d.is_virtual && d.is_default)
                                .or_else(|| this.ui.output_devices.iter().find(|d| !d.is_virtual))
                                .map(|d| vec![d.id.clone()])
                                .unwrap_or_default()
                        };
                        if targets.is_empty() {
                            open_output_inspector(this);
                        } else {
                            for id in targets {
                                this.audio.toggle_master_output_device(id, &mut this.ui);
                            }
                        }
                    }
                    cx.notify();
                }),
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    open_output_inspector(this);
                    cx.notify();
                }),
            ))
            // 3. Paired Remote Devices quick port
            .child(quick_output_port_icon(
                "quick-port-paired-devices",
                "已配对设备推流",
                if peer_active {
                    Icon::BroadcastFill
                } else {
                    Icon::Broadcast
                },
                peer_active,
                active_peer_names.len(),
                theme.blue_400,
                theme.blue_tint_bg,
                Tooltip::state(
                    "已配对设备推流",
                    peer_tip_status,
                    if peer_active {
                        TooltipTone::Info
                    } else {
                        TooltipTone::Neutral
                    },
                ),
                theme,
                cx.listener(move |this, _, _, cx| {
                    if !this.ui.audio_streaming_target_ids.is_empty() {
                        this.last_remote_stream_ids = this.ui.audio_streaming_target_ids.clone();
                        this.audio.stop_sending(&mut this.ui);
                    } else {
                        let restored: Vec<(String, String)> = this
                            .last_remote_stream_ids
                            .iter()
                            .filter_map(|id| {
                                this.devices
                                    .iter()
                                    .find(|d| &d.id == id && d.is_online)
                                    .map(|d| (d.id.clone(), d.address.clone()))
                            })
                            .collect();
                        let targets = if !restored.is_empty() {
                            restored
                        } else {
                            this.selected_device_id
                                .as_deref()
                                .and_then(|sel| {
                                    this.devices.iter().find(|d| d.id == sel && d.is_online)
                                })
                                .or_else(|| this.devices.iter().find(|d| d.is_online))
                                .map(|d| vec![(d.id.clone(), d.address.clone())])
                                .unwrap_or_default()
                        };
                        if targets.is_empty() {
                            open_output_inspector(this);
                        } else {
                            for (dev_id, addr_str) in targets {
                                if let Ok(addr) = addr_str.parse() {
                                    this.audio.start_sending_to(&dev_id, addr, &mut this.ui);
                                }
                            }
                        }
                    }
                    cx.notify();
                }),
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    open_output_inspector(this);
                    cx.notify();
                }),
            ))
    }

    fn render_mixer_tracks_panel(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let device_tracks: Vec<&MixerTrack> = self
            .ui
            .mixer_tracks
            .iter()
            .filter(|t| t.kind == AudioSourceKind::PhoneMicrophone)
            .collect();
        let app_tracks: Vec<&MixerTrack> = self
            .ui
            .mixer_tracks
            .iter()
            .filter(|t| t.kind == AudioSourceKind::DesktopLoopback)
            .collect();
        let device_count = device_tracks.len();
        let app_count = app_tracks.len();
        let active_tab = self.ui.active_mixer_tab;
        let visible_tracks = match active_tab {
            MixerTab::Devices => device_tracks,
            MixerTab::Apps => app_tracks,
        };

        let unadded_sources: Vec<(String, String)> = self
            .ui
            .audio_sources
            .iter()
            .filter(|src| {
                src.kind == AudioSourceKind::PhoneMicrophone && !self.ui.has_track(&src.source_id)
            })
            .map(|src| {
                (
                    src.source_id.clone(),
                    format!("{} · {}", src.device_name, src.source_label),
                )
            })
            .collect();
        let has_unadded = active_tab == MixerTab::Devices && !unadded_sources.is_empty();

        let add_track_popover = Popover::new("add-track-popover")
            .title("选择要加入混音的来源")
            .placement(PopoverPlacement::BottomEnd)
            .width(240.0)
            .on_close(cx.listener(|this, _, _, cx| {
                this.ui.show_add_track_popover = false;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(unadded_sources.into_iter().map(|(source_id, label)| {
                        let id_click = source_id.clone();
                        Button::new(format!("popover-add-{source_id}"), label)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .full_width(true)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ui.add_audio_source_by_id(&id_click);
                                this.ui.show_add_track_popover = false;
                                cx.notify();
                            }))
                            .render(theme)
                    })),
            );

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .pt_3()
            .pb_0()
            .px_0()
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icons::render(Icon::WifiHigh, 14.0, theme.emerald_400))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("音频混音台"),
                            )
                            .child(
                                div().w(px(210.0)).child(
                                    ButtonGroup::new("mixer-tab-group", "混音台来源分类")
                                        .surface_active_style()
                                        .item(
                                            ButtonGroupItem::new(
                                                "mixer-tab-devices",
                                                format!("设备音频 ({device_count})"),
                                            )
                                            .active(active_tab == MixerTab::Devices)
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.ui.active_mixer_tab = MixerTab::Devices;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                        .item(
                                            ButtonGroupItem::new(
                                                "mixer-tab-apps",
                                                format!("软件音乐 ({app_count})"),
                                            )
                                            .active(active_tab == MixerTab::Apps)
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.ui.active_mixer_tab = MixerTab::Apps;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                        .render(theme),
                                ),
                            )
                            .when(
                                active_tab == MixerTab::Devices && self.ui.any_solo(),
                                |row| {
                                    row.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(theme.cyan_tint_bg)
                                            .text_size(px(typography::MICRO))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.cyan_400)
                                            .child("独奏模式"),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(has_unadded, |row| {
                                row.child(
                                    div()
                                        .relative()
                                        .child(
                                            Button::new("mixer-quick-add", "+ 添加来源音轨")
                                                .variant(if self.ui.show_add_track_popover {
                                                    ButtonVariant::Selected
                                                } else {
                                                    ButtonVariant::Tinted
                                                })
                                                .size(ButtonSize::Xs)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.ui.show_add_track_popover =
                                                        !this.ui.show_add_track_popover;
                                                    cx.notify();
                                                }))
                                                .render(theme),
                                        )
                                        .when(self.ui.show_add_track_popover, |anchor| {
                                            anchor.child(add_track_popover.render(theme))
                                        }),
                                )
                            })
                            .child({
                                let video_live = self.ui.video_telemetry.active;
                                Button::new(
                                    "toggle-video-stage-btn",
                                    if self.ui.show_video_stage {
                                        "关闭画面"
                                    } else {
                                        "检查画面"
                                    },
                                )
                                .icon(Icon::MonitorPlay)
                                .variant(if self.ui.show_video_stage {
                                    ButtonVariant::Selected
                                } else if video_live {
                                    ButtonVariant::SuccessTinted
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .size(ButtonSize::Xs)
                                .tooltip(Tooltip::state(
                                    "悬浮视频画面检查",
                                    if self.ui.show_video_stage {
                                        "预览中（点击关闭释放渲染）"
                                    } else if video_live {
                                        "虚拟摄像头后台转发中（零 UI 渲染）"
                                    } else {
                                        "未显示（零渲染开销）"
                                    },
                                    if self.ui.show_video_stage || video_live {
                                        TooltipTone::Success
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ui.show_video_stage = !this.ui.show_video_stage;
                                    cx.notify();
                                }))
                                .render(theme)
                            }),
                    ),
            )
            .child(
                div()
                    .id("mixer-track-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_4()
                    .pt(px(12.0))
                    .pb_4()
                    .overflow_x_scroll()
                    .track_scroll(&self.mixer_scroll_handle)
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        if event.modifiers.control {
                            return;
                        }
                        let delta = event.delta.pixel_delta(gpui::px(48.0));
                        let dx = f32::from(delta.x);
                        let dy = f32::from(delta.y);
                        if dx.abs() < 0.5 && dy.abs() >= 0.5 {
                            let max_x = f32::from(this.mixer_scroll_handle.max_offset().x).max(0.0);
                            if max_x > 0.0 {
                                let cur = this.mixer_scroll_handle.offset();
                                let next_x = (f32::from(cur.x) + dy).clamp(-max_x, 0.0);
                                this.mixer_scroll_handle
                                    .set_offset(gpui::point(gpui::px(next_x), cur.y));
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }
                    }))
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .gap(px(10.0))
                    .when(visible_tracks.is_empty(), |list| {
                        let (empty_title, empty_hint) = match active_tab {
                            MixerTab::Devices => (
                                "暂无设备音轨",
                                "在左侧来源池点击「+ 麦克风」即可将设备音频添加到此处",
                            ),
                            MixerTab::Apps => (
                                "暂无软件音乐音源",
                                "在左侧「采集应用音源」点击「添加音源」勾选音乐或媒体软件",
                            ),
                        };
                        list.child(
                            div()
                                .flex_1()
                                .p_4()
                                .rounded(px(radius::LG))
                                .bg(theme.chrome)
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(typography::XS))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_secondary)
                                        .child(empty_title),
                                )
                                .child(
                                    div()
                                        .text_size(px(typography::XXS))
                                        .text_color(theme.text_muted)
                                        .child(empty_hint),
                                ),
                        )
                    })
                    .children(visible_tracks.into_iter().map(|track| match active_tab {
                        MixerTab::Devices => self.render_mixer_track_strip(track, theme, cx),
                        MixerTab::Apps => self.render_app_music_strip(track, theme, cx),
                    })),
            )
    }

    fn render_mixer_track_strip(
        &self,
        track: &MixerTrack,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let selected = matches!(&self.ui.inspector_target, InspectorTarget::Track(id) if id == &track.source_id);
        let hovered = self.ui.hovered_mixer_track_id.as_deref() == Some(track.source_id.as_str());
        let (lvl_l, lvl_r) = self.ui.effective_track_levels(track);
        let peak_level = lvl_l.max(lvl_r);
        let id_select = track.source_id.clone();
        let id_hover = track.source_id.clone();
        let id_mute = track.source_id.clone();
        let id_solo = track.source_id.clone();
        let id_mon = track.source_id.clone();
        let id_gain_drag = track.source_id.clone();
        let id_remove = track.source_id.clone();
        let start_gain = track.gain;
        let fader_track_h = (self.mixer_height.size_dp - 118.0).max(76.0);
        let volume_ratio = if track.muted {
            0.0
        } else {
            (f32::from(track.gain) / 150.0).clamp(0.0, 1.0)
        };
        let volume_pct_text = if track.muted {
            "0%".into()
        } else {
            format!("{}%", track.gain)
        };
        let device_icon = self
            .devices
            .iter()
            .find(|d| d.audio_source_id == track.source_id)
            .map(|d| {
                icons::for_device_icon(self.ui.resolved_device_icon(&d.id, d.device_kind, &d.name))
            })
            .unwrap_or(Icon::DeviceMobile);

        div()
            .id(format!("mixer-track-{}", track.source_id))
            .relative()
            .w(px(134.0))
            .flex_shrink_0()
            .h_full()
            .p(px(10.0))
            .rounded(px(radius::XL))
            .bg(if track.muted {
                theme.surface_muted
            } else if selected {
                theme.surface_selected
            } else {
                theme.surface_raised
            })
            .when(!track.muted, |card| {
                card.shadow(if selected {
                    theme.shadow_card_selected()
                } else {
                    theme.shadow_card()
                })
            })
            .when(!selected && !track.muted, |card| {
                card.hover(move |style| style.bg(theme.surface_card_hover))
            })
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                if *is_hovered {
                    this.ui.hovered_mixer_track_id = Some(id_hover.clone());
                } else if this.ui.hovered_mixer_track_id.as_deref() == Some(id_hover.as_str()) {
                    this.ui.hovered_mixer_track_id = None;
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ui.inspector_target = InspectorTarget::Track(id_select.clone());
                cx.notify();
            }))
            .on_scroll({
                let id_scroll = track.source_id.clone();
                cx.listener(move |this, event: &ScrollEvent, _, cx| {
                    if !event.modifiers.control {
                        return;
                    }
                    let delta = scroll_delta_gain(event);
                    if delta != 0 {
                        cx.stop_propagation();
                        this.ui.nudge_track_gain(&id_scroll, delta);
                        cx.notify();
                    }
                })
            })
            // Header: Device icon + name (synced 1:1 with software music strip; hover reveals remove button cleanly)
            .child(
                div()
                    .w_full()
                    .pr(if hovered { px(20.0) } else { px(0.0) })
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .size(px(24.0))
                            .flex_shrink_0()
                            .rounded(px(radius::concentric(radius::XL, 8.0)))
                            .bg(theme.surface_control)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::render(
                                device_icon,
                                13.0,
                                if track.muted {
                                    theme.text_dim
                                } else {
                                    theme.cyan_400
                                },
                            )),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(typography::XXS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if track.muted {
                                theme.text_muted
                            } else {
                                theme.text_white
                            })
                            .truncate()
                            .child(track.device_name.clone()),
                    ),
            )
            // Center: Draggable vertical fader with embedded spectrum + scale ticks (strictly centered)
            .child(
                div()
                    .flex_1()
                    .min_h(px(72.0))
                    .w_full()
                    .flex()
                    .items_stretch()
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .pr(px(4.0))
                            .flex()
                            .justify_end()
                            .child(vertical_scale_ticks(theme)),
                    )
                    .child(
                        div()
                            .id(format!("track-gain-{}", track.source_id))
                            .focusable()
                            .tab_stop(true)
                            .role(Role::Slider)
                            .aria_label(format!("拖动调节音轨音量：{}%", track.gain))
                            .h_full()
                            .w(px(36.0))
                            .flex_shrink_0()
                            .flex()
                            .justify_center()
                            .cursor_ns_resize()
                            .tooltip_show_delay(TOOLTIP_SHOW_DELAY)
                            .tooltip(
                                Tooltip::state(
                                    track.device_name.clone(),
                                    if track.muted {
                                        "已静音".to_string()
                                    } else {
                                        format!("{}%", track.gain)
                                    },
                                    if track.muted {
                                        TooltipTone::Danger
                                    } else {
                                        TooltipTone::Info
                                    },
                                )
                                .build(theme),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if event.click_count >= 2 {
                                        this.ui.reset_track_gain(&id_gain_drag);
                                        this.active_fader_drag = None;
                                        cx.notify();
                                        return;
                                    }
                                    this.active_fader_drag = Some(ActiveFaderDrag {
                                        target: FaderTarget::Track(id_gain_drag.clone()),
                                        start_y: f32::from(event.position.y),
                                        start_gain,
                                        track_height: fader_track_h,
                                    });
                                    cx.notify();
                                }),
                            )
                            .on_key_down({
                                let id_key = track.source_id.clone();
                                cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                                    if let Some(delta) = key_delta_gain(event) {
                                        cx.stop_propagation();
                                        this.ui.nudge_track_gain(&id_key, delta);
                                        cx.notify();
                                    }
                                })
                            })
                            .child(vertical_fader_with_spectrum(
                                volume_ratio,
                                peak_level,
                                track.muted,
                                theme,
                            )),
                    )
                    .child(div().flex_1()),
            )
            // Bottom: Compact percentage + Local/Remote route toggles + M / S / Monitor (synced with app strip)
            .child({
                let id_local = track.source_id.clone();
                let id_remote = track.source_id.clone();
                let local_on = track.route.virtual_mic;
                let remote_on = track.route.phone_output;
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .font_family(typography::FONT_MONO)
                            .text_size(px(typography::XXS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if track.muted {
                                theme.text_dim
                            } else {
                                theme.text_primary
                            })
                            .child(volume_pct_text),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(2.0))
                            .rounded(px(radius::LG))
                            .bg(theme.segmented_track)
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                Button::new(
                                    format!("track-route-local-{}", track.source_id),
                                    "本地",
                                )
                                .aria_label("切换输出到本地混音")
                                .variant(if local_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    "本地混音路由",
                                    if local_on { "已开启" } else { "已关闭" },
                                    if local_on {
                                        TooltipTone::Info
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.ui.track_mut(&id_local) {
                                        t.route.toggle_virtual_mic();
                                    }
                                    cx.notify();
                                }))
                                .render(theme),
                            )
                            .child(
                                Button::new(
                                    format!("track-route-remote-{}", track.source_id),
                                    "远端",
                                )
                                .aria_label("切换输出到远端设备")
                                .variant(if remote_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    "远端设备路由",
                                    if remote_on { "已开启" } else { "已关闭" },
                                    if remote_on {
                                        TooltipTone::Info
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.ui.track_mut(&id_remote) {
                                        t.route.toggle_phone_output();
                                    }
                                    cx.notify();
                                }))
                                .render(theme),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(2.0))
                            .rounded(px(radius::LG))
                            .bg(theme.segmented_track)
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                Button::new(format!("track-mute-{}", track.source_id), "M")
                                    .aria_label("静音此音轨")
                                    .variant(if track.muted {
                                        ButtonVariant::Danger
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .size(ButtonSize::Xs)
                                    .full_width(true)
                                    .tooltip(Tooltip::state(
                                        "音轨静音",
                                        if track.muted {
                                            "已静音"
                                        } else {
                                            "正常输出"
                                        },
                                        if track.muted {
                                            TooltipTone::Danger
                                        } else {
                                            TooltipTone::Success
                                        },
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) = this.ui.track_mut(&id_mute) {
                                            t.muted = !t.muted;
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new(format!("track-solo-{}", track.source_id), "S")
                                    .aria_label("独奏此音轨")
                                    .variant(if track.solo {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .size(ButtonSize::Xs)
                                    .full_width(true)
                                    .tooltip(Tooltip::state(
                                        "音轨独奏",
                                        if track.solo { "独奏中" } else { "未启用" },
                                        if track.solo {
                                            TooltipTone::Info
                                        } else {
                                            TooltipTone::Neutral
                                        },
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) = this.ui.track_mut(&id_solo) {
                                            t.solo = !t.solo;
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new(format!("track-mon-{}", track.source_id), "监")
                                    .aria_label("本机监听此音轨")
                                    .variant(if track.monitoring {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .size(ButtonSize::Xs)
                                    .full_width(true)
                                    .tooltip(Tooltip::state(
                                        "本机监听",
                                        if track.monitoring {
                                            "监听中"
                                        } else {
                                            "已关闭"
                                        },
                                        if track.monitoring {
                                            TooltipTone::Info
                                        } else {
                                            TooltipTone::Neutral
                                        },
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) = this.ui.track_mut(&id_mon) {
                                            t.monitoring = !t.monitoring;
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            ),
                    )
            })
            .when(hovered, |card| {
                card.child(
                    div().absolute().top(px(5.0)).right(px(5.0)).child(
                        Button::icon_only(
                            format!("track-remove-{}", track.source_id),
                            Icon::Close,
                            "从混音台移除此音轨",
                        )
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ui.remove_audio_track(&id_remove);
                            cx.notify();
                        }))
                        .render(theme),
                    ),
                )
            })
    }

    /// Vertical channel strip for the "软件音乐" mixer tab:
    /// - Draggable vertical volume fader with embedded live audio spectrum + scale ticks
    /// - Hover-only remove button
    /// - Compact fixed-height mute button at bottom
    fn render_app_music_strip(
        &self,
        track: &MixerTrack,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let selected = matches!(&self.ui.inspector_target, InspectorTarget::Track(id) if id == &track.source_id);
        let hovered = self.ui.hovered_mixer_track_id.as_deref() == Some(track.source_id.as_str());
        let (lvl_l, lvl_r) = self.ui.effective_track_levels(track);
        let peak_level = lvl_l.max(lvl_r);
        let native_icon = track
            .source_id
            .strip_prefix("app-")
            .and_then(|s| s.parse::<u32>().ok())
            .and_then(|pid| self.audio.native_icon_for_pid(pid));

        let id_select = track.source_id.clone();
        let id_hover = track.source_id.clone();
        let id_gain_drag = track.source_id.clone();
        let id_mute = track.source_id.clone();
        let id_remove = track.source_id.clone();
        let start_gain = track.gain;
        let fader_track_h = (self.mixer_height.size_dp - 118.0).max(76.0);

        let card_bg = if track.muted {
            theme.surface_muted
        } else if selected {
            theme.surface_selected
        } else {
            theme.surface_raised
        };
        let title_color = if track.muted {
            theme.text_muted
        } else {
            theme.text_white
        };
        let volume_ratio = if track.muted {
            0.0
        } else {
            (f32::from(track.gain) / 150.0).clamp(0.0, 1.0)
        };
        let volume_pct_text = if track.muted {
            "0%".into()
        } else {
            format!("{}%", track.gain)
        };

        div()
            .id(format!("app-music-track-{}", track.source_id))
            .relative()
            .w(px(134.0))
            .flex_shrink_0()
            .h_full()
            .p(px(10.0))
            .rounded(px(radius::XL))
            .bg(card_bg)
            .when(!track.muted, |card| {
                card.shadow(if selected {
                    theme.shadow_card_selected()
                } else {
                    theme.shadow_card()
                })
            })
            .when(!selected && !track.muted, |card| {
                card.hover(move |style| style.bg(theme.surface_card_hover))
            })
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                if *is_hovered {
                    this.ui.hovered_mixer_track_id = Some(id_hover.clone());
                } else if this.ui.hovered_mixer_track_id.as_deref() == Some(id_hover.as_str()) {
                    this.ui.hovered_mixer_track_id = None;
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ui.inspector_target = InspectorTarget::Track(id_select.clone());
                cx.notify();
            }))
            .on_scroll({
                let id_scroll = track.source_id.clone();
                cx.listener(move |this, event: &ScrollEvent, _, cx| {
                    if !event.modifiers.control {
                        return;
                    }
                    let delta = scroll_delta_gain(event);
                    if delta != 0 {
                        cx.stop_propagation();
                        this.ui.nudge_track_gain(&id_scroll, delta);
                        cx.notify();
                    }
                })
            })
            // Top: App icon + name (full width; hover reveals remove button cleanly)
            .child(
                div()
                    .w_full()
                    .pr(if hovered { px(20.0) } else { px(0.0) })
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .size(px(24.0))
                            .flex_shrink_0()
                            .rounded(px(radius::concentric(radius::XL, 8.0)))
                            .bg(theme.surface_control)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(native_icon.clone(), |tile, icon_img| {
                                tile.child(img(icon_img).size(px(15.0)).rounded(px(3.0)))
                            })
                            .when(native_icon.is_none(), |tile| {
                                tile.child(icons::render(
                                    Icon::MusicNotes,
                                    13.0,
                                    if track.muted {
                                        theme.text_dim
                                    } else {
                                        theme.emerald_400
                                    },
                                ))
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(typography::XXS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(title_color)
                            .truncate()
                            .child(track.device_name.clone()),
                    ),
            )
            // Center: Draggable vertical volume fader with embedded spectrum + scale ticks (strictly centered)
            .child(
                div()
                    .flex_1()
                    .min_h(px(72.0))
                    .w_full()
                    .flex()
                    .items_stretch()
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .pr(px(4.0))
                            .flex()
                            .justify_end()
                            .child(vertical_scale_ticks(theme)),
                    )
                    .child(
                        div()
                            .id(format!("app-gain-{}", track.source_id))
                            .focusable()
                            .tab_stop(true)
                            .role(Role::Slider)
                            .aria_label(format!("拖动调节软件音量：{volume_pct_text}"))
                            .h_full()
                            .w(px(36.0))
                            .flex_shrink_0()
                            .flex()
                            .justify_center()
                            .cursor_ns_resize()
                            .tooltip_show_delay(TOOLTIP_SHOW_DELAY)
                            .tooltip(
                                Tooltip::state(
                                    track.device_name.clone(),
                                    if track.muted {
                                        "已静音".to_string()
                                    } else {
                                        format!("{}%", track.gain)
                                    },
                                    if track.muted {
                                        TooltipTone::Danger
                                    } else {
                                        TooltipTone::Info
                                    },
                                )
                                .build(theme),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if event.click_count >= 2 {
                                        this.ui.reset_track_gain(&id_gain_drag);
                                        this.active_fader_drag = None;
                                        cx.notify();
                                        return;
                                    }
                                    this.active_fader_drag = Some(ActiveFaderDrag {
                                        target: FaderTarget::Track(id_gain_drag.clone()),
                                        start_y: f32::from(event.position.y),
                                        start_gain,
                                        track_height: fader_track_h,
                                    });
                                    cx.notify();
                                }),
                            )
                            .on_key_down({
                                let id_key = track.source_id.clone();
                                cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                                    if let Some(delta) = key_delta_gain(event) {
                                        cx.stop_propagation();
                                        this.ui.nudge_track_gain(&id_key, delta);
                                        cx.notify();
                                    }
                                })
                            })
                            .child(vertical_fader_with_spectrum(
                                volume_ratio,
                                peak_level,
                                track.muted,
                                theme,
                            )),
                    )
                    .child(div().flex_1()),
            )
            // Bottom: Compact percentage + Local/Remote route toggles + fixed-height Mute button
            .child({
                let id_local = track.source_id.clone();
                let id_remote = track.source_id.clone();
                let local_on = track.route.virtual_mic;
                let remote_on = track.route.phone_output;
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .font_family(typography::FONT_MONO)
                            .text_size(px(typography::XXS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if track.muted {
                                theme.text_dim
                            } else {
                                theme.text_primary
                            })
                            .child(volume_pct_text),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(2.0))
                            .rounded(px(radius::LG))
                            .bg(theme.segmented_track)
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                Button::new(format!("app-route-local-{}", track.source_id), "本地")
                                    .aria_label("切换输出到本地混音")
                                    .variant(if local_on {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .size(ButtonSize::Xs)
                                    .full_width(true)
                                    .tooltip(Tooltip::state(
                                        "本地混音路由",
                                        if local_on { "已开启" } else { "已关闭" },
                                        if local_on {
                                            TooltipTone::Info
                                        } else {
                                            TooltipTone::Neutral
                                        },
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) = this.ui.track_mut(&id_local) {
                                            t.route.toggle_virtual_mic();
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new(
                                    format!("app-route-remote-{}", track.source_id),
                                    "远端",
                                )
                                .aria_label("切换输出到远端设备")
                                .variant(if remote_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    "远端设备路由",
                                    if remote_on { "已开启" } else { "已关闭" },
                                    if remote_on {
                                        TooltipTone::Info
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.ui.track_mut(&id_remote) {
                                        t.route.toggle_phone_output();
                                    }
                                    cx.notify();
                                }))
                                .render(theme),
                            ),
                    )
                    .child(
                        div().w_full().flex().child(
                            Button::new(
                                format!("app-mute-{}", track.source_id),
                                if track.muted { "已静音" } else { "静音" },
                            )
                            .aria_label(if track.muted {
                                "取消静音"
                            } else {
                                "静音此软件"
                            })
                            .variant(if track.muted {
                                ButtonVariant::Danger
                            } else {
                                ButtonVariant::Secondary
                            })
                            .size(ButtonSize::Xs)
                            .full_width(true)
                            .tooltip(Tooltip::state(
                                format!("{} 静音控制", track.device_name),
                                if track.muted {
                                    "已静音"
                                } else {
                                    "正常输出"
                                },
                                if track.muted {
                                    TooltipTone::Danger
                                } else {
                                    TooltipTone::Success
                                },
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.ui.track_mut(&id_mute) {
                                    t.muted = !t.muted;
                                }
                                cx.notify();
                            }))
                            .render(theme),
                        ),
                    )
            })
            // Hover-only Remove button anchored at top-right
            .when(hovered, |card| {
                card.child(
                    div().absolute().top(px(5.0)).right(px(5.0)).child(
                        Button::icon_only(
                            format!("app-remove-{}", track.source_id),
                            Icon::Close,
                            "移除此软件音源",
                        )
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.audio
                                .remove_capture_app_by_source_id(&id_remove, &mut this.ui);
                            cx.notify();
                        }))
                        .render(theme),
                    ),
                )
            })
    }

    fn render_master_bus_panel(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (master_l, master_r) = self.ui.master_levels();
        let master_peak = master_l.max(master_r);
        let active_count = self.ui.active_virtual_mic_track_count();
        let start_gain = self.ui.master_bus.gain;
        let fader_track_h = if self.ui.show_video_stage {
            160.0
        } else {
            (self.mixer_height.size_dp - 118.0).max(76.0)
        };
        let master_ratio = if self.ui.master_bus.muted {
            0.0
        } else {
            (f32::from(self.ui.master_bus.gain) / 150.0).clamp(0.0, 1.0)
        };
        let master_pct = if self.ui.master_bus.muted {
            "0%".into()
        } else {
            format!("{}%", self.ui.master_bus.gain)
        };

        let local_out_on = self.ui.master_bus.local_enabled;
        let remote_out_on = self.ui.master_bus.remote_enabled;

        div()
            .id("master-bus-panel")
            .w(px(148.0))
            .flex_shrink_0()
            .h_full()
            .p_2p5()
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            .child(
                div()
                    .id("master-bus-card")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .px(px(10.0))
                    .py(px(10.0))
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.inspector_target = InspectorTarget::MasterBus;
                        this.ui.inspector_panel_tab = InspectorPanelTab::Output;
                        cx.notify();
                    }))
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        if !event.modifiers.control {
                            return;
                        }
                        let delta = scroll_delta_gain(event);
                        if delta != 0 {
                            cx.stop_propagation();
                            this.ui.nudge_master_gain(delta);
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .rounded(px(radius::FULL))
                                            .bg(
                                                if self.ui.vmic_enabled && !self.ui.master_bus.muted
                                                {
                                                    theme.emerald_400
                                                } else {
                                                    theme.rose_400
                                                },
                                            )
                                            .when(
                                                self.ui.vmic_enabled && !self.ui.master_bus.muted,
                                                |dot| {
                                                    dot.shadow(theme.glow(
                                                        theme.emerald_400,
                                                        6.0,
                                                        0.45,
                                                    ))
                                                },
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(typography::XS))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_white)
                                            .child("总输出"),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child(format!(
                                        "{active_count}路·{}k",
                                        self.ui.master_bus.sample_rate_khz
                                    )),
                            ),
                    )
                    // Draggable vertical master fader with embedded spectrum + scale ticks (strictly centered)
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(72.0))
                            .w_full()
                            .flex()
                            .items_stretch()
                            .child(
                                div()
                                    .flex_1()
                                    .h_full()
                                    .pr(px(5.0))
                                    .flex()
                                    .justify_end()
                                    .child(vertical_scale_ticks(theme)),
                            )
                            .child(
                                div()
                                    .id("master-gain-btn")
                                    .focusable()
                                    .tab_stop(true)
                                    .role(Role::Slider)
                                    .aria_label(format!("拖动调节总输出音量：{master_pct}"))
                                    .h_full()
                                    .w(px(36.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_center()
                                    .cursor_ns_resize()
                                    .tooltip_show_delay(TOOLTIP_SHOW_DELAY)
                                    .tooltip(
                                        Tooltip::state(
                                            "主总线增益",
                                            if self.ui.master_bus.muted {
                                                "总静音".to_string()
                                            } else {
                                                format!("{}%", self.ui.master_bus.gain)
                                            },
                                            if self.ui.master_bus.muted {
                                                TooltipTone::Danger
                                            } else {
                                                TooltipTone::Success
                                            },
                                        )
                                        .build(theme),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            if event.click_count >= 2 {
                                                this.ui.reset_master_gain();
                                                this.active_fader_drag = None;
                                                cx.notify();
                                                return;
                                            }
                                            this.active_fader_drag = Some(ActiveFaderDrag {
                                                target: FaderTarget::MasterBus,
                                                start_y: f32::from(event.position.y),
                                                start_gain,
                                                track_height: fader_track_h,
                                            });
                                            cx.notify();
                                        }),
                                    )
                                    .on_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, _, cx| {
                                            if let Some(delta) = key_delta_gain(event) {
                                                cx.stop_propagation();
                                                this.ui.nudge_master_gain(delta);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .child(vertical_fader_with_spectrum(
                                        master_ratio,
                                        master_peak,
                                        self.ui.master_bus.muted,
                                        theme,
                                    )),
                            )
                            .child(div().flex_1()),
                    )
                    // Bottom: Compact percentage + Local/Remote route toggles + fixed-height Mute button (aligned with mixer strips)
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::XXS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if self.ui.master_bus.muted {
                                        theme.text_dim
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(master_pct),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .p(px(2.0))
                                    .rounded(px(radius::LG))
                                    .bg(theme.segmented_track)
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        Button::new("master-route-local", "本地")
                                            .aria_label("本地输出总控开关")
                                            .variant(if local_out_on {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Ghost
                                            })
                                            .size(ButtonSize::Xs)
                                            .full_width(true)
                                            .tooltip(Tooltip::state(
                                                "总输出 · 本地总控",
                                                if local_out_on { "放行" } else { "已静音" },
                                                if local_out_on {
                                                    TooltipTone::Success
                                                } else {
                                                    TooltipTone::Warning
                                                },
                                            ))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.ui.master_bus.local_enabled =
                                                    !this.ui.master_bus.local_enabled;
                                                cx.notify();
                                            }))
                                            .render(theme),
                                    )
                                    .child(
                                        Button::new("master-route-remote", "远端")
                                            .aria_label("远端推流总控开关")
                                            .variant(if remote_out_on {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Ghost
                                            })
                                            .size(ButtonSize::Xs)
                                            .full_width(true)
                                            .tooltip(Tooltip::state(
                                                "总输出 · 远端总控",
                                                if remote_out_on { "放行" } else { "已静音" },
                                                if remote_out_on {
                                                    TooltipTone::Success
                                                } else {
                                                    TooltipTone::Warning
                                                },
                                            ))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.ui.master_bus.remote_enabled =
                                                    !this.ui.master_bus.remote_enabled;
                                                cx.notify();
                                            }))
                                            .render(theme),
                                    ),
                            )
                            .child(
                                div().w_full().flex().child(
                                    Button::new(
                                        "master-mute-btn",
                                        if self.ui.master_bus.muted {
                                            "已静音"
                                        } else {
                                            "静音"
                                        },
                                    )
                                    .variant(if self.ui.master_bus.muted {
                                        ButtonVariant::Danger
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .size(ButtonSize::Xs)
                                    .full_width(true)
                                    .tooltip(Tooltip::state(
                                        "主总线输出",
                                        if self.ui.master_bus.muted {
                                            "总静音"
                                        } else if self.ui.vmic_enabled {
                                            "推流中"
                                        } else {
                                            "已关闭"
                                        },
                                        if self.ui.master_bus.muted {
                                            TooltipTone::Danger
                                        } else if self.ui.vmic_enabled {
                                            TooltipTone::Success
                                        } else {
                                            TooltipTone::Neutral
                                        },
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.master_bus.muted = !this.ui.master_bus.muted;
                                        cx.notify();
                                    }))
                                    .render(theme),
                                ),
                            ),
                    ),
            )
    }
}

fn slider_control(
    id: &'static str,
    label: &'static str,
    value_text: String,
    ratio: f32,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(format!("{label}：{value_text}"))
        .flex_1()
        .px_2()
        .py_1()
        .rounded(px(radius::MD))
        .hover(move |style| style.bg(theme.surface_base))
        .focus_visible(move |style| style.bg(theme.focus_surface))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(typography::XXS))
                .child(div().text_color(theme.text_muted).child(label))
                .child(
                    div()
                        .font_family(typography::FONT_MONO)
                        .text_color(theme.text_secondary)
                        .child(value_text),
                ),
        )
        .child(slider_track(ratio, theme))
}

fn slider_track(ratio: f32, theme: Theme) -> gpui::Div {
    let clamped = ratio.clamp(0.0, 1.0);
    div()
        .relative()
        .flex_1()
        .h(px(14.0))
        .flex()
        .items_center()
        .child(
            div()
                .w_full()
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(theme.surface_muted)
                .overflow_hidden()
                .child(div().h_full().w(relative(clamped)).bg(theme.cyan_400)),
        )
        .child(
            div()
                .absolute()
                .left(relative(clamped))
                .ml(px(-6.0))
                .size(px(12.0))
                .rounded(px(radius::FULL))
                .bg(theme.cyan_400),
        )
}

/// Shared vertical inset (in logical px) at the top and bottom of both the scale ticks
/// and the fader travel track so `150`, `100`, `50`, and `0` align with the exact thumb center
/// without clipping the 12 px console fader cap at the endpoints.
const FADER_TRAVEL_INSET_PX: f32 = 8.0;

/// Renders console-style vertical scale tick labels (`150`, `100`, `50`, `0`) with subtle
/// intermediate calibration marks aligned to the exact proportional travel range of
/// [`vertical_fader_with_spectrum`].
fn vertical_scale_ticks(theme: Theme) -> gpui::Div {
    const TICKS: [(Option<&str>, f32, bool); 7] = [
        (Some("150"), 1.0, false),
        (None, 125.0 / 150.0, false),
        (Some("100"), 100.0 / 150.0, true),
        (None, 75.0 / 150.0, false),
        (Some("50"), 50.0 / 150.0, false),
        (None, 25.0 / 150.0, false),
        (Some("0"), 0.0, false),
    ];
    div()
        .h_full()
        .w(px(30.0))
        .py(px(FADER_TRAVEL_INSET_PX))
        .child(
            div()
                .relative()
                .size_full()
                .font_family(typography::FONT_MONO)
                .text_size(px(9.5))
                .children(TICKS.into_iter().map(|(label, ratio, is_unity)| {
                    let tick_w = if is_unity {
                        7.0
                    } else if label.is_some() {
                        4.5
                    } else {
                        3.0
                    };
                    let tick_color = if is_unity {
                        theme.text_secondary
                    } else if label.is_some() {
                        theme.text_dim
                    } else {
                        theme.surface_hover
                    };
                    div()
                        .absolute()
                        .right_0()
                        .bottom(relative(ratio))
                        .mb(px(-6.0))
                        .h(px(12.0))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(4.0))
                        .text_color(if is_unity {
                            theme.text_primary
                        } else {
                            theme.text_dim
                        })
                        .when_some(label, |row, text| row.child(text))
                        .child(
                            div()
                                .w(px(tick_w))
                                .h(px(if is_unity { 1.5 } else { 1.0 }))
                                .rounded(px(1.0))
                                .bg(tick_color),
                        )
                })),
        )
}

/// Renders a precision console fader paired with a dedicated parallel live dBFS VU meter:
/// - Left: slim 6 px recessed fader groove with volume fill and sculpted two-tone fader cap
/// - Right: slim 5 px live audio level meter (`emerald` → `amber` → `rose`)
fn vertical_fader_with_spectrum(
    volume_ratio: f32,
    live_level: f32,
    muted: bool,
    theme: Theme,
) -> gpui::Div {
    let vol = volume_ratio.clamp(0.0, 1.0);
    let lvl = if muted {
        0.0
    } else {
        relay_core::audio::linear_level_to_meter_ratio(live_level)
    };
    let spectrum_color = if lvl > 0.88 {
        theme.rose_500
    } else if lvl > 0.70 {
        theme.amber_400
    } else {
        theme.emerald_500
    };
    let thumb_color = if muted {
        theme.text_dim
    } else {
        theme.text_white
    };

    div()
        .w(px(34.0))
        .h_full()
        .py(px(FADER_TRAVEL_INSET_PX))
        .flex()
        .items_stretch()
        .justify_center()
        .gap(px(6.0))
        // Primary volume fader groove + hardware-style sculpted cap
        .child(
            div()
                .relative()
                .w(px(22.0))
                .h_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .relative()
                        .w(px(6.0))
                        .h_full()
                        .rounded(px(radius::FULL))
                        .bg(theme.fader_track)
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(relative(vol))
                                .rounded(px(radius::FULL))
                                .bg(if muted {
                                    theme.surface_hover
                                } else {
                                    theme.blue_500
                                }),
                        ),
                )
                // Sculpted console fader cap with recessed center index line (strictly borderless)
                .child(
                    div()
                        .absolute()
                        .bottom(relative(vol))
                        .mb(px(-6.0))
                        .w(px(22.0))
                        .h(px(12.0))
                        .rounded(px(4.0))
                        .bg(thumb_color)
                        .shadow(theme.shadow_fader_cap(!muted))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(2.0))
                                .rounded(px(1.0))
                                .bg(theme.fader_track),
                        ),
                ),
        )
        // Dedicated parallel live dBFS meter trough with subtle ambient LED glow
        .child(
            div()
                .relative()
                .w(px(5.0))
                .h_full()
                .rounded(px(radius::FULL))
                .bg(theme.fader_track)
                .when(lvl > 0.005, |meter| {
                    meter.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(relative(lvl))
                            .rounded(px(radius::FULL))
                            .bg(spectrum_color)
                            .shadow(theme.glow(spectrum_color, 8.0, 0.42)),
                    )
                }),
        )
}

fn scroll_delta_gain(event: &ScrollEvent) -> i16 {
    let dy = f32::from(event.delta.pixel_delta(gpui::px(20.0)).y);
    if dy > 0.5 {
        5
    } else if dy < -0.5 {
        -5
    } else {
        0
    }
}

fn is_headphone_device(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("headphone")
        || lower.contains("headset")
        || lower.contains("earphone")
        || lower.contains("airpods")
        || lower.contains("buds")
        || name.contains("耳机")
        || name.contains("耳麦")
}

#[allow(
    clippy::too_many_arguments,
    reason = "stateless output route item card builder"
)]
fn output_route_item_card(
    id: String,
    name: String,
    sublabel: String,
    icon: Icon,
    active: bool,
    disabled: bool,
    active_fg: Rgba,
    active_tint_bg: Rgba,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let card_bg = if active {
        theme.emerald_tint_bg
    } else {
        theme.surface_raised
    };
    let icon_bg = if active {
        active_tint_bg
    } else {
        theme.surface_control
    };
    let icon_color = if active {
        active_fg
    } else if disabled {
        theme.text_dim
    } else {
        theme.text_secondary
    };

    div()
        .id(id)
        .role(Role::Button)
        .w_full()
        .px(px(8.0))
        .py(px(7.0))
        .rounded(px(radius::LG))
        .bg(card_bg)
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |style| style.bg(theme.surface_hover))
                .on_click(on_click)
        })
        .flex()
        .items_center()
        .gap_2()
        // Left: Distinct per-type Phosphor icon tile
        .child(
            div()
                .size(px(28.0))
                .flex_shrink_0()
                .rounded(px(radius::MD))
                .bg(icon_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(icons::render(icon, 15.0, icon_color)),
        )
        // Middle: Device name + concise type subtitle
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(px(typography::XS))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if disabled {
                            theme.text_muted
                        } else {
                            theme.text_white
                        })
                        .child(name),
                )
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(px(typography::MICRO))
                        .text_color(if active { active_fg } else { theme.text_dim })
                        .child(sublabel),
                ),
        )
        // Right: Icon-only Pause / Play status control
        .child(
            div()
                .size(px(24.0))
                .flex_shrink_0()
                .rounded(px(radius::FULL))
                .bg(if active {
                    active_tint_bg
                } else {
                    theme.surface_control
                })
                .when(active, |el| el.shadow(theme.glow(active_fg, 6.0, 0.35)))
                .flex()
                .items_center()
                .justify_center()
                .when(active, |el| {
                    el.child(icons::render(Icon::PauseFill, 11.0, active_fg))
                })
                .when(!active && !disabled, |el| {
                    el.child(icons::render(Icon::PlayFill, 11.0, theme.text_muted))
                })
                .when(disabled, |el| {
                    el.child(
                        div()
                            .size(px(5.0))
                            .rounded(px(radius::FULL))
                            .bg(theme.text_dim),
                    )
                }),
        )
}

#[allow(
    clippy::too_many_arguments,
    reason = "stateless segmented filter button builder"
)]
fn route_filter_segment(
    id: &'static str,
    tooltip_label: &'static str,
    icon: Option<Icon>,
    text_label: Option<&'static str>,
    selected: bool,
    has_active: bool,
    accent: Rgba,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(Role::Tab)
        .aria_label(tooltip_label)
        .flex_1()
        .h(px(26.0))
        .rounded(px(radius::MD))
        .bg(if selected {
            theme.surface_raised
        } else {
            theme.segmented_track
        })
        .when(selected, |el| el.shadow(theme.shadow_control()))
        .hover(move |style| {
            if selected {
                style.bg(theme.surface_raised)
            } else {
                style.bg(theme.surface_hover)
            }
        })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .cursor_pointer()
        .tooltip(Tooltip::text(tooltip_label).build(theme))
        .on_click(on_click)
        .when_some(icon, |btn, ic| {
            btn.child(icons::render(
                ic,
                13.0,
                if selected || has_active {
                    accent
                } else {
                    theme.text_muted
                },
            ))
        })
        .when_some(text_label, |btn, txt| {
            btn.child(
                div()
                    .text_size(px(typography::MICRO))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if selected {
                        theme.text_white
                    } else {
                        theme.text_muted
                    })
                    .child(txt),
            )
        })
        .when(has_active && text_label.is_none(), |btn| {
            btn.child(div().size(px(4.0)).rounded(px(radius::FULL)).bg(accent))
        })
}

#[allow(
    dead_code,
    clippy::too_many_arguments,
    reason = "stateless quick audio output port icon builder"
)]
fn quick_output_port_icon(
    id: &'static str,
    aria_label: &'static str,
    icon: Icon,
    active: bool,
    active_count: usize,
    active_fg: Rgba,
    active_bg: Rgba,
    tooltip: Tooltip,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_right_click: impl Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let icon_color = if active { active_fg } else { theme.text_muted };
    let bg_color = if active { active_bg } else { theme.chrome };
    let hover_bg = if active {
        active_bg
    } else {
        theme.surface_hover
    };

    div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .focusable()
        .tab_stop(true)
        .h(px(26.0))
        .px(px(if active_count > 1 { 7.0 } else { 6.0 }))
        .rounded(px(radius::MD))
        .bg(bg_color)
        .hover(move |style| style.bg(hover_bg))
        .focus_visible(move |style| style.bg(theme.focus_surface))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .cursor_pointer()
        .tooltip(tooltip.build(theme))
        .on_click(on_click)
        .on_mouse_down(MouseButton::Right, on_right_click)
        .child(icons::render(icon, 14.0, icon_color))
        .when(active_count > 1, |btn| {
            btn.child(
                div()
                    .font_family(typography::FONT_MONO)
                    .text_size(px(typography::MICRO))
                    .font_weight(FontWeight::BOLD)
                    .text_color(active_fg)
                    .child(active_count.to_string()),
            )
        })
}

/// Tiny spatial layout glyph inside the 3x3 PiP dock picker showing where the preview snaps.
fn pip_position_mini_glyph(pos: VideoPipPosition, active: bool, theme: Theme) -> gpui::Div {
    let dot_color = if active {
        theme.text_on_accent
    } else {
        theme.text_secondary
    };
    let mut cell = div()
        .w(px(18.0))
        .h(px(12.0))
        .p(px(1.5))
        .rounded(px(3.0))
        .flex();
    cell = match pos {
        VideoPipPosition::TopLeft => cell
            .items_start()
            .justify_start()
            .child(div().w(px(7.0)).h(px(5.0)).rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::TopRight => cell
            .items_start()
            .justify_end()
            .child(div().w(px(7.0)).h(px(5.0)).rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::BottomLeft => cell
            .items_end()
            .justify_start()
            .child(div().w(px(7.0)).h(px(5.0)).rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::BottomRight => cell
            .items_end()
            .justify_end()
            .child(div().w(px(7.0)).h(px(5.0)).rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::Center => cell
            .items_center()
            .justify_center()
            .child(div().w(px(9.0)).h(px(6.0)).rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::DockLeft => cell
            .items_stretch()
            .justify_start()
            .child(div().w(px(6.0)).h_full().rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::DockRight => cell
            .items_stretch()
            .justify_end()
            .child(div().w(px(6.0)).h_full().rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::DockTop => cell
            .items_start()
            .child(div().w_full().h(px(4.5)).rounded(px(1.5)).bg(dot_color)),
        VideoPipPosition::DockBottom => cell
            .items_end()
            .child(div().w_full().h(px(4.5)).rounded(px(1.5)).bg(dot_color)),
    };
    cell
}

fn key_delta_gain(event: &KeyDownEvent) -> Option<i16> {
    match event.keystroke.key.as_str() {
        "up" | "right" => Some(5),
        "down" | "left" => Some(-5),
        _ => None,
    }
}
