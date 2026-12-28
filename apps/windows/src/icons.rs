//! Phosphor Icons (`regular` weight) centralized for the desktop UI.

use gpui::{Rgba, Styled, Svg, Transformation, radians, svg};
use relay_core::audio::AudioAppCategory;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Icon {
    DeviceMobile,
    DeviceTablet,
    #[allow(dead_code, reason = "reserved Phosphor OS logo asset")]
    WindowsLogo,
    #[allow(dead_code, reason = "reserved Phosphor OS logo asset")]
    AndroidLogo,
    AppleLogo,
    #[allow(dead_code, reason = "reserved Phosphor OS logo asset")]
    LinuxLogo,
    Desktop,
    PlugsConnected,
    Usb,
    Refresh,
    #[allow(dead_code, reason = "reserved Phosphor icon asset")]
    Search,
    WifiHigh,
    QrCode,
    QrCodeFill,
    Minimize,
    MinimizeBold,
    Maximize,
    MaximizeBold,
    Restore,
    RestoreBold,
    Close,
    CloseBold,
    CaretDown,
    Check,
    MusicNotes,
    Globe,
    MonitorPlay,
    MonitorPlayFill,
    ChatCircleDots,
    SlidersHorizontal,
    Gear,
    PushPin,
    PushPinFill,
    Microphone,
    MicrophoneFill,
    SpeakerHigh,
    SpeakerHighFill,
    Headphones,
    HeadphonesFill,
    Broadcast,
    BroadcastFill,
    PauseFill,
    PlayFill,
    SquaresFour,
    HiResBadge,
}

pub const fn for_device_icon(icon_kind: crate::view_model::DeviceIconKind) -> Icon {
    match icon_kind {
        crate::view_model::DeviceIconKind::Pc => Icon::Desktop,
        crate::view_model::DeviceIconKind::Mac => Icon::AppleLogo,
        crate::view_model::DeviceIconKind::Phone => Icon::DeviceMobile,
        crate::view_model::DeviceIconKind::Pad => Icon::DeviceTablet,
    }
}

pub fn for_transport_badge(badge: &str) -> Icon {
    let lower = badge.to_ascii_lowercase();
    if lower.contains("usb") {
        Icon::Usb
    } else if badge.contains("有线") || lower.contains("ethernet") || lower.contains("lan") {
        Icon::PlugsConnected
    } else if lower.contains("wi-fi") || lower.contains("wifi") {
        Icon::WifiHigh
    } else {
        Icon::PlugsConnected
    }
}

pub const fn for_audio_app_category(category: AudioAppCategory) -> Icon {
    match category {
        AudioAppCategory::Music => Icon::MusicNotes,
        AudioAppCategory::Browser => Icon::Globe,
        AudioAppCategory::Video => Icon::MonitorPlay,
        AudioAppCategory::Communication => Icon::ChatCircleDots,
        AudioAppCategory::Creative => Icon::SlidersHorizontal,
    }
}

fn svg_bytes(icon: Icon) -> &'static [u8] {
    match icon {
        Icon::DeviceMobile => include_bytes!("../assets/phosphor/regular/device-mobile.svg"),
        Icon::DeviceTablet => include_bytes!("../assets/phosphor/regular/device-tablet.svg"),
        Icon::WindowsLogo => include_bytes!("../assets/phosphor/regular/windows-logo.svg"),
        Icon::AndroidLogo => include_bytes!("../assets/phosphor/regular/android-logo.svg"),
        Icon::AppleLogo => include_bytes!("../assets/phosphor/regular/apple-logo.svg"),
        Icon::LinuxLogo => include_bytes!("../assets/phosphor/regular/linux-logo.svg"),
        Icon::Desktop => include_bytes!("../assets/phosphor/regular/desktop.svg"),
        Icon::PlugsConnected => include_bytes!("../assets/phosphor/regular/plugs-connected.svg"),
        Icon::Usb => include_bytes!("../assets/phosphor/regular/usb.svg"),
        Icon::Refresh => include_bytes!("../assets/phosphor/regular/arrow-clockwise.svg"),
        Icon::Search => include_bytes!("../assets/phosphor/regular/magnifying-glass.svg"),
        Icon::WifiHigh => include_bytes!("../assets/phosphor/regular/wifi-high.svg"),
        Icon::QrCode => include_bytes!("../assets/phosphor/regular/qr-code.svg"),
        Icon::QrCodeFill => include_bytes!("../assets/phosphor/fill/qr-code-fill.svg"),
        Icon::Minimize => include_bytes!("../assets/phosphor/regular/minus.svg"),
        Icon::MinimizeBold => include_bytes!("../assets/phosphor/bold/minus-bold.svg"),
        Icon::Maximize => include_bytes!("../assets/phosphor/regular/square.svg"),
        Icon::MaximizeBold => include_bytes!("../assets/phosphor/bold/square-bold.svg"),
        Icon::Restore => include_bytes!("../assets/phosphor/regular/copy.svg"),
        Icon::RestoreBold => include_bytes!("../assets/phosphor/bold/copy-bold.svg"),
        Icon::Close => include_bytes!("../assets/phosphor/regular/x.svg"),
        Icon::CloseBold => include_bytes!("../assets/phosphor/bold/x-bold.svg"),
        Icon::CaretDown => include_bytes!("../assets/phosphor/regular/caret-down.svg"),
        Icon::Check => include_bytes!("../assets/phosphor/regular/check.svg"),
        Icon::MusicNotes => include_bytes!("../assets/phosphor/regular/music-notes.svg"),
        Icon::Globe => include_bytes!("../assets/phosphor/regular/globe.svg"),
        Icon::MonitorPlay => include_bytes!("../assets/phosphor/regular/monitor-play.svg"),
        Icon::MonitorPlayFill => include_bytes!("../assets/phosphor/fill/monitor-play-fill.svg"),
        Icon::ChatCircleDots => include_bytes!("../assets/phosphor/regular/chat-circle-dots.svg"),
        Icon::SlidersHorizontal => {
            include_bytes!("../assets/phosphor/regular/sliders-horizontal.svg")
        }
        Icon::Gear => include_bytes!("../assets/phosphor/regular/gear.svg"),
        Icon::PushPin => include_bytes!("../assets/phosphor/regular/push-pin.svg"),
        Icon::PushPinFill => include_bytes!("../assets/phosphor/fill/push-pin-fill.svg"),
        Icon::Microphone => include_bytes!("../assets/phosphor/regular/microphone.svg"),
        Icon::MicrophoneFill => include_bytes!("../assets/phosphor/fill/microphone-fill.svg"),
        Icon::SpeakerHigh => include_bytes!("../assets/phosphor/regular/speaker-high.svg"),
        Icon::SpeakerHighFill => include_bytes!("../assets/phosphor/fill/speaker-high-fill.svg"),
        Icon::Headphones => include_bytes!("../assets/phosphor/regular/headphones.svg"),
        Icon::HeadphonesFill => include_bytes!("../assets/phosphor/fill/headphones-fill.svg"),
        Icon::Broadcast => include_bytes!("../assets/phosphor/regular/broadcast.svg"),
        Icon::BroadcastFill => include_bytes!("../assets/phosphor/fill/broadcast-fill.svg"),
        Icon::PauseFill => include_bytes!("../assets/phosphor/fill/pause-fill.svg"),
        Icon::PlayFill => include_bytes!("../assets/phosphor/fill/play-fill.svg"),
        Icon::SquaresFour => include_bytes!("../assets/phosphor/regular/squares-four.svg"),
        Icon::HiResBadge => include_bytes!("../assets/badges/hires.svg"),
    }
}

pub fn render(icon: Icon, size: f32, color: Rgba) -> Svg {
    svg()
        .data(svg_bytes(icon))
        .size(crate::theme::sp(size))
        .text_color(color)
}

pub fn render_rotated(icon: Icon, size: f32, color: Rgba, angle_rad: f32) -> Svg {
    render(icon, size, color).with_transformation(Transformation::rotate(radians(angle_rad)))
}
