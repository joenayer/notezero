//! Linux GTK 3 Clean AI Output (`Ctrl+Shift+K`) and Paste Clean (`Ctrl+Shift+V`) parity
//! backed by `notezero::core::agent_tools` and `notezero::core::reader::clean_llm_paste`.

use std::ffi::c_int;

use notezero::core::agent_tools::{clean_ai_output, CleanReport};
use notezero::core::macros::MacroStep;
use notezero::core::reader::clean_llm_paste;

use crate::linux::gtk_ffi::{sanitize_for_gtk_utf8, GtkTextIter, SuppressChangeGuard};
use crate::linux::reader_interactive::{
    record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::{fold_gutter_gtk, search_badge_gtk, session_io, source_highlight, LinuxApp};

/// Runs `clean_llm_paste` followed by `core::agent_tools::clean_ai_output`
/// (stripping literal `\n`/`\t` LLM escapes, invisible zero-width chars while preserving
/// emoji ZWJ and joining scripts, trailing whitespace, excessive blank lines, and chat preambles).
pub(crate) fn clean_text_for_agent(input: &str) -> CleanReport {
    let unescaped = clean_llm_paste(input);
    clean_ai_output(&unescaped)
}

/// Formats the status-bar summary after running Clean AI Output on the active buffer.
pub(crate) fn format_clean_ai_notice(report: &CleanReport, changed: bool) -> String {
    if !changed {
        return "Document already clean".to_owned();
    }
    if report.removed_zero_width == 0
        && report.stripped_trailing_ws == 0
        && !report.removed_preamble
    {
        return "Cleaned AI output (normalized)".to_owned();
    }
    format!(
        "Cleaned AI output ({} ZW, {} trailing ws{})",
        report.removed_zero_width,
        report.stripped_trailing_ws,
        if report.removed_preamble {
            ", preamble stripped"
        } else {
            ""
        }
    )
}

/// Formats the status-bar summary after Paste Clean inserts sanitized clipboard text.
pub(crate) fn format_paste_clean_notice(report: &CleanReport, pasted_chars: usize) -> String {
    let unit = if pasted_chars == 1 { "char" } else { "chars" };
    if report.removed_zero_width == 0
        && report.stripped_trailing_ws == 0
        && !report.removed_preamble
    {
        format!("Pasted clean ({pasted_chars} {unit})")
    } else {
        format!(
            "Pasted clean ({pasted_chars} {unit}; {} ZW, {} trailing ws{})",
            report.removed_zero_width,
            report.stripped_trailing_ws,
            if report.removed_preamble {
                ", preamble stripped"
            } else {
                ""
            }
        )
    }
}

/// Cleans AI-agent paste artifacts in the active Linux tab (`Ctrl+Shift+K`).
pub(crate) unsafe fn clean_ai_output_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }

    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let report = clean_text_for_agent(&old_text);
    let changed = report.text != old_text;
    let notice = format_clean_ai_notice(&report, changed);
    if !changed {
        set_status_notice(app, &notice);
        return;
    }

    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        app.tabs[idx].fold.unfold_all();
    }
    let new_text = report.text;
    app.tabs[idx].full_text = new_text.clone();
    {
        let _suppress = SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, &new_text);
    }
    source_highlight::refresh_tab_syntax(app, idx);
    record_undo_transition(&mut app.tabs[idx], &old_text, &new_text);
    if app.macro_recorder.is_recording() {
        app.macro_recorder.record(MacroStep::CleanAi);
    }
    app.last_find_char_offset = None;
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    if app.find_visible {
        search_badge_gtk::refresh_find_badge_for_tab(app, idx);
    }
    set_status_notice(app, &notice);
}

/// Reads the GTK clipboard, strips AI-agent paste artifacts, and inserts at cursor (`Ctrl+Shift+V`).
pub(crate) unsafe fn paste_clean_active(app: &mut LinuxApp) {
    // Fast pre-check avoids clipboard IPC / nested GTK main loop on read-only tabs.
    let Some(pre_idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, pre_idx) {
        return;
    }

    let Some(clip_text) = fold_gutter_gtk::read_gtk_clipboard(app) else {
        set_status_notice(app, "Clipboard is empty or unavailable.");
        return;
    };
    if clip_text.is_empty() {
        set_status_notice(app, "Clipboard is empty.");
        return;
    }

    let report = clean_text_for_agent(&clip_text);
    if report.text.is_empty() {
        set_status_notice(app, "Clipboard empty after cleaning.");
        return;
    }

    // Re-validate active tab and widget pointers after `gtk_clipboard_wait_for_text`
    // because its nested GTK main loop may have closed or switched tabs.
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }

    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let (safe, _) = sanitize_for_gtk_utf8(&report.text);
    let pasted_chars = safe.chars().count();
    {
        let _suppress = SuppressChangeGuard::enter();
        (app.gtk.gtk_text_buffer_begin_user_action)(src_buf);
        let mut sel_start = GtkTextIter::zeroed();
        let mut sel_end = GtkTextIter::zeroed();
        if (app.gtk.gtk_text_buffer_get_selection_bounds)(src_buf, &mut sel_start, &mut sel_end)
            != 0
        {
            (app.gtk.gtk_text_buffer_delete)(src_buf, &mut sel_start, &mut sel_end);
        }
        let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
        let mut insert_iter = GtkTextIter::zeroed();
        (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut insert_iter, mark);
        (app.gtk.gtk_text_buffer_insert)(
            src_buf,
            &mut insert_iter,
            safe.as_ptr().cast(),
            safe.len() as c_int,
        );
        (app.gtk.gtk_text_buffer_end_user_action)(src_buf);
    }

    let edited_visible = app.gtk.read_buffer(src_buf);
    let reconciled = fold_gutter_gtk::reconcile_linux_edit(&mut app.tabs[idx], &edited_visible);
    fold_gutter_gtk::sync_reprojected_if_needed(app, idx, &edited_visible, &reconciled);
    let new_text = reconciled.full_text;
    source_highlight::refresh_tab_syntax(app, idx);
    record_undo_transition(&mut app.tabs[idx], &old_text, &new_text);
    app.last_find_char_offset = None;
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    if app.find_visible {
        search_badge_gtk::refresh_find_badge_for_tab(app, idx);
    }
    let notice = format_paste_clean_notice(&report, pasted_chars);
    set_status_notice(app, &notice);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_agent_tools_clean_ai_and_paste_clean_parity() {
        // 1. Preamble + zero-width space + trailing whitespace + CRLF + excessive blank lines.
        let dirty = "Sure! Here is the summary:\r\n\r\n# Heading  \r\nHello\u{200B} world\t\r\n\r\n\r\n\r\nDone  ";
        let report = clean_text_for_agent(dirty);
        assert_eq!(report.text, "# Heading\nHello world\n\n\nDone");
        assert_eq!(report.removed_zero_width, 1);
        assert_eq!(report.stripped_trailing_ws, 5);
        assert!(report.removed_preamble);

        let clean_notice = format_clean_ai_notice(&report, true);
        assert_eq!(
            clean_notice,
            "Cleaned AI output (1 ZW, 5 trailing ws, preamble stripped)"
        );

        let paste_notice = format_paste_clean_notice(&report, report.text.chars().count());
        assert_eq!(
            paste_notice,
            "Pasted clean (28 chars; 1 ZW, 5 trailing ws, preamble stripped)"
        );

        // 2. Already-clean input reports no-op notice cleanly; multibyte singular char count.
        let clean = "# Heading\nBody line";
        let clean_rep = clean_text_for_agent(clean);
        assert_eq!(clean_rep.text, clean);
        assert_eq!(
            format_clean_ai_notice(&clean_rep, false),
            "Document already clean"
        );
        assert_eq!(
            format_paste_clean_notice(&clean_rep, "€".chars().count()),
            "Pasted clean (1 char)"
        );

        // 3. Emoji ZWJ sequences are preserved while stray ZWSP is stripped.
        let emoji = "Family: \u{1F469}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200B}";
        let emoji_rep = clean_text_for_agent(emoji);
        assert_eq!(
            emoji_rep.text,
            "Family: \u{1F469}\u{200D}\u{1F469}\u{200D}\u{1F467}"
        );
        assert_eq!(emoji_rep.removed_zero_width, 1);

        // 4. Escaped LLM paste (literal \n / \t) is unescaped before clean_ai_output.
        let llm_escaped = "Line 1\\n\\tIndented  \\nLine 3";
        let llm_rep = clean_text_for_agent(llm_escaped);
        assert_eq!(llm_rep.text, "Line 1\n\tIndented\nLine 3");
        assert_eq!(llm_rep.stripped_trailing_ws, 2);

        // 5. Normalization-only change (0 ZW, 0 trailing ws, no preamble) reports normalized notice.
        let norm_only = "Line 1\r\nLine 2";
        let norm_rep = clean_text_for_agent(norm_only);
        assert_eq!(norm_rep.text, "Line 1\nLine 2");
        assert_eq!(norm_rep.removed_zero_width, 0);
        assert_eq!(norm_rep.stripped_trailing_ws, 0);
        assert!(!norm_rep.removed_preamble);
        assert_eq!(
            format_clean_ai_notice(&norm_rep, norm_rep.text != norm_only),
            "Cleaned AI output (normalized)"
        );

        // 6. Zero-width-only clipboard cleans to empty string (guarded in paste_clean_active).
        let zw_only = "\u{200B}\u{FEFF}";
        let zw_rep = clean_text_for_agent(zw_only);
        assert!(zw_rep.text.is_empty());
        assert_eq!(zw_rep.removed_zero_width, 2);
    }
}
