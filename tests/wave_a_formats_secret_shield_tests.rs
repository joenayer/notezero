//! Regression & acceptance tests for Wave A format fixes, Semantic HTML Reader,
//! deterministic Secret Shield, and Status-Bar Selection Inspector.

use notezero::core::reader::{
    detect_format, extract_outline, parse_document, parse_document_with_options, DocBlock,
    DocFormat,
};
use notezero::core::reader_cache::IncrementalReaderCache;
use notezero::core::secret_shield::{find_secrets, mask_secret_display, redact_text};
use notezero::core::settings::Settings;
use notezero::core::status_inspector::inspect_selection;

#[test]
fn html_reader_skips_head_style_script_and_renders_semantics() {
    let html = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Paper Love Roadmap</title>
  <style>body { color: #111; } .hero { display: grid; }</style>
  <script>console.log("should never appear");</script>
</head>
<body>
  <h1>Prioritized Roadmap</h1>
  <p>Ship <strong>fast</strong> and read <a href="https://example.com">docs</a>.</p>
  <h2>P0 Items</h2>
  <ul><li>Fix HTML reader</li><li>Add Secret Shield</li></ul>
  <table>
    <thead><tr><th>Area</th><th>Status</th></tr></thead>
    <tbody><tr><td>HTML</td><td>Done</td></tr></tbody>
  </table>
</body>
</html>"#;
    assert_eq!(detect_format(Some("roadmap.html"), html), DocFormat::Html);
    assert_eq!(detect_format(None, html), DocFormat::Html);

    let doc = parse_document(html, Some("roadmap.html"));
    assert_eq!(doc.format, DocFormat::Html);

    // Must never dump CSS or JS into the reader
    let rendered_debug = format!("{:?}", doc.blocks);
    assert!(!rendered_debug.contains("display: grid"));
    assert!(!rendered_debug.contains("should never appear"));

    // Must extract <title> into HTML badge
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        DocBlock::Badge { label, detail, ok: true }
            if label == "HTML" && detail.contains("Paper Love Roadmap")
    )));

    // Must produce real Outline from h1/h2
    let outline = extract_outline(&doc);
    assert!(outline
        .iter()
        .any(|e| e.title == "Prioritized Roadmap" && e.level == 1));
    assert!(outline
        .iter()
        .any(|e| e.title == "P0 Items" && e.level == 2));

    // Must render table and list
    assert!(doc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::Table { .. })));
    assert!(doc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::List { .. })));
}

#[test]
fn format_detection_fixes_extensions_and_heuristics() {
    assert_eq!(detect_format(Some("tsconfig.jsonc"), "{}"), DocFormat::Json);
    assert_eq!(detect_format(Some("map.geojson"), "{}"), DocFormat::Json);
    assert_eq!(
        detect_format(Some("Main.xaml"), "<Window/>"),
        DocFormat::XmlMarkup
    );
    assert_eq!(
        detect_format(Some("Directory.Build.props"), "<Project/>"),
        DocFormat::XmlMarkup
    );
    assert_eq!(
        detect_format(Some(".gitconfig"), "[user]\nname=a"),
        DocFormat::EnvConfig
    );
    assert_eq!(
        detect_format(Some(".editorconfig"), "[*]\nindent=4"),
        DocFormat::EnvConfig
    );
    assert_eq!(
        detect_format(Some(".npmrc"), "registry=https://x"),
        DocFormat::EnvConfig
    );
    // YAML vs Markdown frontmatter guard
    assert_eq!(
        detect_format(None, "---\ntitle: Hello\n---\n\n# Body\n"),
        DocFormat::Markdown
    );
    assert_eq!(
        detect_format(None, "---\nname: svc\nport: 8080\n"),
        DocFormat::Yaml
    );
    // Python/shell comment should not trigger Markdown heading heuristic
    assert_eq!(
        detect_format(None, "#!/usr/bin/env python3\nprint('hi')\n"),
        DocFormat::PlainText
    );
    assert_eq!(
        detect_format(None, "# coding: utf-8\nx = 1\n"),
        DocFormat::PlainText
    );
}

#[test]
fn plain_text_groups_contiguous_lines_into_paragraphs() {
    let txt = "Line one\nLine two\n\nSecond para";
    let doc = parse_document(txt, Some("notes.txt"));
    let paras: Vec<_> = doc
        .blocks
        .iter()
        .filter(|b| matches!(b, DocBlock::Paragraph { .. }))
        .collect();
    assert_eq!(paras.len(), 2);
}

#[test]
fn jsonc_and_tolerant_jsonl_parse_cleanly() {
    let jsonc = "{\n  // comment\n  \"name\": \"notezero\",\n  /* block */ \"port\": 8080,\n}\n";
    let doc = parse_document(jsonc, Some("settings.jsonc"));
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        DocBlock::Badge { label, ok: true, .. } if label == "JSONC"
    )));

    let jsonl = "{\"id\":1}\n# comment line\n{\"id\":2}\n";
    let doc_l = parse_document(jsonl, Some("events.jsonl"));
    assert!(doc_l.blocks.iter().any(|b| matches!(
        b,
        DocBlock::Badge { label, detail, .. }
            if label == "Valid JSONL" && detail.contains("2 records") && detail.contains("1 invalid")
    )));
}

#[test]
fn csv_bom_and_semicolon_delimiter_auto_detect() {
    let csv = "\u{FEFF}Name;Price;Qty\nWidget;12.50;4\nGadget;9.00;2\n";
    let doc = parse_document(csv, Some("eu.csv"));
    let table = doc.blocks.iter().find_map(|b| match b {
        DocBlock::Table { headers, rows, .. } => Some((headers, rows)),
        _ => None,
    });
    let (headers, rows) = table.expect("table");
    assert_eq!(headers.len(), 3);
    assert_eq!(headers[0][0].text, "Name");
    assert_eq!(rows.len(), 2);
}

#[test]
fn log_word_boundaries_and_diff_badge_dedupe() {
    let log = "2026-12-17 INFO No errors found in error_handler\n2026-12-17 ERROR Disk full\n";
    let doc = parse_document(log, Some("app.log"));
    let has_info_line = doc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::LogLine { level, .. } if level == "INFO"));
    let has_err_line = doc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::LogLine { level, .. } if level == "ERROR"));
    assert!(has_info_line);
    assert!(has_err_line);

    let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,2 @@\n-old\n+new\n+more\n";
    let ddoc = parse_document(diff, Some("fix.diff"));
    assert!(ddoc.blocks.iter().any(|b| matches!(
        b,
        DocBlock::Badge { label, detail, .. }
            if label == "DIFF" && detail.contains("+2") && detail.contains("-1")
    )));
    let outline = extract_outline(&ddoc);
    let a_count = outline
        .iter()
        .filter(|e| e.title.contains("src/a.rs"))
        .count();
    assert_eq!(a_count, 1);
}

#[test]
fn svg_geometry_collapse_and_plist_table() {
    let long_path = "M0 0 ".repeat(30);
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\"><path d=\"{long_path}\"/></svg>");
    let doc = parse_document(&svg, Some("icon.svg"));
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        DocBlock::Badge { label, .. } if label == "SVG"
    )));
    assert!(format!("{:?}", doc.blocks).contains("chars)"));

    let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>NoteZero</string>
  <key>LSUIElement</key>
  <true/>
</dict>
</plist>"#;
    let pdoc = parse_document(plist, Some("Info.plist"));
    assert!(pdoc.blocks.iter().any(|b| matches!(
        b,
        DocBlock::Badge { label, .. } if label == "PLIST"
    )));
    assert!(pdoc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::Table { .. })));
}

#[test]
fn markdown_inline_images_br_comments_and_table_lookahead() {
    let md = "Intro line\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\nSee ![logo](https://example.com/a.png)<!-- hidden --> line1<br/>line2\n";
    let doc = parse_document(md, Some("doc.md"));
    assert!(doc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::Table { .. })));
    let dbg = format!("{:?}", doc.blocks);
    assert!(dbg.contains("[img: logo]"));
    assert!(!dbg.contains("hidden"));
}

#[test]
fn secret_shield_detects_masks_redacts_and_respects_toggle() {
    let sample = concat!(
        "OpenAI: ",
        "sk-",
        "proj-abcdefghijklmnopqrstuvwxyz123456\n",
        "GitHub: ",
        "ghp_",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\n",
        "AWS: ",
        "AKIA",
        "IOSFODNN7EXAMPLE\n",
        "DB: postgres://admin:supersecret99@db.internal:5432/prod\n",
    );
    let hits = find_secrets(sample);
    assert_eq!(hits.len(), 4);
    assert!(
        mask_secret_display(concat!("sk-", "proj-abcdefghijklmnopqrstuvwxyz123456"))
            .ends_with("3456")
    );

    let (redacted, count) = redact_text(sample);
    assert_eq!(count, 4);
    assert!(!redacted.contains("supersecret99"));
    assert!(!redacted.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(redacted.contains("[REDACTED:"));

    // Masked by default
    let masked_doc = parse_document(sample, Some("notes.md"));
    let has_secret_span = masked_doc.blocks.iter().any(|b| match b {
        DocBlock::Paragraph { spans, .. } => spans.iter().any(|s| s.style.secret_raw.is_some()),
        _ => false,
    });
    assert!(has_secret_span);

    // Unmasked when mask_secrets = false
    let unmasked_doc = parse_document_with_options(sample, Some("notes.md"), false);
    let has_any_masked = unmasked_doc.blocks.iter().any(|b| match b {
        DocBlock::Paragraph { spans, .. } => spans.iter().any(|s| s.style.secret_raw.is_some()),
        _ => false,
    });
    assert!(!has_any_masked);

    // IncrementalReaderCache invalidates cleanly when toggling mask_secrets
    let mut cache = IncrementalReaderCache::new();
    let d1 = cache.parse_document_with_options(sample, Some("notes.md"), true);
    let d2 = cache.parse_document_with_options(sample, Some("notes.md"), false);
    assert_ne!(format!("{:?}", d1.blocks), format!("{:?}", d2.blocks));

    // .env multiline quoted secret must not leak continuation lines into rendered span text
    let env_txt = "PRIVATE_KEY=\"-----BEGIN KEY-----\nSECRET_LINE_2\n-----END KEY-----\"\n";
    let edoc = parse_document(env_txt, Some(".env"));
    for b in &edoc.blocks {
        if let DocBlock::Table { rows, .. } = b {
            for r in rows {
                for cell in r {
                    for sp in cell {
                        assert!(!sp.text.contains("SECRET_LINE_2"));
                    }
                }
            }
        } else if let DocBlock::Paragraph { spans, .. } = b {
            for sp in spans {
                assert!(!sp.text.contains("SECRET_LINE_2"));
            }
        }
    }

    // Settings default & INI persistence
    let mut s = Settings::default();
    assert!(s.mask_secrets);
    s.mask_secrets = false;
    let ini = s.to_ini();
    let parsed = Settings::parse_ini(&ini);
    assert!(!parsed.mask_secrets);
}

#[test]
fn status_bar_selection_inspector_decodes_hex_timestamp_and_base64() {
    assert_eq!(
        inspect_selection("#0F766E").as_deref(),
        Some("Color rgb(15, 118, 110)")
    );
    assert_eq!(
        inspect_selection("#fff").as_deref(),
        Some("Color rgb(255, 255, 255)")
    );
    let ts = inspect_selection("1700000000").expect("unix seconds");
    assert!(ts.starts_with("UTC 2023-11-14 22:13:20"));
    let ts_ms = inspect_selection("1700000000000").expect("unix ms");
    assert!(ts_ms.contains("(ms)"));
    let b64 = inspect_selection("SGVsbG8gTm90ZVplcm8h").expect("base64");
    assert!(b64.contains("Hello NoteZero!"));
    // Plain English word should NOT falsely match Base64
    assert_eq!(inspect_selection("hello"), None);
}

#[test]
fn secret_shield_masks_fenced_code_blocks_in_reader_and_html_export() {
    use notezero::core::reader_html::export_html;

    // Synthesize a realistic OpenAI-style key dynamically (Rule 19 safe).
    let fake_key = format!("sk-proj-{}", "1234567890abcdefghijklmnopqrstuvwxyz12345678");
    let md = format!("# Secrets\n\n```bash\nexport OPENAI_API_KEY={fake_key}\n```\n");

    let masked_doc = parse_document_with_options(&md, Some("secrets.md"), true);
    let code_block = masked_doc.blocks.iter().find_map(|b| match b {
        DocBlock::CodeBlock { code, .. } => Some(code.as_str()),
        _ => None,
    });
    let code_text = code_block.expect("fenced code block present");
    assert!(!code_text.contains(&fake_key));
    assert!(code_text.contains("5678"));

    let html = export_html(&masked_doc, "secrets.md", false);
    assert!(!html.contains(&fake_key));
    assert!(html.contains("5678"));

    let unmasked_doc = parse_document_with_options(&md, Some("secrets.md"), false);
    let raw_code = unmasked_doc.blocks.iter().find_map(|b| match b {
        DocBlock::CodeBlock { code, .. } => Some(code.as_str()),
        _ => None,
    });
    assert!(raw_code.expect("raw code block").contains(&fake_key));
}

#[test]
fn export_html_emits_deterministic_heading_and_footnote_ids() {
    use notezero::core::reader::footnote_anchor_id;
    use notezero::core::reader_html::export_html;

    let md = "# Document Title\n\n\
              - [Jump to Section Two](#section-two)\n\
              - [Jump to Footnote](#fn-1)\n\n\
              ## Section One\nBody text.\n\n\
              ## Section Two\nTarget heading[^1].\n\n\
              ## Section Two\nDuplicate heading.\n\n\
              [^1]: Footnote target.\n";
    let doc = parse_document_with_options(md, Some("toc.md"), true);
    let html = export_html(&doc, "toc.md", false);

    assert!(html.contains("<h1 id=\"document-title\">Document Title</h1>"));
    assert!(html.contains("<h2 id=\"section-one\">Section One</h2>"));
    assert!(html.contains("<h2 id=\"section-two\">Section Two</h2>"));
    assert!(html.contains("<h2 id=\"section-two-1\">Section Two</h2>"));
    assert!(html.contains("<li id=\"fn-1\"><strong>[1] </strong>Footnote target.</li>"));

    let fn_item = doc.blocks.iter().find_map(|b| match b {
        DocBlock::List { items } => items
            .iter()
            .find(|it| footnote_anchor_id(it).as_deref() == Some("fn-1")),
        _ => None,
    });
    let fn_item = fn_item.expect("footnote list item present");
    assert!(
        fn_item.source_line > 0,
        "footnote item must carry 1-based source line"
    );
}
