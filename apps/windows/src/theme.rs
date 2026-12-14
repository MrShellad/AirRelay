//! Layered obsidian dark theme tokens (`docs/assets/lanlink_av.html` palette)
//! following the zero-border surface hierarchy rule (`docs/ui-ux.md` & `docs/design-tokens.md`).
//!
//! Hierarchy is expressed strictly via stepped solid background colors:
//! `canvas` → `chrome` → `surface_base` → `surface_raised` → `surface_hover` / `surface_selected` / `focus_surface`.

use gpui::{Rems, Rgba, rems, rgb, rgba};

/// Converts a 100%-baseline logical pixel size into `Rems` so it scales uniformly
/// whenever `window.set_rem_size(gpui::px(16.0 * ui_scale))` changes.
#[inline]
pub fn sp(base_px: f32) -> Rems {
    rems(base_px / 16.0)
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Deepest background for the central workspace and recessed tracks.
    pub canvas: Rgba,
    /// Top toolbar and bottom telemetry bar surface.
    pub chrome: Rgba,
    /// Left device sidebar and right inspector panel surface.
    pub surface_base: Rgba,
    /// Cards, control strips, select fields, and elevated containers.
    pub surface_raised: Rgba,
    /// Interactive buttons and controls placed on top of `surface_raised` cards.
    pub surface_control: Rgba,
    /// Hover surface for interactive controls.
    pub surface_hover: Rgba,
    /// Muted track / inactive switch surface.
    pub surface_muted: Rgba,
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

    pub const fn label(self) -> &'static str {
        match self {
            Self::ObsidianDark => "深邃暗黑",
            Self::MidnightSlate => "午夜深蓝",
            Self::StudioLight => "纯净浅色",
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

    /// Stepped translucent obsidian palette (Apple-style: elevated foreground brighter than background).
    pub fn lanlink_dark() -> Self {
        Self {
            canvas: rgba(0x080a0fa8),
            chrome: rgba(0x090d14eb),
            surface_base: rgba(0x121824cc),
            surface_raised: rgba(0x202b3fe8),
            surface_control: rgba(0x2c3b55eb),
            surface_hover: rgba(0x384b6cf2),
            surface_muted: rgba(0x2c3952e0),
            segmented_track: rgba(0x0e1420e6),
            input_bg: rgba(0x111827eb),
            fader_track: rgba(0x090d16eb),
            surface_selected: rgba(0x1b3b64eb),
            popover_bg: rgb(0x161e2e),
            focus_surface: rgb(0x3b82f6),
            preview_bg: rgba(0x0e1626d9),
            preview_silhouette: rgba(0x1e293bcc),
            text_white: rgb(0xffffff),
            text_on_accent: rgb(0xffffff),
            text_primary: rgb(0xe2e8f0),
            text_secondary: rgb(0xcbd5e1),
            text_muted: rgb(0x94a3b8),
            text_dim: rgb(0x64748b),
            blue_600: rgb(0x2563eb),
            blue_500: rgb(0x3b82f6),
            blue_400: rgb(0x60a5fa),
            blue_300: rgb(0x93c5fd),
            cyan_600: rgb(0x0891b2),
            cyan_400: rgb(0x22d3ee),
            cyan_300: rgb(0x67e8f9),
            emerald_600: rgb(0x059669),
            emerald_500: rgb(0x10b981),
            emerald_400: rgb(0x34d399),
            amber_400: rgb(0xfbbf24),
            rose_500: rgb(0xf43f5e),
            rose_400: rgb(0xfb7185),
            blue_tint_bg: rgba(0x2563eb30),
            cyan_tint_bg: rgba(0x06b6d428),
            emerald_tint_bg: rgba(0x10b98126),
            rose_tint_bg: rgba(0xf43f5e2c),
            overlay_bg: rgba(0x080a0fcc),
            modal_backdrop: rgba(0x000000bf),
            grid_line: rgba(0xffffff1a),
        }
    }

    /// Deep midnight navy palette with strictly brighter elevated foreground cards.
    pub fn midnight_slate() -> Self {
        Self {
            canvas: rgba(0x060b16b8),
            chrome: rgba(0x070e1ceb),
            surface_base: rgba(0x0f1b30d9),
            surface_raised: rgba(0x1b2e4feb),
            surface_control: rgba(0x263f6aef),
            surface_hover: rgba(0x325185f5),
            surface_muted: rgba(0x1f3352e6),
            segmented_track: rgba(0x0a1324eb),
            input_bg: rgba(0x0d182beb),
            fader_track: rgba(0x060c1aeb),
            surface_selected: rgba(0x1d4ed852),
            popover_bg: rgb(0x122038),
            ..Self::lanlink_dark()
        }
    }

    /// Apple HIG-inspired light palette: soft cool-gray background layers with pure-white
    /// elevated foreground cards (`surface_raised` strictly brighter than `surface_base`/`popover_bg`).
    pub fn studio_light() -> Self {
        Self {
            canvas: rgba(0xdce3edf2),
            chrome: rgba(0xf8fafdff),
            surface_base: rgba(0xedf1f7fa),
            surface_raised: rgba(0xffffffff),
            surface_control: rgba(0xe8eef6ff),
            surface_hover: rgba(0xdbe4f0ff),
            surface_muted: rgba(0xcbd5e1ff),
            segmented_track: rgba(0xe2e8f2ff),
            input_bg: rgba(0xf2f5faff),
            fader_track: rgba(0xc2cde0ff),
            surface_selected: rgba(0xdbeafeff),
            popover_bg: rgb(0xf0f3f9),
            focus_surface: rgb(0x2563eb),
            preview_bg: rgba(0xd8e0edf5),
            preview_silhouette: rgba(0xc2cde0f0),
            text_white: rgb(0x0f172a),
            text_on_accent: rgb(0xffffff),
            text_primary: rgb(0x1e293b),
            text_secondary: rgb(0x334155),
            text_muted: rgb(0x526075),
            text_dim: rgb(0x7c8aa0),
            blue_600: rgb(0x2563eb),
            blue_500: rgb(0x1d4ed8),
            blue_400: rgb(0x1d4ed8),
            blue_300: rgb(0x1d4ed8),
            cyan_600: rgb(0x0891b2),
            cyan_400: rgb(0x0e7490),
            cyan_300: rgb(0x0891b2),
            emerald_600: rgb(0x059669),
            emerald_500: rgb(0x059669),
            emerald_400: rgb(0x047857),
            amber_400: rgb(0xb45309),
            rose_500: rgb(0xe11d48),
            rose_400: rgb(0xbe123c),
            blue_tint_bg: rgba(0x2563eb1f),
            cyan_tint_bg: rgba(0x0891b21f),
            emerald_tint_bg: rgba(0x0596691f),
            rose_tint_bg: rgba(0xe11d481f),
            overlay_bg: rgba(0xf8fafceb),
            modal_backdrop: rgba(0x0f172a73),
            grid_line: rgba(0x0f172a18),
        }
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
    pub const TOOLBAR_HEIGHT: f32 = 44.0;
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
    pub const ICON_BUTTON_SIZE: f32 = 32.0;

    pub const BREAKPOINT_COMPACT: f32 = 1120.0;
    pub const BREAKPOINT_WIDE: f32 = 1440.0;
}

#[allow(dead_code, reason = "complete corner radius token scale")]
pub mod radius {
    pub const MD: f32 = 6.0;
    pub const LG: f32 = 8.0;
    pub const XL: f32 = 12.0;
    pub const XXL: f32 = 16.0;
    pub const FULL: f32 = 999.0;
}
