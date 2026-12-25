//! In-Reader Find & Highlight parity for Linux GTK 3 (`core::reader_search` + `core::search`).
//!
//! When the active view is `ReaderMode::Reader`, Find Next / Find Previous searches the
//! rendered `rdr_view` buffer, applies theme-aware `GtkTextTag` highlights sourced from
//! `core::design_tokens::SemanticPalette` (capped at `MAX_READER_HIGHLIGHTS`), and scrolls
//! to the active match. In `ReaderMode::Split`, Reader highlights mirror the active query
//! alongside Source View selection.

use std::ffi::{c_char, c_int};

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::reader::{parse_document, Document};
use notezero::core::search::{find_all_mode, SearchMode, SearchOptions};
use notezero::core::settings::{ReaderMode, ThemeMode};

use crate::linux::actions::byte_to_char;
use crate::linux::find_bar::select_match_index;
use crate::linux::gtk_ffi::{cstr, GtkLib, GtkTextBuffer, GtkTextIter};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::LinuxApp;

/// Cap on simultaneous `GtkTextTag` highlights applied to the Reader buffer so
/// single-character queries on multi-megabyte documents stay O(1) and responsive.
pub(crate) const MAX_READER_HIGHLIGHTS: usize = 500;

const ALL_READER_FIND_TAGS: [&str; 6] = [
    "reader_find_match_light",
    "reader_find_active_light",
    "reader_find_match_dark",
    "reader_find_active_dark",
    "reader_find_match_paper",
    "reader_find_active_paper",
];

fn palette_for_theme(theme: ThemeMode) -> SemanticPalette {
    match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    }
}

/// Returns the `(all_matches_tag, active_match_tag)` names for the active `ThemeMode`.
pub(crate) fn reader_find_tag_names(theme: ThemeMode) -> (&'static str, &'static str) {
    match theme {
        ThemeMode::Dark => ("reader_find_match_dark", "reader_find_active_dark"),
        ThemeMode::Paper => ("reader_find_match_paper", "reader_find_active_paper"),
        ThemeMode::Light | ThemeMode::System => {
            ("reader_find_match_light", "reader_find_active_light")
        }
    }
}

/// Formats the status-bar notice for an in-Reader Find operation.
pub(crate) fn format_reader_find_notice(
    query: &str,
    active_1based: usize,
    shown: usize,
    total: usize,
    structured_fallback: usize,
) -> String {
    if shown == 0 {
        if structured_fallback > 0 {
            format!("Find '{query}' (Reader): 0 visible ({structured_fallback} in parsed doc)")
        } else {
            format!("Find '{query}' (Reader): 0 matches")
        }
    } else if total > shown {
        format!(
            "Find '{query}' (Reader): match {active_1based}/{shown} (first {shown} of {total} shown)"
        )
    } else {
        format!("Find '{query}' (Reader): match {active_1based}/{total}")
    }
}

/// Computes `(capped_char_spans, total_matches)` for `query` in `text`, skipping
/// zero-width matches, converting byte offsets in a single linear O(N) pass, and
/// capping highlighted spans at `MAX_READER_HIGHLIGHTS`.
pub(crate) fn compute_reader_match_char_spans(
    text: &str,
    query: &str,
    opts: SearchOptions,
    mode: SearchMode,
) -> (Vec<(usize, usize)>, usize) {
    if query.is_empty() || text.is_empty() {
        return (Vec::new(), 0);
    }
    let raw = find_all_mode(text, query, opts, mode);
    let mut total = 0usize;
    let mut spans = Vec::new();
    let mut cur_byte = 0usize;
    let mut cur_char = 0usize;
    for m in raw {
        if m.end <= m.start {
            continue;
        }
        total += 1;
        if spans.len() < MAX_READER_HIGHLIGHTS {
            let start_char = if m.start >= cur_byte && text.is_char_boundary(m.start) {
                cur_char += text[cur_byte..m.start].chars().count();
                cur_byte = m.start;
                cur_char
            } else {
                byte_to_char(text, m.start)
            };
            let end_char = if m.end >= cur_byte && text.is_char_boundary(m.end) {
                cur_char += text[cur_byte..m.end].chars().count();
                cur_byte = m.end;
                cur_char
            } else {
                byte_to_char(text, m.end)
            };
            spans.push((start_char, end_char));
        }
    }
    (spans, total)
}

/// Counts structured Reader document matches via `notezero::core::reader_search::find_in_document`.
pub(crate) fn count_structured_reader_matches(
    doc: &Document,
    query: &str,
    case_sensitive: bool,
) -> usize {
    notezero::core::reader_search::find_in_document(doc, query, case_sensitive).len()
}

unsafe fn ensure_reader_find_tags(
    gtk: &GtkLib,
    buf: GtkTextBuffer,
    theme: ThemeMode,
) -> (&'static str, &'static str) {
    let (match_tag, active_tag) = reader_find_tag_names(theme);
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if table.is_null() {
        return (match_tag, active_tag);
    }
    let p = palette_for_theme(theme);
    let null: *const c_char = std::ptr::null();

    let match_c = cstr(match_tag);
    if (gtk.gtk_text_tag_table_lookup)(table, match_c.as_ptr()).is_null() {
        let bg = cstr(&p.find_highlight_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            match_c.as_ptr(),
            cstr("background").as_ptr(),
            bg.as_ptr(),
            null,
        );
    }
    let active_c = cstr(active_tag);
    if (gtk.gtk_text_tag_table_lookup)(table, active_c.as_ptr()).is_null() {
        let bg = cstr(&p.accent.to_css_hex());
        let fg = cstr(&p.accent_fg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            active_c.as_ptr(),
            cstr("background").as_ptr(),
            bg.as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            null,
        );
    }
    (match_tag, active_tag)
}

/// Removes all Reader find highlight tags from tab `idx`'s `rdr_view` buffer.
pub(crate) unsafe fn clear_reader_find_highlights(app: &LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    if tab.rdr_view.is_null() {
        return;
    }
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
    if rdr_buf.is_null() {
        return;
    }
    let table = (app.gtk.gtk_text_buffer_get_tag_table)(rdr_buf);
    if table.is_null() {
        return;
    }
    let mut start = GtkTextIter::zeroed();
    let mut end = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_start_iter)(rdr_buf, &mut start);
    (app.gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut end);
    for tag in ALL_READER_FIND_TAGS {
        let ctag = cstr(tag);
        if !(app.gtk.gtk_text_tag_table_lookup)(table, ctag.as_ptr()).is_null() {
            (app.gtk.gtk_text_buffer_remove_tag_by_name)(rdr_buf, ctag.as_ptr(), &start, &end);
        }
    }
}

unsafe fn apply_reader_find_highlights(
    app: &LinuxApp,
    idx: usize,
    char_spans: &[(usize, usize)],
    active_idx: Option<usize>,
) {
    clear_reader_find_highlights(app, idx);
    if char_spans.is_empty() {
        return;
    }
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    if tab.rdr_view.is_null() {
        return;
    }
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
    if rdr_buf.is_null() {
        return;
    }
    let (match_tag, active_tag) = ensure_reader_find_tags(&app.gtk, rdr_buf, app.theme);
    let match_c = cstr(match_tag);
    let active_c = cstr(active_tag);
    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    for (i, &(cs, ce)) in char_spans.iter().enumerate() {
        let (Ok(s_off), Ok(e_off)) = (c_int::try_from(cs), c_int::try_from(ce)) else {
            continue;
        };
        (app.gtk.gtk_text_buffer_get_iter_at_offset)(rdr_buf, &mut s_it, s_off);
        (app.gtk.gtk_text_buffer_get_iter_at_offset)(rdr_buf, &mut e_it, e_off);
        let tag = if active_idx == Some(i) {
            active_c.as_ptr()
        } else {
            match_c.as_ptr()
        };
        (app.gtk.gtk_text_buffer_apply_tag_by_name)(rdr_buf, tag, &s_it, &e_it);
    }
}

/// Finds, highlights, and scrolls to the next/previous match inside the active tab's Reader view.
pub(crate) unsafe fn find_in_reader_active(
    app: &mut LinuxApp,
    idx: usize,
    query: &str,
    opts: SearchOptions,
    mode: SearchMode,
    forward: bool,
) {
    if query.is_empty() {
        clear_reader_find_highlights(app, idx);
        app.last_find_char_offset = None;
        set_status_notice(app, "Find: enter search text");
        return;
    }
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let rdr_view = tab.rdr_view;
    if rdr_view.is_null() {
        return;
    }
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(rdr_view);
    if rdr_buf.is_null() {
        return;
    }
    let text = app.gtk.read_buffer(rdr_buf);
    let (char_spans, total) = compute_reader_match_char_spans(&text, query, opts, mode);
    if char_spans.is_empty() {
        clear_reader_find_highlights(app, idx);
        app.last_find_char_offset = None;
        let structured =
            if mode == SearchMode::Normal && !opts.whole_word && tab.full_text.len() <= 131_072 {
                let doc = parse_document(&tab.full_text, tab.path.as_deref());
                count_structured_reader_matches(&doc, query, opts.case_sensitive)
            } else {
                0
            };
        let notice = format_reader_find_notice(query, 0, 0, 0, structured);
        set_status_notice(app, &notice);
        return;
    }
    let char_starts: Vec<usize> = char_spans.iter().map(|&(s, _)| s).collect();
    let Some(next_pos) = select_match_index(&char_starts, app.last_find_char_offset, forward)
    else {
        clear_reader_find_highlights(app, idx);
        return;
    };
    let active_char_start = char_starts[next_pos];
    app.last_find_char_offset = Some(active_char_start);
    apply_reader_find_highlights(app, idx, &char_spans, Some(next_pos));

    if let Ok(s_off) = c_int::try_from(active_char_start) {
        let mut s_it = GtkTextIter::zeroed();
        (app.gtk.gtk_text_buffer_get_iter_at_offset)(rdr_buf, &mut s_it, s_off);
        (app.gtk.gtk_text_view_scroll_to_iter)(rdr_view, &mut s_it, 0.15, 0, 0.0, 0.5);
    }

    let notice = format_reader_find_notice(query, next_pos + 1, char_spans.len(), total, 0);
    set_status_notice(app, &notice);
}

/// Mirrors the active Find query as Reader highlights while in `ReaderMode::Split`
/// (or clears stale Reader highlights when in `ReaderMode::Source`).
pub(crate) unsafe fn sync_reader_highlights_for_split(
    app: &LinuxApp,
    idx: usize,
    query: &str,
    opts: SearchOptions,
    mode: SearchMode,
) {
    if app.mode != ReaderMode::Split || query.is_empty() {
        clear_reader_find_highlights(app, idx);
        return;
    }
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    if tab.rdr_view.is_null() {
        return;
    }
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
    if rdr_buf.is_null() {
        return;
    }
    let text = app.gtk.read_buffer(rdr_buf);
    let (char_spans, _) = compute_reader_match_char_spans(&text, query, opts, mode);
    apply_reader_find_highlights(app, idx, &char_spans, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::reader::parse_document;

    #[test]
    fn linux_reader_search_spans_tags_and_doc_parity() {
        let ci_opts = SearchOptions {
            case_sensitive: false,
            whole_word: false,
            wrap_around: true,
        };
        let cs_opts = SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap_around: true,
        };
        let ww_opts = SearchOptions {
            case_sensitive: false,
            whole_word: true,
            wrap_around: true,
        };

        // 1. Empty query / empty text returns empty.
        assert_eq!(
            compute_reader_match_char_spans("hello", "", ci_opts, SearchMode::Normal),
            (Vec::new(), 0)
        );
        assert_eq!(
            compute_reader_match_char_spans("", "hello", ci_opts, SearchMode::Normal),
            (Vec::new(), 0)
        );

        // 2. Multibyte & non-BMP UTF-8 character offsets align accurately (café = 4 chars, 🔥 = 1 char).
        let text = "café 🔥 Rust and rust in café";
        let (ci_spans, ci_total) =
            compute_reader_match_char_spans(text, "rust", ci_opts, SearchMode::Normal);
        assert_eq!(ci_total, 2);
        assert_eq!(ci_spans, vec![(7, 11), (16, 20)]);

        let (mb_spans, mb_total) =
            compute_reader_match_char_spans(text, "café", ww_opts, SearchMode::Normal);
        assert_eq!(mb_total, 2);
        assert_eq!(mb_spans, vec![(0, 4), (24, 28)]);

        let (emoji_spans, emoji_total) =
            compute_reader_match_char_spans(text, "🔥", cs_opts, SearchMode::Normal);
        assert_eq!(emoji_total, 1);
        assert_eq!(emoji_spans, vec![(5, 6)]);

        let (cs_spans, cs_total) =
            compute_reader_match_char_spans(text, "Rust", cs_opts, SearchMode::Normal);
        assert_eq!(cs_total, 1);
        assert_eq!(cs_spans, vec![(7, 11)]);

        // 3. Highlight cap bounds huge match sets at MAX_READER_HIGHLIGHTS while preserving total.
        let many = "ab ".repeat(MAX_READER_HIGHLIGHTS + 20);
        let (capped, total) =
            compute_reader_match_char_spans(&many, "ab", ci_opts, SearchMode::Normal);
        assert_eq!(capped.len(), MAX_READER_HIGHLIGHTS);
        assert_eq!(total, MAX_READER_HIGHLIGHTS + 20);
        assert_eq!(capped[0], (0, 2));
        assert_eq!(
            capped[MAX_READER_HIGHLIGHTS - 1],
            (
                (MAX_READER_HIGHLIGHTS - 1) * 3,
                (MAX_READER_HIGHLIGHTS - 1) * 3 + 2
            )
        );

        // 4. Zero-width regex skipped cleanly; mixed zero-width + non-empty preserves valid matches; invalid regex returns empty.
        let (zw_spans, zw_total) =
            compute_reader_match_char_spans("abc", "^", ci_opts, SearchMode::Regex);
        assert_eq!(zw_total, 0);
        assert!(zw_spans.is_empty());

        let (mixed_spans, mixed_total) =
            compute_reader_match_char_spans("aba", "a*", ci_opts, SearchMode::Regex);
        assert_eq!(mixed_total, 2);
        assert_eq!(mixed_spans, vec![(0, 1), (2, 3)]);

        let (bad_spans, bad_total) =
            compute_reader_match_char_spans("abc", "[", ci_opts, SearchMode::Regex);
        assert_eq!(bad_total, 0);
        assert!(bad_spans.is_empty());

        // 5. Status notice formatting covers 0 matches, structured fallback, uncapped, and capped > 500.
        assert_eq!(
            format_reader_find_notice("foo", 0, 0, 0, 0),
            "Find 'foo' (Reader): 0 matches"
        );
        assert_eq!(
            format_reader_find_notice("foo", 0, 0, 0, 3),
            "Find 'foo' (Reader): 0 visible (3 in parsed doc)"
        );
        assert_eq!(
            format_reader_find_notice("foo", 2, 5, 5, 0),
            "Find 'foo' (Reader): match 2/5"
        );
        assert_eq!(
            format_reader_find_notice("foo", 1, 500, 520, 0),
            "Find 'foo' (Reader): match 1/500 (first 500 of 520 shown)"
        );

        // 6. Theme-aware tag names map cleanly across all ThemeMode variants.
        assert_eq!(
            reader_find_tag_names(ThemeMode::Light),
            ("reader_find_match_light", "reader_find_active_light")
        );
        assert_eq!(
            reader_find_tag_names(ThemeMode::System),
            ("reader_find_match_light", "reader_find_active_light")
        );
        assert_eq!(
            reader_find_tag_names(ThemeMode::Dark),
            ("reader_find_match_dark", "reader_find_active_dark")
        );
        assert_eq!(
            reader_find_tag_names(ThemeMode::Paper),
            ("reader_find_match_paper", "reader_find_active_paper")
        );

        // 7. Structured core::reader_search::find_in_document parity on Markdown.
        let md =
            "# Alpha Heading\n\nAlpha body with alpha twice.\n\n```rust\nlet alpha = 1;\n```\n";
        let doc = parse_document(md, Some("sample.md"));
        assert_eq!(count_structured_reader_matches(&doc, "alpha", false), 4);
        assert_eq!(count_structured_reader_matches(&doc, "Alpha", true), 2);
        assert_eq!(count_structured_reader_matches(&doc, "", false), 0);
    }
}
