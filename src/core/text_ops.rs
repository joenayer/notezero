//! Pure-Rust line operations, case conversions, and Markdown formatting transforms
//! for Notepad++ and Typora parity (zero `unsafe`, zero panics).

/// Result of an in-buffer text transformation with updated UTF-8 byte selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEditResult {
    pub text: String,
    pub sel_start: usize,
    pub sel_end: usize,
    pub changed: bool,
}

/// Case-conversion modes (`Edit -> Convert Case`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextCase {
    Upper,
    Lower,
    Title,
}

fn clamp_range(text: &str, sel_start: usize, sel_end: usize) -> (usize, usize) {
    let mut a = sel_start.min(sel_end).min(text.len());
    let mut b = sel_start.max(sel_end).min(text.len());
    while a > 0 && !text.is_char_boundary(a) {
        a -= 1;
    }
    while b < text.len() && !text.is_char_boundary(b) {
        b += 1;
    }
    (a, b)
}

/// Returns `(block_start, block_end)` covering complete lines touched by `[a..b]`.
/// `block_end` excludes any trailing `'\n'` of the last covered line.
fn line_block_bounds(text: &str, a: usize, b: usize) -> (usize, usize) {
    let block_start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let effective_b = if b > a && text.as_bytes().get(b.saturating_sub(1)) == Some(&b'\n') {
        b - 1
    } else {
        b
    };
    let search_from = effective_b.max(block_start);
    let block_end = text[search_from..]
        .find('\n')
        .map_or(text.len(), |rel| search_from + rel);
    (block_start, block_end)
}

/// Duplicates the selected text (`Ctrl+D`), or the current line if selection is empty.
pub fn duplicate_line_or_selection(text: &str, sel_start: usize, sel_end: usize) -> TextEditResult {
    let (a, b) = clamp_range(text, sel_start, sel_end);
    if a < b {
        let slice = &text[a..b];
        let mut out = String::with_capacity(text.len() + slice.len());
        out.push_str(&text[..b]);
        out.push_str(slice);
        out.push_str(&text[b..]);
        return TextEditResult {
            text: out,
            sel_start: b,
            sel_end: b + slice.len(),
            changed: true,
        };
    }

    let (line_start, line_end) = line_block_bounds(text, a, a);
    let line = &text[line_start..line_end];
    let col = a - line_start;
    let mut out = String::with_capacity(text.len() + line.len() + 1);
    out.push_str(&text[..line_end]);
    out.push('\n');
    let new_line_start = out.len();
    out.push_str(line);
    out.push_str(&text[line_end..]);
    let new_cursor = new_line_start + col.min(line.len());
    TextEditResult {
        text: out,
        sel_start: new_cursor,
        sel_end: new_cursor,
        changed: true,
    }
}

/// Moves the selected line(s) (or current line) one line up (`Ctrl+Shift+Up`).
pub fn move_lines_up(text: &str, sel_start: usize, sel_end: usize) -> TextEditResult {
    let (a, b) = clamp_range(text, sel_start, sel_end);
    let (block_start, block_end) = line_block_bounds(text, a, b);
    if block_start == 0 {
        return TextEditResult {
            text: text.to_owned(),
            sel_start: a,
            sel_end: b,
            changed: false,
        };
    }
    let prev_nl = block_start - 1;
    let prev_start = text[..prev_nl].rfind('\n').map_or(0, |i| i + 1);
    let prev_line = &text[prev_start..prev_nl];
    let cur_block = &text[block_start..block_end];

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..prev_start]);
    out.push_str(cur_block);
    out.push('\n');
    out.push_str(prev_line);
    out.push_str(&text[block_end..]);

    let shift = prev_line.len() + 1;
    TextEditResult {
        text: out,
        sel_start: a.saturating_sub(shift),
        sel_end: b.saturating_sub(shift),
        changed: true,
    }
}

/// Moves the selected line(s) (or current line) one line down (`Ctrl+Shift+Down`).
pub fn move_lines_down(text: &str, sel_start: usize, sel_end: usize) -> TextEditResult {
    let (a, b) = clamp_range(text, sel_start, sel_end);
    let (block_start, block_end) = line_block_bounds(text, a, b);
    if block_end >= text.len() {
        return TextEditResult {
            text: text.to_owned(),
            sel_start: a,
            sel_end: b,
            changed: false,
        };
    }
    let next_start = block_end + 1;
    let next_end = text[next_start..]
        .find('\n')
        .map_or(text.len(), |rel| next_start + rel);
    let next_line = &text[next_start..next_end];
    let cur_block = &text[block_start..block_end];

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..block_start]);
    out.push_str(next_line);
    out.push('\n');
    out.push_str(cur_block);
    out.push_str(&text[next_end..]);

    let shift = next_line.len() + 1;
    TextEditResult {
        text: out,
        sel_start: a + shift,
        sel_end: b + shift,
        changed: true,
    }
}

fn target_line_range(text: &str, sel_start: usize, sel_end: usize) -> (usize, usize) {
    let (a, b) = clamp_range(text, sel_start, sel_end);
    if a == b {
        let end = if text.ends_with('\n') {
            text.len() - 1
        } else {
            text.len()
        };
        (0, end)
    } else {
        line_block_bounds(text, a, b)
    }
}

/// Sorts lines in the selection (or entire document if selection is empty).
pub fn sort_lines(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    descending: bool,
) -> TextEditResult {
    if text.is_empty() {
        return TextEditResult {
            text: String::new(),
            sel_start: 0,
            sel_end: 0,
            changed: false,
        };
    }
    let (start, end) = target_line_range(text, sel_start, sel_end);
    let slice = &text[start..end];
    let mut lines: Vec<&str> = slice.split('\n').collect();
    if lines.len() <= 1 {
        return TextEditResult {
            text: text.to_owned(),
            sel_start: start,
            sel_end: end,
            changed: false,
        };
    }
    crate::core::compact_sort_by(&mut lines, |a, b| a.cmp(b));
    if descending {
        lines.reverse();
    }
    let joined = lines.join("\n");
    let changed = joined != slice;
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    out.push_str(&joined);
    out.push_str(&text[end..]);
    let new_end = start + joined.len();
    TextEditResult {
        text: out,
        sel_start: start,
        sel_end: new_end,
        changed,
    }
}

/// Removes duplicate lines (preserving first occurrence) in selection or full document.
/// Returns `(result, removed_count)`.
pub fn remove_duplicate_lines(
    text: &str,
    sel_start: usize,
    sel_end: usize,
) -> (TextEditResult, usize) {
    if text.is_empty() {
        return (
            TextEditResult {
                text: String::new(),
                sel_start: 0,
                sel_end: 0,
                changed: false,
            },
            0,
        );
    }
    let (start, end) = target_line_range(text, sel_start, sel_end);
    let slice = &text[start..end];
    let mut indexed: Vec<(usize, &str)> = slice.split('\n').enumerate().collect();
    let total = indexed.len();
    crate::core::compact_sort_by(&mut indexed, |a, b| {
        a.1.cmp(b.1).then_with(|| a.0.cmp(&b.0))
    });
    let mut unique: Vec<(usize, &str)> = Vec::with_capacity(total);
    for (idx, line) in indexed {
        if unique.last().is_none_or(|prev| prev.1 != line) {
            unique.push((idx, line));
        }
    }
    let removed = total.saturating_sub(unique.len());
    crate::core::compact_sort_by(&mut unique, |a, b| a.0.cmp(&b.0));
    let mut joined = String::with_capacity(slice.len());
    for (pos, (_, line)) in unique.into_iter().enumerate() {
        if pos > 0 {
            joined.push('\n');
        }
        joined.push_str(line);
    }
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    out.push_str(&joined);
    out.push_str(&text[end..]);
    let new_end = start + joined.len();
    (
        TextEditResult {
            text: out,
            sel_start: start,
            sel_end: new_end,
            changed: removed > 0,
        },
        removed,
    )
}

/// Removes blank / whitespace-only lines in selection or full document.
pub fn remove_empty_lines(text: &str, sel_start: usize, sel_end: usize) -> (TextEditResult, usize) {
    if text.is_empty() {
        return (
            TextEditResult {
                text: String::new(),
                sel_start: 0,
                sel_end: 0,
                changed: false,
            },
            0,
        );
    }
    let (start, end) = target_line_range(text, sel_start, sel_end);
    let slice = &text[start..end];
    let mut kept = Vec::new();
    let mut removed = 0usize;
    for line in slice.split('\n') {
        if line.trim().is_empty() {
            removed += 1;
        } else {
            kept.push(line);
        }
    }
    let joined = kept.join("\n");
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    out.push_str(&joined);
    out.push_str(&text[end..]);
    let new_end = start + joined.len();
    (
        TextEditResult {
            text: out,
            sel_start: start,
            sel_end: new_end,
            changed: removed > 0,
        },
        removed,
    )
}

/// Strips trailing spaces and tabs from every line, returning `(updated, lines_trimmed)`.
pub fn trim_trailing_whitespace(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut trimmed_lines = 0usize;
    let mut first = true;
    for line in text.split('\n') {
        if !first {
            out.push('\n');
        }
        first = false;
        let trimmed = line.trim_end_matches([' ', '\t']);
        if trimmed.len() != line.len() {
            trimmed_lines += 1;
        }
        out.push_str(trimmed);
    }
    (out, trimmed_lines)
}

fn to_title_case(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut at_word_start = true;
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            if at_word_start {
                for uc in ch.to_uppercase() {
                    out.push(uc);
                }
                at_word_start = false;
            } else {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        } else {
            out.push(ch);
            at_word_start = true;
        }
    }
    out
}

/// Converts case of the selection (or entire document if selection is empty).
pub fn convert_case(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    mode: TextCase,
) -> TextEditResult {
    let (a, b) = clamp_range(text, sel_start, sel_end);
    let (start, end) = if a < b { (a, b) } else { (0, text.len()) };
    let slice = &text[start..end];
    let converted = match mode {
        TextCase::Upper => slice.chars().flat_map(char::to_uppercase).collect(),
        TextCase::Lower => slice.chars().flat_map(char::to_lowercase).collect(),
        TextCase::Title => to_title_case(slice),
    };
    let changed = converted != slice;
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    out.push_str(&converted);
    out.push_str(&text[end..]);
    let new_end = start + converted.len();
    TextEditResult {
        text: out,
        sel_start: if a < b { start } else { a.min(new_end) },
        sel_end: if a < b { new_end } else { a.min(new_end) },
        changed,
    }
}

/// Wraps or unwraps (toggles) Markdown inline formatting markers (`**`, `*`, `` ` ``)
/// around the active selection, matching Typora's `Ctrl+B` / `Ctrl+I` / code shortcut UX.
pub fn wrap_markdown(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    prefix: &str,
    suffix: &str,
) -> TextEditResult {
    let (a, b) = clamp_range(text, sel_start, sel_end);
    let slice = &text[a..b];

    // Toggle off if the selection itself includes the surrounding markers.
    if slice.len() >= prefix.len() + suffix.len()
        && slice.starts_with(prefix)
        && slice.ends_with(suffix)
    {
        let inner = &slice[prefix.len()..slice.len() - suffix.len()];
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..a]);
        out.push_str(inner);
        out.push_str(&text[b..]);
        return TextEditResult {
            text: out,
            sel_start: a,
            sel_end: a + inner.len(),
            changed: true,
        };
    }

    // Toggle off if the markers sit immediately outside the selection.
    if a >= prefix.len()
        && b + suffix.len() <= text.len()
        && text[..a].ends_with(prefix)
        && text[b..].starts_with(suffix)
    {
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..a - prefix.len()]);
        out.push_str(slice);
        out.push_str(&text[b + suffix.len()..]);
        return TextEditResult {
            text: out,
            sel_start: a - prefix.len(),
            sel_end: b - prefix.len(),
            changed: true,
        };
    }

    let mut out = String::with_capacity(text.len() + prefix.len() + suffix.len());
    out.push_str(&text[..a]);
    out.push_str(prefix);
    out.push_str(slice);
    out.push_str(suffix);
    out.push_str(&text[b..]);
    let new_start = a + prefix.len();
    let new_end = new_start + slice.len();
    TextEditResult {
        text: out,
        sel_start: new_start,
        sel_end: new_end,
        changed: true,
    }
}
