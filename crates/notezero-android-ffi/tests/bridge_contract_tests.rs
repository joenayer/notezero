use std::path::PathBuf;

use notezero::core::mcp_json::{parse_json, JsonValue};
use notezero_android::bridge::{
    clean_ai_output_json, export_pdf_bytes, format_json_pretty_json, open_and_render_json,
    AndroidTheme, MAX_INPUT_BYTES,
};

fn obj_field<'a>(val: &'a JsonValue, key: &str) -> &'a JsonValue {
    match val {
        JsonValue::Object(entries) => entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .unwrap_or_else(|| panic!("missing JSON key {key:?}")),
        other => panic!("expected JSON object, got {other:?}"),
    }
}

fn as_str(val: &JsonValue) -> &str {
    match val {
        JsonValue::Str(s) => s.as_str(),
        other => panic!("expected JSON string, got {other:?}"),
    }
}

fn as_bool(val: &JsonValue) -> bool {
    match val {
        JsonValue::Bool(b) => *b,
        other => panic!("expected JSON bool, got {other:?}"),
    }
}

fn as_int(val: &JsonValue) -> i64 {
    match val {
        JsonValue::Int(n) => *n,
        other => panic!("expected JSON int, got {other:?}"),
    }
}

#[test]
fn theme_parser_maps_light_dark_paper_case_insensitively() {
    assert_eq!(AndroidTheme::from_str_lossy("light"), AndroidTheme::Light);
    assert_eq!(AndroidTheme::from_str_lossy("DARK"), AndroidTheme::Dark);
    assert_eq!(AndroidTheme::from_str_lossy("Paper"), AndroidTheme::Paper);
    assert_eq!(AndroidTheme::from_str_lossy("unknown"), AndroidTheme::Light);
}

#[test]
fn open_and_render_markdown_with_table_outline_and_themes() {
    let md = b"# Project Spec\n\n## Architecture\n\n| Col A | Col B |\n| --- | --- |\n| 1 | 2 |\n";
    let raw = open_and_render_json(md, Some("spec.md"), "dark", false);
    let parsed = parse_json(&raw).expect("valid JSON response");

    assert!(as_bool(obj_field(&parsed, "ok")));
    assert_eq!(as_str(obj_field(&parsed, "format")), "MD");
    assert_eq!(as_str(obj_field(&parsed, "encoding")), "UTF-8");
    assert_eq!(as_str(obj_field(&parsed, "line_ending")), "LF");
    assert!(!as_bool(obj_field(&parsed, "read_only")));

    let html = as_str(obj_field(&parsed, "html"));
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Project Spec"));
    assert!(html.contains("<table>"));

    let outline = match obj_field(&parsed, "outline") {
        JsonValue::Array(items) => items,
        other => panic!("expected outline array, got {other:?}"),
    };
    assert_eq!(outline.len(), 2);
    assert_eq!(as_str(obj_field(&outline[0], "title")), "Project Spec");
    assert_eq!(as_str(obj_field(&outline[1], "title")), "Architecture");

    let stats = obj_field(&parsed, "stats");
    assert!(as_int(obj_field(stats, "words")) >= 6);
    assert!(as_int(obj_field(stats, "lines")) >= 7);
}

#[test]
fn open_and_render_multi_format_detection_json_csv_yaml_diff() {
    let cases: &[(&[u8], &str, &str)] = &[
        (br#"{"hello": "world", "n": 42}"#, "data.json", "JSON"),
        (b"name,score\nalice,99\nbob,88\n", "grades.csv", "CSV"),
        (b"service: notezero\nport: 8080\n", "config.yaml", "YAML"),
        (
            b"--- a/foo.txt\n+++ b/foo.txt\n@@ -1 +1 @@\n-old\n+new\n",
            "fix.diff",
            "DIFF",
        ),
    ];

    for (bytes, name, expected_badge) in cases {
        let raw = open_and_render_json(bytes, Some(name), "paper", false);
        let parsed = parse_json(&raw).expect("valid JSON");
        assert!(as_bool(obj_field(&parsed, "ok")), "failed for {name}");
        assert_eq!(
            as_str(obj_field(&parsed, "format")),
            *expected_badge,
            "badge mismatch for {name}"
        );
        assert!(as_str(obj_field(&parsed, "html")).contains("<!DOCTYPE html>"));
    }
}

#[test]
fn open_and_render_enforces_secret_shield_toggle() {
    let doc = b"# Keys\nAWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE\n";
    let masked_raw = open_and_render_json(doc, Some("keys.md"), "light", true);
    let masked = parse_json(&masked_raw).expect("valid JSON");
    assert!(as_bool(obj_field(&masked, "ok")));
    assert!(as_int(obj_field(&masked, "secret_count")) >= 1);
    assert!(
        !as_str(obj_field(&masked, "html")).contains("AKIAIOSFODNN7EXAMPLE"),
        "raw AWS key must be masked when Secret Shield is enabled"
    );

    let unmasked_raw = open_and_render_json(doc, Some("keys.md"), "light", false);
    let unmasked = parse_json(&unmasked_raw).expect("valid JSON");
    assert!(as_bool(obj_field(&unmasked, "ok")));
    assert!(
        as_str(obj_field(&unmasked, "html")).contains("AKIAIOSFODNN7EXAMPLE"),
        "raw key should remain visible when Secret Shield is disabled"
    );
}

#[test]
fn open_and_render_guards_oversized_nul_and_corrupt_onenote() {
    // 1. Oversized input (> 16 MiB) rejected cleanly.
    let huge = vec![b'a'; MAX_INPUT_BYTES + 1];
    let err_raw = open_and_render_json(&huge, Some("huge.log"), "light", false);
    let err_json = parse_json(&err_raw).expect("valid JSON");
    assert!(!as_bool(obj_field(&err_json, "ok")));
    assert!(as_str(obj_field(&err_json, "error")).contains("16 MiB"));

    // 2. Embedded NUL byte forces read_only = true.
    let nul_raw = open_and_render_json(b"hello\0world", Some("bin.txt"), "light", false);
    let nul_json = parse_json(&nul_raw).expect("valid JSON");
    assert!(as_bool(obj_field(&nul_json, "ok")));
    assert!(as_bool(obj_field(&nul_json, "read_only")));

    // 3. Corrupt .one binary returns structured error JSON without panicking.
    let one_raw = open_and_render_json(b"not-a-onenote-file", Some("bad.one"), "light", false);
    let one_json = parse_json(&one_raw).expect("valid JSON");
    assert!(!as_bool(obj_field(&one_json, "ok")));
    assert!(!as_str(obj_field(&one_json, "error")).is_empty());
}

#[test]
fn export_pdf_generates_valid_pdf_14_and_honors_secret_shield() {
    let md = b"# Invoice\nToken: AKIAIOSFODNN7EXAMPLE\n";
    let pdf = export_pdf_bytes(md, Some("invoice.md"), true).expect("PDF export succeeds");
    assert!(pdf.starts_with(b"%PDF-1.4"), "must emit PDF 1.4 header");
    assert!(
        !pdf.windows(b"AKIAIOSFODNN7EXAMPLE".len())
            .any(|w| w == b"AKIAIOSFODNN7EXAMPLE"),
        "PDF export must mask secrets when mask_secrets=true"
    );
}

#[test]
fn clean_ai_and_format_json_return_structured_json() {
    let cleaned_raw = clean_ai_output_json("Sure! Here's the result:\n\nHello\u{200B} world   \n");
    let cleaned = parse_json(&cleaned_raw).expect("valid JSON");
    assert!(as_bool(obj_field(&cleaned, "ok")));
    assert!(as_int(obj_field(&cleaned, "removed_zero_width")) >= 1);
    assert!(!as_str(obj_field(&cleaned, "text")).contains('\u{200B}'));

    let ok_json_raw = format_json_pretty_json(r#"{"a":1,"b":[2,3]}"#);
    let ok_json = parse_json(&ok_json_raw).expect("valid JSON");
    assert!(as_bool(obj_field(&ok_json, "ok")));
    assert!(as_str(obj_field(&ok_json, "formatted")).contains('\n'));

    let bad_json_raw = format_json_pretty_json("{not valid json");
    let bad_json = parse_json(&bad_json_raw).expect("valid JSON");
    assert!(!as_bool(obj_field(&bad_json, "ok")));
    assert!(!as_str(obj_field(&bad_json, "error")).is_empty());

    let huge_text = "x".repeat(MAX_INPUT_BYTES + 1);
    let huge_clean = parse_json(&clean_ai_output_json(&huge_text)).expect("valid JSON");
    assert!(!as_bool(obj_field(&huge_clean, "ok")));
    let huge_fmt = parse_json(&format_json_pretty_json(&huge_text)).expect("valid JSON");
    assert!(!as_bool(obj_field(&huge_fmt, "ok")));
}

#[test]
fn android_manifest_enforces_zero_internet_and_zero_manage_external_storage() {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../android/app/src/main/AndroidManifest.xml");
    let manifest = std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|e| panic!("missing AndroidManifest.xml at {manifest_path:?}: {e}"));

    assert!(
        !manifest.contains("android.permission.INTERNET"),
        "AndroidManifest.xml must NEVER request INTERNET permission"
    );
    assert!(
        !manifest.contains("MANAGE_EXTERNAL_STORAGE"),
        "AndroidManifest.xml must NEVER request MANAGE_EXTERNAL_STORAGE (SAF content:// only)"
    );
    assert!(
        !manifest.contains("READ_EXTERNAL_STORAGE") && !manifest.contains("WRITE_EXTERNAL_STORAGE"),
        "AndroidManifest.xml must use SAF content:// instead of legacy external storage permissions"
    );
    assert!(
        manifest.contains(r#"android:usesCleartextTraffic="false""#),
        "AndroidManifest.xml must explicitly disable cleartext traffic"
    );
    assert!(
        manifest.contains("android.intent.action.VIEW"),
        "AndroidManifest.xml must register ACTION_VIEW for universal file opening"
    );
    assert!(
        manifest.contains("android.intent.action.SEND"),
        "AndroidManifest.xml must register ACTION_SEND for Clean AI / Share Sheet"
    );
}
