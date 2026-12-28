//! Layered obsidian dark theme tokens (`docs/assets/lanlink_av.html` palette)
//! following the zero-border surface hierarchy rule (`docs/ui-ux.md` & `docs/design-tokens.md`).
//!
//! Hierarchy is expressed strictly via stepped solid background colors:
//! `canvas` → `chrome` → `surface_base` → `surface_raised` → `surface_hover` / `surface_selected` / `focus_surface`.

use gpui::{BoxShadow, Hsla, Rems, Rgba, hsla, point, px as gpui_px, rems, rgb, rgba};

pub mod motion {
    use gpui::SpringConfig;

    // Damped spring with about 2% overshoot for the tab selection surface.
    pub const TAB_SELECTION: SpringConfig = SpringConfig::new(1_600.0, 64.0, 1.0);
}

/// Converts a 100%-baseline logical pixel size into `Rems` so it scales uniformly
/// whenever `window.set_rem_size(gpui::px(16.0 * ui_scale))` changes.
#[inline]
pub fn sp(base_px: f32) -> Rems {
    rems(base_px / 16.0)
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Whether this theme preset is light-mode (scales shadow and ambient glow intensity).
    pub is_light: bool,
    /// Deepest background for the central workspace and recessed tracks.
    pub canvas: Rgba,
    /// Top toolbar and bottom telemetry bar surface.
    pub chrome: Rgba,
    /// Left device sidebar and right inspector panel surface.
    pub surface_base: Rgba,
    /// Cards, control strips, select fields, and elevated containers.
    pub surface_raised: Rgba,
    /// Subtle hover tint for elevated cards so nested controls remain clearly separated.
    pub surface_card_hover: Rgba,
    /// Interactive buttons and controls placed on top of `surface_raised` cards.
    pub surface_control: Rgba,
    /// Hover surface for interactive controls.
    pub surface_hover: Rgba,
    /// Muted track / offline card / inactive switch surface.
    pub surface_muted: Rgba,
    /// Faint non-interactive surface for disabled buttons on cards.
    pub surface_disabled: Rgba,
    /// Recessed track surface for Segmented Controls (`ButtonGroup`) with clear contrast on cards.
    pub segmented_track: Rgba,
    /// Recessed field surface for `Input` boxes placed inside foreground cards.
    pub input_bg: Rgba,
    /// Deeply recessed fader channel groove visible against normal, selected, and hovered cards.
    pub fader_track: Rgba,
    /// Selected card / active toggle surface block.
    pub surface_selected: Rgba,
    /// Opaque elevated surface for floating Popover / overlay menus.
    pub popover_bg: Rgba,
    /// Full-fill keyboard focus surface block.
    pub focus_surface: Rgba,
    /// Video preview stage backdrop and silhouette.
    pub preview_bg: Rgba,
    #[allow(dead_code, reason = "reserved theme surface token")]
    pub preview_silhouette: Rgba,
    pub text_white: Rgba,
    /// High-contrast white ink used exclusively on saturated accent surfaces (`blue_600`, `rose_500`, switch knobs).
    pub text_on_accent: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub text_dim: Rgba,
    pub blue_600: Rgba,
    pub blue_500: Rgba,
    pub blue_400: Rgba,
    pub blue_300: Rgba,
    pub cyan_600: Rgba,
    pub cyan_400: Rgba,
    pub cyan_300: Rgba,
    pub emerald_600: Rgba,
    pub emerald_500: Rgba,
    pub emerald_400: Rgba,
    pub amber_400: Rgba,
    pub rose_500: Rgba,
    pub rose_400: Rgba,
    pub blue_tint_bg: Rgba,
    pub cyan_tint_bg: Rgba,
    pub emerald_tint_bg: Rgba,
    pub rose_tint_bg: Rgba,
    pub overlay_bg: Rgba,
    pub modal_backdrop: Rgba,
    pub grid_line: Rgba,
}

/// User-selectable desktop UI theme preset (all strictly borderless stepped surfaces).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AppThemePreset {
    #[default]
    ObsidianDark,
    MidnightSlate,
    StudioLight,
}

impl AppThemePreset {
    pub const ALL: [Self; 3] = [Self::ObsidianDark, Self::MidnightSlate, Self::StudioLight];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ObsidianDark => "dark",
            Self::MidnightSlate => "midnight",
            Self::StudioLight => "light",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "midnight" => Self::MidnightSlate,
            "light" => Self::StudioLight,
            _ => Self::ObsidianDark,
        }
    }
}

/// A curated, installed UI font family discovered lazily when the user opens Settings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledFontOption {
    pub display_name: String,
    pub family_name: String,
}

/// Curated matching rules `(friendly_label, [match_prefixes])` for popular optimized UI fonts
/// (OPPO Sans, HarmonyOS Sans, MiSans, PingFang, Noto/Source Han, Sarasa, LXGW, etc.).
/// Only fonts actually installed on the user's system are included.
pub fn filter_curated_installed_fonts(all_system_fonts: &[String]) -> Vec<InstalledFontOption> {
    const CURATED_RULES: &[(&str, &[&str])] = &[
        ("OPPO Sans", &["oppo sans", "opposans"]),
        (
            "鸿蒙黑体 (HarmonyOS Sans)",
            &["harmonyos sans sc", "harmonyos sans"],
        ),
        ("小米字体 (MiSans)", &["misans", "milanpro"]),
        ("苹方 (PingFang SC)", &["pingfang sc", "pingfang"]),
        (
            "思源黑体 (Noto / Source Han)",
            &[
                "source han sans sc",
                "source han sans",
                "noto sans sc",
                "noto sans cjk sc",
                "思源黑体",
            ],
        ),
        ("阿里普惠体", &["alibaba puhuiti", "alibabapuhuiti"]),
        (
            "更纱黑体 (Sarasa)",
            &["sarasa ui sc", "sarasa gothic sc", "sarasa"],
        ),
        ("霞鹜文楷 (LXGW WenKai)", &["lxgw wenkai", "霞鹜文楷"]),
        ("微软雅黑 UI", &["microsoft yahei ui", "microsoft yahei"]),
        ("等线 (DengXian)", &["dengxian"]),
        ("Inter", &["inter"]),
        ("Cascadia Mono", &["cascadia mono"]),
    ];

    let mut result = vec![InstalledFontOption {
        display_name: "系统默认 (Segoe UI)".into(),
        family_name: String::new(),
    }];
    let mut seen_families = std::collections::HashSet::new();

    for (label, patterns) in CURATED_RULES {
        let mut matched: Option<&String> = None;
        for pattern in *patterns {
            if let Some(found) = all_system_fonts
                .iter()
                .find(|f| f.to_ascii_lowercase() == *pattern)
                .or_else(|| {
                    all_system_fonts
                        .iter()
                        .find(|f| f.to_ascii_lowercase().starts_with(pattern))
                })
            {
                matched = Some(found);
                break;
            }
        }
        if let Some(family) = matched
            && seen_families.insert(family.to_ascii_lowercase())
        {
            result.push(InstalledFontOption {
                display_name: (*label).into(),
                family_name: family.clone(),
            });
        }
    }

    result
}

impl Theme {
    pub fn for_preset(preset: AppThemePreset) -> Self {
        match preset {
            AppThemePreset::ObsidianDark => Self::lanlink_dark(),
            AppThemePreset::MidnightSlate => Self::midnight_slate(),
            AppThemePreset::StudioLight => Self::studio_light(),
        }
    }

    /// Stepped neutral obsidian palette inspired by Apple HIG dark materials:
    /// low-saturation charcoal surfaces for calm hierarchy, reserving saturated hues
    /// strictly for primary actions and live status semantics.
    pub fn lanlink_dark() -> Self {
        Self {
            is_light: false,
            canvas: rgba(0x0b0c10eb),
            chrome: rgba(0x101217f5),
            surface_base: rgba(0x15181ff2),
            surface_raised: rgba(0x1e222bf5),
            surface_card_hover: rgba(0x232833f7),
            surface_control: rgba(0x2a303df5),
            surface_hover: rgba(0x363d4ef8),
            surface_muted: rgba(0x232731eb),
            surface_disabled: rgba(0x191c24eb),
            segmented_track: rgba(0x11131af0),
            input_bg: rgba(0x11131af2),
            fader_track: rgba(0x0d0f14f5),
            surface_selected: rgba(0x243044f7),
            popover_bg: rgb(0x1a1e26),
            focus_surface: rgb(0x2f7cf6),
            preview_bg: rgba(0x0d0f14eb),
            preview_silhouette: rgba(0x1c2029d9),
            text_white: rgb(0xf8fafc),
            text_on_accent: rgb(0xffffff),
            text_primary: rgb(0xe5e9f0),
            text_secondary: rgb(0xb4bcc9),
            text_muted: rgb(0x8891a0),
            text_dim: rgb(0x5c6473),
            blue_600: rgb(0x2563eb),
            blue_500: rgb(0x3b82f6),
            blue_400: rgb(0x60a5fa),
            blue_300: rgb(0x93c5fd),
            cyan_600: rgb(0x0891b2),
            cyan_400: rgb(0x38bdf8),
            cyan_300: rgb(0x7dd3fc),
            emerald_600: rgb(0x059669),
            emerald_500: rgb(0x10b981),
            emerald_400: rgb(0x34d399),
            amber_400: rgb(0xfbbf24),
            rose_500: rgb(0xf43f5e),
            rose_400: rgb(0xfb7185),
            blue_tint_bg: rgba(0x3b82f62b),
            cyan_tint_bg: rgba(0x38bdf824),
            emerald_tint_bg: rgba(0x10b98126),
            rose_tint_bg: rgba(0xf43f5e29),
            overlay_bg: rgba(0x101217e0),
            modal_backdrop: rgba(0x000000c2),
            grid_line: rgba(0xffffff1a),
        }
    }

    /// Refined midnight slate palette: subtle cool navy undertone with clean luminance steps.
    pub fn midnight_slate() -> Self {
        Self {
            canvas: rgba(0x090e18eb),
            chrome: rgba(0x0d1422f5),
            surface_base: rgba(0x121b2cf2),
            surface_raised: rgba(0x1a263cf5),
            surface_card_hover: rgba(0x1f2d47f7),
            surface_control: rgba(0x263754f5),
            surface_hover: rgba(0x314569f8),
            surface_muted: rgba(0x1d293feb),
            surface_disabled: rgba(0x151f33eb),
            segmented_track: rgba(0x0c1320f0),
            input_bg: rgba(0x0e1625f2),
            fader_track: rgba(0x090f1af5),
            surface_selected: rgba(0x1f365cf7),
            popover_bg: rgb(0x152034),
            ..Self::lanlink_dark()
        }
    }

    /// Glacial blue-grey light palette anchored to four stepped surfaces:
    /// `canvas` (`#DFE8ED`), `surface_base` (`#E7ECF0`), `surface_raised` (`#FDFDFD`),
    /// and recessed `segmented_track`/`surface_hover` (`#D2DBE0`), paired with Brand
    /// `#01AAFB` and abyssal teal-navy inks (`#012233` / `#375462`).
    pub fn studio_light() -> Self {
        Self {
            is_light: true,
            canvas: rgba(0xdfe8edf5),
            chrome: rgba(0xf3f7faff),
            surface_base: rgba(0xe7ecf0fa),
            surface_raised: rgba(0xfdfdfdff),
            surface_card_hover: rgba(0xf4f8fbff),
            surface_control: rgba(0xe7ecf0ff),
            surface_hover: rgba(0xd2dbe0ff),
            surface_muted: rgba(0xdbe3e8ff),
            surface_disabled: rgba(0xedf2f5ff),
            segmented_track: rgba(0xd2dbe0ff),
            input_bg: rgba(0xedf2f5ff),
            fader_track: rgba(0xc1cdd4ff),
            surface_selected: rgba(0xe0f3feff),
            popover_bg: rgb(0xf4f7fa),
            focus_surface: rgb(0x01aafb),
            preview_bg: rgba(0xd2dbe0f5),
            preview_silhouette: rgba(0xc1cdd4f0),
            text_white: rgb(0x012233),
            text_on_accent: rgb(0xffffff),
            text_primary: rgb(0x012233),
            text_secondary: rgb(0x375462),
            text_muted: rgb(0x526f7d),
            text_dim: rgb(0x7c95a3),
            blue_600: rgb(0x01aafb),
            blue_500: rgb(0x0095e0),
            blue_400: rgb(0x0084c7),
            blue_300: rgb(0x0072ad),
            cyan_600: rgb(0x0099cc),
            cyan_400: rgb(0x007fa8),
            cyan_300: rgb(0x007299),
            emerald_600: rgb(0x059669),
            emerald_500: rgb(0x059669),
            emerald_400: rgb(0x047857),
            amber_400: rgb(0xb45309),
            rose_500: rgb(0xe11d48),
            rose_400: rgb(0xbe123c),
            blue_tint_bg: rgba(0x01aafb21),
            cyan_tint_bg: rgba(0x01aafb1a),
            emerald_tint_bg: rgba(0x0596691f),
            rose_tint_bg: rgba(0xe11d481f),
            overlay_bg: rgba(0xfdfdfdeb),
            modal_backdrop: rgba(0x01223366),
            grid_line: rgba(0x01223318),
        }
    }

    /// Active thumb surface for segmented `ButtonGroup` controls:
    /// pure white elevated pill in light mode, raised control slab in dark mode.
    pub fn segmented_active(&self) -> Rgba {
        if self.is_light {
            self.surface_raised
        } else {
            self.surface_control
        }
    }

    /// Soft two-layer elevation shadow for floating surfaces (Popovers, Modals, Menus).
    pub fn shadow_floating(&self) -> Vec<BoxShadow> {
        let (key_alpha, ambient_alpha, tint) = if self.is_light {
            (0.14, 0.06, (0.556, 0.55, 0.12))
        } else {
            (0.46, 0.24, (0.0, 0.0, 0.0))
        };
        vec![
            BoxShadow {
                color: hsla(tint.0, tint.1, tint.2, key_alpha),
                offset: point(gpui_px(0.0), gpui_px(14.0)),
                blur_radius: gpui_px(32.0),
                spread_radius: gpui_px(0.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(tint.0, tint.1, tint.2, ambient_alpha),
                offset: point(gpui_px(0.0), gpui_px(3.0)),
                blur_radius: gpui_px(10.0),
                spread_radius: gpui_px(0.0),
                inset: false,
            },
        ]
    }

    /// Subtle grounding shadow for elevated borderless cards (device cards, mixer strips).
    pub fn shadow_card(&self) -> Vec<BoxShadow> {
        let (color, blur, y) = if self.is_light {
            (hsla(0.556, 0.45, 0.14, 0.08), 12.0, 4.0)
        } else {
            (hsla(0.0, 0.0, 0.0, 0.24), 14.0, 4.0)
        };
        vec![BoxShadow {
            color,
            offset: point(gpui_px(0.0), gpui_px(y)),
            blur_radius: gpui_px(blur),
            spread_radius: gpui_px(0.0),
            inset: false,
        }]
    }

    /// Elevated card shadow paired with an ultra-subtle blue ambient halo for selected cards/tracks.
    pub fn shadow_card_selected(&self) -> Vec<BoxShadow> {
        let mut shadows = self.shadow_card();
        let glow_alpha = if self.is_light { 0.14 } else { 0.20 };
        let mut halo: Hsla = self.blue_500.into();
        halo.a = glow_alpha;
        shadows.push(BoxShadow {
            color: halo,
            offset: point(gpui_px(0.0), gpui_px(0.0)),
            blur_radius: gpui_px(14.0),
            spread_radius: gpui_px(0.0),
            inset: false,
        });
        shadows
    }

    /// Crisp tactile lift shadow for active segmented thumbs and small physical controls.
    pub fn shadow_control(&self) -> Vec<BoxShadow> {
        let alpha = if self.is_light { 0.14 } else { 0.42 };
        vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, alpha),
            offset: point(gpui_px(0.0), gpui_px(2.0)),
            blur_radius: gpui_px(6.0),
            spread_radius: gpui_px(0.0),
            inset: false,
        }]
    }

    /// Sculpted console fader cap shadow with optional subtle ambient glow when unmuted.
    pub fn shadow_fader_cap(&self, active: bool) -> Vec<BoxShadow> {
        let mut shadows = self.shadow_control();
        if active {
            let mut halo: Hsla = self.blue_400.into();
            halo.a = if self.is_light { 0.14 } else { 0.24 };
            shadows.push(BoxShadow {
                color: halo,
                offset: point(gpui_px(0.0), gpui_px(0.0)),
                blur_radius: gpui_px(8.0),
                spread_radius: gpui_px(0.0),
                inset: false,
            });
        }
        shadows
    }

    /// Restrained semantic outer glow for live status LEDs and active VU meter bars.
    pub fn glow(&self, color: Rgba, blur_px: f32, dark_alpha: f32) -> Vec<BoxShadow> {
        let mut halo: Hsla = color.into();
        halo.a = if self.is_light {
            dark_alpha * 0.45
        } else {
            dark_alpha
        };
        vec![BoxShadow {
            color: halo,
            offset: point(gpui_px(0.0), gpui_px(0.0)),
            blur_radius: gpui_px(blur_px),
            spread_radius: gpui_px(0.0),
            inset: false,
        }]
    }

    /// Subtle elevation + ambient accent glow for primary / danger action buttons.
    pub fn shadow_accent_button(&self, color: Rgba) -> Vec<BoxShadow> {
        let mut shadows = self.shadow_control();
        let mut halo: Hsla = color.into();
        halo.a = if self.is_light { 0.16 } else { 0.26 };
        shadows.push(BoxShadow {
            color: halo,
            offset: point(gpui_px(0.0), gpui_px(0.0)),
            blur_radius: gpui_px(10.0),
            spread_radius: gpui_px(0.0),
            inset: false,
        });
        shadows
    }
}

pub mod typography {
    pub const FONT_SANS: &str = "Segoe UI";
    pub const FONT_MONO: &str = "Cascadia Mono";

    pub const BASE: f32 = 16.0;
    pub const SM: f32 = 14.0;
    pub const XS: f32 = 12.0;
    pub const XXS: f32 = 11.0;
    pub const MICRO: f32 = 10.0;
}

pub mod layout {
    pub const TOOLBAR_HEIGHT: f32 = 38.0;
    pub const STATUS_HEIGHT: f32 = 34.0;
    pub const SIDEBAR_MIN_WIDTH: f32 = 296.0;
    pub const SIDEBAR_WIDTH: f32 = 312.0;
    pub const SIDEBAR_MAX_WIDTH: f32 = 380.0;
    pub const INSPECTOR_MIN_WIDTH: f32 = 320.0;
    pub const INSPECTOR_WIDTH: f32 = 336.0;
    pub const INSPECTOR_MAX_WIDTH: f32 = 420.0;
    pub const WINDOW_MIN_WIDTH: f32 = 800.0;
    pub const WINDOW_MIN_HEIGHT: f32 = 640.0;
    pub const WINDOW_DEFAULT_WIDTH: f32 = 1440.0;
    pub const WINDOW_DEFAULT_HEIGHT: f32 = 860.0;
    pub const TITLEBAR_BUTTON_SIZE: f32 = 26.0;

    pub const BREAKPOINT_COMPACT: f32 = 1240.0;
    pub const BREAKPOINT_WIDE: f32 = 1580.0;
}

#[allow(dead_code, reason = "complete corner radius token scale")]
pub mod radius {
    pub const SM: f32 = 5.0;
    pub const MD: f32 = 6.0;
    pub const LG: f32 = 8.0;
    pub const XL: f32 = 14.0;
    pub const XXL: f32 = 18.0;
    pub const FULL: f32 = 999.0;

    /// Apple HIG concentric corner radius: `inner = max(outer - inset, 4.0)` so nested controls
    /// and badges share the same visual center of curvature as their parent card.
    #[inline]
    pub const fn concentric(outer: f32, inset: f32) -> f32 {
        let inner = outer - inset;
        if inner > 4.0 { inner } else { 4.0 }
    }
}
