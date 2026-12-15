//! Structured auto-reader parsers for Env/INI/Properties config files (`EnvConfig`)
//! and XML/SVG/HTML/Plist/Csproj markup files (`XmlMarkup`).

use crate::core::reader::{Align, DocBlock, DocFormat, DocSpan, Document, SpanStyle};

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
const MAX_XML_HEADINGS: usize = 40;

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

// --- Zero-dependency XML / SVG / HTML / Plist / Csproj literal-text structured reader ---

#[derive(Debug)]
enum XmlToken {
    Comment {
        raw: String,
        line: usize,
    },
    CData {
        raw: String,
        line: usize,
    },
    Decl {
        raw: String,
        line: usize,
    },
    OpenTag {
        name: String,
        attrs: Vec<(String, String)>,
        raw: String,
        self_closing: bool,
        line: usize,
    },
    CloseTag {
        name: String,
        line: usize,
    },
    Text {
        text: String,
        line: usize,
    },
}

fn is_void_html_tag(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_raw_text_html_tag(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "script" | "style")
}

fn tokenize_xml_markup(input: &str) -> Vec<XmlToken> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    let mut line = 1usize;

    while pos < len {
        if bytes[pos] == b'<' {
            let start_line = line;
            let rest = &input[pos..];

            // Comment: <!-- ... -->
            if rest.starts_with("<!--") {
                let end = rest.find("-->").map_or(rest.len(), |i| i + 3);
                let raw = &rest[..end];
                line += raw.bytes().filter(|&b| b == b'\n').count();
                tokens.push(XmlToken::Comment {
                    raw: raw.to_owned(),
                    line: start_line,
                });
                pos += end;
                continue;
            }

            // CDATA: <![CDATA[ ... ]]>
            if rest.starts_with("<![CDATA[") {
                let end = rest.find("]]>").map_or(rest.len(), |i| i + 3);
                let raw = &rest[..end];
                line += raw.bytes().filter(|&b| b == b'\n').count();
                tokens.push(XmlToken::CData {
                    raw: raw.to_owned(),
                    line: start_line,
                });
                pos += end;
                continue;
            }

            // Processing instruction: <? ... ?>
            if rest.starts_with("<?") {
                let end = rest.find("?>").map_or(rest.len(), |i| i + 2);
                let raw = &rest[..end];
                line += raw.bytes().filter(|&b| b == b'\n').count();
                tokens.push(XmlToken::Decl {
                    raw: raw.to_owned(),
                    line: start_line,
                });
                pos += end;
                continue;
            }

            // DOCTYPE or other <! ... >
            if rest.starts_with("<!") {
                let end = find_tag_end(rest).map_or(rest.len(), |i| i + 1);
                let raw = &rest[..end];
                line += raw.bytes().filter(|&b| b == b'\n').count();
                tokens.push(XmlToken::Decl {
                    raw: raw.to_owned(),
                    line: start_line,
                });
                pos += end;
                continue;
            }

            // Closing tag: </name>
            if rest.starts_with("</") {
                let end = rest.find('>').map_or(rest.len(), |i| i + 1);
                let raw = &rest[..end];
                line += raw.bytes().filter(|&b| b == b'\n').count();
                let inner = raw.trim_start_matches("</").trim_end_matches('>').trim();
                tokens.push(XmlToken::CloseTag {
                    name: inner.to_owned(),
                    line: start_line,
                });
                pos += end;
                continue;
            }

            // Opening or self-closing tag: <name ...>
            if let Some(gt_idx) = find_tag_end(rest) {
                let raw = &rest[..=gt_idx];
                line += raw.bytes().filter(|&b| b == b'\n').count();
                let (name, attrs, self_closing) = parse_open_tag(raw);
                pos += gt_idx + 1;

                if !name.is_empty() {
                    let raw_text_tag = !self_closing && is_raw_text_html_tag(&name);
                    let tag_name_for_raw = name.clone();
                    tokens.push(XmlToken::OpenTag {
                        name,
                        attrs,
                        raw: raw.to_owned(),
                        self_closing,
                        line: start_line,
                    });

                    // Preserve <script> / <style> inner content strictly as literal text.
                    if raw_text_tag {
                        let closing_needle = format!("</{}", tag_name_for_raw.to_ascii_lowercase());
                        let rem = &input[pos..];
                        let lower_rem = rem.to_ascii_lowercase();
                        if let Some(close_rel) = lower_rem.find(&closing_needle) {
                            let body = &rem[..close_rel];
                            let body_line = line;
                            line += body.bytes().filter(|&b| b == b'\n').count();
                            let trimmed_body = body.trim();
                            if !trimmed_body.is_empty() {
                                tokens.push(XmlToken::Text {
                                    text: trimmed_body.to_owned(),
                                    line: body_line,
                                });
                            }
                            pos += close_rel;
                        }
                    }
                    continue;
                }
            }

            // Bare '<' not starting a valid tag
            tokens.push(XmlToken::Text {
                text: "<".to_owned(),
                line: start_line,
            });
            pos += 1;
        } else {
            let start = pos;
            let start_line = line;
            while pos < len && bytes[pos] != b'<' {
                if bytes[pos] == b'\n' {
                    line += 1;
                }
                pos += 1;
            }
            let chunk = input[start..pos].trim();
            if !chunk.is_empty() {
                tokens.push(XmlToken::Text {
                    text: chunk.to_owned(),
                    line: start_line,
                });
            }
        }
    }

    tokens
}

fn find_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in s.bytes().enumerate() {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(idx);
        }
    }
    None
}

fn parse_open_tag(raw: &str) -> (String, Vec<(String, String)>, bool) {
    let inner = raw.trim_start_matches('<').trim_end_matches('>').trim();
    let (body, self_closing) = if let Some(stripped) = inner.strip_suffix('/') {
        (stripped.trim_end(), true)
    } else {
        (inner, false)
    };

    let mut split_at = body.len();
    for (idx, ch) in body.char_indices() {
        if ch.is_whitespace() {
            split_at = idx;
            break;
        }
    }
    let name = body[..split_at].to_owned();
    let attr_str = body[split_at..].trim();
    let attrs = parse_tag_attrs(attr_str);
    (name, attrs, self_closing)
}

fn parse_tag_attrs(mut s: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    while !s.is_empty() {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        let name_end = s
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(s.len());
        let attr_name = s[..name_end].trim();
        if attr_name.is_empty() {
            break;
        }
        s = s[name_end..].trim_start();
        if let Some(after_eq) = s.strip_prefix('=') {
            let after_eq = after_eq.trim_start();
            if let Some(rest) = after_eq.strip_prefix('"') {
                let end = rest.find('"').unwrap_or(rest.len());
                attrs.push((attr_name.to_owned(), rest[..end].to_owned()));
                s = rest.get(end + 1..).unwrap_or("");
            } else if let Some(rest) = after_eq.strip_prefix('\'') {
                let end = rest.find('\'').unwrap_or(rest.len());
                attrs.push((attr_name.to_owned(), rest[..end].to_owned()));
                s = rest.get(end + 1..).unwrap_or("");
            } else {
                let end = after_eq.find(char::is_whitespace).unwrap_or(after_eq.len());
                attrs.push((attr_name.to_owned(), after_eq[..end].to_owned()));
                s = &after_eq[end..];
            }
        } else {
            attrs.push((attr_name.to_owned(), "true".to_owned()));
        }
    }
    attrs
}

/// Parses `.xml`, `.svg`, `.csproj`, `.plist`, `.html`, and `.htm` into a literal-text
/// structured AST with a summary `DocBlock::Badge`, `DocBlock::Heading` outline anchors
/// for top-level and major section elements, attribute tables, and indented `DocBlock::CodeBlock`s.
pub fn parse_xml_markup_doc(text: &str) -> Document {
    if text.trim().is_empty() {
        return Document {
            format: DocFormat::XmlMarkup,
            blocks: vec![DocBlock::Badge {
                label: DocFormat::XmlMarkup.badge().to_owned(),
                ok: false,
                detail: "Empty document".to_owned(),
            }],
        };
    }

    let tokens = tokenize_xml_markup(text);
    let element_count = tokens
        .iter()
        .filter(|t| matches!(t, XmlToken::OpenTag { .. }))
        .count();

    let elem_word = if element_count == 1 {
        "element"
    } else {
        "elements"
    };
    let mut blocks: Vec<DocBlock> = vec![DocBlock::Badge {
        label: DocFormat::XmlMarkup.badge().to_owned(),
        ok: true,
        detail: format!("{element_count} {elem_word}"),
    }];

    let mut code_buf = String::new();
    let mut code_start_line: usize = 1;
    let mut depth: usize = 0;
    let mut headings_emitted: usize = 0;
    let attr_key_style = SpanStyle {
        code: true,
        ..SpanStyle::default()
    };

    let flush_code = |blocks: &mut Vec<DocBlock>, buf: &mut String, start_line: usize| {
        if buf.trim().is_empty() {
            buf.clear();
            return;
        }
        let code = buf.trim_end_matches('\n').to_owned();
        buf.clear();
        blocks.push(DocBlock::CodeBlock {
            lang: "xml".to_owned(),
            code,
            source_line: start_line,
        });
    };

    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            XmlToken::Decl { raw, line }
            | XmlToken::Comment { raw, line }
            | XmlToken::CData { raw, line } => {
                if code_buf.is_empty() {
                    code_start_line = *line;
                }
                push_indent(&mut code_buf, depth);
                code_buf.push_str(raw);
                code_buf.push('\n');
                i += 1;
            }
            XmlToken::Text { text: txt, line } => {
                if code_buf.is_empty() {
                    code_start_line = *line;
                }
                for sub in txt.lines() {
                    let s = sub.trim();
                    if !s.is_empty() {
                        push_indent(&mut code_buf, depth);
                        code_buf.push_str(s);
                        code_buf.push('\n');
                    }
                }
                i += 1;
            }
            XmlToken::CloseTag { name, line } => {
                depth = depth.saturating_sub(1);
                if code_buf.is_empty() {
                    code_start_line = *line;
                }
                push_indent(&mut code_buf, depth);
                code_buf.push_str("</");
                code_buf.push_str(name);
                code_buf.push_str(">\n");
                i += 1;
            }
            XmlToken::OpenTag {
                name,
                attrs,
                raw,
                self_closing,
                line,
            } => {
                let is_major = depth <= 1 && headings_emitted < MAX_XML_HEADINGS;
                if is_major {
                    flush_code(&mut blocks, &mut code_buf, code_start_line);
                    let heading_level = if depth == 0 { 1 } else { 2 };
                    blocks.push(DocBlock::Heading {
                        level: heading_level,
                        source_line: *line,
                        spans: vec![DocSpan::plain(format!("<{name}>"))],
                    });
                    headings_emitted += 1;

                    if !attrs.is_empty() {
                        let rows = attrs
                            .iter()
                            .map(|(k, v)| {
                                vec![
                                    vec![DocSpan {
                                        text: k.clone(),
                                        style: attr_key_style.clone(),
                                    }],
                                    vec![DocSpan::plain(v.clone())],
                                ]
                            })
                            .collect();
                        blocks.push(DocBlock::Table {
                            headers: vec![
                                vec![DocSpan::plain("Attribute")],
                                vec![DocSpan::plain("Value")],
                            ],
                            alignments: vec![Align::Left, Align::Left],
                            rows,
                            source_line: *line,
                        });
                    }
                }

                if code_buf.is_empty() {
                    code_start_line = *line;
                }

                let is_leaf_inline = !*self_closing
                    && !is_void_html_tag(name)
                    && matches!(
                        (tokens.get(i + 1), tokens.get(i + 2)),
                        (
                            Some(XmlToken::Text { text: t, .. }),
                            Some(XmlToken::CloseTag { name: cn, .. })
                        ) if !t.contains('\n')
                            && t.len() <= 120
                            && cn.eq_ignore_ascii_case(name)
                    );

                if is_leaf_inline {
                    if let (
                        Some(XmlToken::Text { text: t, .. }),
                        Some(XmlToken::CloseTag { name: cn, .. }),
                    ) = (tokens.get(i + 1), tokens.get(i + 2))
                    {
                        push_indent(&mut code_buf, depth);
                        code_buf.push_str(raw);
                        code_buf.push_str(t);
                        code_buf.push_str("</");
                        code_buf.push_str(cn);
                        code_buf.push_str(">\n");
                        i += 3;
                        continue;
                    }
                }

                push_indent(&mut code_buf, depth);
                code_buf.push_str(raw);
                code_buf.push('\n');
                if !*self_closing && !is_void_html_tag(name) {
                    depth = depth.saturating_add(1).min(32);
                }
                i += 1;
            }
        }
    }

    flush_code(&mut blocks, &mut code_buf, code_start_line);

    Document {
        format: DocFormat::XmlMarkup,
        blocks,
    }
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth.saturating_mul(2) {
        out.push(' ');
    }
}
