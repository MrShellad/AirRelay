//! Windows system tray icon and context menu adapter built on `tray-icon`.
//!
//! Must be created on the main UI thread (which runs the Win32 message loop) and
//! kept alive for the lifetime of the application. Zero `unsafe` code.

use tray_icon::{
    Icon as TrayIconImage, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

/// User actions emitted by the Windows system tray icon and its context menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayAction {
    ShowWindow,
    Quit,
}

/// Owned Windows system tray handle; dropping it removes the icon cleanly.
pub struct WindowsTray {
    _tray: TrayIcon,
    show_id: MenuId,
    quit_id: MenuId,
}

impl WindowsTray {
    /// Creates the tray icon from encoded PNG bytes (decoded and resized to 32x32 RGBA)
    /// with a right-click menu ("显示 AirRelay" / "退出 AirRelay").
    pub fn create(logo_png_bytes: &[u8]) -> Result<Self, String> {
        let img = image::load_from_memory_with_format(logo_png_bytes, image::ImageFormat::Png)
            .map_err(|err| format!("托盘图标 PNG 解码失败：{err}"))?;
        let rgba = img
            .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let (width, height) = rgba.dimensions();
        let icon = TrayIconImage::from_rgba(rgba.into_raw(), width, height)
            .map_err(|err| format!("托盘图标创建失败：{err}"))?;

        let show_item = MenuItem::new("显示 AirRelay", true, None);
        let quit_item = MenuItem::new("退出 AirRelay", true, None);
        let show_id = show_item.id().clone();
        let quit_id = quit_item.id().clone();

        let menu = Menu::new();
        let _ = menu.append(&show_item);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&quit_item);

        let tray = TrayIconBuilder::new()
            .with_tooltip("AirRelay · 局域网音频中继")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|err| format!("系统托盘初始化失败：{err}"))?;

        Ok(Self {
            _tray: tray,
            show_id,
            quit_id,
        })
    }

    /// Non-blocking poll of tray icon clicks and context menu commands.
    pub fn poll_actions(&self, out: &mut Vec<TrayAction>) {
        let tray_rx = TrayIconEvent::receiver();
        while let Ok(event) = tray_rx.try_recv() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    out.push(TrayAction::ShowWindow);
                }
                _ => {}
            }
        }

        let menu_rx = MenuEvent::receiver();
        while let Ok(event) = menu_rx.try_recv() {
            if event.id == self.show_id {
                out.push(TrayAction::ShowWindow);
            } else if event.id == self.quit_id {
                out.push(TrayAction::Quit);
            }
        }
    }
}
