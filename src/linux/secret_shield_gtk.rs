//! Linux GTK 3 Secret Shield parity: Reader masking toggle (`app.mask_secrets`)
//! and Copy Redacted (`notezero::core::secret_shield::redact_text`).

use std::ffi::{c_char, c_int};

use crate::linux::gtk_ffi::sanitize_for_gtk_utf8;
use crate::linux::LinuxApp;

/// Formats the status notice after copying redacted document text to the clipboard.
pub(crate) fn format_copy_redacted_notice(count: usize) -> String {
    match count {
        0 => "Copied text (no secrets detected)".to_owned(),
        1 => "Copied redacted text (1 secret masked)".to_owned(),
        n => format!("Copied redacted text ({n} secrets masked)"),
    }
}

/// Formats the status notice after toggling Secret Shield in Linux GTK 3 Reader View.
pub(crate) fn format_secret_shield_notice(mask_secrets: bool) -> &'static str {
    if mask_secrets {
        "Secret Shield: ON (detected secrets masked)"
    } else {
        "Secret Shield: OFF (showing raw secrets)"
    }
}

/// Redacts all detected secrets in `full`, sanitizes any embedded NUL bytes for GTK UTF-8
/// clipboard safety, and returns `(clipboard_payload, status_notice)`.
pub(crate) fn prepare_redacted_clipboard(full: &str) -> (String, String) {
    let (redacted, count) = notezero::core::secret_shield::redact_text(full);
    let (clean, _) = sanitize_for_gtk_utf8(&redacted);
    (clean.into_owned(), format_copy_redacted_notice(count))
}

/// Copies the active tab's full text with detected secrets replaced by `[REDACTED:<KIND>]`.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn copy_redacted_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let full = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let (payload, msg) = prepare_redacted_clipboard(&full);
    let Ok(len) = c_int::try_from(payload.len()) else {
        crate::linux::reader_interactive::set_status_notice(
            app,
            "Document too large for GTK clipboard.",
        );
        return;
    };
    let display = (app.gtk.gdk_display_get_default)();
    let clip = if display.is_null() {
        std::ptr::null_mut()
    } else {
        (app.gtk.gtk_clipboard_get_default)(display)
    };
    if clip.is_null() {
        crate::linux::reader_interactive::set_status_notice(app, "Clipboard unavailable.");
        return;
    }
    (app.gtk.gtk_clipboard_set_text)(clip, payload.as_ptr().cast::<c_char>(), len);
    crate::linux::reader_interactive::set_status_notice(app, &msg);
}

/// Toggles Secret Shield (`app.mask_secrets`) across all tabs and re-renders the active Reader.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn toggle_secret_shield(app: &mut LinuxApp) {
    app.mask_secrets = !app.mask_secrets;
    for tab in &mut app.tabs {
        tab.revealed_secrets.clear();
        tab.ast_cache.invalidate();
        tab.reader_rendered = false;
    }
    if let Some(idx) = app.active_index() {
        app.refresh_reader_and_status(idx);
    }
    let msg = format_secret_shield_notice(app.mask_secrets);
    crate::linux::reader_interactive::set_status_notice(app, msg);
    crate::linux::settings_io_gtk::persist_settings(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::large_file_gtk::parse_reader_document_capped;
    use crate::linux::reader_tags::build_styled_segments_with_hits;
    use notezero::core::reader_cache::IncrementalReaderCache;

    fn render_plain(doc: &notezero::core::reader::Document) -> String {
        build_styled_segments_with_hits(&doc.blocks, &[])
            .segments
            .into_iter()
            .map(|(t, _)| t)
            .collect()
    }

    #[test]
    fn secret_shield_parity_notices_and_reader_mask_toggle() {
        assert_eq!(
            format_copy_redacted_notice(0),
            "Copied text (no secrets detected)"
        );
        assert_eq!(
            format_copy_redacted_notice(1),
            "Copied redacted text (1 secret masked)"
        );
        assert_eq!(
            format_copy_redacted_notice(3),
            "Copied redacted text (3 secrets masked)"
        );
        assert_eq!(
            format_secret_shield_notice(true),
            "Secret Shield: ON (detected secrets masked)"
        );
        assert_eq!(
            format_secret_shield_notice(false),
            "Secret Shield: OFF (showing raw secrets)"
        );

        let tok = format!("{}{}", "ghp_", "1234567890abcdef1234567890abcdef1234");
        let tok2 = format!("{}{}", "AKIA", "0123456789ABCDEF");
        let md = format!("# Creds\n\nTOKEN={tok}\n");
        let mut cache = IncrementalReaderCache::new();

        // 1. Secret Shield ON: masks token.
        let masked_doc =
            parse_reader_document_capped(&mut cache, &md, md.len(), Some("creds.md"), true);
        assert!(!render_plain(&masked_doc).contains(&tok));

        // 2. Toggle OFF on same cache: shows raw token.
        let raw_doc =
            parse_reader_document_capped(&mut cache, &md, md.len(), Some("creds.md"), false);
        assert!(render_plain(&raw_doc).contains(&tok));

        // 3. Toggle back ON (false -> true) on same cache: must re-mask, never reuse unmasked AST.
        let remasked_doc =
            parse_reader_document_capped(&mut cache, &md, md.len(), Some("creds.md"), true);
        assert!(!render_plain(&remasked_doc).contains(&tok));

        // 4. Copy Redacted payload helper: 0, 1, 2 secrets + embedded NUL sanitization.
        let (p0, m0) = prepare_redacted_clipboard("Plain note without secrets");
        assert_eq!(p0, "Plain note without secrets");
        assert_eq!(m0, "Copied text (no secrets detected)");

        let (p1, m1) = prepare_redacted_clipboard(&format!("Key: {tok}\0tail"));
        assert!(!p1.contains(&tok));
        assert!(p1.contains("[REDACTED:GITHUB_TOKEN]"));
        assert!(!p1.as_bytes().contains(&0));
        assert!(p1.contains("tail"));
        assert_eq!(m1, "Copied redacted text (1 secret masked)");

        let (p2, m2) = prepare_redacted_clipboard(&format!("a={tok}\nb={tok2}\n"));
        assert!(!p2.contains(&tok) && !p2.contains(&tok2));
        assert_eq!(m2, "Copied redacted text (2 secrets masked)");
    }
}
