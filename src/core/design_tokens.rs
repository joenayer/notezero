//! Single source of truth for NoteZero's pure-Rust design tokens:
//! - WCAG 2.1 contrast math & dynamic DWM accent clamping (`Rgb`, `contrast_ratio`, `ensure_contrast`)
//! - 3 curated semantic color palettes (`light_mica`, `dark_mica`, `warm_paper`)
//! - Fluent 2 DPI-scaled layout & ergonomic hit-target metrics (`scale_dp`, `LayoutMetrics`)
//! - Optical-size typography scale & fallback chain (`TypeScale`, `TypeSpec`)
//!
//! 100% safe Rust (zero `unsafe`), OS-independent, and testable on both Linux and Windows.

use crate::core::settings::ThemeMode;

/// sRGB color triplet used across Win32 (`COLORREF`) and HTML/CF_HTML (`#rrggbb`) surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// Constructs a new `Rgb` color.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Converts to a Win32 `COLORREF` (`0x00BBGGRR`).
    pub const fn to_colorref(&self) -> u32 {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }

    /// Converts to a 6-digit CSS hex string (`#rrggbb`).
    pub fn to_css_hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Computes WCAG 2.1 relative luminance in `[0.0, 1.0]`.
    pub fn relative_luminance(&self) -> f64 {
        fn linearize(channel: u8) -> f64 {
            if channel == 255 {
                return 1.0;
            }
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                // Degree-4 polynomial fit to ((c + 0.055) / 1.055)^2.4 (max err < 2.2e-4),
                // avoiding pulling libm `pow()` (~2 KiB) into the sub-1 MiB Win64 PE.
                let x = (c + 0.055) / 1.055;
                (((-0.10363299 * x + 0.56268298) * x + 0.5836521) * x - 0.04510187) * x + 0.00226451
            }
        }
        0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b)
    }
}

/// Computes the WCAG 2.1 contrast ratio between two `Rgb` colors in `[1.0, 21.0]`.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let la = a.relative_luminance();
    let lb = b.relative_luminance();
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    (lighter + 0.05) / (darker + 0.05)
}

fn blend_toward(fg: Rgb, target: Rgb, t: f64) -> Rgb {
    let clamp_t = t.clamp(0.0, 1.0);
    let lerp = |a: u8, b: u8| -> u8 {
        let v = f64::from(a) + (f64::from(b) - f64::from(a)) * clamp_t;
        v.round().clamp(0.0, 255.0) as u8
    };
    Rgb::new(
        lerp(fg.r, target.r),
        lerp(fg.g, target.g),
        lerp(fg.b, target.b),
    )
}

fn search_toward_target(fg: Rgb, bg: Rgb, target: Rgb, min_ratio: f64) -> Option<Rgb> {
    if contrast_ratio(target, bg) < min_ratio {
        return None;
    }
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut best = target;
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        let candidate = blend_toward(fg, target, mid);
        if contrast_ratio(candidate, bg) >= min_ratio {
            best = candidate;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(best)
}

/// Adjusts `fg` along its hue toward black or white until `contrast_ratio(result, bg) >= min_ratio`.
///
/// Tries the preferred direction (`prefer_darker`) first, falling back to the opposite direction
/// if the preferred pole cannot satisfy `min_ratio` (e.g., darkening against a dark background).
pub fn ensure_contrast(fg: Rgb, bg: Rgb, min_ratio: f64, prefer_darker: bool) -> Rgb {
    if contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let black = Rgb::new(0, 0, 0);
    let white = Rgb::new(255, 255, 255);
    let (primary, fallback) = if prefer_darker {
        (black, white)
    } else {
        (white, black)
    };
    if let Some(found) = search_toward_target(fg, bg, primary, min_ratio) {
        return found;
    }
    if let Some(found) = search_toward_target(fg, bg, fallback, min_ratio) {
        return found;
    }
    if contrast_ratio(primary, bg) >= contrast_ratio(fallback, bg) {
        primary
    } else {
        fallback
    }
}

/// Complete semantic color palette shared by Win32 GDI/DWM surfaces and HTML5/`CF_HTML` export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticPalette {
    pub dark: bool,
    // Surfaces
    pub mica_base: Rgb,
    pub pane_bg: Rgb,
    pub canvas_bg: Rgb,
    pub callout_bg: Rgb,
    pub code_bg: Rgb,
    pub table_stripe_bg: Rgb,
    pub outline_active_bg: Rgb,
    pub hover_bg: Rgb,
    pub pressed_bg: Rgb,
    pub find_highlight_bg: Rgb,
    // Strokes
    /// Decorative hairline divider (non-interactive).
    pub divider: Rgb,
    /// Interactive control border (`>= 3.0:1` WCAG 2.1 SC 1.4.11 against `canvas_bg` and `mica_base`).
    pub control_stroke: Rgb,
    // Text & Accent
    pub text_primary: Rgb,
    pub text_secondary: Rgb,
    pub accent: Rgb,
    pub accent_fg: Rgb,
    // GFM Callout Alerts (all 5)
    pub alert_note: Rgb,
    pub alert_tip: Rgb,
    pub alert_important: Rgb,
    pub alert_warning: Rgb,
    pub alert_caution: Rgb,
    // Diff tints
    pub diff_add_bg: Rgb,
    pub diff_del_bg: Rgb,
    // Status Pills (all 4 pairs)
    pub pill_ok_bg: Rgb,
    pub pill_ok_fg: Rgb,
    pub pill_warn_bg: Rgb,
    pub pill_warn_fg: Rgb,
    pub pill_err_bg: Rgb,
    pub pill_err_fg: Rgb,
    pub pill_info_bg: Rgb,
    pub pill_info_fg: Rgb,
}

impl SemanticPalette {
    /// Curated Windows 11 Fluent Light Mica preset.
    pub const fn light_mica() -> Self {
        Self {
            dark: false,
            mica_base: Rgb::new(0xF3, 0xF5, 0xF9),  // #f3f5f9
            pane_bg: Rgb::new(0xF7, 0xF9, 0xFC),    // #f7f9fc
            canvas_bg: Rgb::new(0xFF, 0xFF, 0xFF),  // #ffffff
            callout_bg: Rgb::new(0xF0, 0xF6, 0xFC), // #f0f6fc
            code_bg: Rgb::new(0xF3, 0xF5, 0xF9),    // #f3f5f9
            table_stripe_bg: Rgb::new(0xF8, 0xFA, 0xFC), // #f8fafc
            outline_active_bg: Rgb::new(0xE6, 0xF1, 0xFB), // #e6f1fb
            hover_bg: Rgb::new(0xE9, 0xEE, 0xF5),   // #e9eef5
            pressed_bg: Rgb::new(0xDC, 0xE4, 0xEE), // #dce4ee
            find_highlight_bg: Rgb::new(0xFF, 0xEB, 0x82), // #ffeb82
            divider: Rgb::new(0xE0, 0xE5, 0xEC),    // #e0e5ec
            control_stroke: Rgb::new(0x76, 0x7E, 0x8A), // #767e8a (>= 3.76:1)
            text_primary: Rgb::new(0x1B, 0x1F, 0x24), // #1b1f24
            text_secondary: Rgb::new(0x57, 0x60, 0x6A), // #57606a
            accent: Rgb::new(0x00, 0x67, 0xC0),     // #0067c0
            accent_fg: Rgb::new(0xFF, 0xFF, 0xFF),  // #ffffff
            alert_note: Rgb::new(0x00, 0x67, 0xC0), // #0067c0
            alert_tip: Rgb::new(0x0F, 0x7B, 0x0F),  // #0f7b0f
            alert_important: Rgb::new(0x6F, 0x42, 0xC1), // #6f42c1
            alert_warning: Rgb::new(0x9D, 0x5D, 0x00), // #9d5d00 (4.82:1 vs callout_bg)
            alert_caution: Rgb::new(0xC4, 0x2B, 0x1C), // #c42b1c
            diff_add_bg: Rgb::new(0xDF, 0xF6, 0xDD), // #dff6dd
            diff_del_bg: Rgb::new(0xFD, 0xE7, 0xE9), // #fde7e9
            pill_ok_bg: Rgb::new(0xDF, 0xF6, 0xDD), // #dff6dd
            pill_ok_fg: Rgb::new(0x0F, 0x7B, 0x0F), // #0f7b0f
            pill_warn_bg: Rgb::new(0xFF, 0xF4, 0xCE), // #fff4ce
            pill_warn_fg: Rgb::new(0x9D, 0x5D, 0x00), // #9d5d00
            pill_err_bg: Rgb::new(0xFD, 0xE7, 0xE9), // #fde7e9
            pill_err_fg: Rgb::new(0xC4, 0x2B, 0x1C), // #c42b1c
            pill_info_bg: Rgb::new(0xE6, 0xF1, 0xFB), // #e6f1fb
            pill_info_fg: Rgb::new(0x00, 0x67, 0xC0), // #0067c0
        }
    }

    /// Curated Windows 11 Fluent Dark Mica preset.
    pub const fn dark_mica() -> Self {
        Self {
            dark: true,
            mica_base: Rgb::new(0x20, 0x22, 0x26),  // #202226
            pane_bg: Rgb::new(0x23, 0x26, 0x2B),    // #23262b
            canvas_bg: Rgb::new(0x1E, 0x1E, 0x1E),  // #1e1e1e
            callout_bg: Rgb::new(0x1C, 0x28, 0x36), // #1c2836
            code_bg: Rgb::new(0x2A, 0x2D, 0x33),    // #2a2d33
            table_stripe_bg: Rgb::new(0x24, 0x27, 0x2C), // #24272c
            outline_active_bg: Rgb::new(0x1D, 0x34, 0x4A), // #1d344a
            hover_bg: Rgb::new(0x2E, 0x32, 0x3A),   // #2e323a
            pressed_bg: Rgb::new(0x38, 0x3D, 0x47), // #383d47
            find_highlight_bg: Rgb::new(0x78, 0x60, 0x14), // #786014
            divider: Rgb::new(0x3A, 0x3D, 0x44),    // #3a3d44
            control_stroke: Rgb::new(0x8B, 0x94, 0x9E), // #8b949e (>= 5.18:1)
            text_primary: Rgb::new(0xEB, 0xED, 0xF0), // #ebedf0
            text_secondary: Rgb::new(0xA0, 0xA8, 0xB2), // #a0a8b2
            accent: Rgb::new(0x60, 0xCD, 0xFF),     // #60cdff
            accent_fg: Rgb::new(0x12, 0x12, 0x12),  // #121212
            alert_note: Rgb::new(0x60, 0xCD, 0xFF), // #60cdff
            alert_tip: Rgb::new(0x6C, 0xCB, 0x5F),  // #6ccb5f
            alert_important: Rgb::new(0xC2, 0x97, 0xFF), // #c297ff
            alert_warning: Rgb::new(0xFC, 0xE1, 0x00), // #fce100
            alert_caution: Rgb::new(0xFF, 0x99, 0xA4), // #ff99a4
            diff_add_bg: Rgb::new(0x1C, 0x42, 0x28), // #1c4228
            diff_del_bg: Rgb::new(0x52, 0x20, 0x24), // #522024
            pill_ok_bg: Rgb::new(0x1C, 0x42, 0x28), // #1c4228
            pill_ok_fg: Rgb::new(0x6C, 0xCB, 0x5F), // #6ccb5f
            pill_warn_bg: Rgb::new(0x4A, 0x3A, 0x14), // #4a3a14
            pill_warn_fg: Rgb::new(0xFC, 0xE1, 0x00), // #fce100
            pill_err_bg: Rgb::new(0x52, 0x20, 0x24), // #522024
            pill_err_fg: Rgb::new(0xFF, 0x99, 0xA4), // #ff99a4
            pill_info_bg: Rgb::new(0x1D, 0x34, 0x4A), // #1d344a
            pill_info_fg: Rgb::new(0x60, 0xCD, 0xFF), // #60cdff
        }
    }

    /// Curated Warm Paper editorial reading preset (low-glare sepia ink on warm cream stock).
    pub const fn warm_paper() -> Self {
        Self {
            dark: false,
            mica_base: Rgb::new(0xEF, 0xEA, 0xE0),  // #efeae0
            pane_bg: Rgb::new(0xF4, 0xEF, 0xE6),    // #f4efe6
            canvas_bg: Rgb::new(0xFB, 0xF8, 0xF1),  // #fbf8f1
            callout_bg: Rgb::new(0xF2, 0xEC, 0xE1), // #f2ece1
            code_bg: Rgb::new(0xF0, 0xEA, 0xE0),    // #f0eae0
            table_stripe_bg: Rgb::new(0xF5, 0xF0, 0xE6), // #f5f0e6
            outline_active_bg: Rgb::new(0xE6, 0xDF, 0xD1), // #e6dfd1
            hover_bg: Rgb::new(0xE8, 0xE1, 0xD4),   // #e8e1d4
            pressed_bg: Rgb::new(0xDD, 0xD5, 0xC5), // #ddd5c5
            find_highlight_bg: Rgb::new(0xF7, 0xDF, 0x86), // #f7df86
            divider: Rgb::new(0xDD, 0xD6, 0xC7),    // #ddd6c7
            control_stroke: Rgb::new(0x75, 0x6E, 0x62), // #756e62 (>= 4.21:1)
            text_primary: Rgb::new(0x22, 0x1F, 0x1A), // #221f1a
            text_secondary: Rgb::new(0x59, 0x53, 0x49), // #595349
            accent: Rgb::new(0x00, 0x5A, 0x9E),     // #005a9e
            accent_fg: Rgb::new(0xFF, 0xFF, 0xFF),  // #ffffff
            alert_note: Rgb::new(0x00, 0x5A, 0x9E), // #005a9e
            alert_tip: Rgb::new(0x0D, 0x6E, 0x0D),  // #0d6e0d
            alert_important: Rgb::new(0x6B, 0x3F, 0xA0), // #6b3fa0
            alert_warning: Rgb::new(0x8A, 0x4F, 0x00), // #8a4f00
            alert_caution: Rgb::new(0xB5, 0x26, 0x18), // #b52618
            diff_add_bg: Rgb::new(0xDC, 0xEF, 0xD9), // #dcefd9
            diff_del_bg: Rgb::new(0xF8, 0xDC, 0xDF), // #f8dcdf
            pill_ok_bg: Rgb::new(0xDC, 0xEF, 0xD9), // #dcefd9
            pill_ok_fg: Rgb::new(0x0D, 0x6E, 0x0D), // #0d6e0d
            pill_warn_bg: Rgb::new(0xF8, 0xEB, 0xC3), // #f8ebc3
            pill_warn_fg: Rgb::new(0x8A, 0x4F, 0x00), // #8a4f00
            pill_err_bg: Rgb::new(0xF8, 0xDC, 0xDF), // #f8dcdf
            pill_err_fg: Rgb::new(0xB5, 0x26, 0x18), // #b52618
            pill_info_bg: Rgb::new(0xDF, 0xEC, 0xF7), // #dfecf7
            pill_info_fg: Rgb::new(0x00, 0x5A, 0x9E), // #005a9e
        }
    }

    /// Resolves the appropriate preset for a `ThemeMode` given whether the OS is in dark mode.
    pub const fn for_theme(mode: ThemeMode, system_dark: bool) -> Self {
        match mode {
            ThemeMode::Light => Self::light_mica(),
            ThemeMode::Dark => Self::dark_mica(),
            ThemeMode::Paper => Self::warm_paper(),
            ThemeMode::System => {
                if system_dark {
                    Self::dark_mica()
                } else {
                    Self::light_mica()
                }
            }
        }
    }

    /// Returns a copy of this palette with a dynamic Windows DWM accent color clamped via
    /// `ensure_contrast` so `accent` passes `>= 4.5:1` against BOTH `canvas_bg` and `mica_base`,
    /// and `accent_fg` passes `>= 4.5:1` against the clamped `accent`.
    pub fn with_system_accent(mut self, accent: Rgb) -> Self {
        let prefer_darker = !self.dark;
        let constraining_bg = if prefer_darker {
            if self.canvas_bg.relative_luminance() <= self.mica_base.relative_luminance() {
                self.canvas_bg
            } else {
                self.mica_base
            }
        } else if self.canvas_bg.relative_luminance() >= self.mica_base.relative_luminance() {
            self.canvas_bg
        } else {
            self.mica_base
        };

        let mut clamped = ensure_contrast(accent, constraining_bg, 4.5, prefer_darker);
        if contrast_ratio(clamped, self.canvas_bg) < 4.5 {
            clamped = ensure_contrast(clamped, self.canvas_bg, 4.5, prefer_darker);
        }
        if contrast_ratio(clamped, self.mica_base) < 4.5 {
            clamped = ensure_contrast(clamped, self.mica_base, 4.5, prefer_darker);
        }

        let white = Rgb::new(255, 255, 255);
        let dark_ink = Rgb::new(18, 18, 18);
        let black = Rgb::new(0, 0, 0);
        let accent_fg = if contrast_ratio(white, clamped) >= 4.5 {
            white
        } else if contrast_ratio(dark_ink, clamped) >= 4.5 {
            dark_ink
        } else if contrast_ratio(white, clamped) >= contrast_ratio(black, clamped) {
            white
        } else {
            black
        };

        self.accent = clamped;
        self.accent_fg = accent_fg;
        self
    }
}

/// Scales a device-independent pixel (`dp`) dimension to physical pixels for `dpi` (base 96 DPI).
#[inline(never)]
pub const fn scale_dp(dp: i32, dpi: u32) -> i32 {
    let effective_dpi = if dpi == 0 { 96 } else { dpi };
    ((dp as i64 * effective_dpi as i64 + 48) / 96) as i32
}

/// Fluent 2 DPI-scaled layout and ergonomic hit-target metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutMetrics {
    pub dpi: u32,
    pub tab_bar_h: i32,
    pub command_bar_h: i32,
    pub status_bar_h: i32,
    pub find_bar_h: i32,
    pub find_bar_replace_h: i32,
    pub min_hit_target: i32,
    pub outline_w: i32,
    pub outline_header_h: i32,
    pub outline_row_h: i32,
    pub reader_max_col_w: i32,
    pub reader_min_col_w: i32,
    pub reader_side_pad: i32,
    pub checkbox_visual: i32,
    pub checkbox_hit: i32,
    pub compact_tab_breakpoint: i32,
    pub outline_auto_collapse_w: i32,
    pub split_outline_auto_collapse_w: i32,
    pub min_window_w: i32,
    pub min_window_h: i32,
}

impl LayoutMetrics {
    /// Computes all Fluent 2 layout metrics scaled cleanly for the given monitor `dpi`.
    pub const fn for_dpi(dpi: u32) -> Self {
        let effective_dpi = if dpi == 0 { 96 } else { dpi };
        Self {
            dpi: effective_dpi,
            tab_bar_h: scale_dp(40, effective_dpi),
            command_bar_h: scale_dp(36, effective_dpi),
            status_bar_h: scale_dp(28, effective_dpi),
            find_bar_h: scale_dp(42, effective_dpi),
            find_bar_replace_h: scale_dp(80, effective_dpi),
            min_hit_target: scale_dp(32, effective_dpi),
            outline_w: scale_dp(248, effective_dpi),
            outline_header_h: scale_dp(36, effective_dpi),
            outline_row_h: scale_dp(34, effective_dpi),
            reader_max_col_w: scale_dp(740, effective_dpi),
            reader_min_col_w: scale_dp(320, effective_dpi),
            reader_side_pad: scale_dp(24, effective_dpi),
            checkbox_visual: scale_dp(18, effective_dpi),
            checkbox_hit: scale_dp(32, effective_dpi),
            compact_tab_breakpoint: scale_dp(720, effective_dpi),
            outline_auto_collapse_w: scale_dp(720, effective_dpi),
            split_outline_auto_collapse_w: scale_dp(880, effective_dpi),
            min_window_w: scale_dp(480, effective_dpi),
            min_window_h: scale_dp(320, effective_dpi),
        }
    }
}

/// Font size, line-height (leading), and weight specification in `dp`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeSpec {
    pub size_dp: f32,
    pub line_height_dp: f32,
    pub weight: u16,
}

impl TypeSpec {
    /// Computes the DPI- and zoom-scaled pixel height (`>= 9px`).
    #[inline(never)]
    pub fn scaled_px(&self, dpi: u32, zoom_percent: i32) -> i32 {
        let dpi_scale = (dpi.clamp(72, 384) as f32) / 96.0;
        let zoom_scale = (zoom_percent.clamp(25, 500) as f32) / 100.0;
        ((self.size_dp * dpi_scale * zoom_scale).round() as i32).max(9)
    }

    /// Returns the line-height ratio (`line_height_dp / size_dp`).
    pub fn leading_ratio(&self) -> f32 {
        self.line_height_dp / self.size_dp
    }
}

/// Optical-size Fluent 2 font family preferences (primary, fallback) and type ramp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeScale {
    pub display_font: (&'static str, &'static str),
    pub text_font: (&'static str, &'static str),
    pub small_font: (&'static str, &'static str),
    pub mono_font: (&'static str, &'static str),
    pub icon_font: (&'static str, &'static str),
    pub h1: TypeSpec,
    pub h2: TypeSpec,
    pub h3: TypeSpec,
    pub h4: TypeSpec,
    pub body: TypeSpec,
    pub code: TypeSpec,
    pub ui: TypeSpec,
    pub small: TypeSpec,
}

impl TypeScale {
    /// Returns the canonical Fluent 2 + Windows 11 optical-size typography ramp.
    pub const fn canonical() -> Self {
        Self {
            display_font: ("Segoe UI Variable Display", "Segoe UI"),
            text_font: ("Segoe UI Variable Text", "Segoe UI"),
            small_font: ("Segoe UI Variable Small", "Segoe UI"),
            mono_font: ("Cascadia Mono", "Consolas"),
            icon_font: ("Segoe Fluent Icons", "Segoe MDL2 Assets"),
            h1: TypeSpec {
                size_dp: 28.0,
                line_height_dp: 36.0,
                weight: 700,
            },
            h2: TypeSpec {
                size_dp: 22.0,
                line_height_dp: 29.0,
                weight: 700,
            },
            h3: TypeSpec {
                size_dp: 18.0,
                line_height_dp: 25.0,
                weight: 600,
            },
            h4: TypeSpec {
                size_dp: 16.0,
                line_height_dp: 23.0,
                weight: 600,
            },
            body: TypeSpec {
                size_dp: 15.0,
                line_height_dp: 24.0,
                weight: 400,
            },
            code: TypeSpec {
                size_dp: 13.5,
                line_height_dp: 21.0,
                weight: 400,
            },
            ui: TypeSpec {
                size_dp: 13.0,
                line_height_dp: 18.0,
                weight: 400,
            },
            small: TypeSpec {
                size_dp: 12.0,
                line_height_dp: 16.0,
                weight: 400,
            },
        }
    }
}

impl Default for TypeScale {
    fn default() -> Self {
        Self::canonical()
    }
}

/// Returns the muted foreground CSS hex token used to dim inactive paragraphs in Focus Mode.
pub const fn focus_dim_hex(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Dark => "#5c6370",
        ThemeMode::Light | ThemeMode::System => "#9aa0a6",
        ThemeMode::Paper => "#a39b8b",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_149_focus_dim_hex_tokens() {
        let dark = focus_dim_hex(ThemeMode::Dark);
        let light = focus_dim_hex(ThemeMode::Light);
        let system = focus_dim_hex(ThemeMode::System);
        let paper = focus_dim_hex(ThemeMode::Paper);
        assert_eq!(light, system);
        assert_ne!(dark, light);
        assert_ne!(light, paper);
        assert_ne!(dark, paper);
        for hex in [dark, light, paper] {
            assert_eq!(hex.len(), 7);
            assert!(hex.starts_with('#'));
            assert!(hex[1..].bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
}
