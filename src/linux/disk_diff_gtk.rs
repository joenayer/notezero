//! Linux GTK 3 Compare Active Tab Against Disk, Copy Rendered HTML (with Secret Shield),
//! and Direct Theme Selection (`Dark` / `Light` / `Paper`) for Win32 / Notepad++ / Typora parity.
//!
//! Pure-Linux implementation (`0 B` Win64 PE delta) backed by `core::diff_engine`,
//! `core::reader_html`, `core::secret_shield`, and `core::cli::export_palette_for_theme`.

use std::ffi::{c_char, c_int};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use notezero::core::cli::export_palette_for_theme;
use notezero::core::diff_engine::{compute_unified_diff, diff_document};
use notezero::core::encoding::{decode_bytes, decode_bytes_with, Encoding, LineEnding};
use notezero::core::reader::{parse_document_with_options, Document};
use notezero::core::reader_html::export_html_with_palette;
use notezero::core::secret_shield::apply_secret_shield;
use notezero::core::settings::{ReaderMode, ThemeMode};

use crate::linux::reader_interactive::set_status_notice;
use crate::linux::{fold_gutter_gtk, reader_tags, settings_io_gtk, LinuxApp};

const MAX_DISK_COMPARE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CLIPBOARD_HTML_BYTES: usize = 8 * 1024 * 1024;

/// Reads and decodes a file from disk for Linux tab reload, handling OneNote extraction,
/// optional forced encoding, filesystem read-only metadata, and embedded NUL-byte protection.
pub(crate) fn read_and_decode_for_reload(
    path: &str,
    force_encoding: Option<Encoding>,
) -> Result<(String, Encoding, LineEnding, bool), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Reload failed ({path}): {e}"))?;
    let fs_ro = std::fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    let (text, encoding, line_ending, mut is_ro) =
        match notezero::core::onenote::try_extract_onenote(Some(path), &bytes) {
            Some(Ok(md)) => (md, Encoding::Utf8, LineEnding::Lf, true),
            Some(Err(err)) => return Err(format!("Reload failed ({path}): {err}")),
            None => {
                let dec = match force_encoding {
                    Some(enc) => decode_bytes_with(&bytes, enc),
                    None => decode_bytes(&bytes),
                };
                (dec.text, dec.encoding, dec.line_ending, fs_ro)
            }
        };
    if text.as_bytes().contains(&0) {
        is_ro = true;
    }
    Ok((text, encoding, line_ending, is_ro))
}

/// Safely reads a regular file on disk up to `max_bytes` without blocking on FIFOs/devices
/// or risking TOCTOU growth past the memory cap.
pub(crate) fn read_regular_file_bounded(
    path: &Path,
    max_bytes: u64,
) -> Result<Vec<u8>, &'static str> {
    let pre_meta = std::fs::metadata(path).map_err(|_| "File not found on disk for comparison.")?;
    if !pre_meta.is_file() {
        return Err("Disk compare only supports regular files.");
    }
    if pre_meta.len() > max_bytes {
        return Err("File exceeds 8 MiB disk-compare limit.");
    }
    let file = File::open(path).map_err(|_| "Unable to read file on disk for comparison.")?;
    let fd_meta = file
        .metadata()
        .map_err(|_| "Unable to inspect file on disk for comparison.")?;
    if !fd_meta.is_file() {
        return Err("Disk compare only supports regular files.");
    }
    if fd_meta.len() > max_bytes {
        return Err("File exceeds 8 MiB disk-compare limit.");
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|_| "Unable to read file on disk for comparison.")?;
    if (buf.len() as u64) > max_bytes {
        return Err("File exceeds 8 MiB disk-compare limit.");
    }
    Ok(buf)
}

/// Pure result of comparing the active buffer against on-disk bytes.
pub(crate) struct DiskComparePlan {
    pub(crate) doc: Document,
    pub(crate) status_msg: String,
    pub(crate) is_identical: bool,
}

/// Computes a unified diff document and human-readable status message between `local_text`
/// and raw `disk_bytes` decoded via NoteZero's encoding detector.
pub(crate) fn build_disk_compare_result(
    title: &str,
    local_text: &str,
    disk_bytes: &[u8],
) -> DiskComparePlan {
    let decoded = decode_bytes(disk_bytes);
    let summary = compute_unified_diff(local_text, &decoded.text, 3);
    let doc = diff_document(title, local_text, &decoded.text);
    let clean_title = title.trim();
    let status_msg = if summary.is_identical {
        format!("Active tab matches disk (0 differences): {clean_title}")
    } else {
        format!(
            "Compare vs Disk: +{} added, -{} removed ({clean_title})",
            summary.added, summary.removed
        )
    };
    DiskComparePlan {
        doc,
        status_msg,
        is_identical: summary.is_identical,
    }
}

/// Renders the active document to self-contained styled HTML for clipboard export,
/// respecting `mask_secrets` via `core::reader::parse_document_with_options`.
pub(crate) fn build_rendered_html_clipboard(
    text: &str,
    path_hint: Option<&str>,
    title: &str,
    theme: ThemeMode,
    mask_secrets: bool,
) -> (String, String) {
    let doc = parse_document_with_options(text, path_hint, mask_secrets);
    let palette = export_palette_for_theme(theme);
    let html = export_html_with_palette(&doc, title, &palette);
    let kb = (html.len() as f64) / 1024.0;
    let shield_tag = if mask_secrets {
        " (secrets masked)"
    } else {
        ""
    };
    let msg = format!("Copied rendered HTML ({kb:.1} KiB){shield_tag}.");
    (html, msg)
}

/// Compares the active tab's in-memory text against its saved file on disk and renders
/// a color-coded unified diff in the Reader pane (Win32 `IDM_FILE_COMPARE_DISK` parity).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn compare_active_tab_against_disk(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let Some(path) = app.tabs[idx].path.clone() else {
        set_status_notice(app, "Save the active tab first to compare against disk.");
        return;
    };
    let disk_bytes = match read_regular_file_bounded(Path::new(&path), MAX_DISK_COMPARE_BYTES) {
        Ok(b) => b,
        Err(msg) => {
            set_status_notice(app, msg);
            return;
        }
    };

    let title = app.tabs[idx].title.clone();
    let local_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let mut plan = build_disk_compare_result(&title, &local_text, &disk_bytes);
    apply_secret_shield(&mut plan.doc, app.mask_secrets);

    if plan.is_identical {
        set_status_notice(app, &plan.status_msg);
        return;
    }

    if app.split_compare.is_active() {
        app.split_compare.exit();
    }
    if app.mode == ReaderMode::Source {
        app.mode = ReaderMode::Split;
        app.apply_mode_to_all_tabs();
    }

    let rdr_view = app.tabs[idx].rdr_view;
    if rdr_view.is_null() {
        return;
    }
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(rdr_view);
    if rdr_buf.is_null() {
        return;
    }
    let (hits, headings) = reader_tags::render_document_rich(
        &app.gtk,
        rdr_buf,
        &plan.doc,
        app.theme,
        &app.tabs[idx].revealed_secrets,
        app.tabs[idx].path.as_deref(),
    );
    app.tabs[idx].reader_hits = hits;
    app.tabs[idx].reader_headings = headings;
    set_status_notice(app, &plan.status_msg);
}

/// Copies the active tab's rendered HTML (styled with the current theme and Secret Shield)
/// to the system clipboard (Win32 `IDM_EDIT_COPY_RICH` / Typora Copy as HTML parity).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn copy_rendered_html_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let path_hint = app.tabs[idx].path.clone();
    let title = app.tabs[idx].title.clone();
    let (html, msg) = build_rendered_html_clipboard(
        &text,
        path_hint.as_deref(),
        &title,
        app.theme,
        app.mask_secrets,
    );
    if html.len() > MAX_CLIPBOARD_HTML_BYTES {
        set_status_notice(app, "Rendered HTML exceeds 8 MiB clipboard limit.");
        return;
    }
    let Ok(len) = c_int::try_from(html.len()) else {
        set_status_notice(app, "Rendered HTML too large for GTK clipboard.");
        return;
    };
    let display = (app.gtk.gdk_display_get_default)();
    let clip = if display.is_null() {
        std::ptr::null_mut()
    } else {
        (app.gtk.gtk_clipboard_get_default)(display)
    };
    if clip.is_null() {
        set_status_notice(app, "Clipboard unavailable.");
        return;
    }
    (app.gtk.gtk_clipboard_set_text)(clip, html.as_ptr().cast::<c_char>(), len);
    set_status_notice(app, &msg);
}

/// Applies an explicit theme (`Dark`, `Light`, or `Paper`), clears any CLI override flag,
/// persists `settings.ini`, and announces the active theme in the status bar.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn set_theme_active(app: &mut LinuxApp, theme: ThemeMode) {
    app.theme = theme;
    app.theme_overridden = false;
    app.apply_theme();
    settings_io_gtk::persist_settings(app);
    let label = match theme {
        ThemeMode::Dark => "Dark",
        ThemeMode::Light => "Light",
        ThemeMode::Paper => "Paper",
        ThemeMode::System => "System",
    };
    set_status_notice(app, &format!("Theme set to {label}."));
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::reader::DocFormat;

    #[test]
    fn linux_disk_diff_and_rendered_html_parity() {
        // 1. Identical buffer vs disk bytes reports 0 differences.
        let same = build_disk_compare_result("notes.md", "alpha\nbeta\n", b"alpha\nbeta\n");
        assert!(same.is_identical);
        assert_eq!(same.doc.format, DocFormat::Diff);
        assert!(same.status_msg.contains("0 differences"));

        // 2. Modified buffer produces unified diff blocks with added/removed counts.
        let changed = build_disk_compare_result("notes.md", "alpha\ngamma\n", b"alpha\nbeta\n");
        assert!(!changed.is_identical);
        assert_eq!(changed.doc.format, DocFormat::Diff);
        assert!(changed.doc.blocks.len() > 1);
        assert!(changed.status_msg.contains("+1 added"));
        assert!(changed.status_msg.contains("-1 removed"));

        // 3. Copy Rendered HTML produces valid styled HTML and honors Secret Shield masking.
        let fake_tok = format!("{}{}", "ghp_", "1234567890abcdef1234567890abcdef1234");
        let secret_md = format!("# Report\n\nToken: `{fake_tok}`\n");
        let (masked_html, masked_msg) = build_rendered_html_clipboard(
            &secret_md,
            Some("report.md"),
            "Report",
            ThemeMode::Dark,
            true,
        );
        assert!(masked_html.contains("<!DOCTYPE html>"));
        assert!(masked_html.contains("Report"));
        assert!(
            !masked_html.contains(&fake_tok),
            "Secret Shield must redact secrets in copied HTML"
        );
        assert!(masked_msg.contains("secrets masked"));

        let (raw_html, raw_msg) = build_rendered_html_clipboard(
            &secret_md,
            Some("report.md"),
            "Report",
            ThemeMode::Paper,
            false,
        );
        assert!(raw_html.contains(&fake_tok));
        assert!(!raw_msg.contains("secrets masked"));

        // 4. Bounded regular-file reader rejects directories and oversized files.
        let tmp = std::env::temp_dir().join(format!("nz_disk_diff_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        assert!(read_regular_file_bounded(&tmp, 1024).is_err());
        let sample = tmp.join("sample.txt");
        std::fs::write(&sample, b"hello world").unwrap();
        assert_eq!(
            read_regular_file_bounded(&sample, 64).unwrap(),
            b"hello world"
        );
        assert!(read_regular_file_bounded(&sample, 5).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rule_145_read_and_decode_for_reload_parity() {
        let tmp = std::env::temp_dir().join(format!("nz_reload_dec_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // 1. UTF-8 CRLF file decodes cleanly to normalized LF text with detected CRLF & editable.
        let utf8_path = tmp.join("note.txt");
        std::fs::write(&utf8_path, b"line1\r\nline2\r\n").unwrap();
        let utf8_str = utf8_path.to_str().unwrap();
        let (text, enc, eol, ro) = read_and_decode_for_reload(utf8_str, None).unwrap();
        assert_eq!(text, "line1\nline2\n");
        assert_eq!(enc, Encoding::Utf8);
        assert_eq!(eol, LineEnding::Crlf);
        assert!(!ro);

        // 2. Forced ANSI encoding decodes Windows-1252 bytes accurately.
        let ansi_path = tmp.join("ansi.txt");
        std::fs::write(&ansi_path, b"caf\xE9\n").unwrap();
        let (ansi_text, ansi_enc, ansi_eol, ansi_ro) =
            read_and_decode_for_reload(ansi_path.to_str().unwrap(), Some(Encoding::Ansi)).unwrap();
        assert_eq!(ansi_text, "café\n");
        assert_eq!(ansi_enc, Encoding::Ansi);
        assert_eq!(ansi_eol, LineEnding::Lf);
        assert!(!ansi_ro);

        // 3. Embedded NUL byte forces read-only mode to prevent silent truncation.
        let nul_path = tmp.join("bin.txt");
        std::fs::write(&nul_path, b"abc\0def").unwrap();
        let (_, _, _, nul_ro) =
            read_and_decode_for_reload(nul_path.to_str().unwrap(), None).unwrap();
        assert!(nul_ro);

        // 4. Missing file surfaces formatted Reload failed error.
        let missing = tmp.join("does_not_exist.txt");
        let err = read_and_decode_for_reload(missing.to_str().unwrap(), None).unwrap_err();
        assert!(err.starts_with("Reload failed ("));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
