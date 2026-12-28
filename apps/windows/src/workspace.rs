//! Central workspace using unified Button and ResizableHandle components:
//! 1. Upper Video Preview Stage with collapsible in-viewport Camera Drawer
//! 2. Vertical ResizableHandle for adjusting mixer height
//! 3. Lower OBS-style Multi-Track Audio Mixer + pinned Master Bus

use std::{cell::Cell, rc::Rc};

use gpui::{
    Bounds, Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ObjectFit,
    Pixels, Rgba, Role, ScrollEvent, canvas, div, img, prelude::*, relative,
};

use crate::{
    ActiveFaderDrag, DesktopView, FaderTarget,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        button_group::{ButtonGroup, ButtonGroupItem},
        direction::Directional,
        overlay::{POPOVER_PRIORITY, at_priority},
        popover::{Popover, PopoverPlacement},
        tooltip::{AnchoredTooltipExt, Tooltip, TooltipTone},
    },
    icons::{self, Icon},
    localization::Message,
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
            // Temporary floating video inspection overlay (completely unmounted when hidden or popped out)
            .when(
                self.ui.video_presentation_mode == relay_core::video::VideoPresentationMode::Pip,
                |ws| ws.child(self.render_floating_video_overlay(theme, cx)),
            )
    }

    /// Temporary Picture-in-Picture (PiP) floating video preview supporting 9 placements
    /// (center, 4 corners, left/right vertical docks, top/bottom horizontal docks) without
    /// blocking interaction on the surrounding mixer console.
    fn render_floating_video_overlay(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = self.ui.language;
        let pip_pos = self.ui.video_pip_position;
        let pip_grid_popover = at_priority(
            div()
                .id("pip-position-grid-popover")
                .occlude()
                .absolute()
                .top(px(34.0))
                .inline_end(lang)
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
                        .child(format!(
                            "{} · {}",
                            lang.text(Message::PictureInPicture),
                            lang.display_label(pip_pos.label())
                        )),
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
                                .aria_label(lang.display_label(pos.label()))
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
                                .anchored_tooltip(
                                    Tooltip::text(lang.display_label(pos.label())),
                                    theme,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ui.video_pip_position = pos;
                                    this.ui.show_pip_position_picker = false;
                                    cx.notify();
                                }))
                                .child(pip_position_mini_glyph(pos, active, theme))
                        }))
                })),
            POPOVER_PRIORITY,
        );
        let video_telemetry = &self.ui.video_telemetry;
        let live_video_frame = if self.ui.vcam_enabled {
            self.video.current_image()
        } else {
            None
        };
        let video_active = video_telemetry.active && live_video_frame.is_some();

        let status_label = if !self.ui.vcam_enabled {
            lang.text(Message::VideoPaused).to_string()
        } else if video_active {
            format!(
                "{}×{} · {} FPS",
                video_telemetry.width, video_telemetry.height, video_telemetry.fps
            )
        } else {
            lang.text(Message::WaitingVideo).to_string()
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
            .map(|_| lang.text(Message::AeAfLocked).to_string());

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
                                Button::new("btn-rotate", lang.text(Message::Rotate90))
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
                                Button::new("btn-flip-h", lang.text(Message::FlipHorizontal))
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
                                Button::new("btn-flip-v", lang.text(Message::FlipVertical))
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
                                Button::new("btn-grid", lang.text(Message::GridLines))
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
                        Button::new("btn-reset-video", lang.text(Message::ResetVideo))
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
                        lang.text(Message::Brightness),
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
                        lang.text(Message::Contrast),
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
                        lang.text(Message::DigitalZoom),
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
                                .child(lang.text(Message::WaitingMobileVideo)),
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
                                .child(lang.text(Message::VideoStreamPaused)),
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
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        Button::icon_only(
                                            "pip-position-picker-btn",
                                            Icon::SquaresFour,
                                            lang.text(Message::PipPositionHint),
                                        )
                                        .variant(if self.ui.show_pip_position_picker {
                                            ButtonVariant::Selected
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .size(ButtonSize::Xs)
                                        .tooltip(Tooltip::state(
                                            lang.text(Message::PipPosition),
                                            lang.display_label(pip_pos.label()),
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
                                    "popout-cast-window-btn",
                                    Icon::Maximize,
                                    "弹出独立投屏大窗",
                                )
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Xs)
                                .tooltip(Tooltip::text("弹出独立投屏大窗"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_video_presentation_mode(
                                        relay_core::video::VideoPresentationMode::StandaloneWindow,
                                        cx,
                                    );
                                    cx.notify();
                                }))
                                .render(theme),
                            )
                            .child(
                                Button::icon_only(
                                    "close-floating-video-preview",
                                    Icon::Close,
                                    lang.text(Message::CloseTemporaryPreview),
                                )
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Xs)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_video_presentation_mode(
                                        relay_core::video::VideoPresentationMode::Hidden,
                                        cx,
                                    );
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
                            lang.text(Message::HideVideoControls)
                        } else {
                            lang.text(Message::VideoControls)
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
        let lang = self.ui.language;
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
        let enabled_total = self.ui.enabled_local_output_device_ids.len()
            + self.ui.enabled_remote_output_device_ids.len();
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
                let selected = self.ui.master_output_device_ids.contains(&dev.id);
                let enabled = self.ui.is_local_output_enabled(&dev.id);
                if active_filter == OutputRoutesFilter::Selected && !selected {
                    continue;
                }
                let dev_id_card = dev.id.clone();
                let dev_id_toggle = dev.id.clone();
                let sublabel = if enabled {
                    format!(
                        "{} · {}",
                        lang.text(Message::VirtualMicrophone),
                        lang.text(Message::RouteEnabled)
                    )
                } else if selected {
                    format!(
                        "{} · {}",
                        lang.text(Message::VirtualMicrophone),
                        lang.text(Message::RouteDisabled)
                    )
                } else {
                    lang.text(Message::VirtualMicrophone).to_string()
                };
                items.push(output_route_item_card(
                    format!("stage-route-vmic-{idx}"),
                    dev.name,
                    sublabel,
                    if enabled {
                        Icon::MicrophoneFill
                    } else {
                        Icon::Microphone
                    },
                    selected,
                    enabled,
                    false,
                    theme.cyan_400,
                    theme.cyan_tint_bg,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        if !this.ui.master_output_device_ids.contains(&dev_id_card) {
                            this.audio
                                .select_local_output_device(dev_id_card.clone(), &mut this.ui);
                        } else if !this.ui.is_local_output_enabled(&dev_id_card) {
                            this.audio
                                .deselect_local_output_device(&dev_id_card, &mut this.ui);
                        }
                        cx.notify();
                    }),
                    cx.listener(move |this, _, _, cx| {
                        let next = !this.ui.is_local_output_enabled(&dev_id_toggle);
                        this.audio.set_local_output_device_enabled(
                            dev_id_toggle.clone(),
                            next,
                            &mut this.ui,
                        );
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
                let selected = self.ui.master_output_device_ids.contains(&dev.id);
                let enabled = self.ui.is_local_output_enabled(&dev.id);
                if active_filter == OutputRoutesFilter::Selected && !selected {
                    continue;
                }
                let dev_id_card = dev.id.clone();
                let dev_id_toggle = dev.id.clone();
                let is_hp = is_headphone_device(&dev.name);
                let kind_label = if is_hp {
                    lang.text(Message::LocalHeadphones)
                } else {
                    lang.text(Message::LocalSpeakers)
                };
                let default_tag = if dev.is_default {
                    lang.text(Message::DefaultSuffix)
                } else {
                    ""
                };
                let sublabel = if enabled {
                    format!(
                        "{kind_label}{default_tag} · {}",
                        lang.text(Message::RouteEnabled)
                    )
                } else if selected {
                    format!(
                        "{kind_label}{default_tag} · {}",
                        lang.text(Message::RouteDisabled)
                    )
                } else {
                    format!("{kind_label}{default_tag}")
                };
                let icon = match (is_hp, enabled) {
                    (true, true) => Icon::HeadphonesFill,
                    (true, false) => Icon::Headphones,
                    (false, true) => Icon::SpeakerHighFill,
                    (false, false) => Icon::SpeakerHigh,
                };
                items.push(output_route_item_card(
                    format!("stage-route-local-{idx}"),
                    dev.name,
                    sublabel,
                    icon,
                    selected,
                    enabled,
                    false,
                    theme.emerald_400,
                    theme.emerald_tint_bg,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        if !this.ui.master_output_device_ids.contains(&dev_id_card) {
                            this.audio
                                .select_local_output_device(dev_id_card.clone(), &mut this.ui);
                        } else if !this.ui.is_local_output_enabled(&dev_id_card) {
                            this.audio
                                .deselect_local_output_device(&dev_id_card, &mut this.ui);
                        }
                        cx.notify();
                    }),
                    cx.listener(move |this, _, _, cx| {
                        let next = !this.ui.is_local_output_enabled(&dev_id_toggle);
                        this.audio.set_local_output_device_enabled(
                            dev_id_toggle.clone(),
                            next,
                            &mut this.ui,
                        );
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
                let selected = self.ui.is_streaming_to(&dev.id);
                let enabled = self.ui.is_remote_output_enabled(&dev.id);
                if active_filter == OutputRoutesFilter::Selected && !selected {
                    continue;
                }
                let offline = !dev.is_online && !selected;
                let is_live = enabled && self.ui.master_bus.remote_enabled;
                let dev_id_card = dev.id.clone();
                let dev_addr_card = dev.address.clone();
                let dev_id_toggle = dev.id.clone();
                let dev_addr_toggle = dev.address.clone();
                let sublabel = if offline {
                    format!(
                        "{} · {} · {}",
                        lang.text(Message::OutputTrack),
                        lang.display_label(&dev.transport_badge),
                        lang.text(Message::Offline)
                    )
                } else if is_live {
                    format!(
                        "{} · {} · {}",
                        lang.text(Message::OutputTrack),
                        lang.text(Message::StreamingLive),
                        lang.display_label(&dev.transport_badge)
                    )
                } else if enabled {
                    format!(
                        "{} · {} · {}",
                        lang.text(Message::OutputTrack),
                        lang.text(Message::ReadyToStream),
                        lang.display_label(&dev.transport_badge)
                    )
                } else if selected {
                    format!(
                        "{} · {} · {}",
                        lang.text(Message::OutputTrack),
                        lang.text(Message::RouteDisabled),
                        lang.display_label(&dev.transport_badge)
                    )
                } else {
                    format!(
                        "{} · {}",
                        lang.text(Message::OutputTrack),
                        lang.display_label(&dev.transport_badge)
                    )
                };
                let resolved_icon = icons::for_device_icon(self.ui.resolved_device_icon(
                    &dev_id_card,
                    dev.device_kind,
                    &dev.name,
                ));
                items.push(output_route_item_card(
                    format!("stage-route-peer-{idx}"),
                    dev.name,
                    sublabel,
                    resolved_icon,
                    selected,
                    enabled,
                    offline,
                    theme.blue_400,
                    theme.blue_tint_bg,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        if !this.audio.is_sending_to(&dev_id_card) {
                            if let Ok(addr) = dev_addr_card.parse() {
                                this.audio
                                    .start_sending_to(&dev_id_card, addr, &mut this.ui);
                            }
                        } else if !this.ui.is_remote_output_enabled(&dev_id_card) {
                            this.audio
                                .deselect_remote_output_route(&dev_id_card, &mut this.ui);
                        }
                        cx.notify();
                    }),
                    cx.listener(move |this, _, _, cx| {
                        let next = !this.ui.is_remote_output_enabled(&dev_id_toggle);
                        if let Ok(addr) = dev_addr_toggle.parse() {
                            this.audio.set_remote_output_route_enabled(
                                &dev_id_toggle,
                                addr,
                                next,
                                &mut this.ui,
                            );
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
                    .reading_order(lang)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_1p5()
                            .child(icons::render(Icon::Broadcast, 14.0, theme.cyan_400))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::OutputRoutes)),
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
                            .reading_order(lang)
                            .items_center()
                            .gap_1()
                            .when(
                                enabled_total > 0 || active_total > 0 || has_saved_resume,
                                |row| {
                                    let is_pause = enabled_total > 0;
                                    row.child(
                                        Button::icon_only(
                                            "stage-routes-pause-all",
                                            if is_pause {
                                                Icon::PauseFill
                                            } else {
                                                Icon::PlayFill
                                            },
                                            if is_pause {
                                                lang.text(Message::PauseAllOutputs)
                                            } else {
                                                lang.text(Message::RestoreOutputs)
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
                                                lang.text(Message::PauseAllOutputRoutes)
                                            } else {
                                                lang.text(Message::RestoreOutputRoutes)
                                            },
                                            if is_pause {
                                                lang.active_outputs(enabled_total)
                                            } else {
                                                lang.text(Message::AllOutputsPaused).into()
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
                                                                .is_local_output_enabled(&d.id)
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
                                                                .is_local_output_enabled(&d.id)
                                                    })
                                                    .map(|d| d.id.clone())
                                                    .collect();
                                                this.last_remote_stream_ids = this
                                                    .ui
                                                    .enabled_remote_output_device_ids
                                                    .iter()
                                                    .cloned()
                                                    .collect();
                                                let local_to_disable: Vec<String> = this
                                                    .ui
                                                    .enabled_local_output_device_ids
                                                    .iter()
                                                    .cloned()
                                                    .collect();
                                                for id in local_to_disable {
                                                    this.audio.set_local_output_device_enabled(
                                                        id,
                                                        false,
                                                        &mut this.ui,
                                                    );
                                                }
                                                let remote_to_disable: Vec<(String, String)> = this
                                                    .ui
                                                    .enabled_remote_output_device_ids
                                                    .iter()
                                                    .filter_map(|id| {
                                                        this.devices
                                                            .iter()
                                                            .find(|d| &d.id == id)
                                                            .map(|d| {
                                                                (d.id.clone(), d.address.clone())
                                                            })
                                                    })
                                                    .collect();
                                                for (dev_id, addr_str) in remote_to_disable {
                                                    if let Ok(addr) = addr_str.parse() {
                                                        this.audio.set_remote_output_route_enabled(
                                                            &dev_id,
                                                            addr,
                                                            false,
                                                            &mut this.ui,
                                                        );
                                                    }
                                                }
                                            } else {
                                                let local_ids: Vec<String> = if !this
                                                    .last_virtual_mic_ids
                                                    .is_empty()
                                                    || !this.last_local_speaker_ids.is_empty()
                                                {
                                                    this.last_virtual_mic_ids
                                                        .iter()
                                                        .chain(this.last_local_speaker_ids.iter())
                                                        .filter(|id| {
                                                            this.ui
                                                                .output_devices
                                                                .iter()
                                                                .any(|d| &d.id == *id)
                                                        })
                                                        .cloned()
                                                        .collect()
                                                } else {
                                                    this.ui.master_output_device_ids.clone()
                                                };
                                                for id in local_ids {
                                                    this.audio.set_local_output_device_enabled(
                                                        id,
                                                        true,
                                                        &mut this.ui,
                                                    );
                                                }
                                                let remote_ids: Vec<String> =
                                                    if !this.last_remote_stream_ids.is_empty() {
                                                        this.last_remote_stream_ids.clone()
                                                    } else {
                                                        this.ui.audio_streaming_target_ids.clone()
                                                    };
                                                let remote_targets: Vec<(String, String)> =
                                                    remote_ids
                                                        .iter()
                                                        .filter_map(|id| {
                                                            this.devices
                                                                .iter()
                                                                .find(|d| {
                                                                    &d.id == id && d.is_online
                                                                })
                                                                .map(|d| {
                                                                    (
                                                                        d.id.clone(),
                                                                        d.address.clone(),
                                                                    )
                                                                })
                                                        })
                                                        .collect();
                                                for (dev_id, addr_str) in remote_targets {
                                                    if let Ok(addr) = addr_str.parse() {
                                                        this.audio.set_remote_output_route_enabled(
                                                            &dev_id,
                                                            addr,
                                                            true,
                                                            &mut this.ui,
                                                        );
                                                    }
                                                }
                                            }
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    )
                                },
                            )
                            .child(
                                Button::icon_only(
                                    "stage-routes-refresh",
                                    Icon::Refresh,
                                    lang.text(Message::RefreshOutputs),
                                )
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs)
                                .tooltip(Tooltip::text(lang.text(Message::RefreshAudioOutputs)))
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
                        .reading_order(lang)
                        .items_center()
                        .gap(px(2.0))
                        .child(route_filter_segment(
                            "route-filter-selected",
                            lang.text(Message::SelectedOutputRoutes),
                            None,
                            Some(lang.text(Message::Selected)),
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
                            lang.text(Message::VirtualMicrophone),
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
                            lang.text(Message::LocalSpeakersHeadphones),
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
                            lang.text(Message::PairedDeviceStreams),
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
                                if active_filter == OutputRoutesFilter::VirtualMic {
                                    col.child(
                                        div()
                                            .p_3()
                                            .rounded(px(radius::LG))
                                            .bg(theme.surface_raised)
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .size(px(32.0))
                                                    .rounded(px(radius::LG))
                                                    .bg(theme.cyan_tint_bg)
                                                    .flex()
                                                    .reading_order(lang)
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icons::render(
                                                        Icon::MicrophoneFill,
                                                        16.0,
                                                        theme.cyan_400,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::XS))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_white)
                                                    .text_center()
                                                    .child(lang.text(Message::NoVirtualAudioDevice)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.text_muted)
                                                    .text_center()
                                                    .child(lang.text(Message::VbCableMixHint)),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1p5()
                                                    .child(
                                                        Button::new(
                                                            "route-vmic-download-vbcable",
                                                            "下载 VB-Cable",
                                                        )
                                                        .variant(ButtonVariant::Primary)
                                                        .size(ButtonSize::Xs)
                                                        .full_width(true)
                                                        .on_click(cx.listener(|_, _, _, cx| {
                                                            cx.open_url(
                                                                crate::view_model::VBCABLE_DOWNLOAD_URL,
                                                            );
                                                        }))
                                                        .render(theme),
                                                    )
                                                    .child(
                                                        Button::new(
                                                            "route-vmic-reprobe-vbcable",
                                                            "已安装，重新检测",
                                                        )
                                                        .icon(Icon::Refresh)
                                                        .variant(ButtonVariant::Secondary)
                                                        .size(ButtonSize::Xs)
                                                        .full_width(true)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.refresh_output_devices_async(cx);
                                                            cx.notify();
                                                        }))
                                                        .render(theme),
                                                    ),
                                            ),
                                    )
                                } else {
                                    col.child(
                                        div()
                                            .p_3()
                                            .rounded(px(radius::LG))
                                            .bg(theme.surface_raised)
                                            .text_size(px(typography::XXS))
                                            .text_color(theme.text_muted)
                                            .text_center()
                                            .child(if active_filter == OutputRoutesFilter::Selected {
                                                lang.text(Message::NoActiveOutputRoutes)
                                            } else {
                                                lang.text(Message::NoOutputDevices)
                                            }),
                                    )
                                }
                            })
                            .children(items),
                    ),
            )
    }

    /// Compact quick-toggle audio output port icons (reserved for compact toolbar modes).
    #[allow(dead_code, reason = "retained for optional compact toolbar layout")]
    fn render_quick_output_port_dock(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let lang = self.ui.language;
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
            0 => lang.text(Message::QuickEnableHint).to_string(),
            1 => lang.quick_enabled_one(active_vmic_names[0]),
            n => lang.quick_enabled_many(n),
        };
        let spk_tip_status = match active_spk_names.len() {
            0 => lang.text(Message::QuickEnableHint).to_string(),
            1 => lang.quick_enabled_one(active_spk_names[0]),
            n => lang.quick_enabled_many(n),
        };
        let peer_tip_status = match active_peer_names.len() {
            0 => lang.text(Message::QuickStreamHint).to_string(),
            1 => lang.quick_streaming_one(active_peer_names[0]),
            n => lang.quick_streaming_many(n),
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
            .reading_order(lang)
            .items_center()
            .gap(px(2.0))
            // 1. Virtual Microphone quick port
            .child(quick_output_port_icon(
                "quick-port-virtual-mic",
                lang.text(Message::VirtualMicOutput),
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
                    lang.text(Message::VirtualMicrophone),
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
                lang.text(Message::LocalSpeakerOutput),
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
                    lang.text(Message::LocalSpeakersHeadphones),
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
                lang.text(Message::PairedDeviceStreams),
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
                    lang.text(Message::PairedDeviceStreams),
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
        let lang = self.ui.language;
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

        let unadded_sources: Vec<(String, String, bool)> = self
            .ui
            .audio_sources
            .iter()
            .filter(|src| {
                src.kind == AudioSourceKind::PhoneMicrophone && !self.ui.has_track(&src.source_id)
            })
            .map(|src| {
                let is_online = self
                    .devices
                    .iter()
                    .find(|d| d.audio_source_id == src.source_id)
                    .map(|d| d.is_online)
                    .unwrap_or(true);
                (src.source_id.clone(), src.device_name.clone(), is_online)
            })
            .collect();
        let unadded_apps: Vec<(u32, String)> = self
            .ui
            .capturable_apps
            .iter()
            .filter(|app| !self.ui.is_app_capture_selected(app.pid))
            .map(|app| (app.pid, app.app_name.clone()))
            .collect();
        let has_unadded_devices = !unadded_sources.is_empty();
        let has_unadded_apps = !unadded_apps.is_empty();

        // Snapshot current tab's tracks for ordering & removal inside the popover.
        let active_track_rows: Vec<(String, String, bool)> = visible_tracks
            .iter()
            .map(|t| {
                let is_online = if t.kind == AudioSourceKind::PhoneMicrophone {
                    self.devices
                        .iter()
                        .find(|d| d.audio_source_id == t.source_id)
                        .map(|d| d.is_online)
                        .unwrap_or(true)
                } else {
                    true
                };
                (t.source_id.clone(), t.device_name.clone(), is_online)
            })
            .collect();
        let active_track_total = active_track_rows.len();

        let add_track_popover = Popover::new("add-track-popover")
            .language(lang)
            .title(lang.text(Message::ChooseMixSource))
            .placement(PopoverPlacement::BottomEnd)
            .width(292.0)
            .on_close(cx.listener(|this, _, _, cx| {
                this.ui.show_add_track_popover = false;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    // 1. Existing tracks in active tab: reorder (↑/↓) + remove
                    .when(active_track_total > 0, |col| {
                        col.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .px_1()
                                        .flex()
                                        .reading_order(lang)
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(typography::MICRO))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_muted)
                                        .whitespace_nowrap()
                                        .child(format!(
                                            "{} ({active_track_total})",
                                            lang.text(Message::AddedToMix)
                                        ))
                                        .child(lang.text(Message::SortRemove)),
                                )
                                .children(active_track_rows.into_iter().enumerate().map(
                                    |(idx, (source_id, name, is_online))| {
                                        let id_up = source_id.clone();
                                        let id_down = source_id.clone();
                                        let id_remove = source_id.clone();
                                        let is_first = idx == 0;
                                        let is_last = idx + 1 >= active_track_total;
                                        div()
                                            .w_full()
                                            .px(px(8.0))
                                            .py(px(5.0))
                                            .rounded(px(radius::LG))
                                            .bg(theme.surface_base)
                                            .flex()
                                            .reading_order(lang)
                                            .items_center()
                                            .justify_between()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .flex()
                                                    .reading_order(lang)
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .w(px(14.0))
                                                            .flex_shrink_0()
                                                            .font_family(typography::FONT_MONO)
                                                            .text_size(px(typography::MICRO))
                                                            .text_color(theme.text_dim)
                                                            .whitespace_nowrap()
                                                            .child(format!("{}", idx + 1)),
                                                    )
                                                    .child(
                                                        div()
                                                            .size(px(6.0))
                                                            .flex_shrink_0()
                                                            .rounded(px(radius::FULL))
                                                            .bg(if is_online {
                                                                theme.emerald_400
                                                            } else {
                                                                theme.text_dim
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .text_size(px(typography::XS))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(if is_online {
                                                                theme.text_primary
                                                            } else {
                                                                theme.text_muted
                                                            })
                                                            .whitespace_nowrap()
                                                            .truncate()
                                                            .child(name),
                                                    )
                                                    .when(!is_online, |row| {
                                                        row.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px(px(5.0))
                                                                .py(px(1.0))
                                                                .rounded(px(radius::SM))
                                                                .bg(theme.surface_control)
                                                                .text_size(px(typography::MICRO))
                                                                .text_color(theme.text_muted)
                                                                .whitespace_nowrap()
                                                                .child(lang.text(Message::Offline)),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .reading_order(lang)
                                                    .items_center()
                                                    .gap(px(2.0))
                                                    .child(
                                                        Button::icon_only(
                                                            format!("popover-up-{source_id}"),
                                                            Icon::PlayFill,
                                                            "前移",
                                                        )
                                                        .icon_rotation(-std::f32::consts::FRAC_PI_2)
                                                        .variant(ButtonVariant::Ghost)
                                                        .size(ButtonSize::Xs)
                                                        .disabled(is_first)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.ui
                                                                    .move_track_order(&id_up, -1);
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .render(theme),
                                                    )
                                                    .child(
                                                        Button::icon_only(
                                                            format!("popover-down-{source_id}"),
                                                            Icon::PlayFill,
                                                            "后移",
                                                        )
                                                        .icon_rotation(std::f32::consts::FRAC_PI_2)
                                                        .variant(ButtonVariant::Ghost)
                                                        .size(ButtonSize::Xs)
                                                        .disabled(is_last)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.ui
                                                                    .move_track_order(&id_down, 1);
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .render(theme),
                                                    )
                                                    .child(
                                                        Button::icon_only(
                                                            format!("popover-rm-{source_id}"),
                                                            Icon::Close,
                                                            "移出混音台",
                                                        )
                                                        .variant(ButtonVariant::Ghost)
                                                        .size(ButtonSize::Xs)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if let Some(peer_id) =
                                                                    id_remove.strip_suffix("-mic")
                                                                {
                                                                    let addr = this
                                                                        .devices
                                                                        .iter()
                                                                        .find(|d| d.id == peer_id)
                                                                        .and_then(|d| {
                                                                            d.address.parse().ok()
                                                                        });
                                                                    this.audio
                                                                        .disable_device_input_track(
                                                                            peer_id,
                                                                            addr,
                                                                            &mut this.ui,
                                                                        );
                                                                } else if let Some(pid_str) =
                                                                    id_remove.strip_prefix("app-")
                                                                    && let Ok(pid) =
                                                                        pid_str.parse::<u32>()
                                                                {
                                                                    let app_name = this
                                                                        .ui
                                                                        .track(&id_remove)
                                                                        .map(|t| {
                                                                            t.device_name.clone()
                                                                        })
                                                                        .unwrap_or_default();
                                                                    this.audio.toggle_capture_app(
                                                                        pid,
                                                                        app_name,
                                                                        &mut this.ui,
                                                                    );
                                                                } else {
                                                                    this.ui.remove_audio_track(
                                                                        &id_remove,
                                                                    );
                                                                }
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .render(theme),
                                                    ),
                                            )
                                    },
                                )),
                        )
                    })
                    // 2. Available sources to add
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .px_1()
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_muted)
                                    .whitespace_nowrap()
                                    .child(lang.text(Message::AvailableSources)),
                            )
                            .child(match active_tab {
                                MixerTab::Devices => div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .when(!has_unadded_devices, |col| {
                                        col.child(
                                            div()
                                                .px_2()
                                                .py_2()
                                                .rounded(px(radius::LG))
                                                .bg(theme.surface_base)
                                                .text_size(px(typography::XXS))
                                                .text_color(theme.text_muted)
                                                .text_center()
                                                .whitespace_nowrap()
                                                .child(if active_track_total > 0 {
                                                    "全部已配对设备均在混音台内"
                                                } else {
                                                    lang.text(Message::NoPairedDevices)
                                                }),
                                        )
                                    })
                                    .children(unadded_sources.into_iter().map(
                                        |(source_id, name, is_online)| {
                                            let id_click = source_id.clone();
                                            let label = if is_online {
                                                name
                                            } else {
                                                format!("{name} · 离线")
                                            };
                                            Button::new(format!("popover-add-{source_id}"), label)
                                                .icon(Icon::Close)
                                                .icon_rotation(std::f32::consts::FRAC_PI_4)
                                                .variant(ButtonVariant::Secondary)
                                                .size(ButtonSize::Sm)
                                                .full_width(true)
                                                .disabled(!is_online)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(peer_id) =
                                                        id_click.strip_suffix("-mic")
                                                    {
                                                        let addr = this
                                                            .devices
                                                            .iter()
                                                            .find(|d| d.id == peer_id)
                                                            .and_then(|d| d.address.parse().ok());
                                                        this.audio.enable_device_input_track(
                                                            peer_id,
                                                            addr,
                                                            &mut this.ui,
                                                        );
                                                    } else {
                                                        this.ui.add_audio_source_by_id(&id_click);
                                                    }
                                                    cx.notify();
                                                }))
                                                .render(theme)
                                        },
                                    )),
                                MixerTab::Apps => div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .when(!has_unadded_apps, |col| {
                                        col.child(
                                            div()
                                                .px_2()
                                                .py_2()
                                                .rounded(px(radius::LG))
                                                .bg(theme.surface_base)
                                                .text_size(px(typography::XXS))
                                                .text_color(theme.text_muted)
                                                .text_center()
                                                .whitespace_nowrap()
                                                .child(lang.text(Message::NoMediaApps)),
                                        )
                                    })
                                    .children(unadded_apps.into_iter().map(|(pid, app_name)| {
                                        let name_click = app_name.clone();
                                        Button::new(format!("popover-add-app-{pid}"), app_name)
                                            .icon(Icon::Close)
                                            .icon_rotation(std::f32::consts::FRAC_PI_4)
                                            .variant(ButtonVariant::Secondary)
                                            .size(ButtonSize::Sm)
                                            .full_width(true)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.audio.toggle_capture_app(
                                                    pid,
                                                    name_click.clone(),
                                                    &mut this.ui,
                                                );
                                                cx.notify();
                                            }))
                                            .render(theme)
                                    })),
                            }),
                    ),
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
                    .reading_order(lang)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .child(icons::render(
                                Icon::SlidersHorizontal,
                                14.0,
                                theme.emerald_400,
                            ))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::AudioMixer)),
                            )
                            .child(
                                div().w(px(210.0)).child(
                                    ButtonGroup::new(
                                        "mixer-tab-group",
                                        lang.text(Message::MixerSourceTabs),
                                    )
                                    .language(self.ui.language)
                                    .surface_active_style()
                                    .animated_selection()
                                    .item(
                                        ButtonGroupItem::new(
                                            "mixer-tab-devices",
                                            format!(
                                                "{} ({device_count})",
                                                lang.text(Message::DeviceAudio)
                                            ),
                                        )
                                        .active(active_tab == MixerTab::Devices)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.ui.active_mixer_tab = MixerTab::Devices;
                                                this.ui.show_add_track_popover = false;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .item(
                                        ButtonGroupItem::new(
                                            "mixer-tab-apps",
                                            format!(
                                                "{} ({app_count})",
                                                lang.text(Message::AppMusic)
                                            ),
                                        )
                                        .active(active_tab == MixerTab::Apps)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.ui.active_mixer_tab = MixerTab::Apps;
                                                this.ui.show_add_track_popover = false;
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
                                            .child(lang.text(Message::SoloMode)),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .relative()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        Button::icon_only(
                                            "mixer-quick-add",
                                            Icon::Close,
                                            lang.text(Message::AddSourceTrack),
                                        )
                                        .icon_rotation(std::f32::consts::FRAC_PI_4)
                                        .variant(if self.ui.show_add_track_popover {
                                            ButtonVariant::Selected
                                        } else {
                                            ButtonVariant::Tinted
                                        })
                                        .size(ButtonSize::Xs)
                                        .tooltip(Tooltip::text(lang.text(Message::AddSourceTrack)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let opening = !this.ui.show_add_track_popover;
                                            this.ui.show_add_track_popover = opening;
                                            if opening && this.ui.active_mixer_tab == MixerTab::Apps
                                            {
                                                this.refresh_capturable_apps_async(cx);
                                            }
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    )
                                    .when(self.ui.show_add_track_popover, |anchor| {
                                        anchor.child(add_track_popover.render(theme))
                                    }),
                            )
                            .child({
                                let video_live = self.ui.video_telemetry.active;
                                let is_pip = self.ui.video_presentation_mode
                                    == relay_core::video::VideoPresentationMode::Pip;
                                Button::icon_only(
                                    "toggle-video-stage-btn",
                                    Icon::SquaresFour,
                                    if is_pip {
                                        lang.text(Message::CloseVideo)
                                    } else {
                                        lang.text(Message::InspectVideo)
                                    },
                                )
                                .variant(if is_pip {
                                    ButtonVariant::Selected
                                } else if video_live {
                                    ButtonVariant::SuccessTinted
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .size(ButtonSize::Xs)
                                .tooltip(Tooltip::state(
                                    lang.text(Message::FloatingVideoInspection),
                                    if is_pip {
                                        lang.text(Message::PreviewRelease)
                                    } else if video_live {
                                        lang.text(Message::VirtualCameraForwarding)
                                    } else {
                                        lang.text(Message::VideoHidden)
                                    },
                                    if is_pip || video_live {
                                        TooltipTone::Success
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let next = if this.ui.video_presentation_mode
                                        == relay_core::video::VideoPresentationMode::Pip
                                    {
                                        relay_core::video::VideoPresentationMode::Hidden
                                    } else {
                                        relay_core::video::VideoPresentationMode::Pip
                                    };
                                    this.set_video_presentation_mode(next, cx);
                                    cx.notify();
                                }))
                                .render(theme)
                            })
                            .child({
                                let video_live = self.ui.video_telemetry.active;
                                let is_standalone = self.ui.video_presentation_mode
                                    == relay_core::video::VideoPresentationMode::StandaloneWindow;
                                Button::icon_only(
                                    "toggle-standalone-cast-btn",
                                    if is_standalone {
                                        Icon::MonitorPlayFill
                                    } else {
                                        Icon::MonitorPlay
                                    },
                                    "独立大窗投屏",
                                )
                                .variant(if is_standalone {
                                    ButtonVariant::Selected
                                } else if video_live {
                                    ButtonVariant::SuccessTinted
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .size(ButtonSize::Xs)
                                .tooltip(Tooltip::state(
                                    "独立大窗投屏",
                                    if is_standalone {
                                        "点击关闭独立投屏窗口（虚拟摄像头保持运行）"
                                    } else {
                                        "在独立大窗口中播放投屏画面"
                                    },
                                    if is_standalone || video_live {
                                        TooltipTone::Success
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let next = if this.ui.video_presentation_mode
                                        == relay_core::video::VideoPresentationMode::StandaloneWindow
                                    {
                                        relay_core::video::VideoPresentationMode::Hidden
                                    } else {
                                        relay_core::video::VideoPresentationMode::StandaloneWindow
                                    };
                                    this.set_video_presentation_mode(next, cx);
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
                                lang.text(Message::NoDeviceTracks),
                                lang.text(Message::NoDeviceTracksHint),
                            ),
                            MixerTab::Apps => (
                                lang.text(Message::NoAppTracks),
                                lang.text(Message::NoAppTracksHint),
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
        let lang = self.ui.language;
        let selected = matches!(&self.ui.inspector_target, InspectorTarget::Track(id) if id == &track.source_id);
        let (lvl_l, lvl_r) = self.ui.effective_track_levels(track);
        let peak_level = lvl_l.max(lvl_r);
        let id_select = track.source_id.clone();
        let id_mute = track.source_id.clone();
        let id_solo = track.source_id.clone();
        let id_mon = track.source_id.clone();
        let id_gain_drag = track.source_id.clone();
        let fader_bounds = Rc::new(Cell::new(None));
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
        let matched_device = self
            .devices
            .iter()
            .find(|d| d.audio_source_id == track.source_id);
        let is_device_offline = matched_device.is_some_and(|d| !d.is_online);
        let device_icon = matched_device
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
            .bg(if is_device_offline || track.muted {
                theme.surface_muted
            } else if selected {
                theme.surface_selected
            } else {
                theme.surface_raised
            })
            .when(!track.muted && !is_device_offline, |card| {
                card.shadow(if selected {
                    theme.shadow_card_selected()
                } else {
                    theme.shadow_card()
                })
            })
            .when(!selected && !track.muted && !is_device_offline, |card| {
                card.hover(move |style| style.bg(theme.surface_card_hover))
            })
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            .when(!is_device_offline, |card| {
                card.cursor_pointer()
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
            })
            // Header: Device icon + name (synced 1:1 with software music strip; hover reveals remove button cleanly)
            .child(
                div()
                    .w_full()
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
                            .aria_label(
                                lang.volume_label(
                                    Message::TrackVolume,
                                    &format!("{}%", track.gain),
                                ),
                            )
                            .h_full()
                            .w(px(36.0))
                            .flex_shrink_0()
                            .flex()
                            .justify_center()
                            .cursor_ns_resize()
                            .child(fader_bounds_probe(Rc::clone(&fader_bounds)))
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
                                    if let Some(bounds) = fader_bounds.get() {
                                        let start_gain = this
                                            .ui
                                            .track(&id_gain_drag)
                                            .map(|t| t.gain)
                                            .unwrap_or(100);
                                        this.active_fader_drag = Some(fader_drag(
                                            FaderTarget::Track(id_gain_drag.clone()),
                                            bounds,
                                            f32::from(event.position.y),
                                            start_gain,
                                        ));
                                    }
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
                                    lang.display_label("本地"),
                                )
                                .aria_label(lang.text(Message::LocalMixRouteAction))
                                .variant(if local_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    lang.text(Message::LocalMixRoute),
                                    if local_on {
                                        lang.text(Message::Enabled)
                                    } else {
                                        lang.text(Message::Disabled)
                                    },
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
                                    lang.display_label("远端"),
                                )
                                .aria_label(lang.text(Message::RemoteDeviceRouteAction))
                                .variant(if remote_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    lang.text(Message::RemoteDeviceRoute),
                                    if remote_on {
                                        lang.text(Message::Enabled)
                                    } else {
                                        lang.text(Message::Disabled)
                                    },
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
                                    .aria_label(if track.muted {
                                        lang.text(Message::UnmuteTrack)
                                    } else {
                                        lang.text(Message::MuteTrack)
                                    })
                                    .variant(if track.muted {
                                        ButtonVariant::Danger
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .size(ButtonSize::Xs)
                                    .full_width(true)
                                    .tooltip(Tooltip::text(if track.muted {
                                        lang.text(Message::Unmute)
                                    } else {
                                        lang.text(Message::MuteTrackShort)
                                    }))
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
                                    .aria_label(lang.text(Message::SoloTrack))
                                    .variant(if track.solo {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .size(ButtonSize::Xs)
                                    .full_width(true)
                                    .tooltip(Tooltip::state(
                                        lang.text(Message::TrackSolo),
                                        if track.solo {
                                            lang.text(Message::Soloing)
                                        } else {
                                            lang.text(Message::NotEnabled)
                                        },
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
                                Button::new(
                                    format!("track-mon-{}", track.source_id),
                                    lang.text(Message::Monitor),
                                )
                                .aria_label(lang.text(Message::MonitorTrack))
                                .variant(if track.monitoring {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    lang.text(Message::LocalMonitor),
                                    if track.monitoring {
                                        lang.text(Message::Monitoring)
                                    } else {
                                        lang.text(Message::Disabled)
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
            // Grey disabled veil when the device is offline, blocking all strip interactions.
            .when(is_device_offline, |card| {
                let veil_bg = if theme.is_light {
                    gpui::rgba(0xD2DBE0C8)
                } else {
                    gpui::rgba(0x0B111EC2)
                };
                card.child(
                    div()
                        .id(format!("mixer-offline-veil-{}", track.source_id))
                        .occlude()
                        .absolute()
                        .inset_0()
                        .rounded(px(radius::XL))
                        .bg(veil_bg)
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(radius::FULL))
                                .bg(theme.surface_raised)
                                .shadow(theme.shadow_control())
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(typography::XXS))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_muted)
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .size(px(6.0))
                                        .rounded(px(radius::FULL))
                                        .bg(theme.text_dim),
                                )
                                .child(lang.text(Message::Offline)),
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
        let lang = self.ui.language;
        let selected = matches!(&self.ui.inspector_target, InspectorTarget::Track(id) if id == &track.source_id);
        let (lvl_l, lvl_r) = self.ui.effective_track_levels(track);
        let peak_level = lvl_l.max(lvl_r);
        let native_icon = track
            .source_id
            .strip_prefix("app-")
            .and_then(|s| s.parse::<u32>().ok())
            .and_then(|pid| self.audio.native_icon_for_pid(pid));

        let id_select = track.source_id.clone();
        let id_gain_drag = track.source_id.clone();
        let id_mute = track.source_id.clone();
        let fader_bounds = Rc::new(Cell::new(None));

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
                            .aria_label(lang.volume_label(Message::AppVolume, &volume_pct_text))
                            .h_full()
                            .w(px(36.0))
                            .flex_shrink_0()
                            .flex()
                            .justify_center()
                            .cursor_ns_resize()
                            .child(fader_bounds_probe(Rc::clone(&fader_bounds)))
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
                                    if let Some(bounds) = fader_bounds.get() {
                                        let start_gain = this
                                            .ui
                                            .track(&id_gain_drag)
                                            .map(|t| t.gain)
                                            .unwrap_or(100);
                                        this.active_fader_drag = Some(fader_drag(
                                            FaderTarget::Track(id_gain_drag.clone()),
                                            bounds,
                                            f32::from(event.position.y),
                                            start_gain,
                                        ));
                                    }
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
                                Button::new(
                                    format!("app-route-local-{}", track.source_id),
                                    lang.display_label("本地"),
                                )
                                .aria_label(lang.text(Message::LocalMixRouteAction))
                                .variant(if local_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    lang.text(Message::LocalMixRoute),
                                    if local_on {
                                        lang.text(Message::Enabled)
                                    } else {
                                        lang.text(Message::Disabled)
                                    },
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
                                    lang.display_label("远端"),
                                )
                                .aria_label(lang.text(Message::RemoteDeviceRouteAction))
                                .variant(if remote_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
                                .tooltip(Tooltip::state(
                                    lang.text(Message::RemoteDeviceRoute),
                                    if remote_on {
                                        lang.text(Message::Enabled)
                                    } else {
                                        lang.text(Message::Disabled)
                                    },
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
                            .child(
                                Button::new(
                                    format!("app-mute-{}", track.source_id),
                                    if track.muted {
                                        lang.text(Message::Muted)
                                    } else {
                                        lang.text(Message::Mute)
                                    },
                                )
                                .aria_label(if track.muted {
                                    lang.text(Message::Unmute)
                                } else {
                                    lang.text(Message::MuteApp)
                                })
                                .variant(if track.muted {
                                    ButtonVariant::Danger
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .size(ButtonSize::Xs)
                                .full_width(true)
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
    }

    fn render_master_bus_panel(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = self.ui.language;
        let (master_l, master_r) = self.ui.master_levels();
        let master_peak = master_l.max(master_r);
        let active_count = self.ui.active_virtual_mic_track_count();
        let fader_bounds = Rc::new(Cell::new(None));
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
                            .min_w_0()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .reading_order(lang)
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .flex_shrink_0()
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
                                            .text_center()
                                            .child(lang.text(Message::MasterOutput)),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .text_center()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child(format!(
                                        "{active_count} trk · {} kHz",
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
                                    .aria_label(
                                        lang.volume_label(Message::MasterVolume, &master_pct),
                                    )
                                    .h_full()
                                    .w(px(36.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_center()
                                    .cursor_ns_resize()
                                    .child(fader_bounds_probe(Rc::clone(&fader_bounds)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            if event.click_count >= 2 {
                                                this.ui.reset_master_gain();
                                                this.audio.sync_playback_controls(&this.ui);
                                                this.active_fader_drag = None;
                                                cx.notify();
                                                return;
                                            }
                                            if let Some(bounds) = fader_bounds.get() {
                                                this.active_fader_drag = Some(fader_drag(
                                                    FaderTarget::MasterBus,
                                                    bounds,
                                                    f32::from(event.position.y),
                                                    this.ui.master_bus.gain,
                                                ));
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .on_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, _, cx| {
                                            if let Some(delta) = key_delta_gain(event) {
                                                cx.stop_propagation();
                                                this.ui.nudge_master_gain(delta);
                                                this.audio.sync_playback_controls(&this.ui);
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
                                    .reading_order(lang)
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        Button::new(
                                            "master-route-local",
                                            lang.display_label("本地"),
                                        )
                                        .aria_label(lang.text(Message::LocalMasterSwitch))
                                        .variant(if local_out_on {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .size(ButtonSize::Xs)
                                        .full_width(true)
                                        .tooltip(Tooltip::state(
                                            lang.text(Message::LocalMaster),
                                            if local_out_on {
                                                lang.text(Message::Allowed)
                                            } else {
                                                lang.text(Message::Muted)
                                            },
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
                                        Button::new(
                                            "master-route-remote",
                                            lang.display_label("远端"),
                                        )
                                        .aria_label(lang.text(Message::RemoteMasterSwitch))
                                        .variant(if remote_out_on {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .size(ButtonSize::Xs)
                                        .full_width(true)
                                        .tooltip(Tooltip::state(
                                            lang.text(Message::RemoteMaster),
                                            if remote_out_on {
                                                lang.text(Message::StreamingLive)
                                            } else {
                                                lang.text(Message::ReadyToStream)
                                            },
                                            if remote_out_on {
                                                TooltipTone::Success
                                            } else {
                                                TooltipTone::Warning
                                            },
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let next = !this.ui.master_bus.remote_enabled;
                                            this.audio
                                                .set_remote_master_enabled(next, &mut this.ui);
                                            if this.ui.show_capture_source_popover {
                                                this.ui.show_capture_source_popover = false;
                                                this.ui.active_sidebar_tab =
                                                    crate::view_model::SidebarTab::AppSources;
                                                if this.ui.capturable_apps.is_empty() {
                                                    this.refresh_capturable_apps_async(cx);
                                                }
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
                                    .reading_order(lang)
                                    .items_center()
                                    .child(
                                        Button::new(
                                            "master-mute-btn",
                                            if self.ui.master_bus.muted {
                                                lang.text(Message::Muted)
                                            } else {
                                                lang.text(Message::Mute)
                                            },
                                        )
                                        .variant(if self.ui.master_bus.muted {
                                            ButtonVariant::Danger
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .size(ButtonSize::Xs)
                                        .full_width(true)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.master_bus.muted = !this.ui.master_bus.muted;
                                            this.audio.sync_playback_controls(&this.ui);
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

fn fader_bounds_probe(bounds: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(
        move |measured, _, _| bounds.set(Some(measured)),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

fn fader_drag(
    target: FaderTarget,
    bounds: Bounds<Pixels>,
    start_y: f32,
    start_gain: u8,
) -> ActiveFaderDrag {
    ActiveFaderDrag {
        target,
        travel_height: (bounds.size.height.as_f32() - 2.0 * FADER_TRAVEL_INSET_PX).max(1.0),
        start_y,
        start_gain,
        dragging: false,
    }
}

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
    selected: bool,
    enabled: bool,
    disabled: bool,
    active_fg: Rgba,
    active_tint_bg: Rgba,
    theme: Theme,
    on_card_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_toggle_enable: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let toggle_id = format!("{id}-toggle");
    let card_bg = if enabled {
        theme.emerald_tint_bg
    } else if selected {
        theme.surface_selected
    } else {
        theme.surface_raised
    };
    let icon_bg = if selected || enabled {
        active_tint_bg
    } else {
        theme.surface_control
    };
    let icon_color = if selected || enabled {
        active_fg
    } else if disabled {
        theme.text_dim
    } else {
        theme.text_secondary
    };
    // Clicking the card adds to Selected when unselected, or removes from Selected ONLY when
    // disabled; while enabled, the user must first turn off the trailing toggle button.
    let card_clickable = !disabled && (!selected || !enabled);

    div()
        .id(id)
        .role(Role::Button)
        .w_full()
        .px(px(8.0))
        .py(px(7.0))
        .rounded(px(radius::LG))
        .bg(card_bg)
        .when(card_clickable, |el| {
            el.cursor_pointer()
                .hover(move |style| style.bg(theme.surface_hover))
                .on_click(on_card_click)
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
                        .text_color(if enabled {
                            active_fg
                        } else if selected {
                            theme.text_secondary
                        } else {
                            theme.text_dim
                        })
                        .child(sublabel),
                ),
        )
        // Right: Independent enable/disable toggle button (does not remove from Selected)
        .child(
            div()
                .id(toggle_id)
                .role(Role::Button)
                .size(px(24.0))
                .flex_shrink_0()
                .rounded(px(radius::FULL))
                .bg(if enabled {
                    active_tint_bg
                } else {
                    theme.surface_control
                })
                .when(enabled, |el| el.shadow(theme.glow(active_fg, 6.0, 0.35)))
                .when(!disabled, |el| {
                    el.cursor_pointer()
                        .hover(move |s| {
                            s.bg(if enabled {
                                active_tint_bg
                            } else {
                                theme.surface_hover
                            })
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |ev, win, cx| {
                            cx.stop_propagation();
                            on_toggle_enable(ev, win, cx);
                        })
                })
                .flex()
                .items_center()
                .justify_center()
                .when(enabled, |el| {
                    el.child(icons::render(Icon::PauseFill, 11.0, active_fg))
                })
                .when(!enabled && !disabled, |el| {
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
        .when(text_label.is_none(), |button| {
            button.anchored_tooltip(Tooltip::text(tooltip_label), theme)
        })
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
        .anchored_tooltip(tooltip, theme)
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
