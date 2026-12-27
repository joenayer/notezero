//! Zero-dependency line-level unified diff engine for external change inspection.
//!
//! Produces standard unified diff output (`--- Local (Unsaved)` / `+++ On Disk` / `@@ ... @@`)
//! and ready-to-render `Document` ASTs with summary `DocBlock::Badge` and colored
//! `DocBlock::DiffLine` blocks. Guards against huge inputs (> 10,000 lines or large diverged
//! regions) with fast prefix/suffix trimming and a bounded fallback window.

use crate::core::reader::{DiffLineKind, DocBlock, DocFormat, Document};
use std::fmt::Write as _;

/// Maximum line count per side before switching to the bounded-window fallback.
pub const LARGE_FILE_LINE_LIMIT: usize = 10_000;
/// Maximum DP table cells (`mid_a.len() * mid_b.len()`) allowed for exact LCS diffing.
const MAX_DP_CELLS: usize = 1_000_000;
/// Maximum diverged lines emitted per side in bounded-window fallback mode.
const FALLBACK_WINDOW_LINES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffSummary {
    pub added: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub is_identical: bool,
    pub unified_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp<'a> {
    Equal(&'a str),
    Remove(&'a str),
    Add(&'a str),
}

/// Computes a line-level unified diff between `local_text` (unsaved buffer) and `disk_text`.
pub fn compute_unified_diff(
    local_text: &str,
    disk_text: &str,
    context_lines: usize,
) -> DiffSummary {
    let local_lines = split_lines(local_text);
    let disk_lines = split_lines(disk_text);

    let prefix = common_prefix_len(&local_lines, &disk_lines);
    let suffix = common_suffix_len(&local_lines[prefix..], &disk_lines[prefix..]);

    let mid_local = &local_lines[prefix..local_lines.len() - suffix];
    let mid_disk = &disk_lines[prefix..disk_lines.len() - suffix];

    if mid_local.is_empty() && mid_disk.is_empty() {
        return DiffSummary {
            added: 0,
            removed: 0,
            unchanged: local_lines.len(),
            is_identical: true,
            unified_text: String::new(),
        };
    }

    let is_huge_input =
        local_lines.len() > LARGE_FILE_LINE_LIMIT || disk_lines.len() > LARGE_FILE_LINE_LIMIT;
    let dp_cells = mid_local.len().saturating_mul(mid_disk.len());
    let use_fallback = dp_cells > MAX_DP_CELLS
        || (is_huge_input && (mid_local.len() > 512 || mid_disk.len() > 512));

    if use_fallback {
        return build_bounded_fallback_diff(
            &local_lines,
            &disk_lines,
            prefix,
            suffix,
            context_lines,
        );
    }

    let mid_ops = lcs_diff(mid_local, mid_disk);
    let mut ops = Vec::with_capacity(prefix + mid_ops.len() + suffix);
    for &line in &local_lines[..prefix] {
        ops.push(EditOp::Equal(line));
    }
    ops.extend(mid_ops);
    for &line in &local_lines[local_lines.len() - suffix..] {
        ops.push(EditOp::Equal(line));
    }

    let mut added = 0;
    let mut removed = 0;
    let mut unchanged = 0;
    for op in &ops {
        match op {
            EditOp::Equal(_) => unchanged += 1,
            EditOp::Add(_) => added += 1,
            EditOp::Remove(_) => removed += 1,
        }
    }

    let unified_text = format_unified_hunks(&ops, context_lines);
    DiffSummary {
        added,
        removed,
        unchanged,
        is_identical: added == 0 && removed == 0,
        unified_text,
    }
}

/// Builds a ready-to-render `Document` comparing `local_text` against `disk_text`.
pub fn diff_document(title: &str, local_text: &str, disk_text: &str) -> Document {
    let summary = compute_unified_diff(local_text, disk_text, 3);
    let clean_title = title.trim();
    let detail = if clean_title.is_empty() {
        format!("+{} added · -{} removed", summary.added, summary.removed)
    } else {
        format!(
            "+{} added · -{} removed · {clean_title}",
            summary.added, summary.removed
        )
    };

    let mut blocks = Vec::new();
    blocks.push(DocBlock::Badge {
        label: DocFormat::Diff.badge().to_owned(),
        ok: summary.is_identical,
        detail,
    });

    if !summary.is_identical {
        for (idx, line) in summary.unified_text.lines().enumerate() {
            let kind = classify_diff_line(line);
            blocks.push(DocBlock::DiffLine {
                kind,
                text: line.to_owned(),
                source_line: idx + 1,
            });
        }
    }

    Document {
        format: DocFormat::Diff,
        blocks,
    }
}

fn classify_diff_line(line: &str) -> DiffLineKind {
    if line.starts_with("@@") {
        DiffLineKind::Hunk
    } else if line.starts_with("--- ") || line.starts_with("+++ ") {
        DiffLineKind::Header
    } else if line.starts_with('+') {
        DiffLineKind::Added
    } else if line.starts_with('-') {
        DiffLineKind::Removed
    } else {
        DiffLineKind::Context
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

fn common_prefix_len(a: &[&str], b: &[&str]) -> usize {
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

fn common_suffix_len(a: &[&str], b: &[&str]) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

fn lcs_diff<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<EditOp<'a>> {
    let n = a.len();
    let m = b.len();
    let cols = m + 1;
    let mut dp = vec![0u32; (n + 1) * cols];

    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * cols + j] = if a[i] == b[j] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }

    let mut ops = Vec::with_capacity(n + m);
    let mut i = 0;
    let mut j = 0;
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push(EditOp::Equal(a[i]));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
            ops.push(EditOp::Remove(a[i]));
            i += 1;
        } else {
            ops.push(EditOp::Add(b[j]));
            j += 1;
        }
    }
    while i < n {
        ops.push(EditOp::Remove(a[i]));
        i += 1;
    }
    while j < m {
        ops.push(EditOp::Add(b[j]));
        j += 1;
    }
    ops
}

fn build_bounded_fallback_diff(
    local_lines: &[&str],
    disk_lines: &[&str],
    prefix: usize,
    suffix: usize,
    context_lines: usize,
) -> DiffSummary {
    let mid_local = &local_lines[prefix..local_lines.len() - suffix];
    let mid_disk = &disk_lines[prefix..disk_lines.len() - suffix];
    let removed = mid_local.len();
    let added = mid_disk.len();
    let unchanged = prefix + suffix;

    let ctx_before_start = prefix.saturating_sub(context_lines);
    let ctx_before = &local_lines[ctx_before_start..prefix];
    let ctx_after_end = (local_lines.len() - suffix + context_lines).min(local_lines.len());
    let ctx_after = &local_lines[local_lines.len() - suffix..ctx_after_end];

    let shown_local = removed.min(FALLBACK_WINDOW_LINES);
    let shown_disk = added.min(FALLBACK_WINDOW_LINES);

    let old_start = ctx_before_start + 1;
    let old_count = ctx_before.len() + removed + ctx_after.len();
    let new_start = ctx_before_start + 1;
    let new_count = ctx_before.len() + added + ctx_after.len();

    let mut out = String::with_capacity(1024);
    out.push_str("--- Local (Unsaved)\n+++ On Disk\n");
    let _ = writeln!(
        out,
        "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
    );
    for line in ctx_before {
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
    for line in &mid_local[..shown_local] {
        out.push('-');
        out.push_str(line);
        out.push('\n');
    }
    if removed > shown_local {
        let _ = writeln!(
            out,
            "-... ({} more removed lines omitted)",
            removed - shown_local
        );
    }
    for line in &mid_disk[..shown_disk] {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    if added > shown_disk {
        let _ = writeln!(
            out,
            "+... ({} more added lines omitted)",
            added - shown_disk
        );
    }
    for line in ctx_after {
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }

    DiffSummary {
        added,
        removed,
        unchanged,
        is_identical: false,
        unified_text: out,
    }
}

fn format_unified_hunks(ops: &[EditOp<'_>], context_lines: usize) -> String {
    let mut change_ranges: Vec<(usize, usize)> = Vec::new();
    let mut idx = 0;
    while idx < ops.len() {
        if !matches!(ops[idx], EditOp::Equal(_)) {
            let start = idx;
            while idx < ops.len() && !matches!(ops[idx], EditOp::Equal(_)) {
                idx += 1;
            }
            let hunk_start = start.saturating_sub(context_lines);
            let hunk_end = (idx + context_lines).min(ops.len());
            if let Some(last) = change_ranges.last_mut() {
                if hunk_start <= last.1 {
                    last.1 = last.1.max(hunk_end);
                    continue;
                }
            }
            change_ranges.push((hunk_start, hunk_end));
        } else {
            idx += 1;
        }
    }

    if change_ranges.is_empty() {
        return String::new();
    }

    // Precompute 1-based line numbers before each op index.
    let mut old_pos = Vec::with_capacity(ops.len() + 1);
    let mut new_pos = Vec::with_capacity(ops.len() + 1);
    let mut cur_old = 1usize;
    let mut cur_new = 1usize;
    for op in ops {
        old_pos.push(cur_old);
        new_pos.push(cur_new);
        match op {
            EditOp::Equal(_) => {
                cur_old += 1;
                cur_new += 1;
            }
            EditOp::Remove(_) => cur_old += 1,
            EditOp::Add(_) => cur_new += 1,
        }
    }
    old_pos.push(cur_old);
    new_pos.push(cur_new);

    let mut out = String::from("--- Local (Unsaved)\n+++ On Disk\n");
    for (start, end) in change_ranges {
        let old_count = ops[start..end]
            .iter()
            .filter(|op| matches!(op, EditOp::Equal(_) | EditOp::Remove(_)))
            .count();
        let new_count = ops[start..end]
            .iter()
            .filter(|op| matches!(op, EditOp::Equal(_) | EditOp::Add(_)))
            .count();
        let old_start = if old_count == 0 {
            old_pos[start].saturating_sub(1)
        } else {
            old_pos[start]
        };
        let new_start = if new_count == 0 {
            new_pos[start].saturating_sub(1)
        } else {
            new_pos[start]
        };
        let _ = writeln!(
            out,
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
        );
        for op in &ops[start..end] {
            match op {
                EditOp::Equal(line) => {
                    out.push(' ');
                    out.push_str(line);
                }
                EditOp::Remove(line) => {
                    out.push('-');
                    out.push_str(line);
                }
                EditOp::Add(line) => {
                    out.push('+');
                    out.push_str(line);
                }
            }
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::secret_shield::apply_secret_shield;

    #[test]
    fn rule_135_diff_document_applies_secret_shield_when_enabled() {
        let local_tok = ["ghp", "_", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8"].concat();
        let disk_tok = ["ghp", "_", "Z9y8X7w6V5u4T3s2R1q0P9o8N7m6L5k4J3i2"].concat();
        let ctx_tok = ["ghp", "_", "M1n2O3p4Q5r6S7t8U9v0W1x2Y3z4A5b6C7d8"].concat();
        let disk = format!("CTX_KEY={ctx_tok}\nDISK_KEY={disk_tok}\n");
        let local = format!("CTX_KEY={ctx_tok}\nTOKEN={local_tok}\n");

        let mut masked_doc = diff_document("env.txt", &local, &disk);
        apply_secret_shield(&mut masked_doc, true);
        let masked_lines: Vec<&str> = masked_doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                DocBlock::DiffLine { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            masked_lines
                .iter()
                .any(|l| l.starts_with("-TOKEN=") && !l.contains(&local_tok) && l.contains("••")),
            "Expected -TOKEN= diff line with masked secret, got: {masked_lines:?}"
        );
        assert!(
            masked_lines
                .iter()
                .any(|l| l.starts_with("+DISK_KEY=") && !l.contains(&disk_tok) && l.contains("••")),
            "Expected +DISK_KEY= diff line with masked secret, got: {masked_lines:?}"
        );
        assert!(
            masked_lines
                .iter()
                .any(|l| l.starts_with(" CTX_KEY=") && !l.contains(&ctx_tok) && l.contains("••")),
            "Expected context CTX_KEY= diff line with masked secret, got: {masked_lines:?}"
        );
        assert!(
            masked_lines.iter().all(|l| !l.contains(&local_tok)
                && !l.contains(&disk_tok)
                && !l.contains(&ctx_tok)),
            "Raw secret tokens must not appear in masked diff lines: {masked_lines:?}"
        );

        let mut unmasked_doc = diff_document("env.txt", &local, &disk);
        apply_secret_shield(&mut unmasked_doc, false);
        let unmasked_lines: Vec<&str> = unmasked_doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                DocBlock::DiffLine { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            unmasked_lines.iter().any(|l| l.contains(&local_tok))
                && unmasked_lines.iter().any(|l| l.contains(&disk_tok))
                && unmasked_lines.iter().any(|l| l.contains(&ctx_tok)),
            "Expected raw secret tokens when mask_secrets=false, got: {unmasked_lines:?}"
        );
    }
}
