//! Standalone top-level GPUI casting window (`CastWindowView`).
//!
//! Renders the shared decoded video frame on an independent OS window (resizable, maximizable,
//! fullscreenable) with an auto-hiding floating control pill bar. Mutually exclusive with the
//! in-app floating PiP so GPUI only renders one preview surface while virtual camera fanout
//! continues independently in the background.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gpui::{
    Context, FontWeight, IntoElement, MouseButton, MouseMoveEvent, ObjectFit, RenderImage, Role,
    Window, WindowControlArea, div, img, prelude::*, rgba,
};
use relay_core::video::{CastScaleMode, VideoTelemetry};

use crate::{
    icons::{self, Icon},
    theme::{Theme, radius, sp as px, typography},
};

const CONTROLS_AUTO_HIDE_DELAY: Duration = Duration::from_millis(2_500);
const CAST_WINDOW_POLL_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CastWindowAction {
    DockToPip,
    Rotate90,
    ToggleFlipH,
    CycleScaleMode,
    ClosedByUser,
}

/// Shared synchronization mailbox between the main `DesktopView` and the standalone
/// `CastWindowView`. Never blocks any audio/video capture or decode threads.
pub struct CastWindowState {
    pub is_open: bool,
    pub theme: Theme,
    pub device_name: String,
    pub telemetry: VideoTelemetry,
    pub vcam_enabled: bool,
    pub scale_mode: CastScaleMode,
    pub rotation_deg: u16,
    pub flip_h: bool,
    pub frame_seq: u64,
    pub current_image: Option<Arc<RenderImage>>,
    pub pending_actions: Vec<CastWindowAction>,
}

impl Default for CastWindowState {
    fn default() -> Self {
        Self {
            is_open: false,
            theme: Theme::lanlink_dark(),
            device_name: String::new(),
            telemetry: VideoTelemetry::default(),
            vcam_enabled: true,
            scale_mode: CastScaleMode::Fit,
            rotation_deg: 0,
            flip_h: false,
            frame_seq: 0,
            current_image: None,
            pending_actions: Vec::new(),
        }
    }
}

impl CastWindowState {
    pub fn push_action(&mut self, action: CastWindowAction) {
        self.pending_actions.push(action);
    }

    pub fn drain_actions(&mut self) -> Vec<CastWindowAction> {
        std::mem::take(&mut self.pending_actions)
    }
}

pub struct CastWindowView {
    state: Arc<Mutex<CastWindowState>>,
    last_rendered_seq: u64,
    last_rendered_image: Option<Arc<RenderImage>>,
    last_pointer_activity: Instant,
    controls_visible: bool,
    last_click_at: Option<Instant>,
}

impl CastWindowView {
    pub fn new(
        state: Arc<Mutex<CastWindowState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state_for_loop = Arc::clone(&state);
        cx.spawn_in(window, async move |weak_view, cx| {
            loop {
                cx.background_executor()
                    .timer(CAST_WINDOW_POLL_INTERVAL)
                    .await;
                let keep_going = weak_view
                    .update_in(cx, |this, window, cx| {
                        let (should_stay_open, next_seq, next_image) = state_for_loop
                            .lock()
                            .map(|guard| {
                                (guard.is_open, guard.frame_seq, guard.current_image.clone())
                            })
                            .unwrap_or((false, 0, None));

                        if !should_stay_open {
                            if let Some(prev) = this.last_rendered_image.take() {
                                let _ = window.drop_image(prev);
                            }
                            window.remove_window();
                            return false;
                        }

                        let mut changed = false;
                        if next_seq != this.last_rendered_seq {
                            if let Some(prev) = this.last_rendered_image.take() {
                                let _ = window.drop_image(prev);
                            }
                            this.last_rendered_image = next_image;
                            this.last_rendered_seq = next_seq;
                            changed = true;
                        }

                        let should_show_controls =
                            this.last_pointer_activity.elapsed() < CONTROLS_AUTO_HIDE_DELAY;
                        if this.controls_visible != should_show_controls {
                            this.controls_visible = should_show_controls;
                            changed = true;
                        }

                        if changed {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);

                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        Self {
            state,
            last_rendered_seq: 0,
            last_rendered_image: None,
            last_pointer_activity: Instant::now(),
            controls_visible: true,
            last_click_at: None,
        }
    }

    fn emit_action(&self, action: CastWindowAction) {
        if let Ok(mut guard) = self.state.lock() {
            guard.push_action(action);
        }
    }
}

impl Drop for CastWindowView {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.lock()
            && guard.is_open
        {
            guard.is_open = false;
            guard.push_action(CastWindowAction::ClosedByUser);
        }
    }
}

impl Render for CastWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self
            .state
            .lock()
            .map(|g| {
                (
                    g.theme,
                    g.device_name.clone(),
                    g.telemetry.clone(),
                    g.vcam_enabled,
                    g.scale_mode,
                    g.rotation_deg,
                    g.flip_h,
                    g.current_image.clone(),
                )
            })
            .unwrap_or_else(|_| {
                (
                    Theme::lanlink_dark(),
                    String::new(),
                    VideoTelemetry::default(),
                    true,
                    CastScaleMode::Fit,
                    0,
                    false,
                    None,
                )
            });

        let (theme, device_name, telemetry, vcam_enabled, scale_mode, rotation_deg, flip_h, image) =
            snapshot;
        let is_fullscreen = window.is_fullscreen();
        let video_active = vcam_enabled && telemetry.active && image.is_some();
        let object_fit = match scale_mode {
            CastScaleMode::Fit => ObjectFit::Contain,
            CastScaleMode::Fill => ObjectFit::Cover,
            CastScaleMode::ActualSize => ObjectFit::None,
        };

        let studio_backdrop = rgba(0x090C12FF);
        let pill_bg = rgba(0x111827D8);
        let btn_bg = rgba(0x1E293BE6);
        let btn_hover = rgba(0x334155F0);

        let title_text = if device_name.is_empty() {
            "AirRelay 投屏".to_string()
        } else {
            device_name
        };
        let stats_text = if !vcam_enabled {
            "视频已暂停".to_string()
        } else if video_active {
            let mode = if telemetry.transport_mode.is_empty() {
                "TCP"
            } else {
                telemetry.transport_mode.as_str()
            };
            format!(
                "{}×{} · {} FPS · {mode}",
                telemetry.width, telemetry.height, telemetry.fps
            )
        } else {
            "等待投屏画面…".to_string()
        };

        let dot_color = if !vcam_enabled {
            theme.text_dim
        } else if video_active {
            theme.emerald_500
        } else {
            theme.amber_400
        };

        div()
            .id("standalone-cast-window")
            .relative()
            .size_full()
            .bg(studio_backdrop)
            .overflow_hidden()
            .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| {
                this.last_pointer_activity = Instant::now();
                if !this.controls_visible {
                    this.controls_visible = true;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.last_pointer_activity = Instant::now();
                    this.controls_visible = true;
                    let now = Instant::now();
                    let is_double = this
                        .last_click_at
                        .is_some_and(|prev| now.duration_since(prev) <= Duration::from_millis(320));
                    this.last_click_at = Some(now);
                    if is_double {
                        window.toggle_fullscreen();
                        this.last_click_at = None;
                    }
                    cx.notify();
                }),
            )
            // Full-bleed video canvas
            .when_some(image.filter(|_| vcam_enabled), |canvas, frame| {
                canvas.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(frame).size_full().object_fit(object_fit)),
                )
            })
            // Standby placeholder when no frames are arriving yet
            .when(!video_active, |canvas| {
                canvas.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(52.0))
                                .h(px(52.0))
                                .rounded(px(radius::XL))
                                .bg(rgba(0x1E293B88))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::render(
                                    Icon::MonitorPlayFill,
                                    26.0,
                                    theme.text_muted,
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_white)
                                .child(title_text.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_muted)
                                .child(stats_text.clone()),
                        ),
                )
            })
            // Auto-hiding top drag strip & window controls (hidden in idle viewing)
            .when(self.controls_visible, |canvas| {
                canvas.child(
                    div()
                        .id("cast-top-bar")
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(40.0))
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .window_control_area(WindowControlArea::Drag)
                        .child(
                            div()
                                .px_3()
                                .py(px(5.0))
                                .rounded_full()
                                .bg(pill_bg)
                                .shadow(theme.shadow_floating())
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(dot_color))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_white)
                                        .child(title_text.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(typography::MICRO))
                                        .text_color(theme.text_muted)
                                        .child(stats_text.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(
                                    div()
                                        .id("cast-win-min")
                                        .role(Role::Button)
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .rounded_full()
                                        .bg(pill_bg)
                                        .hover(move |s| s.bg(btn_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(|_, window, _| window.minimize_window())
                                        .child(icons::render(
                                            Icon::Minimize,
                                            13.0,
                                            theme.text_white,
                                        )),
                                )
                                .child(
                                    div()
                                        .id("cast-win-max")
                                        .role(Role::Button)
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .rounded_full()
                                        .bg(pill_bg)
                                        .hover(move |s| s.bg(btn_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(|_, window, _| window.zoom_window())
                                        .child(icons::render(
                                            if window.is_maximized() {
                                                Icon::Restore
                                            } else {
                                                Icon::Maximize
                                            },
                                            13.0,
                                            theme.text_white,
                                        )),
                                )
                                .child(
                                    div()
                                        .id("cast-win-close")
                                        .role(Role::Button)
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .rounded_full()
                                        .bg(pill_bg)
                                        .hover(move |s| s.bg(theme.rose_500))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, window, _| {
                                            this.emit_action(CastWindowAction::ClosedByUser);
                                            window.remove_window();
                                        }))
                                        .child(icons::render(Icon::Close, 13.0, theme.text_white)),
                                ),
                        ),
                )
            })
            // Auto-hiding bottom floating control pill bar (zero borders, Phosphor icons)
            .when(self.controls_visible, |canvas| {
                canvas.child(
                    div()
                        .id("cast-floating-controls")
                        .occlude()
                        .absolute()
                        .bottom(px(18.0))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px_3()
                                .py(px(6.0))
                                .rounded_full()
                                .bg(pill_bg)
                                .shadow(theme.shadow_floating())
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                // Scale mode pill (适应 / 填充 / 1:1)
                                .child(
                                    div()
                                        .id("cast-ctrl-scale")
                                        .role(Role::Button)
                                        .h(px(28.0))
                                        .px_3()
                                        .rounded_full()
                                        .bg(btn_bg)
                                        .hover(move |s| s.bg(btn_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_size(px(typography::MICRO))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_white)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.last_pointer_activity = Instant::now();
                                            this.emit_action(CastWindowAction::CycleScaleMode);
                                            cx.notify();
                                        }))
                                        .child(scale_mode.label()),
                                )
                                // Rotate 90°
                                .child(
                                    div()
                                        .id("cast-ctrl-rotate")
                                        .role(Role::Button)
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded_full()
                                        .bg(if rotation_deg != 0 {
                                            theme.blue_600
                                        } else {
                                            btn_bg
                                        })
                                        .hover(move |s| {
                                            if rotation_deg != 0 {
                                                s.bg(theme.blue_500)
                                            } else {
                                                s.bg(btn_hover)
                                            }
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.last_pointer_activity = Instant::now();
                                            this.emit_action(CastWindowAction::Rotate90);
                                            cx.notify();
                                        }))
                                        .child(icons::render(Icon::Refresh, 13.0, theme.text_white))
                                        .when(rotation_deg != 0, |btn| {
                                            btn.child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.text_white)
                                                    .child(format!("{rotation_deg}°")),
                                            )
                                        }),
                                )
                                // Flip horizontal
                                .child(
                                    div()
                                        .id("cast-ctrl-flip")
                                        .role(Role::Button)
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded_full()
                                        .bg(if flip_h { theme.blue_600 } else { btn_bg })
                                        .hover(move |s| {
                                            if flip_h {
                                                s.bg(theme.blue_500)
                                            } else {
                                                s.bg(btn_hover)
                                            }
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_size(px(typography::MICRO))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_white)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.last_pointer_activity = Instant::now();
                                            this.emit_action(CastWindowAction::ToggleFlipH);
                                            cx.notify();
                                        }))
                                        .child("镜像"),
                                )
                                // Fullscreen toggle
                                .child(
                                    div()
                                        .id("cast-ctrl-fullscreen")
                                        .role(Role::Button)
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .rounded_full()
                                        .bg(if is_fullscreen {
                                            theme.blue_600
                                        } else {
                                            btn_bg
                                        })
                                        .hover(move |s| {
                                            if is_fullscreen {
                                                s.bg(theme.blue_500)
                                            } else {
                                                s.bg(btn_hover)
                                            }
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.last_pointer_activity = Instant::now();
                                            window.toggle_fullscreen();
                                            cx.notify();
                                        }))
                                        .child(icons::render(
                                            if is_fullscreen {
                                                Icon::Restore
                                            } else {
                                                Icon::Maximize
                                            },
                                            13.0,
                                            theme.text_white,
                                        )),
                                )
                                // Dock back to PiP
                                .child(
                                    div()
                                        .id("cast-ctrl-dock-pip")
                                        .role(Role::Button)
                                        .h(px(28.0))
                                        .px_3()
                                        .rounded_full()
                                        .bg(theme.blue_600)
                                        .hover(move |s| s.bg(theme.blue_500))
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, window, _| {
                                            this.emit_action(CastWindowAction::DockToPip);
                                            window.remove_window();
                                        }))
                                        .child(icons::render(
                                            Icon::SquaresFour,
                                            13.0,
                                            theme.text_white,
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(typography::MICRO))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_white)
                                                .child("画中画"),
                                        ),
                                ),
                        ),
                )
            })
    }
}
