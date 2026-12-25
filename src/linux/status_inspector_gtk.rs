//! Linux GTK 3 live cursor position (`Ln X, Col Y`), selection metrics (`Sel: N chars`),
//! and deterministic status-bar selection inspector (`core::status_inspector`).

use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::linux::gtk_ffi::{cstr, GPointer, GtkLib, GtkTextBuffer, GtkTextIter};
use crate::linux::LinuxApp;

/// Maximum cursor character offset scanned from buffer start on `mark-set` so
/// navigating multi-megabyte documents stays instant and never copies megabytes.
pub(crate) const MAX_CURSOR_SCAN_CHARS: usize = 262_144;

/// Maximum selection length (in characters) copied from GTK for line counting
/// and `core::status_inspector::inspect_selection()` (matches Win32 256-unit cap).
pub(crate) const MAX_INSPECT_SELECTION_CHARS: usize = 256;

/// Tracks whether the active buffer previously had a non-empty selection so collapsing
/// `selection_bound` onto `insert` without moving `insert` still clears stale `Sel:` text.
static LAST_HAD_SELECTION: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct StatusMetrics {
    pub(crate) cursor_line_col: Option<(usize, usize)>,
    pub(crate) selection_chars: usize,
    pub(crate) selection_lines: Option<usize>,
    pub(crate) inspector_hint: Option<String>,
}

/// Computes 1-based `(line, col)` from the exact buffer prefix `[0, cursor_char_offset)`.
pub(crate) fn line_col_at_char_offset(prefix_before_cursor: &str) -> (usize, usize) {
    let line = 1 + prefix_before_cursor.bytes().filter(|&b| b == b'\n').count();
    let tail = prefix_before_cursor.rsplit('\n').next().unwrap_or("");
    let col = 1 + tail.chars().count();
    (line, col)
}

/// Computes selection line count and deterministic `core::status_inspector` hint
/// from a bounded selection slice (zero allocation for huge selections where `selection_text` is `None`).
pub(crate) fn compute_selection_metrics(
    selection_chars: usize,
    selection_text: Option<&str>,
) -> (usize, Option<usize>, Option<String>) {
    if selection_chars == 0 {
        return (0, None, None);
    }
    let Some(sel) = selection_text else {
        return (selection_chars, None, None);
    };
    let without_trailing_nl = sel.strip_suffix('\n').unwrap_or(sel);
    let lines = 1 + without_trailing_nl.bytes().filter(|&b| b == b'\n').count();
    let hint = notezero::core::status_inspector::inspect_selection(sel);
    (selection_chars, Some(lines), hint)
}

/// Formats the complete Linux GTK 3 status-bar string by prepending live cursor position,
/// selection metrics, and any decoded selection inspector hint ahead of `base`.
pub(crate) fn format_status_bar_text(base: &str, metrics: &StatusMetrics) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    if let Some((ln, col)) = metrics.cursor_line_col {
        parts.push(format!("Ln {ln}, Col {col}"));
    }
    if metrics.selection_chars > 0 {
        let unit = if metrics.selection_chars == 1 {
            "char"
        } else {
            "chars"
        };
        match metrics.selection_lines {
            Some(lines) if lines > 1 => {
                parts.push(format!(
                    "Sel: {} {unit} ({lines} lines)",
                    metrics.selection_chars
                ));
            }
            _ => {
                parts.push(format!("Sel: {} {unit}", metrics.selection_chars));
            }
        }
    }
    if let Some(hint) = metrics.inspector_hint.as_deref() {
        parts.push(hint.to_owned());
    }
    if !base.is_empty() {
        parts.push(base.to_owned());
    }
    parts.join("  |  ")
}

/// Reads bounded cursor position, selection bounds, and selection inspector hint from a GTK 3 buffer.
pub(crate) unsafe fn read_status_metrics(gtk: &GtkLib, buf: GtkTextBuffer) -> StatusMetrics {
    if buf.is_null() {
        LAST_HAD_SELECTION.store(false, Ordering::Relaxed);
        return StatusMetrics::default();
    }
    let mark = (gtk.gtk_text_buffer_get_insert)(buf);
    if mark.is_null() {
        LAST_HAD_SELECTION.store(false, Ordering::Relaxed);
        return StatusMetrics::default();
    }
    let mut cur_it = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut cur_it, mark);
    let cur_off = (gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;
    let cursor_line_col = if cur_off == 0 {
        Some((1, 1))
    } else if cur_off <= MAX_CURSOR_SCAN_CHARS {
        let mut start_it = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_start_iter)(buf, &mut start_it);
        let ptr = (gtk.gtk_text_buffer_get_text)(buf, &start_it, &cur_it, 1);
        if ptr.is_null() {
            None
        } else {
            let prefix = CStr::from_ptr(ptr).to_string_lossy();
            let pos = line_col_at_char_offset(&prefix);
            (gtk.g_free)(ptr.cast());
            Some(pos)
        }
    } else {
        None
    };

    let mut sel_s = GtkTextIter::zeroed();
    let mut sel_e = GtkTextIter::zeroed();
    let (selection_chars, selection_lines, inspector_hint) =
        if (gtk.gtk_text_buffer_get_selection_bounds)(buf, &mut sel_s, &mut sel_e) != 0 {
            let s_off = (gtk.gtk_text_iter_get_offset)(&sel_s).max(0) as usize;
            let e_off = (gtk.gtk_text_iter_get_offset)(&sel_e).max(0) as usize;
            let chars = e_off.saturating_sub(s_off);
            if chars > 0 && chars <= MAX_INSPECT_SELECTION_CHARS {
                let ptr = (gtk.gtk_text_buffer_get_text)(buf, &sel_s, &sel_e, 1);
                if ptr.is_null() {
                    compute_selection_metrics(chars, None)
                } else {
                    let sel = CStr::from_ptr(ptr).to_string_lossy();
                    let computed = compute_selection_metrics(chars, Some(&sel));
                    (gtk.g_free)(ptr.cast());
                    computed
                }
            } else {
                compute_selection_metrics(chars, None)
            }
        } else {
            (0, None, None)
        };

    LAST_HAD_SELECTION.store(selection_chars > 0, Ordering::Relaxed);
    StatusMetrics {
        cursor_line_col,
        selection_chars,
        selection_lines,
        inspector_hint,
    }
}

/// Formats and applies the status bar text for tab `idx`, preserving `app.status_notice` precedence.
pub(crate) unsafe fn refresh_active_status_bar(app: &LinuxApp, idx: usize) {
    if idx >= app.tabs.len() {
        return;
    }
    let status_text = if let Some(notice) = app.status_notice.as_deref() {
        notice.to_owned()
    } else {
        let tab = &app.tabs[idx];
        let stats = tab.stats;
        let ro = if tab.read_only { " [Read-Only]" } else { "" };
        let base = format!(
            "{} lines  |  {} words  |  {} chars  |  {} min read  |  {}  |  {}  |  {}{ro}",
            stats.lines,
            stats.words,
            stats.chars,
            stats.reading_minutes,
            tab.format.badge(),
            tab.line_ending.short_name(),
            tab.encoding.display_name(),
        );
        let buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
        let metrics = read_status_metrics(&app.gtk, buf);
        format_status_bar_text(&base, &metrics)
    };
    let status = cstr(&status_text);
    (app.gtk.gtk_label_set_text)(app.status_label, status.as_ptr());
}

/// Cursor and selection movement hook called from `source_highlight::on_src_mark_set`.
/// Handles `"insert"` movement, active selections, and deselection when `selection_bound`
/// collapses onto `insert` without clobbering active status notices.
pub(crate) unsafe fn on_mark_set(app: &LinuxApp, buf: GtkTextBuffer, mark: GPointer) {
    if app.status_notice.is_some() || buf.is_null() {
        return;
    }
    let Some(active_idx) = app.active_index() else {
        return;
    };
    if (app.gtk.gtk_text_view_get_buffer)(app.tabs[active_idx].src_view) != buf {
        return;
    }
    let is_insert = mark == (app.gtk.gtk_text_buffer_get_insert)(buf);
    if !is_insert {
        let mut s = GtkTextIter::zeroed();
        let mut e = GtkTextIter::zeroed();
        let has_sel = (app.gtk.gtk_text_buffer_get_selection_bounds)(buf, &mut s, &mut e) != 0;
        if !has_sel && !LAST_HAD_SELECTION.load(Ordering::Relaxed) {
            return;
        }
    }
    refresh_active_status_bar(app, active_idx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_status_inspector_formats_cursor_selection_and_hints() {
        assert_eq!(line_col_at_char_offset(""), (1, 1));
        assert_eq!(line_col_at_char_offset("hello"), (1, 6));
        assert_eq!(line_col_at_char_offset("line1\nαβγ"), (2, 4));
        assert_eq!(line_col_at_char_offset("hi\n🚀x"), (2, 3));
        assert_eq!(line_col_at_char_offset("a\r\nb"), (2, 2));
        assert_eq!(line_col_at_char_offset("a\nb\n"), (3, 1));

        assert_eq!(compute_selection_metrics(0, Some("abc")), (0, None, None));
        assert_eq!(
            compute_selection_metrics(10, Some("plain text")),
            (10, Some(1), None)
        );
        assert_eq!(
            compute_selection_metrics(6, Some("hello\n")),
            (6, Some(1), None)
        );
        assert_eq!(
            compute_selection_metrics(4, Some("a\nb\n")),
            (4, Some(2), None)
        );
        assert_eq!(
            compute_selection_metrics(6, Some("a\r\nb\r\n")),
            (6, Some(2), None)
        );

        let (m_chars, m_lines, m_hint) = compute_selection_metrics(17, Some("line1\nline2\nline3"));
        assert_eq!((m_chars, m_lines, m_hint), (17, Some(3), None));

        let (chars, lines, hint) = compute_selection_metrics(7, Some("#2563EB"));
        assert_eq!(chars, 7);
        assert_eq!(lines, Some(1));
        assert_eq!(hint.as_deref(), Some("Color rgb(37, 99, 235)"));

        let (_, _, ts_hint) = compute_selection_metrics(10, Some("1700000000"));
        assert_eq!(ts_hint.as_deref(), Some("UTC 2023-11-14 22:13:20 (s)"));

        let (_, _, b64_hint) = compute_selection_metrics(16, Some("SGVsbG8gV29ybGQ="));
        assert_eq!(b64_hint.as_deref(), Some("Base64 → \"Hello World\""));

        let formatted = format_status_bar_text(
            "10 lines  |  UTF-8",
            &StatusMetrics {
                cursor_line_col: Some((2, 4)),
                selection_chars: 7,
                selection_lines: Some(1),
                inspector_hint: hint,
            },
        );
        assert_eq!(
            formatted,
            "Ln 2, Col 4  |  Sel: 7 chars  |  Color rgb(37, 99, 235)  |  10 lines  |  UTF-8"
        );

        let single_char = format_status_bar_text(
            "10 lines",
            &StatusMetrics {
                cursor_line_col: Some((1, 2)),
                selection_chars: 1,
                selection_lines: Some(1),
                inspector_hint: None,
            },
        );
        assert_eq!(single_char, "Ln 1, Col 2  |  Sel: 1 char  |  10 lines");

        let cursor_only = format_status_bar_text(
            "10 lines",
            &StatusMetrics {
                cursor_line_col: Some((3, 5)),
                selection_chars: 0,
                selection_lines: None,
                inspector_hint: None,
            },
        );
        assert_eq!(cursor_only, "Ln 3, Col 5  |  10 lines");

        let empty_metrics = format_status_bar_text("10 lines", &StatusMetrics::default());
        assert_eq!(empty_metrics, "10 lines");

        let multi = format_status_bar_text(
            "10 lines",
            &StatusMetrics {
                cursor_line_col: Some((4, 1)),
                selection_chars: m_chars,
                selection_lines: m_lines,
                inspector_hint: None,
            },
        );
        assert_eq!(
            multi,
            "Ln 4, Col 1  |  Sel: 17 chars (3 lines)  |  10 lines"
        );

        let huge_sel = compute_selection_metrics(10_000, None);
        assert_eq!(huge_sel, (10_000, None, None));
        let huge_fmt = format_status_bar_text(
            "50000 lines",
            &StatusMetrics {
                cursor_line_col: None,
                selection_chars: 10_000,
                selection_lines: None,
                inspector_hint: None,
            },
        );
        assert_eq!(huge_fmt, "Sel: 10000 chars  |  50000 lines");
    }
}
