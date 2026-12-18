//! Interactive click handling for Linux GTK 3 Reader View:
//! - `[[WikiLinks]]` (including `#heading` jumps) and safe external URLs (`xdg-open`)
//! - `- [ ]` / `- [x]` task checkboxes (`toggle_task_line` with read-only guard)
//! - Secret Shield pills (click to reveal/mask + copy raw secret to GTK clipboard)

use std::ffi::{c_int, c_uint};
use std::path::Path;

use notezero::core::checkbox::toggle_task_line;
use notezero::core::encoding::compute_stats;
use notezero::core::reader::{detect_format, extract_outline, parse_document};
use notezero::core::security::is_safe_link;
use notezero::core::wikilinks::{resolve_wikilink, WIKILINK_SCHEME};

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkTextIter, GtkWidget, GTK_TEXT_WINDOW_TEXT,
};
use crate::linux::reader_tags::{LinuxHitKind, LinuxReaderHit};
use crate::linux::LinuxApp;

pub(crate) unsafe fn configure_reader_view(gtk: &GtkLib, rdr_view: GtkWidget) {
    (gtk.gtk_text_view_set_left_margin)(rdr_view, 28);
    (gtk.gtk_text_view_set_right_margin)(rdr_view, 28);
    (gtk.gtk_text_view_set_top_margin)(rdr_view, 16);
    (gtk.gtk_text_view_set_bottom_margin)(rdr_view, 16);
}

pub(crate) unsafe fn connect_reader_clicks(gtk: &GtkLib, rdr_view: GtkWidget, app_ptr: GPointer) {
    gtk.connect(
        rdr_view,
        "button-press-event",
        std::mem::transmute::<
            unsafe extern "C" fn(GtkWidget, GPointer, GPointer) -> c_int,
            GCallback,
        >(on_reader_button_press),
        app_ptr,
    );
}

pub(crate) unsafe fn refresh_reader_and_status(app: &mut LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get_mut(idx) else {
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    let text = app.gtk.read_buffer(src_buf);
    tab.format = detect_format(tab.path.as_deref(), &text);
    let doc = tab.ast_cache.parse_document(&text, tab.path.as_deref());
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
    tab.reader_hits = crate::linux::reader_tags::render_document_rich(
        &app.gtk,
        rdr_buf,
        &doc,
        app.theme,
        &tab.revealed_secrets,
    );

    let stats = compute_stats(&text);
    let prefix = if tab.dirty { "*" } else { "" };
    let ro = if tab.read_only { " [Read-Only]" } else { "" };
    let tab_lbl = cstr(&format!("{prefix}{}", tab.title));
    (app.gtk.gtk_notebook_set_tab_label_text)(app.notebook, tab.page_root, tab_lbl.as_ptr());

    let win_title = cstr(&format!("{prefix}{}{ro} — NoteZero", tab.title));
    (app.gtk.gtk_window_set_title)(app.window, win_title.as_ptr());
    (app.gtk.gtk_header_bar_set_title)(app.header, win_title.as_ptr());
    let sub = cstr(tab.path.as_deref().unwrap_or("Unsaved buffer"));
    (app.gtk.gtk_header_bar_set_subtitle)(app.header, sub.as_ptr());

    let status = cstr(&format!(
        "{} lines  |  {} words  |  {} chars  |  {} min read  |  {}  |  {}  |  {}{ro}",
        stats.lines,
        stats.words,
        stats.chars,
        stats.reading_minutes,
        tab.format.badge(),
        tab.line_ending.short_name(),
        tab.encoding.display_name(),
    ));
    (app.gtk.gtk_label_set_text)(app.status_label, status.as_ptr());
}

pub(crate) unsafe fn mark_last_tab_read_only(app: &mut LinuxApp) {
    if let Some(t) = app.tabs.last_mut() {
        t.read_only = true;
        (app.gtk.gtk_text_view_set_editable)(t.src_view, 0);
    }
}

/// Looks up the interactive Reader hit target covering `char_off` (inclusive start, exclusive end).
pub(crate) fn hit_at_char_offset(
    hits: &[LinuxReaderHit],
    char_off: usize,
) -> Option<&LinuxReaderHit> {
    hits.iter()
        .find(|h| char_off >= h.start_char && char_off < h.end_char)
}

unsafe fn set_status_notice(app: &LinuxApp, msg: &str) {
    let s = cstr(msg);
    (app.gtk.gtk_label_set_text)(app.status_label, s.as_ptr());
}

unsafe fn copy_to_gtk_clipboard(app: &LinuxApp, text: &str) {
    let display = (app.gtk.gdk_display_get_default)();
    if display.is_null() {
        return;
    }
    let clip = (app.gtk.gtk_clipboard_get_default)(display);
    if clip.is_null() {
        return;
    }
    (app.gtk.gtk_clipboard_set_text)(clip, text.as_ptr().cast(), text.len() as c_int);
}

unsafe fn scroll_active_to_line(app: &LinuxApp, idx: usize, line_1based: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    let text = app.gtk.read_buffer(src_buf);
    let mut char_off: usize = 0;
    for (i, line) in text.split('\n').enumerate() {
        if i + 1 >= line_1based {
            break;
        }
        char_off += line.chars().count() + 1;
    }
    let mut it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut it, char_off as c_int);
    (app.gtk.gtk_text_view_scroll_to_iter)(tab.src_view, &mut it, 0.15, 1, 0.0, 0.15);
}

unsafe fn handle_link_click(app: &mut LinuxApp, idx: usize, url: &str, safe: bool) {
    if let Some(target) = url.strip_prefix(WIKILINK_SCHEME) {
        let (note_target, heading_opt) = match target.split_once('#') {
            Some((n, h)) => (n.trim(), Some(h.trim())),
            None => (target.trim(), None),
        };
        let active_path_owned = app.tabs.get(idx).and_then(|t| t.path.clone());
        let active_path = active_path_owned.as_deref().map(Path::new);
        let ws_root = active_path.and_then(Path::parent);
        if let Some(resolved) = resolve_wikilink(note_target, active_path, ws_root) {
            if let Some(path_str) = resolved.to_str() {
                app.open_path(path_str);
                if let Some(heading) = heading_opt.filter(|h| !h.is_empty()) {
                    if let Some(new_idx) = app.active_index() {
                        let src_buf =
                            (app.gtk.gtk_text_view_get_buffer)(app.tabs[new_idx].src_view);
                        let text = app.gtk.read_buffer(src_buf);
                        let doc = parse_document(&text, app.tabs[new_idx].path.as_deref());
                        let outline = extract_outline(&doc);
                        let needle = heading.to_ascii_lowercase();
                        if let Some(item) = outline
                            .iter()
                            .find(|o| o.title.to_ascii_lowercase().contains(&needle))
                        {
                            scroll_active_to_line(app, new_idx, item.source_line.max(1));
                        }
                    }
                }
            }
        } else {
            set_status_notice(app, &format!("Note not found: [[{target}]]"));
        }
        return;
    }
    if safe && is_safe_link(url) {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    } else {
        set_status_notice(app, "Blocked unsafe link scheme.");
    }
}

/// GTK `button-press-event` callback for Linux Reader View (`rdr_view`).
pub(crate) unsafe extern "C" fn on_reader_button_press(
    widget: GtkWidget,
    event: GPointer,
    data: GPointer,
) -> c_int {
    let app = &mut *(data as *mut LinuxApp);
    let mut button: c_uint = 0;
    if (app.gtk.gdk_event_get_button)(event, &mut button) == 0 || button != 1 {
        return 0;
    }
    let mut wx: f64 = 0.0;
    let mut wy: f64 = 0.0;
    if (app.gtk.gdk_event_get_coords)(event, &mut wx, &mut wy) == 0 {
        return 0;
    }
    let mut bx: c_int = 0;
    let mut by: c_int = 0;
    (app.gtk.gtk_text_view_window_to_buffer_coords)(
        widget,
        GTK_TEXT_WINDOW_TEXT,
        wx as c_int,
        wy as c_int,
        &mut bx,
        &mut by,
    );
    let mut iter = GtkTextIter::zeroed();
    (app.gtk.gtk_text_view_get_iter_at_location)(widget, &mut iter, bx, by);
    let char_off = (app.gtk.gtk_text_iter_get_offset)(&iter);
    if char_off < 0 {
        return 0;
    }
    let Some(idx) = app.active_index() else {
        return 0;
    };
    let hit = match hit_at_char_offset(&app.tabs[idx].reader_hits, char_off as usize) {
        Some(h) => h.kind.clone(),
        None => return 0,
    };

    match hit {
        LinuxHitKind::TaskCheckbox { line_1based } => {
            if app.tabs[idx].read_only {
                set_status_notice(app, "Read-only document — Save As to edit.");
                return 1;
            }
            let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
            let text = app.gtk.read_buffer(src_buf);
            if let Some(updated) = toggle_task_line(&text, line_1based) {
                app.suppress_change = true;
                app.gtk.write_buffer(src_buf, &updated);
                app.suppress_change = false;
                app.tabs[idx].dirty = true;
                app.refresh_reader_and_status(idx);
            }
            1
        }
        LinuxHitKind::SecretPill { id, raw } => {
            let revealed =
                if let Some(pos) = app.tabs[idx].revealed_secrets.iter().position(|&x| x == id) {
                    app.tabs[idx].revealed_secrets.remove(pos);
                    false
                } else {
                    app.tabs[idx].revealed_secrets.push(id);
                    copy_to_gtk_clipboard(app, &raw);
                    true
                };
            app.refresh_reader_and_status(idx);
            let msg = if revealed {
                "Secret revealed & copied to clipboard."
            } else {
                "Secret masked."
            };
            set_status_notice(app, msg);
            1
        }
        LinuxHitKind::Link { url, safe } => {
            handle_link_click(app, idx, &url, safe);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::reader_tags::build_styled_segments_with_hits;
    use notezero::core::reader::parse_document;

    #[test]
    fn linux_reader_hits_capture_wikilink_checkbox_and_secret_pill() {
        let synthetic_tok = format!("{}{}", "ghp_", "1234567890abcdef1234567890abcdef1234");
        let md = format!("# Notes\n\n- [ ] Ship [[Roadmap#Phase 1]]\n\nAPI_KEY={synthetic_tok}\n");
        let doc = parse_document(&md, Some("notes.md"));
        let (segs, hits) = build_styled_segments_with_hits(&doc.blocks, &[]);
        let rendered: String = segs.iter().map(|(t, _)| t.as_str()).collect();

        let task_hit = hits
            .iter()
            .find(|h| matches!(h.kind, LinuxHitKind::TaskCheckbox { line_1based: 3 }));
        let Some(th) = task_hit else {
            panic!("expected TaskCheckbox hit on line 3");
        };
        assert_eq!(hit_at_char_offset(&hits, th.start_char), Some(th));

        let wl_hit = hits.iter().find(|h| {
            matches!(&h.kind, LinuxHitKind::Link { url, .. } if url == "wikilink:Roadmap#Phase 1")
        });
        assert!(wl_hit.is_some(), "expected WikiLink hit");

        let sec_hit = hits
            .iter()
            .find(|h| matches!(h.kind, LinuxHitKind::SecretPill { id: 0, .. }));
        assert!(sec_hit.is_some(), "expected SecretPill hit");
        assert!(
            !rendered.contains(&synthetic_tok),
            "secret must be masked when unrevealed"
        );

        let (rev_segs, _) = build_styled_segments_with_hits(&doc.blocks, &[0]);
        let rev_rendered: String = rev_segs.iter().map(|(t, _)| t.as_str()).collect();
        assert!(
            rev_rendered.contains(&synthetic_tok),
            "secret must be shown when revealed"
        );
    }
}
