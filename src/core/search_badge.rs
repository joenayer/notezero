//! Fast, capped match counting and formatting for the live Find-bar match badge.
//!
//! Designed to stay instantaneous even on 5–20 MB files by streaming directly over UTF-8/ASCII
//! slices and halting as soon as `max_matches + 1` hits are observed.

use crate::core::regex::{unescape_extended, CompiledRegex, SearchMode};
use crate::core::search::{find_all_unicode_ci, satisfies_whole_word, SearchOptions};

/// Maximum number of matches scanned synchronously for the live Find-bar match badge.
pub const MAX_LIVE_MATCH_BADGE: usize = 5_000;

/// Maximum buffer size (1 MiB) for synchronous live Regex badge scanning on the UI thread.
pub const LIVE_REGEX_MAX_BYTES: usize = 1024 * 1024;

/// Streaming, capped match summary `(current_1based, total, capped)` for live Find-bar badges.
/// Stops as soon as `max_matches + 1` matches are found so 5–20 MB files remain instantaneous.
pub fn match_summary_capped(
    haystack: &str,
    needle: &str,
    cursor_byte: usize,
    opts: SearchOptions,
    mode: SearchMode,
    max_matches: usize,
) -> (usize, usize, bool) {
    if needle.is_empty() || haystack.is_empty() || max_matches == 0 {
        return (0, 0, false);
    }
    let mut total = 0usize;
    let mut current = 0usize;
    let mut first_after = 0usize;
    let mut capped = false;

    let mut record = |start: usize, end: usize| -> bool {
        if total >= max_matches {
            capped = true;
            return false;
        }
        total += 1;
        if current == 0 && cursor_byte >= start && cursor_byte <= end {
            current = total;
        } else if first_after == 0 && start >= cursor_byte {
            first_after = total;
        }
        true
    };

    match mode {
        SearchMode::Normal | SearchMode::Extended => {
            let owned;
            let pat = if mode == SearchMode::Extended {
                owned = unescape_extended(needle);
                owned.as_str()
            } else {
                needle
            };
            if pat.is_empty() {
                return (0, 0, false);
            }
            if opts.case_sensitive {
                let mut offset = 0usize;
                while offset <= haystack.len() {
                    let Some(rel) = haystack[offset..].find(pat) else {
                        break;
                    };
                    let start = offset + rel;
                    let end = start + pat.len();
                    if !opts.whole_word || satisfies_whole_word(haystack, start, end) {
                        if !record(start, end) {
                            break;
                        }
                        offset = end;
                    } else {
                        let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
                        offset = start + step;
                    }
                }
            } else if haystack.is_ascii() && pat.is_ascii() {
                let hay = haystack.as_bytes();
                let ndl = pat.as_bytes();
                let nlen = ndl.len();
                if nlen <= hay.len() {
                    let first_lo = ndl[0].to_ascii_lowercase();
                    let first_hi = ndl[0].to_ascii_uppercase();
                    let mut i = 0usize;
                    let limit = hay.len() - nlen;
                    while i <= limit {
                        let b = hay[i];
                        if (b == first_lo || b == first_hi)
                            && hay[i..i + nlen].eq_ignore_ascii_case(ndl)
                        {
                            let end = i + nlen;
                            if !opts.whole_word || satisfies_whole_word(haystack, i, end) {
                                if !record(i, end) {
                                    break;
                                }
                                i = end;
                                continue;
                            }
                        }
                        i += 1;
                    }
                }
            } else if pat.contains('\n') {
                for m in find_all_unicode_ci(haystack, pat, opts.whole_word) {
                    if !record(m.start, m.end) {
                        break;
                    }
                }
            } else {
                let mut line_start = 0usize;
                'lines: for line in haystack.split_inclusive('\n') {
                    for m in find_all_unicode_ci(line, pat, opts.whole_word) {
                        if !record(line_start + m.start, line_start + m.end) {
                            break 'lines;
                        }
                    }
                    line_start += line.len();
                }
            }
        }
        SearchMode::Regex => {
            if haystack.len() > LIVE_REGEX_MAX_BYTES {
                return (0, 0, true);
            }
            if let Some(re) = CompiledRegex::compile(needle, opts.case_sensitive) {
                for m in re.find_all(haystack) {
                    if opts.whole_word && !satisfies_whole_word(haystack, m.start, m.end) {
                        continue;
                    }
                    if !record(m.start, m.end) {
                        break;
                    }
                }
            }
        }
    }

    if total == 0 {
        return (0, 0, false);
    }
    let resolved = if current > 0 {
        current
    } else if first_after > 0 {
        first_after
    } else if capped {
        0
    } else {
        total
    };
    (resolved, total, capped)
}

/// Formats a live Find-bar match badge (`"3 / 17"`, `"No matches"`, `"3 / 5000+"`, `"5000+"`).
pub fn format_match_badge(current: usize, total: usize, capped: bool, has_query: bool) -> String {
    if !has_query {
        return String::new();
    }
    if total == 0 {
        return if capped {
            String::new()
        } else {
            "No matches".to_owned()
        };
    }
    if capped {
        if current > 0 {
            format!("{current} / {total}+")
        } else {
            format!("{total}+")
        }
    } else {
        format!("{current} / {total}")
    }
}
