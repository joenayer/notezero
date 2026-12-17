//! Typora-parity Focus Mode (`F8`) and Typewriter Mode (`F9`) core geometry.
//!
//! Computes Markdown-aware active block boundaries (prose paragraphs, ATX headings,
//! fenced code blocks, blockquotes) and vertical centering scroll deltas for both
//! Source (`EDIT`) and Reader (`ReaderView`) surfaces.

/// 0-based inclusive logical line span of the currently focused block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveBlockRange {
    pub start_line: usize,
    pub end_line: usize,
}

/// Detects the Markdown/prose block containing `cursor_line` (0-based).
///
/// - Fenced code blocks (` ``` ` / `~~~`) stay lit as a single unit even across blank lines.
/// - ATX headings (`# ...`) focus their heading line.
/// - Contiguous blockquotes (`> ...`) focus the quote block.
/// - Prose paragraphs are bounded by blank lines.
pub fn active_paragraph_range(text: &str, cursor_line: usize) -> ActiveBlockRange {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.is_empty() {
        return ActiveBlockRange {
            start_line: 0,
            end_line: 0,
        };
    }
    let target = cursor_line.min(lines.len().saturating_sub(1));

    // Pass 1: Check if `target` lies inside a fenced code block (``` or ~~~).
    let mut in_fence: Option<(char, usize, usize)> = None;
    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim_start();
        if let Some((fence_ch, fence_len, open_line)) = in_fence {
            let close_count = trimmed.chars().take_while(|&c| c == fence_ch).count();
            if close_count >= fence_len && trimmed[close_count..].trim().is_empty() {
                if target >= open_line && target <= idx {
                    return ActiveBlockRange {
                        start_line: open_line,
                        end_line: idx,
                    };
                }
                in_fence = None;
            }
        } else if let Some((ch, len)) = parse_fence_open(trimmed) {
            in_fence = Some((ch, len, idx));
        }
    }
    if let Some((_, _, open_line)) = in_fence {
        if target >= open_line {
            return ActiveBlockRange {
                start_line: open_line,
                end_line: lines.len().saturating_sub(1),
            };
        }
    }

    let cur = lines[target].trim();
    if cur.is_empty() {
        return ActiveBlockRange {
            start_line: target,
            end_line: target,
        };
    }
    if cur.starts_with('#') {
        return ActiveBlockRange {
            start_line: target,
            end_line: target,
        };
    }
    if cur.starts_with('>') {
        let mut start = target;
        while start > 0 && lines[start - 1].trim_start().starts_with('>') {
            start -= 1;
        }
        let mut end = target;
        while end + 1 < lines.len() && lines[end + 1].trim_start().starts_with('>') {
            end += 1;
        }
        return ActiveBlockRange {
            start_line: start,
            end_line: end,
        };
    }

    // Standard prose paragraph bounded by blank lines, headings, or fences.
    let mut start = target;
    while start > 0 && is_prose_continuation(lines[start - 1]) {
        start -= 1;
    }
    let mut end = target;
    while end + 1 < lines.len() && is_prose_continuation(lines[end + 1]) {
        end += 1;
    }
    ActiveBlockRange {
        start_line: start,
        end_line: end,
    }
}

fn parse_fence_open(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

fn is_prose_continuation(raw: &str) -> bool {
    let t = raw.trim();
    !t.is_empty() && !t.starts_with('#') && !t.starts_with('>') && parse_fence_open(t).is_none()
}

/// Computes the vertical line delta for `EM_LINESCROLL` to center `caret_line`
/// at ~50% of `visible_lines`, clamping `target_first` to `0` at top-of-file.
pub fn typewriter_scroll_delta(
    caret_line: usize,
    first_visible_line: usize,
    visible_lines: usize,
) -> isize {
    if visible_lines <= 1 {
        return 0;
    }
    let half = visible_lines / 2;
    let target_first = caret_line.saturating_sub(half);
    (target_first as isize) - (first_visible_line as isize)
}

/// Computes centered `scroll_y` for `ReaderView` Typewriter Mode.
pub fn reader_typewriter_scroll_y(block_center_y: i32, viewport_h: i32, max_scroll: i32) -> i32 {
    let target = block_center_y - viewport_h / 2;
    target.clamp(0, max_scroll.max(0))
}

/// Maps a 1-based editor cursor line to the active `ReaderView` block index given
/// ascending 1-based block starting line numbers.
pub fn active_reader_block_for_line(
    block_line_starts: &[usize],
    cursor_line_1based: usize,
) -> Option<usize> {
    if block_line_starts.is_empty() {
        return None;
    }
    match block_line_starts.binary_search(&cursor_line_1based) {
        Ok(i) => Some(i),
        Err(0) => Some(0),
        Err(i) => Some(i - 1),
    }
}
