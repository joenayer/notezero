//! Standardized Document Model powered by NoteZero's pure-Rust CommonMark + GFM parser
//! (tables, strikethrough, tasklists) plus GFM Callout Alerts, YAML Frontmatter, multi-format
//! auto-reader, task toggling, outline extraction, LLM paste cleaner, and HTML5 export.

use crate::core::reader_formats::{
    extract_structured_outline, parse_config_doc, parse_csv_doc, parse_diff_doc, parse_json_doc,
    parse_log_doc, parse_xml_markup_doc,
};
use crate::core::reader_html_doc::parse_html_doc;
use crate::core::reader_structured::parse_env_config_doc_with_options;
use crate::core::secret_shield::apply_secret_shield;
use crate::core::security::is_safe_link;

pub use crate::core::checkbox::toggle_task_line;
pub use crate::core::reader_html::{
    document_plain_text, export_html, export_html_with_palette, format_cf_html,
    format_cf_html_with_palette,
};
pub use crate::core::reader_markdown::parse_markdown;
pub use crate::core::reader_pdf::{export_pdf, export_pdf_with_base};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocFormat {
    Markdown,
    Html,
    Json,
    Csv,
    Tsv,
    Log,
    Diff,
    Yaml,
    Toml,
    EnvConfig,
    XmlMarkup,
    OneNote,
    PlainText,
}

impl DocFormat {
    #[inline(never)]
    pub fn badge(self) -> &'static str {
        match self {
            Self::Markdown => "MD",
            Self::Html => "HTML",
            Self::Json => "JSON",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Log => "LOG",
            Self::Diff => "DIFF",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::EnvConfig => "ENV",
            Self::XmlMarkup => "XML",
            Self::OneNote => "ONE",
            Self::PlainText => "TXT",
        }
    }

    pub fn supports_reader_default(self) -> bool {
        !matches!(self, Self::PlainText)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AlertKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "NOTE",
            Self::Tip => "TIP",
            Self::Important => "IMPORTANT",
            Self::Warning => "WARNING",
            Self::Caution => "CAUTION",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Header,
    Hunk,
    Added,
    Removed,
    Context,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
    pub link_safe: bool,
    pub is_image: bool,
    pub secret_raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocSpan {
    pub text: String,
    pub style: SpanStyle,
}

impl DocSpan {
    #[inline(never)]
    fn plain_owned(text: String) -> Self {
        Self {
            text,
            style: SpanStyle::default(),
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        Self::plain_owned(text.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub depth: u8,
    pub ordered: bool,
    pub index: u64,
    pub task: Option<bool>,
    pub source_line: usize,
    pub spans: Vec<DocSpan>,
}

/// Returns the deterministic anchor ID (e.g. `"fn-1"`) when `item` is a rendered GFM footnote item.
pub fn footnote_anchor_id(item: &ListItem) -> Option<String> {
    if !item.ordered || item.task.is_some() || item.depth != 0 {
        return None;
    }
    let first = item.spans.first()?;
    if !first.style.bold {
        return None;
    }
    let id = first.text.strip_prefix('[')?.strip_suffix("] ")?;
    if !id.is_empty()
        && id.len() <= 48
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Some(format!("fn-{id}"))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocBlock {
    Heading {
        level: u8,
        source_line: usize,
        spans: Vec<DocSpan>,
    },
    Paragraph {
        source_line: usize,
        spans: Vec<DocSpan>,
    },
    CodeBlock {
        lang: String,
        code: String,
        source_line: usize,
    },
    BlockQuote {
        depth: u8,
        blocks: Vec<DocBlock>,
        source_line: usize,
    },
    Alert {
        kind: AlertKind,
        blocks: Vec<DocBlock>,
        source_line: usize,
    },
    List {
        items: Vec<ListItem>,
    },
    Table {
        headers: Vec<Vec<DocSpan>>,
        alignments: Vec<Align>,
        rows: Vec<Vec<Vec<DocSpan>>>,
        source_line: usize,
    },
    ThematicBreak,
    Frontmatter {
        entries: Vec<(String, String)>,
    },
    Badge {
        label: String,
        ok: bool,
        detail: String,
    },
    LogLine {
        level: String,
        text: String,
        source_line: usize,
    },
    DiffLine {
        kind: DiffLineKind,
        text: String,
        source_line: usize,
    },
    MathBlock {
        latex: String,
        fallback: String,
        source_line: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub format: DocFormat,
    pub blocks: Vec<DocBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub level: u8,
    pub title: String,
    pub source_line: usize,
}

/// Detects the document format from an optional filename extension or content heuristics.
pub fn detect_format(filename: Option<&str>, text: &str) -> DocFormat {
    if let Some(name) = filename {
        let lower = name.to_ascii_lowercase();
        let base = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
        if base == ".env"
            || base.starts_with(".env.")
            || matches!(base, ".gitconfig" | ".editorconfig" | ".npmrc")
        {
            return DocFormat::EnvConfig;
        }
        if matches!(
            base,
            "makefile" | "dockerfile" | "justfile" | "rakefile" | "gemfile" | "vagrantfile"
        ) {
            return DocFormat::PlainText;
        }
        if let Some((_, ext)) = base.rsplit_once('.') {
            const EXT_FMTS: &[(&str, DocFormat)] = &[
                ("md markdown mdown mkd mdx", DocFormat::Markdown),
                ("html htm xhtml", DocFormat::Html),
                (
                    "json jsonl ndjson jsonc geojson har webmanifest",
                    DocFormat::Json,
                ),
                ("csv", DocFormat::Csv),
                ("tsv", DocFormat::Tsv),
                ("log", DocFormat::Log),
                ("diff patch", DocFormat::Diff),
                ("yaml yml", DocFormat::Yaml),
                ("toml", DocFormat::Toml),
                ("env ini conf properties cfg", DocFormat::EnvConfig),
                (
                    "xml svg csproj plist xaml axaml props targets nuspec resx rss atom",
                    DocFormat::XmlMarkup,
                ),
                ("one onepkg", DocFormat::OneNote),
            ];
            for &(exts, fmt) in EXT_FMTS {
                if exts.split_whitespace().any(|e| e == ext) {
                    return fmt;
                }
            }
            const SOURCE_CODE_EXTS: &str = "py pyw pyi sh bash zsh rb pl r rs js jsx ts tsx mjs cjs go c h cc cpp cxx hpp hxx java cs kt kts swift php lua sql zig ps1 psm1 psd1 bat cmd css scss less sass dart scala ex exs hs ml nim v";
            if SOURCE_CODE_EXTS.split_whitespace().any(|e| e == ext) {
                return DocFormat::PlainText;
            }
        }
    }
    let trimmed = text.trim();
    if trimmed.starts_with("diff --git ") || trimmed.starts_with("--- a/") {
        return DocFormat::Diff;
    }
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        return DocFormat::Json;
    }
    let head_lower: String = trimmed
        .chars()
        .take(24)
        .collect::<String>()
        .to_ascii_lowercase();
    if head_lower.starts_with("<!doctype html") || head_lower.starts_with("<html") {
        return DocFormat::Html;
    }
    if trimmed.starts_with("<?xml") || head_lower.starts_with("<svg") {
        return DocFormat::XmlMarkup;
    }
    if trimmed.starts_with("---\n") || trimmed.starts_with("---\r\n") {
        let rest = trimmed
            .strip_prefix("---\r\n")
            .or_else(|| trimmed.strip_prefix("---\n"))
            .unwrap_or("");
        let has_closing_fm = rest.lines().skip(1).any(|l| l.trim() == "---");
        if has_closing_fm {
            return DocFormat::Markdown;
        }
        return DocFormat::Yaml;
    }
    if trimmed.starts_with("# ")
        && !trimmed.starts_with("#!")
        && !head_lower.starts_with("# coding:")
        && !head_lower.starts_with("# -*-")
    {
        return DocFormat::Markdown;
    }
    DocFormat::PlainText
}

/// Parses any supported document format into the standardized `Document` AST
/// (with Secret Shield masking enabled by default).
pub fn parse_document(text: &str, filename: Option<&str>) -> Document {
    parse_document_with_options(text, filename, true)
}

/// Parses any supported document format with explicit Secret Shield masking control.
pub fn parse_document_with_options(
    text: &str,
    filename: Option<&str>,
    mask_secrets: bool,
) -> Document {
    let mut doc = match detect_format(filename, text) {
        DocFormat::Markdown => parse_markdown(text),
        DocFormat::Html => parse_html_doc(text),
        DocFormat::Json => parse_json_doc(text),
        DocFormat::Csv => parse_csv_doc(text, ','),
        DocFormat::Tsv => parse_csv_doc(text, '\t'),
        DocFormat::Log => parse_log_doc(text),
        DocFormat::Diff => parse_diff_doc(text),
        DocFormat::Yaml => parse_config_doc(text, "yaml", DocFormat::Yaml),
        DocFormat::Toml => parse_config_doc(text, "toml", DocFormat::Toml),
        DocFormat::EnvConfig => parse_env_config_doc_with_options(text, mask_secrets),
        DocFormat::XmlMarkup => parse_xml_markup_doc(text),
        DocFormat::OneNote => {
            let mut d = parse_markdown(text);
            d.format = DocFormat::OneNote;
            d
        }
        DocFormat::PlainText => parse_plain_text(text),
    };
    apply_secret_shield(&mut doc, mask_secrets);
    doc
}

fn parse_plain_text(text: &str) -> Document {
    let mut blocks = Vec::new();
    let mut para_lines: Vec<&str> = Vec::new();
    let mut para_start: usize = 1;

    let flush_para = |blocks: &mut Vec<DocBlock>, lines: &mut Vec<&str>, start: usize| {
        if lines.is_empty() {
            return;
        }
        let joined = lines.join("\n");
        lines.clear();
        let mut spans = Vec::new();
        push_text_with_autolinks(&mut spans, &joined, &SpanStyle::default());
        blocks.push(DocBlock::Paragraph {
            source_line: start,
            spans,
        });
    };

    for (idx, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            flush_para(&mut blocks, &mut para_lines, para_start);
        } else {
            if para_lines.is_empty() {
                para_start = idx + 1;
            }
            para_lines.push(line);
        }
    }
    flush_para(&mut blocks, &mut para_lines, para_start);

    Document {
        format: DocFormat::PlainText,
        blocks,
    }
}

pub(crate) fn push_text_with_autolinks(out: &mut Vec<DocSpan>, text: &str, base: &SpanStyle) {
    let mut rest = text;
    while !rest.is_empty() {
        let next_https = rest.find("https://");
        let next_http = rest.find("http://");
        let start = match (next_https, next_http) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(idx) = start else {
            out.push(DocSpan {
                text: rest.to_owned(),
                style: base.clone(),
            });
            break;
        };
        if idx > 0 {
            out.push(DocSpan {
                text: rest[..idx].to_owned(),
                style: base.clone(),
            });
        }
        let candidate = &rest[idx..];
        let mut end = candidate
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .unwrap_or(candidate.len());
        while end > 0
            && matches!(
                candidate.as_bytes()[end - 1],
                b'.' | b',' | b';' | b')' | b']'
            )
        {
            end -= 1;
        }
        let url = &candidate[..end];
        let mut link_style = base.clone();
        link_style.link_safe = is_safe_link(url);
        link_style.link = Some(url.to_owned());
        out.push(DocSpan {
            text: url.to_owned(),
            style: link_style,
        });
        rest = &candidate[end..];
    }
}

/// Extracts headings (`#`–`######`) from Markdown documents, or section/key anchors
/// for structured formats (JSON, YAML, TOML, Diff, CSV/TSV) for the Outline sidebar.
pub fn extract_outline(doc: &Document) -> Vec<OutlineEntry> {
    let mut entries = Vec::new();
    for block in &doc.blocks {
        if let DocBlock::Heading {
            level,
            source_line,
            spans,
        } = block
        {
            let title: String = spans.iter().map(|s| s.text.as_str()).collect();
            let trimmed = title.trim();
            if !trimmed.is_empty() {
                entries.push(OutlineEntry {
                    level: *level,
                    title: trimmed.to_owned(),
                    source_line: *source_line,
                });
            }
        }
    }
    if entries.is_empty() && doc.format != DocFormat::Markdown {
        extract_structured_outline(doc, &mut entries);
    }
    entries
}

/// Unescapes literal `\n`, `\r\n`, `\t`, and `\"` sequences commonly pasted from JSON/LLM output.
pub fn clean_llm_paste(text: &str) -> String {
    let escaped_newlines = text.matches("\\n").count();
    let real_newlines = text.bytes().filter(|&b| b == b'\n').count();
    let looks_like_win_path = text.len() >= 3
        && text.as_bytes()[0].is_ascii_alphabetic()
        && text.as_bytes()[1] == b':'
        && text.as_bytes()[2] == b'\\';
    if looks_like_win_path && escaped_newlines < 2 {
        return text.to_owned();
    }
    if escaped_newlines == 0 || (real_newlines > 0 && escaped_newlines < 2) {
        return text.to_owned();
    }

    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('r') => {
                    chars.next();
                    if chars.peek() == Some(&'\\') {
                        // Leave paired \r\n handled by next iteration
                    }
                }
                Some('t') => {
                    chars.next();
                    out.push('\t');
                }
                Some('"') => {
                    chars.next();
                    out.push('"');
                }
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                _ => out.push(ch),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Flattens `DocSpan` slices into plain text (useful for layout measurement and tests).
#[inline(never)]
pub fn spans_plain_text(spans: &[DocSpan]) -> String {
    let mut out = String::new();
    for s in spans {
        out.push_str(&s.text);
    }
    out
}
