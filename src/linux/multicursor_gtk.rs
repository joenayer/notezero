//! Linux GTK 3 interactive Multi-Cursor & Column Block Editing
//! (`Alt+Shift+Arrows`, live typing/Backspace/Delete/Esc, `Alt+Shift+C/V`).

use std::ffi::c_uint;

use notezero::core::code_fold::visible_source_line_map;
use notezero::core::multi_cursor::{caret_to_byte_offset, word_at_caret, Caret, McEditKind};

use crate::linux::actions::byte_to_char;
use crate::linux::fold_gutter_gtk::{
    queue_gutter_redraw, read_gtk_clipboard, reload_projected_buffer, tab_fold_regions,
};
use crate::linux::gtk_ffi::GtkTextIter;
use crate::linux::LinuxApp;

const GDK_KEY_BACKSPACE: c_uint = 0xff08;
const GDK_KEY_TAB: c_uint = 0xff09;
const GDK_KEY_RETURN: c_uint = 0xff0d;
const GDK_KEY_ESCAPE: c_uint = 0xff1b;
const GDK_KEY_HOME: c_uint = 0xff50;
const GDK_KEY_LEFT: c_uint = 0xff51;
const GDK_KEY_UP: c_uint = 0xff52;
const GDK_KEY_RIGHT: c_uint = 0xff53;
const GDK_KEY_DOWN: c_uint = 0xff54;
const GDK_KEY_END: c_uint = 0xff57;
const GDK_KEY_KP_ENTER: c_uint = 0xff8d;
const GDK_KEY_F3: c_uint = 0xffc0;
const GDK_KEY_DELETE: c_uint = 0xffff;

unsafe fn current_caret(app: &LinuxApp, idx: usize) -> Caret {
    let Some(ref ffi) = app.gutter_ffi else {
        return Caret::default();
    };
    let buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    let mark = (app.gtk.gtk_text_buffer_get_insert)(buf);
    let mut iter = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut iter, mark);
    Caret {
        line: (ffi.gtk_text_iter_get_line)(&iter).max(0) as usize,
        col: (ffi.gtk_text_iter_get_line_offset)(&iter).max(0) as usize,
    }
}

unsafe fn ensure_primary(app: &mut LinuxApp, idx: usize) {
    let was_folded = !app.tabs[idx].fold.collapsed_lines().is_empty();
    let mapped_caret = if !app.tabs[idx].multi_cursor.is_multi() {
        let raw = current_caret(app, idx);
        let src_line = if was_folded {
            let regions = tab_fold_regions(&app.tabs[idx].full_text, app.tabs[idx].path.as_deref());
            let vis_map =
                visible_source_line_map(&app.tabs[idx].full_text, &regions, &app.tabs[idx].fold);
            vis_map.get(raw.line).copied().unwrap_or(raw.line)
        } else {
            raw.line
        };
        Some(Caret {
            line: src_line,
            col: raw.col,
        })
    } else {
        None
    };
    if was_folded {
        app.tabs[idx].fold.unfold_all();
        reload_projected_buffer(app, idx);
    }
    if let Some(c) = mapped_caret {
        app.tabs[idx].multi_cursor.set_primary(c);
        if was_folded {
            position_primary_caret(app, idx);
        }
    }
}

unsafe fn position_primary_caret(app: &LinuxApp, idx: usize) {
    if app.tabs[idx].src_view.is_null() {
        return;
    }
    let buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    if buf.is_null() {
        return;
    }
    if let Some(&sp) = app.tabs[idx].multi_cursor.spans().first() {
        let sb = caret_to_byte_offset(
            &app.tabs[idx].full_text,
            Caret {
                line: sp.line,
                col: sp.start_col,
            },
        );
        let eb = caret_to_byte_offset(
            &app.tabs[idx].full_text,
            Caret {
                line: sp.line,
                col: sp.end_col,
            },
        );
        let Ok(s_ch) = std::ffi::c_int::try_from(byte_to_char(&app.tabs[idx].full_text, sb)) else {
            return;
        };
        let Ok(e_ch) = std::ffi::c_int::try_from(byte_to_char(&app.tabs[idx].full_text, eb)) else {
            return;
        };
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        (app.gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut s_it, s_ch);
        (app.gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut e_it, e_ch);
        (app.gtk.gtk_text_buffer_select_range)(buf, &s_it, &e_it);
        return;
    }
    let Some(&primary) = app.tabs[idx].multi_cursor.carets().first() else {
        return;
    };
    let byte_off = caret_to_byte_offset(&app.tabs[idx].full_text, primary);
    let Ok(char_off) = std::ffi::c_int::try_from(byte_to_char(&app.tabs[idx].full_text, byte_off))
    else {
        return;
    };
    let mut iter = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut iter, char_off);
    (app.gtk.gtk_text_buffer_select_range)(buf, &iter, &iter);
}

unsafe fn apply_mc_text(
    app: &mut LinuxApp,
    idx: usize,
    updated: String,
    edit_kind: Option<McEditKind>,
) {
    if updated != app.tabs[idx].full_text {
        if !app.tabs[idx].fold.collapsed_lines().is_empty() {
            app.tabs[idx].fold.unfold_all();
        }
        let coalesce = app.tabs[idx].multi_cursor.begin_undo_step(edit_kind);
        let before = std::mem::replace(&mut app.tabs[idx].full_text, updated.clone());
        if coalesce {
            app.tabs[idx].undo.push_coalesced(updated, true);
        } else {
            app.tabs[idx].undo.record_transition(&before, updated);
        }
        app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved();
        reload_projected_buffer(app, idx);
    }
    position_primary_caret(app, idx);
    if let Some(summary) = app.tabs[idx].multi_cursor.status_summary() {
        app.status_notice = Some(format!("Multi-cursor: {summary} (Esc to exit)"));
    }
    queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
}

/// Selects all occurrences of the current selection or word under the caret (`Alt+F3`).
pub(crate) unsafe fn select_all_occurrences_active(app: &mut LinuxApp) {
    let Some(idx) = active_eligible_tab(app) else {
        return;
    };
    let was_folded = !app.tabs[idx].fold.collapsed_lines().is_empty();
    let buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    let sel_query = if !was_folded
        && (app.gtk.gtk_text_buffer_get_selection_bounds)(buf, &mut s_it, &mut e_it) != 0
    {
        let raw = (app.gtk.gtk_text_buffer_get_text)(buf, &s_it, &e_it, 1);
        if raw.is_null() {
            None
        } else {
            let s = std::ffi::CStr::from_ptr(raw).to_string_lossy().into_owned();
            (app.gtk.g_free)(raw.cast());
            (!s.is_empty()).then_some(s)
        }
    } else {
        None
    };
    ensure_primary(app, idx);
    let primary = app.tabs[idx]
        .multi_cursor
        .carets()
        .first()
        .copied()
        .unwrap_or_default();
    let query =
        sel_query.or_else(|| word_at_caret(&app.tabs[idx].full_text, primary).map(str::to_owned));
    let Some(q) = query else {
        app.status_notice = Some("Place caret on a word or select text first (Alt+F3)".to_owned());
        app.refresh_reader_and_status(idx);
        return;
    };
    let src = app.tabs[idx].full_text.clone();
    let count = app.tabs[idx].multi_cursor.select_all_occurrences(&src, &q);
    position_primary_caret(app, idx);
    app.status_notice = Some(if count > 1 {
        if !app.tabs[idx].multi_cursor.spans().is_empty() {
            format!(
                "Multi-cursor: {count}x '{q}' selected (type to replace, Bksp/Del to clear, Esc to exit)"
            )
        } else {
            format!("Multi-cursor: {count} carets at end of '{q}' (type/Bksp/Del, Esc to exit)")
        }
    } else if count == 1 {
        format!("Only 1 occurrence of '{q}'")
    } else {
        format!("No occurrences of '{q}'")
    });
    queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
}

/// Formats the status bar notice for a multi-cursor caret operation.
pub(crate) fn format_multicursor_notice(summary: Option<&str>, fallback: &str) -> String {
    match summary {
        Some(s) => format!("Multi-cursor: {s} (Esc to exit)"),
        None => fallback.to_owned(),
    }
}

unsafe fn check_mc_eligible(app: &mut LinuxApp, idx: usize) -> bool {
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return false;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return false;
    }
    if crate::linux::large_file_gtk::is_large_file(app.tabs[idx].stats.bytes)
        || (app.tabs[idx].full_text.is_empty()
            && (app.gtk.gtk_text_buffer_get_char_count)(src_buf) > 0)
    {
        app.status_notice = Some("Multi-cursor unavailable in large-file mode".to_owned());
        app.refresh_reader_and_status(idx);
        return false;
    }
    true
}

unsafe fn active_eligible_tab(app: &mut LinuxApp) -> Option<usize> {
    let idx = app.active_index()?;
    if !check_mc_eligible(app, idx) {
        return None;
    }
    Some(idx)
}

/// Adds a multi-cursor caret on the line below the lowest active caret (`Alt+Shift+Down`).
pub(crate) unsafe fn add_caret_below_active(app: &mut LinuxApp) {
    let Some(idx) = active_eligible_tab(app) else {
        return;
    };
    ensure_primary(app, idx);
    let text = app.tabs[idx].full_text.clone();
    app.tabs[idx].multi_cursor.add_caret_below(&text);
    let summary = app.tabs[idx].multi_cursor.status_summary();
    app.status_notice = Some(format_multicursor_notice(
        summary.as_deref(),
        "Multi-cursor: already at last line",
    ));
    queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
}

/// Adds a multi-cursor caret on the line above the highest active caret (`Alt+Shift+Up`).
pub(crate) unsafe fn add_caret_above_active(app: &mut LinuxApp) {
    let Some(idx) = active_eligible_tab(app) else {
        return;
    };
    ensure_primary(app, idx);
    let text = app.tabs[idx].full_text.clone();
    app.tabs[idx].multi_cursor.add_caret_above(&text);
    let summary = app.tabs[idx].multi_cursor.status_summary();
    app.status_notice = Some(format_multicursor_notice(
        summary.as_deref(),
        "Multi-cursor: already at first line",
    ));
    queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
}

/// Clears all extra multi-cursor carets and returns to single-caret editing (`Esc`).
pub(crate) unsafe fn clear_multi_cursor_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let was_multi = app.tabs[idx].multi_cursor.is_multi();
    app.tabs[idx].multi_cursor.clear();
    app.status_notice = Some(
        if was_multi {
            "Multi-cursor cleared"
        } else {
            "Multi-cursor: single caret"
        }
        .to_owned(),
    );
    queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
}

/// Extends or shrinks multi-cursor column selection horizontally (`Alt+Shift+Right`/`Left`).
pub(crate) unsafe fn extend_column_active(app: &mut LinuxApp, delta: isize) {
    let Some(idx) = active_eligible_tab(app) else {
        return;
    };
    ensure_primary(app, idx);
    app.tabs[idx].multi_cursor.extend_column_horizontal(delta);
    let summary = app.tabs[idx].multi_cursor.status_summary();
    let count = app.tabs[idx].multi_cursor.caret_count();
    app.status_notice = Some(match summary.as_deref() {
        Some(s) => format!("Column select: {s} (Esc to exit)"),
        None if app.tabs[idx].multi_cursor.is_multi() => {
            format!("Column select: {count} carets (Esc to exit)")
        }
        None => "Column select: single caret".to_owned(),
    });
    queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
}

/// Copies the current multi-cursor column block to the GTK clipboard (`Alt+Shift+C`).
pub(crate) unsafe fn copy_column_block_active(app: &mut LinuxApp) {
    let Some(idx) = active_eligible_tab(app) else {
        return;
    };
    ensure_primary(app, idx);
    let block = app.tabs[idx]
        .multi_cursor
        .copy_column_block(&app.tabs[idx].full_text)
        .replace('\0', " ");
    let Ok(len) = std::ffi::c_int::try_from(block.len()) else {
        app.status_notice = Some("Column block too large for clipboard.".to_owned());
        app.refresh_reader_and_status(idx);
        return;
    };
    let disp = (app.gtk.gdk_display_get_default)();
    let cb = if disp.is_null() {
        std::ptr::null_mut()
    } else {
        (app.gtk.gtk_clipboard_get_default)(disp)
    };
    if cb.is_null() {
        app.status_notice = Some("Clipboard unavailable.".to_owned());
        app.refresh_reader_and_status(idx);
        return;
    }
    (app.gtk.gtk_clipboard_set_text)(cb, block.as_ptr().cast(), len);
    app.status_notice = Some(format!(
        "Copied column block ({} row(s))",
        app.tabs[idx].multi_cursor.caret_count()
    ));
    app.refresh_reader_and_status(idx);
}

/// Pastes clipboard lines as a multi-cursor column block (`Alt+Shift+V`).
pub(crate) unsafe fn paste_column_block_active(app: &mut LinuxApp) {
    let Some(idx) = active_eligible_tab(app) else {
        return;
    };
    if app.tabs[idx].read_only {
        app.status_notice = Some("Document is read-only".to_owned());
        app.refresh_reader_and_status(idx);
        return;
    }
    let clip = read_gtk_clipboard(app);
    // Re-validate active tab & guards after `gtk_clipboard_wait_for_text`'s nested loop.
    let Some(idx) = active_eligible_tab(app) else {
        return;
    };
    let Some(clip) = clip.filter(|s| !s.is_empty()) else {
        app.status_notice = Some("Clipboard is empty".to_owned());
        app.refresh_reader_and_status(idx);
        return;
    };
    if app.tabs[idx].read_only {
        app.status_notice = Some("Document is read-only".to_owned());
        app.refresh_reader_and_status(idx);
        return;
    }
    ensure_primary(app, idx);
    let src = app.tabs[idx].full_text.clone();
    let updated = app.tabs[idx].multi_cursor.paste_column_block(&src, &clip);
    apply_mc_text(app, idx, updated, None);
}

/// Handles `Alt+Shift+*` multi-cursor/column shortcuts and live typing while multi-cursor is active.
/// Returns `true` if the key event was consumed.
pub(crate) unsafe fn handle_key_press(
    app: &mut LinuxApp,
    keyval: c_uint,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> bool {
    let Some(idx) = app.active_index() else {
        return false;
    };
    if app.tabs[idx].src_view.is_null() {
        return false;
    }
    let focused = app
        .gutter_ffi
        .as_ref()
        .is_none_or(|ffi| (ffi.gtk_widget_has_focus)(app.tabs[idx].src_view) != 0);
    if !focused {
        return false;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    if src_buf.is_null() {
        return false;
    }
    if crate::linux::large_file_gtk::is_large_file(app.tabs[idx].stats.bytes)
        || (app.tabs[idx].full_text.is_empty()
            && (app.gtk.gtk_text_buffer_get_char_count)(src_buf) > 0)
    {
        return false;
    }

    // Alt+F3: Select All Occurrences of selection or word under caret
    if alt && !ctrl && !shift && keyval == GDK_KEY_F3 {
        select_all_occurrences_active(app);
        return true;
    }

    // Alt+Shift+Arrows / C / V / Esc
    if alt && shift && !ctrl {
        match keyval {
            GDK_KEY_DOWN => {
                add_caret_below_active(app);
                return true;
            }
            GDK_KEY_UP => {
                add_caret_above_active(app);
                return true;
            }
            GDK_KEY_RIGHT | GDK_KEY_LEFT => {
                extend_column_active(app, if keyval == GDK_KEY_RIGHT { 1 } else { -1 });
                return true;
            }
            GDK_KEY_ESCAPE => {
                clear_multi_cursor_active(app);
                return true;
            }
            _ => {
                let lower = char::from_u32(keyval).map(|c| c.to_ascii_lowercase());
                if lower == Some('c') {
                    copy_column_block_active(app);
                    return true;
                }
                if lower == Some('v') {
                    paste_column_block_active(app);
                    return true;
                }
            }
        }
    }

    if !app.tabs[idx].multi_cursor.is_multi() {
        return false;
    }

    if keyval == GDK_KEY_ESCAPE {
        clear_multi_cursor_active(app);
        return true;
    }
    if ctrl
        || matches!(
            keyval,
            GDK_KEY_UP | GDK_KEY_DOWN | GDK_KEY_HOME | GDK_KEY_END
        )
    {
        app.tabs[idx].multi_cursor.clear();
        queue_gutter_redraw(app, idx);
        return false;
    }
    if !ctrl && !alt {
        match keyval {
            GDK_KEY_RETURN | GDK_KEY_KP_ENTER => {
                if !app.tabs[idx].read_only {
                    let src = app.tabs[idx].full_text.clone();
                    let updated = app.tabs[idx]
                        .multi_cursor
                        .apply_replace_or_insert(&src, "\n");
                    apply_mc_text(app, idx, updated, None);
                }
                return true;
            }
            GDK_KEY_BACKSPACE => {
                if !app.tabs[idx].read_only {
                    let src = app.tabs[idx].full_text.clone();
                    let updated = app.tabs[idx].multi_cursor.apply_backspace_or_rect(&src);
                    apply_mc_text(app, idx, updated, Some(McEditKind::Backspace));
                }
                return true;
            }
            GDK_KEY_DELETE => {
                if !app.tabs[idx].read_only {
                    let src = app.tabs[idx].full_text.clone();
                    let updated = app.tabs[idx].multi_cursor.apply_delete_or_rect(&src);
                    apply_mc_text(app, idx, updated, Some(McEditKind::Delete));
                }
                return true;
            }
            GDK_KEY_LEFT | GDK_KEY_RIGHT if !shift => {
                let delta = if keyval == GDK_KEY_RIGHT { 1 } else { -1 };
                let src = app.tabs[idx].full_text.clone();
                app.tabs[idx]
                    .multi_cursor
                    .move_carets_horizontal(&src, delta);
                position_primary_caret(app, idx);
                queue_gutter_redraw(app, idx);
                app.refresh_reader_and_status(idx);
                return true;
            }
            GDK_KEY_TAB => {
                if !app.tabs[idx].read_only {
                    let src = app.tabs[idx].full_text.clone();
                    let updated = app.tabs[idx]
                        .multi_cursor
                        .apply_replace_or_insert(&src, "\t");
                    apply_mc_text(app, idx, updated, Some(McEditKind::Insert));
                }
                return true;
            }
            _ => {
                let uni = app
                    .gutter_ffi
                    .as_ref()
                    .map_or(0, |ffi| (ffi.gdk_keyval_to_unicode)(keyval));
                if let Some(ch) = char::from_u32(uni).filter(|c| !c.is_control()) {
                    if !app.tabs[idx].read_only {
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        let src = app.tabs[idx].full_text.clone();
                        let updated = app.tabs[idx].multi_cursor.apply_replace_or_insert(&src, s);
                        apply_mc_text(app, idx, updated, Some(McEditKind::Insert));
                    }
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::multi_cursor::MultiCursorState;

    #[test]
    fn multicursor_palette_helpers_guard_and_format() {
        assert_eq!(
            format_multicursor_notice(Some("2 carets"), "fallback"),
            "Multi-cursor: 2 carets (Esc to exit)"
        );
        assert_eq!(
            format_multicursor_notice(None, "Multi-cursor: already at last line"),
            "Multi-cursor: already at last line"
        );
        let text = "alpha\nbeta\ngamma";
        let mut mc = MultiCursorState::default();
        mc.set_primary(Caret { line: 1, col: 0 });
        mc.add_caret_below(text);
        assert_eq!(mc.caret_count(), 2);
        mc.add_caret_above(text);
        assert_eq!(mc.caret_count(), 3);
        // Boundary checks: adding beyond first or last line leaves caret count unchanged.
        mc.add_caret_below(text);
        assert_eq!(mc.caret_count(), 3);
        mc.add_caret_above(text);
        assert_eq!(mc.caret_count(), 3);
        assert!(mc.is_multi());
        mc.clear();
        assert!(!mc.is_multi());
    }

    #[test]
    fn multicursor_column_block_parity() {
        let text = "abcd\nefgh\nijkl";
        let mut mc = MultiCursorState::default();
        mc.set_primary(Caret { line: 0, col: 1 });
        mc.add_caret_below(text);
        mc.extend_column_horizontal(2);
        assert_eq!(mc.copy_column_block(text), "bc\nfg");
        assert_eq!(mc.paste_column_block(text, "XY\nZW"), "aXYd\neZWh\nijkl");
        mc.extend_column_horizontal(-1);
        assert_eq!(mc.copy_column_block(text), "b\nf");
        mc.extend_column_horizontal(-1);
        mc.extend_column_horizontal(-2);
        assert!(mc.is_multi());
        assert_eq!(mc.caret_count(), 2);
        let ragged = "a\nefgh";
        let mut mc2 = MultiCursorState::default();
        mc2.set_primary(Caret { line: 0, col: 0 });
        mc2.add_caret_below(ragged);
        mc2.extend_column_horizontal(2);
        assert_eq!(mc2.copy_column_block(ragged), "a\nef");
        assert_eq!(mc2.paste_column_block(ragged, "Z"), "Z\nZgh");
    }
}
