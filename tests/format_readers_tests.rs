//! Integration tests for NoteZero's universal format readers:
//! - `.env` / `.ini` / `.conf` / `.properties` / `.cfg` (`EnvConfig`) + smart secret masking
//! - `.xml` / `.svg` / `.csproj` / `.plist` / `.html` / `.htm` (`XmlMarkup`) literal-text safety
//! - Upgraded `.csv` / `.tsv` summary badge & large-file section outline
//! - Upgraded `.log` live severity counts badge & capped error outline jump points

use notezero::core::reader::{
    detect_format, export_html, extract_outline, format_cf_html, parse_document, spans_plain_text,
    DocBlock, DocFormat,
};
use notezero::core::reader_formats::{is_secret_key, mask_secret_value};

fn collect_all_block_text(blocks: &[DocBlock]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            DocBlock::Heading { spans, .. } | DocBlock::Paragraph { spans, .. } => {
                out.push_str(&spans_plain_text(spans));
                out.push('\n');
            }
            DocBlock::CodeBlock { code, .. } => {
                out.push_str(code);
                out.push('\n');
            }
            DocBlock::Table { headers, rows, .. } => {
                for cell in headers {
                    out.push_str(&spans_plain_text(cell));
                    out.push('\t');
                }
                out.push('\n');
                for row in rows {
                    for cell in row {
                        out.push_str(&spans_plain_text(cell));
                        out.push('\t');
                    }
                    out.push('\n');
                }
            }
            DocBlock::Badge { label, detail, .. } => {
                out.push_str(label);
                out.push(' ');
                out.push_str(detail);
                out.push('\n');
            }
            DocBlock::LogLine { text, .. } | DocBlock::DiffLine { text, .. } => {
                out.push_str(text);
                out.push('\n');
            }
            DocBlock::BlockQuote { blocks, .. } | DocBlock::Alert { blocks, .. } => {
                out.push_str(&collect_all_block_text(blocks));
            }
            DocBlock::List { items } => {
                for item in items {
                    out.push_str(&spans_plain_text(&item.spans));
                    out.push('\n');
                }
            }
            DocBlock::Frontmatter { entries } => {
                for (k, v) in entries {
                    out.push_str(k);
                    out.push('=');
                    out.push_str(v);
                    out.push('\n');
                }
            }
            DocBlock::ThematicBreak => {}
        }
    }
    out
}

#[test]
fn detect_format_recognizes_env_config_and_xml_markup_extensions_and_heuristics() {
    for name in [
        ".env",
        ".env.local",
        ".env.production",
        "/srv/app/.env",
        r"C:\work\.env.staging",
        "settings.ini",
        "nginx.conf",
        "application.properties",
        "setup.cfg",
    ] {
        assert_eq!(
            detect_format(Some(name), "KEY=val"),
            DocFormat::EnvConfig,
            "expected EnvConfig for {name}"
        );
    }
    assert_eq!(DocFormat::EnvConfig.badge(), "ENV");
    assert!(DocFormat::EnvConfig.supports_reader_default());

    for name in [
        "pom.xml",
        "logo.svg",
        "NoteZero.csproj",
        "Info.plist",
        "index.html",
        "page.htm",
    ] {
        assert_eq!(
            detect_format(Some(name), "<root/>"),
            DocFormat::XmlMarkup,
            "expected XmlMarkup for {name}"
        );
    }
    assert_eq!(DocFormat::XmlMarkup.badge(), "XML");
    assert!(DocFormat::XmlMarkup.supports_reader_default());

    assert_eq!(
        detect_format(None, "<?xml version=\"1.0\"?><note/>"),
        DocFormat::XmlMarkup
    );
    assert_eq!(
        detect_format(None, "<!DOCTYPE html><html><body>Hi</body></html>"),
        DocFormat::XmlMarkup
    );
    assert_eq!(
        detect_format(None, "<svg viewBox=\"0 0 10 10\"></svg>"),
        DocFormat::XmlMarkup
    );
}

#[test]
fn env_reader_masks_secrets_safely_and_preserves_benign_keys() {
    let raw_stripe = "sk_live_51N9xYzAbCdEfGhIjKlMnOpQrStUvWxYz9988";
    let raw_db = "postgres://admin:super_secret_pw@db.internal:5432/prod";
    let raw_aws = "AKIAIOSFODNN7EXAMPLE";
    let raw_short = "short123";

    let env_text = format!(
        "# Production environment\n\
         APP_ENV=production\n\
         PORT=8080\n\
         export LOG_LEVEL=info\n\
         STRIPE_SECRET_KEY={raw_stripe}\n\
         DATABASE_URL=\"{raw_db}\"\n\
         AWS_ACCESS_KEY_ID={raw_aws}\n\
         API_KEY={raw_short}\n\
         GITHUB_TOKEN=\n"
    );

    let doc = parse_document(&env_text, Some(".env.production"));
    assert_eq!(doc.format, DocFormat::EnvConfig);

    // Top badge reports total keys and masked secrets count.
    match &doc.blocks[0] {
        DocBlock::Badge { label, ok, detail } => {
            assert_eq!(label, "ENV");
            assert!(*ok);
            assert_eq!(detail, "8 keys · 4 secrets masked");
        }
        other => panic!("expected top Badge, got {other:?}"),
    }

    // Raw secrets must NEVER appear anywhere in parsed AST blocks or exported HTML.
    let all_text = collect_all_block_text(&doc.blocks);
    let html = export_html(&doc, ".env.production", false);
    for secret in [raw_stripe, raw_db, raw_aws, raw_short, "super_secret_pw"] {
        assert!(
            !all_text.contains(secret),
            "raw secret {secret:?} leaked into AST blocks"
        );
        assert!(
            !html.contains(secret),
            "raw secret {secret:?} leaked into exported HTML"
        );
    }

    // Masked suffixes (>= 10 chars keep last 4; < 10 chars show only bullets).
    assert!(all_text.contains("••••••••9988"));
    assert!(all_text.contains("••••••••prod"));
    assert!(all_text.contains("••••••••MPLE"));
    assert_eq!(mask_secret_value(raw_short), "••••••••");

    // Benign keys and comment remain readable.
    assert!(all_text.contains("# Production environment"));
    assert!(all_text.contains("APP_ENV"));
    assert!(all_text.contains("production"));
    assert!(all_text.contains("PORT"));
    assert!(all_text.contains("8080"));
    assert!(all_text.contains("LOG_LEVEL"));

    // Key classifier covers all required patterns.
    for k in [
        "STRIPE_SECRET_KEY",
        "AUTH_TOKEN",
        "DB_PASSWORD",
        "SMTP_PASSWD",
        "OPENAI_API_KEY",
        "SENDGRID_APIKEY",
        "SSH_PRIVATE_KEY",
        "AWS_ACCESS_KEY_ID",
        "OAUTH_AUTH_HEADER",
        "GCP_CREDENTIALS_JSON",
        "DATABASE_URL",
    ] {
        assert!(is_secret_key(k), "expected {k} to be classified as secret");
    }
    assert!(!is_secret_key("APP_ENV"));
    assert!(!is_secret_key("PORT"));
}

#[test]
fn ini_and_properties_sections_populate_document_outline() {
    let ini = "\
; Main application config
[Server]
host = 0.0.0.0
port = 8443

[Database]
driver = postgres
db.password: hunter2longpassword

[Cache]
ttl_seconds = 300
";
    let doc = parse_document(ini, Some("app.ini"));
    assert_eq!(doc.format, DocFormat::EnvConfig);

    let outline = extract_outline(&doc);
    let headings: Vec<(u8, &str, usize)> = outline
        .iter()
        .map(|e| (e.level, e.title.as_str(), e.source_line))
        .collect();
    assert_eq!(
        headings,
        vec![(2, "Server", 2), (2, "Database", 6), (2, "Cache", 10)]
    );

    let all_text = collect_all_block_text(&doc.blocks);
    assert!(!all_text.contains("hunter2longpassword"));
    assert!(all_text.contains("••••••••word"));
    assert!(all_text.contains("; Main application config"));

    let props = "server.port: 9090\napp.name = NoteZero\n";
    let props_doc = parse_document(props, Some("application.properties"));
    assert_eq!(props_doc.format, DocFormat::EnvConfig);
    assert!(matches!(
        &props_doc.blocks[0],
        DocBlock::Badge { label, detail, .. } if label == "ENV" && detail == "2 keys"
    ));
}

#[test]
fn xml_and_html_render_strictly_as_literal_escaped_text_with_outline() {
    let html_input = "\
<!DOCTYPE html>
<html lang=\"en\">
  <head>
    <title>Security Check</title>
    <script>alert(1)</script>
  </head>
  <body>
    <img src=\"x\" onerror=\"alert(2)\">
    <p>Hello &amp; welcome</p>
  </body>
</html>
";
    let doc = parse_document(html_input, Some("index.html"));
    assert_eq!(doc.format, DocFormat::XmlMarkup);

    assert!(matches!(
        &doc.blocks[0],
        DocBlock::Badge { label, ok: true, detail } if label == "XML" && detail == "7 elements"
    ));

    let outline = extract_outline(&doc);
    let titles: Vec<&str> = outline.iter().map(|e| e.title.as_str()).collect();
    assert!(titles.contains(&"<html>"));
    assert!(titles.contains(&"<head>"));
    assert!(titles.contains(&"<body>"));

    // Script tag is preserved verbatim in AST literal text (never silently dropped).
    let ast_text = collect_all_block_text(&doc.blocks);
    assert!(ast_text.contains("<script>alert(1)</script>"));
    assert!(ast_text.contains("onerror=\"alert(2)\""));

    // Exported HTML and CF_HTML strictly escape all tags (zero executable XSS).
    let exported = export_html(&doc, "index.html", false);
    assert!(!exported.contains("<script>alert(1)</script>"));
    assert!(exported.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!exported.contains("<img src=\"x\" onerror=\"alert(2)\">"));

    let cf_html = format_cf_html(&doc, false);
    assert!(!cf_html.contains("<script>alert(1)</script>"));
    assert!(cf_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));

    // `.csproj` XML extracts root attributes and major section headings.
    let csproj = "\
<Project Sdk=\"Microsoft.NET.Sdk\">
  <PropertyGroup>
    <TargetFramework>net8.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include=\"Serilog\" Version=\"4.0.0\" />
  </ItemGroup>
</Project>
";
    let xml_doc = parse_document(csproj, Some("App.csproj"));
    assert_eq!(xml_doc.format, DocFormat::XmlMarkup);
    let xml_outline = extract_outline(&xml_doc);
    let xml_titles: Vec<&str> = xml_outline.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(
        xml_titles,
        vec!["<Project>", "<PropertyGroup>", "<ItemGroup>"]
    );
    let xml_text = collect_all_block_text(&xml_doc.blocks);
    assert!(xml_text.contains("Microsoft.NET.Sdk"));
    assert!(xml_text.contains("<TargetFramework>net8.0</TargetFramework>"));
}

#[test]
fn csv_and_tsv_emit_summary_badge_and_large_csv_outline_sections() {
    let tsv = parse_document(
        "Service\tLatency\nauth\t12\nbilling\t45\n",
        Some("metrics.tsv"),
    );
    assert_eq!(tsv.format, DocFormat::Tsv);
    assert!(matches!(
        &tsv.blocks[0],
        DocBlock::Badge { label, ok: true, detail }
            if label == "TSV" && detail == "2 rows × 2 cols · tab-delimited"
    ));

    // Build a 95-row CSV (> 40 rows) to verify sectioning & outline jump markers.
    let mut big_csv = String::from("Id,Name,Status\n");
    for i in 1..=95 {
        big_csv.push_str(&format!("{i},Task {i},OK\n"));
    }
    let doc = parse_document(&big_csv, Some("tasks.csv"));
    assert_eq!(doc.format, DocFormat::Csv);
    assert!(matches!(
        &doc.blocks[0],
        DocBlock::Badge { label, ok: true, detail }
            if label == "CSV" && detail == "95 rows × 3 cols · comma-delimited"
    ));

    let outline = extract_outline(&doc);
    let section_titles: Vec<&str> = outline.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(
        section_titles,
        vec!["Rows 1–40", "Rows 41–80", "Rows 81–95"]
    );

    let table_count = doc
        .blocks
        .iter()
        .filter(|b| matches!(b, DocBlock::Table { .. }))
        .count();
    assert_eq!(table_count, 3);
}

#[test]
fn log_reader_emits_severity_counts_badge_and_capped_error_outline() {
    let mut log_text = String::new();
    log_text.push_str("2026-12-15 10:00:00 INFO Server boot\n");
    log_text.push_str("2026-12-15 10:00:01 WARN Cache cold\n");
    log_text.push_str("2026-12-15 10:00:02 CRITICAL Kernel panic imminent\n");
    for i in 1..=35 {
        log_text.push_str(&format!("2026-12-15 10:01:{i:02} ERROR Failure #{i}\n"));
    }
    log_text.push_str("2026-12-15 10:02:00 DEBUG Trace complete\n");

    let doc = parse_document(&log_text, Some("server.log"));
    assert_eq!(doc.format, DocFormat::Log);

    match &doc.blocks[0] {
        DocBlock::Badge { label, ok, detail } => {
            assert_eq!(label, "LOG");
            assert!(!*ok, "badge should be ok=false when errors/fatals exist");
            assert_eq!(detail, "1 FATAL · 35 ERROR · 1 WARN · 1 INFO · 1 DEBUG");
        }
        other => panic!("expected top Badge, got {other:?}"),
    }

    // Outline jump points include FATAL/CRITICAL + ERROR lines, capped at 30.
    let outline = extract_outline(&doc);
    assert_eq!(outline.len(), 30);
    assert_eq!(outline[0].level, 1);
    assert_eq!(outline[0].source_line, 3);
    assert!(outline[0].title.contains("[FATAL]"));
    assert_eq!(outline[1].level, 2);
    assert_eq!(outline[1].source_line, 4);
    assert!(outline[1].title.contains("[ERROR]"));

    // Clean log with zero errors produces ok=true badge and empty error outline.
    let ok_log = parse_document(
        "2026-12-15 INFO Healthy\n2026-12-15 WARN Minor\n",
        Some("ok.log"),
    );
    assert!(matches!(
        &ok_log.blocks[0],
        DocBlock::Badge { label, ok: true, detail }
            if label == "LOG" && detail == "0 ERROR · 1 WARN · 1 INFO"
    ));
    assert!(extract_outline(&ok_log).is_empty());
}
