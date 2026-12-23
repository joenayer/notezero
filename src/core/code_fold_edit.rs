//! Editable folded-view projection and lossless live collapsed-region edit reconciliation.
//! Zero `unsafe` code, zero external crates, O(N + R) linear pass.

use crate::core::code_fold::{detect_fold_regions, FoldRegion, FoldState};

/// Bounded lookahead window for matching surviving collapsed headers in multi-line edits.
/// Keeps reconciliation strictly O(N) even on adversarial 256 KiB multi-line replacements.
const MAX_HEADER_LOOKAHEAD: usize = 64;

/// Bidirectional projection between canonical document lines and visible editor lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldProjection {
    /// Verbatim visible source lines joined with `\n` (never contains `… [N lines]` placeholders).
    pub text: String,
    /// For each 0-based visual editor line, its exact 0-based canonical source line index.
    pub visible_source_lines: Vec<usize>,
}

impl FoldProjection {
    /// Maps a 0-based visual editor line to its 0-based canonical source line.
    pub fn source_line_for_visual(&self, vis_line0: usize) -> Option<usize> {
        self.visible_source_lines.get(vis_line0).copied()
    }

    /// Maps a 0-based canonical source line to its 0-based visual editor line.
    /// If `src_line0` is hidden inside a collapsed region, returns its collapsed header's visual line.
    pub fn visual_line_for_source(&self, src_line0: usize) -> usize {
        if self.visible_source_lines.is_empty() {
            return 0;
        }
        match self.visible_source_lines.binary_search(&src_line0) {
            Ok(vis) => vis,
            Err(insert_pos) => insert_pos.saturating_sub(1),
        }
    }
}

/// Builds an O(N + R) boolean mask where `mask[line]` is `true` iff `line` is hidden inside a
/// collapsed fold region. Requires `regions` sorted by `start_line` (guaranteed by `detect_fold_regions`).
pub fn hidden_line_mask(line_count: usize, regions: &[FoldRegion], fold: &FoldState) -> Vec<bool> {
    let mut mask = vec![false; line_count];
    if fold.is_empty() || line_count == 0 {
        return mask;
    }
    let mut covered_end = 0usize;
    for r in regions {
        if !fold.is_collapsed(r.start_line) {
            continue;
        }
        let start = (r.start_line + 1).max(covered_end);
        let end = (r.end_line + 1).min(line_count);
        if start < end {
            for slot in &mut mask[start..end] {
                *slot = true;
            }
            covered_end = covered_end.max(end);
        }
    }
    mask
}

/// Computes only the `visible_source_lines` map without allocating or copying document text.
pub fn visible_source_line_map(
    canonical: &str,
    regions: &[FoldRegion],
    fold: &FoldState,
) -> Vec<usize> {
    let (orig_lines, _) = split_lines_exact(canonical);
    if fold.is_empty() {
        return (0..orig_lines.len()).collect();
    }
    let hidden = hidden_line_mask(orig_lines.len(), regions, fold);
    let mut out = Vec::with_capacity(orig_lines.len());
    for (idx, &is_hidden) in hidden.iter().enumerate() {
        if !is_hidden {
            out.push(idx);
        }
    }
    out
}

/// Splits `s` into exact line slices plus whether `s` ended with `\n`.
fn split_lines_exact(s: &str) -> (Vec<&str>, bool) {
    if s.is_empty() {
        return (Vec::new(), false);
    }
    if let Some(body) = s.strip_suffix('\n') {
        (body.split('\n').collect(), true)
    } else {
        (s.split('\n').collect(), false)
    }
}

#[inline]
fn strip_cr(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

/// Joins exact line slices back into a single LF-normalized string, preserving trailing `\n`.
fn join_lines_exact(lines: &[&str], trailing_nl: bool) -> String {
    if lines.is_empty() {
        return if trailing_nl {
            "\n".to_owned()
        } else {
            String::new()
        };
    }
    let cap: usize = lines.iter().map(|l| l.len() + 1).sum();
    let mut out = String::with_capacity(cap);
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(line);
    }
    if trailing_nl {
        out.push('\n');
    }
    out
}

/// Shifts a collapsed outer header AND any nested inner collapsed headers hidden beneath it.
fn push_shifted_collapsed(
    old_header: usize,
    hidden_len: usize,
    new_header: usize,
    fold: &FoldState,
    new_collapsed: &mut Vec<usize>,
) {
    let old_end = old_header.saturating_add(hidden_len);
    for &c in fold.collapsed_lines() {
        if c < old_header {
            continue;
        }
        if c > old_end {
            break;
        }
        let offset = c - old_header;
        new_collapsed.push(new_header.saturating_add(offset));
    }
}

/// Projects `canonical` into an editable folded buffer containing only visible source lines
/// plus the exact visual→source line map. Never injects synthetic placeholder text.
pub fn project_editable_view(
    canonical: &str,
    regions: &[FoldRegion],
    fold: &FoldState,
) -> FoldProjection {
    let (orig_lines, trailing_nl) = split_lines_exact(canonical);
    if fold.is_empty() {
        return FoldProjection {
            text: canonical.to_owned(),
            visible_source_lines: (0..orig_lines.len()).collect(),
        };
    }
    let hidden = hidden_line_mask(orig_lines.len(), regions, fold);
    let mut vis_lines = Vec::with_capacity(orig_lines.len());
    let mut visible_source_lines = Vec::with_capacity(orig_lines.len());
    for (idx, &line) in orig_lines.iter().enumerate() {
        if hidden[idx] {
            continue;
        }
        vis_lines.push(line);
        visible_source_lines.push(idx);
    }
    FoldProjection {
        text: join_lines_exact(&vis_lines, trailing_nl),
        visible_source_lines,
    }
}

/// Merges edits made in the projected visible editor (`edited_visible`) back into `canonical`
/// without losing any hidden collapsed lines, shifting `fold` indices (including nested folds)
/// cleanly and auto-unfolding any region whose header line was structurally broken or deleted.
pub fn reconcile_projected_edit(
    canonical: &str,
    edited_visible: &str,
    fold: &mut FoldState,
    path_or_ext: Option<&str>,
) -> String {
    if fold.is_empty() {
        return edited_visible.to_owned();
    }
    let old_regions = detect_fold_regions(canonical, path_or_ext);
    let (orig_lines, old_trailing_nl) = split_lines_exact(canonical);
    let hidden = hidden_line_mask(orig_lines.len(), &old_regions, fold);
    let mut vis_indices: Vec<usize> = Vec::with_capacity(orig_lines.len());
    for (idx, &is_hidden) in hidden.iter().enumerate() {
        if !is_hidden {
            vis_indices.push(idx);
        }
    }
    if vis_indices.len() == orig_lines.len() {
        fold.reconcile_on_edit(&detect_fold_regions(edited_visible, path_or_ext));
        return edited_visible.to_owned();
    }

    let hidden_after = |k: usize| -> &[&str] {
        let start = vis_indices[k] + 1;
        let end = vis_indices.get(k + 1).copied().unwrap_or(orig_lines.len());
        if start < end {
            &orig_lines[start..end]
        } else {
            &[]
        }
    };

    let (new_lines, new_trailing_nl) = split_lines_exact(edited_visible);
    let old_vlen = vis_indices.len();
    let new_vlen = new_lines.len();
    let min_len = old_vlen.min(new_vlen);

    let mut prefix = 0usize;
    while prefix < min_len
        && strip_cr(orig_lines[vis_indices[prefix]]) == strip_cr(new_lines[prefix])
    {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < (min_len - prefix)
        && strip_cr(orig_lines[vis_indices[old_vlen - 1 - suffix]])
            == strip_cr(new_lines[new_vlen - 1 - suffix])
    {
        suffix += 1;
    }

    let mut out_lines: Vec<&str> = Vec::with_capacity(orig_lines.len().max(new_vlen));
    let mut new_collapsed: Vec<usize> = Vec::new();

    // 1. Unchanged leading visible lines + their attached hidden blocks.
    for (k, &line) in new_lines.iter().enumerate().take(prefix) {
        let cur_src = out_lines.len();
        out_lines.push(line);
        let h = hidden_after(k);
        if !h.is_empty() {
            push_shifted_collapsed(vis_indices[k], h.len(), cur_src, fold, &mut new_collapsed);
            out_lines.extend_from_slice(h);
        }
    }

    // 2. Changed middle range: anchor surviving headers in order; never invert or drop hidden lines.
    let old_mid_end = old_vlen - suffix;
    let new_mid_end = new_vlen - suffix;
    let mut cursor = prefix;
    let single_in_place = (old_mid_end - prefix) == 1 && (new_mid_end - prefix) == 1;

    for k in prefix..old_mid_end {
        let h = hidden_after(k);
        if h.is_empty() {
            continue;
        }
        let header = strip_cr(orig_lines[vis_indices[k]]);
        let look_end = new_mid_end.min(cursor.saturating_add(MAX_HEADER_LOOKAHEAD));
        if let Some(rel) = new_lines[cursor..look_end]
            .iter()
            .position(|&l| strip_cr(l) == header)
        {
            let matched = cursor + rel;
            out_lines.extend_from_slice(&new_lines[cursor..=matched]);
            let cur_src = out_lines.len().saturating_sub(1);
            push_shifted_collapsed(vis_indices[k], h.len(), cur_src, fold, &mut new_collapsed);
            out_lines.extend_from_slice(h);
            cursor = matched + 1;
        } else if single_in_place {
            let cur_src = out_lines.len();
            out_lines.push(new_lines[cursor]);
            push_shifted_collapsed(vis_indices[k], h.len(), cur_src, fold, &mut new_collapsed);
            out_lines.extend_from_slice(h);
            cursor = new_mid_end;
        } else {
            // Header was edited or deleted in a multi-line edit: emit the replacement line first
            // (if one remains at `cursor`) so an edited header stays above its hidden body, then
            // splice hidden lines back (auto-unfolded) so zero code is ever silently lost.
            if cursor < new_mid_end {
                out_lines.push(new_lines[cursor]);
                cursor += 1;
            }
            out_lines.extend_from_slice(h);
        }
    }
    if cursor < new_mid_end {
        out_lines.extend_from_slice(&new_lines[cursor..new_mid_end]);
    }

    // 3. Unchanged trailing visible lines + their attached hidden blocks (shifted cleanly).
    for j in 0..suffix {
        let k = old_mid_end + j;
        let nk = new_mid_end + j;
        let cur_src = out_lines.len();
        out_lines.push(new_lines[nk]);
        let h = hidden_after(k);
        if !h.is_empty() {
            push_shifted_collapsed(vis_indices[k], h.len(), cur_src, fold, &mut new_collapsed);
            out_lines.extend_from_slice(h);
        }
    }

    let trailing_nl = if new_lines.is_empty() && !out_lines.is_empty() {
        old_trailing_nl
    } else {
        new_trailing_nl
    };
    let merged = join_lines_exact(&out_lines, trailing_nl);
    let new_regions = detect_fold_regions(&merged, path_or_ext);
    fold.set_collapsed(new_collapsed);
    fold.reconcile_on_edit(&new_regions);
    merged
}
