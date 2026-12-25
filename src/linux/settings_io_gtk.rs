//! Persistent `settings.ini` load/save for Linux GTK 3 using `notezero::core::settings::Settings`.
//!
//! Resolves `<exe_dir>/settings.ini` in portable mode (`--portable`, `notezero.portable`, or
//! `portable.txt`), otherwise `$XDG_CONFIG_HOME/notezero/settings.ini` (fallback
//! `$HOME/.config/notezero/settings.ini`). Writes atomically via `session_io::atomic_write_file`
//! and skips all disk I/O during `--benchmark-exit` or when no persisted preference changed.

use std::ffi::c_int;
use std::path::{Path, PathBuf};

use notezero::core::settings::{ReaderMode, Settings, ThemeMode};

use crate::linux::gtk_ffi::GtkLib;
use crate::linux::{session_io, LinuxApp};

/// Resolved Linux GTK 3 startup preferences derived from loaded `Settings` + CLI overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinuxLaunchPrefs {
    pub(crate) theme: ThemeMode,
    pub(crate) theme_overridden: bool,
    pub(crate) mode: ReaderMode,
    pub(crate) zoom_pct: i32,
    pub(crate) word_wrap: bool,
    pub(crate) spellcheck_enabled: bool,
    pub(crate) mask_secrets: bool,
    pub(crate) sync_scroll: bool,
    pub(crate) window_w: i32,
    pub(crate) window_h: i32,
}

/// Returns `Settings` initialized with Linux GTK 3's default startup preferences
/// (Dark theme, Split View, 1120×740 window, Word Wrap ON, Spellcheck ON, Secret Shield ON).
pub(crate) fn linux_default_settings() -> Settings {
    Settings {
        theme: ThemeMode::Dark,
        reader_mode: ReaderMode::Split,
        window_w: 1120,
        window_h: 740,
        ..Settings::default()
    }
}

/// Pure-Rust settings path resolver (unit-testable without mutating process env):
/// returns `<exe_dir>/settings.ini` in portable mode, otherwise
/// `$XDG_CONFIG_HOME/notezero/settings.ini` (fallback `$HOME/.config/notezero/settings.ini`).
pub(crate) fn resolve_settings_file_path(
    portable_flag: bool,
    exe_dir: Option<&Path>,
    xdg_config_home: Option<&Path>,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        if portable_flag
            || dir.join("notezero.portable").exists()
            || dir.join("portable.txt").exists()
        {
            return Some(dir.join("settings.ini"));
        }
    }
    let base = xdg_config_home
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| home_dir.map(|h| h.join(".config")))?;
    Some(base.join("notezero").join("settings.ini"))
}

/// Resolves the active Linux `settings.ini` path without creating directories.
pub(crate) fn settings_file_path() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_settings_file_path(
        session_io::is_portable_mode(),
        exe_dir.as_deref(),
        xdg.as_deref(),
        home.as_deref(),
    )
}

/// Loads `Settings` from `path`, falling back to `linux_default_settings()` if missing/unreadable.
pub(crate) fn load_settings_from_path(path: &Path) -> Settings {
    match std::fs::read_to_string(path) {
        Ok(raw) => Settings::parse_ini(&raw),
        Err(_) => linux_default_settings(),
    }
}

/// Loads startup `Settings` for Linux GTK 3 (returns defaults without touching disk in benchmark mode).
pub(crate) fn load_startup_settings(benchmark_exit: bool) -> Settings {
    if benchmark_exit {
        return linux_default_settings();
    }
    settings_file_path()
        .map(|p| load_settings_from_path(&p))
        .unwrap_or_else(linux_default_settings)
}

/// Computes effective launch preferences from `loaded` `Settings` and an optional CLI `--theme`.
/// Marks `theme_overridden = true` whenever a CLI override is supplied OR `loaded.theme` is
/// `ThemeMode::System` (mapped to `Dark` on GTK 3) so saving other preferences never overwrites
/// a saved `theme=System` until the user explicitly cycles the theme.
pub(crate) fn resolve_launch_prefs(
    loaded: &Settings,
    theme_override: Option<ThemeMode>,
) -> LinuxLaunchPrefs {
    let theme = match theme_override.unwrap_or(loaded.theme) {
        ThemeMode::System => ThemeMode::Dark,
        other => other,
    };
    LinuxLaunchPrefs {
        theme,
        theme_overridden: theme_override.is_some() || loaded.theme == ThemeMode::System,
        mode: loaded.reader_mode,
        zoom_pct: loaded.zoom_percent.clamp(25, 500),
        word_wrap: loaded.word_wrap,
        spellcheck_enabled: loaded.spellcheck_enabled,
        mask_secrets: loaded.mask_secrets,
        sync_scroll: loaded.sync_scroll,
        window_w: loaded.window_w.clamp(320, 7680),
        window_h: loaded.window_h.clamp(240, 4320),
    }
}

/// Live Linux GTK 3 preference snapshot used to update `Settings` cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinuxSettingsSnapshot {
    pub(crate) theme: ThemeMode,
    pub(crate) theme_overridden: bool,
    pub(crate) mode: ReaderMode,
    pub(crate) zoom_pct: i32,
    pub(crate) word_wrap: bool,
    pub(crate) spellcheck_enabled: bool,
    pub(crate) mask_secrets: bool,
    pub(crate) sync_scroll: bool,
}

/// Returns a copy of `base` updated with live Linux GTK 3 preferences, preserving all untouched
/// cross-platform fields (`font_name`, `auto_save`, `recent_files`, etc.) and keeping `base.theme`
/// intact while a CLI `--theme` override is active (`theme_overridden == true`).
pub(crate) fn build_updated_settings(base: &Settings, snap: &LinuxSettingsSnapshot) -> Settings {
    let mut next = base.clone();
    if !snap.theme_overridden {
        next.theme = snap.theme;
    }
    next.reader_mode = snap.mode;
    next.zoom_percent = snap.zoom_pct.clamp(25, 500);
    next.word_wrap = snap.word_wrap;
    next.spellcheck_enabled = snap.spellcheck_enabled;
    next.mask_secrets = snap.mask_secrets;
    next.sync_scroll = snap.sync_scroll;
    next
}

/// Atomically saves `settings` to `path`, creating parent directories as needed.
pub(crate) fn save_settings_to_path(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let ini = settings.to_ini();
    session_io::atomic_write_file(path, ini.as_bytes())
}

/// Idempotently persists changed Linux GTK 3 preferences to `settings.ini`.
/// Uses `app.user_mode` (never programmatic `app.mode` transitions) and skips disk I/O
/// during `--benchmark-exit` or when live preferences already match `app.settings`.
pub(crate) fn persist_settings(app: &mut LinuxApp) {
    if app.benchmark_exit {
        return;
    }
    let snap = LinuxSettingsSnapshot {
        theme: app.theme,
        theme_overridden: app.theme_overridden,
        mode: app.user_mode,
        zoom_pct: app.zoom_pct,
        word_wrap: app.word_wrap,
        spellcheck_enabled: app.spellcheck_enabled,
        mask_secrets: app.mask_secrets,
        sync_scroll: app.sync_scroll_enabled,
    };
    let next = build_updated_settings(&app.settings, &snap);
    if next == app.settings {
        return;
    }
    if let Some(path) = settings_file_path() {
        if save_settings_to_path(&path, &next).is_ok() {
            app.settings = next;
        }
    }
}

/// Applies a user-initiated view-mode change, updating `user_mode` and persisting `settings.ini`.
pub(crate) unsafe fn apply_user_mode(app: &mut LinuxApp, mode: ReaderMode) {
    app.mode = mode;
    app.user_mode = mode;
    app.apply_mode_to_all_tabs();
    persist_settings(app);
}

/// Applies a user-initiated zoom change and persists `settings.ini`.
pub(crate) unsafe fn apply_user_zoom(app: &mut LinuxApp, zoom_pct: i32) {
    app.zoom_pct = zoom_pct;
    app.apply_theme();
    persist_settings(app);
}

/// Checks for an active X11/Wayland display, dynamically loads `libgtk-3`, and runs `gtk_init_check`.
pub(crate) fn init_gtk_display() -> Option<GtkLib> {
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
    if !has_display {
        eprintln!(
            "NoteZero: no DISPLAY or WAYLAND_DISPLAY set (use --export-html or --help in headless mode)"
        );
        return None;
    }
    let gtk = match GtkLib::load() {
        Ok(g) => g,
        Err(err) => {
            eprintln!("NoteZero Linux GUI error: {err}");
            return None;
        }
    };
    unsafe {
        let mut argc: c_int = 0;
        let mut argv: *mut *mut std::ffi::c_char = std::ptr::null_mut();
        if (gtk.gtk_init_check)(&mut argc, &mut argv) == 0 {
            eprintln!("NoteZero: failed to initialize GTK display");
            return None;
        }
    }
    Some(gtk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_settings_persistence_roundtrip_and_guards() {
        // 1. Path resolution: portable flag, marker files, XDG_CONFIG_HOME, and $HOME fallback.
        let pid = std::process::id();
        let tmp = std::env::temp_dir().join(format!("notezero_settings_test_{pid}"));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");

        let xdg = tmp.join("xdg");
        let home = tmp.join("home");
        let exe = tmp.join("bin");
        std::fs::create_dir_all(&exe).expect("mkdir exe");

        assert_eq!(
            resolve_settings_file_path(false, Some(&exe), Some(&xdg), Some(&home)),
            Some(xdg.join("notezero").join("settings.ini"))
        );
        assert_eq!(
            resolve_settings_file_path(false, Some(&exe), None, Some(&home)),
            Some(home.join(".config").join("notezero").join("settings.ini"))
        );
        assert_eq!(
            resolve_settings_file_path(true, Some(&exe), Some(&xdg), Some(&home)),
            Some(exe.join("settings.ini"))
        );
        std::fs::write(exe.join("notezero.portable"), b"").expect("portable marker");
        assert_eq!(
            resolve_settings_file_path(false, Some(&exe), Some(&xdg), Some(&home)),
            Some(exe.join("settings.ini"))
        );
        let _ = std::fs::remove_file(exe.join("notezero.portable"));
        std::fs::write(exe.join("portable.txt"), b"").expect("portable.txt marker");
        assert_eq!(
            resolve_settings_file_path(false, Some(&exe), Some(&xdg), Some(&home)),
            Some(exe.join("settings.ini"))
        );
        let _ = std::fs::remove_file(exe.join("portable.txt"));
        assert_eq!(
            resolve_settings_file_path(false, Some(&exe), Some(Path::new("")), Some(&home)),
            Some(home.join(".config").join("notezero").join("settings.ini"))
        );
        assert_eq!(resolve_settings_file_path(false, None, None, None), None);

        // 2. Missing and corrupt/partial INI files fall back safely.
        let ini_path = tmp.join("cfg").join("notezero").join("settings.ini");
        let missing = load_settings_from_path(&ini_path);
        assert_eq!(missing, linux_default_settings());
        assert_eq!(missing.theme, ThemeMode::Dark);
        assert_eq!(missing.reader_mode, ReaderMode::Split);
        assert!(missing.mask_secrets);
        assert!(missing.word_wrap);
        assert!(missing.spellcheck_enabled);

        let corrupt_path = tmp.join("corrupt.ini");
        std::fs::write(
            &corrupt_path,
            "not_valid_ini\n===garbage===\nword_wrap=false\n",
        )
        .expect("write corrupt ini");
        let parsed_partial = load_settings_from_path(&corrupt_path);
        assert!(!parsed_partial.word_wrap);

        // 3. `resolve_launch_prefs` preserves non-System theme and protects `ThemeMode::System`.
        let mut base = linux_default_settings();
        base.font_name = "JetBrains Mono".to_owned();
        base.recent_files = vec!["/tmp/a.md".to_owned()];
        let normal_launch = resolve_launch_prefs(&base, None);
        assert_eq!(normal_launch.theme, ThemeMode::Dark);
        assert!(!normal_launch.theme_overridden);

        let sys_base = Settings {
            theme: ThemeMode::System,
            ..base.clone()
        };
        let sys_launch = resolve_launch_prefs(&sys_base, None);
        assert_eq!(sys_launch.theme, ThemeMode::Dark);
        assert!(sys_launch.theme_overridden);
        let kept_sys = build_updated_settings(
            &sys_base,
            &LinuxSettingsSnapshot {
                theme: sys_launch.theme,
                theme_overridden: sys_launch.theme_overridden,
                mode: ReaderMode::Split,
                zoom_pct: 110,
                word_wrap: false,
                spellcheck_enabled: true,
                mask_secrets: true,
                sync_scroll: true,
            },
        );
        assert_eq!(kept_sys.theme, ThemeMode::System);
        assert_eq!(kept_sys.zoom_percent, 110);
        assert!(!kept_sys.word_wrap);

        // 4. CLI --theme override takes precedence on launch without mutating saved theme.
        let launch = resolve_launch_prefs(&base, Some(ThemeMode::Paper));
        assert_eq!(launch.theme, ThemeMode::Paper);
        assert!(launch.theme_overridden);

        let kept_theme = build_updated_settings(
            &base,
            &LinuxSettingsSnapshot {
                theme: ThemeMode::Paper,
                theme_overridden: true,
                mode: ReaderMode::Reader,
                zoom_pct: 130,
                word_wrap: false,
                spellcheck_enabled: false,
                mask_secrets: false,
                sync_scroll: false,
            },
        );
        assert_eq!(kept_theme.theme, ThemeMode::Dark);
        assert_eq!(kept_theme.reader_mode, ReaderMode::Reader);
        assert_eq!(kept_theme.zoom_percent, 130);
        assert!(!kept_theme.word_wrap);
        assert!(!kept_theme.spellcheck_enabled);
        assert!(!kept_theme.mask_secrets);
        assert!(!kept_theme.sync_scroll);
        assert_eq!(kept_theme.font_name, "JetBrains Mono");
        assert_eq!(kept_theme.recent_files, vec!["/tmp/a.md".to_owned()]);

        // 5. Explicit theme change (theme_overridden == false) round-trips & overwrites cleanly.
        save_settings_to_path(&ini_path, &kept_theme).expect("initial save");
        let updated = build_updated_settings(
            &kept_theme,
            &LinuxSettingsSnapshot {
                theme: ThemeMode::Light,
                theme_overridden: false,
                mode: ReaderMode::Source,
                zoom_pct: 150,
                word_wrap: true,
                spellcheck_enabled: true,
                mask_secrets: false,
                sync_scroll: false,
            },
        );
        save_settings_to_path(&ini_path, &updated).expect("atomic overwrite settings.ini");
        let cfg_dir = ini_path.parent().expect("cfg parent");
        let leftovers: Vec<_> = std::fs::read_dir(cfg_dir)
            .expect("read cfg dir")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no leftover .tmp files after atomic save"
        );
        let reloaded = load_settings_from_path(&ini_path);
        assert_eq!(reloaded.theme, ThemeMode::Light);
        assert_eq!(reloaded.reader_mode, ReaderMode::Source);
        assert_eq!(reloaded.zoom_percent, 150);
        assert!(reloaded.word_wrap);
        assert!(reloaded.spellcheck_enabled);
        assert!(!reloaded.mask_secrets);
        assert!(!reloaded.sync_scroll);
        assert_eq!(reloaded.font_name, "JetBrains Mono");
        assert_eq!(reloaded.recent_files, vec!["/tmp/a.md".to_owned()]);

        // 6. Benchmark mode never reads disk.
        assert_eq!(load_startup_settings(true), linux_default_settings());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
