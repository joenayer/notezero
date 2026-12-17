//! Deterministic Secret Shield: detects unambiguous API keys, tokens, JWTs,
//! PEM private keys, and credentialed URIs with zero external crates and zero
//! fuzzy heuristics. Supports screenshare-safe Reader masking and Copy Redacted.

use crate::core::reader::{DocBlock, DocSpan, Document, SpanStyle};
use crate::core::reader_structured::is_secret_key;

const MASK_DOTS: &str = "••••••••";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretMatch {
    pub start: usize,
    pub end: usize,
    pub kind: &'static str,
}

/// Masks a raw secret for screenshare-safe display:
/// `••••••••` + last 4 chars when length >= 10, otherwise `••••••••`.
pub fn mask_secret_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let count = trimmed.chars().count();
    if count >= 10 {
        let tail: String = trimmed.chars().skip(count - 4).collect();
        format!("{MASK_DOTS}{tail}")
    } else {
        MASK_DOTS.to_owned()
    }
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'=')
}

fn is_token_boundary_before(bytes: &[u8], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = bytes[idx - 1];
    !(prev.is_ascii_alphanumeric() || prev == b'_')
}

fn scan_token_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len() && is_token_byte(bytes[end]) {
        end += 1;
    }
    while end > start && matches!(bytes[end - 1], b'.' | b',' | b';') {
        end -= 1;
    }
    end
}

fn try_pem_private_key(input: &str, pos: usize) -> Option<SecretMatch> {
    let rest = &input[pos..];
    if !rest.starts_with("-----BEGIN ") {
        return None;
    }
    let header_end = rest.find("-----").and_then(|_| {
        let after_prefix = &rest[11..];
        after_prefix.find("-----").map(|i| 11 + i + 5)
    })?;
    let header = &rest[..header_end];
    if !header.contains("PRIVATE KEY") {
        return None;
    }
    if let Some(end_marker) = rest[header_end..].find("-----END ") {
        let after_end = &rest[header_end + end_marker + 9..];
        if let Some(close_rel) = after_end.find("-----") {
            let total = header_end + end_marker + 9 + close_rel + 5;
            return Some(SecretMatch {
                start: pos,
                end: pos + total,
                kind: "PRIVATE_KEY",
            });
        }
    }
    let line_end = rest.find('\n').unwrap_or(rest.len());
    Some(SecretMatch {
        start: pos,
        end: pos + line_end,
        kind: "PRIVATE_KEY",
    })
}

fn try_credentialed_uri(input: &str, pos: usize) -> Option<SecretMatch> {
    const SCHEMES: &[&str] = &[
        "postgres://",
        "postgresql://",
        "mysql://",
        "mongodb://",
        "mongodb+srv://",
        "redis://",
        "rediss://",
        "amqp://",
        "amqps://",
        "https://",
        "http://",
    ];
    let rest = &input[pos..];
    let scheme = SCHEMES.iter().find(|s| rest.starts_with(**s))?;
    let after = &rest[scheme.len()..];
    let stop = after
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
        .unwrap_or(after.len());
    let authority_and_path = &after[..stop];
    let slash_pos = authority_and_path
        .find('/')
        .unwrap_or(authority_and_path.len());
    let authority = &authority_and_path[..slash_pos];
    let at_pos = authority.rfind('@')?;
    let userinfo = &authority[..at_pos];
    let colon_pos = userinfo.find(':')?;
    let password = &userinfo[colon_pos + 1..];
    if password.len() < 4 {
        return None;
    }
    let pass_start = pos + scheme.len() + colon_pos + 1;
    let pass_end = pos + scheme.len() + at_pos;
    Some(SecretMatch {
        start: pass_start,
        end: pass_end,
        kind: "URI_PASSWORD",
    })
}

fn try_jwt(input: &str, pos: usize) -> Option<SecretMatch> {
    let bytes = input.as_bytes();
    if !is_token_boundary_before(bytes, pos) || !input[pos..].starts_with("eyJ") {
        return None;
    }
    let end = scan_token_end(bytes, pos);
    let cand = &input[pos..end];
    let mut parts = cand.split('.');
    let p1 = parts.next()?;
    let p2 = parts.next()?;
    let p3 = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if p1.len() >= 10 && p2.starts_with("eyJ") && p2.len() >= 10 && p3.len() >= 10 {
        return Some(SecretMatch {
            start: pos,
            end,
            kind: "JWT",
        });
    }
    None
}

fn try_prefixed_token(input: &str, pos: usize) -> Option<SecretMatch> {
    const PREFIXES: &[(&str, usize, &str)] = &[
        ("sk-proj-", 24, "API_KEY"),
        ("sk-ant-", 24, "API_KEY"),
        ("sk_live_", 20, "STRIPE_KEY"),
        ("rk_live_", 20, "STRIPE_KEY"),
        ("github_pat_", 24, "GITHUB_TOKEN"),
        ("ghp_", 20, "GITHUB_TOKEN"),
        ("gho_", 20, "GITHUB_TOKEN"),
        ("ghu_", 20, "GITHUB_TOKEN"),
        ("ghs_", 20, "GITHUB_TOKEN"),
        ("ghr_", 20, "GITHUB_TOKEN"),
        ("xoxb-", 20, "SLACK_TOKEN"),
        ("xoxp-", 20, "SLACK_TOKEN"),
        ("xoxa-", 20, "SLACK_TOKEN"),
        ("xoxr-", 20, "SLACK_TOKEN"),
        ("AIza", 35, "GOOGLE_API_KEY"),
        ("AKIA", 20, "AWS_KEY"),
        ("sk-", 24, "API_KEY"),
    ];
    let bytes = input.as_bytes();
    if !is_token_boundary_before(bytes, pos) {
        return None;
    }
    let rest = &input[pos..];
    for &(prefix, min_len, kind) in PREFIXES {
        if rest.starts_with(prefix) {
            let end = scan_token_end(bytes, pos);
            let len = end - pos;
            if len < min_len {
                continue;
            }
            if prefix == "AKIA" {
                let tail = &bytes[pos + 4..end];
                if tail.len() != 16
                    || !tail
                        .iter()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                {
                    continue;
                }
            }
            return Some(SecretMatch {
                start: pos,
                end,
                kind,
            });
        }
    }
    None
}

/// Scans `input` for deterministic, unambiguous secret patterns in a single linear pass.
pub fn find_secrets(input: &str) -> Vec<SecretMatch> {
    let mut matches = Vec::new();
    let bytes = input.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        let b = bytes[pos];
        let found = match b {
            b'-' => try_pem_private_key(input, pos),
            b'p' | b'm' | b'r' | b'a' | b'h' => {
                try_credentialed_uri(input, pos).or_else(|| try_prefixed_token(input, pos))
            }
            b'e' => try_jwt(input, pos),
            b's' | b'g' | b'x' | b'A' => try_prefixed_token(input, pos),
            _ => None,
        };
        if let Some(m) = found {
            let next_pos = m.end.max(pos + 1);
            matches.push(m);
            pos = next_pos;
        } else {
            pos += 1;
            while pos < bytes.len() && !input.is_char_boundary(pos) {
                pos += 1;
            }
        }
    }
    matches
}

/// Replaces every detected secret (including `.env`-style secret keys) with `[REDACTED:<KIND>]`
/// and returns `(redacted_text, redacted_count)` for safe Copy Redacted.
pub fn redact_text(input: &str) -> (String, usize) {
    let matches = find_secrets(input);
    let mut count = matches.len();
    let mut pass1 = String::with_capacity(input.len());
    let mut cursor = 0;
    for m in &matches {
        if m.start >= cursor && m.end <= input.len() {
            pass1.push_str(&input[cursor..m.start]);
            pass1.push_str("[REDACTED:");
            pass1.push_str(m.kind);
            pass1.push(']');
            cursor = m.end;
        }
    }
    pass1.push_str(&input[cursor..]);

    let mut out = String::with_capacity(pass1.len());
    for (idx, line) in pass1.split_inclusive('\n').enumerate() {
        let _ = idx;
        let trimmed = line.trim_start();
        let mut handled = false;
        if !trimmed.starts_with('#') && !trimmed.starts_with(';') {
            let stripped = trimmed
                .strip_prefix("export ")
                .or_else(|| trimmed.strip_prefix("export\t"))
                .unwrap_or(trimmed);
            if let Some(eq_rel) = stripped.find('=') {
                let key = stripped[..eq_rel].trim();
                let val_part = &stripped[eq_rel + 1..];
                let val_trimmed = val_part.trim_end_matches(['\r', '\n']).trim();
                if is_secret_key(key)
                    && !val_trimmed.is_empty()
                    && !val_trimmed.contains("[REDACTED:")
                {
                    let ending = if line.ends_with("\r\n") {
                        "\r\n"
                    } else if line.ends_with('\n') {
                        "\n"
                    } else {
                        ""
                    };
                    let eq_abs = line.len() - stripped.len() + eq_rel;
                    out.push_str(&line[..=eq_abs]);
                    out.push_str("[REDACTED:SECRET]");
                    out.push_str(ending);
                    count += 1;
                    handled = true;
                }
            }
        }
        if !handled {
            out.push_str(line);
        }
    }
    (out, count)
}

fn mask_spans_in_place(spans: &mut Vec<DocSpan>) {
    let mut out: Vec<DocSpan> = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        if span.style.secret_raw.is_some() {
            out.push(span);
            continue;
        }
        let found = find_secrets(&span.text);
        if found.is_empty() {
            out.push(span);
            continue;
        }
        let mut cursor = 0;
        for m in found {
            if m.start > cursor {
                out.push(DocSpan {
                    text: span.text[cursor..m.start].to_owned(),
                    style: span.style.clone(),
                });
            }
            let raw = span.text[m.start..m.end].to_owned();
            let mut sec_style: SpanStyle = span.style.clone();
            sec_style.code = true;
            sec_style.secret_raw = Some(raw.clone());
            out.push(DocSpan {
                text: mask_secret_display(&raw),
                style: sec_style,
            });
            cursor = m.end;
        }
        if cursor < span.text.len() {
            out.push(DocSpan {
                text: span.text[cursor..].to_owned(),
                style: span.style.clone(),
            });
        }
    }
    *spans = out;
}

fn apply_to_blocks(blocks: &mut [DocBlock]) {
    for block in blocks.iter_mut() {
        match block {
            DocBlock::Heading { spans, .. } | DocBlock::Paragraph { spans, .. } => {
                mask_spans_in_place(spans);
            }
            DocBlock::List { items } => {
                for item in items.iter_mut() {
                    mask_spans_in_place(&mut item.spans);
                }
            }
            DocBlock::Table { rows, .. } => {
                for row in rows.iter_mut() {
                    for cell in row.iter_mut() {
                        mask_spans_in_place(cell);
                    }
                }
            }
            DocBlock::BlockQuote { blocks: inner, .. } | DocBlock::Alert { blocks: inner, .. } => {
                apply_to_blocks(inner);
            }
            DocBlock::LogLine { text, .. } => {
                let found = find_secrets(text);
                if !found.is_empty() {
                    let mut masked = String::with_capacity(text.len());
                    let mut cursor = 0;
                    for m in found {
                        if m.start > cursor {
                            masked.push_str(&text[cursor..m.start]);
                        }
                        masked.push_str(&mask_secret_display(&text[m.start..m.end]));
                        cursor = m.end;
                    }
                    if cursor < text.len() {
                        masked.push_str(&text[cursor..]);
                    }
                    *text = masked;
                }
            }
            DocBlock::CodeBlock { .. }
            | DocBlock::ThematicBreak
            | DocBlock::Frontmatter { .. }
            | DocBlock::Badge { .. }
            | DocBlock::DiffLine { .. } => {}
        }
    }
}

/// Applies deterministic Secret Shield masking across a parsed `Document` when `mask_secrets` is true.
pub fn apply_secret_shield(doc: &mut Document, mask_secrets: bool) {
    if !mask_secrets {
        return;
    }
    apply_to_blocks(&mut doc.blocks);
}
