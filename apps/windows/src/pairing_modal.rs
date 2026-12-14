//! Natural Bluetooth-style first-time pairing confirmation dialog.
//!
//! Rendered inside the main content area below the titlebar so window dragging and
//! titlebar controls remain fully responsive. Strictly zero borders, strokes, dividers, or shadows.

use gpui::{Context, FontWeight, IntoElement, Role, div, prelude::*};

use crate::{
    DesktopView,
    components::button::{Button, ButtonSize, ButtonVariant},
    icons::{self, Icon},
    theme::{Theme, radius, sp as px, typography},
    view_model::ActivePairingView,
};

impl DesktopView {
    pub(crate) fn render_pairing_modal(
        &self,
        pairing: &ActivePairingView,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let aria_label = format!(
            "与 {} 配对，请确认对方屏幕上显示数字 {}",
            pairing.device_name, pairing.grouped_code
        );
        let (left_digits, right_digits) = pairing
            .grouped_code
            .split_once(' ')
            .unwrap_or((pairing.grouped_code.as_str(), ""));

        div()
            .id("pairing-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .id("pairing-modal-dialog")
                    .role(Role::Dialog)
                    .aria_label(aria_label)
                    .w(px(336.0))
                    .max_w_full()
                    .p_5()
                    .rounded(px(radius::XL))
                    .bg(theme.popover_bg)
                    .shadow(theme.shadow_floating())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .size(px(44.0))
                            .rounded(px(radius::FULL))
                            .bg(theme.blue_tint_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::render(Icon::DeviceMobile, 20.0, theme.cyan_400)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .max_w_full()
                                    .text_size(px(typography::BASE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_white)
                                    .text_center()
                                    .truncate()
                                    .child(format!("与 “{}” 配对？", pairing.device_name)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_muted)
                                    .text_center()
                                    .child(if pairing.waiting_for_peer {
                                        "你已接受，请在对方设备上点击「接受」完成配对"
                                    } else {
                                        "请确认对方设备上显示相同数字"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(68.0))
                            .rounded(px(radius::XL))
                            .bg(theme.surface_base)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .pb(px(2.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(14.0))
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(32.0))
                                    .line_height(px(32.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_white)
                                    .child(left_digits.to_string())
                                    .child(right_digits.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("pairing-reject-btn", "拒绝")
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Md)
                                    .full_width(true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reject_active_pairing("已拒绝配对", cx);
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new(
                                    "pairing-confirm-btn",
                                    if pairing.waiting_for_peer {
                                        "等待对方接受..."
                                    } else {
                                        "接受"
                                    },
                                )
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Md)
                                .full_width(true)
                                .disabled(pairing.waiting_for_peer)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_active_pairing(cx);
                                }))
                                .render(theme),
                            ),
                    ),
            )
    }
}
