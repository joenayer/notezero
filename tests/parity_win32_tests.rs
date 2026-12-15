//! Unit tests for Wave-2 Markpad-parity helpers:
//! - Bidirectional split-scroll proportional ratio math & re-entrancy/jitter guard
//! - Print / Save as PDF zero-CDN `@media print` HTML generation & PlainText fallback

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::reader::{parse_document, DocFormat, Document};
use notezero::core::reader_html::{export_print_html, export_print_html_with_palette};
use notezero::core::sync_scroll::{
    editor_first_line_for_ratio, editor_scroll_ratio, reader_scroll_ratio,
    reader_scroll_y_for_ratio, SyncScrollGuard,
};

#[test]
fn sync_scroll_ratio_endpoints_and_midpoint() {
    // 120 total lines, 20 visible => max_top = 100
    assert_eq!(editor_scroll_ratio(0, 120, 20), 0.0);
    assert!((editor_scroll_ratio(50, 120, 20) - 0.5).abs() < 1e-6);
    assert_eq!(editor_scroll_ratio(100, 120, 20), 1.0);
    // Out-of-bounds inputs clamp cleanly to [0.0, 1.0]
    assert_eq!(editor_scroll_ratio(-10, 120, 20), 0.0);
    assert_eq!(editor_scroll_ratio(999, 120, 20), 1.0);

    // 2500 px content, 500 px viewport => max_scroll = 2000
    assert_eq!(reader_scroll_y_for_ratio(0.0, 2500, 500), 0);
    assert_eq!(reader_scroll_y_for_ratio(0.5, 2500, 500), 1000);
    assert_eq!(reader_scroll_y_for_ratio(1.0, 2500, 500), 2000);
    assert_eq!(reader_scroll_y_for_ratio(1.5, 2500, 500), 2000);
    assert_eq!(reader_scroll_y_for_ratio(-0.5, 2500, 500), 0);

    // Reverse direction: reader -> editor
    assert_eq!(reader_scroll_ratio(0, 2500, 500), 0.0);
    assert!((reader_scroll_ratio(1000, 2500, 500) - 0.5).abs() < 1e-6);
    assert_eq!(reader_scroll_ratio(2000, 2500, 500), 1.0);
    assert_eq!(editor_first_line_for_ratio(0.0, 120, 20), 0);
    assert_eq!(editor_first_line_for_ratio(0.5, 120, 20), 50);
    assert_eq!(editor_first_line_for_ratio(1.0, 120, 20), 100);
}

#[test]
fn sync_scroll_short_document_fits_in_viewport() {
    // Document shorter than viewport must return 0.0 / 0 without dividing by zero.
    assert_eq!(editor_scroll_ratio(0, 5, 20), 0.0);
    assert_eq!(editor_scroll_ratio(3, 5, 20), 0.0);
    assert_eq!(reader_scroll_ratio(0, 300, 600), 0.0);
    assert_eq!(reader_scroll_y_for_ratio(0.8, 300, 600), 0);
    assert_eq!(editor_first_line_for_ratio(0.8, 5, 20), 0);
    // Degenerate zero/negative dimensions never panic.
    assert_eq!(editor_scroll_ratio(0, 0, 0), 0.0);
    assert_eq!(reader_scroll_ratio(0, 0, 0), 0.0);
}

#[test]
fn sync_scroll_guard_prevents_feedback_loop_and_jitter() {
    let mut guard = SyncScrollGuard::new();
    assert!(!guard.is_locked());

    // 1. Editor scrolls to line 50 / 100 => Reader targets y = 1000 / 2000.
    let reader_y = guard.sync_from_editor(50, 120, 20, 2500, 500);
    assert_eq!(reader_y, Some(1000));
    assert!((guard.last_ratio() - 0.5).abs() < 1e-6);

    // 2. Polling the same editor line again must be a no-op (zero jitter).
    assert_eq!(guard.sync_from_editor(50, 120, 20, 2500, 500), None);

    // 3. Immediately observing the resulting reader_y (1000) must NOT bounce back to editor.
    assert_eq!(guard.sync_from_reader(1000, 2500, 500, 120, 20), None);

    // 4. User scrolls reader to y = 1500 (75%) => Editor targets line 75.
    let editor_line = guard.sync_from_reader(1500, 2500, 500, 120, 20);
    assert_eq!(editor_line, Some(75));
    // Simulate Win32 clamping actual first visible line to 74.
    guard.record_editor_line(74);
    assert_eq!(guard.sync_from_editor(74, 120, 20, 2500, 500), None);

    // 5. Reset clears cached anchors so a fresh sync fires on tab switch.
    guard.reset();
    assert_eq!(guard.sync_from_editor(74, 120, 20, 2500, 500), Some(1480));
}

#[test]
fn print_html_includes_media_print_unicode_math_mermaid_tables_and_zero_cdn() {
    let md = "# Quarterly Report\n\n\
              Energy: $E = mc^2$ and $\\alpha + \\beta$.\n\n\
              ```mermaid\n\
              graph TD\n\
              A[Draft] --> B[Published]\n\
              ```\n\n\
              | Metric | Value |\n\
              | --- | ---: |\n\
              | Latency | 12 ms |\n";
    let doc = parse_document(md, Some("report.md"));
    let html = export_print_html(&doc, "report.md", md);

    assert!(html.contains("@media print"));
    assert!(html.contains("@page{margin:16mm;}"));
    assert!(html.contains("window.addEventListener('load',function(){window.print();});"));
    assert!(html.contains("E = mc²"));
    assert!(html.contains("α + β"));
    assert!(html.contains("<table>"));
    assert!(html.contains("Latency"));
    assert!(html.contains("Draft"));
    // Zero external CDN dependencies
    assert!(!html.contains("cdn.jsdelivr.net"));
    assert!(!html.contains("unpkg.com"));
    assert!(!html.contains("cdnjs.cloudflare.com"));
    assert!(!html.contains("<link rel=\"stylesheet\" href=\"http"));
}

#[test]
fn print_html_plaintext_and_empty_document_non_empty_fallback_and_xss_safe() {
    let empty_doc = Document {
        format: DocFormat::PlainText,
        blocks: Vec::new(),
    };
    let raw = "Line 1 <script>alert(1)</script>\nLine 2 & Co.";
    let html = export_print_html_with_palette(
        &empty_doc,
        "<evil>.txt",
        raw,
        &SemanticPalette::light_mica(),
    );

    assert!(html.contains("<title>&lt;evil&gt;.txt</title>"));
    assert!(html.contains("<pre class=\"print-fallback\">"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(html.contains("Line 2 &amp; Co."));
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(html.contains("window.print()"));

    let blank_html = export_print_html(&empty_doc, "Untitled", "   ");
    assert!(blank_html.contains("(Empty document)"));
}
