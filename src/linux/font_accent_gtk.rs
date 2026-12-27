//! Linux GTK 3 Font Picker & Accent Mode (`IDM_EDIT_FONT`, `IDM_VIEW_ACCENT_SYSTEM`, `IDM_VIEW_ACCENT_PRESET`).
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use notezero::core::design_tokens::{Rgb, SemanticPalette};
use notezero::core::settings::{AccentMode, Settings, ThemeMode};

use crate::linux::gtk_ffi::{cstr, GPointer, GtkWidget, SuppressChangeGuard};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::{settings_io_gtk, LinuxApp};

static FONT_DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

struct FontDialogOpenGuard;

impl FontDialogOpenGuard {
    fn try_enter() -> Option<Self> {
        FONT_DIALOG_OPEN
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for FontDialogOpenGuard {
    fn drop(&mut self) {
        FONT_DIALOG_OPEN.store(false, Ordering::Release);
    }
}

struct GtkDialogDestroyGuard {
    widget: GtkWidget,
    destroy_fn: unsafe extern "C" fn(GtkWidget),
}

impl Drop for GtkDialogDestroyGuard {
    fn drop(&mut self) {
        if !self.widget.is_null() {
            unsafe {
                (self.destroy_fn)(self.widget);
            }
        }
    }
}

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;
const GTK_RESPONSE_OK: c_int = -5;
const MIN_FONT_PT: i32 = 8;
const MAX_FONT_PT: i32 = 72;
const MAX_FONT_NAME_CHARS: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GdkRgba {
    red: f64,
    green: f64,
    blue: f64,
    alpha: f64,
}

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

struct FontAccentFfi {
    gtk_widget_get_style_context: unsafe extern "C" fn(GtkWidget) -> GPointer,
    gtk_style_context_lookup_color:
        unsafe extern "C" fn(GPointer, *const c_char, *mut GdkRgba) -> c_int,
    gtk_font_chooser_dialog_new: unsafe extern "C" fn(*const c_char, GtkWidget) -> GtkWidget,
    gtk_font_chooser_set_font: unsafe extern "C" fn(GtkWidget, *const c_char),
    gtk_font_chooser_get_font: unsafe extern "C" fn(GtkWidget) -> *mut c_char,
    gtk_dialog_run: unsafe extern "C" fn(GtkWidget) -> c_int,
    gtk_widget_destroy: unsafe extern "C" fn(GtkWidget),
    g_free: unsafe extern "C" fn(GPointer),
    pango_font_family_get_type: Option<unsafe extern "C" fn() -> usize>,
    pango_font_face_get_type: Option<unsafe extern "C" fn() -> usize>,
}

// SAFETY: Function pointers resolved from `libgtk-3.so.0` are process-global and immutable.
unsafe impl Sync for FontAccentFfi {}
unsafe impl Send for FontAccentFfi {}

unsafe fn load_sym<T>(handle: *mut c_void, name: &[u8]) -> Option<T> {
    let ptr = dlsym(handle, name.as_ptr().cast());
    if ptr.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&ptr))
    }
}

fn font_accent_ffi() -> Option<&'static FontAccentFfi> {
    static FFI: OnceLock<Option<FontAccentFfi>> = OnceLock::new();
    FFI.get_or_init(|| unsafe {
        let handle = dlopen(c"libgtk-3.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL);
        if handle.is_null() {
            return None;
        }
        let pango_handle = dlopen(c"libpango-1.0.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL);
        let load_pango = |sym: &[u8]| -> Option<unsafe extern "C" fn() -> usize> {
            if pango_handle.is_null() {
                load_sym(handle, sym)
            } else {
                load_sym(pango_handle, sym).or_else(|| load_sym(handle, sym))
            }
        };
        Some(FontAccentFfi {
            gtk_widget_get_style_context: load_sym(handle, b"gtk_widget_get_style_context\0")?,
            gtk_style_context_lookup_color: load_sym(handle, b"gtk_style_context_lookup_color\0")?,
            gtk_font_chooser_dialog_new: load_sym(handle, b"gtk_font_chooser_dialog_new\0")?,
            gtk_font_chooser_set_font: load_sym(handle, b"gtk_font_chooser_set_font\0")?,
            gtk_font_chooser_get_font: load_sym(handle, b"gtk_font_chooser_get_font\0")?,
            gtk_dialog_run: load_sym(handle, b"gtk_dialog_run\0")?,
            gtk_widget_destroy: load_sym(handle, b"gtk_widget_destroy\0")?,
            g_free: load_sym(handle, b"g_free\0")?,
            pango_font_family_get_type: load_pango(b"pango_font_family_get_type\0"),
            pango_font_face_get_type: load_pango(b"pango_font_face_get_type\0"),
        })
    })
    .as_ref()
}

/// Ensures `PangoFontFamily` and `PangoFontFace` GTypes are registered with GObject before
/// `GtkFontChooserDialog` parses its internal `GtkBuilder` template under `RTLD_LOCAL` (#207).
pub(crate) fn ensure_pango_font_chooser_gtypes() -> bool {
    let Some(ffi) = font_accent_ffi() else {
        return false;
    };
    let (Some(fam_fn), Some(face_fn)) =
        (ffi.pango_font_family_get_type, ffi.pango_font_face_get_type)
    else {
        return false;
    };
    unsafe {
        let family_ty = std::hint::black_box(fam_fn());
        let face_ty = std::hint::black_box(face_fn());
        family_ty != 0 && face_ty != 0
    }
}

/// Sanitizes a font family name for safe interpolation into GTK 3 CSS `font-family` rules.
pub(crate) fn sanitize_css_font_family(font_name: &str) -> String {
    let primary = font_name
        .split(',')
        .find(|part| !part.trim().is_empty())
        .unwrap_or("");
    let cleaned: String = primary
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '\'' | '"' | '\\' | ';' | '{' | '}' | ',' | '(' | ')')
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(MAX_FONT_NAME_CHARS).collect();
    let trimmed = truncated.trim();
    if trimmed.is_empty() {
        "monospace".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn is_pango_style_token(tok: &str) -> bool {
    const STYLES: &str = "regular normal roman bold semibold semi-bold demibold demi-bold \
        extrabold extra-bold ultrabold ultra-bold heavy black light extralight extra-light \
        ultralight ultra-light thin medium book italic oblique condensed semi-condensed \
        semicondensed extra-condensed ultra-condensed expanded semi-expanded extra-expanded \
        ultra-expanded";
    STYLES
        .split_ascii_whitespace()
        .any(|s| tok.eq_ignore_ascii_case(s))
}

/// Parses a Pango font description string (e.g. `"JetBrains Mono Bold 12"`, `"Noto Sans, 12"`,
/// `"JetBrains Mono 12px"`, `"Ubuntu Mono 13.5"`) returned by `gtk_font_chooser_get_font` into
/// `(sanitized_family, clamped_pt_size)`.
pub(crate) fn parse_pango_font_description(desc: &str) -> Option<(String, i32)> {
    let mut tokens: Vec<&str> = desc.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    let size_tok = tokens.pop()?;
    let (num_str, is_px) = if size_tok.len() > 2
        && size_tok.is_char_boundary(size_tok.len() - 2)
        && size_tok[size_tok.len() - 2..].eq_ignore_ascii_case("px")
    {
        (&size_tok[..size_tok.len() - 2], true)
    } else {
        (size_tok, false)
    };
    let size_f: f64 = num_str.parse().ok()?;
    if !size_f.is_finite() || size_f <= 0.0 {
        return None;
    }
    let pt_f = if is_px { size_f * 3.0 / 4.0 } else { size_f };
    let pt = (pt_f.round() as i32).clamp(MIN_FONT_PT, MAX_FONT_PT);
    let mut cleaned_tokens: Vec<&str> = tokens
        .into_iter()
        .map(|t| t.trim_matches(','))
        .filter(|t| !t.is_empty())
        .collect();
    if cleaned_tokens.is_empty() {
        return None;
    }
    while cleaned_tokens.len() > 1
        && cleaned_tokens
            .last()
            .is_some_and(|t| is_pango_style_token(t))
    {
        cleaned_tokens.pop();
    }
    let raw_family = cleaned_tokens.join(" ");
    let family = sanitize_css_font_family(&raw_family);
    if family.is_empty() {
        return None;
    }
    Some((family, pt))
}

/// Formats a Pango font description (`"<family> <pt>"`) to initialize `GtkFontChooserDialog`.
pub(crate) fn format_pango_font_description(font_name: &str, font_size: i32) -> String {
    let family = sanitize_css_font_family(font_name);
    let pt = font_size.clamp(MIN_FONT_PT, MAX_FONT_PT);
    format!("{family} {pt}")
}

/// Computes the effective GTK CSS pixel font size from `font_size_pt` (96 DPI: `pt * 4 / 3`)
/// scaled by `zoom_pct` (`50..=300`), floored at `8px`.
pub(crate) fn effective_font_px(font_size_pt: i32, zoom_pct: i32) -> i32 {
    let pt = font_size_pt.clamp(MIN_FONT_PT, MAX_FONT_PT);
    let base_px = (pt * 4 + 1) / 3;
    ((base_px * zoom_pct.clamp(50, 300)) / 100).max(8)
}

/// Resolves `SemanticPalette` for Linux GTK 3 from `ThemeMode`, `AccentMode`, and optional
/// desktop system accent color, applying WCAG contrast clamping when `AccentMode::System` is set.
pub(crate) fn resolve_linux_palette(
    theme: ThemeMode,
    accent_mode: AccentMode,
    system_accent: Option<Rgb>,
) -> SemanticPalette {
    let mut pal = match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    };
    if accent_mode == AccentMode::System {
        if let Some(rgb) = system_accent {
            pal = pal.with_system_accent(rgb);
        }
    }
    pal
}

/// Builds the GTK 3 CSS stylesheet for `theme`, `zoom_pct`, `settings` (`font_name`, `font_size`,
/// `accent_mode`), and optional desktop `system_accent`.
pub(crate) fn build_css_for_settings(
    theme: ThemeMode,
    zoom_pct: i32,
    settings: &Settings,
    system_accent: Option<Rgb>,
) -> String {
    let p = resolve_linux_palette(theme, settings.accent_mode, system_accent);
    let font_px = effective_font_px(settings.font_size, zoom_pct);
    let family = sanitize_css_font_family(&settings.font_name);
    let font_decl = if family.eq_ignore_ascii_case("monospace") {
        "monospace".to_owned()
    } else {
        format!("'{family}', monospace")
    };
    format!(
        "window, box, notebook, headerbar {{ background-color: {mica}; color: {fg}; }}\n\
         textview, textview text {{ background-color: {canvas}; color: {fg}; font-family: {font_decl}; font-size: {font_px}px; }}\n\
         headerbar button, box button {{ background: {surface}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 10px; }}\n\
         headerbar button:hover, box button:hover {{ background: {hover}; }}\n\
         notebook header {{ background-color: {mica}; border-bottom: 1px solid {border}; }}\n\
         notebook tab {{ padding: 6px 12px; color: {muted}; }}\n\
         notebook tab:checked {{ background-color: {canvas}; color: {fg}; border-bottom: 2px solid {accent}; }}\n\
         entry {{ background-color: {canvas}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 8px; }}\n",
        mica = p.mica_base.to_css_hex(),
        canvas = p.canvas_bg.to_css_hex(),
        surface = p.pane_bg.to_css_hex(),
        hover = p.hover_bg.to_css_hex(),
        border = p.control_stroke.to_css_hex(),
        fg = p.text_primary.to_css_hex(),
        muted = p.text_secondary.to_css_hex(),
        accent = p.accent.to_css_hex(),
    )
}

unsafe fn detect_gtk_system_accent(window: GtkWidget) -> Option<Rgb> {
    if window.is_null() {
        return None;
    }
    let ffi = font_accent_ffi()?;
    let ctx = (ffi.gtk_widget_get_style_context)(window);
    if ctx.is_null() {
        return None;
    }
    for name in [
        "theme_selected_bg_color",
        "accent_bg_color",
        "selected_bg_color",
    ] {
        let cname = cstr(name);
        let mut rgba = GdkRgba::default();
        if (ffi.gtk_style_context_lookup_color)(ctx, cname.as_ptr(), &mut rgba) != 0
            && rgba.alpha.is_finite()
            && rgba.alpha > 0.0
            && rgba.red.is_finite()
            && rgba.green.is_finite()
            && rgba.blue.is_finite()
        {
            let to_u8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            return Some(Rgb::new(
                to_u8(rgba.red),
                to_u8(rgba.green),
                to_u8(rgba.blue),
            ));
        }
    }
    None
}

/// Builds the live GTK 3 CSS stylesheet for `app`, querying GTK desktop accent color when
/// `app.settings.accent_mode == AccentMode::System`.
///
/// SAFETY: Caller must pass a valid `&LinuxApp` with initialized GTK window handle.
pub(crate) unsafe fn build_css_for_app(app: &LinuxApp) -> String {
    let sys_accent = if app.settings.accent_mode == AccentMode::System {
        detect_gtk_system_accent(app.window)
    } else {
        None
    };
    build_css_for_settings(app.theme, app.zoom_pct, &app.settings, sys_accent)
}

unsafe fn save_settings_suffix(app: &mut LinuxApp) -> &'static str {
    let next = settings_io_gtk::build_updated_settings(
        &app.settings,
        &settings_io_gtk::LinuxSettingsSnapshot {
            theme: app.theme,
            theme_overridden: app.theme_overridden,
            mode: app.user_mode,
            zoom_pct: app.zoom_pct,
            word_wrap: app.word_wrap,
            spellcheck_enabled: app.spellcheck_enabled,
            mask_secrets: app.mask_secrets,
            sync_scroll: app.settings.sync_scroll,
        },
    );
    app.settings = next;
    let failed = !app.benchmark_exit
        && settings_io_gtk::settings_file_path()
            .is_some_and(|p| settings_io_gtk::save_settings_to_path(&p, &app.settings).is_err());
    if failed {
        " (settings.ini save failed)"
    } else {
        ""
    }
}

/// Switches Linux GTK 3 accent mode (`AccentMode::System` or `AccentMode::Preset`), refreshes
/// live CSS across all tabs, persists `settings.ini`, and updates the status bar notice
/// (Win32 `IDM_VIEW_ACCENT_SYSTEM` / `IDM_VIEW_ACCENT_PRESET` parity).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn set_accent_mode_active(app: &mut LinuxApp, mode: AccentMode) {
    app.settings.accent_mode = mode;
    app.apply_theme();
    let suffix = save_settings_suffix(app);
    let label = match mode {
        AccentMode::System => "Accent: System (OS theme)",
        AccentMode::Preset => "Accent: Preset (NoteZero)",
    };
    set_status_notice(app, &format!("{label}{suffix}."));
}

/// Opens the native GTK 3 `GtkFontChooserDialog` (Win32 `IDM_EDIT_FONT` parity).
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn choose_font_active(app: &mut LinuxApp) {
    let Some(_open_guard) = FontDialogOpenGuard::try_enter() else {
        return;
    };
    let Some(ffi) = font_accent_ffi() else {
        set_status_notice(app, "Font picker unavailable on this GTK runtime.");
        return;
    };
    if !ensure_pango_font_chooser_gtypes() {
        set_status_notice(app, "Font picker unavailable on this GTK runtime.");
        return;
    }
    let title = cstr("Choose Font — NoteZero");
    let dlg = (ffi.gtk_font_chooser_dialog_new)(title.as_ptr(), app.window);
    if dlg.is_null() {
        set_status_notice(app, "Unable to open font picker dialog.");
        return;
    }
    let chosen = {
        let _destroy_guard = GtkDialogDestroyGuard {
            widget: dlg,
            destroy_fn: ffi.gtk_widget_destroy,
        };
        let _suppress = SuppressChangeGuard::enter();
        let init_desc = cstr(&format_pango_font_description(
            &app.settings.font_name,
            app.settings.font_size,
        ));
        (ffi.gtk_font_chooser_set_font)(dlg, init_desc.as_ptr());
        let resp = (ffi.gtk_dialog_run)(dlg);
        if resp == GTK_RESPONSE_OK {
            let raw = (ffi.gtk_font_chooser_get_font)(dlg);
            if raw.is_null() {
                None
            } else {
                let s = CStr::from_ptr(raw).to_string_lossy().into_owned();
                (ffi.g_free)(raw.cast());
                parse_pango_font_description(&s)
            }
        } else {
            None
        }
    };

    if let Some((family, pt)) = chosen {
        app.settings.font_name = family.clone();
        app.settings.font_size = pt;
        app.apply_theme();
        let suffix = save_settings_suffix(app);
        set_status_notice(app, &format!("Font: {family} {pt}pt{suffix}."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_font_and_accent_parity() {
        // 1. CSS font family sanitization blocks injection chars, commas, parens, control chars.
        assert_eq!(sanitize_css_font_family("JetBrains Mono"), "JetBrains Mono");
        assert_eq!(
            sanitize_css_font_family("JetBrains Mono, monospace"),
            "JetBrains Mono"
        );
        assert_eq!(
            sanitize_css_font_family("  Fira'Code\"; } body (x) \\ \0\r\n  "),
            "FiraCode body x"
        );
        assert_eq!(sanitize_css_font_family("   \n\t  "), "monospace");
        assert_eq!(
            sanitize_css_font_family(&"A".repeat(100)).chars().count(),
            MAX_FONT_NAME_CHARS
        );

        // 2. Pango font description parsing handles styles, commas, px units, clamping, & bad sizes.
        assert_eq!(
            parse_pango_font_description("JetBrains Mono 12"),
            Some(("JetBrains Mono".to_owned(), 12))
        );
        assert_eq!(
            parse_pango_font_description("Noto Sans, 12"),
            Some(("Noto Sans".to_owned(), 12))
        );
        assert_eq!(
            parse_pango_font_description("JetBrains Mono 12px"),
            Some(("JetBrains Mono".to_owned(), 9))
        );
        assert_eq!(
            parse_pango_font_description("Fira Code 16PX"),
            Some(("Fira Code".to_owned(), 12))
        );
        assert_eq!(
            parse_pango_font_description("Fira Code Semi-Bold Italic 14.4"),
            Some(("Fira Code".to_owned(), 14))
        );
        assert_eq!(
            parse_pango_font_description("Ubuntu Mono Regular 4"),
            Some(("Ubuntu Mono".to_owned(), MIN_FONT_PT))
        );
        assert_eq!(
            parse_pango_font_description("Cascadia Mono Bold 120"),
            Some(("Cascadia Mono".to_owned(), MAX_FONT_PT))
        );
        assert_eq!(
            parse_pango_font_description("Book 11"),
            Some(("Book".to_owned(), 11))
        );
        assert_eq!(parse_pango_font_description("OnlyFamily"), None);
        assert_eq!(parse_pango_font_description("BadSize 0"), None);
        assert_eq!(parse_pango_font_description("BadSize -10"), None);
        assert_eq!(parse_pango_font_description("BadSize NaN"), None);
        assert_eq!(parse_pango_font_description("BadSize inf"), None);
        assert_eq!(parse_pango_font_description("BadSize -inf"), None);

        // 3. Formatting Pango font description clamps size and sanitizes family.
        assert_eq!(
            format_pango_font_description("DejaVu Sans Mono", 13),
            "DejaVu Sans Mono 13"
        );
        assert_eq!(format_pango_font_description("", 2), "monospace 8");
        assert_eq!(format_pango_font_description("Inter", 99), "Inter 72");

        // 4. Effective pixel sizing respects font_size_pt and zoom_pct with 8px floor & upper bound.
        assert_eq!(effective_font_px(12, 100), 16);
        assert_eq!(effective_font_px(11, 125), 18);
        assert_eq!(effective_font_px(12, 150), 24);
        assert_eq!(effective_font_px(8, 50), 8);
        assert_eq!(effective_font_px(72, 300), 288);

        // 5. AccentMode::System applies WCAG-clamped system accent across Dark/Light/Paper,
        //    falls back to preset when system_accent is None, and Preset ignores system_accent.
        let custom_sys = Rgb::new(220, 40, 120);
        for (mode, base) in [
            (ThemeMode::Dark, SemanticPalette::dark_mica()),
            (ThemeMode::Light, SemanticPalette::light_mica()),
            (ThemeMode::Paper, SemanticPalette::warm_paper()),
        ] {
            let p_preset = resolve_linux_palette(mode, AccentMode::Preset, Some(custom_sys));
            let p_sys_none = resolve_linux_palette(mode, AccentMode::System, None);
            let p_sys_some = resolve_linux_palette(mode, AccentMode::System, Some(custom_sys));
            assert_eq!(p_preset.accent, base.accent);
            assert_eq!(p_sys_none.accent, base.accent);
            assert_ne!(p_preset.accent, p_sys_some.accent);
            assert_eq!(
                p_sys_some.accent,
                base.with_system_accent(custom_sys).accent
            );
        }
        let p_preset = resolve_linux_palette(ThemeMode::Dark, AccentMode::Preset, Some(custom_sys));
        let p_system = resolve_linux_palette(ThemeMode::Dark, AccentMode::System, Some(custom_sys));

        // 6. Generated CSS embeds sanitized font-family, scaled font-size, and active accent hex.
        let mut s = settings_io_gtk::linux_default_settings();
        s.font_name = "JetBrains Mono".to_owned();
        s.font_size = 12;
        s.accent_mode = AccentMode::System;
        let css_sys = build_css_for_settings(ThemeMode::Dark, 100, &s, Some(custom_sys));
        assert!(css_sys.contains("font-family: 'JetBrains Mono', monospace;"));
        assert!(css_sys.contains("font-size: 16px;"));
        assert!(css_sys.contains(&p_system.accent.to_css_hex()));

        s.accent_mode = AccentMode::Preset;
        s.font_name = "monospace".to_owned();
        let css_pre = build_css_for_settings(ThemeMode::Dark, 100, &s, Some(custom_sys));
        assert!(css_pre.contains("font-family: monospace;"));
        assert!(css_pre.contains(&p_preset.accent.to_css_hex()));

        // 7. font_name, font_size, and accent_mode survive settings INI roundtrip & malformed fallback.
        s.font_name = "Fira Code".to_owned();
        s.font_size = 13;
        s.accent_mode = AccentMode::Preset;
        let parsed = Settings::parse_ini(&s.to_ini());
        assert_eq!(parsed.font_name, "Fira Code");
        assert_eq!(parsed.font_size, 13);
        assert_eq!(parsed.accent_mode, AccentMode::Preset);

        let malformed = Settings::parse_ini("font_name=\nfont_size=0\naccent_mode=bogus\n");
        assert_eq!(malformed.font_name, Settings::default().font_name);
        assert_eq!(malformed.accent_mode, AccentMode::System);
        assert_eq!(effective_font_px(malformed.font_size, 100), 11);
    }

    #[test]
    fn issue_207_pango_font_chooser_gtypes_register_under_rtld_local() {
        assert!(is_pango_style_token("Semi-Bold"));
        assert!(is_pango_style_token("Ultra-Expanded"));
        assert!(!is_pango_style_token(""));
        assert!(!is_pango_style_token("Mono"));
        let gtk = unsafe { dlopen(c"libgtk-3.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if gtk.is_null() {
            return;
        }
        assert!(font_accent_ffi().is_some());
        assert!(ensure_pango_font_chooser_gtypes());
        assert!(ensure_pango_font_chooser_gtypes());
        let gobj = unsafe { dlopen(c"libgobject-2.0.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        let src = if gobj.is_null() { gtk } else { gobj };
        type GTypeFromName = unsafe extern "C" fn(*const c_char) -> usize;
        let Some(from_name): Option<GTypeFromName> =
            (unsafe { load_sym(src, b"g_type_from_name\0") })
        else {
            panic!("g_type_from_name missing from libgobject-2.0.so.0");
        };
        assert_ne!(unsafe { from_name(c"PangoFontFamily".as_ptr()) }, 0);
        assert_ne!(unsafe { from_name(c"PangoFontFace".as_ptr()) }, 0);
    }
}
