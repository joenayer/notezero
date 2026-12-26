//! Linux GTK 3 Notepad++ Matching Bracket navigation/selection and Typora Markdown task checkbox toggle.
//!
//! Wires `core::code_assist::find_matching_bracket` (`Ctrl+Shift+M` jump, `Ctrl+Shift+Alt+M` select)
//! and `core::checkbox::toggle_task_line` (`Ctrl+Shift+Enter`) into the GTK 3 source editor and
//! Command Palette with UTF-8 <-> GTK char-offset mapping, fold safety, read-only & undo guards,
//! and full UI refresh (`0 B` Win64 PE delta).

use std::ffi::{c_int, c_uint};

use notezero::core::checkbox::toggle_task_line;
use notezero::core::code_assist::find_matching_bracket;

use crate::linux::gtk_ffi::{GtkTextIter, SuppressChangeGuard};
use crate::linux::reader_interactive::{
    record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::text_ops_gtk::{byte_offset_to_char, char_offset_to_byte};
use crate::linux::{
    focus_and_goto_gtk, fold_gutter_gtk, search_badge_gtk, session_io, source_highlight, LinuxApp,
};

const GDK_KEY_RETURN: c_uint = 0xff0d;
const GDK_KEY_KP_ENTER: c_uint = 0xff8d;

/// Supported Linux GTK 3 bracket navigation and task checkbox operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BracketTaskOp {
    JumpToMatchingBracket,
    SelectToMatchingBracket,
    ToggleTaskCheckbox,
}

/// Pure result of planning a matching-bracket jump or inclusive selection in GTK `char` offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BracketJumpPlan {
    pub(crate) sel_start_char: usize,
    pub(crate) sel_end_char: usize,
    pub(crate) target_line_1based: usize,
}

/// Pure result of planning a Markdown task checkbox toggle on the active caret's line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskTogglePlan {
    pub(crate) text: String,
    pub(crate) caret_char: usize,
    pub(crate) line_1based: usize,
}

/// Plans a jump to (or inclusive selection across) the matching bracket at `caret_char`.
pub(crate) fn plan_bracket_jump(
    text: &str,
    caret_char: usize,
    select_span: bool,
) -> Option<BracketJumpPlan> {
    let caret_byte = char_offset_to_byte(text, caret_char);
    let (anchor_byte, match_byte) = find_matching_bracket(text, caret_byte)?;
    let target_line_1based = text[..match_byte].bytes().filter(|&b| b == b'\n').count() + 1;
    let (sel_start_char, sel_end_char) = if select_span {
        let lo = anchor_byte.min(match_byte);
        let hi_start = anchor_byte.max(match_byte);
        let hi = text
            .get(hi_start..)
            .and_then(|s| s.chars().next())
            .map_or(hi_start, |c| hi_start + c.len_utf8());
        (byte_offset_to_char(text, lo), byte_offset_to_char(text, hi))
    } else {
        let m = byte_offset_to_char(text, match_byte);
        (m, m)
    };
    Some(BracketJumpPlan {
        sel_start_char,
        sel_end_char,
        target_line_1based,
    })
}

/// Plans toggling a Markdown task checkbox (`- [ ]` <-> `- [x]`) on the caret's current line.
pub(crate) fn plan_task_checkbox_toggle(text: &str, caret_char: usize) -> Option<TaskTogglePlan> {
    let caret_byte = char_offset_to_byte(text, caret_char);
    let line_1based = text[..caret_byte].bytes().filter(|&b| b == b'\n').count() + 1;
    let new_text = toggle_task_line(text, line_1based)?;
    let clamped_caret = caret_char.min(new_text.chars().count());
    Some(TaskTogglePlan {
        text: new_text,
        caret_char: clamped_caret,
        line_1based,
    })
}

/// Resolves keyboard shortcuts for bracket navigation/selection and Markdown task toggling.
pub(crate) fn resolve_bracket_task_shortcut(
    keyval: c_uint,
    ctrl: bool,
    shift: bool,
    alt: bool,
    find_visible: bool,
) -> Option<BracketTaskOp> {
    if !ctrl || !shift {
        return None;
    }
    if !alt && !find_visible && (keyval == GDK_KEY_RETURN || keyval == GDK_KEY_KP_ENTER) {
        return Some(BracketTaskOp::ToggleTaskCheckbox);
    }
    let ch = char::from_u32(keyval).map(|c| c.to_ascii_lowercase());
    if ch == Some('m') {
        return Some(if alt {
            BracketTaskOp::SelectToMatchingBracket
        } else {
            BracketTaskOp::JumpToMatchingBracket
        });
    }
    None
}

unsafe fn run_bracket_op_active(app: &mut LinuxApp, select_span: bool) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        fold_gutter_gtk::unfold_all_active(app);
        set_status_notice(
            app,
            "Unfolded collapsed regions — repeat command to navigate matching bracket.",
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
    let text = app.gtk.read_buffer(src_buf);
    let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
    if mark.is_null() {
        return;
    }
    let mut cur_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut cur_it, mark);
    let caret_char = (app.gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;

    let Some(plan) = plan_bracket_jump(&text, caret_char, select_span) else {
        set_status_notice(app, "No matching bracket at cursor.");
        return;
    };

    let mut bound_it = GtkTextIter::zeroed();
    let mut ins_it = GtkTextIter::zeroed();
    let start_off = plan.sel_start_char.min(c_int::MAX as usize) as c_int;
    let end_off = plan.sel_end_char.min(c_int::MAX as usize) as c_int;
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut bound_it, start_off);
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut ins_it, end_off);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &mut ins_it, &mut bound_it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut ins_it, 0.1, 0, 0.0, 0.0);
    (app.gtk.gtk_widget_grab_focus)(src_view);

    source_highlight::refresh_tab_syntax(app, idx);
    focus_and_goto_gtk::sync_focus_and_typewriter(app, idx);
    app.refresh_reader_and_status(idx);
    let verb = if select_span { "Selected" } else { "Jumped" };
    set_status_notice(
        app,
        &format!(
            "{verb} to matching bracket (Ln {})",
            plan.target_line_1based
        ),
    );
}

/// Jumps the active editor caret to its matching bracket (`Ctrl+Shift+M`).
pub(crate) unsafe fn jump_to_matching_bracket_active(app: &mut LinuxApp) {
    run_bracket_op_active(app, false);
}

/// Selects inclusively from the cursor bracket to its matching bracket (`Ctrl+Shift+Alt+M`).
pub(crate) unsafe fn select_to_matching_bracket_active(app: &mut LinuxApp) {
    run_bracket_op_active(app, true);
}

/// Toggles the Markdown task checkbox (`- [ ]` <-> `- [x]`) on the active caret's line (`Ctrl+Shift+Enter`).
pub(crate) unsafe fn toggle_task_checkbox_active(app: &mut LinuxApp) {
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
            "Unfolded collapsed regions — repeat command to toggle task checkbox.",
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
    let old_text = app.gtk.read_buffer(src_buf);
    let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
    if mark.is_null() {
        return;
    }
    let mut cur_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut cur_it, mark);
    let caret_char = (app.gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;

    let Some(plan) = plan_task_checkbox_toggle(&old_text, caret_char) else {
        set_status_notice(
            app,
            "Current line has no Markdown task checkbox (- [ ] / - [x]).",
        );
        return;
    };

    {
        let _suppress = SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, &plan.text);
    }
    record_undo_transition(&mut app.tabs[idx], &old_text, &plan.text);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.tabs[idx].full_text = plan.text;

    let mut ins_it = GtkTextIter::zeroed();
    let off = plan.caret_char.min(c_int::MAX as usize) as c_int;
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut ins_it, off);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &mut ins_it, &mut ins_it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut ins_it, 0.1, 0, 0.0, 0.0);
    (app.gtk.gtk_widget_grab_focus)(src_view);

    app.last_find_char_offset = None;
    source_highlight::refresh_tab_syntax(app, idx);
    focus_and_goto_gtk::sync_focus_and_typewriter(app, idx);
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
    search_badge_gtk::refresh_find_badge_for_tab(app, idx);
    session_io::mark_session_dirty(app);
    set_status_notice(
        app,
        &format!("Toggled task checkbox on Ln {}", plan.line_1based),
    );
}

/// Handles `Ctrl+Shift+M`, `Ctrl+Shift+Alt+M`, and `Ctrl+Shift+Enter` keyboard shortcuts.
pub(crate) unsafe fn handle_key_press(
    app: &mut LinuxApp,
    keyval: c_uint,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> bool {
    let Some(op) = resolve_bracket_task_shortcut(keyval, ctrl, shift, alt, app.find_visible) else {
        return false;
    };
    match op {
        BracketTaskOp::JumpToMatchingBracket => jump_to_matching_bracket_active(app),
        BracketTaskOp::SelectToMatchingBracket => select_to_matching_bracket_active(app),
        BracketTaskOp::ToggleTaskCheckbox => toggle_task_checkbox_active(app),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_bracket_jump_select_and_task_checkbox_parity() {
        // 1. Forward & backward bracket jump with UTF-8 multibyte prefix.
        let src = "αβ fn f() {\n  let v = [1, 2];\n}";
        let open_brace_char = src.chars().position(|c| c == '{').unwrap();
        let close_brace_char = src.chars().position(|c| c == '}').unwrap();

        let fwd = plan_bracket_jump(src, open_brace_char, false).unwrap();
        assert_eq!(fwd.sel_start_char, close_brace_char);
        assert_eq!(fwd.sel_end_char, close_brace_char);
        assert_eq!(fwd.target_line_1based, 3);

        let bwd = plan_bracket_jump(src, close_brace_char, false).unwrap();
        assert_eq!(bwd.sel_start_char, open_brace_char);
        assert_eq!(bwd.target_line_1based, 1);

        // 2. Inclusive select-to-matching-bracket covers both delimiters.
        let sel = plan_bracket_jump(src, open_brace_char, true).unwrap();
        assert_eq!(sel.sel_start_char, open_brace_char);
        assert_eq!(sel.sel_end_char, close_brace_char + 1);
        assert!(plan_bracket_jump("no brackets here", 3, false).is_none());

        // 3. Markdown task checkbox toggle preserves UTF-8 and caret offset.
        let md = "# Tasks\n- [ ] Ship αβ\n- [x] Done";
        let line2_char = md.chars().position(|c| c == 'S').unwrap();
        let toggled = plan_task_checkbox_toggle(md, line2_char).unwrap();
        assert_eq!(toggled.line_1based, 2);
        assert_eq!(toggled.caret_char, line2_char);
        assert!(toggled.text.contains("- [x] Ship αβ"));
        let untoggled = plan_task_checkbox_toggle(&toggled.text, line2_char).unwrap();
        assert_eq!(untoggled.text, md);
        assert!(plan_task_checkbox_toggle(md, 2).is_none());

        // 4. Shortcut resolution & find-bar guard.
        assert_eq!(
            resolve_bracket_task_shortcut(b'm' as c_uint, true, true, false, false),
            Some(BracketTaskOp::JumpToMatchingBracket)
        );
        assert_eq!(
            resolve_bracket_task_shortcut(b'M' as c_uint, true, true, true, false),
            Some(BracketTaskOp::SelectToMatchingBracket)
        );
        assert_eq!(
            resolve_bracket_task_shortcut(GDK_KEY_RETURN, true, true, false, false),
            Some(BracketTaskOp::ToggleTaskCheckbox)
        );
        assert_eq!(
            resolve_bracket_task_shortcut(GDK_KEY_RETURN, true, true, false, true),
            None
        );
    }
}
