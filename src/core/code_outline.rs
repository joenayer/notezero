//! Notepad++-style Function List / code symbol outline extraction for `PlainText`
//! source files (Rust, Python, JS/TS, Go, C/C++, Java/C#).

use crate::core::reader::{spans_plain_text, DocBlock, Document, OutlineEntry};

const MAX_CODE_OUTLINE: usize = 120;
const MODS: &str = "pub export default async unsafe const static abstract private protected public final virtual inline extern";
const TYPES: &str = "struct enum trait class interface namespace mod";

fn has_word(tbl: &str, w: &str) -> bool {
    tbl.split(' ').any(|x| x == w)
}

fn sym(a: &str, b: &str) -> String {
    let mut s = String::with_capacity(a.len() + b.len());
    s.push_str(a);
    s.push_str(b);
    s
}

fn split_tok(s: &str) -> Option<(&str, &str)> {
    let i = s.bytes().position(|b| b == b' ' || b == b'\t')?;
    Some((&s[..i], s[i..].trim_start()))
}

fn ident(s: &str) -> (&str, &str) {
    let i = s
        .bytes()
        .position(|b| !(b.is_ascii_alphanumeric() || b == b'_' || b == b'$'))
        .unwrap_or(s.len());
    (&s[..i], s[i..].trim_start())
}

/// Extracts top-level types, classes, traits, impls, and functions/methods from
/// `PlainText` documents while skipping comments and plain prose.
#[inline(never)]
pub(crate) fn extract_code_outline(doc: &Document, out: &mut Vec<OutlineEntry>) {
    let mut in_blk = false;
    for block in &doc.blocks {
        let DocBlock::Paragraph { source_line, spans } = block else {
            continue;
        };
        let text = spans_plain_text(spans);
        for (idx, line) in text.split('\n').enumerate() {
            if out.len() >= MAX_CODE_OUTLINE {
                return;
            }
            let raw = line.strip_suffix('\r').unwrap_or(line);
            let mut t = raw.trim_start();
            if in_blk {
                if let Some(p) = t.find("*/") {
                    in_blk = false;
                    t = t[p + 2..].trim_start();
                } else {
                    continue;
                }
            }
            if t.is_empty() || t.starts_with('#') || t.starts_with("//") || t.starts_with("--") {
                continue;
            }
            if t.starts_with("/*") {
                in_blk = t.rfind("/*") > t.rfind("*/");
                if !in_blk {
                    if let Some(p) = t.rfind("*/") {
                        t = t[p + 2..].trim_start();
                    }
                } else {
                    continue;
                }
            }
            if t.is_empty() {
                continue;
            }
            if let Some((level, title)) = parse_code_symbol(t, raw.len() - t.len()) {
                out.push(OutlineEntry {
                    level,
                    title,
                    source_line: source_line + idx,
                });
            }
        }
    }
}

fn parse_code_symbol(trimmed: &str, indent: usize) -> Option<(u8, String)> {
    let mut s = trimmed;
    for _ in 0..4 {
        let Some((tok, rest)) = split_tok(s) else {
            break;
        };
        if !tok.starts_with("pub(") && !has_word(MODS, tok) {
            break;
        }
        if tok == "extern" && rest.starts_with('"') {
            if let Some(q) = rest[1..].find('"') {
                s = rest[q + 2..].trim_start();
                continue;
            }
        }
        s = rest;
    }

    let lv = if indent >= 2 { 2 } else { 1 };
    if let Some((kw, rest)) = split_tok(s) {
        if has_word("fn function function* def func", kw) {
            let (r, is_meth) = if kw == "func" && rest.starts_with('(') {
                rest.find(')')
                    .map_or((rest, false), |p| (rest[p + 1..].trim_start(), true))
            } else {
                (rest.strip_prefix('*').map_or(rest, str::trim_start), false)
            };
            let (name, after) = ident(r);
            if !name.is_empty() && matches!(after.as_bytes().first(), Some(b'(' | b'<' | b'[')) {
                return Some((if is_meth { 2 } else { lv }, sym(name, "()")));
            }
        } else if kw == "impl" {
            let head = rest.split_once('{')?.0.trim();
            if !head.is_empty() {
                return Some((1, sym("impl ", head)));
            }
        } else if has_word(TYPES, kw) || (kw == "type" && indent == 0) {
            let (name, after) = ident(rest);
            let ok = !name.is_empty()
                && (matches!(
                    after.as_bytes().first(),
                    Some(b'{' | b'(' | b'<' | b':' | b';' | b'=')
                ) || after.starts_with("extends ")
                    || after.starts_with("implements ")
                    || (kw == "type"
                        && (after.starts_with("struct") || after.starts_with("interface"))));
            if ok {
                return Some((1, sym(&sym(kw, " "), name)));
            }
        }
    }

    if indent == 0 {
        let rest = trimmed
            .strip_prefix("export ")
            .unwrap_or(trimmed)
            .trim_start();
        if let Some(after_const) = rest.strip_prefix("const ") {
            let (name, after) = ident(after_const.trim_start());
            if !name.is_empty() && after.starts_with('=') && after.contains("=>") {
                return Some((1, sym(name, "()")));
            }
        }
        if trimmed.ends_with('{') {
            if let Some((before, params)) = s.split_once('(') {
                if params.contains(')') {
                    if let Some((_, raw_name)) = before.trim_end().rsplit_once(' ') {
                        let clean = raw_name.trim_start_matches(['*', '&']);
                        if !clean.is_empty()
                            && clean
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
                            && !has_word("if for while switch catch return else", clean)
                        {
                            return Some((1, sym(clean, "()")));
                        }
                    }
                }
            }
        }
    }
    None
}
