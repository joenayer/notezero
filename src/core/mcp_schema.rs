//! Compact JSON Schema catalog for NoteZero's MCP tools (`notezero --mcp`).
//! Encodes repetitive JSON Schema / annotation boilerplate in a single `&'static str`
//! (zero pointer relocations) and expands on demand in `tools/list`.

const TOOL_SCHEMA_LINES: &str = concat!(
    "notezero_read_file|Read file with encoding detection and optional 1-based line range.|path:s*,start_line:i,end_line:i|R\n",
    "notezero_search_files|Recursive directory search with globs, case, whole-word, regex, or escapes.|root:s*,query:s*,include:s,exclude:s,case_sensitive:b,whole_word:b,regex:b,extended:b|R\n",
    "notezero_replace_in_file|Search-and-replace in a file (dry_run=true default; dry_run=false saves atomically).|path:s*,query:s*,replacement:s*,case_sensitive:b,whole_word:b,regex:b,extended:b,dry_run:b|M\n",
    "notezero_diff_files|Unified diff between two files.|left_path:s*,right_path:s*|R\n",
    "notezero_export_html|Export any supported format to XSS-safe offline HTML5.|path:s*,theme:s|R\n",
    "notezero_text_ops|Transform text: sort_asc, sort_desc, dedupe, remove_empty, trim_trailing, upper, lower, title, clean_ai, format_json.|text:s*,op:s*|R\n",
    "notezero_document_outline|Extract headings, sections, JSON keys, or log error outline.|path:s*|R\n",
    "notezero_run_macro|Replay a .nzmacro script against input text.|text:s*,script:s*,repeat:i|R\n",
    "notezero_stats|Exact line, word, character, and byte counts for a file or string.|path:s,text:s|R\n",
    "notezero_clean_ai|Strip zero-width chars, AI preambles, excess blank lines, and trailing spaces.|text:s*|R\n",
    "notezero_column_edit|Multi-cursor & column block editing (insert, backspace, copy_block, paste_block).|text:s*,op:s*,start_line:i*,end_line:i*,col:i*,end_col:i,value:s|R",
);

/// Builds the JSON array string for MCP `tools/list`.
pub(crate) fn mcp_tools_list_json() -> String {
    let mut out = String::with_capacity(4096);
    out.push('[');
    for (idx, line) in TOOL_SCHEMA_LINES.split('\n').enumerate() {
        let mut cols = line.split('|');
        let (Some(name), Some(desc), Some(props), Some(mode)) =
            (cols.next(), cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if idx > 0 {
            out.push(',');
        }
        out.push_str(r#"{"name":""#);
        out.push_str(name);
        out.push_str(r#"","description":""#);
        out.push_str(desc);
        out.push_str(r#"","inputSchema":{"type":"object","properties":{"#);
        let mut req = String::new();
        for (p_idx, spec) in props.split(',').enumerate() {
            if spec.is_empty() {
                continue;
            }
            if p_idx > 0 {
                out.push(',');
            }
            let (pname, kind_raw) = spec.split_once(':').unwrap_or((spec, "s"));
            let (kind, required) = match kind_raw.strip_suffix('*') {
                Some(k) => (k, true),
                None => (kind_raw, false),
            };
            let ty = match kind {
                "i" => "integer",
                "b" => "boolean",
                _ => "string",
            };
            out.push('"');
            out.push_str(pname);
            out.push_str(r#"":{"type":""#);
            out.push_str(ty);
            out.push_str(r#""}"#);
            if required {
                if !req.is_empty() {
                    req.push(',');
                }
                req.push('"');
                req.push_str(pname);
                req.push('"');
            }
        }
        out.push_str(r#"},"required":["#);
        out.push_str(&req);
        out.push_str(if mode == "M" {
            r#"]},"annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":false,"openWorldHint":false}}"#
        } else {
            r#"]},"annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}}"#
        });
    }
    out.push(']');
    out
}
