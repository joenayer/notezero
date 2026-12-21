//! Headless JSON-RPC 2.0 MCP Server for NoteZero (`notezero --mcp`).
//! Zero external crates, 100% safe Rust, backed by NoteZero's canonical `src/core/` engines.

use crate::core::agent_tools::{clean_ai_output, format_json_pretty};
use crate::core::bookmarks::BookmarkSet;
use crate::core::cli::export_palette_for_theme;
use crate::core::diff_engine::compute_unified_diff;
use crate::core::encoding::{
    compute_stats, decode_bytes, encode_bytes, DecodeResult, Encoding, LineEnding,
};
use crate::core::find_in_files::{search_directory, validate_search_root, FindInFilesOptions};
use crate::core::macros::{parse_macro, replay_macro};
use crate::core::mcp_jail::McpPathJail;
use crate::core::mcp_json::{parse_json, JsonValue};
use crate::core::mcp_schema::MCP_TOOLS_LIST_JSON;
use crate::core::onenote::{is_onenote_extension, try_extract_onenote};
use crate::core::onenote_store::is_onestore_bytes;
use crate::core::reader::{detect_format, extract_outline, parse_document};
use crate::core::reader_html::export_html_with_palette;
use crate::core::search::{replace_all_mode, SearchMode, SearchOptions};
use crate::core::settings::ThemeMode;
use crate::core::text_ops::{
    convert_case, remove_duplicate_lines, remove_empty_lines, sort_lines, trim_trailing_whitespace,
    TextCase,
};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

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
fn obj(entries: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

#[inline(never)]
fn s(val: &str) -> JsonValue {
    JsonValue::Str(val.to_string())
}

#[inline(never)]
fn rpc_ok(id: JsonValue, result: JsonValue) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{},"result":{}}}"#,
        id.to_json_string(),
        result.to_json_string()
    )
}

#[inline(never)]
fn rpc_err(id: JsonValue, code: i64, message: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":{},"message":{}}}}}"#,
        id.to_json_string(),
        code,
        JsonValue::Str(message.to_string()).to_json_string()
    )
}

#[inline(never)]
fn tool_ok(text: String) -> JsonValue {
    obj(vec![
        (
            "content",
            JsonValue::Array(vec![obj(vec![
                ("type", s("text")),
                ("text", JsonValue::Str(text)),
            ])]),
        ),
        ("isError", JsonValue::Bool(false)),
    ])
}

#[inline(never)]
fn tool_err(msg: &str) -> JsonValue {
    obj(vec![
        (
            "content",
            JsonValue::Array(vec![obj(vec![("type", s("text")), ("text", s(msg))])]),
        ),
        ("isError", JsonValue::Bool(true)),
    ])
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
                JsonValue::Null,
                -32700,
                &format!("Parse error: {e}"),
            ))
        }
    };
    let id = req.get("id").cloned();
    let Some(method) = req.get("method").and_then(JsonValue::as_str) else {
        return Some(rpc_err(
            id.unwrap_or(JsonValue::Null),
            -32600,
            "Invalid Request: missing string 'method'",
        ));
    };

    // Notifications (no `id`) must not emit a response.
    let id = id?;

    match method {
        "initialize" => Some(rpc_ok(
            id,
            obj(vec![
                ("protocolVersion", s(MCP_PROTOCOL_VERSION)),
                ("capabilities", obj(vec![("tools", obj(vec![]))])),
                (
                    "serverInfo",
                    obj(vec![
                        ("name", s("notezero")),
                        ("version", s(env!("CARGO_PKG_VERSION"))),
                    ]),
                ),
            ]),
        )),
        "ping" => Some(rpc_ok(id, obj(vec![]))),
        "tools/list" => Some(format!(
            r#"{{"jsonrpc":"2.0","id":{},"result":{{"tools":{}}}}}"#,
            id.to_json_string(),
            MCP_TOOLS_LIST_JSON
        )),
        "tools/call" => {
            let params = req.get("params");
            let name = params
                .and_then(|p| p.get("name"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            let args = params
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or_else(|| obj(vec![]));
            Some(rpc_ok(id, dispatch_tool(name, &args, jail)))
        }
        _ => Some(rpc_err(id, -32601, &format!("Method not found: {method}"))),
    }
}

fn dispatch_tool(name: &str, args: &JsonValue, jail: &McpPathJail) -> JsonValue {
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

fn read_decoded(path: &str, jail: &McpPathJail) -> Result<(String, DecodeResult), String> {
    let bytes = read_checked_bytes(path, jail)?;
    if let Some(res) = try_extract_onenote(Some(path), &bytes) {
        let text = res.map_err(|e| format!("Failed to parse OneNote '{path}': {e}"))?;
        let decoded = DecodeResult {
            text: text.clone(),
            encoding: Encoding::Utf8,
            line_ending: LineEnding::Lf,
            lossy_ansi: false,
        };
        return Ok((text, decoded));
    }
    let decoded = decode_bytes(&bytes);
    Ok((decoded.text.clone(), decoded))
}

fn tool_read_file(args: &JsonValue, jail: &McpPathJail) -> JsonValue {
    let Some(path) = args.get("path").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'path'.");
    };
    let (text, decoded) = match read_decoded(path, jail) {
        Ok(v) => v,
        Err(e) => return tool_err(&e),
    };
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
    let stats = compute_stats(&text);
    tool_ok(format!(
        "# {path} ({:?}, {:?}, {} lines, {} words)\n{slice}",
        decoded.encoding, decoded.line_ending, stats.lines, stats.words
    ))
}

fn tool_search_files(args: &JsonValue, jail: &McpPathJail) -> JsonValue {
    let Some(root) = args.get("root").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'root'.");
    };
    let checked_root = match jail.check_read(root) {
        Ok(p) => p,
        Err(e) => return tool_err(&e),
    };
    let Some(query) = args.get("query").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'query'.");
    };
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
    let summary = search_directory(&opts, &[]);
    let mut out = String::new();
    for m in &summary.matches {
        out.push_str(&format!(
            "{}:{}:{}: {}\n",
            m.rel_path, m.line_1based, m.col_1based, m.line_text
        ));
    }
    out.push_str(&format!(
        "{} matches in {} files ({} searched)",
        summary.matches.len(),
        summary.files_matched,
        summary.files_searched
    ));
    tool_ok(out)
}

fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let existing_perms =
        crate::core::mcp_jail::ensure_writable_target(path).map_err(|e| e.to_string())?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("notezero");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for attempt in 0u32..16 {
        let tmp = parent.join(format!(".{stem}.nz-{pid}-{nanos}-{attempt}.tmp"));
        if let Ok(mut f) = OpenOptions::new().write(true).create_new(true).open(&tmp) {
            if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
                let _ = fs::remove_file(&tmp);
                return Err(format!("Failed writing temp file: {e}"));
            }
            drop(f);
            if let Some(perms) = existing_perms {
                let _ = fs::set_permissions(&tmp, perms);
            }
            if let Err(e) = fs::rename(&tmp, path) {
                let _ = fs::remove_file(&tmp);
                return Err(format!("Failed atomic rename: {e}"));
            }
            return Ok(());
        }
    }
    Err("Failed to allocate unique temporary file for atomic save".to_string())
}

fn tool_replace_in_file(args: &JsonValue, jail: &McpPathJail) -> JsonValue {
    let Some(path) = args.get("path").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'path'.");
    };
    if is_onenote_extension(Some(path)) {
        return tool_err("OneNote (.one/.onepkg) files are read-only in NoteZero and cannot be modified in place.");
    }
    let Some(query) = args.get("query").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'query'.");
    };
    let Some(replacement) = args.get("replacement").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'replacement'.");
    };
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
    let (updated, count) = replace_all_mode(&text, query, replacement, opts, mode);
    if dry_run {
        return tool_ok(format!(
            "dry_run: {count} replacement(s) would be applied to {path} (pass dry_run=false to write)"
        ));
    }
    if count > 0 {
        let (encoded, _) = encode_bytes(&updated, decoded.encoding, decoded.line_ending);
        let dest = write_target.as_deref().unwrap_or_else(|| Path::new(path));
        if let Err(e) = atomic_write_bytes(dest, &encoded) {
            return tool_err(&e);
        }
    }
    tool_ok(format!("applied: {count} replacement(s) written to {path}"))
}

fn tool_diff_files(args: &JsonValue, jail: &McpPathJail) -> JsonValue {
    let Some(left_path) = args.get("left_path").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'left_path'.");
    };
    let Some(right_path) = args.get("right_path").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'right_path'.");
    };
    let (left, _) = match read_decoded(left_path, jail) {
        Ok(v) => v,
        Err(e) => return tool_err(&e),
    };
    let (right, _) = match read_decoded(right_path, jail) {
        Ok(v) => v,
        Err(e) => return tool_err(&e),
    };
    let summary = compute_unified_diff(&left, &right, 3);
    tool_ok(summary.unified_text)
}

fn tool_export_html(args: &JsonValue, jail: &McpPathJail) -> JsonValue {
    let Some(path) = args.get("path").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'path'.");
    };
    let theme_str = args
        .get("theme")
        .and_then(JsonValue::as_str)
        .unwrap_or("light");
    let theme = ThemeMode::from_config(theme_str);
    let (text, _) = match read_decoded(path, jail) {
        Ok(v) => v,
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

fn tool_text_ops(args: &JsonValue) -> JsonValue {
    let Some(text) = args.get("text").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'text'.");
    };
    let Some(op) = args.get("op").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'op'.");
    };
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

fn tool_outline(args: &JsonValue, jail: &McpPathJail) -> JsonValue {
    let Some(path) = args.get("path").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'path'.");
    };
    let (text, _) = match read_decoded(path, jail) {
        Ok(v) => v,
        Err(e) => return tool_err(&e),
    };
    let doc = parse_document(&text, Some(path));
    let outline = extract_outline(&doc);
    if outline.is_empty() {
        return tool_ok(format!("No outline entries in {path}"));
    }
    let lines: Vec<String> = outline
        .iter()
        .map(|item| format!("L{} (h{}): {}", item.source_line, item.level, item.title))
        .collect();
    tool_ok(lines.join("\n"))
}

fn tool_run_macro(args: &JsonValue) -> JsonValue {
    let Some(text) = args.get("text").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'text'.");
    };
    let Some(script) = args.get("script").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'script'.");
    };
    let repeat = args
        .get("repeat")
        .and_then(JsonValue::as_i64)
        .unwrap_or(1)
        .max(0) as usize;
    let Some(m) = parse_macro(script) else {
        return tool_err("Invalid or empty .nzmacro script.");
    };
    let mut bm = BookmarkSet::default();
    tool_ok(replay_macro(text, &m, repeat, &mut bm))
}

fn tool_stats(args: &JsonValue, jail: &McpPathJail) -> JsonValue {
    let (text, label) = if let Some(path) = args.get("path").and_then(JsonValue::as_str) {
        match read_decoded(path, jail) {
            Ok((t, _)) => (t, Some(path)),
            Err(e) => return tool_err(&e),
        }
    } else if let Some(t) = args.get("text").and_then(JsonValue::as_str) {
        (t.to_string(), None)
    } else {
        return tool_err("Provide either 'path' or 'text'.");
    };
    let stats = compute_stats(&text);
    let fmt = detect_format(label, &text);
    tool_ok(format!(
        "format: {:?}\nlines: {}\nwords: {}\nchars: {}\nbytes: {}",
        fmt,
        stats.lines,
        stats.words,
        stats.chars,
        text.len()
    ))
}

fn tool_clean_ai(args: &JsonValue) -> JsonValue {
    let Some(text) = args.get("text").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'text'.");
    };
    let report = clean_ai_output(text);
    tool_ok(report.text)
}

fn tool_column_edit(args: &JsonValue) -> JsonValue {
    let Some(text) = args.get("text").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'text'.");
    };
    let Some(op) = args.get("op").and_then(JsonValue::as_str) else {
        return tool_err("Missing required parameter 'op'.");
    };
    let start_line = args
        .get("start_line")
        .and_then(JsonValue::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let end_line = args
        .get("end_line")
        .and_then(JsonValue::as_i64)
        .unwrap_or(start_line as i64)
        .max(0) as usize;
    let col = args
        .get("col")
        .and_then(JsonValue::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let end_col = args
        .get("end_col")
        .and_then(JsonValue::as_i64)
        .map(|v| v.max(0) as usize)
        .unwrap_or(col);
    let value = args.get("value").and_then(JsonValue::as_str).unwrap_or("");

    let mut mc = crate::core::multi_cursor::MultiCursorState::default();
    mc.set_column_rect(start_line, col, end_line, end_col);
    match op {
        "insert" => tool_ok(mc.apply_insert(text, value)),
        "backspace" => tool_ok(mc.apply_backspace(text)),
        "copy_block" => tool_ok(mc.copy_column_block(text)),
        "paste_block" => tool_ok(mc.paste_column_block(text, value)),
        other => tool_err(&format!(
            "Unsupported column op '{other}'. Use insert, backspace, copy_block, or paste_block."
        )),
    }
}
