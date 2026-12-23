//! Linux GTK 3 interactive Multi-Cursor & Column Block Editing
//! (`Alt+Shift+Arrows`, live typing/Backspace/Delete/Esc, `Alt+Shift+C/V`).

use std::ffi::c_uint;

use notezero::core::code_fold::visible_source_line_map;
use notezero::core::multi_cursor::{caret_to_byte_offset, Caret};

use crate::linux::actions::byte_to_char;
use crate::linux::fold_gutter_gtk::{
    queue_gutter_redraw, read_gtk_clipboard, reload_projected_buffer, tab_fold_regions,
};
use crate::linux::gtk_ffi::GtkTextIter;
use crate::linux::reader_interactive;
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
    let Some(&primary) = app.tabs[idx].multi_cursor.carets().first() else {
        return;
    };
    let buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    let byte_off = caret_to_byte_offset(&app.tabs[idx].full_text, primary);
    let char_off = byte_to_char(&app.tabs[idx].full_text, byte_off);
    let mut iter = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut iter, char_off as std::ffi::c_int);
    (app.gtk.gtk_text_buffer_select_range)(buf, &iter, &iter);
}

unsafe fn apply_mc_text(app: &mut LinuxApp, idx: usize, updated: String) {
    if updated != app.tabs[idx].full_text {
        if !app.tabs[idx].fold.collapsed_lines().is_empty() {
            app.tabs[idx].fold.unfold_all();
        }
        app.tabs[idx].full_text = updated.clone();
        reader_interactive::record_undo_snapshot(&mut app.tabs[idx], &updated);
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
    let focused = app
        .gutter_ffi
        .as_ref()
        .is_none_or(|ffi| (ffi.gtk_widget_has_focus)(app.tabs[idx].src_view) != 0);
    if !focused {
        return false;
    }

    // Alt+Shift+Arrows / C / V / Esc
    if alt && shift && !ctrl {
        match keyval {
            GDK_KEY_DOWN => {
                ensure_primary(app, idx);
                let text = app.tabs[idx].full_text.clone();
                app.tabs[idx].multi_cursor.add_caret_below(&text);
                if let Some(s) = app.tabs[idx].multi_cursor.status_summary() {
                    app.status_notice = Some(format!("Multi-cursor: {s} (Esc to exit)"));
                }
                queue_gutter_redraw(app, idx);
                app.refresh_reader_and_status(idx);
                return true;
            }
            GDK_KEY_UP => {
                ensure_primary(app, idx);
                let text = app.tabs[idx].full_text.clone();
                app.tabs[idx].multi_cursor.add_caret_above(&text);
                if let Some(s) = app.tabs[idx].multi_cursor.status_summary() {
                    app.status_notice = Some(format!("Multi-cursor: {s} (Esc to exit)"));
                }
                queue_gutter_redraw(app, idx);
                app.refresh_reader_and_status(idx);
                return true;
            }
            GDK_KEY_RIGHT | GDK_KEY_LEFT => {
                ensure_primary(app, idx);
                let delta = if keyval == GDK_KEY_RIGHT { 1 } else { -1 };
                app.tabs[idx].multi_cursor.extend_column_horizontal(delta);
                if let Some(s) = app.tabs[idx].multi_cursor.status_summary() {
                    app.status_notice = Some(format!("Column select: {s} (Esc to exit)"));
                }
                queue_gutter_redraw(app, idx);
                app.refresh_reader_and_status(idx);
                return true;
            }
            GDK_KEY_ESCAPE => {
                app.tabs[idx].multi_cursor.clear();
                app.status_notice = Some("Multi-cursor cleared".to_owned());
                queue_gutter_redraw(app, idx);
                app.refresh_reader_and_status(idx);
                return true;
            }
            _ => {
                let lower = char::from_u32(keyval).map(|c| c.to_ascii_lowercase());
                if lower == Some('c') {
                    ensure_primary(app, idx);
                    let block = app.tabs[idx]
                        .multi_cursor
                        .copy_column_block(&app.tabs[idx].full_text);
                    let disp = (app.gtk.gdk_display_get_default)();
                    if !disp.is_null() {
                        let cb = (app.gtk.gtk_clipboard_get_default)(disp);
                        if !cb.is_null() {
                            (app.gtk.gtk_clipboard_set_text)(
                                cb,
                                block.as_ptr().cast(),
                                block.len() as std::ffi::c_int,
                            );
                        }
                    }
                    app.status_notice = Some(format!(
                        "Copied column block ({} row(s))",
                        app.tabs[idx].multi_cursor.caret_count()
                    ));
                    app.refresh_reader_and_status(idx);
                    return true;
                }
                if lower == Some('v') {
                    if app.tabs[idx].read_only {
                        app.status_notice = Some("Document is read-only".to_owned());
                        app.refresh_reader_and_status(idx);
                        return true;
                    }
                    if let Some(clip) = read_gtk_clipboard(app) {
                        ensure_primary(app, idx);
                        let src = app.tabs[idx].full_text.clone();
                        let updated = app.tabs[idx].multi_cursor.paste_column_block(&src, &clip);
                        apply_mc_text(app, idx, updated);
                    }
                    return true;
                }
            }
        }
    }

    if !app.tabs[idx].multi_cursor.is_multi() {
        return false;
    }

    if keyval == GDK_KEY_ESCAPE {
        app.tabs[idx].multi_cursor.clear();
        app.status_notice = Some("Multi-cursor cleared".to_owned());
        queue_gutter_redraw(app, idx);
        app.refresh_reader_and_status(idx);
        return true;
    }
    if ctrl
        || matches!(
            keyval,
            GDK_KEY_RETURN
                | GDK_KEY_KP_ENTER
                | GDK_KEY_UP
                | GDK_KEY_DOWN
                | GDK_KEY_HOME
                | GDK_KEY_END
        )
    {
        app.tabs[idx].multi_cursor.clear();
        queue_gutter_redraw(app, idx);
        return false;
    }
    if !ctrl && !alt {
        match keyval {
            GDK_KEY_BACKSPACE => {
                if !app.tabs[idx].read_only {
                    let src = app.tabs[idx].full_text.clone();
                    let updated = app.tabs[idx].multi_cursor.apply_backspace_or_rect(&src);
                    apply_mc_text(app, idx, updated);
                }
                return true;
            }
            GDK_KEY_DELETE => {
                if !app.tabs[idx].read_only {
                    let src = app.tabs[idx].full_text.clone();
                    let updated = app.tabs[idx].multi_cursor.apply_delete_or_rect(&src);
                    apply_mc_text(app, idx, updated);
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
                return true;
            }
            GDK_KEY_TAB => {
                if !app.tabs[idx].read_only {
                    let src = app.tabs[idx].full_text.clone();
                    let updated = app.tabs[idx]
                        .multi_cursor
                        .apply_replace_or_insert(&src, "\t");
                    apply_mc_text(app, idx, updated);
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
                        apply_mc_text(app, idx, updated);
                    }
                    return true;
                }
            }
        }
    }
    false
}
