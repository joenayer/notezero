//! Standard 14 PDF `/Symbol` Type1 font encoding (Adobe Symbol Encoding, PDF 1.4 Appendix D.4)
//! and PDF string literal escaping for `reader_pdf`.

use crate::core::reader_pdf_ser::push_nums;

const SYMBOL_CHARS: &str = "ΑΒΧΔΕΦΓΗΙΚΛΜΝΟΠΘΡΣΤΥΩΞΨΖαβχδεφγηικλμνοπθρστυωξψζϑςϕϖ∀∃≅⊥∼≤∞↔←↑→↓°±≥×∝∂÷≠≡≈⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇∏√⋅·¬∧∨⇔⇐⇒∑∫";
const SYMBOL_BYTES: &[u8] = &[
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51,
    0x52, 0x53, 0x54, 0x55, 0x57, 0x58, 0x59, 0x5A, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x77, 0x78, 0x79, 0x7A,
    0x4A, 0x56, 0x6A, 0x76, 0x22, 0x24, 0x40, 0x5E, 0x7E, 0xA3, 0xA5, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF,
    0xB0, 0xB1, 0xB3, 0xB4, 0xB5, 0xB6, 0xB8, 0xB9, 0xBA, 0xBB, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9,
    0xCA, 0xCB, 0xCC, 0xCD, 0xCE, 0xCF, 0xD0, 0xD1, 0xD5, 0xD6, 0xD7, 0xD7, 0xD8, 0xD9, 0xDA, 0xDB,
    0xDC, 0xDE, 0xE5, 0xF2,
];

const SCRIPT_UNICODE: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱˣʸᵃᵇᶜᵈᵉᵏᵐᵗ₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑᵢⱼₖₘₙₒₚᵣₛₜᵤᵥₓ";
const SCRIPT_ASCII: &[u8] = b"0123456789+-=()nixyabcdekmt0123456789+-=()aeijkmnoprstuvx";

#[inline(never)]
fn lookup_byte(keys: &str, vals: &[u8], ch: char) -> Option<u8> {
    keys.chars()
        .position(|c| c == ch)
        .and_then(|idx| vals.get(idx).copied())
}

/// Maps a Unicode Greek letter or mathematical symbol to its single-byte Adobe Symbol Encoding
/// codepoint (PDF 1.4 Appendix D.4) for `/BaseFont /Symbol` (`/F5`).
pub(crate) fn symbol_font_byte(ch: char) -> Option<u8> {
    lookup_byte(SYMBOL_CHARS, SYMBOL_BYTES, ch)
}

/// Writes a single raw byte inside a PDF literal string `(...)`, using 3-digit octal escapes
/// `\ooo` for non-ASCII bytes (`>= 0x80`) so the UTF-8 content stream stays strictly 7-bit ASCII.
#[inline(never)]
pub(crate) fn push_pdf_byte(out: &mut String, b: u8) {
    match b {
        b'\\' => out.push_str("\\\\"),
        b'(' => out.push_str("\\("),
        b')' => out.push_str("\\)"),
        0x20..=0x7E => out.push(b as char),
        _ => {
            out.push('\\');
            out.push((b'0' + (b >> 6)) as char);
            out.push((b'0' + ((b >> 3) & 7)) as char);
            out.push((b'0' + (b & 7)) as char);
        }
    }
}

/// Escapes a single character for a WinAnsi-encoded PDF string literal (`(...)`), transliterating
/// common typographic punctuation, non-`/Symbol` math operators, and Unicode scripts cleanly.
#[inline(never)]
pub(crate) fn push_pdf_escaped_char(out: &mut String, ch: char) {
    match ch {
        '\\' => out.push_str("\\\\"),
        '(' => out.push_str("\\("),
        ')' => out.push_str("\\)"),
        '\r' | '\n' | '\t' => out.push(' '),
        ' '..='~' => out.push(ch),
        '—' | '–' | '−' => out.push_str("--"),
        '“' | '”' => out.push('"'),
        '‘' | '’' => out.push('\''),
        '•' => out.push('*'),
        '…' => out.push_str("..."),
        '≤' => out.push_str("<="),
        '≥' => out.push_str(">="),
        '≠' => out.push_str("!="),
        '±' => out.push_str("+/-"),
        '∓' => out.push_str("-/+"),
        '×' => out.push('x'),
        '÷' => out.push('/'),
        '→' => out.push_str("->"),
        '←' => out.push_str("<-"),
        '∬' => out.push_str("iint"),
        '∮' => out.push_str("oint"),
        '∘' => out.push('o'),
        '↦' => out.push_str("|->"),
        '∥' => out.push_str("||"),
        _ if matches!(ch as u32, 0..=0x1F | 0x7F..=0x9F) => {}
        _ => {
            if let Some(b) = lookup_byte(SCRIPT_UNICODE, SCRIPT_ASCII, ch) {
                push_pdf_byte(out, b);
            } else {
                out.push('?');
            }
        }
    }
}

/// Emits a positioned PDF text block (`BT ... ET`), automatically switching between `font_tag`
/// (`/F1`..`/F4`) and `/F5` (Standard 14 `/Symbol`) for Greek letters and mathematical operators.
#[inline(never)]
pub(crate) fn push_vec_text(
    out: &mut String,
    x: i32,
    y: i32,
    font_tag: &str,
    size: i32,
    gray: &str,
    text: &str,
) {
    out.push_str(gray);
    out.push_str(" g BT");
    push_nums(out, &[x, y], " Td");
    let mut in_sym: Option<bool> = None;
    for ch in text.chars() {
        let sym = symbol_font_byte(ch);
        let want_sym = sym.is_some();
        if in_sym != Some(want_sym) {
            if in_sym.is_some() {
                out.push_str(") Tj");
            }
            out.push(' ');
            out.push_str(if want_sym { "/F5" } else { font_tag });
            push_nums(out, &[size], " Tf (");
            in_sym = Some(want_sym);
        }
        if let Some(b) = sym {
            push_pdf_byte(out, b);
        } else {
            push_pdf_escaped_char(out, ch);
        }
    }
    if in_sym.is_some() {
        out.push_str(") Tj");
    }
    out.push_str(" ET\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_and_script_tables_have_matching_lengths() {
        assert_eq!(SYMBOL_CHARS.chars().count(), SYMBOL_BYTES.len());
        assert_eq!(SCRIPT_UNICODE.chars().count(), SCRIPT_ASCII.len());
    }

    #[test]
    fn symbol_font_byte_maps_greek_and_operators_per_appendix_d4() {
        assert_eq!(symbol_font_byte('∑'), Some(0xE5));
        assert_eq!(symbol_font_byte('∫'), Some(0xF2));
        assert_eq!(symbol_font_byte('∞'), Some(0xA5));
        assert_eq!(symbol_font_byte('α'), Some(b'a'));
        assert_eq!(symbol_font_byte('β'), Some(b'b'));
        assert_eq!(symbol_font_byte('π'), Some(b'p'));
        assert_eq!(symbol_font_byte('Σ'), Some(b'S'));
        assert_eq!(symbol_font_byte('Ω'), Some(b'W'));
        assert_eq!(symbol_font_byte('∂'), Some(0xB6));
        assert_eq!(symbol_font_byte('∇'), Some(0xD1));
        assert_eq!(symbol_font_byte('≈'), Some(0xBB));
        assert_eq!(symbol_font_byte('∈'), Some(0xCE));
        assert_eq!(symbol_font_byte('∀'), Some(0x22));
        assert_eq!(symbol_font_byte('∃'), Some(0x24));
        assert_eq!(symbol_font_byte('⇒'), Some(0xDE));
        assert_eq!(symbol_font_byte('⇔'), Some(0xDB));
        assert_eq!(symbol_font_byte('⋅'), Some(0xD7));
        assert_eq!(symbol_font_byte('·'), Some(0xD7));
        assert_eq!(symbol_font_byte('A'), None);
    }

    #[test]
    fn push_pdf_byte_octal_escapes_high_bytes_and_escapes_parens() {
        let mut s = String::new();
        push_pdf_byte(&mut s, 0xE5);
        push_pdf_byte(&mut s, 0xF2);
        push_pdf_byte(&mut s, b'(');
        push_pdf_byte(&mut s, b')');
        push_pdf_byte(&mut s, b'\\');
        assert_eq!(s, r"\345\362\(\)\\");
    }
}
