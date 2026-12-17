//! Pure-Rust zero-dependency inline Markdown parser (CommonMark + GFM strikethrough,
//! reference links, autolinks, code spans, HTML entity decoding, and CVE-2026-20841 link safety).

use crate::core::reader::{push_text_with_autolinks, DocSpan, SpanStyle};
use crate::core::reader_md_tables::{
    try_autolink, try_footnote_ref, try_html_entity, unescape_url,
};
use crate::core::security::is_safe_link;

/// Normalizes a CommonMark link reference label (lowercase, collapsed ASCII whitespace).
pub(crate) fn normalize_ref_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_ws = true;
    for ch in raw.chars() {
        if ch.is_ascii_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_ws = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn lookup_link_def<'a>(defs: &'a [(String, String)], label: &str) -> Option<&'a str> {
    let key = normalize_ref_label(label);
    if key.is_empty() {
        return None;
    }
    defs.iter()
        .find(|(k, _)| k == &key)
        .map(|(_, url)| url.as_str())
}

/// Parses inline Markdown spans into `out`, coalescing adjacent identically-styled spans.
pub(crate) fn parse_inlines(
    input: &str,
    defs: &[(String, String)],
    base_style: &SpanStyle,
    out: &mut Vec<DocSpan>,
) {
    let mut raw_spans: Vec<DocSpan> = Vec::new();
    parse_inlines_inner(input, defs, base_style, &mut raw_spans, 0);
    coalesce_into(raw_spans, out);
}

fn push_plain(text: &str, style: &SpanStyle, out: &mut Vec<DocSpan>) {
    if text.is_empty() {
        return;
    }
    if style.link.is_some() || style.code {
        out.push(DocSpan {
            text: text.to_owned(),
            style: style.clone(),
        });
    } else {
        push_text_with_autolinks(out, text, style);
    }
}

fn flush_buf(buf: &mut String, style: &SpanStyle, out: &mut Vec<DocSpan>) {
    if !buf.is_empty() {
        let s = std::mem::take(buf);
        push_plain(&s, style, out);
    }
}

fn is_ascii_punct(b: u8) -> bool {
    matches!(b, b'!'..=b'/' | b':'..=b'@' | b'['..=b'`' | b'{'..=b'~')
}

fn parse_inlines_inner(
    input: &str,
    defs: &[(String, String)],
    style: &SpanStyle,
    out: &mut Vec<DocSpan>,
    depth: u8,
) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut buf = String::new();
    let mut budget = len.saturating_mul(8).max(4096);
    let mut no_closer: u16 = 0;

    while i < len {
        let b = bytes[i];
        // Hard/soft line breaks
        if b == b'\n' {
            let hard = buf.ends_with("  ");
            if hard {
                while buf.ends_with(' ') {
                    buf.pop();
                }
            }
            flush_buf(&mut buf, style, out);
            out.push(DocSpan {
                text: if hard {
                    "\n".to_owned()
                } else {
                    " ".to_owned()
                },
                style: style.clone(),
            });
            i += 1;
            continue;
        }
        // Backslash escape or hard break (`\\\n`)
        if b == b'\\' && i + 1 < len {
            let next = bytes[i + 1];
            if next == b'\n' {
                flush_buf(&mut buf, style, out);
                out.push(DocSpan {
                    text: "\n".to_owned(),
                    style: style.clone(),
                });
                i += 2;
                continue;
            }
            if is_ascii_punct(next) {
                buf.push(next as char);
                i += 2;
                continue;
            }
        }
        // Inline code span
        if b == b'`' {
            if let Some((code, next_i)) = try_code_span(input, i, &mut budget) {
                flush_buf(&mut buf, style, out);
                let mut code_style = style.clone();
                code_style.code = true;
                out.push(DocSpan {
                    text: code,
                    style: code_style,
                });
                i = next_i;
                continue;
            }
            // Unmatched backtick run: emit literally so we don't rescan each backtick
            let start = i;
            while i < len && bytes[i] == b'`' {
                i += 1;
            }
            buf.push_str(&input[start..i]);
            continue;
        }
        // GFM Footnote reference `[^id]`
        if b == b'[' && i + 1 < len && bytes[i + 1] == b'^' {
            if let Some((id, next_i)) = try_footnote_ref(input, i) {
                flush_buf(&mut buf, style, out);
                let mut fn_style = style.clone();
                fn_style.link_safe = true;
                fn_style.link = Some(format!("#fn-{id}"));
                out.push(DocSpan {
                    text: format!("[{id}]"),
                    style: fn_style,
                });
                i = next_i;
                continue;
            }
        }
        // Image `![alt](url)` or Link `[text](url)`
        if depth < 8 && (b == b'[' || (b == b'!' && i + 1 < len && bytes[i + 1] == b'[')) {
            let is_image = b == b'!';
            if let Some((label, url, next_i)) = try_link_or_image(input, i, defs, &mut budget) {
                flush_buf(&mut buf, style, out);
                let mut link_style = style.clone();
                link_style.link_safe = is_safe_link(&url);
                link_style.link = Some(url);
                if is_image {
                    let display = if label.trim().is_empty() {
                        "[img]".to_owned()
                    } else {
                        format!("[img: {}]", label.trim())
                    };
                    out.push(DocSpan {
                        text: display,
                        style: link_style,
                    });
                } else if !label.is_empty() {
                    parse_inlines_inner(label, defs, &link_style, out, depth + 1);
                }
                i = next_i;
                continue;
            }
        }
        // Autolink `<https://...>`, `<user@host>`, `<br>`, or `<!-- comment -->`
        if b == b'<' {
            if let Some((display, url, next_i)) = try_autolink(input, i) {
                flush_buf(&mut buf, style, out);
                let mut link_style = style.clone();
                link_style.link_safe = is_safe_link(&url);
                link_style.link = Some(url);
                out.push(DocSpan {
                    text: display,
                    style: link_style,
                });
                i = next_i;
                continue;
            }
            let rest = &input[i..];
            if rest.starts_with("<!--") {
                if let Some(end_rel) = rest.find("-->") {
                    i += end_rel + 3;
                    continue;
                }
            }
            let br_len = if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case("<br>") {
                Some(4)
            } else if rest.len() >= 5 && rest[..5].eq_ignore_ascii_case("<br/>") {
                Some(5)
            } else if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case("<br />") {
                Some(6)
            } else {
                None
            };
            if let Some(n) = br_len {
                flush_buf(&mut buf, style, out);
                out.push(DocSpan {
                    text: "\n".to_owned(),
                    style: style.clone(),
                });
                i += n;
                continue;
            }
        }
        // HTML entity `&amp;`, `&#123;`, `&#x1F600;`
        if b == b'&' {
            if let Some((decoded, next_i)) = try_html_entity(input, i) {
                buf.push_str(&decoded);
                i = next_i;
                continue;
            }
        }
        // Strikethrough `~~...~~`
        if depth < 8 && (no_closer & 1) == 0 && b == b'~' && i + 1 < len && bytes[i + 1] == b'~' {
            if let Some((inner, next_i)) =
                try_delimited(input, i, b"~~", false, &mut budget, &mut no_closer, 1)
            {
                flush_buf(&mut buf, style, out);
                let mut st = style.clone();
                st.strike = true;
                parse_inlines_inner(inner, defs, &st, out, depth + 1);
                i = next_i;
                continue;
            }
        }
        // Bold/Italic `*` or `_`
        if depth < 8 && (b == b'*' || b == b'_') {
            let intraword_guard = b == b'_';
            let bit_base: u16 = if b == b'*' { 1 << 1 } else { 1 << 4 };
            if i + 2 < len && bytes[i + 1] == b && bytes[i + 2] == b && (no_closer & bit_base) == 0
            {
                let delim = if b == b'*' { b"***" } else { b"___" };
                if let Some((inner, next_i)) = try_delimited(
                    input,
                    i,
                    delim,
                    intraword_guard,
                    &mut budget,
                    &mut no_closer,
                    bit_base,
                ) {
                    flush_buf(&mut buf, style, out);
                    let mut st = style.clone();
                    st.bold = true;
                    st.italic = true;
                    parse_inlines_inner(inner, defs, &st, out, depth + 1);
                    i = next_i;
                    continue;
                }
            }
            if i + 1 < len && bytes[i + 1] == b && (no_closer & (bit_base << 1)) == 0 {
                let delim = if b == b'*' { b"**" } else { b"__" };
                if let Some((inner, next_i)) = try_delimited(
                    input,
                    i,
                    delim,
                    intraword_guard,
                    &mut budget,
                    &mut no_closer,
                    bit_base << 1,
                ) {
                    flush_buf(&mut buf, style, out);
                    let mut st = style.clone();
                    st.bold = true;
                    parse_inlines_inner(inner, defs, &st, out, depth + 1);
                    i = next_i;
                    continue;
                }
            }
            if (no_closer & (bit_base << 2)) == 0 {
                let delim = if b == b'*' { b"*" } else { b"_" };
                if let Some((inner, next_i)) = try_delimited(
                    input,
                    i,
                    delim,
                    intraword_guard,
                    &mut budget,
                    &mut no_closer,
                    bit_base << 2,
                ) {
                    flush_buf(&mut buf, style, out);
                    let mut st = style.clone();
                    st.italic = true;
                    parse_inlines_inner(inner, defs, &st, out, depth + 1);
                    i = next_i;
                    continue;
                }
            }
        }

        let ch = input[i..].chars().next().unwrap_or(' ');
        buf.push(ch);
        i += ch.len_utf8();
    }

    flush_buf(&mut buf, style, out);
}

fn try_code_span(input: &str, start: usize, budget: &mut usize) -> Option<(String, usize)> {
    if *budget == 0 {
        return None;
    }
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut ticks = 0usize;
    while start + ticks < len && bytes[start + ticks] == b'`' {
        ticks += 1;
    }
    let content_start = start + ticks;
    let mut pos = content_start;
    while pos < len {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        if bytes[pos] == b'`' {
            let run_start = pos;
            while pos < len && bytes[pos] == b'`' {
                pos += 1;
            }
            if pos - run_start == ticks {
                let raw = &input[content_start..run_start];
                let normalized = raw.replace('\n', " ");
                let trimmed = if normalized.len() >= 2
                    && normalized.starts_with(' ')
                    && normalized.ends_with(' ')
                    && normalized.bytes().any(|c| c != b' ')
                {
                    normalized[1..normalized.len() - 1].to_owned()
                } else {
                    normalized
                };
                return Some((trimmed, pos));
            }
        } else {
            pos += 1;
        }
    }
    None
}

fn try_delimited<'a>(
    input: &'a str,
    start: usize,
    delim: &[u8],
    intraword_guard: bool,
    budget: &mut usize,
    no_closer: &mut u16,
    bit: u16,
) -> Option<(&'a str, usize)> {
    if *budget == 0 {
        return None;
    }
    let bytes = input.as_bytes();
    let dlen = delim.len();
    let len = bytes.len();
    if start + dlen * 2 >= len {
        return None;
    }
    if intraword_guard && start > 0 && bytes[start - 1].is_ascii_alphanumeric() {
        return None;
    }
    if bytes[start + dlen].is_ascii_whitespace() {
        return None;
    }
    let mut pos = start + dlen;
    while pos + dlen <= len {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        if bytes[pos] == b'\\' && pos + 1 < len {
            pos += 2;
            continue;
        }
        if bytes[pos] == b'`' {
            if let Some((_, next_i)) = try_code_span(input, pos, budget) {
                pos = next_i;
            } else {
                while pos < len && bytes[pos] == b'`' {
                    pos += 1;
                }
            }
            continue;
        }
        if &bytes[pos..pos + dlen] == delim
            && pos > start + dlen
            && !bytes[pos - 1].is_ascii_whitespace()
        {
            let after = pos + dlen;
            if intraword_guard && after < len && bytes[after].is_ascii_alphanumeric() {
                pos += 1;
                continue;
            }
            return Some((&input[start + dlen..pos], after));
        }
        pos += 1;
    }
    *no_closer |= bit;
    None
}

fn find_matching_bracket(input: &str, open_bracket: usize, budget: &mut usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;
    let mut pos = open_bracket;
    while pos < len {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        match bytes[pos] {
            b'\\' => pos += 2,
            b'`' => {
                if let Some((_, next_i)) = try_code_span(input, pos, budget) {
                    pos = next_i;
                } else {
                    while pos < len && bytes[pos] == b'`' {
                        pos += 1;
                    }
                }
            }
            b'[' => {
                depth += 1;
                pos += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(pos);
                }
                pos += 1;
            }
            _ => pos += 1,
        }
    }
    None
}

fn try_link_or_image<'a>(
    input: &'a str,
    start: usize,
    defs: &[(String, String)],
    budget: &mut usize,
) -> Option<(&'a str, String, usize)> {
    let bytes = input.as_bytes();
    let open_bracket = if bytes[start] == b'!' {
        start + 1
    } else {
        start
    };
    let close_bracket = find_matching_bracket(input, open_bracket, budget)?;
    let label = &input[open_bracket + 1..close_bracket];
    let after = close_bracket + 1;

    // Inline link: `[label](dest "optional title")`
    if after < bytes.len() && bytes[after] == b'(' {
        if let Some((url, next_i)) = parse_inline_dest(input, after) {
            return Some((label, url, next_i));
        }
    }
    // Reference link: `[label][ref]` or `[label][]`
    if after < bytes.len() && bytes[after] == b'[' {
        if let Some(ref_close) = find_matching_bracket(input, after, budget) {
            let ref_label = &input[after + 1..ref_close];
            let lookup = if ref_label.is_empty() {
                label
            } else {
                ref_label
            };
            if let Some(url) = lookup_link_def(defs, lookup) {
                return Some((label, url.to_owned(), ref_close + 1));
            }
        }
    }
    // Shortcut reference link: `[ref]`
    if let Some(url) = lookup_link_def(defs, label) {
        return Some((label, url.to_owned(), after));
    }
    None
}

fn parse_inline_dest(input: &str, open_paren: usize) -> Option<(String, usize)> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut pos = open_paren + 1;
    while pos < len && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if pos >= len {
        return None;
    }
    let url = if bytes[pos] == b'<' {
        let start = pos + 1;
        let mut end = start;
        while end < len && bytes[end] != b'>' && bytes[end] != b'\n' {
            end += 1;
        }
        if end >= len || bytes[end] != b'>' {
            return None;
        }
        pos = end + 1;
        input[start..end].to_owned()
    } else {
        let start = pos;
        let mut paren_depth = 0usize;
        while pos < len {
            match bytes[pos] {
                b'\\' if pos + 1 < len => pos += 2,
                b'(' => {
                    paren_depth += 1;
                    pos += 1;
                }
                b')' => {
                    if paren_depth == 0 {
                        break;
                    }
                    paren_depth -= 1;
                    pos += 1;
                }
                c if c.is_ascii_whitespace() => break,
                _ => pos += 1,
            }
        }
        unescape_url(&input[start..pos])
    };
    while pos < len && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    // Skip optional quoted title `"..."` or `'...'`
    if pos < len && (bytes[pos] == b'"' || bytes[pos] == b'\'') {
        let quote = bytes[pos];
        pos += 1;
        while pos < len && bytes[pos] != quote {
            if bytes[pos] == b'\\' && pos + 1 < len {
                pos += 2;
            } else {
                pos += 1;
            }
        }
        if pos >= len {
            return None;
        }
        pos += 1;
        while pos < len && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
    }
    if pos < len && bytes[pos] == b')' {
        Some((url, pos + 1))
    } else {
        None
    }
}

fn coalesce_into(spans: Vec<DocSpan>, out: &mut Vec<DocSpan>) {
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut().filter(|l| l.style == span.style) {
            last.text.push_str(&span.text);
        } else {
            out.push(span);
        }
    }
}
