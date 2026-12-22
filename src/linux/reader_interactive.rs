//! Interactive click handling, heading anchor navigation, tab deduplication, and status
//! refresh for Linux GTK 3 Reader View:
//! - `[[WikiLinks]]` (same-file `[[#Heading]]`, cross-file `[[note#Heading]]`, tab dedup)
//! - Local Markdown anchors (`[Text](#heading)`) and safe external URLs (`xdg-open`)
//! - `- [ ]` / `- [x]` task checkboxes (`toggle_task_line` with read-only guard)
//! - Secret Shield pills (click to reveal/mask + copy raw secret to GTK clipboard)

use std::ffi::{c_int, c_uint};
use std::path::Path;

use notezero::core::checkbox::toggle_task_line;
use notezero::core::encoding::{compute_stats, encode_bytes};
use notezero::core::file_watch::{DiskBaseline, FileStamp};
use notezero::core::macros::MAX_MACRO_OUTPUT_BYTES;
use notezero::core::reader::detect_format;
use notezero::core::search::{
    replace_all_mode_bounded, replace_first_mode, SearchMode, SearchOptions,
};
use notezero::core::security::is_safe_link;
use notezero::core::wikilinks::{heading_matches_anchor, resolve_wikilink, WIKILINK_SCHEME};

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkTextIter, GtkWidget, GTK_FILE_CHOOSER_ACTION_SAVE,
    GTK_TEXT_WINDOW_TEXT,
};
use crate::linux::reader_tags::{LinuxHitKind, LinuxReaderHit};
use crate::linux::{file_watch, LinuxApp, LinuxTab};

pub(crate) fn record_undo_snapshot(tab: &mut LinuxTab, text: &str) {
    // Text too large to snapshot is not the saved text: stay dirty, or auto-reload discards it.
    if !tab.undo.push(text.to_owned()) {
        tab.undo.clear_saved();
    }
}

pub(crate) fn record_undo_transition(tab: &mut LinuxTab, before: &str, after: &str) {
    if !tab.undo.record_transition(before, after.to_owned()) {
        tab.undo.clear_saved();
    }
}

pub(crate) unsafe fn undo_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let Some(prev) = app.tabs[idx].undo.undo().map(str::to_owned) else {
        let msg = if app.tabs[idx].undo.is_budget_exceeded() {
            "Undo unavailable for files over 16 MB"
        } else {
            "Nothing to undo"
        };
        set_status_notice(app, msg);
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    app.suppress_change = true;
    app.gtk.write_buffer(src_buf, &prev);
    app.suppress_change = false;
    crate::linux::source_highlight::refresh_tab_syntax(app, idx);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved();
    app.status_notice = None;
    app.refresh_reader_and_status(idx);
}

pub(crate) unsafe fn redo_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let Some(next) = app.tabs[idx].undo.redo().map(str::to_owned) else {
        let msg = if app.tabs[idx].undo.is_budget_exceeded() {
            "Redo unavailable for files over 16 MB"
        } else {
            "Nothing to redo"
        };
        set_status_notice(app, msg);
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    app.suppress_change = true;
    app.gtk.write_buffer(src_buf, &next);
    app.suppress_change = false;
    crate::linux::source_highlight::refresh_tab_syntax(app, idx);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved();
    app.status_notice = None;
    app.refresh_reader_and_status(idx);
}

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
    let (hits, headings) = crate::linux::reader_tags::render_document_rich(
        &app.gtk,
        rdr_buf,
        &doc,
        app.theme,
        &tab.revealed_secrets,
    );
    tab.reader_hits = hits;
    tab.reader_headings = headings;

    let stats = compute_stats(&text);
    let prefix = if tab.dirty { "*" } else { "" };
    let ro = if tab.read_only { " [Read-Only]" } else { "" };
    let ro = format!("{ro}{}", tab.disk.badge());
    let tab_lbl = cstr(&format!("{prefix}{}", tab.title));
    (app.gtk.gtk_notebook_set_tab_label_text)(app.notebook, tab.page_root, tab_lbl.as_ptr());

    let win_title = cstr(&format!("{prefix}{}{ro} — NoteZero", tab.title));
    (app.gtk.gtk_window_set_title)(app.window, win_title.as_ptr());
    (app.gtk.gtk_header_bar_set_title)(app.header, win_title.as_ptr());
    let sub = cstr(tab.path.as_deref().unwrap_or("Unsaved buffer"));
    (app.gtk.gtk_header_bar_set_subtitle)(app.header, sub.as_ptr());

    let status_text = if let Some(notice) = app.status_notice.as_deref() {
        notice.to_owned()
    } else {
        format!(
            "{} lines  |  {} words  |  {} chars  |  {} min read  |  {}  |  {}  |  {}{ro}",
            stats.lines,
            stats.words,
            stats.chars,
            stats.reading_minutes,
            tab.format.badge(),
            tab.line_ending.short_name(),
            tab.encoding.display_name(),
        )
    };
    let status = cstr(&status_text);
    (app.gtk.gtk_label_set_text)(app.status_label, status.as_ptr());
}

pub(crate) unsafe fn save_active_tab(app: &mut LinuxApp, save_as: bool) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let is_one = notezero::core::onenote::is_onenote_extension(app.tabs[idx].path.as_deref());
    let own_path = if !save_as && !is_one && !app.tabs[idx].read_only {
        app.tabs[idx].path.clone()
    } else {
        None
    };
    let picked = own_path.is_none();
    let Some(path) =
        own_path.or_else(|| app.choose_file(GTK_FILE_CHOOSER_ACTION_SAVE, "Save File"))
    else {
        return;
    };
    if !file_watch::confirm_overwrite(app, idx, &path, picked) {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    let text = app.gtk.read_buffer(src_buf);
    let (bytes, _) = encode_bytes(&text, app.tabs[idx].encoding, app.tabs[idx].line_ending);
    match std::fs::write(&path, bytes) {
        Ok(()) => {
            let title = Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&path)
                .to_owned();
            app.tabs[idx].disk = DiskBaseline::synced(FileStamp::read_from_path(&path));
            app.tabs[idx].path = Some(path);
            app.tabs[idx].title = title;
            app.tabs[idx].dirty = false;
            app.tabs[idx].undo.mark_saved();
            app.tabs[idx].read_only = false;
            app.status_notice = None;
            (app.gtk.gtk_text_view_set_editable)(app.tabs[idx].src_view, 1);
            crate::linux::source_highlight::refresh_tab_syntax(app, idx);
            app.refresh_reader_and_status(idx);
        }
        Err(e) => {
            let msg = format!("Save failed ({path}): {e}");
            eprintln!("notezero: {msg}");
            file_watch::note_failed_save(&mut app.tabs[idx], &path);
            app.status_notice = Some(msg);
            app.refresh_reader_and_status(idx);
        }
    }
}

/// Finds an already-open tab whose path matches `target_path` (canonicalized when possible,
/// falling back to exact string equality) so opening a WikiLink never duplicates tabs.
pub(crate) fn find_open_tab_index(tab_paths: &[Option<&str>], target_path: &str) -> Option<usize> {
    let target_canon = std::fs::canonicalize(target_path).ok();
    for (idx, opt_path) in tab_paths.iter().enumerate() {
        let Some(existing) = opt_path else {
            continue;
        };
        if *existing == target_path {
            return Some(idx);
        }
        if let (Some(tc), Ok(ec)) = (&target_canon, std::fs::canonicalize(existing)) {
            if *tc == ec {
                return Some(idx);
            }
        }
    }
    None
}

/// Looks up the interactive Reader hit target covering `char_off` (inclusive start, exclusive end).
pub(crate) fn hit_at_char_offset(
    hits: &[LinuxReaderHit],
    char_off: usize,
) -> Option<&LinuxReaderHit> {
    hits.iter()
        .find(|h| char_off >= h.start_char && char_off < h.end_char)
}

pub(crate) const READ_ONLY_NOTICE: &str = "Read-only document — Save As to edit.";

/// Blocks buffer-mutating actions on a read-only Linux tab and surfaces `READ_ONLY_NOTICE`.
pub(crate) unsafe fn reject_if_read_only(app: &mut LinuxApp, idx: usize) -> bool {
    if app.tabs.get(idx).is_some_and(|t| t.read_only) {
        set_status_notice(app, READ_ONLY_NOTICE);
        return true;
    }
    false
}

/// Pure-Rust read-only-guarded Replace Next (unit-testable without GTK).
pub(crate) fn guarded_replace_first(
    read_only: bool,
    text: &str,
    query: &str,
    replacement: &str,
    from_byte: usize,
    opts: SearchOptions,
    mode: SearchMode,
) -> Result<Option<(String, usize)>, &'static str> {
    if read_only {
        return Err(READ_ONLY_NOTICE);
    }
    Ok(replace_first_mode(
        text,
        query,
        replacement,
        from_byte,
        opts,
        mode,
    ))
}

/// Pure-Rust read-only-guarded Replace All (unit-testable without GTK).
pub(crate) fn guarded_replace_all(
    read_only: bool,
    text: &str,
    query: &str,
    replacement: &str,
    opts: SearchOptions,
    mode: SearchMode,
) -> Result<(String, usize), String> {
    if read_only {
        return Err(READ_ONLY_NOTICE.to_owned());
    }
    replace_all_mode_bounded(text, query, replacement, opts, mode, MAX_MACRO_OUTPUT_BYTES)
}

pub(crate) unsafe fn set_status_notice(app: &mut LinuxApp, msg: &str) {
    app.status_notice = Some(msg.to_owned());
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

unsafe fn scroll_tab_views(app: &LinuxApp, idx: usize, line_1based: usize, rdr_char_off: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    let text = app.gtk.read_buffer(src_buf);
    let mut src_char_off: usize = 0;
    for (i, line) in text.split('\n').enumerate() {
        if i + 1 >= line_1based {
            break;
        }
        src_char_off += line.chars().count() + 1;
    }
    let mut src_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut src_it, src_char_off as c_int);
    (app.gtk.gtk_text_view_scroll_to_iter)(tab.src_view, &mut src_it, 0.0, 1, 0.0, 0.05);

    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
    let mut rdr_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(rdr_buf, &mut rdr_it, rdr_char_off as c_int);
    (app.gtk.gtk_text_view_scroll_to_iter)(tab.rdr_view, &mut rdr_it, 0.0, 1, 0.0, 0.05);
}

unsafe extern "C" fn on_deferred_scroll(data: GPointer) -> c_int {
    let app = &mut *(data as *mut LinuxApp);
    if let Some((idx, line_1based, rdr_char_off)) = app.pending_scroll.take() {
        scroll_tab_views(app, idx, line_1based, rdr_char_off);
    }
    0
}

unsafe fn scroll_tab_to_heading(app: &mut LinuxApp, idx: usize, heading: &str) -> bool {
    let target = app.tabs.get(idx).and_then(|tab| {
        tab.reader_headings
            .iter()
            .find(|h| h.title.eq_ignore_ascii_case(heading))
            .or_else(|| {
                tab.reader_headings
                    .iter()
                    .find(|h| heading_matches_anchor(&h.title, heading))
            })
            .map(|h| (h.source_line.max(1), h.rdr_char_offset))
    });
    let Some((line_1based, rdr_char_off)) = target else {
        return false;
    };
    scroll_tab_views(app, idx, line_1based, rdr_char_off);
    app.pending_scroll = Some((idx, line_1based, rdr_char_off));
    let app_ptr: GPointer = (app as *mut LinuxApp).cast();
    (app.gtk.g_timeout_add)(30, on_deferred_scroll, app_ptr);
    true
}

unsafe fn handle_link_click(app: &mut LinuxApp, idx: usize, url: &str, safe: bool) {
    if let Some(anchor) = url.strip_prefix('#') {
        if !scroll_tab_to_heading(app, idx, anchor) {
            set_status_notice(app, &format!("Heading not found: #{anchor}"));
        }
        return;
    }
    if let Some(target) = url.strip_prefix(WIKILINK_SCHEME) {
        let (note_target, heading_opt) = match target.split_once('#') {
            Some((n, h)) => (n.trim(), Some(h.trim())),
            None => (target.trim(), None),
        };
        if note_target.is_empty() {
            if let Some(heading) = heading_opt.filter(|h| !h.is_empty()) {
                if !scroll_tab_to_heading(app, idx, heading) {
                    set_status_notice(app, &format!("Heading not found: [[#{heading}]]"));
                }
            }
            return;
        }
        let active_path_owned = app.tabs.get(idx).and_then(|t| t.path.clone());
        let active_path = active_path_owned.as_deref().map(Path::new);
        let ws_root = active_path.and_then(Path::parent);
        if let Some(resolved) = resolve_wikilink(note_target, active_path, ws_root) {
            if let Some(path_str) = resolved.to_str() {
                app.open_path(path_str);
                if let Some(heading) = heading_opt.filter(|h| !h.is_empty()) {
                    if let Some(new_idx) = app.active_index() {
                        if !scroll_tab_to_heading(app, new_idx, heading) {
                            set_status_notice(app, &format!("Heading not found: #{heading}"));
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
            if reject_if_read_only(app, idx) {
                return 1;
            }
            let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
            let text = app.gtk.read_buffer(src_buf);
            if let Some(updated) = toggle_task_line(&text, line_1based) {
                app.status_notice = None;
                app.suppress_change = true;
                app.gtk.write_buffer(src_buf, &updated);
                app.suppress_change = false;
                record_undo_snapshot(&mut app.tabs[idx], &updated);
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
            let msg = if revealed {
                "Secret revealed & copied to clipboard."
            } else {
                "Secret masked."
            };
            app.status_notice = Some(msg.to_owned());
            app.refresh_reader_and_status(idx);
            1
        }
        LinuxHitKind::Link { url, safe } => {
            app.status_notice = None;
            handle_link_click(app, idx, &url, safe);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::gtk_ffi::sanitize_for_gtk_utf8;
    use crate::linux::reader_tags::build_styled_segments_with_hits;
    use notezero::core::reader::parse_document;

    #[test]
    fn linux_reader_hits_capture_wikilink_checkbox_and_secret_pill() {
        let synthetic_tok = format!("{}{}", "ghp_", "1234567890abcdef1234567890abcdef1234");
        let md = format!(
            "# Notes\n\n- [ ] Ship [[Roadmap#Phase 1]]\n\nAPI_KEY={synthetic_tok}\n\n## Deep Section\nSee ref[^1].\n\n[^1]: Footnote target.\n"
        );
        let doc = parse_document(&md, Some("notes.md"));
        let styled = build_styled_segments_with_hits(&doc.blocks, &[]);
        let (segs, hits, headings) = (styled.segments, styled.hits, styled.headings);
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

        let rev_segs = build_styled_segments_with_hits(&doc.blocks, &[0]).segments;
        let rev_rendered: String = rev_segs.iter().map(|(t, _)| t.as_str()).collect();
        assert!(
            rev_rendered.contains(&synthetic_tok),
            "secret must be shown when revealed"
        );

        let has_anchor = |q: &str| headings.iter().any(|h| heading_matches_anchor(&h.title, q));
        assert!(has_anchor("deep-section") && has_anchor("Deep Section"));
        assert!(headings
            .iter()
            .any(|h| h.title == "fn-1" && h.rdr_char_offset > 0));
    }

    #[test]
    fn gtk_utf8_sanitizer_replaces_embedded_nul_bytes_safely() {
        let (clean, count) = sanitize_for_gtk_utf8("# Title\nHello \0 World\0!\n");
        assert_eq!(count, 2);
        assert!(!clean.as_bytes().contains(&0));
        assert!(clean.contains("Hello \u{FFFD} World\u{FFFD}!"));

        let (unchanged, zero) = sanitize_for_gtk_utf8("Plain UTF-8 Café");
        assert_eq!(zero, 0);
        assert_eq!(unchanged.as_ref(), "Plain UTF-8 Café");
    }

    #[test]
    fn find_open_tab_index_deduplicates_exact_and_canonical_paths() {
        let tabs = [Some("/tmp/daily.md"), None, Some("/tmp/project-alpha.md")];
        assert_eq!(find_open_tab_index(&tabs, "/tmp/project-alpha.md"), Some(2));
        assert_eq!(find_open_tab_index(&tabs, "/tmp/other.md"), None);
    }

    #[test]
    fn guarded_replace_blocks_read_only_buffers_and_allows_writable() {
        let opts = SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap_around: true,
        };
        let src = "# Read Only Note\n\n- [ ] Cannot toggle this\n";
        assert_eq!(
            guarded_replace_first(true, src, "Cannot", "MUTATED", 0, opts, SearchMode::Normal),
            Err(READ_ONLY_NOTICE)
        );
        assert_eq!(
            guarded_replace_all(true, src, "Cannot", "MUTATED", opts, SearchMode::Normal),
            Err(READ_ONLY_NOTICE.to_owned())
        );

        let Ok(Some((first_out, _))) =
            guarded_replace_first(false, src, "Cannot", "Allowed", 0, opts, SearchMode::Normal)
        else {
            panic!("expected writable single replace to succeed");
        };
        assert!(first_out.contains("Allowed toggle this"));

        let Ok((all_out, count)) =
            guarded_replace_all(false, src, "Cannot", "Allowed", opts, SearchMode::Normal)
        else {
            panic!("expected writable replace all to succeed");
        };
        assert_eq!(count, 1);
        assert!(all_out.contains("Allowed toggle this"));
    }
}
