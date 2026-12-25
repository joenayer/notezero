//! Linux GTK 3 Document & Code Outline Sidebar (`Ctrl+Shift+O`), Notepad++ Line Bookmarks
//! (`Ctrl+F2` / `F2` / `Shift+F2`), and Encoding / Line-Ending cycling.

use std::ffi::c_int;

use notezero::core::bookmarks::BookmarkSet;
use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::reader::{extract_outline, OutlineEntry};

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkTextIter, GtkWidget, GTK_ORIENTATION_HORIZONTAL,
    GTK_ORIENTATION_VERTICAL,
};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::LinuxApp;

const MAX_OUTLINE_TITLE_CHARS: usize = 64;

pub(crate) struct OutlineSidebar {
    pub(crate) container: GtkWidget,
    pub(crate) list_box: GtkWidget,
    pub(crate) toggle_btn: GtkWidget,
    pub(crate) visible: bool,
    pub(crate) entries: Vec<OutlineEntry>,
}

/// Formats an `OutlineEntry` for the GTK 3 outline `GtkListBox` with level indentation,
/// UTF-8 safe title truncation, and a 1-based line badge.
pub(crate) fn format_outline_row(entry: &OutlineEntry) -> String {
    let indent_levels = usize::from(entry.level.saturating_sub(1).min(5));
    let indent = "  ".repeat(indent_levels);
    let title_chars = entry.title.chars().count();
    let title = if title_chars > MAX_OUTLINE_TITLE_CHARS {
        let mut s: String = entry
            .title
            .chars()
            .take(MAX_OUTLINE_TITLE_CHARS.saturating_sub(1))
            .collect();
        s.push('…');
        s
    } else {
        entry.title.clone()
    };
    let line_1based = entry.source_line.max(1);
    format!("{indent}{title}  (L{line_1based})")
}

/// Converts a 1-based `OutlineEntry::source_line` to a 0-based editor line index.
pub(crate) fn outline_entry_target_line_0based(source_line_1based: usize) -> usize {
    source_line_1based.saturating_sub(1)
}

/// Returns the 0-based logical line index containing `char_offset` in `text`.
/// Handles LF (`\n`), CRLF (`\r\n` as a single break), and standalone CR (`\r`).
pub(crate) fn line_at_char_offset(text: &str, char_offset: usize) -> usize {
    let mut line = 0usize;
    let mut chars = text.chars().enumerate().peekable();
    while let Some((idx, ch)) = chars.next() {
        if idx >= char_offset {
            break;
        }
        if ch == '\n' {
            line += 1;
        } else if ch == '\r' {
            line += 1;
            if let Some(&(next_idx, '\n')) = chars.peek() {
                if next_idx < char_offset {
                    let _ = chars.next();
                } else {
                    break;
                }
            }
        }
    }
    line
}

/// Returns the starting Unicode scalar (`char`) offset of `target_line_0based` in `text`.
/// Handles LF (`\n`), CRLF (`\r\n` as a single break), and standalone CR (`\r`).
pub(crate) fn char_offset_for_line(text: &str, target_line_0based: usize) -> usize {
    if target_line_0based == 0 {
        return 0;
    }
    let mut cur_line = 0usize;
    let mut offset = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        offset += 1;
        if ch == '\n' {
            cur_line += 1;
            if cur_line == target_line_0based {
                return offset;
            }
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                offset += 1;
            }
            cur_line += 1;
            if cur_line == target_line_0based {
                return offset;
            }
        }
    }
    offset
}

/// Cycles file encoding across all 5 supported NoteZero encodings.
pub(crate) fn next_encoding(enc: Encoding) -> Encoding {
    match enc {
        Encoding::Utf8 => Encoding::Utf8Bom,
        Encoding::Utf8Bom => Encoding::Utf16Le,
        Encoding::Utf16Le => Encoding::Utf16Be,
        Encoding::Utf16Be => Encoding::Ansi,
        Encoding::Ansi => Encoding::Utf8,
    }
}

/// Cycles line ending across LF -> CRLF -> CR -> LF.
pub(crate) fn next_line_ending(eol: LineEnding) -> LineEnding {
    match eol {
        LineEnding::Lf => LineEnding::Crlf,
        LineEnding::Crlf => LineEnding::Cr,
        LineEnding::Cr => LineEnding::Lf,
    }
}

/// Toggles a 0-based line bookmark and returns a concise status-bar message.
pub(crate) fn toggle_bookmark_status(bookmarks: &mut BookmarkSet, line_0based: usize) -> String {
    let line_1based = line_0based.saturating_add(1);
    if bookmarks.toggle(line_0based) {
        format!("Bookmarked line {line_1based} ({} total)", bookmarks.len())
    } else {
        format!(
            "Removed bookmark on line {line_1based} ({} remaining)",
            bookmarks.len()
        )
    }
}

/// Resolves the next/previous bookmarked line (0-based) with wrap-around and status text.
pub(crate) fn navigate_bookmark_target(
    bookmarks: &BookmarkSet,
    current_line_0based: usize,
    forward: bool,
) -> Option<(usize, String)> {
    let target = if forward {
        bookmarks.next_after(current_line_0based)?
    } else {
        bookmarks.prev_before(current_line_0based)?
    };
    let line_1based = target.saturating_add(1);
    Some((
        target,
        format!("Bookmark line {line_1based} ({} total)", bookmarks.len()),
    ))
}

unsafe extern "C" fn destroy_child_widget(child: GtkWidget, gtk_ptr: GPointer) {
    let gtk = &*(gtk_ptr as *const GtkLib);
    (gtk.gtk_widget_destroy)(child);
}

/// Builds the collapsible Outline sidebar and packs `[sidebar | notebook]` into `root_box`.
pub(crate) unsafe fn build_outline_sidebar(
    gtk: &GtkLib,
    header: GtkWidget,
    root_box: GtkWidget,
    notebook: GtkWidget,
) -> OutlineSidebar {
    let toggle_btn = (gtk.gtk_button_new_with_label)(cstr("Outline").as_ptr());
    (gtk.gtk_widget_set_tooltip_text)(
        toggle_btn,
        cstr("Toggle Document / Code Outline (Ctrl+Shift+O)").as_ptr(),
    );
    gtk.set_accessible_name(toggle_btn, "Outline Sidebar");
    (gtk.gtk_header_bar_pack_end)(header, toggle_btn);

    let main_paned = (gtk.gtk_paned_new)(GTK_ORIENTATION_HORIZONTAL);
    let container = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 4);
    (gtk.gtk_widget_set_size_request)(container, 240, -1);

    let heading = (gtk.gtk_label_new)(cstr("Outline").as_ptr());
    (gtk.gtk_label_set_xalign)(heading, 0.0);
    (gtk.gtk_box_pack_start)(container, heading, 0, 0, 6);

    let scroll = (gtk.gtk_scrolled_window_new)(std::ptr::null_mut(), std::ptr::null_mut());
    let list_box = (gtk.gtk_list_box_new)();
    gtk.set_accessible_name(list_box, "Document Outline");
    (gtk.gtk_container_add)(scroll, list_box);
    (gtk.gtk_box_pack_start)(container, scroll, 1, 1, 0);

    (gtk.gtk_paned_pack1)(main_paned, container, 0, 0);
    (gtk.gtk_paned_pack2)(main_paned, notebook, 1, 0);
    (gtk.gtk_paned_set_position)(main_paned, 240);
    (gtk.gtk_box_pack_start)(root_box, main_paned, 1, 1, 0);

    OutlineSidebar {
        container,
        list_box,
        toggle_btn,
        visible: false,
        entries: Vec::new(),
    }
}

/// Connects HeaderBar Outline button and list-row activation signals.
pub(crate) unsafe fn connect_signals(app: &LinuxApp, app_ptr: GPointer) {
    app.gtk.connect(
        app.outline.toggle_btn,
        "clicked",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
            on_toggle_outline,
        ),
        app_ptr,
    );
    app.gtk.connect(
        app.outline.list_box,
        "row-activated",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), GCallback>(
            on_outline_row_activated,
        ),
        app_ptr,
    );
}

/// Toggles the collapsible Outline sidebar visibility and refreshes entries when shown.
pub(crate) unsafe fn toggle_outline(app: &mut LinuxApp) {
    app.outline.visible = !app.outline.visible;
    (app.gtk.gtk_widget_set_visible)(app.outline.container, c_int::from(app.outline.visible));
    if app.outline.visible {
        if let Some(idx) = app.active_index() {
            refresh_outline(app, idx);
        }
        set_status_notice(
            app,
            &format!("Outline: {} item(s)", app.outline.entries.len()),
        );
    } else {
        set_status_notice(app, "Outline hidden");
    }
}

/// Refreshes the Outline sidebar entries for `tab_idx` when the sidebar is visible.
pub(crate) unsafe fn refresh_outline(app: &mut LinuxApp, tab_idx: usize) {
    if !app.outline.visible || tab_idx >= app.tabs.len() {
        return;
    }
    let gtk_ptr: GPointer = (&app.gtk as *const GtkLib).cast_mut().cast();
    (app.gtk.gtk_container_foreach)(app.outline.list_box, destroy_child_widget, gtk_ptr);

    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[tab_idx].src_view);
    let total_bytes = app.tabs[tab_idx].stats.bytes;
    let full = if app.tabs[tab_idx].fold.collapsed_lines().is_empty()
        && crate::linux::large_file_gtk::is_large_file(total_bytes)
    {
        crate::linux::large_file_gtk::read_buffer_prefix(
            &app.gtk,
            src_buf,
            crate::linux::large_file_gtk::READER_PREVIEW_MAX_BYTES as c_int,
        )
    } else {
        crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[tab_idx])
    };
    let path_owned = app.tabs[tab_idx].path.clone();
    let entries = {
        let doc = crate::linux::large_file_gtk::parse_reader_document_capped(
            &mut app.tabs[tab_idx].ast_cache,
            &full,
            total_bytes,
            path_owned.as_deref(),
            app.mask_secrets,
        );
        extract_outline(&doc)
    };

    if entries.is_empty() {
        let empty_lbl = (app.gtk.gtk_label_new)(cstr("(No headings or symbols)").as_ptr());
        (app.gtk.gtk_label_set_xalign)(empty_lbl, 0.0);
        (app.gtk.gtk_list_box_insert)(app.outline.list_box, empty_lbl, -1);
    } else {
        for entry in &entries {
            let row_text = format_outline_row(entry);
            let lbl = (app.gtk.gtk_label_new)(cstr(&row_text).as_ptr());
            (app.gtk.gtk_label_set_xalign)(lbl, 0.0);
            (app.gtk.gtk_list_box_insert)(app.outline.list_box, lbl, -1);
        }
    }
    app.outline.entries = entries;
    (app.gtk.gtk_widget_show_all)(app.outline.list_box);
}

/// Jumps the active tab's source caret to `line_0based` (unfolding if needed) and scrolls to it.
/// In pure Reader mode, switches to Split mode so the jumped source line is immediately visible.
pub(crate) unsafe fn jump_active_tab_to_line(app: &mut LinuxApp, line_0based: usize) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if app.mode == notezero::core::settings::ReaderMode::Reader {
        app.mode = notezero::core::settings::ReaderMode::Split;
        app.apply_mode_to_all_tabs();
    }
    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        app.tabs[idx].fold.unfold_all();
        crate::linux::fold_gutter_gtk::reload_projected_buffer(app, idx);
    }
    let src_view = app.tabs[idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let full = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let offset = char_offset_for_line(&full, line_0based);
    let mut it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut it, offset as c_int);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &it, &it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut it, 0.15, 0, 0.0, 0.35);
    (app.gtk.gtk_widget_grab_focus)(src_view);
}

pub(crate) unsafe fn current_cursor_line_0based(app: &LinuxApp, tab_idx: usize) -> usize {
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[tab_idx].src_view);
    let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
    if mark.is_null() {
        return 0;
    }
    let mut it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut it, mark);
    let char_off = ((app.gtk.gtk_text_iter_get_offset)(&it)).max(0) as usize;
    let visible = app.gtk.read_buffer(src_buf);
    let vis_line = line_at_char_offset(&visible, char_off);
    let tab = &app.tabs[tab_idx];
    if tab.fold.collapsed_lines().is_empty() {
        vis_line
    } else {
        let regions =
            notezero::core::code_fold::detect_fold_regions(&tab.full_text, tab.path.as_deref());
        let projected = tab.fold.project_visible(&tab.full_text, &regions);
        projected
            .get(vis_line)
            .or_else(|| projected.last())
            .map_or(vis_line, |vl| vl.source_line)
    }
}

/// Toggles a Notepad++-style bookmark on the active tab's current line (`Ctrl+F2`).
pub(crate) unsafe fn toggle_bookmark_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let line = current_cursor_line_0based(app, idx);
    let msg = toggle_bookmark_status(&mut app.tabs[idx].bookmarks, line);
    set_status_notice(app, &msg);
}

/// Jumps to the next (`F2`) or previous (`Shift+F2`) bookmark in the active tab.
pub(crate) unsafe fn navigate_bookmark_active(app: &mut LinuxApp, forward: bool) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let cur = current_cursor_line_0based(app, idx);
    if let Some((target_line, msg)) =
        navigate_bookmark_target(&app.tabs[idx].bookmarks, cur, forward)
    {
        jump_active_tab_to_line(app, target_line);
        set_status_notice(app, &msg);
    } else {
        set_status_notice(app, "No bookmarks in current tab (press Ctrl+F2 to add)");
    }
}

/// Clears all bookmarks in the active tab.
pub(crate) unsafe fn clear_bookmarks_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    app.tabs[idx].bookmarks.clear();
    set_status_notice(app, "Cleared all bookmarks in current tab");
}

/// Cycles the active tab's file encoding (`UTF-8` -> `UTF-8 BOM` -> `UTF-16 LE` -> `UTF-16 BE` -> `ANSI`).
pub(crate) unsafe fn cycle_encoding_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if crate::linux::reader_interactive::reject_if_read_only(app, idx) {
        return;
    }
    let next = next_encoding(app.tabs[idx].encoding);
    app.tabs[idx].encoding = next;
    app.tabs[idx].meta_dirty = true;
    app.tabs[idx].dirty = true;
    app.refresh_reader_and_status(idx);
    set_status_notice(app, &format!("Encoding set to {}", next.display_name()));
}

/// Cycles the active tab's line ending (`LF` -> `CRLF` -> `CR`).
pub(crate) unsafe fn cycle_line_ending_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if crate::linux::reader_interactive::reject_if_read_only(app, idx) {
        return;
    }
    let next = next_line_ending(app.tabs[idx].line_ending);
    app.tabs[idx].line_ending = next;
    app.tabs[idx].meta_dirty = true;
    app.tabs[idx].dirty = true;
    app.refresh_reader_and_status(idx);
    set_status_notice(app, &format!("Line ending set to {}", next.display_name()));
}

unsafe extern "C" fn on_toggle_outline(_w: GPointer, data: GPointer) {
    toggle_outline(&mut *(data as *mut LinuxApp));
}

unsafe extern "C" fn on_outline_row_activated(_lb: GPointer, row: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    if row.is_null() {
        return;
    }
    let idx = (app.gtk.gtk_list_box_row_get_index)(row);
    if idx >= 0 {
        if let Some(entry) = app.outline.entries.get(idx as usize).cloned() {
            jump_active_tab_to_line(app, outline_entry_target_line_0based(entry.source_line));
            set_status_notice(
                app,
                &format!("Jumped to {} (L{})", entry.title, entry.source_line.max(1)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_outline_row_indents_clamps_and_truncates_utf8() {
        let mk = |level, title: &str, source_line| OutlineEntry {
            level,
            title: title.to_owned(),
            source_line,
        };
        assert_eq!(format_outline_row(&mk(0, "Root", 0)), "Root  (L1)");
        assert_eq!(outline_entry_target_line_0based(0), 0);
        assert_eq!(format_outline_row(&mk(1, "Intro", 1)), "Intro  (L1)");
        assert_eq!(outline_entry_target_line_0based(1), 0);
        assert!(!format_outline_row(&mk(1, &"a".repeat(64), 2)).contains('…'));
        assert!(format_outline_row(&mk(1, &"a".repeat(65), 2)).contains('…'));
        assert_eq!(
            format_outline_row(&mk(3, "fn parse_doc", 42)),
            "    fn parse_doc  (L42)"
        );
        assert_eq!(outline_entry_target_line_0based(42), 41);
        let formatted = format_outline_row(&mk(9, &"α".repeat(90), 10));
        assert!(formatted.starts_with("          ") && formatted.ends_with("…  (L10)"));
        assert!(formatted.chars().count() < 110);
    }

    #[test]
    fn issue_138_extract_outline_1based_lines_format_and_jump_accurately() {
        let mut lines = vec!["# Intro Section".to_owned()];
        lines.extend((2..=6).map(|i| format!("Body line {i}.")));
        lines.push("## Café 🚀 Unicode Heading".to_owned());
        lines.extend((8..=24).map(|i| format!("Body line {i}.")));
        lines.push("## Final Section Target".to_owned());
        lines.push("Line 26 final body.".to_owned());
        let md = lines.join("\n");

        let doc = notezero::core::reader::parse_document(&md, Some("demo.md"));
        let entries = extract_outline(&doc);
        assert_eq!(entries.len(), 3);
        assert_eq!(format_outline_row(&entries[0]), "Intro Section  (L1)");
        assert_eq!(
            format_outline_row(&entries[1]),
            "  Café 🚀 Unicode Heading  (L7)"
        );
        assert_eq!(
            format_outline_row(&entries[2]),
            "  Final Section Target  (L25)"
        );
        let jump_line = outline_entry_target_line_0based(entries[2].source_line);
        assert_eq!(jump_line, 24);
        let off = char_offset_for_line(&md, jump_line);
        assert_eq!(
            md.chars().skip(off).take(23).collect::<String>(),
            "## Final Section Target"
        );
    }

    #[test]
    fn line_and_char_offset_round_trip_with_utf8_and_bounds() {
        assert_eq!(line_at_char_offset("", 0), 0);
        assert_eq!(char_offset_for_line("", 0), 0);
        assert_eq!(char_offset_for_line("", 3), 0);
        assert_eq!(line_at_char_offset("single", 4), 0);

        let text = "héllo\n世界\nrust";
        assert_eq!(line_at_char_offset(text, 0), 0);
        assert_eq!(line_at_char_offset(text, 5), 0);
        assert_eq!(line_at_char_offset(text, 6), 1);
        assert_eq!(line_at_char_offset(text, 9), 2);
        assert_eq!(line_at_char_offset(text, 999), 2);

        assert_eq!(char_offset_for_line(text, 0), 0);
        assert_eq!(char_offset_for_line(text, 1), 6);
        assert_eq!(char_offset_for_line(text, 2), 9);
        assert_eq!(char_offset_for_line(text, 50), text.chars().count());

        // CRLF, CR-only, and trailing newline
        let crlf = "a\r\nb\r\nc";
        assert_eq!(char_offset_for_line(crlf, 1), 3);
        assert_eq!(char_offset_for_line(crlf, 2), 6);
        assert_eq!(line_at_char_offset(crlf, 3), 1);
        assert_eq!(line_at_char_offset(crlf, 6), 2);

        let cr_only = "a\rb\rc";
        assert_eq!(char_offset_for_line(cr_only, 1), 2);
        assert_eq!(char_offset_for_line(cr_only, 2), 4);
        assert_eq!(line_at_char_offset(cr_only, 2), 1);
        assert_eq!(line_at_char_offset(cr_only, 4), 2);

        let trailing = "a\nb\n";
        assert_eq!(char_offset_for_line(trailing, 2), 4);
        assert_eq!(line_at_char_offset(trailing, 4), 2);
    }

    #[test]
    fn bookmark_toggle_and_wrap_around_navigation() {
        let mut set = BookmarkSet::default();
        assert!(navigate_bookmark_target(&set, 0, true).is_none());
        set.clear();
        assert!(set.is_empty());

        // Single-bookmark wrap-around (before, on, after)
        let msg1 = toggle_bookmark_status(&mut set, 2);
        assert!(msg1.contains("line 3") && msg1.contains("1 total"));
        assert_eq!(
            navigate_bookmark_target(&set, 0, true).map(|x| x.0),
            Some(2)
        );
        assert_eq!(
            navigate_bookmark_target(&set, 2, true).map(|x| x.0),
            Some(2)
        );
        assert_eq!(
            navigate_bookmark_target(&set, 5, false).map(|x| x.0),
            Some(2)
        );
        assert_eq!(
            navigate_bookmark_target(&set, 2, false).map(|x| x.0),
            Some(2)
        );

        let msg2 = toggle_bookmark_status(&mut set, 7);
        assert!(msg2.contains("line 8") && msg2.contains("2 total"));

        let (next1, lbl1) = navigate_bookmark_target(&set, 0, true).expect("next from 0");
        assert_eq!(next1, 2);
        assert!(lbl1.contains("line 3"));

        let (next2, _) = navigate_bookmark_target(&set, 7, true).expect("wrap forward");
        assert_eq!(next2, 2);

        let (prev1, _) = navigate_bookmark_target(&set, 2, false).expect("wrap backward");
        assert_eq!(prev1, 7);

        let removed = toggle_bookmark_status(&mut set, 2);
        assert!(removed.contains("Removed") && removed.contains("1 remaining"));

        set.clear();
        assert!(set.is_empty());
        assert!(navigate_bookmark_target(&set, 0, true).is_none());
    }

    #[test]
    fn encoding_and_line_ending_cycles_cover_all_variants() {
        let mut enc = Encoding::Utf8;
        let mut seen_enc = Vec::new();
        for _ in 0..5 {
            assert!(!seen_enc.contains(&enc));
            seen_enc.push(enc);
            enc = next_encoding(enc);
        }
        assert_eq!(enc, Encoding::Utf8);
        assert_eq!(seen_enc.len(), 5);

        let mut eol = LineEnding::Lf;
        let mut seen_eol = Vec::new();
        for _ in 0..3 {
            assert!(!seen_eol.contains(&eol));
            seen_eol.push(eol);
            eol = next_line_ending(eol);
        }
        assert_eq!(eol, LineEnding::Lf);
        assert_eq!(seen_eol.len(), 3);
    }
}
