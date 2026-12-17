//! Structured auto-reader parsers for Env/INI/Properties config files (`EnvConfig`)
//! and XML/SVG/HTML/Plist/Csproj markup files (`XmlMarkup`).

use crate::core::reader::{Align, DocBlock, DocFormat, DocSpan, Document, SpanStyle};
pub use crate::core::reader_xml::parse_xml_markup_doc;

const SECRET_KEY_PATTERNS: &[&str] = &[
    "SECRET",
    "TOKEN",
    "PASSWORD",
    "PASSWD",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
    "AUTH",
    "CREDENTIAL",
    "DATABASE_URL",
];

const MASK_DOTS: &str = "••••••••";

/// Returns `true` when an environment/config key name matches known secret/credential patterns.
pub fn is_secret_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return false;
    }
    SECRET_KEY_PATTERNS.iter().any(|pat| upper.contains(pat))
}

/// Masks a non-empty secret value for screenshare-safe display:
/// `••••••••` + last 4 characters when length >= 10, otherwise `••••••••`.
pub fn mask_secret_value(raw_value: &str) -> String {
    let trimmed = strip_matching_quotes(raw_value.trim());
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() >= 10 {
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{MASK_DOTS}{tail}")
    } else {
        MASK_DOTS.to_owned()
    }
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn strip_inline_comment(val: &str) -> &str {
    let trimmed = val.trim();
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        let quote = trimmed.as_bytes()[0];
        let bytes = trimmed.as_bytes();
        let mut i = 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' && quote == b'"' {
                i += 2;
                continue;
            }
            if bytes[i] == quote {
                return &trimmed[..=i];
            }
            i += 1;
        }
        return trimmed;
    }
    for (idx, ch) in trimmed.char_indices() {
        if matches!(ch, '#' | ';') && idx > 0 && trimmed.as_bytes()[idx - 1].is_ascii_whitespace() {
            return trimmed[..idx].trim_end();
        }
    }
    trimmed
}

fn has_unclosed_quote(val: &str) -> Option<char> {
    let trimmed = val.trim();
    let quote = if trimmed.starts_with('"') {
        '"'
    } else if trimmed.starts_with('\'') {
        '\''
    } else {
        return None;
    };
    let bytes = trimmed.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && quote == '"' {
            i += 2;
            continue;
        }
        if bytes[i] == quote as u8 {
            return None;
        }
        i += 1;
    }
    Some(quote)
}

/// Parses `.env`, `.ini`, `.conf`, `.properties`, and `.cfg` files (masking secrets by default).
pub fn parse_env_config_doc(text: &str) -> Document {
    parse_env_config_doc_with_options(text, true)
}

/// Parses `.env`, `.ini`, `.conf`, `.properties`, and `.cfg` files with explicit masking control.
pub fn parse_env_config_doc_with_options(text: &str, mask_secrets: bool) -> Document {
    let mut body_blocks: Vec<DocBlock> = Vec::new();
    let mut pending_rows: Vec<Vec<Vec<DocSpan>>> = Vec::new();
    let mut pending_table_line: usize = 1;
    let mut total_keys: usize = 0;
    let mut masked_secrets: usize = 0;

    let key_style = SpanStyle {
        code: true,
        ..SpanStyle::default()
    };
    let comment_style = SpanStyle {
        italic: true,
        ..SpanStyle::default()
    };

    let flush_table =
        |blocks: &mut Vec<DocBlock>, rows: &mut Vec<Vec<Vec<DocSpan>>>, line: usize| {
            if rows.is_empty() {
                return;
            }
            blocks.push(DocBlock::Table {
                headers: vec![vec![DocSpan::plain("Key")], vec![DocSpan::plain("Value")]],
                alignments: vec![Align::Left, Align::Left],
                rows: std::mem::take(rows),
                source_line: line,
            });
        };

    let lines: Vec<&str> = text.lines().collect();
    let mut idx = 0usize;
    while idx < lines.len() {
        let source_line = idx + 1;
        let raw_line = lines[idx];
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }

        // Comment lines (`# ...` or `; ...`)
        if trimmed.starts_with('#') || trimmed.starts_with(';') {
            flush_table(&mut body_blocks, &mut pending_rows, pending_table_line);
            body_blocks.push(DocBlock::Paragraph {
                source_line,
                spans: vec![DocSpan {
                    text: trimmed.to_owned(),
                    style: comment_style.clone(),
                }],
            });
            idx += 1;
            continue;
        }

        // `[Section]` headers -> H2 Heading for Document Outline
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = trimmed[1..trimmed.len() - 1].trim();
            if !section.is_empty() {
                flush_table(&mut body_blocks, &mut pending_rows, pending_table_line);
                body_blocks.push(DocBlock::Heading {
                    level: 2,
                    source_line,
                    spans: vec![DocSpan::plain(section)],
                });
                idx += 1;
                continue;
            }
        }

        // Key-value pair (`export KEY=VAL`, `KEY=VAL`, or `.properties` `key: val`)
        if let Some((key, raw_val)) = split_env_kv(trimmed) {
            let mut full_val = raw_val.trim().to_owned();
            if let Some(open_quote) = has_unclosed_quote(&full_val) {
                while idx + 1 < lines.len() {
                    idx += 1;
                    full_val.push('\n');
                    full_val.push_str(lines[idx]);
                    if lines[idx].contains(open_quote) {
                        break;
                    }
                }
            }
            let cleaned_val = strip_inline_comment(&full_val);
            if pending_rows.is_empty() {
                pending_table_line = source_line;
            }
            total_keys += 1;
            let unquoted = strip_matching_quotes(cleaned_val);
            let (display_val, val_style) =
                if mask_secrets && !unquoted.is_empty() && is_secret_key(key) {
                    masked_secrets += 1;
                    (
                        mask_secret_value(cleaned_val),
                        SpanStyle {
                            code: true,
                            secret_raw: Some(unquoted.to_owned()),
                            ..SpanStyle::default()
                        },
                    )
                } else {
                    (cleaned_val.to_owned(), SpanStyle::default())
                };

            pending_rows.push(vec![
                vec![DocSpan {
                    text: key.to_owned(),
                    style: key_style.clone(),
                }],
                vec![DocSpan {
                    text: display_val,
                    style: val_style,
                }],
            ]);
            idx += 1;
            continue;
        }

        // Fallback for unrecognized non-empty lines
        flush_table(&mut body_blocks, &mut pending_rows, pending_table_line);
        body_blocks.push(DocBlock::Paragraph {
            source_line,
            spans: vec![DocSpan::plain(trimmed)],
        });
        idx += 1;
    }

    flush_table(&mut body_blocks, &mut pending_rows, pending_table_line);

    let keys_word = if total_keys == 1 { "key" } else { "keys" };
    let detail = if masked_secrets > 0 {
        let sec_word = if masked_secrets == 1 {
            "secret"
        } else {
            "secrets"
        };
        format!("{total_keys} {keys_word} · {masked_secrets} {sec_word} masked")
    } else {
        format!("{total_keys} {keys_word}")
    };

    let mut blocks = Vec::with_capacity(body_blocks.len() + 1);
    blocks.push(DocBlock::Badge {
        label: DocFormat::EnvConfig.badge().to_owned(),
        ok: true,
        detail,
    });
    blocks.extend(body_blocks);

    Document {
        format: DocFormat::EnvConfig,
        blocks,
    }
}

fn split_env_kv(line: &str) -> Option<(&str, &str)> {
    let stripped = line
        .strip_prefix("export ")
        .or_else(|| line.strip_prefix("export\t"))
        .map_or(line, str::trim_start);

    let eq_pos = stripped.find('=');
    let colon_pos = stripped.find(':');

    match (eq_pos, colon_pos) {
        (Some(e), Some(c)) if c < e => {
            let k = stripped[..c].trim();
            if !k.is_empty() && !k.contains(char::is_whitespace) {
                return Some((k, &stripped[c + 1..]));
            }
            let k2 = stripped[..e].trim();
            if !k2.is_empty() {
                return Some((k2, &stripped[e + 1..]));
            }
            None
        }
        (Some(e), _) => {
            let k = stripped[..e].trim();
            if k.is_empty() {
                None
            } else {
                Some((k, &stripped[e + 1..]))
            }
        }
        (None, Some(c)) => {
            let k = stripped[..c].trim();
            if !k.is_empty() && !k.contains(char::is_whitespace) {
                Some((k, &stripped[c + 1..]))
            } else {
                None
            }
        }
        (None, None) => None,
    }
}

/// Renders an Apple XML `<plist>` `<dict>` as a clean `Key | Value` table with a `PLIST` badge.
pub(crate) fn try_parse_plist(tokens: &[crate::core::reader_xml::XmlToken]) -> Option<Document> {
    use crate::core::reader_xml::XmlToken;
    let key_style = SpanStyle {
        code: true,
        ..SpanStyle::default()
    };
    let mut rows: Vec<Vec<Vec<DocSpan>>> = Vec::new();
    let mut first_line = 1usize;
    let mut i = 0;
    while i < tokens.len() {
        if let XmlToken::OpenTag { name, line, .. } = &tokens[i] {
            if name.eq_ignore_ascii_case("key") {
                if let (
                    Some(XmlToken::Text { text: key_txt, .. }),
                    Some(XmlToken::CloseTag { .. }),
                ) = (tokens.get(i + 1), tokens.get(i + 2))
                {
                    let mut j = i + 3;
                    while matches!(tokens.get(j), Some(XmlToken::Text { text, .. }) if text.trim().is_empty())
                    {
                        j += 1;
                    }
                    let val_str = match tokens.get(j) {
                        Some(XmlToken::OpenTag {
                            name: vn,
                            self_closing: true,
                            ..
                        }) if vn.eq_ignore_ascii_case("true")
                            || vn.eq_ignore_ascii_case("false") =>
                        {
                            j += 1;
                            vn.to_ascii_lowercase()
                        }
                        Some(XmlToken::OpenTag { name: vn, .. })
                            if matches!(
                                vn.to_ascii_lowercase().as_str(),
                                "string" | "integer" | "real" | "date" | "data"
                            ) =>
                        {
                            if let (
                                Some(XmlToken::Text { text: vt, .. }),
                                Some(XmlToken::CloseTag { .. }),
                            ) = (tokens.get(j + 1), tokens.get(j + 2))
                            {
                                j += 3;
                                let t = vt.trim();
                                if t.len() > 96 {
                                    format!(
                                        "{}… ({} chars)",
                                        t.chars().take(64).collect::<String>(),
                                        t.len()
                                    )
                                } else {
                                    t.to_owned()
                                }
                            } else {
                                j += 1;
                                String::new()
                            }
                        }
                        Some(XmlToken::OpenTag { name: vn, .. }) => {
                            j += 1;
                            format!("<{vn}>")
                        }
                        _ => String::new(),
                    };
                    if rows.is_empty() {
                        first_line = *line;
                    }
                    rows.push(vec![
                        vec![DocSpan {
                            text: key_txt.trim().to_owned(),
                            style: key_style.clone(),
                        }],
                        vec![DocSpan::plain(val_str)],
                    ]);
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }
    if rows.is_empty() {
        return None;
    }
    let count = rows.len();
    Some(Document {
        format: DocFormat::XmlMarkup,
        blocks: vec![
            DocBlock::Badge {
                label: "PLIST".to_owned(),
                ok: true,
                detail: format!("{count} keys"),
            },
            DocBlock::Table {
                headers: vec![vec![DocSpan::plain("Key")], vec![DocSpan::plain("Value")]],
                alignments: vec![Align::Left, Align::Left],
                rows,
                source_line: first_line,
            },
        ],
    })
}
