//! Pure-Rust, zero-unsafe Android bridge logic over `notezero::core`.

use std::fmt::Write as _;

use notezero::core::agent_tools::clean_ai_output;
use notezero::core::design_tokens::SemanticPalette;
use notezero::core::encoding::{compute_stats, decode_bytes, Encoding, LineEnding};
use notezero::core::json_fmt::parse_and_format_json;
use notezero::core::mcp_json::write_escaped_str;
use notezero::core::onenote::try_extract_onenote;
use notezero::core::reader::{
    extract_outline, parse_document_with_options, Document, OutlineEntry,
};
use notezero::core::reader_html::export_html_with_palette;
use notezero::core::reader_pdf::export_pdf;
use notezero::core::secret_shield::find_secrets;

/// Hard input ceiling (16 MiB) preventing Android OOM on huge opened files.
pub const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndroidTheme {
    Light,
    Dark,
    Paper,
}

impl AndroidTheme {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dark" => Self::Dark,
            "paper" | "warm" | "sepia" => Self::Paper,
            _ => Self::Light,
        }
    }

    pub const fn palette(self) -> SemanticPalette {
        match self {
            Self::Light => SemanticPalette::light_mica(),
            Self::Dark => SemanticPalette::dark_mica(),
            Self::Paper => SemanticPalette::warm_paper(),
        }
    }
}

struct DecodedForAndroid {
    text: String,
    encoding_label: &'static str,
    line_ending_label: &'static str,
    read_only: bool,
}

fn encoding_label(enc: Encoding) -> &'static str {
    match enc {
        Encoding::Utf8 => "UTF-8",
        Encoding::Utf8Bom => "UTF-8 BOM",
        Encoding::Utf16Le => "UTF-16 LE",
        Encoding::Utf16Be => "UTF-16 BE",
        Encoding::Ansi => "ANSI",
    }
}

fn line_ending_label(eol: LineEnding) -> &'static str {
    match eol {
        LineEnding::Crlf => "CRLF",
        LineEnding::Lf => "LF",
        LineEnding::Cr => "CR",
    }
}

fn decode_android_payload(
    bytes: &[u8],
    filename: Option<&str>,
) -> Result<DecodedForAndroid, String> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(format!(
            "File exceeds 16 MiB instant-render ceiling ({} bytes); open in streaming source mode",
            bytes.len()
        ));
    }
    if let Some(one_res) = try_extract_onenote(filename, bytes) {
        let text = one_res?;
        return Ok(DecodedForAndroid {
            text,
            encoding_label: "OneNote",
            line_ending_label: "LF",
            read_only: true,
        });
    }
    let decoded = decode_bytes(bytes);
    let has_nul = decoded.text.contains('\0');
    Ok(DecodedForAndroid {
        text: decoded.text,
        encoding_label: encoding_label(decoded.encoding),
        line_ending_label: line_ending_label(decoded.line_ending),
        read_only: has_nul,
    })
}

fn parse_with_shield(text: &str, filename: Option<&str>, mask_secrets: bool) -> Document {
    parse_document_with_options(text, filename, mask_secrets)
}

fn title_from_filename(filename: Option<&str>) -> &str {
    filename
        .and_then(|f| f.rsplit(['/', '\\']).next())
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
}

/// Serializes a structured bridge error JSON response.
pub fn open_and_render_error_json(msg: &str) -> String {
    error_json(msg)
}

fn error_json(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len() + 32);
    out.push_str(r#"{"ok":false,"error":"#);
    write_escaped_str(msg, &mut out);
    out.push('}');
    out
}

fn write_outline_json(entries: &[OutlineEntry], out: &mut String) {
    out.push('[');
    for (idx, entry) in entries.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(r#"{"level":"#);
        let _ = write!(out, "{}", entry.level);
        out.push_str(r#","line":"#);
        let _ = write!(out, "{}", entry.source_line + 1);
        out.push_str(r#","title":"#);
        write_escaped_str(&entry.title, out);
        out.push('}');
    }
    out.push(']');
}

/// Decodes, parses, optionally masks secrets, and renders self-contained offline HTML + metadata JSON.
pub fn open_and_render_json(
    bytes: &[u8],
    filename: Option<&str>,
    theme: &str,
    mask_secrets: bool,
) -> String {
    let decoded = match decode_android_payload(bytes, filename) {
        Ok(d) => d,
        Err(msg) => return error_json(&msg),
    };
    let secret_count = find_secrets(&decoded.text).len();
    let doc = parse_with_shield(&decoded.text, filename, mask_secrets);
    let stats = compute_stats(&decoded.text);
    let outline = extract_outline(&doc);
    let palette = AndroidTheme::from_str_lossy(theme).palette();
    let title = title_from_filename(filename);
    let html = export_html_with_palette(&doc, title, &palette);

    let mut out = String::with_capacity(html.len() + 512);
    out.push_str(r#"{"ok":true,"format":"#);
    write_escaped_str(doc.format.badge(), &mut out);
    out.push_str(r#","encoding":"#);
    write_escaped_str(decoded.encoding_label, &mut out);
    out.push_str(r#","line_ending":"#);
    write_escaped_str(decoded.line_ending_label, &mut out);
    out.push_str(r#","read_only":"#);
    out.push_str(if decoded.read_only { "true" } else { "false" });
    out.push_str(r#","secret_count":"#);
    let _ = write!(out, "{secret_count}");
    out.push_str(r#","stats":{"chars":"#);
    let _ = write!(
        out,
        "{},\"words\":{},\"lines\":{},\"bytes\":{},\"reading_minutes\":{}}}",
        stats.chars, stats.words, stats.lines, stats.bytes, stats.reading_minutes
    );
    out.push_str(r#","outline":"#);
    write_outline_json(&outline, &mut out);
    out.push_str(r#","html":"#);
    write_escaped_str(&html, &mut out);
    out.push('}');
    out
}

/// Decodes, parses, optionally masks secrets, and emits pure-Rust PDF 1.4 bytes.
pub fn export_pdf_bytes(
    bytes: &[u8],
    filename: Option<&str>,
    mask_secrets: bool,
) -> Result<Vec<u8>, String> {
    let decoded = decode_android_payload(bytes, filename)?;
    let doc = parse_with_shield(&decoded.text, filename, mask_secrets);
    let title = title_from_filename(filename);
    Ok(export_pdf(&doc, title))
}

/// Strips zero-width characters, trailing whitespace, and common AI preambles.
pub fn clean_ai_output_json(input: &str) -> String {
    if input.len() > MAX_INPUT_BYTES {
        return error_json(&format!(
            "Input exceeds 16 MiB ceiling ({} bytes)",
            input.len()
        ));
    }
    let report = clean_ai_output(input);
    let mut out = String::with_capacity(report.text.len() + 128);
    out.push_str(r#"{"ok":true,"removed_zero_width":"#);
    let _ = write!(out, "{}", report.removed_zero_width);
    out.push_str(r#","stripped_trailing_ws":"#);
    let _ = write!(out, "{}", report.stripped_trailing_ws);
    out.push_str(r#","removed_preamble":"#);
    out.push_str(if report.removed_preamble {
        "true"
    } else {
        "false"
    });
    out.push_str(r#","text":"#);
    write_escaped_str(&report.text, &mut out);
    out.push('}');
    out
}

/// Validates and pretty-prints JSON or JSONC input.
pub fn format_json_pretty_json(input: &str) -> String {
    if input.len() > MAX_INPUT_BYTES {
        return error_json(&format!(
            "Input exceeds 16 MiB ceiling ({} bytes)",
            input.len()
        ));
    }
    match parse_and_format_json(input) {
        Ok(formatted) => {
            let mut out = String::with_capacity(formatted.len() + 64);
            out.push_str(r#"{"ok":true,"formatted":"#);
            write_escaped_str(&formatted, &mut out);
            out.push('}');
            out
        }
        Err(err) => error_json(&err),
    }
}
