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

/// Parses `.env`, `.ini`, `.conf`, `.properties`, and `.cfg` files into:
/// - A top summary `DocBlock::Badge` (`ENV — N keys · M secrets masked`)
/// - `[Section]` headers as `DocBlock::Heading` (level 2, feeding the Document Outline)
/// - `KEY=VALUE` / `key: value` pairs as 2-column `DocBlock::Table` (`Key | Value`)
/// - Comment lines preserved cleanly as italic `DocBlock::Paragraph` blocks
/// - Smart secret masking for sensitive keys (raw secrets never appear in AST blocks)
pub fn parse_env_config_doc(text: &str) -> Document {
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

    for (idx, raw_line) in text.lines().enumerate() {
        let source_line = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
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
                continue;
            }
        }

        // Key-value pair (`export KEY=VAL`, `KEY=VAL`, or `.properties` `key: val`)
        if let Some((key, val)) = split_env_kv(trimmed) {
            if pending_rows.is_empty() {
                pending_table_line = source_line;
            }
            total_keys += 1;
            let unquoted = strip_matching_quotes(val.trim());
            let (display_val, val_style) = if !unquoted.is_empty() && is_secret_key(key) {
                masked_secrets += 1;
                (
                    mask_secret_value(val),
                    SpanStyle {
                        code: true,
                        ..SpanStyle::default()
                    },
                )
            } else {
                (val.trim().to_owned(), SpanStyle::default())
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
            continue;
        }

        // Fallback for unrecognized non-empty lines
        flush_table(&mut body_blocks, &mut pending_rows, pending_table_line);
        body_blocks.push(DocBlock::Paragraph {
            source_line,
            spans: vec![DocSpan::plain(trimmed)],
        });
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
