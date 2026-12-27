//! Headless JSON-RPC 2.0 MCP Server for NoteZero (`notezero --mcp`).
//! Zero external crates, 100% safe Rust, backed by NoteZero's canonical `src/core/` engines.

use crate::core::agent_tools::{clean_ai_output, format_json_pretty};
use crate::core::bookmarks::BookmarkSet;
use crate::core::cli::export_palette_for_theme;
use crate::core::diff_engine::compute_unified_diff;
use crate::core::encoding::{
    compute_stats, decode_bytes, encode_bytes, DecodeResult, Encoding, LineEnding,
};
use crate::core::find_in_files::{
    search_directory, validate_search_query, validate_search_root, FindInFilesOptions,
};
use crate::core::macros::{parse_macro, replay_macro_checked, MAX_MACRO_OUTPUT_BYTES};
use crate::core::mcp_jail::McpPathJail;
use crate::core::mcp_json::{parse_json, write_escaped_str, JsonValue};
use crate::core::mcp_schema::mcp_tools_list_json;
use crate::core::onenote::{is_onenote_extension, try_extract_onenote};
use crate::core::onenote_store::is_onestore_bytes;
use crate::core::reader::{detect_format, extract_outline, parse_document};
use crate::core::reader_html::export_html_with_palette;
use crate::core::search::{replace_all_mode_bounded, SearchMode, SearchOptions};
use crate::core::settings::ThemeMode;
use crate::core::text_ops::{
    convert_case, remove_duplicate_lines, remove_empty_lines, sort_lines, trim_trailing_whitespace,
    TextCase,
};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
/// Hard byte cap (64 MiB) enforced before `fs::read` in MCP tools to prevent OOM.
pub const MAX_MCP_READ_BYTES: u64 = 64 * 1024 * 1024;

pub const MCP_TOOL_NAMES: &[&str] = &[
    "notezero_read_file",
    "notezero_search_files",
    "notezero_replace_in_file",
    "notezero_diff_files",
    "notezero_export_html",
    "notezero_text_ops",
    "notezero_document_outline",
    "notezero_run_macro",
    "notezero_stats",
    "notezero_clean_ai",
    "notezero_column_edit",
];

#[inline(never)]
fn rpc_ok_raw(id: &JsonValue, result_json: &str) -> String {
    let mut out = String::with_capacity(result_json.len() + 48);
    out.push_str(r#"{"jsonrpc":"2.0","id":"#);
    out.push_str(&id.to_json_string());
    out.push_str(r#","result":"#);
    out.push_str(result_json);
    out.push('}');
    out
}

#[inline(never)]
fn rpc_err(id: &JsonValue, code: i64, message: &str) -> String {
    let mut out = String::with_capacity(message.len() + 80);
    let _ = write!(
        out,
        r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":{code},"message":"#,
        id.to_json_string()
    );
    write_escaped_str(message, &mut out);
    out.push_str("}}");
    out
}

#[inline(never)]
fn tool_result(text: &str, is_error: bool) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(r#"{"content":[{"type":"text","text":"#);
    write_escaped_str(text, &mut out);
    out.push_str(if is_error {
        r#"}],"isError":true}"#
    } else {
        r#"}],"isError":false}"#
    });
    out
}

#[inline(never)]
fn tool_ok(text: String) -> String {
    tool_result(&text, false)
}

#[inline(never)]
fn tool_err(msg: &str) -> String {
    tool_result(msg, true)
}

#[inline(never)]
fn arg_str<'a>(args: &'a JsonValue, key: &str) -> Option<&'a str> {
    args.get(key).and_then(JsonValue::as_str)
}

#[inline(never)]
fn req_str<'a>(args: &'a JsonValue, key: &str) -> Result<&'a str, String> {
    arg_str(args, key).ok_or_else(|| tool_err(&format!("Missing required parameter '{key}'.")))
}

macro_rules! req {
    ($args:expr, $key:expr) => {
        match req_str($args, $key) {
            Ok(v) => v,
            Err(e) => return e,
        }
    };
}

/// Processes one newline-delimited JSON-RPC 2.0 request line (unrestricted paths).
/// Returns `None` for notifications (requests with no `id`) or blank lines.
pub fn handle_jsonrpc_line(line: &str) -> Option<String> {
    handle_jsonrpc_line_with_jail(line, &McpPathJail::unrestricted())
}

/// Processes one JSON-RPC 2.0 request line while enforcing canonicalized `McpPathJail` roots.
pub fn handle_jsonrpc_line_with_jail(line: &str, jail: &McpPathJail) -> Option<String> {
    let trimmed = line.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    let req = match parse_json(trimmed) {
        Ok(v) => v,
        Err(e) => {
            return Some(rpc_err(
                &JsonValue::Null,
                -32700,
                &format!("Parse error: {e}"),
            ))
        }
    };
    let id = req.get("id");
    let Some(method) = req.get("method").and_then(JsonValue::as_str) else {
        return Some(rpc_err(
            id.unwrap_or(&JsonValue::Null),
            -32600,
            "Invalid Request: missing string 'method'",
        ));
    };

    // Notifications (no `id`) must not emit a response.
    let id = id?;

    match method {
        "initialize" => Some(rpc_ok_raw(
            id,
            concat!(
                r#"{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"notezero","version":""#,
                env!("CARGO_PKG_VERSION"),
                r#""}}"#
            ),
        )),
        "ping" => Some(rpc_ok_raw(id, "{}")),
        "tools/list" => {
            let tools = mcp_tools_list_json();
            let mut res = String::with_capacity(tools.len() + 12);
            res.push_str(r#"{"tools":"#);
            res.push_str(&tools);
            res.push('}');
            Some(rpc_ok_raw(id, &res))
        }
        "tools/call" => {
            let params = req.get("params");
            let name = params
                .and_then(|p| p.get("name"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            let args = params
                .and_then(|p| p.get("arguments"))
                .unwrap_or(&JsonValue::Null);
            Some(rpc_ok_raw(id, &dispatch_tool(name, args, jail)))
        }
        _ => Some(rpc_err(id, -32601, &format!("Method not found: {method}"))),
    }
}

fn dispatch_tool(name: &str, args: &JsonValue, jail: &McpPathJail) -> String {
    match name {
        "notezero_read_file" => tool_read_file(args, jail),
        "notezero_search_files" => tool_search_files(args, jail),
        "notezero_replace_in_file" => tool_replace_in_file(args, jail),
        "notezero_diff_files" => tool_diff_files(args, jail),
        "notezero_export_html" => tool_export_html(args, jail),
        "notezero_text_ops" => tool_text_ops(args),
        "notezero_document_outline" => tool_outline(args, jail),
        "notezero_run_macro" => tool_run_macro(args),
        "notezero_stats" => tool_stats(args, jail),
        "notezero_clean_ai" => tool_clean_ai(args),
        "notezero_column_edit" => tool_column_edit(args),
        _ => tool_err(&format!(
            "Unknown tool '{name}'. Call tools/list to inspect available NoteZero tools."
        )),
    }
}

fn arg_bool(args: &JsonValue, key: &str, default: bool) -> bool {
    args.get(key)
        .and_then(JsonValue::as_bool)
        .unwrap_or(default)
}

fn parse_search_mode(args: &JsonValue) -> SearchMode {
    if arg_bool(args, "regex", false) {
        SearchMode::Regex
    } else if arg_bool(args, "extended", false) {
        SearchMode::Extended
    } else {
        SearchMode::Normal
    }
}

fn read_checked_bytes(path: &str, jail: &McpPathJail) -> Result<Vec<u8>, String> {
    let checked = jail.check_read(path)?;
    let meta = fs::metadata(&checked).map_err(|e| format!("Failed to stat '{path}': {e}"))?;
    if meta.len() > MAX_MCP_READ_BYTES {
        return Err(format!(
            "File '{path}' is {} bytes (exceeds {} MiB MCP read cap).",
            meta.len(),
            MAX_MCP_READ_BYTES / (1024 * 1024)
        ));
    }
    fs::read(&checked).map_err(|e| format!("Failed to read '{path}': {e}"))
}

fn read_decoded(path: &str, jail: &McpPathJail) -> Result<DecodeResult, String> {
    let bytes = read_checked_bytes(path, jail)?;
    if let Some(res) = try_extract_onenote(Some(path), &bytes) {
        let text = res.map_err(|e| format!("Failed to parse OneNote '{path}': {e}"))?;
        return Ok(DecodeResult {
            text,
            encoding: Encoding::Utf8,
            line_ending: LineEnding::Lf,
            lossy_ansi: false,
        });
    }
    Ok(decode_bytes(&bytes))
}

fn tool_read_file(args: &JsonValue, jail: &McpPathJail) -> String {
    let path = req!(args, "path");
    let decoded = match read_decoded(path, jail) {
        Ok(v) => v,
        Err(e) => return tool_err(&e),
    };
    let text = &decoded.text;
    let start = args
        .get("start_line")
        .and_then(JsonValue::as_i64)
        .unwrap_or(1)
        .max(1) as usize;
    let end = args
        .get("end_line")
        .and_then(JsonValue::as_i64)
        .map(|v| v.max(1) as usize);
    let lines: Vec<&str> = text.lines().collect();
    let from = start.saturating_sub(1).min(lines.len());
    let to = end.map_or(lines.len(), |e| e.min(lines.len()));
    let slice = if from <= to {
        lines[from..to].join("\n")
    } else {
        String::new()
    };
    let stats = compute_stats(text);
    tool_ok(format!(
        "# {path} ({}, {}, {} lines, {} words)\n{slice}",
        decoded.encoding.display_name(),
        decoded.line_ending.short_name(),
        stats.lines,
        stats.words
    ))
}

fn tool_search_files(args: &JsonValue, jail: &McpPathJail) -> String {
    let root = req!(args, "root");
    let checked_root = match jail.check_read(root) {
        Ok(p) => p,
        Err(e) => return tool_err(&e),
    };
    let query = req!(args, "query");
    let inc = args
        .get("include")
        .and_then(JsonValue::as_str)
        .unwrap_or("");
    let exc = args
        .get("exclude")
        .and_then(JsonValue::as_str)
        .unwrap_or("");

    let mode = parse_search_mode(args);
    if let Err(err) = validate_search_root(&checked_root) {
        return tool_err(&err);
    }
    let mut opts = FindInFilesOptions::new(checked_root, query);
    opts.include_globs = inc.to_string();
    opts.exclude_globs = exc.to_string();
    opts.search_opts = SearchOptions {
        case_sensitive: arg_bool(args, "case_sensitive", false),
        whole_word: arg_bool(args, "whole_word", false),
        wrap_around: true,
    };
    opts.mode = mode;
    if let Err(err) = validate_search_query(&opts) {
        return tool_err(err);
    }
    let summary = search_directory(&opts, &[]);
    let mut out = String::new();
    for m in &summary.matches {
        let _ = writeln!(
            out,
            "{}:{}:{}: {}",
            m.rel_path, m.line_1based, m.col_1based, m.line_text
        );
    }
    let _ = write!(
        out,
        "{} matches in {} files ({} searched)",
        summary.matches.len(),
        summary.files_matched,
        summary.files_searched
    );
    tool_ok(out)
}

fn tool_replace_in_file(args: &JsonValue, jail: &McpPathJail) -> String {
    let path = req!(args, "path");
    if is_onenote_extension(Some(path)) {
        return tool_err("OneNote (.one/.onepkg) files are read-only in NoteZero and cannot be modified in place.");
    }
    let query = req!(args, "query");
    let replacement = req!(args, "replacement");
    let dry_run = args
        .get("dry_run")
        .and_then(JsonValue::as_bool)
        .unwrap_or(true);
    let write_target = if dry_run {
        None
    } else {
        match jail.check_write(path) {
            Ok(p) => Some(p),
            Err(e) => return tool_err(&e),
        }
    };
    let raw = match read_checked_bytes(path, jail) {
        Ok(v) => v,
        Err(e) => return tool_err(&e),
    };
    if is_onestore_bytes(&raw) {
        return tool_err("OneNote (.one/.onepkg) files are read-only in NoteZero and cannot be modified in place.");
    }
    let decoded = decode_bytes(&raw);
    let text = decoded.text.clone();
    let mode = parse_search_mode(args);
    let opts = SearchOptions {
        case_sensitive: arg_bool(args, "case_sensitive", false),
        whole_word: arg_bool(args, "whole_word", false),
        wrap_around: true,
    };
    let (updated, count) = match replace_all_mode_bounded(
        &text,
        query,
        replacement,
        opts,
        mode,
        MAX_MCP_READ_BYTES as usize,
    ) {
        Ok(v) => v,
        Err(e) => return tool_err(&e),
    };
    if dry_run {
        return tool_ok(format!(
            "dry_run: {count} replacement(s) would be applied to {path} (pass dry_run=false to write)"
        ));
    }
    if count > 0 {
        let (encoded, lossy) = encode_bytes(&updated, decoded.encoding, decoded.line_ending);
        if lossy {
            return tool_err(
                "refused lossy ANSI write: replacement contains non-Windows-1252 characters; convert file to UTF-8 first",
            );
        }
        let dest = write_target.as_deref().unwrap_or_else(|| Path::new(path));
        if let Err(e) = crate::core::mcp_jail::atomic_write_export_file(dest, &encoded) {
            return tool_err(&e.to_string());
        }
    }
    tool_ok(format!("applied: {count} replacement(s) written to {path}"))
}

fn tool_diff_files(args: &JsonValue, jail: &McpPathJail) -> String {
    let left_path = req!(args, "left_path");
    let right_path = req!(args, "right_path");
    let left = match read_decoded(left_path, jail) {
        Ok(v) => v.text,
        Err(e) => return tool_err(&e),
    };
    let right = match read_decoded(right_path, jail) {
        Ok(v) => v.text,
        Err(e) => return tool_err(&e),
    };
    let summary = compute_unified_diff(&left, &right, 3);
    tool_ok(summary.unified_text)
}

fn tool_export_html(args: &JsonValue, jail: &McpPathJail) -> String {
    let path = req!(args, "path");
    let theme_str = args
        .get("theme")
        .and_then(JsonValue::as_str)
        .unwrap_or("light");
    let theme = ThemeMode::from_config(theme_str);
    let text = match read_decoded(path, jail) {
        Ok(v) => v.text,
        Err(e) => return tool_err(&e),
    };
    let doc = parse_document(&text, Some(path));
    let title = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("NoteZero");
    let palette = export_palette_for_theme(theme);
    let html = export_html_with_palette(&doc, title, &palette);
    tool_ok(html)
}

fn tool_text_ops(args: &JsonValue) -> String {
    let text = req!(args, "text");
    let op = req!(args, "op");
    let out = match op {
        "sort_asc" => sort_lines(text, 0, text.len(), false).text,
        "sort_desc" => sort_lines(text, 0, text.len(), true).text,
        "dedupe" => remove_duplicate_lines(text, 0, text.len()).0.text,
        "remove_empty" => remove_empty_lines(text, 0, text.len()).0.text,
        "trim_trailing" => trim_trailing_whitespace(text).0,
        "upper" => convert_case(text, 0, text.len(), TextCase::Upper).text,
        "lower" => convert_case(text, 0, text.len(), TextCase::Lower).text,
        "title" => convert_case(text, 0, text.len(), TextCase::Title).text,
        "clean_ai" => clean_ai_output(text).text,
        "format_json" => match format_json_pretty(text) {
            Some(pretty) => pretty,
            None => return tool_err("Invalid JSON input for format_json."),
        },
        _ => {
            return tool_err(
                "Unknown op. Supported: sort_asc, sort_desc, dedupe, remove_empty, trim_trailing, upper, lower, title, clean_ai, format_json.",
            )
        }
    };
    tool_ok(out)
}

fn tool_outline(args: &JsonValue, jail: &McpPathJail) -> String {
    let path = req!(args, "path");
    let text = match read_decoded(path, jail) {
        Ok(v) => v.text,
        Err(e) => return tool_err(&e),
    };
    let doc = parse_document(&text, Some(path));
    let outline = extract_outline(&doc);
    if outline.is_empty() {
        return tool_ok(format!("No outline entries in {path}"));
    }
    let mut out = String::new();
    for (i, item) in outline.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let _ = write!(
            out,
            "L{} (h{}): {}",
            item.source_line, item.level, item.title
        );
    }
    tool_ok(out)
}

fn arg_usize(args: &JsonValue, key: &str, default: usize) -> usize {
    args.get(key)
        .and_then(JsonValue::as_i64)
        .map(|v| v.max(0) as usize)
        .unwrap_or(default)
}

fn tool_run_macro(args: &JsonValue) -> String {
    let text = req!(args, "text");
    let script = req!(args, "script");
    let repeat = arg_usize(args, "repeat", 1);
    let Some(m) = parse_macro(script) else {
        return tool_err("Invalid or empty .nzmacro script.");
    };
    let mut bm = BookmarkSet::default();
    match replay_macro_checked(text, &m, repeat, &mut bm, MAX_MACRO_OUTPUT_BYTES) {
        Ok(out) => tool_ok(out),
        Err(e) => tool_err(&e),
    }
}

fn tool_stats(args: &JsonValue, jail: &McpPathJail) -> String {
    let (text, label) = if let Some(path) = arg_str(args, "path") {
        match read_decoded(path, jail) {
            Ok(d) => (d.text, Some(path)),
            Err(e) => return tool_err(&e),
        }
    } else if let Some(t) = arg_str(args, "text") {
        (t.to_string(), None)
    } else {
        return tool_err("Provide either 'path' or 'text'.");
    };
    let stats = compute_stats(&text);
    let fmt = detect_format(label, &text);
    tool_ok(format!(
        "format: {}\nlines: {}\nwords: {}\nchars: {}\nbytes: {}",
        fmt.badge(),
        stats.lines,
        stats.words,
        stats.chars,
        text.len()
    ))
}

fn tool_clean_ai(args: &JsonValue) -> String {
    let text = req!(args, "text");
    let report = clean_ai_output(text);
    tool_ok(report.text)
}

fn tool_column_edit(args: &JsonValue) -> String {
    let text = req!(args, "text");
    let op = req!(args, "op");
    let start_line = arg_usize(args, "start_line", 0);
    let col = arg_usize(args, "col", 0);
    let rect = crate::core::multi_cursor::ColumnRect {
        top_line: start_line,
        bottom_line: arg_usize(args, "end_line", start_line),
        left_col: col,
        right_col: arg_usize(args, "end_col", col),
    };
    let value = arg_str(args, "value").unwrap_or("");
    match crate::core::multi_cursor::run_column_edit_checked(
        text,
        op,
        rect,
        value,
        MAX_MACRO_OUTPUT_BYTES,
    ) {
        Ok(out) => tool_ok(out),
        Err(e) => tool_err(&e),
    }
}
