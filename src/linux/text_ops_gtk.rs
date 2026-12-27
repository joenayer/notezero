//! Linux GTK 3 Notepad++ line/text operations & Typora Markdown formatting shortcuts.
//!
//! Wires `core::text_ops` directly into the GTK 3 editor with UTF-8 ↔ GTK char-offset
//! mapping, read-only & large-file guards, fold safety, undo snapshots, and selection
//! restoration (`0 B` Win64 PE delta).

use std::ffi::{c_int, c_uint};

use notezero::core::text_ops::{
    convert_case, duplicate_line_or_selection, move_lines_down, move_lines_up, wrap_markdown,
    TextCase,
};

use crate::linux::gtk_ffi::{GtkTextIter, SuppressChangeGuard};
use crate::linux::reader_interactive::{
    record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::{focus_and_goto_gtk, fold_gutter_gtk, session_io, source_highlight, LinuxApp};

const GDK_KEY_UP: c_uint = 0xff52;
const GDK_KEY_DOWN: c_uint = 0xff54;
const MAX_TEXT_OP_BYTES: usize = 16 * 1024 * 1024;

/// Supported Linux GTK 3 interactive line, case, and Markdown formatting operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinuxTextOp {
    MoveLinesUp,
    MoveLinesDown,
    DuplicateLineOrSelection,
    MarkdownBold,
    MarkdownItalic,
    MarkdownStrikethrough,
    MarkdownInlineCode,
    ConvertUppercase,
    ConvertLowercase,
    ConvertTitleCase,
}

impl LinuxTextOp {
    pub(crate) fn status_label(self) -> &'static str {
        match self {
            Self::MoveLinesUp => "Moved line(s) up",
            Self::MoveLinesDown => "Moved line(s) down",
            Self::DuplicateLineOrSelection => "Duplicated line / selection",
            Self::MarkdownBold => "Applied Markdown bold (**…**)",
            Self::MarkdownItalic => "Applied Markdown italic (*…*)",
            Self::MarkdownStrikethrough => "Applied Markdown strikethrough (~~…~~)",
            Self::MarkdownInlineCode => "Applied Markdown inline code (`…`)",
            Self::ConvertUppercase => "Converted selection to UPPERCASE",
            Self::ConvertLowercase => "Converted selection to lowercase",
            Self::ConvertTitleCase => "Converted selection to Title Case",
        }
    }
}

/// Pure result of applying a `LinuxTextOp` using GTK Unicode scalar (`char`) offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxTextOpOutcome {
    pub(crate) text: String,
    pub(crate) sel_start_char: usize,
    pub(crate) sel_end_char: usize,
    pub(crate) changed: bool,
}

/// Converts a GTK Unicode scalar (`char`) offset into a valid UTF-8 byte offset in `text`.
pub(crate) fn char_offset_to_byte(text: &str, char_off: usize) -> usize {
    if char_off == 0 {
        return 0;
    }
    text.char_indices()
        .nth(char_off)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
}

/// Converts a UTF-8 byte offset in `text` into a GTK Unicode scalar (`char`) offset.
pub(crate) fn byte_offset_to_char(text: &str, byte_off: usize) -> usize {
    let mut clamped = byte_off.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    text[..clamped].chars().count()
}

/// Applies `op` to `text` given GTK char selection `[sel_start_char, sel_end_char]`.
pub(crate) fn apply_linux_text_op(
    text: &str,
    sel_start_char: usize,
    sel_end_char: usize,
    op: LinuxTextOp,
) -> LinuxTextOpOutcome {
    let a_char = sel_start_char.min(sel_end_char);
    let b_char = sel_start_char.max(sel_end_char);
    let a_byte = char_offset_to_byte(text, a_char);
    let b_byte = char_offset_to_byte(text, b_char);

    let res = match op {
        LinuxTextOp::MoveLinesUp => move_lines_up(text, a_byte, b_byte),
        LinuxTextOp::MoveLinesDown => move_lines_down(text, a_byte, b_byte),
        LinuxTextOp::DuplicateLineOrSelection => duplicate_line_or_selection(text, a_byte, b_byte),
        LinuxTextOp::MarkdownBold => wrap_markdown(text, a_byte, b_byte, "**", "**"),
        LinuxTextOp::MarkdownItalic => wrap_markdown(text, a_byte, b_byte, "*", "*"),
        LinuxTextOp::MarkdownStrikethrough => wrap_markdown(text, a_byte, b_byte, "~~", "~~"),
        LinuxTextOp::MarkdownInlineCode => wrap_markdown(text, a_byte, b_byte, "`", "`"),
        LinuxTextOp::ConvertUppercase => convert_case(text, a_byte, b_byte, TextCase::Upper),
        LinuxTextOp::ConvertLowercase => convert_case(text, a_byte, b_byte, TextCase::Lower),
        LinuxTextOp::ConvertTitleCase => convert_case(text, a_byte, b_byte, TextCase::Title),
    };

    let next_start = byte_offset_to_char(&res.text, res.sel_start);
    let next_end = byte_offset_to_char(&res.text, res.sel_end);
    LinuxTextOpOutcome {
        text: res.text,
        sel_start_char: next_start,
        sel_end_char: next_end,
        changed: res.changed,
    }
}

/// Resolves a GTK key event into a `LinuxTextOp`, avoiding conflicts with existing shortcuts.
pub(crate) fn resolve_text_op_shortcut(
    keyval: c_uint,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> Option<LinuxTextOp> {
    if alt && !ctrl && !shift {
        return match keyval {
            GDK_KEY_UP => Some(LinuxTextOp::MoveLinesUp),
            GDK_KEY_DOWN => Some(LinuxTextOp::MoveLinesDown),
            _ => None,
        };
    }
    if !ctrl {
        return None;
    }
    if !shift && !alt && keyval == b'`' as c_uint {
        return Some(LinuxTextOp::MarkdownInlineCode);
    }
    let ch = char::from_u32(keyval).map(|c| c.to_ascii_lowercase());
    match ch {
        Some('d') if shift && !alt => Some(LinuxTextOp::DuplicateLineOrSelection),
        Some('b') if shift && !alt => Some(LinuxTextOp::MarkdownBold),
        Some('i') if !shift && !alt => Some(LinuxTextOp::MarkdownItalic),
        Some('x') if shift && !alt => Some(LinuxTextOp::MarkdownStrikethrough),
        Some('u') if shift && !alt => Some(LinuxTextOp::ConvertUppercase),
        Some('u') if !shift && alt => Some(LinuxTextOp::ConvertLowercase),
        Some('t') if shift && alt => Some(LinuxTextOp::ConvertTitleCase),
        _ => None,
    }
}

/// Intercepts editor-focused line/text/Markdown formatting shortcuts from `on_key_press`.
pub(crate) unsafe fn handle_key_press(
    app: &mut LinuxApp,
    keyval: c_uint,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> bool {
    let Some(op) = resolve_text_op_shortcut(keyval, ctrl, shift, alt) else {
        return false;
    };
    if !app.palette_state.is_null() || !app.workspace.quick_open_state.is_null() {
        return false;
    }
    let Some(idx) = app.active_index() else {
        return false;
    };
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return false;
    }
    let focused = app
        .gutter_ffi
        .as_ref()
        .is_some_and(|ffi| (ffi.gtk_widget_has_focus)(src_view) != 0);
    if !focused {
        return false;
    }
    run_text_op_active(app, op);
    true
}

/// Maps recordable Linux text operations to their Win32-parity `MacroStep` (#210).
pub(crate) fn macro_step_for_text_op(op: LinuxTextOp) -> Option<notezero::core::macros::MacroStep> {
    use notezero::core::macros::MacroStep;
    match op {
        LinuxTextOp::ConvertUppercase => Some(MacroStep::CaseConvert(TextCase::Upper)),
        LinuxTextOp::ConvertLowercase => Some(MacroStep::CaseConvert(TextCase::Lower)),
        LinuxTextOp::ConvertTitleCase => Some(MacroStep::CaseConvert(TextCase::Title)),
        _ => None,
    }
}

/// Executes `op` on the active Linux GTK 3 tab with full undo, selection, and sync support.
pub(crate) unsafe fn run_text_op_active(app: &mut LinuxApp, op: LinuxTextOp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        fold_gutter_gtk::unfold_all_active(app);
        set_status_notice(
            app,
            "Unfolded collapsed regions — repeat shortcut to apply edit.",
        );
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

    let char_count = (app.gtk.gtk_text_buffer_get_char_count)(src_buf).max(0) as usize;
    if app.tabs[idx].full_text.len() > MAX_TEXT_OP_BYTES || char_count > MAX_TEXT_OP_BYTES {
        set_status_notice(
            app,
            "File exceeds 16 MiB text-operation limit — skipped to protect memory.",
        );
        return;
    }

    let old_text = app.gtk.read_buffer(src_buf);
    if old_text.len() > MAX_TEXT_OP_BYTES {
        set_status_notice(
            app,
            "File exceeds 16 MiB text-operation limit — skipped to protect memory.",
        );
        return;
    }

    let mut start_it = GtkTextIter::zeroed();
    let mut end_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_selection_bounds)(src_buf, &mut start_it, &mut end_it);
    let sel_start = (app.gtk.gtk_text_iter_get_offset)(&start_it).max(0) as usize;
    let sel_end = (app.gtk.gtk_text_iter_get_offset)(&end_it).max(0) as usize;

    let outcome = apply_linux_text_op(&old_text, sel_start, sel_end, op);
    if !outcome.changed {
        set_status_notice(app, "No changes.");
        return;
    }
    if outcome.text.len() > MAX_TEXT_OP_BYTES {
        set_status_notice(
            app,
            "Result exceeds 16 MiB text-operation limit — skipped to protect memory.",
        );
        return;
    }

    {
        let _suppress = SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, &outcome.text);
    }
    record_undo_transition(&mut app.tabs[idx], &old_text, &outcome.text);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.tabs[idx].full_text = outcome.text;
    if let Some(step) = macro_step_for_text_op(op) {
        crate::linux::macros_gtk::record_macro_step(app, step);
    }

    let mut bound_it = GtkTextIter::zeroed();
    let mut ins_it = GtkTextIter::zeroed();
    let start_off = outcome.sel_start_char.min(c_int::MAX as usize) as c_int;
    let end_off = outcome.sel_end_char.min(c_int::MAX as usize) as c_int;
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut bound_it, start_off);
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut ins_it, end_off);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &mut ins_it, &mut bound_it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut ins_it, 0.1, 0, 0.0, 0.0);

    app.last_find_char_offset = None;
    source_highlight::refresh_tab_syntax(app, idx);
    focus_and_goto_gtk::sync_focus_and_typewriter(app, idx);
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    set_status_notice(app, op.status_label());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_text_ops_move_duplicate_wrap_case_and_utf8_roundtrip() {
        // Multi-byte UTF-8 roundtrip: "αβ\n🚀gamma\nend"
        let sample = "αβ\n🚀gamma\nend";
        assert_eq!(char_offset_to_byte(sample, 0), 0);
        assert_eq!(char_offset_to_byte(sample, 3), "αβ\n".len());
        assert_eq!(byte_offset_to_char(sample, "αβ\n🚀".len()), 4);
        // Mid-character byte offset clamps down cleanly without panicking.
        assert_eq!(byte_offset_to_char(sample, 1), 0);
        assert_eq!(char_offset_to_byte(sample, 999), sample.len());

        // Move line 2 ("🚀gamma") up past "αβ".
        let moved_up = apply_linux_text_op(sample, 4, 4, LinuxTextOp::MoveLinesUp);
        assert!(moved_up.changed);
        assert_eq!(moved_up.text, "🚀gamma\nαβ\nend");

        // Move top line up is a clean no-op.
        let noop_up = apply_linux_text_op(&moved_up.text, 0, 0, LinuxTextOp::MoveLinesUp);
        assert!(!noop_up.changed);

        // Move line 1 down restores order.
        let moved_down = apply_linux_text_op(&moved_up.text, 1, 1, LinuxTextOp::MoveLinesDown);
        assert!(moved_down.changed);
        assert_eq!(moved_down.text, sample);

        // Duplicate selection with UTF-8 ("🚀").
        let dup = apply_linux_text_op(sample, 3, 4, LinuxTextOp::DuplicateLineOrSelection);
        assert!(dup.changed);
        assert_eq!(dup.text, "αβ\n🚀🚀gamma\nend");
        assert_eq!((dup.sel_start_char, dup.sel_end_char), (4, 5));

        // Markdown Bold / Italic / Strikethrough / Inline Code on "gamma" (chars 4..9).
        let bold = apply_linux_text_op(sample, 4, 9, LinuxTextOp::MarkdownBold);
        assert!(bold.changed);
        assert_eq!(bold.text, "αβ\n🚀**gamma**\nend");
        let italic = apply_linux_text_op("hi world", 3, 8, LinuxTextOp::MarkdownItalic);
        assert_eq!(italic.text, "hi *world*");
        let strike = apply_linux_text_op("hi world", 3, 8, LinuxTextOp::MarkdownStrikethrough);
        assert_eq!(strike.text, "hi ~~world~~");
        let code = apply_linux_text_op("hi world", 3, 8, LinuxTextOp::MarkdownInlineCode);
        assert_eq!(code.text, "hi `world`");

        // Reversed selection (9..4) behaves identically to (4..9).
        let upper = apply_linux_text_op(sample, 9, 4, LinuxTextOp::ConvertUppercase);
        assert!(upper.changed);
        assert_eq!(upper.text, "αβ\n🚀GAMMA\nend");
        let lower = apply_linux_text_op(&upper.text, 4, 9, LinuxTextOp::ConvertLowercase);
        assert_eq!(lower.text, sample);
        let title = apply_linux_text_op("hello world", 0, 11, LinuxTextOp::ConvertTitleCase);
        assert_eq!(title.text, "Hello World");
    }

    #[test]
    fn linux_text_ops_shortcuts_map_without_conflicts() {
        assert_eq!(
            resolve_text_op_shortcut(GDK_KEY_UP, false, false, true),
            Some(LinuxTextOp::MoveLinesUp)
        );
        assert_eq!(
            resolve_text_op_shortcut(GDK_KEY_DOWN, false, false, true),
            Some(LinuxTextOp::MoveLinesDown)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'D' as c_uint, true, true, false),
            Some(LinuxTextOp::DuplicateLineOrSelection)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'B' as c_uint, true, true, false),
            Some(LinuxTextOp::MarkdownBold)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'i' as c_uint, true, false, false),
            Some(LinuxTextOp::MarkdownItalic)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'X' as c_uint, true, true, false),
            Some(LinuxTextOp::MarkdownStrikethrough)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'`' as c_uint, true, false, false),
            Some(LinuxTextOp::MarkdownInlineCode)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'U' as c_uint, true, true, false),
            Some(LinuxTextOp::ConvertUppercase)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'u' as c_uint, true, false, true),
            Some(LinuxTextOp::ConvertLowercase)
        );
        assert_eq!(
            resolve_text_op_shortcut(b'T' as c_uint, true, true, true),
            Some(LinuxTextOp::ConvertTitleCase)
        );
        // Ctrl+Alt+T belongs to md_live_gtk::try_handle_gtk_table_key (Insert 3x2 Table).
        assert_eq!(
            resolve_text_op_shortcut(b't' as c_uint, true, false, true),
            None
        );
        // Existing shortcuts must NOT be captured: Ctrl+B (Workspace), Ctrl+D (Multi-cursor), Ctrl+Alt+D (Compare).
        assert_eq!(
            resolve_text_op_shortcut(b'b' as c_uint, true, false, false),
            None
        );
        assert_eq!(
            resolve_text_op_shortcut(b'd' as c_uint, true, false, false),
            None
        );
        assert_eq!(
            resolve_text_op_shortcut(b'd' as c_uint, true, false, true),
            None
        );
    }
}
