//! Pure-Rust zero-dependency inline Markdown parser (CommonMark + GFM strikethrough,
//! reference links, autolinks, code spans, HTML entity decoding, and CVE-2026-20841 link safety).

use crate::core::reader::{push_text_with_autolinks, DocSpan, SpanStyle};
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
            if let Some((code, next_i)) = try_code_span(input, i) {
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
        // Image `![alt](url)` or Link `[text](url)`
        if depth < 8 && (b == b'[' || (b == b'!' && i + 1 < len && bytes[i + 1] == b'[')) {
            if let Some((label, url, next_i)) = try_link_or_image(input, i, defs) {
                flush_buf(&mut buf, style, out);
                let mut link_style = style.clone();
                link_style.link_safe = is_safe_link(&url);
                link_style.link = Some(url);
                if label.is_empty() {
                    // Preserve empty-alt image/link without emitting blank span
                } else {
                    parse_inlines_inner(label, defs, &link_style, out, depth + 1);
                }
                i = next_i;
                continue;
            }
        }
        // Autolink `<https://...>` or `<user@host>`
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
        if depth < 8 && b == b'~' && i + 1 < len && bytes[i + 1] == b'~' {
            if let Some((inner, next_i)) = try_delimited(input, i, b"~~", false) {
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
            if i + 2 < len && bytes[i + 1] == b && bytes[i + 2] == b {
                let delim = if b == b'*' { b"***" } else { b"___" };
                if let Some((inner, next_i)) = try_delimited(input, i, delim, intraword_guard) {
                    flush_buf(&mut buf, style, out);
                    let mut st = style.clone();
                    st.bold = true;
                    st.italic = true;
                    parse_inlines_inner(inner, defs, &st, out, depth + 1);
                    i = next_i;
                    continue;
                }
            }
            if i + 1 < len && bytes[i + 1] == b {
                let delim = if b == b'*' { b"**" } else { b"__" };
                if let Some((inner, next_i)) = try_delimited(input, i, delim, intraword_guard) {
                    flush_buf(&mut buf, style, out);
                    let mut st = style.clone();
                    st.bold = true;
                    parse_inlines_inner(inner, defs, &st, out, depth + 1);
                    i = next_i;
                    continue;
                }
            }
            let delim = if b == b'*' { b"*" } else { b"_" };
            if let Some((inner, next_i)) = try_delimited(input, i, delim, intraword_guard) {
                flush_buf(&mut buf, style, out);
                let mut st = style.clone();
                st.italic = true;
                parse_inlines_inner(inner, defs, &st, out, depth + 1);
                i = next_i;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap_or(' ');
        buf.push(ch);
        i += ch.len_utf8();
    }

    flush_buf(&mut buf, style, out);
}

fn try_code_span(input: &str, start: usize) -> Option<(String, usize)> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut ticks = 0usize;
    while start + ticks < len && bytes[start + ticks] == b'`' {
        ticks += 1;
    }
    let content_start = start + ticks;
    let mut pos = content_start;
    while pos < len {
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
) -> Option<(&'a str, usize)> {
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
        if bytes[pos] == b'\\' && pos + 1 < len {
            pos += 2;
            continue;
        }
        if bytes[pos] == b'`' {
            if let Some((_, next_i)) = try_code_span(input, pos) {
                pos = next_i;
                continue;
            }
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
    None
}

fn find_matching_bracket(input: &str, open_bracket: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;
    let mut pos = open_bracket;
    while pos < len {
        match bytes[pos] {
            b'\\' => pos += 2,
            b'`' => {
                if let Some((_, next_i)) = try_code_span(input, pos) {
                    pos = next_i;
                } else {
                    pos += 1;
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
) -> Option<(&'a str, String, usize)> {
    let bytes = input.as_bytes();
    let open_bracket = if bytes[start] == b'!' {
        start + 1
    } else {
        start
    };
    let close_bracket = find_matching_bracket(input, open_bracket)?;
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
        if let Some(ref_close) = find_matching_bracket(input, after) {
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

fn unescape_url(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && is_ascii_punct(bytes[i + 1]) {
            out.push(bytes[i + 1] as char);
            i += 2;
        } else {
            let ch = raw[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn try_autolink(input: &str, start: usize) -> Option<(String, String, usize)> {
    let rest = &input[start + 1..];
    let end = rest.find('>')?;
    let inner = &rest[..end];
    if inner.is_empty() || inner.bytes().any(|b| b.is_ascii_whitespace() || b == b'<') {
        return None;
    }
    if let Some(colon) = inner.find(':') {
        let scheme = &inner[..colon];
        if scheme.len() >= 2
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return Some((inner.to_owned(), inner.to_owned(), start + 1 + end + 1));
        }
    }
    if inner.contains('@') && inner.contains('.') && !inner.starts_with('@') {
        let mut mailto = String::with_capacity(7 + inner.len());
        mailto.push_str("mailto:");
        mailto.push_str(inner);
        return Some((inner.to_owned(), mailto, start + 1 + end + 1));
    }
    None
}

fn try_html_entity(input: &str, start: usize) -> Option<(String, usize)> {
    let rest = &input[start + 1..];
    let semi = rest.find(';')?;
    if semi == 0 || semi > 12 {
        return None;
    }
    let name = &rest[..semi];
    let next = start + 1 + semi + 1;
    if let Some(num_str) = name.strip_prefix('#') {
        let code = if let Some(hex) = num_str
            .strip_prefix('x')
            .or_else(|| num_str.strip_prefix('X'))
        {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num_str.parse::<u32>().ok()?
        };
        let ch = if code == 0 {
            '\u{FFFD}'
        } else {
            char::from_u32(code).unwrap_or('\u{FFFD}')
        };
        return Some((ch.to_string(), next));
    }
    let decoded = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{00A0}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "copy" => "\u{00A9}",
        "reg" => "\u{00AE}",
        "trade" => "\u{2122}",
        "hellip" => "\u{2026}",
        "bull" => "\u{2022}",
        "rarr" => "\u{2192}",
        "larr" => "\u{2190}",
        _ => return None,
    };
    Some((decoded.to_owned(), next))
}

fn coalesce_into(spans: Vec<DocSpan>, out: &mut Vec<DocSpan>) {
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.style == span.style {
                last.text.push_str(&span.text);
                continue;
            }
        }
        out.push(span);
    }
}
