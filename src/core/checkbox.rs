//! Pure-Rust Markdown GFM task-list checkbox parser and line toggler (zero `unsafe`).
//!
//! Strictly matches GFM task-list prefixes (`- [ ]`, `* [x]`, `+ [X]`, `1. [ ]`, `1) [x]`,
//! with optional leading indentation and blockquote `>` prefixes) so inline `[ ]` / `[x]`
//! sequences inside task text or regular prose are never accidentally mutated.

/// Finds the byte offset of the `[` in a GFM task-list marker on `line` and whether it is
/// currently checked (`true` for `[x]`/`[X]`, `false` for `[ ]`).
pub fn find_task_marker(line: &str) -> Option<(usize, bool)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    // 1. Skip optional leading indentation and nested blockquote markers (`>`).
    loop {
        while i < len && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i < len && bytes[i] == b'>' {
            i += 1;
            continue;
        }
        break;
    }

    if i >= len {
        return None;
    }

    // 2. Parse unordered (`-`, `*`, `+`) or ordered (`123.`, `123)`) list marker.
    if matches!(bytes[i], b'-' | b'*' | b'+') {
        i += 1;
    } else if bytes[i].is_ascii_digit() {
        let digit_start = i;
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
        // CommonMark ordered list markers allow at most 9 digits followed by `.` or `)`.
        if i - digit_start > 9 || i >= len || !matches!(bytes[i], b'.' | b')') {
            return None;
        }
        i += 1;
    } else {
        return None;
    }

    // 3. Require at least one space or tab between list marker and `[ ]`.
    let ws_start = i;
    while i < len && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if i == ws_start || i + 3 > len {
        return None;
    }

    // 4. Match `[ ]`, `[x]`, or `[X]` followed by whitespace, `\r`, or end-of-line.
    if bytes[i] != b'[' || bytes[i + 2] != b']' {
        return None;
    }
    let checked = match bytes[i + 1] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };

    let after = i + 3;
    if after < len && !matches!(bytes[after], b' ' | b'\t' | b'\r') {
        return None;
    }

    Some((i, checked))
}

/// Toggles the GFM task checkbox (`[ ]` <-> `[x]`) on a 1-based line number in `markdown`.
/// Preserves existing `\r\n` or `\n` line endings and leaves all other lines untouched.
pub fn toggle_task_line(markdown: &str, line_1based: usize) -> Option<String> {
    if line_1based == 0 {
        return None;
    }

    let mut cur_line = 1usize;
    let mut line_start = 0usize;
    let bytes = markdown.as_bytes();

    while line_start <= bytes.len() {
        let line_end = bytes[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |rel| line_start + rel);

        if cur_line == line_1based {
            let line = &markdown[line_start..line_end];
            let (rel_bracket, checked) = find_task_marker(line)?;
            let abs_pos = line_start + rel_bracket;
            let replacement = if checked { "[ ]" } else { "[x]" };

            let mut out = String::with_capacity(markdown.len());
            out.push_str(&markdown[..abs_pos]);
            out.push_str(replacement);
            out.push_str(&markdown[abs_pos + 3..]);
            return Some(out);
        }

        if line_end == bytes.len() {
            break;
        }
        line_start = line_end + 1;
        cur_line += 1;
    }

    None
}
