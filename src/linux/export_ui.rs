//! Linux GTK 3 native `Export PDF...` (`Ctrl+Alt+E`) and `Export HTML...` (`Ctrl+E`) dialog
//! wiring, suggested filename derivation, and atomic file export.

use std::ffi::CStr;
use std::path::Path;

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::reader::parse_document_with_options;
use notezero::core::reader_html::export_html_with_palette;
use notezero::core::reader_pdf::export_pdf_with_base;
use notezero::core::settings::ThemeMode;

use crate::linux::gtk_ffi::{
    cstr, GPointer, GtkLib, GtkWidget, GTK_FILE_CHOOSER_ACTION_SAVE, GTK_RESPONSE_ACCEPT,
    GTK_RESPONSE_CANCEL,
};
use crate::linux::{reader_interactive, LinuxApp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportKind {
    Pdf,
    Html,
}

impl ExportKind {
    fn ext(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Html => "html",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Html => "HTML",
        }
    }

    fn dialog_title(self) -> &'static str {
        match self {
            Self::Pdf => "Export PDF",
            Self::Html => "Export HTML",
        }
    }
}

/// Derives a safe default export filename (e.g. `release.pdf` or `document.html`) from
/// the active tab's path or title.
pub(crate) fn suggest_export_filename(
    doc_path: Option<&str>,
    tab_title: &str,
    kind: ExportKind,
) -> String {
    let raw_name = doc_path
        .and_then(|p| Path::new(p).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or(tab_title);
    let trimmed = raw_name.trim().trim_end_matches('*').trim();
    let stem = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("untitled") {
        "document"
    } else {
        match trimmed.rsplit_once('.') {
            Some((s, ext)) if !s.is_empty() && !ext.is_empty() => s,
            _ => trimmed,
        }
    };
    let clean: String = stem
        .chars()
        .filter(|&c| !matches!(c, '/' | '\\' | '\0' | '\r' | '\n'))
        .collect();
    let clean_trimmed = clean.trim().trim_matches('.');
    let final_stem = if clean_trimmed.is_empty() {
        "document"
    } else {
        clean_trimmed
    };
    format!("{final_stem}.{}", kind.ext())
}

/// Appends `.pdf` or `.html` when the chosen path does not already carry a matching extension.
pub(crate) fn ensure_export_extension(chosen: &str, kind: ExportKind) -> String {
    let lower = chosen.to_ascii_lowercase();
    let matches_ext = match kind {
        ExportKind::Pdf => lower.ends_with(".pdf"),
        ExportKind::Html => lower.ends_with(".html") || lower.ends_with(".htm"),
    };
    if matches_ext {
        chosen.to_owned()
    } else {
        format!("{chosen}.{}", kind.ext())
    }
}

/// Formats a concise status bar confirmation after a successful export.
pub(crate) fn format_export_notice(kind: ExportKind, out_path: &Path, bytes: usize) -> String {
    let name = out_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let size = if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    };
    format!("Exported {}: {name} ({size})", kind.label())
}

/// Parses `text` and serializes it to PDF 1.4 or standalone themed HTML bytes.
pub(crate) fn build_export_bytes(
    text: &str,
    doc_path: Option<&str>,
    title: &str,
    theme: ThemeMode,
    kind: ExportKind,
    mask_secrets: bool,
) -> Vec<u8> {
    let doc = parse_document_with_options(text, doc_path, mask_secrets);
    match kind {
        ExportKind::Pdf => export_pdf_with_base(&doc, title, doc_path),
        ExportKind::Html => {
            let palette = SemanticPalette::for_theme(theme, matches!(theme, ThemeMode::Dark));
            export_html_with_palette(&doc, title, &palette).into_bytes()
        }
    }
}

/// Renders and atomically writes a PDF or HTML export to `out_path`.
pub(crate) fn export_document_to_path(
    text: &str,
    doc_path: Option<&str>,
    title: &str,
    theme: ThemeMode,
    kind: ExportKind,
    mask_secrets: bool,
    out_path: &Path,
) -> Result<usize, String> {
    let bytes = build_export_bytes(text, doc_path, title, theme, kind, mask_secrets);
    notezero::core::mcp_jail::atomic_write_export_file(out_path, &bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes.len())
}

/// Adds the `Export PDF` button to the GTK header bar with keyboard-shortcut tooltip & a11y label.
pub(crate) unsafe fn build_export_pdf_button(gtk: &GtkLib, header: GtkWidget) -> GtkWidget {
    let btn = (gtk.gtk_button_new_with_label)(cstr("Export PDF").as_ptr());
    (gtk.gtk_widget_set_tooltip_text)(
        btn,
        cstr("Export PDF (Ctrl+Alt+E) · Export HTML (Ctrl+E)").as_ptr(),
    );
    gtk.set_accessible_name(btn, "Export PDF");
    (gtk.gtk_header_bar_pack_start)(header, btn);
    btn
}

unsafe fn add_file_filter(gtk: &GtkLib, dlg: GtkWidget, name: &str, patterns: &[&str]) {
    let filter = (gtk.gtk_file_filter_new)();
    if filter.is_null() {
        return;
    }
    (gtk.gtk_file_filter_set_name)(filter, cstr(name).as_ptr());
    for pat in patterns {
        (gtk.gtk_file_filter_add_pattern)(filter, cstr(pat).as_ptr());
    }
    (gtk.gtk_file_chooser_add_filter)(dlg, filter);
}

unsafe fn choose_export_path(
    app: &LinuxApp,
    kind: ExportKind,
    doc_path: Option<&str>,
    tab_title: &str,
) -> Option<String> {
    let t = cstr(kind.dialog_title());
    let cancel = cstr("Cancel");
    let accept = cstr("Export");
    let dlg = (app.gtk.gtk_file_chooser_dialog_new)(
        t.as_ptr(),
        app.window,
        GTK_FILE_CHOOSER_ACTION_SAVE,
        cancel.as_ptr(),
        GTK_RESPONSE_CANCEL,
        accept.as_ptr(),
        GTK_RESPONSE_ACCEPT,
        std::ptr::null(),
    );
    if dlg.is_null() {
        return None;
    }
    (app.gtk.gtk_file_chooser_set_do_overwrite_confirmation)(dlg, 1);
    let suggested = suggest_export_filename(doc_path, tab_title, kind);
    (app.gtk.gtk_file_chooser_set_current_name)(dlg, cstr(&suggested).as_ptr());
    if let Some(parent) = doc_path
        .and_then(|p| Path::new(p).parent())
        .filter(|p| p.is_dir())
        .and_then(|p| p.to_str())
    {
        (app.gtk.gtk_file_chooser_set_current_folder)(dlg, cstr(parent).as_ptr());
    }
    match kind {
        ExportKind::Pdf => add_file_filter(&app.gtk, dlg, "PDF Documents (*.pdf)", &["*.pdf"]),
        ExportKind::Html => add_file_filter(
            &app.gtk,
            dlg,
            "HTML Documents (*.html, *.htm)",
            &["*.html", "*.htm"],
        ),
    }
    add_file_filter(&app.gtk, dlg, "All Files (*)", &["*"]);

    let resp = (app.gtk.gtk_dialog_run)(dlg);
    let chosen = if resp == GTK_RESPONSE_ACCEPT {
        let raw = (app.gtk.gtk_file_chooser_get_filename)(dlg);
        if raw.is_null() {
            None
        } else {
            let s = CStr::from_ptr(raw).to_string_lossy().into_owned();
            (app.gtk.g_free)(raw.cast());
            Some(ensure_export_extension(&s, kind))
        }
    } else {
        None
    };
    (app.gtk.gtk_widget_destroy)(dlg);
    chosen
}

/// Prompts for an output file and exports the active Linux tab as PDF 1.4 or HTML.
pub(crate) unsafe fn export_active_tab(app: &mut LinuxApp, kind: ExportKind) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let text = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let doc_path = app.tabs[idx].path.clone();
    let title = app.tabs[idx].title.trim_end_matches('*').trim().to_owned();
    let theme = app.theme;
    let mask_secrets = app.mask_secrets;

    let Some(out_str) = choose_export_path(app, kind, doc_path.as_deref(), &title) else {
        return;
    };
    let out_path = Path::new(&out_str);
    let doc_title = if title.is_empty() {
        "NoteZero".to_owned()
    } else {
        title
    };
    match export_document_to_path(
        &text,
        doc_path.as_deref(),
        &doc_title,
        theme,
        kind,
        mask_secrets,
        out_path,
    ) {
        Ok(bytes) => {
            let notice = format_export_notice(kind, out_path, bytes);
            reader_interactive::set_status_notice(app, &notice);
        }
        Err(err) => {
            let msg = format!("Export {} failed: {err}", kind.label());
            eprintln!("notezero: {msg}");
            reader_interactive::set_status_notice(app, &msg);
        }
    }
}

pub(crate) unsafe extern "C" fn on_export_pdf(_w: GPointer, data: GPointer) {
    export_active_tab(&mut *(data as *mut LinuxApp), ExportKind::Pdf);
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::image_codec::encode_png_rgba;

    struct TempDirGuard(std::path::PathBuf);

    impl TempDirGuard {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("{name}_{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn suggest_export_filename_handles_saved_unsaved_and_dotted_names() {
        assert_eq!(
            suggest_export_filename(Some("/tmp/docs/release.md"), "release.md", ExportKind::Pdf),
            "release.pdf"
        );
        assert_eq!(
            suggest_export_filename(
                Some("/tmp/v0.8.4.notes.md"),
                "v0.8.4.notes.md",
                ExportKind::Html
            ),
            "v0.8.4.notes.html"
        );
        assert_eq!(
            suggest_export_filename(None, "Untitled", ExportKind::Pdf),
            "document.pdf"
        );
        assert_eq!(
            suggest_export_filename(None, "My Notes*", ExportKind::Html),
            "My Notes.html"
        );
        assert_eq!(
            suggest_export_filename(None, "   ...  ", ExportKind::Pdf),
            "document.pdf"
        );
    }

    #[test]
    fn ensure_export_extension_preserves_matching_and_appends_missing() {
        assert_eq!(
            ensure_export_extension("/tmp/report", ExportKind::Pdf),
            "/tmp/report.pdf"
        );
        assert_eq!(
            ensure_export_extension("/tmp/report.pdf", ExportKind::Pdf),
            "/tmp/report.pdf"
        );
        assert_eq!(
            ensure_export_extension("/tmp/REPORT.PDF", ExportKind::Pdf),
            "/tmp/REPORT.PDF"
        );
        assert_eq!(
            ensure_export_extension("/tmp/my.notes", ExportKind::Pdf),
            "/tmp/my.notes.pdf"
        );
        assert_eq!(
            ensure_export_extension("/tmp/page", ExportKind::Html),
            "/tmp/page.html"
        );
        assert_eq!(
            ensure_export_extension("/tmp/page.htm", ExportKind::Html),
            "/tmp/page.htm"
        );
        assert_eq!(
            ensure_export_extension("/tmp/page.HTML", ExportKind::Html),
            "/tmp/page.HTML"
        );
    }

    #[test]
    fn format_export_notice_includes_kind_basename_and_human_size() {
        let n1 = format_export_notice(ExportKind::Pdf, Path::new("/tmp/spec.pdf"), 512);
        assert!(
            n1.contains("PDF") && n1.contains("spec.pdf") && n1.contains("512 B"),
            "{n1}"
        );
        let n2 = format_export_notice(ExportKind::Html, Path::new("/tmp/spec.html"), 4096);
        assert!(
            n2.contains("HTML") && n2.contains("spec.html") && n2.contains("4.0 KiB"),
            "{n2}"
        );
    }

    #[test]
    fn build_export_bytes_embeds_local_png_and_blocks_traversal() {
        let root = TempDirGuard::new("nz_linux_export_pdf");
        let sub = root.path().join("sub");
        let _ = std::fs::create_dir_all(&sub);
        let png = encode_png_rgba(4, 4, &[20, 140, 220, 255].repeat(16)).unwrap();
        std::fs::write(sub.join("ok.png"), &png).unwrap();
        std::fs::write(root.path().join("secret.png"), &png).unwrap();

        let md_path = sub.join("doc.md");
        let md = "# Linux PDF\n\n![OK](ok.png)\n\n![Blocked](../secret.png)\n";
        let pdf = build_export_bytes(
            md,
            md_path.to_str(),
            "doc",
            ThemeMode::Dark,
            ExportKind::Pdf,
            true,
        );
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        let s = String::from_utf8_lossy(&pdf);
        assert_eq!(s.matches("/Subtype /Image").count(), 1);
        assert!(s.contains("/Im1 Do"));

        let html = build_export_bytes(
            md,
            md_path.to_str(),
            "doc",
            ThemeMode::Paper,
            ExportKind::Html,
            true,
        );
        let hs = String::from_utf8_lossy(&html);
        assert!(hs.contains("<!DOCTYPE html>") && hs.contains("Linux PDF"));
    }

    #[test]
    fn export_document_to_path_writes_atomically_and_rejects_symlinks() {
        let dir = TempDirGuard::new("nz_linux_export_io");
        let out_pdf = dir.path().join("out.pdf");
        let n = export_document_to_path(
            "# Hello\n\nBody.\n",
            None,
            "Hello",
            ThemeMode::Light,
            ExportKind::Pdf,
            true,
            &out_pdf,
        )
        .expect("export pdf");
        let data = std::fs::read(&out_pdf).expect("read out.pdf");
        assert_eq!(data.len(), n);
        assert!(data.starts_with(b"%PDF-1.4\n"));

        let real_target = dir.path().join("real.pdf");
        std::fs::write(&real_target, b"keep").unwrap();
        let link = dir.path().join("link.pdf");
        std::os::unix::fs::symlink(&real_target, &link).unwrap();
        let res = export_document_to_path(
            "# Evil\n",
            None,
            "Evil",
            ThemeMode::Dark,
            ExportKind::Pdf,
            true,
            &link,
        );
        assert!(res.is_err(), "symlink export target must be rejected");
        assert_eq!(std::fs::read(&real_target).unwrap(), b"keep");
    }

    #[test]
    fn issue_202_linux_export_respects_secret_shield_toggle() {
        let token_buf = format!("{}_{}", "ghp", "1234567890abcdef1234567890abcdef1234");
        let token = token_buf.as_str();
        let md = format!("# Creds\n\nToken: {token}\n");

        // Secret Shield ON (default): both HTML and PDF redact the raw token.
        let html_masked = String::from_utf8_lossy(&build_export_bytes(
            &md,
            Some("creds.md"),
            "creds",
            ThemeMode::Light,
            ExportKind::Html,
            true,
        ))
        .into_owned();
        assert!(
            !html_masked.contains(token),
            "HTML export with Secret Shield ON must mask token"
        );
        let pdf_masked = String::from_utf8_lossy(&build_export_bytes(
            &md,
            Some("creds.md"),
            "creds",
            ThemeMode::Light,
            ExportKind::Pdf,
            true,
        ))
        .into_owned();
        assert!(
            !pdf_masked.contains(token),
            "PDF export with Secret Shield ON must mask token"
        );

        // Secret Shield OFF: both HTML and PDF preserve the raw token (parity with Win32 & Copy Rendered HTML).
        let html_raw = String::from_utf8_lossy(&build_export_bytes(
            &md,
            Some("creds.md"),
            "creds",
            ThemeMode::Light,
            ExportKind::Html,
            false,
        ))
        .into_owned();
        assert!(
            html_raw.contains(token),
            "HTML export with Secret Shield OFF must preserve raw secret token"
        );
        let pdf_raw = String::from_utf8_lossy(&build_export_bytes(
            &md,
            Some("creds.md"),
            "creds",
            ThemeMode::Light,
            ExportKind::Pdf,
            false,
        ))
        .into_owned();
        assert!(
            pdf_raw.contains(token),
            "PDF export with Secret Shield OFF must preserve raw secret token"
        );

        // Atomic disk export helper must also thread mask_secrets=false through to written files.
        let dir = TempDirGuard::new("nz_issue_202_secret_shield");
        let out_html = dir.path().join("raw.html");
        export_document_to_path(
            &md,
            Some("creds.md"),
            "creds",
            ThemeMode::Dark,
            ExportKind::Html,
            false,
            &out_html,
        )
        .expect("export unmasked html");
        let written_html = std::fs::read_to_string(&out_html).expect("read raw.html");
        assert!(
            written_html.contains(token),
            "export_document_to_path must preserve raw token when mask_secrets=false"
        );
    }
}
