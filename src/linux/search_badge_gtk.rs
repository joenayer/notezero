//! Live Find-bar match counter badge (`3 / 17`, `No matches`, `5000+`, `Invalid regex`)
//! for Linux GTK 3 backed by `notezero::core::search_badge`.
//!
//! Streams over the active Source or Reader buffer with `MAX_LIVE_MATCH_BADGE` (5,000)
//! and `LIVE_REGEX_MAX_BYTES` (1 MiB) caps so live typing on 5–20 MB files stays instant.

use notezero::core::regex::CompiledRegex;
use notezero::core::search::{SearchMode, SearchOptions};
use notezero::core::search_badge::{
    format_match_badge, match_summary_capped, LIVE_REGEX_MAX_BYTES, MAX_LIVE_MATCH_BADGE,
};
use notezero::core::settings::ReaderMode;

use crate::linux::actions::char_to_byte;
use crate::linux::find_bar::read_entry_text;
use crate::linux::gtk_ffi::cstr;
use crate::linux::LinuxApp;

/// Computes the formatted live Find-bar match badge string for `query` in `text`
/// relative to `cursor_byte`.
pub(crate) fn compute_live_find_badge(
    text: &str,
    query: &str,
    cursor_byte: usize,
    opts: SearchOptions,
    mode: SearchMode,
) -> String {
    if query.is_empty() {
        return String::new();
    }
    if mode == SearchMode::Regex {
        if CompiledRegex::compile(query, opts.case_sensitive).is_none() {
            return "Invalid regex".to_owned();
        }
        if text.len() > LIVE_REGEX_MAX_BYTES {
            return String::new();
        }
    }
    let mut clamped_cursor = cursor_byte.min(text.len());
    while clamped_cursor > 0 && !text.is_char_boundary(clamped_cursor) {
        clamped_cursor -= 1;
    }
    let (current, total, capped) = match_summary_capped(
        text,
        query,
        clamped_cursor,
        opts,
        mode,
        MAX_LIVE_MATCH_BADGE,
    );
    format_match_badge(current, total, capped, true)
}

/// Clears the Find-bar match counter badge label.
pub(crate) unsafe fn clear_find_badge(app: &LinuxApp) {
    let badge = app.find_bar.match_badge;
    if badge.is_null() {
        return;
    }
    (app.gtk.gtk_label_set_text)(badge, cstr("").as_ptr());
}

/// Recomputes and updates the live Find-bar match counter badge for explicit tab `idx`
/// (safe to call from GTK `switch-page` before `gtk_notebook_get_current_page` updates).
pub(crate) unsafe fn refresh_find_badge_for_tab(app: &LinuxApp, idx: usize) {
    let badge = app.find_bar.match_badge;
    if badge.is_null() {
        return;
    }
    if !app.find_visible || app.find_bar.find_entry.is_null() {
        clear_find_badge(app);
        return;
    }
    let query = read_entry_text(app, app.find_bar.find_entry);
    if query.is_empty() {
        clear_find_badge(app);
        return;
    }
    let Some(tab) = app.tabs.get(idx) else {
        clear_find_badge(app);
        return;
    };
    let view = if app.mode == ReaderMode::Reader {
        tab.rdr_view
    } else {
        tab.src_view
    };
    if view.is_null() {
        clear_find_badge(app);
        return;
    }
    let buf = (app.gtk.gtk_text_view_get_buffer)(view);
    if buf.is_null() {
        clear_find_badge(app);
        return;
    }
    let text = app.gtk.read_buffer(buf);
    let cursor_byte = app
        .last_find_char_offset
        .map_or(0, |ch| char_to_byte(&text, ch));
    let opts = app.find_bar.options(&app.gtk);
    let mode = app.find_bar.mode(&app.gtk);
    let label = compute_live_find_badge(&text, &query, cursor_byte, opts, mode);
    (app.gtk.gtk_label_set_text)(badge, cstr(&label).as_ptr());
}

/// Recomputes and updates the live Find-bar match counter badge for the active tab.
pub(crate) unsafe fn refresh_find_badge(app: &LinuxApp) {
    let Some(idx) = app.active_index() else {
        clear_find_badge(app);
        return;
    };
    refresh_find_badge_for_tab(app, idx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_search_badge_live_counts_caps_and_regex() {
        let ci = SearchOptions {
            case_sensitive: false,
            whole_word: false,
            wrap_around: true,
        };
        let cs = SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap_around: true,
        };
        let ww = SearchOptions {
            case_sensitive: false,
            whole_word: true,
            wrap_around: true,
        };

        // 1. Empty query clears badge; empty text with valid query shows "No matches";
        //    empty text with invalid regex shows "Invalid regex".
        assert_eq!(
            compute_live_find_badge("abc", "", 0, ci, SearchMode::Normal),
            ""
        );
        assert_eq!(
            compute_live_find_badge("", "abc", 0, ci, SearchMode::Normal),
            "No matches"
        );
        assert_eq!(
            compute_live_find_badge("", "[", 0, ci, SearchMode::Regex),
            "Invalid regex"
        );

        // 2. Normal CI & CS match counting with cursor tracking across matches.
        let sample = "Rust rust RUST";
        assert_eq!(
            compute_live_find_badge(sample, "rust", 0, ci, SearchMode::Normal),
            "1 / 3"
        );
        assert_eq!(
            compute_live_find_badge(sample, "rust", 5, ci, SearchMode::Normal),
            "2 / 3"
        );
        assert_eq!(
            compute_live_find_badge(sample, "rust", 10, ci, SearchMode::Normal),
            "3 / 3"
        );
        assert_eq!(
            compute_live_find_badge(sample, "Rust", 0, cs, SearchMode::Normal),
            "1 / 1"
        );
        assert_eq!(
            compute_live_find_badge(sample, "missing", 0, ci, SearchMode::Normal),
            "No matches"
        );

        // 3. Whole-word and Extended escape modes.
        assert_eq!(
            compute_live_find_badge("foo foobar foo", "foo", 0, ww, SearchMode::Normal),
            "1 / 2"
        );
        assert_eq!(
            compute_live_find_badge("a\nb\nc", r"\n", 0, cs, SearchMode::Extended),
            "1 / 2"
        );

        // 4. Regex valid, whole-word, zero-width, invalid, and >LIVE_REGEX_MAX_BYTES guard.
        assert_eq!(
            compute_live_find_badge("v1 v22 v333", r"v[0-9]+", 3, cs, SearchMode::Regex),
            "2 / 3"
        );
        assert_eq!(
            compute_live_find_badge("foo foobar foo", r"foo", 0, ww, SearchMode::Regex),
            "1 / 2"
        );
        assert!(!compute_live_find_badge("a\nb", "^", 0, ci, SearchMode::Regex).is_empty());
        assert_eq!(
            compute_live_find_badge("abc", "[", 0, ci, SearchMode::Regex),
            "Invalid regex"
        );
        let over_regex_cap = "a".repeat(LIVE_REGEX_MAX_BYTES + 16);
        assert_eq!(
            compute_live_find_badge(&over_regex_cap, "a+", 0, ci, SearchMode::Regex),
            ""
        );

        // 5. Multibyte UTF-8 cursor alignment, mid-character boundary clamping, and EOF clamping.
        let utf8 = "café alpha café alpha";
        let second_alpha = utf8.rfind("alpha").unwrap_or(0);
        assert_eq!(
            compute_live_find_badge(utf8, "alpha", second_alpha, ci, SearchMode::Normal),
            "2 / 2"
        );
        // Byte 4 is the second byte of 'é' in "café" (non-char-boundary) — must not panic.
        assert_eq!(
            compute_live_find_badge(utf8, "alpha", 4, ci, SearchMode::Normal),
            "1 / 2"
        );
        assert_eq!(
            compute_live_find_badge(utf8, "alpha", 99_999, ci, SearchMode::Normal),
            "2 / 2"
        );

        // 6. Exact cap boundary: 5000 vs 5001 matches.
        let exact_cap = "a ".repeat(MAX_LIVE_MATCH_BADGE);
        assert_eq!(
            compute_live_find_badge(&exact_cap, "a", 0, ci, SearchMode::Normal),
            "1 / 5000"
        );
        let over_cap = "a ".repeat(MAX_LIVE_MATCH_BADGE + 1);
        assert_eq!(
            compute_live_find_badge(&over_cap, "a", 0, ci, SearchMode::Normal),
            "1 / 5000+"
        );
        assert_eq!(
            compute_live_find_badge(&over_cap, "a", over_cap.len(), ci, SearchMode::Normal),
            "5000+"
        );
    }
}
