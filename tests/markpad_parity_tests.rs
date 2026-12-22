//! Unit tests for Markpad-parity core features:
//! - External change line-level diff engine (`src/core/diff_engine.rs`)
//! - Native Unicode LaTeX math & structured Mermaid cards (`src/core/reader_math.rs`)
//! - 500 ms continuous unsaved scratchpad recovery scheduler & auto-save settings

use notezero::core::diff_engine::{compute_unified_diff, diff_document, LARGE_FILE_LINE_LIMIT};
use notezero::core::reader::{
    document_plain_text, parse_markdown, spans_plain_text, AlertKind, DiffLineKind, DocBlock,
    DocFormat,
};
use notezero::core::reader_math::{
    parse_mermaid_card, preprocess_markdown_math, render_latex_math,
};
use notezero::core::session::{RecoveryScheduler, DEFAULT_RECOVERY_DEBOUNCE_MS};
use notezero::core::settings::Settings;

// --- Diff Engine Tests ---

#[test]
fn diff_engine_identical_files() {
    let text = "line 1\nline 2\nline 3";
    let summary = compute_unified_diff(text, text, 3);
    assert!(summary.is_identical);
    assert_eq!(summary.added, 0);
    assert_eq!(summary.removed, 0);
    assert_eq!(summary.unchanged, 3);
    assert!(summary.unified_text.is_empty());

    let doc = diff_document("notes.md", text, text);
    assert_eq!(doc.format, DocFormat::Diff);
    assert_eq!(doc.blocks.len(), 1);
    match &doc.blocks[0] {
        DocBlock::Badge { label, ok, detail } => {
            assert_eq!(label, "DIFF");
            assert!(*ok);
            assert!(detail.contains("+0 added · -0 removed"));
            assert!(detail.contains("notes.md"));
        }
        other => panic!("expected Badge block, got {other:?}"),
    }
}

#[test]
fn diff_engine_insertions_deletions_and_context_hunks() {
    let local = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj";
    let disk = "a\nb\nC_MOD\nd\ne\nf\ng\nh\ni\nj\nk_new";

    let summary = compute_unified_diff(local, disk, 1);
    assert!(!summary.is_identical);
    assert_eq!(summary.removed, 1);
    assert_eq!(summary.added, 2);
    assert_eq!(summary.unchanged, 9);
    assert!(summary.unified_text.contains("--- Local (Unsaved)"));
    assert!(summary.unified_text.contains("+++ On Disk"));
    // Two separated hunks with 1 context line each.
    assert_eq!(summary.unified_text.matches("@@ ").count(), 2);
    assert!(summary.unified_text.contains("-c\n+C_MOD\n"));
    assert!(summary.unified_text.contains("+k_new\n"));
}

#[test]
fn diff_engine_large_file_safety_guard() {
    let count = LARGE_FILE_LINE_LIMIT + 1_500;
    let mut local = String::with_capacity(count * 12);
    let mut disk = String::with_capacity(count * 12);
    for i in 0..count {
        local.push_str(&format!("local-line-{i}\n"));
        disk.push_str(&format!("disk-line-{i}\n"));
    }

    let summary = compute_unified_diff(&local, &disk, 2);
    assert!(!summary.is_identical);
    assert!(summary.removed > LARGE_FILE_LINE_LIMIT);
    assert!(summary.added > LARGE_FILE_LINE_LIMIT);
    assert!(summary.unified_text.contains("--- Local (Unsaved)"));
    assert!(summary.unified_text.contains("+++ On Disk"));
    assert!(summary.unified_text.contains("more removed lines omitted"));
    assert!(summary.unified_text.contains("more added lines omitted"));
}

#[test]
fn diff_document_emits_badge_and_colored_diff_lines() {
    let local = "alpha\nbeta\ngamma";
    let disk = "alpha\nBETA\ngamma\ndelta";
    let doc = diff_document("README.md", local, disk);

    assert_eq!(doc.format, DocFormat::Diff);
    match &doc.blocks[0] {
        DocBlock::Badge { label, ok, detail } => {
            assert_eq!(label, "DIFF");
            assert!(!*ok);
            assert!(detail.contains("+2 added · -1 removed"));
        }
        other => panic!("expected Badge first, got {other:?}"),
    }

    let mut has_header = false;
    let mut has_hunk = false;
    let mut has_added = false;
    let mut has_removed = false;
    let mut has_context = false;
    for blk in &doc.blocks[1..] {
        if let DocBlock::DiffLine { kind, .. } = blk {
            match kind {
                DiffLineKind::Header => has_header = true,
                DiffLineKind::Hunk => has_hunk = true,
                DiffLineKind::Added => has_added = true,
                DiffLineKind::Removed => has_removed = true,
                DiffLineKind::Context => has_context = true,
            }
        }
    }
    assert!(has_header && has_hunk && has_added && has_removed && has_context);
}

// --- Native Unicode Math Tests ---

#[test]
fn reader_math_display_and_inline_symbols() {
    assert_eq!(render_latex_math("E = mc^2"), "E = mc²");
    assert_eq!(
        render_latex_math(r"\sum_{i=1}^n \alpha_i \le \infty"),
        "∑ᵢ₌₁ⁿ αᵢ ≤ ∞"
    );
    assert_eq!(
        render_latex_math(r"\forall x \in \Omega, \exists y: x \neq y \Rightarrow x \approx y"),
        "∀ x ∈ Ω, ∃ y: x ≠ y ⇒ x ≈ y"
    );
    assert_eq!(
        render_latex_math(r"\frac{a}{b} + \frac{x + 1}{2}"),
        "a/b + (x + 1)/2"
    );
    assert_eq!(
        render_latex_math(r"\sqrt{x^2 + y^2} \pm \pi \cdot \Gamma"),
        "√(x² + y²) ± π · Γ"
    );
    assert_eq!(
        render_latex_math(r"\prod_{k=0}^n \int_0^1 \beta_k \to \Delta"),
        "∏ₖ₌₀ⁿ ∫₀¹ βₖ → Δ"
    );

    let md = "# Physics\n\n$$E = mc^2$$\n\nSum: $\\sum_{i=1}^n \\alpha_i \\le \\infty$.\n";
    let doc = parse_markdown(md);
    let plain = document_plain_text(&doc);
    assert!(plain.contains("E = mc²"), "plain={plain}");
    assert!(plain.contains("∑ᵢ₌₁ⁿ αᵢ ≤ ∞"), "plain={plain}");
}

#[test]
fn reader_math_currency_and_code_non_collision() {
    let md = "Prices are $19.99 and $49.99, or $50 flat, or $100$ total.\n\
              Inline code `$E = mc^2$` stays raw.\n\
              ```tex\n\
              $$\\alpha + \\beta$$\n\
              ```\n";
    let processed = preprocess_markdown_math(md);
    assert!(
        processed.contains("$19.99 and $49.99"),
        "processed={processed}"
    );
    assert!(processed.contains("$50 flat"), "processed={processed}");
    assert!(processed.contains("$100$ total"), "processed={processed}");
    assert!(processed.contains("`$E = mc^2$`"), "processed={processed}");
    assert!(
        processed.contains("$$\\alpha + \\beta$$"),
        "processed={processed}"
    );

    let doc = parse_markdown(md);
    let plain = document_plain_text(&doc);
    assert!(plain.contains("$19.99 and $49.99"));
    assert!(plain.contains("$50 flat"));
}

// --- Structured Mermaid Diagram Card Tests ---

#[test]
fn reader_mermaid_flowchart_and_sequence_cards() {
    let md = "# Architecture\n\n```mermaid\nflowchart LR\n  A[Editor Buffer] --> B[Diff Engine]\n  B -->|changed| C[Reader View]\n```\n\n```mermaid\nsequenceDiagram\n  participant User\n  participant Disk\n  User->>Disk: Save NZS1 snapshot\n  Disk-->>User: OK\n```\n";
    let doc = parse_markdown(md);

    let alerts: Vec<&Vec<DocBlock>> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            DocBlock::Alert {
                kind: AlertKind::Note,
                blocks,
                ..
            } => Some(blocks),
            _ => None,
        })
        .collect();
    assert_eq!(alerts.len(), 2, "expected 2 Mermaid Note cards");

    // Card 1: Flowchart
    let flow_title = match &alerts[0][0] {
        DocBlock::Paragraph { spans, .. } => spans_plain_text(spans),
        other => panic!("expected title paragraph, got {other:?}"),
    };
    assert_eq!(flow_title, "Mermaid Diagram · Flowchart");
    let flow_items = match alerts[0].last() {
        Some(DocBlock::List { items }) => items
            .iter()
            .map(|it| spans_plain_text(&it.spans))
            .collect::<Vec<_>>(),
        other => panic!("expected List of flow edges, got {other:?}"),
    };
    assert_eq!(flow_items[0], "Editor Buffer → Diff Engine");
    assert_eq!(flow_items[1], "Diff Engine → Reader View (changed)");

    // Card 2: Sequence Diagram
    let seq_title = match &alerts[1][0] {
        DocBlock::Paragraph { spans, .. } => spans_plain_text(spans),
        other => panic!("expected title paragraph, got {other:?}"),
    };
    assert_eq!(seq_title, "Mermaid Diagram · Sequence Diagram");
    let seq_summary = match &alerts[1][1] {
        DocBlock::Paragraph { spans, .. } => spans_plain_text(spans),
        other => panic!("expected participants summary, got {other:?}"),
    };
    assert_eq!(seq_summary, "Participants: User, Disk");
    let seq_items = match alerts[1].last() {
        Some(DocBlock::List { items }) => items
            .iter()
            .map(|it| spans_plain_text(&it.spans))
            .collect::<Vec<_>>(),
        other => panic!("expected List of sequence messages, got {other:?}"),
    };
    assert_eq!(seq_items[0], "User → Disk: Save NZS1 snapshot");
    assert_eq!(seq_items[1], "Disk → User: OK");

    // Direct helper test for stateDiagram
    let state_card = parse_mermaid_card(
        "stateDiagram-v2\n  [*] --> Editing\n  Editing --> Saved : Ctrl+S",
        1,
    );
    match state_card {
        DocBlock::Alert {
            kind: AlertKind::Note,
            blocks,
            ..
        } => {
            let title = match &blocks[0] {
                DocBlock::Paragraph { spans, .. } => spans_plain_text(spans),
                _ => String::new(),
            };
            assert_eq!(title, "Mermaid Diagram · State Diagram");
        }
        other => panic!("expected Alert, got {other:?}"),
    }
}

// --- RecoveryScheduler & Auto-Save Settings Tests ---

#[test]
fn recovery_scheduler_500ms_continuous_typing_and_idle_guard() {
    let mut sched = RecoveryScheduler::new();
    assert!(!sched.is_dirty());
    assert!(!sched.should_flush(1_000, DEFAULT_RECOVERY_DEBOUNCE_MS));

    // Continuous typing every 100 ms starting at t = 1000
    sched.mark_dirty(1_000);
    assert!(sched.is_dirty());
    assert!(!sched.should_flush(1_100, 500));
    sched.mark_dirty(1_200);
    assert!(!sched.should_flush(1_400, 500));
    sched.mark_dirty(1_450);
    assert!(!sched.should_flush(1_499, 500));
    // At 500 ms since first unflushed edit, flush triggers even during continuous typing.
    assert!(sched.should_flush(1_500, 500));

    sched.mark_flushed(1_500);
    assert!(!sched.is_dirty());
    assert_eq!(sched.last_flush_ms(), 1_500);
    // Idle: never triggers redundant disk writes.
    assert!(!sched.should_flush(5_000, 500));

    // Next edit starts a fresh 500 ms window.
    sched.mark_dirty(5_100);
    assert!(!sched.should_flush(5_599, 500));
    assert!(sched.should_flush(5_600, 500));
}

#[test]
fn settings_ini_roundtrip_auto_save_and_recovery_fields() {
    let defaults = Settings::default();
    assert!(!defaults.auto_save);
    assert_eq!(defaults.auto_save_delay_ms, 1000);
    assert!(defaults.sync_scroll);
    assert_eq!(defaults.scratchpad_recovery_ms, 500);

    let custom = Settings {
        auto_save: true,
        auto_save_delay_ms: 2500,
        sync_scroll: false,
        scratchpad_recovery_ms: 750,
        ..Default::default()
    };
    let ini = custom.to_ini();
    assert!(ini.contains("auto_save=true"));
    assert!(ini.contains("auto_save_delay_ms=2500"));
    assert!(ini.contains("sync_scroll=false"));
    assert!(ini.contains("scratchpad_recovery_ms=750"));

    let parsed = Settings::parse_ini(&ini);
    assert_eq!(parsed, custom);

    // Out-of-range values clamp safely.
    let clamped =
        Settings::parse_ini("[general]\nauto_save_delay_ms=10\nscratchpad_recovery_ms=999999\n");
    assert_eq!(clamped.auto_save_delay_ms, 250);
    assert_eq!(clamped.scratchpad_recovery_ms, 30_000);
}

#[test]
fn latex_math_deep_nesting_and_multibyte_utf8_never_panic() {
    // 2,000-level nested superscripts & fractions must terminate safely without stack overflow.
    let deep_sup = format!("{}x{}", "^{".repeat(2000), "}".repeat(2000));
    let out_sup = render_latex_math(&deep_sup);
    assert!(!out_sup.is_empty());

    let deep_frac = format!("{}{}{}", "\\frac{".repeat(500), "x", "}{1}".repeat(500));
    let out_frac = render_latex_math(&deep_frac);
    assert!(!out_frac.is_empty());

    // Multi-byte UTF-8 (emoji, CJK, accented) adjacent to math delimiters and escaped backslashes.
    let md = "日本語 $x \\é + \\alpha$ 🚀 café $y^2$ and $19.99 + $49.99";
    let processed = preprocess_markdown_math(md);
    assert!(processed.contains("日本語"));
    assert!(processed.contains("🚀 café y²"));
    assert!(processed.contains("$19.99 + $49.99"));

    // Multi-byte UTF-8 diff never panics.
    let diff = compute_unified_diff("こんにちは 🚀\ncafé\n", "こんにちは ✨\ncafé\n", 2);
    assert_eq!(diff.removed, 1);
    assert_eq!(diff.added, 1);
    assert!(diff.unified_text.contains("-こんにちは 🚀"));
    assert!(diff.unified_text.contains("+こんにちは ✨"));
}

#[test]
fn issue_98_inline_backtick_fence_and_linear_bounded_scan() {
    use notezero::core::md_live::{
        collect_markdown_live_spans, compute_markdown_enter, MdEnterAction, MdLiveKind,
    };

    // CommonMark §4.5: backtick fence info string cannot contain backticks; must not swallow doc.
    let doc = "```inline```\n# Heading After\n- item";
    let spans = collect_markdown_live_spans(doc);
    assert!(spans
        .iter()
        .any(|s| s.kind == MdLiveKind::Heading1 && &doc[s.start..s.end] == "Heading After"));
    assert!(!spans.iter().any(|s| s.kind == MdLiveKind::CodeFence));
    assert_eq!(
        compute_markdown_enter(doc, doc.len()),
        Some(MdEnterAction::Insert("\n- ".to_owned()))
    );

    // Worst-case 60 KiB unmatched inline delimiters must complete linearly without quadratic blowup.
    let adversarial = "[a](b ".repeat(10_000);
    let t0 = std::time::Instant::now();
    let adv_spans = collect_markdown_live_spans(&adversarial);
    assert!(adv_spans.is_empty());
    assert!(
        t0.elapsed().as_millis() < 500,
        "adversarial inline scan exceeded 500ms: {:?}",
        t0.elapsed()
    );
}
