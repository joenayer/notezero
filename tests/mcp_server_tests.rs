//! TDD integration tests for NoteZero's headless JSON-RPC 2.0 MCP server (`src/core/mcp_server.rs`).

use notezero::core::mcp_json::{parse_json, JsonValue};
use notezero::core::mcp_server::{handle_jsonrpc_line, MCP_PROTOCOL_VERSION, MCP_TOOL_NAMES};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("notezero_mcp_{tag}_{nanos}"));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn call_rpc(req: &str) -> JsonValue {
    let resp = handle_jsonrpc_line(req).expect("request with id must yield a response");
    parse_json(&resp).expect("server response must be valid JSON")
}

#[test]
fn mcp_lifecycle_initialize_ping_notifications_and_tools_list() {
    let init = call_rpc(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#,
    );
    assert_eq!(init.get("id").and_then(JsonValue::as_i64), Some(1));
    assert_eq!(
        init.get("result")
            .and_then(|r| r.get("protocolVersion"))
            .and_then(JsonValue::as_str),
        Some(MCP_PROTOCOL_VERSION)
    );
    assert_eq!(
        init.get("result")
            .and_then(|r| r.get("serverInfo"))
            .and_then(|s| s.get("name"))
            .and_then(JsonValue::as_str),
        Some("notezero")
    );

    // Notification (no id) must return None (no response on stdio).
    assert!(
        handle_jsonrpc_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none()
    );

    // Ping (including UTF-8 BOM prefix as emitted by Windows PowerShell pipes)
    let ping = call_rpc("\u{feff}{\"jsonrpc\":\"2.0\",\"id\":\"p1\",\"method\":\"ping\"}");
    assert!(ping.get("result").is_some());

    // tools/list must expose all 10 tools with inputSchema and annotations
    let list = call_rpc(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
    let tools = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(JsonValue::as_array)
        .expect("tools array");
    assert_eq!(tools.len(), MCP_TOOL_NAMES.len());
    assert_eq!(tools.len(), 11);
    for tool in tools {
        let name = tool.get("name").and_then(JsonValue::as_str).unwrap_or("");
        assert!(MCP_TOOL_NAMES.contains(&name), "unexpected tool {name}");
        assert!(tool.get("inputSchema").is_some());
        assert!(tool.get("annotations").is_some());
    }
}

#[test]
fn mcp_tools_read_search_replace_diff_export_text_ops_outline_macro_stats_clean() {
    let dir = temp_dir("tools");
    let file_a = dir.join("alpha.md");
    let file_b = dir.join("beta.md");
    fs::write(&file_a, "# Title\n\nHello foo world\nSecond line\n").expect("write a");
    fs::write(&file_b, "# Title\n\nHello bar world\nSecond line\n").expect("write b");

    let pa = file_a.to_string_lossy().replace('\\', "\\\\");
    let pb = file_b.to_string_lossy().replace('\\', "\\\\");
    let pdir = dir.to_string_lossy().replace('\\', "\\\\");

    // 1. read_file
    let r1 = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{{"name":"notezero_read_file","arguments":{{"path":"{pa}","start_line":1,"end_line":3}}}}}}"#
    ));
    let t1 = r1["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t1.contains("Hello foo world"));
    assert!(!t1.contains("Second line"));

    // 2. search_files
    let r2 = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{{"name":"notezero_search_files","arguments":{{"root":"{pdir}","query":"foo","include":"*.md"}}}}}}"#
    ));
    let t2 = r2["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t2.contains("alpha.md:3:7:"));

    // 3. replace_in_file (dry_run default true -> does NOT modify disk)
    let r3 = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{pa}","query":"foo","replacement":"baz"}}}}}}"#
    ));
    let t3 = r3["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t3.contains("dry_run"));
    assert!(fs::read_to_string(&file_a)
        .unwrap_or_default()
        .contains("foo"));

    // 3b. replace_in_file (dry_run false -> atomically updates file)
    let _r3b = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{pa}","query":"foo","replacement":"baz","dry_run":false}}}}}}"#
    ));
    assert!(fs::read_to_string(&file_a)
        .unwrap_or_default()
        .contains("baz"));

    // 4. diff_files
    let r4 = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{{"name":"notezero_diff_files","arguments":{{"left_path":"{pa}","right_path":"{pb}"}}}}}}"#
    ));
    let t4 = r4["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t4.contains("-Hello baz world") && t4.contains("+Hello bar world"));

    // 5. export_html
    let r5 = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":15,"method":"tools/call","params":{{"name":"notezero_export_html","arguments":{{"path":"{pa}","theme":"dark"}}}}}}"#
    ));
    let t5 = r5["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t5.contains("<!DOCTYPE html>") && t5.contains("Title"));

    // 6. text_ops
    let r6 = call_rpc(
        r#"{"jsonrpc":"2.0","id":16,"method":"tools/call","params":{"name":"notezero_text_ops","arguments":{"text":"b\na\na\n","op":"sort_asc"}}}"#,
    );
    let t6 = r6["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t6.starts_with("a\na\nb"));

    // 7. document_outline
    let r7 = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":17,"method":"tools/call","params":{{"name":"notezero_document_outline","arguments":{{"path":"{pa}"}}}}}}"#
    ));
    let t7 = r7["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t7.contains("Title"));

    // 8. run_macro
    let r8 = call_rpc(
        r##"{"jsonrpc":"2.0","id":18,"method":"tools/call","params":{"name":"notezero_run_macro","arguments":{"text":"  hello  \n\nworld","script":"# NoteZero Macro\nname=t\nline_op|trim_trailing\nline_op|remove_empty\ncase|upper\n"}}}"##,
    );
    let t8 = r8["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert_eq!(t8, "  HELLO\nWORLD");

    // 9. stats
    let r9 = call_rpc(
        r#"{"jsonrpc":"2.0","id":19,"method":"tools/call","params":{"name":"notezero_stats","arguments":{"text":"one two\nthree"}}}"#,
    );
    let t9 = r9["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t9.contains("lines: 2") && t9.contains("words: 3"));

    // 10. clean_ai
    let r10 = call_rpc(
        r#"{"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":"notezero_clean_ai","arguments":{"text":"Sure! Here is the code:\n\n# Heading\u200B\n"}}}"#,
    );
    let t10 = r10["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(t10.contains("# Heading") && !t10.contains("Sure!"));

    // 11. column_edit (multi-cursor insert + rectangular copy)
    let r11 = call_rpc(
        r#"{"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"notezero_column_edit","arguments":{"text":"a\nb\nc","op":"insert","start_line":0,"end_line":2,"col":0,"value":"- "}}}"#,
    );
    assert_eq!(
        r11["result"]["content"][0]["text"].as_str(),
        Some("- a\n- b\n- c")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_error_handling_parse_error_unknown_method_and_unknown_tool() {
    let e1 = call_rpc("{not valid json");
    assert_eq!(e1["error"]["code"].as_i64(), Some(-32700));

    let e2 = call_rpc(r#"{"jsonrpc":"2.0","id":99,"method":"no/such/method"}"#);
    assert_eq!(e2["error"]["code"].as_i64(), Some(-32601));

    let e3 = call_rpc(
        r#"{"jsonrpc":"2.0","id":100,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
    );
    assert_eq!(e3["result"]["isError"].as_bool(), Some(true));
}

#[test]
fn mcp_enforces_read_size_cap_and_extensionless_onenote_write_guard() {
    use notezero::core::mcp_server::MAX_MCP_READ_BYTES;
    const GUID_FILE_TYPE_ONE: [u8; 16] = [
        0xE4, 0x52, 0x5C, 0x7B, 0x8C, 0xD8, 0xA7, 0x4D, 0xAE, 0xB1, 0x53, 0x78, 0xD0, 0x29, 0x96,
        0xD3,
    ];

    let dir = temp_dir("hardening");

    // 1. Oversized file (> MAX_MCP_READ_BYTES) is rejected BEFORE fs::read via sparse file
    let big = dir.join("huge.txt");
    let f = fs::File::create(&big).expect("create sparse file");
    f.set_len(MAX_MCP_READ_BYTES + 1)
        .expect("set sparse length");
    drop(f);
    let big_esc = big.to_str().unwrap().replace('\\', "\\\\");
    let r_big = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":301,"method":"tools/call","params":{{"name":"notezero_read_file","arguments":{{"path":"{big_esc}"}}}}}}"#
    ));
    assert_eq!(r_big["result"]["isError"].as_bool(), Some(true));
    let msg_big = r_big["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        msg_big.contains("MCP read cap"),
        "expected MCP read cap error, got: {msg_big}"
    );

    // 2. Extensionless OneNote binary (valid MS-ONESTORE magic bytes, .txt extension)
    //    must be refused by notezero_replace_in_file so it cannot be corrupted in place.
    let fake_one = dir.join("disguised_notebook.txt");
    let mut one_bytes = vec![0u8; 1024];
    const GUID_FILE_FORMAT: [u8; 16] = [
        0x3F, 0xDD, 0x9A, 0x10, 0x1B, 0x91, 0xF5, 0x49, 0xA5, 0xD0, 0x17, 0x91, 0xED, 0xC8, 0xAE,
        0xD8,
    ];
    one_bytes[0..16].copy_from_slice(&GUID_FILE_TYPE_ONE);
    one_bytes[48..64].copy_from_slice(&GUID_FILE_FORMAT);
    fs::write(&fake_one, &one_bytes).expect("write disguised onenote");
    let one_esc = fake_one.to_str().unwrap().replace('\\', "\\\\");
    let r_one = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":302,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{one_esc}","query":"a","replacement":"b","dry_run":false}}}}}}"#
    ));
    assert_eq!(r_one["result"]["isError"].as_bool(), Some(true));
    let msg_one = r_one["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        msg_one.contains("read-only"),
        "expected read-only OneNote refusal, got: {msg_one}"
    );
    // Verify file bytes were not modified
    assert_eq!(fs::read(&fake_one).unwrap(), one_bytes);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_replace_in_file_refuses_readonly_target_without_atomic_rename_bypass() {
    let dir = temp_dir("readonly_guard");
    let target = dir.join("immutable.txt");
    let original = "IMMUTABLE_CONTENT\n";
    fs::write(&target, original).expect("write immutable fixture");

    // Mark file read-only cross-platform (chmod 0444 on Unix, FILE_ATTRIBUTE_READONLY on Windows)
    let orig_perms = fs::metadata(&target).expect("metadata").permissions();
    let mut ro = orig_perms.clone();
    ro.set_readonly(true);
    fs::set_permissions(&target, ro).expect("set readonly");
    assert!(fs::metadata(&target)
        .expect("meta")
        .permissions()
        .readonly());

    let target_esc = target.to_str().unwrap().replace('\\', "\\\\");

    // dry_run=true may still preview read-only files without writing
    let r_dry = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":401,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{target_esc}","query":"IMMUTABLE_CONTENT","replacement":"MUTATED_CONTENT","dry_run":true}}}}}}"#
    ));
    assert_eq!(r_dry["result"]["isError"].as_bool(), Some(false));

    // dry_run=false MUST fail loudly with a read-only/permission error and leave content + mode intact
    let r_write = call_rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":402,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{target_esc}","query":"IMMUTABLE_CONTENT","replacement":"MUTATED_CONTENT","dry_run":false}}}}}}"#
    ));
    assert_eq!(
        r_write["result"]["isError"].as_bool(),
        Some(true),
        "expected isError=true for read-only file, got: {r_write:?}"
    );
    let err_text = r_write["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(
        err_text.to_lowercase().contains("read-only")
            || err_text.to_lowercase().contains("permission"),
        "expected read-only/permission diagnostic, got: {err_text}"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read immutable"),
        original,
        "read-only file contents must remain untouched"
    );
    assert!(
        fs::metadata(&target)
            .expect("meta after")
            .permissions()
            .readonly(),
        "read-only file permissions must remain intact"
    );

    // Restore original permissions so cleanup succeeds on Windows and Linux
    let _ = fs::set_permissions(&target, orig_perms);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ensure_writable_target_allows_new_and_writable_rejects_readonly() {
    use notezero::core::mcp_jail::ensure_writable_target;

    let dir = temp_dir("writable_target_helper");

    // 1. Non-existent target returns Ok(None) (creating new file is allowed)
    let fresh = dir.join("brand_new.txt");
    assert!(ensure_writable_target(&fresh)
        .expect("fresh path")
        .is_none());

    // 2. Existing writable target returns Ok(Some(perms)) without modifying contents
    let writable = dir.join("writable.txt");
    fs::write(&writable, "keep-me").expect("write writable");
    assert!(ensure_writable_target(&writable)
        .expect("writable path")
        .is_some());
    assert_eq!(fs::read_to_string(&writable).unwrap(), "keep-me");

    // 3. Existing read-only target returns Err(PermissionDenied)
    let orig_perms = fs::metadata(&writable).expect("meta").permissions();
    let mut ro = orig_perms.clone();
    ro.set_readonly(true);
    fs::set_permissions(&writable, ro).expect("set readonly");
    let err = ensure_writable_target(&writable).expect_err("must reject readonly");
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

    let _ = fs::set_permissions(&writable, orig_perms);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn issue_90_mcp_run_macro_rejects_exponential_output_expansion() {
    // Exact repro from #90: repeat=25 doubles "a" -> 32 MiB without output cap.
    let r = call_rpc(
        r#"{"jsonrpc":"2.0","id":501,"method":"tools/call","params":{"name":"notezero_run_macro","arguments":{"text":"a","script":"replace_all|a|aa|0|0|normal\n","repeat":25}}}"#,
    );
    assert_eq!(
        r["result"]["isError"].as_bool(),
        Some(true),
        "expected isError=true for exponential macro expansion, got len={}",
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .len()
    );
    let msg = r["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        msg.to_lowercase().contains("limit") || msg.to_lowercase().contains("exceed"),
        "expected safety limit diagnostic, got: {msg}"
    );

    // Legitimate small repeat still succeeds.
    let ok = call_rpc(
        r#"{"jsonrpc":"2.0","id":502,"method":"tools/call","params":{"name":"notezero_run_macro","arguments":{"text":"a","script":"replace_all|a|aa|0|0|normal\n","repeat":4}}}"#,
    );
    assert_eq!(ok["result"]["isError"].as_bool(), Some(false));
    assert_eq!(
        ok["result"]["content"][0]["text"].as_str(),
        Some("aaaaaaaaaaaaaaaa")
    );
}

#[test]
fn issue_90_mcp_column_edit_rejects_unbounded_line_span() {
    let r = call_rpc(
        r#"{"jsonrpc":"2.0","id":503,"method":"tools/call","params":{"name":"notezero_column_edit","arguments":{"text":"a\nb","op":"insert","start_line":0,"end_line":10000000,"col":0,"value":"x"}}}"#,
    );
    assert_eq!(
        r["result"]["isError"].as_bool(),
        Some(true),
        "expected isError=true for unbounded column rect line span"
    );

    // Multi-line paste_block with many rows must estimate total bytes (not rows * total_len).
    use notezero::core::multi_cursor::{run_column_edit_checked, ColumnRect};
    let doc = (0..50).map(|_| "row").collect::<Vec<_>>().join("\n");
    let block = (0..50).map(|_| "1234567890").collect::<Vec<_>>().join("\n");
    let rect = ColumnRect {
        top_line: 0,
        bottom_line: 49,
        left_col: 0,
        right_col: 0,
    };
    // Total output is ~750 bytes (well under 2000), whereas naive 50 * 549 = 27450 would falsely reject.
    let pasted = run_column_edit_checked(&doc, "paste_block", rect, &block, 2000)
        .expect("multi-line paste_block under byte budget must succeed");
    assert!(pasted.starts_with("1234567890row\n"));
}
