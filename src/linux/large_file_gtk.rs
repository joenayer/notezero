//! Linux GTK 3 large-file fast path (#150) and tab-close memory release (#151).

use std::ffi::{c_int, CStr};

use notezero::core::encoding::{
    compute_stats, decode_bytes, decode_bytes_with, Encoding, LineEnding, TextStats,
};
use notezero::core::reader::{DocBlock, Document};
use notezero::core::reader_cache::IncrementalReaderCache;
use notezero::core::settings::ReaderMode;
use notezero::core::undo::{UndoStack, MAX_SINGLE_UNDO_BYTES};

use crate::linux::gtk_ffi::{
    GtkLib, GtkTextBuffer, GtkTextIter, SuppressChangeGuard, GTK_WRAP_NONE, GTK_WRAP_WORD,
};
use crate::linux::LinuxApp;

#[path = "large_file_undo_gtk.rs"]
mod undo_bridge;
pub(crate) use undo_bridge::{
    connect_large_undo_signals, finish_undo_redo_reload, record_large_typing_edit,
};

/// Files larger than 256 KiB trigger the large-file fast path (Source mode, no word wrap, lazy undo).
pub(crate) const LARGE_FILE_THRESHOLD: usize = 256 * 1024;

/// Maximum UTF-8 prefix parsed synchronously when a large file is viewed in Split/Reader or Outline.
pub(crate) const READER_PREVIEW_MAX_BYTES: usize = 256 * 1024;

/// Returns `true` when `byte_len` exceeds `LARGE_FILE_THRESHOLD` (256 KiB).
pub(crate) fn is_large_file(byte_len: usize) -> bool {
    byte_len > LARGE_FILE_THRESHOLD
}

/// Returns an owned copy of `text` for small tabs or empty string for large tabs (> 256 KiB).
pub(crate) fn tab_cached_text(text: &str) -> String {
    if is_large_file(text.len()) {
        String::new()
    } else {
        text.to_owned()
    }
}

/// Forces `ReaderMode::Source` on open when `byte_len` exceeds `LARGE_FILE_THRESHOLD`.
pub(crate) fn initial_view_mode(current: ReaderMode, byte_len: usize) -> ReaderMode {
    if is_large_file(byte_len) {
        ReaderMode::Source
    } else {
        current
    }
}

/// Disables GTK word wrap (`GTK_WRAP_NONE`) on open for files exceeding `LARGE_FILE_THRESHOLD`.
pub(crate) fn initial_wrap_mode(word_wrap: bool, byte_len: usize) -> c_int {
    if word_wrap && !is_large_file(byte_len) {
        GTK_WRAP_WORD
    } else {
        GTK_WRAP_NONE
    }
}

/// Creates a tab's initial `UndoStack` without duplicating multi-MB files on open.
pub(crate) fn new_tab_undo_stack(text: &str) -> UndoStack {
    if is_large_file(text.len()) {
        UndoStack::new_empty()
    } else {
        UndoStack::new(text.to_owned())
    }
}

/// Records an edit snapshot into `undo`, avoiding multi-MB clones above `MAX_SINGLE_UNDO_BYTES`.
pub(crate) fn record_tab_undo_snapshot(undo: &mut UndoStack, text: &str) {
    if text.len() > MAX_SINGLE_UNDO_BYTES {
        undo.mark_budget_exceeded();
        return;
    }
    if undo.is_empty() {
        undo.clear_saved();
    }
    let _ = undo.push(text.to_owned());
}

/// Records a `before -> after` transition into `undo`, avoiding multi-MB clones above 16 MiB.
pub(crate) fn record_tab_undo_transition(undo: &mut UndoStack, before: &str, after: &str) {
    if before.len() > MAX_SINGLE_UNDO_BYTES || after.len() > MAX_SINGLE_UNDO_BYTES {
        undo.mark_budget_exceeded();
        return;
    }
    let _ = undo.record_transition(before, after.to_owned());
}

/// Decodes raw file bytes into LF-normalized text, `Encoding`, `LineEnding`, and `TextStats`.
/// Uses an in-place single-pass fast path for ASCII UTF-8/UTF-8-BOM files (zero redundant copy).
pub(crate) fn fast_decode_owned(
    mut bytes: Vec<u8>,
    force_enc: Option<Encoding>,
) -> (String, Encoding, LineEnding, TextStats) {
    let can_ascii_fast = match force_enc {
        None => !bytes.starts_with(&[0xFF, 0xFE]) && !bytes.starts_with(&[0xFE, 0xFF]),
        Some(Encoding::Utf8 | Encoding::Utf8Bom) => true,
        Some(_) => false,
    };

    if can_ascii_fast {
        let (has_bom, start) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            (true, 3usize)
        } else {
            (false, 0usize)
        };
        if bytes[start..].is_ascii() {
            let encoding = match force_enc {
                Some(enc) => enc,
                None if has_bom => Encoding::Utf8Bom,
                None => Encoding::Utf8,
            };
            let (line_ending, stats) = compact_ascii_to_lf_and_stats(&mut bytes, start);
            let text = String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            return (text, encoding, line_ending, stats);
        }
    }

    let decoded = match force_enc {
        Some(enc) => decode_bytes_with(&bytes, enc),
        None => decode_bytes(&bytes),
    };
    drop(bytes);
    let stats = compute_stats(&decoded.text);
    (decoded.text, decoded.encoding, decoded.line_ending, stats)
}

fn compact_ascii_to_lf_and_stats(bytes: &mut Vec<u8>, start: usize) -> (LineEnding, TextStats) {
    let len = bytes.len();
    if start >= len {
        bytes.clear();
        let stats = TextStats {
            chars: 0,
            words: 0,
            lines: 1,
            bytes: 0,
            reading_minutes: 0,
        };
        return (LineEnding::Crlf, stats);
    }

    let mut read = start;
    let mut write = 0usize;
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;
    let mut words = 0usize;
    let mut newlines = 0usize;
    let mut in_word = false;

    while read < len {
        let b = bytes[read];
        let out_b = if b == b'\r' {
            if read + 1 < len && bytes[read + 1] == b'\n' {
                crlf += 1;
                read += 2;
            } else {
                cr += 1;
                read += 1;
            }
            newlines += 1;
            in_word = false;
            b'\n'
        } else if b == b'\n' {
            lf += 1;
            read += 1;
            newlines += 1;
            in_word = false;
            b'\n'
        } else {
            read += 1;
            if b.is_ascii_whitespace() {
                in_word = false;
            } else if !in_word {
                in_word = true;
                words += 1;
            }
            b
        };
        bytes[write] = out_b;
        write += 1;
    }
    bytes.truncate(write);

    let line_ending = if crlf >= lf && crlf >= cr {
        LineEnding::Crlf
    } else if lf >= cr {
        LineEnding::Lf
    } else {
        LineEnding::Cr
    };
    let reading_minutes = if words == 0 { 0 } else { words.div_ceil(200) };
    let stats = TextStats {
        chars: write,
        words,
        lines: newlines + 1,
        bytes: write,
        reading_minutes,
    };
    (line_ending, stats)
}

/// Slices a UTF-8 char-boundary-safe prefix up to `max_bytes`, preferring a newline boundary.
pub(crate) fn slice_reader_prefix(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let slice = &text[..end];
    if let Some(nl) = slice.rfind('\n') {
        if nl >= max_bytes / 2 {
            return &slice[..=nl];
        }
    }
    slice
}

/// Formats a byte count cleanly for the large-file Reader preview banner (e.g., `"20.0 MB"`).
pub(crate) fn format_file_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        let mib = 1024u64 * 1024u64;
        let tenths = (bytes as u64).saturating_mul(10).saturating_add(mib / 2) / mib;
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// Parses a `Document` for Reader/Outline, capping multi-MB files to `READER_PREVIEW_MAX_BYTES`
/// and prepending a truncation notice badge when `total_bytes > READER_PREVIEW_MAX_BYTES`.
pub(crate) fn parse_reader_document_capped(
    cache: &mut IncrementalReaderCache,
    text: &str,
    total_bytes: usize,
    path: Option<&str>,
    mask_secrets: bool,
) -> Document {
    let effective_total = total_bytes.max(text.len());
    if effective_total <= READER_PREVIEW_MAX_BYTES {
        return cache.parse_document_with_options(text, path, mask_secrets);
    }
    let prefix = slice_reader_prefix(text, READER_PREVIEW_MAX_BYTES);
    let mut doc = cache.parse_document_with_options(prefix, path, mask_secrets);
    let size_label = format_file_size(effective_total);
    doc.blocks.insert(
        0,
        DocBlock::Badge {
            label: format!("Large file ({size_label})"),
            ok: false,
            detail: "showing first 256 KB in Reader View; switch to Source for full file"
                .to_owned(),
        },
    );
    doc
}

/// Reads at most `max_chars` characters from a `GtkTextBuffer` in O(prefix) time.
pub(crate) unsafe fn read_buffer_prefix(
    gtk: &GtkLib,
    buf: GtkTextBuffer,
    max_chars: c_int,
) -> String {
    let total = (gtk.gtk_text_buffer_get_char_count)(buf);
    if total <= max_chars {
        return gtk.read_buffer(buf);
    }
    let mut start = GtkTextIter::zeroed();
    let mut end = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_start_iter)(buf, &mut start);
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut end, max_chars);
    let raw = (gtk.gtk_text_buffer_get_text)(buf, &start, &end, 1);
    if raw.is_null() {
        return String::new();
    }
    let s = CStr::from_ptr(raw).to_string_lossy().into_owned();
    (gtk.g_free)(raw.cast());
    s
}

/// Advises glibc `ptmalloc2` to release freed heap arenas back to the Linux kernel immediately.
pub(crate) fn release_heap_to_os() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> c_int;
        }
        unsafe {
            let _ = malloc_trim(0);
        }
    }
}

/// Clears hidden Reader View buffer and AST cache for `idx` in Source mode.
pub(crate) unsafe fn clear_tab_reader_state(app: &mut LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get_mut(idx) else {
        return;
    };
    if !tab.reader_rendered && tab.reader_hits.is_empty() && tab.reader_headings.is_empty() {
        return;
    }
    let was_large = is_large_file(tab.stats.bytes);
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
    {
        let _suppress = SuppressChangeGuard::enter();
        app.gtk.write_buffer(rdr_buf, "");
    }
    tab.reader_hits.clear();
    tab.reader_hits.shrink_to_fit();
    tab.reader_headings.clear();
    tab.reader_headings.shrink_to_fit();
    tab.ast_cache = IncrementalReaderCache::new();
    tab.reader_rendered = false;
    if was_large {
        release_heap_to_os();
    }
}

/// Configures the source editor margins and wrap mode for a newly created tab.
pub(crate) unsafe fn configure_source_view(
    gtk: &GtkLib,
    src_view: crate::linux::gtk_ffi::GtkWidget,
    word_wrap: bool,
    byte_len: usize,
) {
    (gtk.gtk_text_view_set_monospace)(src_view, 1);
    (gtk.gtk_text_view_set_wrap_mode)(src_view, initial_wrap_mode(word_wrap, byte_len));
    (gtk.gtk_text_view_set_left_margin)(src_view, 16);
    (gtk.gtk_text_view_set_right_margin)(src_view, 16);
    (gtk.gtk_text_view_set_top_margin)(src_view, 12);
    (gtk.gtk_text_view_set_bottom_margin)(src_view, 12);
}

/// Applies theme CSS, button label, and live syntax highlighting (skipping buffers > 64 KiB).
pub(crate) unsafe fn apply_theme_all_tabs(app: &mut LinuxApp) {
    let css = crate::linux::font_accent_gtk::build_css_for_app(app);
    (app.gtk.gtk_css_provider_load_from_data)(
        app.css_provider,
        css.as_ptr().cast(),
        css.len() as isize,
        std::ptr::null_mut(),
    );
    let lbl = match app.theme {
        notezero::core::settings::ThemeMode::Dark => crate::linux::gtk_ffi::cstr("Light"),
        notezero::core::settings::ThemeMode::Light
        | notezero::core::settings::ThemeMode::System => crate::linux::gtk_ffi::cstr("Paper"),
        notezero::core::settings::ThemeMode::Paper => crate::linux::gtk_ffi::cstr("Dark"),
    };
    (app.gtk.gtk_button_set_label)(app.theme_btn, lbl.as_ptr());
    for tab in &app.tabs {
        let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
        if (app.gtk.gtk_text_buffer_get_char_count)(src_buf).max(0) as usize
            <= crate::linux::source_highlight::MAX_LIVE_SYNTAX_BYTES
        {
            let text = app.gtk.read_buffer(src_buf);
            crate::linux::source_highlight::apply_live_syntax(
                &app.gtk,
                src_buf,
                tab.path.as_deref(),
                &text,
                app.theme,
            );
            crate::linux::source_highlight::update_bracket_match(&app.gtk, src_buf, app.theme);
        }
    }
}

/// Applies `app.mode` visibility across all tabs, clearing hidden Reader buffers in Source mode,
/// lazily rendering Reader preview, and restoring active-pane focus (unless an overlay is open).
pub(crate) unsafe fn apply_mode_all_tabs(app: &mut LinuxApp) {
    let mode_lbl = match app.mode {
        ReaderMode::Reader => "View: Reader",
        ReaderMode::Split => "View: Split",
        ReaderMode::Source => "View: Source",
    };
    let ml = crate::linux::gtk_ffi::cstr(mode_lbl);
    (app.gtk.gtk_button_set_label)(app.mode_btn, ml.as_ptr());
    let (src_vis, rdr_vis) = match app.mode {
        ReaderMode::Source => (1, 0),
        ReaderMode::Reader => (0, 1),
        ReaderMode::Split => (1, 1),
    };
    for tab in &app.tabs {
        (app.gtk.gtk_widget_set_visible)(tab.src_wrap, src_vis);
        (app.gtk.gtk_widget_set_visible)(tab.rdr_scroll, rdr_vis);
        if app.mode == ReaderMode::Split {
            (app.gtk.gtk_paned_set_position)(tab.paned, 540);
        }
    }
    if app.mode == ReaderMode::Source {
        for i in 0..app.tabs.len() {
            clear_tab_reader_state(app, i);
        }
    } else if let Some(idx) = app.active_index() {
        if !app.tabs[idx].reader_rendered {
            app.refresh_reader_and_status(idx);
        }
    }
    crate::linux::focus_and_goto_gtk::restore_active_pane_focus_for_mode(app);
}

/// Refreshes or clears the Reader View pane for `idx` respecting `app.mode` and the 256 KiB cap.
pub(crate) unsafe fn sync_reader_pane(app: &mut LinuxApp, idx: usize) {
    if idx >= app.tabs.len() {
        return;
    }
    if app.mode == ReaderMode::Source {
        clear_tab_reader_state(app, idx);
        return;
    }
    let tab = &mut app.tabs[idx];
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    let text = if tab.fold.collapsed_lines().is_empty() && is_large_file(tab.stats.bytes) {
        read_buffer_prefix(&app.gtk, src_buf, READER_PREVIEW_MAX_BYTES as c_int)
    } else {
        let full = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, tab);
        tab.stats = compute_stats(&full);
        full
    };
    tab.format = notezero::core::reader::detect_format(tab.path.as_deref(), &text);
    let doc = parse_reader_document_capped(
        &mut tab.ast_cache,
        &text,
        tab.stats.bytes,
        tab.path.as_deref(),
        app.mask_secrets,
    );
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
    let (hits, headings) = crate::linux::reader_tags::render_document_rich(
        &app.gtk,
        rdr_buf,
        &doc,
        app.theme,
        &tab.revealed_secrets,
        tab.path.as_deref(),
    );
    tab.reader_hits = hits;
    tab.reader_headings = headings;
    tab.reader_rendered = true;
}

/// Fast path for `on_buffer_changed` on large unfolded buffers (> 256 KiB): records bounded
/// undo snapshots up to `MAX_SINGLE_UNDO_BYTES` (16 MiB) and skips copies above 16 MiB (#200).
pub(crate) unsafe fn try_handle_large_buffer_change(
    app: &mut LinuxApp,
    idx: usize,
    buf: GtkTextBuffer,
) -> bool {
    let char_count = (app.gtk.gtk_text_buffer_get_char_count)(buf).max(0) as usize;
    let was_large = is_large_file(app.tabs[idx].stats.bytes);
    if (!is_large_file(char_count) && !was_large)
        || !app.tabs[idx].fold.collapsed_lines().is_empty()
    {
        return false;
    }
    let prev_chars = app.tabs[idx].stats.chars;
    let prev_bytes = app.tabs[idx].stats.bytes;
    let est_bytes = if char_count >= prev_chars {
        prev_bytes.saturating_add(char_count - prev_chars)
    } else {
        prev_bytes
            .saturating_sub(prev_chars - char_count)
            .max(char_count)
    };
    let gtk = &app.gtk;
    let actual_bytes =
        record_large_typing_edit(&mut app.tabs[idx].undo, est_bytes, || gtk.read_buffer(buf));
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.tabs[idx].full_text.clear();
    app.tabs[idx].stats.chars = char_count;
    app.tabs[idx].stats.bytes = actual_bytes.unwrap_or(est_bytes);
    app.status_notice = None;
    crate::linux::session_io::mark_session_dirty(app);
    if app.active_index() == Some(idx) {
        app.refresh_reader_and_status(idx);
    }
    true
}

/// Deterministically empties `src_buf`/`rdr_buf` under `SuppressChangeGuard`, removes the GTK
/// notebook page, drops the `LinuxTab`, and trims glibc heap arenas back to the OS (#151).
pub(crate) unsafe fn release_and_remove_tab(app: &mut LinuxApp, idx: usize) {
    if idx >= app.tabs.len() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].rdr_view);
    {
        let _suppress = SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, "");
        app.gtk.write_buffer(rdr_buf, "");
        (app.gtk.gtk_notebook_remove_page)(app.notebook, idx as c_int);
    }
    let tab = app.tabs.remove(idx);
    drop(tab);
    release_heap_to_os();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_150_large_file_thresholds_force_source_mode_no_wrap_and_lazy_undo() {
        assert!(!is_large_file(LARGE_FILE_THRESHOLD) && is_large_file(LARGE_FILE_THRESHOLD + 1));
        assert_eq!(
            initial_view_mode(ReaderMode::Split, 1024),
            ReaderMode::Split
        );
        assert_eq!(
            initial_view_mode(ReaderMode::Split, LARGE_FILE_THRESHOLD + 1),
            ReaderMode::Source
        );
        assert_eq!(initial_wrap_mode(true, 1024), GTK_WRAP_WORD);
        assert_eq!(
            initial_wrap_mode(true, LARGE_FILE_THRESHOLD + 1),
            GTK_WRAP_NONE
        );
        assert_eq!(new_tab_undo_stack("hello").len(), 1);
        let big = "a".repeat(LARGE_FILE_THRESHOLD + 16);
        let large_undo = new_tab_undo_stack(&big);
        assert!(large_undo.is_empty() && large_undo.total_bytes() == 0);
        assert!(tab_cached_text(&big).is_empty() && tab_cached_text("ok") == "ok");
    }

    #[test]
    fn issue_150_fast_decode_owned_compacts_ascii_in_place_and_computes_stats() {
        let raw = b"\xEF\xBB\xBF{\"a\":1}\r\n{\"b\":2}\r{\"c\":3}".to_vec();
        let (text, enc, eol, stats) = fast_decode_owned(raw, None);
        assert_eq!(text, "{\"a\":1}\n{\"b\":2}\n{\"c\":3}");
        assert_eq!(enc, Encoding::Utf8Bom);
        assert_eq!(eol, LineEnding::Crlf);
        assert_eq!(stats.lines, 3);
        assert_eq!(stats.words, 3);
        assert_eq!(stats.bytes, text.len());
    }

    #[test]
    fn issue_150_parse_reader_document_capped_truncates_large_json_with_badge() {
        let mut cache = IncrementalReaderCache::new();
        let line = "{\"hospital\":\"NYP\",\"code\":\"99213\",\"rate\":123.45}\n";
        let big = line.repeat(8000);
        let doc = parse_reader_document_capped(&mut cache, &big, 20 << 20, Some("mrf.json"), true);
        match doc.blocks.first() {
            Some(DocBlock::Badge { label, ok, detail }) => {
                assert!(label.contains("20.0 MB") && !ok && detail.contains("256 KB"));
            }
            other => panic!("expected large-file truncation badge, got {other:?}"),
        }
    }

    #[test]
    fn issue_151_release_heap_to_os_is_safe_to_call_repeatedly() {
        let buf = vec![0x5Au8; 2 * 1024 * 1024];
        drop(buf);
        release_heap_to_os();
        release_heap_to_os();
    }

    #[test]
    fn issue_150_edge_cases_utf8_empty_eol_undo_budget_and_formatting() {
        let (empty, enc, eol, stats) = fast_decode_owned(Vec::new(), None);
        assert!(
            empty.is_empty()
                && enc == Encoding::Utf8
                && eol == LineEnding::Crlf
                && stats.lines == 1
        );
        let (_, _, no_eol, _) = fast_decode_owned(b"hello world".to_vec(), None);
        assert_eq!(no_eol, LineEnding::Crlf);
        let (utf8, _, _, ustats) = fast_decode_owned("café\r\n日本語".as_bytes().to_vec(), None);
        assert_eq!(utf8, "café\n日本語");
        assert_eq!(ustats.lines, 2);
        assert_eq!(slice_reader_prefix("ab\n€€€€", 5), "ab\n");
        let mut cache = IncrementalReaderCache::new();
        let small = parse_reader_document_capped(&mut cache, "# Hi\n", 5, Some("a.md"), true);
        assert!(!matches!(
            small.blocks.first(),
            Some(DocBlock::Badge { .. })
        ));
        assert_eq!(format_file_size(1536), "2 KB");
        assert_eq!(format_file_size(20 * 1024 * 1024), "20.0 MB");
        let mut undo = UndoStack::new("init".to_owned());
        let huge = "x".repeat(MAX_SINGLE_UNDO_BYTES + 1);
        record_tab_undo_snapshot(&mut undo, &huge);
        assert!(!undo.is_at_saved() && undo.is_budget_exceeded());
        let mut undo2 = UndoStack::new("init".to_owned());
        record_tab_undo_transition(&mut undo2, "init", &huge);
        assert!(!undo2.is_at_saved() && undo2.is_budget_exceeded());
    }
}
