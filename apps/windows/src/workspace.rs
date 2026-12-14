//! Central workspace using unified Button and ResizableHandle components:
//! 1. Upper Video Preview Stage with collapsible in-viewport Camera Drawer
//! 2. Vertical ResizableHandle for adjusting mixer height
//! 3. Lower OBS-style Multi-Track Audio Mixer + pinned Master Bus

use gpui::{
    Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ObjectFit, Rgba,
    Role, ScrollEvent, div, img, prelude::*, relative,
};

use crate::{
    ActiveFaderDrag, ActiveResize, DesktopView, FaderTarget, ResizeTarget,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        button_group::{ButtonGroup, ButtonGroupItem},
        popover::{Popover, PopoverPlacement},
        resizable::{ResizableHandle, ResizableOrientation},
        tooltip::{TOOLTIP_SHOW_DELAY, Tooltip, TooltipTone},
    },
    icons::{self, Icon},
    theme::{Theme, radius, sp as px, typography},
    view_model::{AudioSourceKind, InspectorPanelTab, InspectorTarget, MixerTab, MixerTrack},
};

impl DesktopView {
    pub(crate) fn render_workspace(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let video_telemetry = &self.ui.video_telemetry;
        let live_video_frame = if self.ui.vcam_enabled {
            self.video.current_image()
        } else {
            None
        };
        let video_active = video_telemetry.active && live_video_frame.is_some();

        let active_device_name = video_telemetry
            .peer_device_id
            .as_deref()
            .and_then(|id| self.devices.iter().find(|d| d.id == id))
            .or_else(|| {
                self.selected_device_id
                    .as_deref()
                    .and_then(|id| self.devices.iter().find(|d| d.id == id))
            })
            .map(|d| d.name.as_str())
            .unwrap_or("未选择设备");

        let live_text = if !self.ui.vcam_enabled {
            "画面已暂停"
        } else if video_active {
            if video_telemetry.is_screen_broadcast {
                "手机录屏接收中"
            } else {
                "摄像头画面接收中"
            }
        } else {
            "等待视频推流"
        };
        let live_dot_color = if !self.ui.vcam_enabled {
            theme.text_dim
        } else if video_active {
            theme.emerald_500
        } else {
            theme.amber_400
        };
        let res_fps_badge = if video_active {
            format!(
                "{}×{} · {} FPS",
                video_telemetry.width, video_telemetry.height, video_telemetry.fps
            )
        } else {
            format!("UDP {}", self.ui.video_listen_port)
        };
        let codec_bitrate_badge = if video_active {
            format!(
                "H.264 · {}",
                crate::video_bridge::format_video_bitrate(video_telemetry.bitrate_bps)
            )
        } else {
            "H.264 Annex-B".to_string()
        };
        let source_badge = if video_active {
            format!(
                "{active_device_name} · {}",
                crate::video_bridge::video_source_label(video_telemetry)
            )
        } else {
            format!("{active_device_name} · 待机")
        };
        let bottom_meta_text = if video_active {
            format!(
                "已收 {} 帧 · 丢帧 {} · 旋转 {}°",
                video_telemetry.frames_received,
                video_telemetry.frames_dropped,
                self.ui.rotation_deg
            )
        } else {
            format!(
                "监听端口 UDP {} · 仅接收已配对设备",
                self.ui.video_listen_port
            )
        };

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
                            cx.notify();
                        }),
                    )),
            );

        // 1. Upper Video Preview Stage
        let video_selected = self.ui.inspector_target == InspectorTarget::VideoStage;
        let preview_stage = div()
            .id("video-preview-stage")
            .relative()
            .flex_1()
            .min_h(px(200.0))
            .w_full()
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
                                .size(px(48.0))
                                .rounded(px(radius::XL))
                                .bg(theme.surface_raised)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::render(Icon::MonitorPlay, 22.0, theme.cyan_400)),
                        )
                        .child(
                            div()
                                .text_size(px(typography::SM))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_secondary)
                                .child("等待移动端摄像头或屏幕录制推流"),
                        )
                        .child(
                            div()
                                .px_2p5()
                                .py_1()
                                .rounded(px(radius::MD))
                                .bg(theme.overlay_bg)
                                .font_family(typography::FONT_MONO)
                                .text_size(px(typography::MICRO))
                                .text_color(theme.text_muted)
                                .child(format!(
                                    "已就绪 · UDP {} · H.264 实时解码",
                                    self.ui.video_listen_port
                                )),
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
                                .size(px(44.0))
                                .rounded(px(radius::FULL))
                                .bg(theme.surface_raised)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::render(Icon::DeviceMobile, 20.0, theme.text_dim)),
                        )
                        .child(
                            div()
                                .text_size(px(typography::SM))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_secondary)
                                .child("视频流输出已暂停"),
                        ),
                )
            })
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py_1()
                                    .rounded(px(radius::MD))
                                    .bg(if video_selected {
                                        theme.surface_selected
                                    } else {
                                        theme.overlay_bg
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(typography::XXS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(
                                        div()
                                            .size(px(8.0))
                                            .rounded(px(radius::FULL))
                                            .bg(live_dot_color)
                                            .when(video_active, |dot| {
                                                dot.shadow(theme.glow(live_dot_color, 8.0, 0.55))
                                            }),
                                    )
                                    .child(live_text),
                            )
                            .child(hud_mono_badge(res_fps_badge, theme.cyan_300, theme))
                            .child(hud_mono_badge(
                                codec_bitrate_badge,
                                theme.emerald_400,
                                theme,
                            )),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py_1()
                            .rounded(px(radius::MD))
                            .bg(theme.overlay_bg)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(typography::XXS))
                            .text_color(theme.text_primary)
                            .child(icons::render(Icon::DeviceMobile, 13.0, theme.cyan_400))
                            .child(source_badge),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .font_family(typography::FONT_MONO)
                            .text_size(px(typography::XXS))
                            .text_color(theme.text_secondary)
                            .child(
                                div()
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(radius::MD))
                                    .bg(theme.overlay_bg)
                                    .child(bottom_meta_text),
                            )
                            .when(self.ui.vcam_enabled, |row| {
                                let label = if self.ui.show_camera_drawer {
                                    "收起画面调节"
                                } else {
                                    "画面调节"
                                };
                                row.child(
                                    div()
                                        .id("camera-drawer-toggle")
                                        .focusable()
                                        .tab_stop(true)
                                        .role(Role::Button)
                                        .aria_label(label)
                                        .px_3()
                                        .py(px(4.0))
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
                                        .gap_2()
                                        .font_family(typography::FONT_SANS)
                                        .text_size(px(typography::XXS))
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
                                                .w(px(20.0))
                                                .h(px(3.0))
                                                .rounded(px(radius::FULL))
                                                .bg(if self.ui.show_camera_drawer {
                                                    theme.cyan_400
                                                } else {
                                                    theme.text_muted
                                                }),
                                        )
                                        .child(label),
                                )
                            })
                            .child(
                                div()
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(radius::MD))
                                    .bg(theme.overlay_bg)
                                    .child(format!(
                                        "旋转: {}° | 缩放: {}",
                                        self.ui.rotation_deg,
                                        self.ui.zoom_text()
                                    )),
                            ),
                    )
                    .when(self.ui.vcam_enabled && self.ui.show_camera_drawer, |col| {
                        col.child(camera_drawer)
                    }),
            );

        let mixer_dragging = self
            .active_resize
            .is_some_and(|r| r.target == ResizeTarget::MixerHeight);

        let mixer_resize_handle = ResizableHandle::new(
            "resize-mixer-height",
            "拖动调整混音台高度（双击重置）",
            ResizableOrientation::Vertical,
        )
        .active(mixer_dragging)
        .on_mouse_down(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
            if event.click_count == 2 {
                this.mixer_height.reset();
                this.active_resize = None;
            } else {
                this.active_resize = Some(ActiveResize {
                    target: ResizeTarget::MixerHeight,
                    start_pos: f32::from(event.position.y),
                    start_size: this.mixer_height.size_dp,
                });
            }
            cx.notify();
        }))
        .render(theme);

        // 2. Lower Edge-to-Edge Vertical Console Mixer + Pinned Vertical Master Bus
        let show_video = self.ui.show_video_stage;
        let mixer_section = div()
            .id("audio-mixer-workspace")
            .when(show_video, |el| el.h(px(self.mixer_height.size_dp)))
            .when(!show_video, |el| el.flex_1().min_h_0())
            .w_full()
            .flex()
            .gap_0()
            .child(self.render_mixer_tracks_panel(theme, cx))
            .child(self.render_master_bus_panel(theme, cx));

        div()
            .id("central-workspace")
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme.canvas)
            .flex()
            .flex_col()
            .gap_0()
            .when(show_video, |col| {
                col.child(preview_stage).child(mixer_resize_handle)
            })
            .child(mixer_section)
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
                            .child(
                                Button::new(
                                    "toggle-video-stage-btn",
                                    if self.ui.show_video_stage {
                                        "隐藏视频"
                                    } else {
                                        "显示视频"
                                    },
                                )
                                .variant(if self.ui.show_video_stage {
                                    ButtonVariant::Secondary
                                } else {
                                    ButtonVariant::Tinted
                                })
                                .size(ButtonSize::Xs)
                                .tooltip(Tooltip::state(
                                    "视频预览舞台",
                                    if self.ui.show_video_stage {
                                        "已显示"
                                    } else {
                                        "已隐藏"
                                    },
                                    if self.ui.show_video_stage {
                                        TooltipTone::Info
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ui.show_video_stage = !this.ui.show_video_stage;
                                    cx.notify();
                                }))
                                .render(theme),
                            ),
                    ),
            )
            .child(
                div()
                    .id("mixer-track-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_4()
                    .pt(px(4.0))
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
            .map(|d| icons::for_device_kind(d.device_kind))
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
        let selected = self.ui.inspector_target == InspectorTarget::MasterBus;
        let (master_l, master_r) = self.ui.master_levels();
        let master_peak = master_l.max(master_r);
        let active_count = self.ui.active_virtual_mic_track_count();
        let start_gain = self.ui.master_bus.gain;
        let fader_track_h = (self.mixer_height.size_dp - 118.0).max(76.0);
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

        div()
            .id("master-bus-panel")
            .w(px(156.0))
            .flex_shrink_0()
            .h_full()
            .px_3()
            .py_3()
            .bg(if selected {
                theme.surface_selected
            } else {
                theme.chrome
            })
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .gap(px(8.0))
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
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_white)
                            .child("总输出"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(if self.ui.vmic_enabled && !self.ui.master_bus.muted {
                                theme.emerald_tint_bg
                            } else {
                                theme.rose_tint_bg
                            })
                            .text_size(px(typography::MICRO))
                            .text_color(if self.ui.vmic_enabled && !self.ui.master_bus.muted {
                                theme.emerald_400
                            } else {
                                theme.rose_400
                            })
                            .child(if !self.ui.vmic_enabled {
                                "已关闭"
                            } else if self.ui.master_bus.muted {
                                "总静音"
                            } else {
                                "推流中"
                            }),
                    ),
            )
            .child(
                div()
                    .font_family(typography::FONT_MONO)
                    .text_size(px(typography::MICRO))
                    .text_color(theme.text_muted)
                    .child(format!(
                        "{active_count} 路 · {}kHz",
                        self.ui.master_bus.sample_rate_khz
                    )),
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
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if let Some(delta) = key_delta_gain(event) {
                                    cx.stop_propagation();
                                    this.ui.nudge_master_gain(delta);
                                    cx.notify();
                                }
                            }))
                            .child(vertical_fader_with_spectrum(
                                master_ratio,
                                master_peak,
                                self.ui.master_bus.muted,
                                theme,
                            )),
                    )
                    .child(div().flex_1()),
            )
            // Compact percentage + fixed-height master mute button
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
                                theme.cyan_400
                            })
                            .child(master_pct),
                    )
                    .child(
                        div().w_full().flex().child(
                            Button::new(
                                "master-mute-btn",
                                if self.ui.master_bus.muted {
                                    "解除总静音"
                                } else {
                                    "总输出静音"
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
            )
    }
}

fn hud_mono_badge(text: String, color: Rgba, theme: Theme) -> gpui::Div {
    div()
        .px_2()
        .py_1()
        .rounded(px(radius::MD))
        .bg(theme.overlay_bg)
        .font_family(typography::FONT_MONO)
        .text_size(px(typography::XXS))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(text)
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

fn key_delta_gain(event: &KeyDownEvent) -> Option<i16> {
    match event.keystroke.key.as_str() {
        "up" | "right" => Some(5),
        "down" | "left" => Some(-5),
        _ => None,
    }
}
