//! Unicode-safe text search & replace with Match Case, Wrap Around, Whole Word,
//! match counting, and infinite-loop-free Replace All.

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

fn satisfies_whole_word(haystack: &str, start: usize, end: usize) -> bool {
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

    // Unicode-safe case-insensitive matching preserving original byte boundaries.
    let needle_chars: Vec<String> = needle
        .chars()
        .map(|c| c.to_lowercase().to_string())
        .collect();
    let hay_chars: Vec<(usize, usize, String)> = haystack
        .char_indices()
        .map(|(idx, ch)| (idx, idx + ch.len_utf8(), ch.to_lowercase().to_string()))
        .collect();

    if needle_chars.len() > hay_chars.len() {
        return matches;
    }

    let mut i = 0;
    let limit = hay_chars.len() - needle_chars.len();
    while i <= limit {
        let mut matched = true;
        for (j, nc) in needle_chars.iter().enumerate() {
            if hay_chars[i + j].2 != *nc {
                matched = false;
                break;
            }
        }
        if matched {
            let start = hay_chars[i].0;
            let end = hay_chars[i + needle_chars.len() - 1].1;
            if !opts.whole_word || satisfies_whole_word(haystack, start, end) {
                matches.push(MatchSpan { start, end });
                i += needle_chars.len();
                continue;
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
    let all = find_all(haystack, needle, opts);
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

/// Finds the previous match strictly before `from_byte` (wrapping to end if `opts.wrap_around` is true).
pub fn find_prev(
    haystack: &str,
    needle: &str,
    from_byte: usize,
    opts: SearchOptions,
) -> Option<MatchSpan> {
    let all = find_all(haystack, needle, opts);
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

/// Returns `(current_1based_index, total_count)` for the active cursor byte position.
pub fn match_summary(
    haystack: &str,
    needle: &str,
    cursor_byte: usize,
    opts: SearchOptions,
) -> (usize, usize) {
    let all = find_all(haystack, needle, opts);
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

/// Replaces all non-overlapping matches of `needle` with `replacement`.
/// Guaranteed to terminate cleanly even when `replacement` contains `needle` or `needle` is empty.
pub fn replace_all(
    haystack: &str,
    needle: &str,
    replacement: &str,
    opts: SearchOptions,
) -> (String, usize) {
    let matches = find_all(haystack, needle, opts);
    if matches.is_empty() {
        return (haystack.to_owned(), 0);
    }
    let mut out = String::with_capacity(haystack.len());
    let mut last = 0;
    for m in &matches {
        out.push_str(&haystack[last..m.start]);
        out.push_str(replacement);
        last = m.end;
    }
    out.push_str(&haystack[last..]);
    (out, matches.len())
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
