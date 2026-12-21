//! AI-agent output cleaner and pure-Rust zero-dependency JSON pretty-printer.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanReport {
    pub text: String,
    pub removed_zero_width: usize,
    pub stripped_trailing_ws: usize,
    pub removed_preamble: bool,
}

fn is_emoji_joinable(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1F000..=0x1FAFF
            | 0x2600..=0x27BF
            | 0x2300..=0x23FF
            | 0x2B00..=0x2BFF
            | 0xFE0F
            | 0x20E3
            | 0x203C
            | 0x2049
            | 0x2122
            | 0x2139
            | 0x2194..=0x21AA
            | 0x2934..=0x2935
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
            | 0x00A9
            | 0x00AE
    )
}

fn is_joining_script_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0600..=0x06FF
            | 0x0700..=0x077F
            | 0x08A0..=0x08FF
            | 0x0900..=0x0DFF
            | 0x1000..=0x109F
            | 0x1780..=0x17FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFE
    )
}

fn should_strip_zero_width(ch: char, prev: Option<char>, next: Option<char>) -> bool {
    match ch {
        '\u{200B}' | '\u{FEFF}' => true,
        '\u{200D}' => {
            let preserve = match (prev, next) {
                (Some(p), Some(n)) => {
                    (is_emoji_joinable(p) && is_emoji_joinable(n))
                        || (is_joining_script_char(p) && is_joining_script_char(n))
                }
                _ => false,
            };
            !preserve
        }
        '\u{200C}' => {
            let preserve = match (prev, next) {
                (Some(p), Some(n)) => is_joining_script_char(p) && is_joining_script_char(n),
                _ => false,
            };
            !preserve
        }
        _ => false,
    }
}

fn is_ai_preamble(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    let prefixes = [
        "sure! here",
        "sure, here",
        "certainly! here",
        "certainly, here",
        "of course! here",
        "here is the ",
        "here's the ",
        "below is the ",
    ];
    prefixes.iter().any(|p| lower.starts_with(p)) && lower.len() <= 160
}

/// Cleans common AI-agent paste artifacts: invisible zero-width characters, CRLF,
/// trailing whitespace, excessive blank lines (>2), and single-line chat preambles
/// immediately preceding a Markdown heading or fenced code block.
pub fn clean_ai_output(input: &str) -> CleanReport {
    let mut removed_zero_width = 0usize;
    let mut normalized = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut last_kept: Option<char> = None;
    while let Some(ch) = chars.next() {
        let next = chars.peek().copied();
        if should_strip_zero_width(ch, last_kept, next) {
            removed_zero_width += 1;
            continue;
        }
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            normalized.push('\n');
            last_kept = Some('\n');
        } else {
            normalized.push(ch);
            last_kept = Some(ch);
        }
    }

    let mut stripped_trailing_ws = 0usize;
    let mut lines: Vec<String> = Vec::new();
    let mut blank_run = 0usize;
    for raw_line in normalized.split('\n') {
        let trimmed_end = raw_line.trim_end_matches([' ', '\t']);
        stripped_trailing_ws += raw_line.len().saturating_sub(trimmed_end.len());
        if trimmed_end.is_empty() {
            blank_run += 1;
            if blank_run <= 2 {
                lines.push(String::new());
            }
        } else {
            blank_run = 0;
            lines.push(trimmed_end.to_owned());
        }
    }

    let mut removed_preamble = false;
    if let Some(first_non_empty) = lines.iter().position(|l| !l.trim().is_empty()) {
        if is_ai_preamble(&lines[first_non_empty]) {
            if let Some(next_non_empty) = lines
                .iter()
                .enumerate()
                .skip(first_non_empty + 1)
                .find(|(_, l)| !l.trim().is_empty())
                .map(|(i, _)| i)
            {
                let next_trimmed = lines[next_non_empty].trim_start();
                if next_trimmed.starts_with('#') || next_trimmed.starts_with("```") {
                    lines.drain(0..next_non_empty);
                    removed_preamble = true;
                }
            }
        }
    }

    CleanReport {
        text: lines.join("\n"),
        removed_zero_width,
        stripped_trailing_ws,
        removed_preamble,
    }
}

/// Pure-Rust zero-dependency JSON pretty-printer (2-space indent).
/// Returns `None` if the input is not a balanced JSON object or array.
pub fn format_json_pretty(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if !(trimmed.starts_with('{') && trimmed.ends_with('}')
        || trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        return None;
    }

    let mut out = String::with_capacity(trimmed.len() + trimmed.len() / 4);
    let mut stack: Vec<char> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = trimmed.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => {
                in_string = true;
                out.push('"');
            }
            '{' | '[' => {
                out.push(ch);
                let closing = if ch == '{' { '}' } else { ']' };
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                if chars.peek() == Some(&closing) {
                    chars.next();
                    out.push(closing);
                } else {
                    stack.push(closing);
                    out.push('\n');
                    push_indent(&mut out, stack.len());
                }
            }
            '}' | ']' => {
                let expected = stack.pop()?;
                if expected != ch {
                    return None;
                }
                out.push('\n');
                push_indent(&mut out, stack.len());
                out.push(ch);
            }
            ',' => {
                out.push(',');
                out.push('\n');
                push_indent(&mut out, stack.len());
            }
            ':' => {
                out.push_str(": ");
            }
            c if c.is_whitespace() => {}
            other => out.push(other),
        }
    }

    if in_string || !stack.is_empty() {
        return None;
    }
    Some(out)
}

/// Formats a concise status-bar confirmation after copying a fenced code block in Reader View.
pub fn format_copy_code_notice(code: &str, lang: &str) -> String {
    if code.is_empty() {
        return "Copied empty code block".to_owned();
    }
    let lines = code.lines().count().max(1);
    let unit = if lines == 1 { "line" } else { "lines" };
    let trimmed_lang = lang.trim();
    if trimmed_lang.is_empty() {
        format!("Copied code block ({lines} {unit})")
    } else {
        format!("Copied {trimmed_lang} code block ({lines} {unit})")
    }
}

/// Formats an accessible hover tooltip for a Reader View link, flagging CVE-2026-20841 blocks
/// before click and clamping long URLs safely on UTF-8 character boundaries.
pub fn format_reader_link_tooltip(url: &str) -> String {
    let trimmed = url.trim();
    if !crate::core::security::is_safe_link(trimmed) {
        return "Blocked untrusted link (CVE-2026-20841)".to_owned();
    }
    let prefix = if trimmed.starts_with('#') {
        "Jump to heading: "
    } else {
        "Open link: "
    };
    let max_url_chars = 110;
    if trimmed.chars().count() <= max_url_chars {
        format!("{prefix}{trimmed}")
    } else {
        let truncated: String = trimmed.chars().take(max_url_chars).collect();
        format!("{prefix}{truncated}…")
    }
}

/// Formats a hover tooltip for the Reader View fenced code block Copy pill.
pub fn format_copy_code_tooltip(lang: &str) -> String {
    let trimmed = lang.trim();
    if trimmed.is_empty() {
        return "Copy code block".to_owned();
    }
    let max_lang_chars = 24;
    if trimmed.chars().count() <= max_lang_chars {
        format!("Copy {trimmed} code block")
    } else {
        let truncated: String = trimmed.chars().take(max_lang_chars).collect();
        format!("Copy {truncated}… code block")
    }
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}
