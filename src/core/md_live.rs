//! Pure-Rust Typora-style live inline Markdown styling spans and smart Enter list/task/quote
//! continuation (#98 Slice 1 & Slice 4). Zero `unsafe` code, zero external crates, O(N) bounded scans.

use crate::core::code_assist::clamp_char_boundary;

/// Maximum buffer size (64 KiB) for synchronous live inline Markdown styling.
pub const MAX_LIVE_MD_BYTES: usize = 64 * 1024;
/// Maximum byte lookahead for a single inline Markdown span (guarantees O(N) worst-case scans).
pub const MAX_INLINE_SPAN_BYTES: usize = 512;

/// Semantic style kind for live inline Markdown rendering inside the editable buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MdLiveKind {
    Heading1,
    Heading2,
    Heading3,
    Heading4,
    Bold,
    Italic,
    Strike,
    InlineCode,
    LinkText,
    Quote,
    CodeFence,
    TaskDone,
    Marker,
    /// Concealed syntax marker on inactive lines (Typora live preview).
    HiddenMarker,
}

/// Byte-offset span `[start, end)` in UTF-8 LF-normalized Markdown text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MdLiveSpan {
    pub start: usize,
    pub end: usize,
    pub kind: MdLiveKind,
}

/// Smart Enter action for Typora-style Markdown list, task, and blockquote editing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdEnterAction {
    /// Insert `\n<prefix>` at the caret (e.g. `\n- `, `\n- [ ] `, `\n2. `, `\n> `).
    Insert(String),
    /// Clear an empty list/task/quote prefix of `usize` bytes before the caret to exit the list.
    ClearEmptyPrefix(usize),
}

/// Returns `true` when `path` has a Markdown filename extension (basename with non-empty stem).
pub fn is_markdown_path(path: Option<&str>) -> bool {
    let Some(p) = path else {
        return false;
    };
    let file = p.rsplit(['/', '\\']).next().unwrap_or(p);
    let Some((stem, ext)) = file.rsplit_once('.') else {
        return false;
    };
    if stem.is_empty() {
        return false;
    }
    ext.eq_ignore_ascii_case("md")
        || ext.eq_ignore_ascii_case("markdown")
        || ext.eq_ignore_ascii_case("mdown")
        || ext.eq_ignore_ascii_case("mkd")
        || ext.eq_ignore_ascii_case("mdx")
        || ext.eq_ignore_ascii_case("rmd")
}

/// Checks if `trimmed` begins a fenced code block (```` ``` ```` or `~~~`) and returns `(ch, len)`.
/// Per CommonMark §4.5, a backtick fence's info string cannot contain backticks.
pub(crate) fn parse_fence(trimmed: &str) -> Option<(u8, usize)> {
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    if count < 3 {
        return None;
    }
    if first == b'`' && trimmed[count..].contains('`') {
        return None;
    }
    Some((first, count))
}

/// Returns `true` if `trimmed` is a Markdown horizontal rule (`---`, `***`, `___`).
fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut ch: Option<u8> = None;
    let mut count = 0usize;
    for b in trimmed.bytes() {
        if b == b' ' || b == b'\t' {
            continue;
        }
        if !matches!(b, b'-' | b'*' | b'_') {
            return false;
        }
        if let Some(prev) = ch {
            if prev != b {
                return false;
            }
        } else {
            ch = Some(b);
        }
        count += 1;
    }
    count >= 3
}

/// Computes the inclusive byte span `[line_start, line_end]` covering every line
/// intersecting `[sel_start, sel_end]` in `text` (safe for reversed or out-of-bounds indices).
pub fn active_lines_byte_range(text: &str, sel_start: usize, sel_end: usize) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let (lo, hi) = if sel_start <= sel_end {
        (sel_start, sel_end)
    } else {
        (sel_end, sel_start)
    };
    let a = clamp_char_boundary(text, lo);
    let b = clamp_char_boundary(text, hi);
    let line_start = text[..a].rfind('\n').map_or(0, |p| p + 1);
    let line_end = text[b..].find('\n').map_or(text.len(), |rel| b + rel);
    (line_start, line_end)
}

/// Collects live inline Markdown spans for `text` (returns empty if `text.len() > MAX_LIVE_MD_BYTES`).
pub fn collect_markdown_live_spans(text: &str) -> Vec<MdLiveSpan> {
    collect_markdown_live_spans_focused(text, None)
}

/// Collects live inline Markdown spans with Typora-style focus-aware syntax hiding.
/// When `focus` is `Some((sel_start, sel_end))`, hideable markers (ATX `# `, inline `` ` ``,
/// `**`, `__`, `~~`, `*`, `_`, `[`, `![`, `](url)`) on lines outside the active selection
/// emit `MdLiveKind::HiddenMarker`, while structural block prefixes (`---`, `> `, `- `, `1. `)
/// and all markers on active lines remain visible (`MdLiveKind::Marker`).
pub fn collect_markdown_live_spans_focused(
    text: &str,
    focus: Option<(usize, usize)>,
) -> Vec<MdLiveSpan> {
    if text.is_empty() || text.len() > MAX_LIVE_MD_BYTES {
        return Vec::new();
    }
    let active = focus.map(|(s, e)| active_lines_byte_range(text, s, e));
    let mut spans = Vec::new();
    let mut in_fence: Option<(u8, usize)> = None;
    let mut offset = 0usize;

    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let line_len = line.len();
        let trimmed = line.trim_start_matches([' ', '\t']);

        if let Some((f_ch, f_len)) = in_fence {
            push_span(&mut spans, offset, offset + line_len, MdLiveKind::CodeFence);
            if let Some((c, n)) = parse_fence(trimmed) {
                if c == f_ch && n >= f_len && trimmed[n..].trim().is_empty() {
                    in_fence = None;
                }
            }
            offset += raw_line.len();
            continue;
        }

        if let Some(fence) = parse_fence(trimmed) {
            in_fence = Some(fence);
            push_span(&mut spans, offset, offset + line_len, MdLiveKind::CodeFence);
            offset += raw_line.len();
            continue;
        }

        if line_len > 0 {
            let conceal = match active {
                Some((as_, ae)) if !(offset <= ae && offset + line_len >= as_) => {
                    MdLiveKind::HiddenMarker
                }
                _ => MdLiveKind::Marker,
            };
            scan_line_spans(line, offset, conceal, &mut spans);
        }
        offset += raw_line.len();
    }
    spans
}

fn scan_line_spans(line: &str, base: usize, conceal: MdLiveKind, out: &mut Vec<MdLiveSpan>) {
    let indent = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let rest = &line[indent..];
    if rest.is_empty() {
        return;
    }
    let rest_base = base + indent;

    // 1. ATX Headings (# .. ###### )
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && rest.as_bytes().get(hashes) == Some(&b' ') {
        let marker_end = rest_base + hashes + 1;
        push_span(out, rest_base, marker_end, conceal);
        let kind = match hashes {
            1 => MdLiveKind::Heading1,
            2 => MdLiveKind::Heading2,
            3 => MdLiveKind::Heading3,
            _ => MdLiveKind::Heading4,
        };
        push_span(out, marker_end, base + line.len(), kind);
        scan_inline_spans(&rest[hashes + 1..], marker_end, conceal, out);
        return;
    }

    // 2. Horizontal rule (---, ***, ___) — structural, stays visible
    if is_horizontal_rule(rest) {
        push_span(out, rest_base, base + line.len(), MdLiveKind::Marker);
        return;
    }

    // 3. Blockquote (> ...) — structural prefix stays visible, inline markers conceal
    if rest.starts_with('>') {
        let mut q = 0usize;
        let rb = rest.as_bytes();
        while q < rb.len() && (rb[q] == b'>' || rb[q] == b' ') {
            q += 1;
            if rb[q - 1] == b' ' && rb.get(q) != Some(&b'>') {
                break;
            }
        }
        push_span(out, rest_base, rest_base + q, MdLiveKind::Marker);
        if q < rest.len() {
            push_span(out, rest_base + q, base + line.len(), MdLiveKind::Quote);
            scan_inline_spans(&rest[q..], rest_base + q, conceal, out);
        }
        return;
    }

    // 4. Unordered / Task list (- [ ] , - [x] , - , * , + )
    if let Some((prefix_len, is_done)) = match_unordered_or_task(rest) {
        push_span(out, rest_base, rest_base + prefix_len, MdLiveKind::Marker);
        if prefix_len < rest.len() {
            if is_done {
                push_span(
                    out,
                    rest_base + prefix_len,
                    base + line.len(),
                    MdLiveKind::TaskDone,
                );
            }
            scan_inline_spans(&rest[prefix_len..], rest_base + prefix_len, conceal, out);
        }
        return;
    }

    // 5. Ordered list (1. , 12) )
    if let Some((prefix_len, _, _)) = match_ordered_list(rest) {
        push_span(out, rest_base, rest_base + prefix_len, MdLiveKind::Marker);
        if prefix_len < rest.len() {
            scan_inline_spans(&rest[prefix_len..], rest_base + prefix_len, conceal, out);
        }
        return;
    }

    // 6. Plain paragraph line — scan inline formatting
    scan_inline_spans(rest, rest_base, conceal, out);
}

fn match_unordered_or_task(rest: &str) -> Option<(usize, bool)> {
    let b = rest.as_bytes();
    if b.len() < 2 || !matches!(b[0], b'-' | b'*' | b'+') || b[1] != b' ' {
        return None;
    }
    if b.len() >= 6
        && b[2] == b'['
        && matches!(b[3], b' ' | b'x' | b'X')
        && b[4] == b']'
        && b[5] == b' '
    {
        return Some((6, b[3] != b' '));
    }
    Some((2, false))
}

fn match_ordered_list(rest: &str) -> Option<(usize, u64, u8)> {
    let b = rest.as_bytes();
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 18 || digits + 2 > b.len() {
        return None;
    }
    let delim = b[digits];
    if (delim == b'.' || delim == b')') && b[digits + 1] == b' ' {
        let num = rest[..digits].parse::<u64>().ok()?;
        Some((digits + 2, num, delim))
    } else {
        None
    }
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn push_span(out: &mut Vec<MdLiveSpan>, start: usize, end: usize, kind: MdLiveKind) {
    if start < end {
        out.push(MdLiveSpan { start, end, kind });
    }
}

#[inline]
fn bounded_slice(s: &str, start: usize) -> &str {
    let end = clamp_char_boundary(s, start.saturating_add(MAX_INLINE_SPAN_BYTES).min(s.len()));
    &s[start..end]
}

fn scan_inline_spans(s: &str, base: usize, conceal: MdLiveKind, out: &mut Vec<MdLiveSpan>) {
    let b = s.as_bytes();
    let len = b.len();
    let mut i = 0usize;

    while i < len {
        // Inline code: `...`
        if b[i] == b'`' {
            if let Some(rel_end) = bounded_slice(s, i + 1).find('`') {
                if rel_end > 0 {
                    let close = i + 1 + rel_end;
                    push_span(out, base + i, base + i + 1, conceal);
                    push_span(out, base + i + 1, base + close, MdLiveKind::InlineCode);
                    push_span(out, base + close, base + close + 1, conceal);
                    i = close + 1;
                    continue;
                }
            }
        }

        // Link / Image: [text](url) or ![alt](path)
        if b[i] == b'[' || (b[i] == b'!' && i + 1 < len && b[i + 1] == b'[') {
            let open_br = if b[i] == b'!' { i + 1 } else { i };
            if let Some(rel_rb) = bounded_slice(s, open_br + 1).find(']') {
                let rb = open_br + 1 + rel_rb;
                if rb + 1 < len && b[rb + 1] == b'(' {
                    if let Some(rel_rp) = bounded_slice(s, rb + 2).find(')') {
                        let rp = rb + 2 + rel_rp;
                        push_span(out, base + i, base + open_br + 1, conceal);
                        push_span(out, base + open_br + 1, base + rb, MdLiveKind::LinkText);
                        push_span(out, base + rb, base + rp + 1, conceal);
                        i = rp + 1;
                        continue;
                    }
                }
            }
        }

        // Bold (**...** or __...__) and Strikethrough (~~...~~)
        if i + 2 < len
            && ((b[i] == b'*' && b[i + 1] == b'*')
                || (b[i] == b'~' && b[i + 1] == b'~')
                || (b[i] == b'_' && b[i + 1] == b'_' && (i == 0 || !is_word_byte(b[i - 1]))))
        {
            let delim = &s[i..i + 2];
            if let Some(rel_end) = bounded_slice(s, i + 2).find(delim) {
                let close = i + 2 + rel_end;
                let boundary_ok = b[i] != b'_' || close + 2 >= len || !is_word_byte(b[close + 2]);
                if rel_end > 0 && boundary_ok {
                    let kind = if b[i] == b'~' {
                        MdLiveKind::Strike
                    } else {
                        MdLiveKind::Bold
                    };
                    push_span(out, base + i, base + i + 2, conceal);
                    push_span(out, base + i + 2, base + close, kind);
                    push_span(out, base + close, base + close + 2, conceal);
                    i = close + 2;
                    continue;
                }
            }
        }

        // Italic (*...* or _..._)
        if (b[i] == b'*' && b.get(i + 1) != Some(&b'*') && b.get(i + 1) != Some(&b' '))
            || (b[i] == b'_'
                && b.get(i + 1) != Some(&b'_')
                && b.get(i + 1) != Some(&b' ')
                && (i == 0 || !is_word_byte(b[i - 1])))
        {
            let ch = b[i] as char;
            if let Some(rel_end) = bounded_slice(s, i + 1).find(ch) {
                let close = i + 1 + rel_end;
                let boundary_ok = b[i] != b'_' || close + 1 >= len || !is_word_byte(b[close + 1]);
                if rel_end > 0 && b[close - 1] != b' ' && boundary_ok {
                    push_span(out, base + i, base + i + 1, conceal);
                    push_span(out, base + i + 1, base + close, MdLiveKind::Italic);
                    push_span(out, base + close, base + close + 1, conceal);
                    i = close + 1;
                    continue;
                }
            }
        }

        i += s[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// Returns `true` if `cursor_byte` lies inside an open fenced code block.
pub(crate) fn is_inside_code_fence(text: &str, cursor_byte: usize) -> bool {
    let pos = clamp_char_boundary(text, cursor_byte);
    if pos > crate::core::md_table_edit::MAX_TABLE_EDIT_BYTES {
        return false;
    }
    let mut in_fence: Option<(u8, usize)> = None;
    let line_start = text[..pos].rfind('\n').map_or(0, |i| i + 1);
    for line in text[..line_start].lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        if let Some((f_ch, f_len)) = in_fence {
            if let Some((c, n)) = parse_fence(trimmed) {
                if c == f_ch && n >= f_len && trimmed[n..].trim().is_empty() {
                    in_fence = None;
                }
            }
        } else if let Some(fence) = parse_fence(trimmed) {
            in_fence = Some(fence);
        }
    }
    in_fence.is_some()
}

/// Computes Typora-style smart Enter continuation for Markdown lists, task checkboxes, and
/// blockquotes at `cursor_byte`. Returns `None` inside fenced code blocks or on plain lines.
pub fn compute_markdown_enter(text: &str, cursor_byte: usize) -> Option<MdEnterAction> {
    let pos = clamp_char_boundary(text, cursor_byte);
    if is_inside_code_fence(text, pos) {
        return None;
    }
    let line_start = text[..pos].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[pos..].find('\n').map_or(text.len(), |rel| pos + rel);
    let before = text[line_start..pos].trim_end_matches('\r');
    let after = text[pos..line_end].trim_end_matches('\r');

    let indent_len = before
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let indent = &before[..indent_len];
    let rest = &before[indent_len..];

    // 1. Task list (- [ ] , - [x] , * [ ] , + [ ] ) or unordered list (- , * , + )
    if let Some((prefix_len, _)) = match_unordered_or_task(rest) {
        let bullet = rest.as_bytes()[0] as char;
        let body_before = &rest[prefix_len..];
        if body_before.trim().is_empty() && after.trim().is_empty() {
            return Some(MdEnterAction::ClearEmptyPrefix(before.len()));
        }
        if prefix_len == 6 {
            return Some(MdEnterAction::Insert(format!("\n{indent}{bullet} [ ] ")));
        }
        return Some(MdEnterAction::Insert(format!("\n{indent}{bullet} ")));
    }

    // 2. Ordered list (1. , 2) )
    if let Some((prefix_len, num, delim)) = match_ordered_list(rest) {
        let body_before = &rest[prefix_len..];
        if body_before.trim().is_empty() && after.trim().is_empty() {
            return Some(MdEnterAction::ClearEmptyPrefix(before.len()));
        }
        let next = num.saturating_add(1);
        let d = delim as char;
        return Some(MdEnterAction::Insert(format!("\n{indent}{next}{d} ")));
    }

    // 3. Blockquote (> , > > )
    if rest.starts_with('>') {
        let mut q = 0usize;
        let rb = rest.as_bytes();
        while q < rb.len() && (rb[q] == b'>' || rb[q] == b' ') {
            q += 1;
            if rb[q - 1] == b' ' && rb.get(q) != Some(&b'>') {
                break;
            }
        }
        let body_before = &rest[q..];
        if body_before.trim().is_empty() && after.trim().is_empty() {
            return Some(MdEnterAction::ClearEmptyPrefix(before.len()));
        }
        let prefix = &rest[..q];
        let sep = if prefix.ends_with(' ') { "" } else { " " };
        return Some(MdEnterAction::Insert(format!("\n{indent}{prefix}{sep}")));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_98_markdown_path_detection() {
        assert!(is_markdown_path(Some("README.md")));
        assert!(is_markdown_path(Some("C:\\notes\\journal.MARKDOWN")));
        assert!(is_markdown_path(Some("/home/user/docs/spec.mdx")));
        assert!(!is_markdown_path(Some(".md")));
        assert!(!is_markdown_path(Some("foo.md/README")));
        assert!(!is_markdown_path(Some("main.rs")));
        assert!(!is_markdown_path(None));
    }

    #[test]
    fn issue_98_live_spans_headings_inline_fences_and_snake_case() {
        let doc = "# Title\n\
                   Use **bold**, *italic*, ~~old~~, `code_1`, and [docs](https://example.com).\n\
                   Keep snake_case_var untouched.\n\
                   - [x] Done task\n\
                   > Quoted *note*\n\
                   ```rust\n\
                   # not a heading\n\
                   ```\n";
        let spans = collect_markdown_live_spans(doc);
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::Heading1 && &doc[s.start..s.end] == "Title"));
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::Bold && &doc[s.start..s.end] == "bold"));
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::Italic && &doc[s.start..s.end] == "italic"));
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::Strike && &doc[s.start..s.end] == "old"));
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::InlineCode && &doc[s.start..s.end] == "code_1"));
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::LinkText && &doc[s.start..s.end] == "docs"));
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::TaskDone && &doc[s.start..s.end] == "Done task"));
        assert!(spans.iter().any(|s| s.kind == MdLiveKind::Quote));
        assert!(spans
            .iter()
            .any(|s| s.kind == MdLiveKind::CodeFence && &doc[s.start..s.end] == "# not a heading"));
        // snake_case_var must not produce an Italic span
        assert!(!spans
            .iter()
            .any(|s| s.kind == MdLiveKind::Italic && &doc[s.start..s.end] == "case"));
        // Size guard
        let huge = "# H\n".repeat((MAX_LIVE_MD_BYTES / 4) + 10);
        assert!(collect_markdown_live_spans(&huge).is_empty());
    }

    #[test]
    fn issue_98_smart_markdown_enter_continuation_and_exit() {
        assert_eq!(
            compute_markdown_enter("  - item", 8),
            Some(MdEnterAction::Insert("\n  - ".to_owned()))
        );
        assert_eq!(
            compute_markdown_enter("  - ", 4),
            Some(MdEnterAction::ClearEmptyPrefix(4))
        );
        assert_eq!(
            compute_markdown_enter("- [x] finished", 14),
            Some(MdEnterAction::Insert("\n- [ ] ".to_owned()))
        );
        assert_eq!(
            compute_markdown_enter("- [ ] ", 6),
            Some(MdEnterAction::ClearEmptyPrefix(6))
        );
        assert_eq!(
            compute_markdown_enter("  9. ninth", 10),
            Some(MdEnterAction::Insert("\n  10. ".to_owned()))
        );
        assert_eq!(
            compute_markdown_enter("> quote", 7),
            Some(MdEnterAction::Insert("\n> ".to_owned()))
        );
        assert_eq!(
            compute_markdown_enter("> ", 2),
            Some(MdEnterAction::ClearEmptyPrefix(2))
        );
        // Never triggers inside a fenced code block
        let fenced = "```md\n- item";
        assert_eq!(compute_markdown_enter(fenced, fenced.len()), None);
    }
}
