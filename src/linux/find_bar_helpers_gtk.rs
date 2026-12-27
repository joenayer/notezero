//! Pure search-mode/match-navigation/zero-width-advance helpers and GTK signal wiring
//! extracted from `src/linux/find_bar.rs` to keep the Find + Replace bar module compact.

use std::ffi::CStr;

use notezero::core::search::SearchMode;

use crate::linux::find_bar::{
    on_find_activate, on_find_criteria_changed, on_find_prev, on_replace_all, on_replace_next,
};
use crate::linux::gtk_ffi::{GCallback, GPointer, GtkWidget};
use crate::linux::LinuxApp;

/// Resolves mutually prioritized search mode matching Win32 `FindBar::mode()`.
pub(crate) fn resolve_search_mode(regex: bool, extended: bool) -> SearchMode {
    if regex {
        SearchMode::Regex
    } else if extended {
        SearchMode::Extended
    } else {
        SearchMode::Normal
    }
}

/// Picks the next or previous match index with wrap-around from `last_char_offset`.
pub(crate) fn select_match_index(
    char_starts: &[usize],
    last_char_offset: Option<usize>,
    forward: bool,
) -> Option<usize> {
    if char_starts.is_empty() {
        return None;
    }
    match (last_char_offset, forward) {
        (None, true) => Some(0),
        (None, false) => Some(char_starts.len() - 1),
        (Some(last), true) => Some(char_starts.iter().position(|&off| off > last).unwrap_or(0)),
        (Some(last), false) => Some(
            char_starts
                .iter()
                .rposition(|&off| off < last)
                .unwrap_or(char_starts.len() - 1),
        ),
    }
}

/// Advances past a no-op zero-width replacement (e.g. `^` or `a*?` -> `""`) by one UTF-8 char.
pub(crate) fn advance_after_replace(
    before: &str,
    after: &str,
    from_byte: usize,
    next_byte: usize,
) -> usize {
    if after == before && next_byte == from_byte {
        next_byte + after[next_byte..].chars().next().map_or(0, char::len_utf8)
    } else {
        next_byte
    }
}

/// Connects all Linux Find + Replace bar signals to `app_ptr`.
pub(crate) unsafe fn connect_signals(app: &LinuxApp, app_ptr: GPointer) {
    let cb = |f: unsafe extern "C" fn(GPointer, GPointer)| -> GCallback {
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(f)
    };
    app.gtk.connect(
        app.find_bar.find_entry,
        "activate",
        cb(on_find_activate),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.find_entry,
        "changed",
        cb(on_find_criteria_changed),
        app_ptr,
    );
    for chk in [
        app.find_bar.chk_case,
        app.find_bar.chk_whole_word,
        app.find_bar.chk_regex,
        app.find_bar.chk_extended,
    ] {
        app.gtk
            .connect(chk, "toggled", cb(on_find_criteria_changed), app_ptr);
    }
    app.gtk.connect(
        app.find_bar.find_prev_btn,
        "clicked",
        cb(on_find_prev),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.find_next_btn,
        "clicked",
        cb(on_find_activate),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.replace_entry,
        "activate",
        cb(on_replace_next),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.replace_btn,
        "clicked",
        cb(on_replace_next),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.replace_all_btn,
        "clicked",
        cb(on_replace_all),
        app_ptr,
    );
}

/// Reads the current text of a GTK 3 `GtkEntry` widget, returning an empty string on null.
pub(crate) unsafe fn read_entry_text(app: &LinuxApp, entry: GtkWidget) -> String {
    let raw = (app.gtk.gtk_entry_get_text)(entry);
    if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::actions::{byte_to_char, char_to_byte};
    use crate::linux::reader_interactive::{guarded_replace_all, guarded_replace_first};
    use notezero::core::regex::CompiledRegex;
    use notezero::core::search::SearchOptions;

    #[test]
    fn issue_99_linux_find_bar_edge_cases_and_bounds() {
        let cs = SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap_around: true,
        };
        // Bounded Replace All rejects output exceeding MAX_MACRO_OUTPUT_BYTES.
        let big_rep = "X".repeat(1024);
        let big_in = "a".repeat(20_000);
        let err = guarded_replace_all(false, &big_in, "a", &big_rep, cs, SearchMode::Normal);
        assert!(err.is_err(), "expected bounded replace overflow error");

        // Zero-width empty replacements advance by 1 UTF-8 char instead of stalling.
        let sample = "ébc";
        let Ok(Some((after_caret, nb))) =
            guarded_replace_first(false, sample, "^", "", 0, cs, SearchMode::Regex)
        else {
            panic!("expected ^ regex match");
        };
        assert_eq!(after_caret, sample);
        assert_eq!(advance_after_replace(sample, &after_caret, 0, nb), 2);
        let Ok(Some((after_lazy, nb2))) =
            guarded_replace_first(false, "xyz", "a*?", "", 0, cs, SearchMode::Regex)
        else {
            panic!("expected a*? regex match");
        };
        assert_eq!(advance_after_replace("xyz", &after_lazy, 0, nb2), 1);

        // Invalid regex is rejected cleanly.
        assert!(CompiledRegex::compile("[unclosed", true).is_none());

        // Multibyte UTF-8 char_to_byte / byte_to_char round-trip.
        let utf8 = "héllo 🚀 world";
        let b = char_to_byte(utf8, 6);
        assert_eq!(&utf8[b..], "🚀 world");
        assert_eq!(byte_to_char(utf8, b), 6);
    }

    #[test]
    fn rule_154_find_bar_helpers_mode_navigation_and_zero_width_advance() {
        assert_eq!(resolve_search_mode(false, false), SearchMode::Normal);
        assert_eq!(resolve_search_mode(false, true), SearchMode::Extended);
        assert_eq!(resolve_search_mode(true, false), SearchMode::Regex);
        assert_eq!(resolve_search_mode(true, true), SearchMode::Regex);

        // Single-match navigation wraps back to index 0 in both directions.
        assert_eq!(select_match_index(&[5], None, true), Some(0));
        assert_eq!(select_match_index(&[5], None, false), Some(0));
        assert_eq!(select_match_index(&[5], Some(5), true), Some(0));
        assert_eq!(select_match_index(&[5], Some(5), false), Some(0));
        assert_eq!(select_match_index(&[5, 10], Some(7), true), Some(1));
        assert_eq!(select_match_index(&[5, 10], Some(7), false), Some(0));

        // Zero-width advance handles 4-byte emoji, EOF, and normal non-stalling advances.
        let emoji = "🚀a";
        assert_eq!(advance_after_replace(emoji, emoji, 0, 0), 4);
        assert_eq!(
            advance_after_replace(emoji, emoji, emoji.len(), emoji.len()),
            emoji.len()
        );
        assert_eq!(advance_after_replace("abc", "xyc", 0, 2), 2);
    }
}
