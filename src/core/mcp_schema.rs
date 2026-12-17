//! Tool catalog & JSON Schema definitions for NoteZero's MCP server (`notezero --mcp`).

use crate::core::mcp_json::JsonValue;

fn obj(entries: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

fn s(val: &str) -> JsonValue {
    JsonValue::Str(val.to_string())
}

fn prop(ty: &str, desc: &str) -> JsonValue {
    obj(vec![("type", s(ty)), ("description", s(desc))])
}

fn tool_def(
    name: &str,
    desc: &str,
    props: Vec<(&str, JsonValue)>,
    required: &[&str],
    read_only: bool,
    destructive: bool,
) -> JsonValue {
    obj(vec![
        ("name", s(name)),
        ("description", s(desc)),
        (
            "inputSchema",
            obj(vec![
                ("type", s("object")),
                ("properties", obj(props)),
                (
                    "required",
                    JsonValue::Array(required.iter().map(|r| s(r)).collect()),
                ),
            ]),
        ),
        (
            "annotations",
            obj(vec![
                ("readOnlyHint", JsonValue::Bool(read_only)),
                ("destructiveHint", JsonValue::Bool(destructive)),
                ("idempotentHint", JsonValue::Bool(read_only)),
                ("openWorldHint", JsonValue::Bool(false)),
            ]),
        ),
    ])
}

/// Builds the full `tools/list` JSON array for NoteZero's 10 MCP tools.
pub(crate) fn build_tools_catalog() -> JsonValue {
    JsonValue::Array(vec![
        tool_def(
            "notezero_read_file",
            "Read a text file with automatic encoding detection and optional 1-based line slicing.",
            vec![
                ("path", prop("string", "Absolute or relative file path")),
                ("start_line", prop("integer", "Optional 1-based start line")),
                ("end_line", prop("integer", "Optional 1-based inclusive end line")),
            ],
            &["path"],
            true,
            false,
        ),
        tool_def(
            "notezero_search_files",
            "Recursively search a directory with glob include/exclude filters, case, whole-word, regex, or extended escapes.",
            vec![
                ("root", prop("string", "Root directory to search")),
                ("query", prop("string", "Search query or regex pattern")),
                ("include", prop("string", "Comma/semicolon include globs (e.g. '*.rs,*.md')")),
                ("exclude", prop("string", "Comma/semicolon exclude globs")),
                ("case_sensitive", prop("boolean", "Case-sensitive search")),
                ("whole_word", prop("boolean", "Whole-word matching")),
                ("regex", prop("boolean", "Use pure-Rust regex engine")),
                ("extended", prop("boolean", "Interpret \\n, \\r, \\t escapes")),
            ],
            &["root", "query"],
            true,
            false,
        ),
        tool_def(
            "notezero_replace_in_file",
            "Search-and-replace in a file (defaults to dry_run=true preview; set dry_run=false for atomic save).",
            vec![
                ("path", prop("string", "Target file path")),
                ("query", prop("string", "Search query or regex")),
                ("replacement", prop("string", "Replacement string (supports $1 backrefs in regex mode)")),
                ("case_sensitive", prop("boolean", "Case-sensitive search")),
                ("whole_word", prop("boolean", "Whole-word matching")),
                ("regex", prop("boolean", "Use regex mode")),
                ("extended", prop("boolean", "Use extended escape mode")),
                ("dry_run", prop("boolean", "Preview without writing disk (default true)")),
            ],
            &["path", "query", "replacement"],
            false,
            true,
        ),
        tool_def(
            "notezero_diff_files",
            "Compute a unified diff between two files.",
            vec![
                ("left_path", prop("string", "Original file path")),
                ("right_path", prop("string", "Modified file path")),
            ],
            &["left_path", "right_path"],
            true,
            false,
        ),
        tool_def(
            "notezero_export_html",
            "Export any of NoteZero's 19 supported document formats to XSS-safe offline HTML5.",
            vec![
                ("path", prop("string", "Input file path")),
                ("theme", prop("string", "Theme: light, dark, or paper (default light)")),
            ],
            &["path"],
            true,
            false,
        ),
        tool_def(
            "notezero_text_ops",
            "Transform text using sort_asc, sort_desc, dedupe, remove_empty, trim_trailing, upper, lower, title, clean_ai, or format_json.",
            vec![
                ("text", prop("string", "Input text")),
                ("op", prop("string", "Operation name")),
            ],
            &["text", "op"],
            true,
            false,
        ),
        tool_def(
            "notezero_document_outline",
            "Extract structured headings, sections, JSON keys, or log error outline from a file.",
            vec![("path", prop("string", "Input file path"))],
            &["path"],
            true,
            false,
        ),
        tool_def(
            "notezero_run_macro",
            "Replay a NoteZero .nzmacro script against input text.",
            vec![
                ("text", prop("string", "Input text")),
                ("script", prop("string", "NoteZero .nzmacro script")),
                ("repeat", prop("integer", "Repeat count (default 1, max 10000)")),
            ],
            &["text", "script"],
            true,
            false,
        ),
        tool_def(
            "notezero_stats",
            "Compute exact line, word, character, and byte counts for a file or string.",
            vec![
                ("path", prop("string", "Optional file path")),
                ("text", prop("string", "Optional raw text (used if path omitted)")),
            ],
            &[],
            true,
            false,
        ),
        tool_def(
            "notezero_clean_ai",
            "Strip invisible zero-width characters, AI chat preambles, excess blank lines, and trailing whitespace.",
            vec![("text", prop("string", "Input text to clean"))],
            &["text"],
            true,
            false,
        ),
    ])
}
