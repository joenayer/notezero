//! Unicode-safe text search & replace with Match Case, Wrap Around, Whole Word,
//! Notepad++ Extended escapes (`\n`, `\r`, `\t`), Regex mode with capture groups,
//! match counting, and infinite-loop-free Replace All.

pub use crate::core::regex::SearchMode;
use crate::core::regex::{CompiledRegex, RegexMatch};
pub use crate::core::search_badge::{
    format_match_badge, match_summary_capped, LIVE_REGEX_MAX_BYTES, MAX_LIVE_MATCH_BADGE,
};

/// Search options for Find and Replace operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub wrap_around: bool,
    pub whole_word: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            wrap_around: true,
            whole_word: false,
        }
    }
}

/// Byte span of a match inside the original haystack string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchSpan {
    pub start: usize,
    pub end: usize,
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub(crate) fn satisfies_whole_word(haystack: &str, start: usize, end: usize) -> bool {
    let before_ok = haystack[..start]
        .chars()
        .next_back()
        .is_none_or(|c| !is_word_char(c));
    let after_ok = haystack[end..]
        .chars()
        .next()
        .is_none_or(|c| !is_word_char(c));
    before_ok && after_ok
}

/// Finds all non-overlapping matches of `needle` in `haystack`.
pub fn find_all(haystack: &str, needle: &str, opts: SearchOptions) -> Vec<MatchSpan> {
    if needle.is_empty() || haystack.is_empty() {
        return Vec::new();
    }

    let mut matches = Vec::new();
    if opts.case_sensitive {
        let mut offset = 0;
        while offset <= haystack.len() {
            let Some(rel) = haystack[offset..].find(needle) else {
                break;
            };
            let start = offset + rel;
            let end = start + needle.len();
            if !opts.whole_word || satisfies_whole_word(haystack, start, end) {
                matches.push(MatchSpan { start, end });
                offset = end;
            } else {
                let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
                offset = start + step;
            }
        }
        return matches;
    }

    if haystack.is_ascii() && needle.is_ascii() {
        return find_all_ascii_ci(haystack, needle, opts.whole_word);
    }

    find_all_unicode_ci(haystack, needle, opts.whole_word)
}

/// Zero-allocation ASCII case-insensitive scan (hot path for large logs, code, and prose).
fn find_all_ascii_ci(haystack: &str, needle: &str, whole_word: bool) -> Vec<MatchSpan> {
    let hay = haystack.as_bytes();
    let ndl = needle.as_bytes();
    let nlen = ndl.len();
    if nlen == 0 || nlen > hay.len() {
        return Vec::new();
    }

    let first_lo = ndl[0].to_ascii_lowercase();
    let first_hi = ndl[0].to_ascii_uppercase();
    let mut matches = Vec::new();
    let mut i = 0;
    let limit = hay.len() - nlen;
    while i <= limit {
        let b = hay[i];
        if (b == first_lo || b == first_hi) && hay[i..i + nlen].eq_ignore_ascii_case(ndl) {
            let end = i + nlen;
            if !whole_word || satisfies_whole_word(haystack, i, end) {
                matches.push(MatchSpan { start: i, end });
                i = end;
                continue;
            }
        }
        i += 1;
    }
    matches
}

/// Flat-buffer Unicode case-insensitive matching preserving original UTF-8 byte boundaries.
pub(crate) fn find_all_unicode_ci(
    haystack: &str,
    needle: &str,
    whole_word: bool,
) -> Vec<MatchSpan> {
    let needle_lower: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let Some(&first) = needle_lower.first() else {
        return Vec::new();
    };
    let nlen = needle_lower.len();

    let mut hay_lower = Vec::with_capacity(haystack.len());
    let mut hay_spans = Vec::with_capacity(haystack.len());
    for (idx, ch) in haystack.char_indices() {
        let end = idx + ch.len_utf8();
        for lc in ch.to_lowercase() {
            hay_lower.push(lc);
            hay_spans.push((idx, end));
        }
    }

    if nlen > hay_lower.len() {
        return Vec::new();
    }

    let mut matches = Vec::new();
    let mut i = 0;
    let limit = hay_lower.len() - nlen;
    while i <= limit {
        if hay_lower[i] == first && hay_lower[i..i + nlen] == needle_lower[..] {
            let start_ok = i == 0 || hay_spans[i].0 != hay_spans[i - 1].0;
            let end_ok =
                i + nlen == hay_spans.len() || hay_spans[i + nlen - 1].1 != hay_spans[i + nlen].1;
            if start_ok && end_ok {
                let start = hay_spans[i].0;
                let end = hay_spans[i + nlen - 1].1;
                if !whole_word || satisfies_whole_word(haystack, start, end) {
                    matches.push(MatchSpan { start, end });
                    i += nlen;
                    continue;
                }
            }
        }
        i += 1;
    }
    matches
}

/// Finds the next match at or after `from_byte` (wrapping to start if `opts.wrap_around` is true).
pub fn find_next(
    haystack: &str,
    needle: &str,
    from_byte: usize,
    opts: SearchOptions,
) -> Option<MatchSpan> {
    find_next_mode(haystack, needle, from_byte, opts, SearchMode::Normal)
}

/// Finds the previous match strictly before `from_byte` (wrapping to end if `opts.wrap_around` is true).
pub fn find_prev(
    haystack: &str,
    needle: &str,
    from_byte: usize,
    opts: SearchOptions,
) -> Option<MatchSpan> {
    find_prev_mode(haystack, needle, from_byte, opts, SearchMode::Normal)
}

/// Returns `(current_1based_index, total_count)` for the active cursor byte position.
pub fn match_summary(
    haystack: &str,
    needle: &str,
    cursor_byte: usize,
    opts: SearchOptions,
) -> (usize, usize) {
    match_summary_mode(haystack, needle, cursor_byte, opts, SearchMode::Normal)
}

/// Replaces all non-overlapping matches of `needle` with `replacement`.
/// Guaranteed to terminate cleanly even when `replacement` contains `needle` or `needle` is empty.
pub fn replace_all(
    haystack: &str,
    needle: &str,
    replacement: &str,
    opts: SearchOptions,
) -> (String, usize) {
    replace_all_bounded(haystack, needle, replacement, opts, usize::MAX)
        .unwrap_or_else(|_| (haystack.to_owned(), 0))
}

/// Finds all matches honoring `SearchMode` (`Normal`, `Extended`, or `Regex`).
pub fn find_all_mode(
    haystack: &str,
    needle: &str,
    opts: SearchOptions,
    mode: SearchMode,
) -> Vec<MatchSpan> {
    if needle.is_empty() || haystack.is_empty() {
        return Vec::new();
    }
    match mode {
        SearchMode::Normal => find_all(haystack, needle, opts),
        SearchMode::Extended => find_all(haystack, &unescape_extended(needle), opts),
        SearchMode::Regex => CompiledRegex::compile(needle, opts.case_sensitive)
            .map(|re| {
                re.find_all(haystack)
                    .into_iter()
                    .filter(|m| !opts.whole_word || satisfies_whole_word(haystack, m.start, m.end))
                    .map(|m| MatchSpan {
                        start: m.start,
                        end: m.end,
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Finds the next match at or after `from_byte` honoring `SearchMode`.
pub fn find_next_mode(
    haystack: &str,
    needle: &str,
    from_byte: usize,
    opts: SearchOptions,
    mode: SearchMode,
) -> Option<MatchSpan> {
    let all = find_all_mode(haystack, needle, opts, mode);
    if all.is_empty() {
        return None;
    }
    if let Some(&m) = all.iter().find(|m| m.start >= from_byte) {
        return Some(m);
    }
    if opts.wrap_around {
        all.first().copied()
    } else {
        None
    }
}

/// Finds the previous match strictly before `from_byte` honoring `SearchMode`.
pub fn find_prev_mode(
    haystack: &str,
    needle: &str,
    from_byte: usize,
    opts: SearchOptions,
    mode: SearchMode,
) -> Option<MatchSpan> {
    let all = find_all_mode(haystack, needle, opts, mode);
    if all.is_empty() {
        return None;
    }
    if let Some(&m) = all.iter().rev().find(|m| m.start < from_byte) {
        return Some(m);
    }
    if opts.wrap_around {
        all.last().copied()
    } else {
        None
    }
}

/// Returns `(current_1based_index, total_count)` honoring `SearchMode`.
pub fn match_summary_mode(
    haystack: &str,
    needle: &str,
    cursor_byte: usize,
    opts: SearchOptions,
    mode: SearchMode,
) -> (usize, usize) {
    let all = find_all_mode(haystack, needle, opts, mode);
    let total = all.len();
    if total == 0 {
        return (0, 0);
    }
    for (idx, m) in all.iter().enumerate() {
        if cursor_byte >= m.start && cursor_byte <= m.end {
            return (idx + 1, total);
        }
    }
    for (idx, m) in all.iter().enumerate() {
        if m.start >= cursor_byte {
            return (idx + 1, total);
        }
    }
    (total, total)
}

/// Replaces the next match at or after `from_byte` honoring `SearchMode`.
/// Returns `(updated_text, next_cursor_byte)` or `None` if no match found.
pub fn replace_first_mode(
    haystack: &str,
    needle: &str,
    replacement: &str,
    from_byte: usize,
    opts: SearchOptions,
    mode: SearchMode,
) -> Option<(String, usize)> {
    if needle.is_empty() {
        return None;
    }
    match mode {
        SearchMode::Normal => {
            let m = find_next(haystack, needle, from_byte, opts)?;
            let mut out = String::with_capacity(haystack.len() + replacement.len());
            out.push_str(&haystack[..m.start]);
            out.push_str(replacement);
            out.push_str(&haystack[m.end..]);
            Some((out, m.start + replacement.len()))
        }
        SearchMode::Extended => {
            let n = unescape_extended(needle);
            let r = unescape_extended(replacement);
            let m = find_next(haystack, &n, from_byte, opts)?;
            let mut out = String::with_capacity(haystack.len() + r.len());
            out.push_str(&haystack[..m.start]);
            out.push_str(&r);
            out.push_str(&haystack[m.end..]);
            Some((out, m.start + r.len()))
        }
        SearchMode::Regex => {
            let re = CompiledRegex::compile(needle, opts.case_sensitive)?;
            let all: Vec<_> = re
                .find_all(haystack)
                .into_iter()
                .filter(|m| !opts.whole_word || satisfies_whole_word(haystack, m.start, m.end))
                .collect();
            let m = all.iter().find(|m| m.start >= from_byte).or_else(|| {
                if opts.wrap_around {
                    all.first()
                } else {
                    None
                }
            })?;
            let expanded = expand_replacement(replacement, haystack, m);
            let mut out = String::with_capacity(haystack.len() + expanded.len());
            out.push_str(&haystack[..m.start]);
            out.push_str(&expanded);
            out.push_str(&haystack[m.end..]);
            Some((out, m.start + expanded.len()))
        }
    }
}

/// Replaces all non-overlapping matches honoring `SearchMode`.
pub fn replace_all_mode(
    haystack: &str,
    needle: &str,
    replacement: &str,
    opts: SearchOptions,
    mode: SearchMode,
) -> (String, usize) {
    replace_all_mode_bounded(haystack, needle, replacement, opts, mode, usize::MAX)
        .unwrap_or_else(|_| (haystack.to_owned(), 0))
}

/// Replaces all non-overlapping literal matches, failing before allocating past `max_output_bytes`.
pub fn replace_all_bounded(
    haystack: &str,
    needle: &str,
    replacement: &str,
    opts: SearchOptions,
    max_output_bytes: usize,
) -> Result<(String, usize), String> {
    let matches = find_all(haystack, needle, opts);
    if matches.is_empty() {
        return Ok((haystack.to_owned(), 0));
    }
    let matched_bytes: usize = matches.iter().map(|m| m.end - m.start).sum();
    let final_len = matches
        .len()
        .checked_mul(replacement.len())
        .and_then(|added| {
            haystack
                .len()
                .saturating_sub(matched_bytes)
                .checked_add(added)
        });
    if final_len.is_none_or(|n| n > max_output_bytes) {
        return Err(format!(
            "Replace All output exceeds the {max_output_bytes}-byte safety limit."
        ));
    }
    let mut out = String::with_capacity(final_len.unwrap_or(haystack.len()));
    let mut last = 0;
    for m in &matches {
        out.push_str(&haystack[last..m.start]);
        out.push_str(replacement);
        last = m.end;
    }
    out.push_str(&haystack[last..]);
    Ok((out, matches.len()))
}

/// Replaces all non-overlapping matches honoring `SearchMode`, aborting before exceeding `max_output_bytes`.
pub fn replace_all_mode_bounded(
    haystack: &str,
    needle: &str,
    replacement: &str,
    opts: SearchOptions,
    mode: SearchMode,
    max_output_bytes: usize,
) -> Result<(String, usize), String> {
    if needle.is_empty() || haystack.is_empty() {
        return Ok((haystack.to_owned(), 0));
    }
    match mode {
        SearchMode::Normal => {
            replace_all_bounded(haystack, needle, replacement, opts, max_output_bytes)
        }
        SearchMode::Extended => replace_all_bounded(
            haystack,
            &unescape_extended(needle),
            &unescape_extended(replacement),
            opts,
            max_output_bytes,
        ),
        SearchMode::Regex => {
            let Some(re) = CompiledRegex::compile(needle, opts.case_sensitive) else {
                return Err("Invalid regular expression".to_owned());
            };
            let matches: Vec<_> = re
                .find_all(haystack)
                .into_iter()
                .filter(|m| !opts.whole_word || satisfies_whole_word(haystack, m.start, m.end))
                .collect();
            if matches.is_empty() {
                return Ok((haystack.to_owned(), 0));
            }
            let mut out = String::with_capacity(haystack.len().min(max_output_bytes));
            let mut last = 0;
            for m in &matches {
                let prefix = &haystack[last..m.start];
                let used = out.len().saturating_add(prefix.len());
                if used > max_output_bytes {
                    return Err(format!(
                        "Replace All output exceeds the {max_output_bytes}-byte safety limit."
                    ));
                }
                let expanded =
                    expand_replacement_bounded(replacement, haystack, m, max_output_bytes - used)?;
                out.push_str(prefix);
                out.push_str(&expanded);
                last = m.end;
            }
            let tail = &haystack[last..];
            if out.len().saturating_add(tail.len()) > max_output_bytes {
                return Err(format!(
                    "Replace All output exceeds the {max_output_bytes}-byte safety limit."
                ));
            }
            out.push_str(tail);
            Ok((out, matches.len()))
        }
    }
}

/// Parses a user-entered Go To Line target (`"42"` or `"42:10"`), returning a 1-based line
/// number clamped to `1..=total_lines.max(1)`, or `None` if the input is empty or invalid.
pub fn parse_goto_line(input: &str, total_lines: usize) -> Option<usize> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let line_part = trimmed.split(':').next()?.trim();
    let parsed: u64 = line_part.parse().ok()?;
    if parsed == 0 {
        return None;
    }
    let max_line = total_lines.max(1);
    Some((parsed.min(max_line as u64)) as usize)
}

/// Expands Notepad++ Extended escape sequences (`\n`, `\r`, `\t`, `\\`, `\0`).
pub fn unescape_extended(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('0') => out.push('\0'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Expands `$0`..`$9`, `$$`, `\1`..`\9`, `\$`, `\n`, `\r`, `\t`, and `\\` in a regex replacement template.
pub fn expand_replacement(template: &str, haystack: &str, m: &RegexMatch) -> String {
    expand_replacement_bounded(template, haystack, m, usize::MAX).unwrap_or_default()
}

/// Bounded variant of `expand_replacement` aborting before exceeding `max_bytes`.
pub fn expand_replacement_bounded(
    template: &str,
    haystack: &str,
    m: &RegexMatch,
    max_bytes: usize,
) -> Result<String, String> {
    let mut out = String::with_capacity(template.len().min(max_bytes));
    let mut chars = template.chars().peekable();
    let push_ch = |buf: &mut String, c: char| -> Result<(), String> {
        if buf.len().saturating_add(c.len_utf8()) > max_bytes {
            return Err("Replace All output exceeds the safety limit.".to_string());
        }
        buf.push(c);
        Ok(())
    };
    while let Some(ch) = chars.next() {
        if ch == '$' {
            if chars.peek() == Some(&'$') {
                chars.next();
                push_ch(&mut out, '$')?;
                continue;
            }
            if let Some(idx) = chars.peek().and_then(|d| d.to_digit(10)) {
                chars.next();
                push_group_bounded(&mut out, haystack, m, idx as usize, max_bytes)?;
                continue;
            }
            push_ch(&mut out, '$')?;
        } else if ch == '\\' {
            match chars.next() {
                Some('n') => push_ch(&mut out, '\n')?,
                Some('r') => push_ch(&mut out, '\r')?,
                Some('t') => push_ch(&mut out, '\t')?,
                Some('\\') => push_ch(&mut out, '\\')?,
                Some('$') => push_ch(&mut out, '$')?,
                Some(d) if d.is_ascii_digit() => {
                    if let Some(idx) = d.to_digit(10) {
                        push_group_bounded(&mut out, haystack, m, idx as usize, max_bytes)?;
                    }
                }
                Some(other) => {
                    push_ch(&mut out, '\\')?;
                    push_ch(&mut out, other)?;
                }
                None => push_ch(&mut out, '\\')?,
            }
        } else {
            push_ch(&mut out, ch)?;
        }
    }
    Ok(out)
}

fn push_group_bounded(
    out: &mut String,
    haystack: &str,
    m: &RegexMatch,
    idx: usize,
    max_bytes: usize,
) -> Result<(), String> {
    if let Some(slice) = m
        .groups
        .get(idx)
        .copied()
        .flatten()
        .and_then(|(s, e)| haystack.get(s..e))
    {
        if out.len().saturating_add(slice.len()) > max_bytes {
            return Err("Replace All output exceeds the safety limit.".to_string());
        }
        out.push_str(slice);
    }
    Ok(())
}
