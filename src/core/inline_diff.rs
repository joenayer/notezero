//! Delta-style sub-line word/token inline diff highlighting engine.
//!
//! Pairs homologous removed/added lines within diff hunks and computes exact
//! UTF-8 byte spans for changed tokens using bounded LCS with an O(N) common
//! prefix/suffix fallback on very long lines (zero quadratic blowup, zero `unsafe`).

/// A UTF-8 byte slice `[start..end]` of a diff line with sub-line emphasis flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineDiffSpan {
    pub start: usize,
    pub end: usize,
    pub emphasized: bool,
}

/// A homologous `(removed_idx, added_idx)` line pair inside a diff hunk along with
/// its computed sub-line emphasis spans (including the leading `-`/`+` prefix).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkLinePair {
    pub removed_idx: usize,
    pub added_idx: usize,
    pub removed_spans: Vec<InlineDiffSpan>,
    pub added_spans: Vec<InlineDiffSpan>,
}

const MAX_LCS_TOKENS: usize = 160;
const MIN_SIMILARITY_NUM: usize = 3;
const MIN_SIMILARITY_DEN: usize = 10;

/// Splits `s` into contiguous word, whitespace, or single-punctuation byte ranges.
fn tokenize_spans(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let mut end = start + ch.len_utf8();
        if ch.is_alphanumeric() || ch == '_' {
            while let Some(&(i, next_ch)) = chars.peek() {
                if next_ch.is_alphanumeric() || next_ch == '_' {
                    end = i + next_ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
        } else if ch.is_whitespace() {
            while let Some(&(i, next_ch)) = chars.peek() {
                if next_ch.is_whitespace() {
                    end = i + next_ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
        }
        out.push((start, end));
    }
    out
}

/// Merges adjacent spans with identical `emphasized` state and drops empty spans.
fn coalesce_spans(raw: Vec<InlineDiffSpan>) -> Vec<InlineDiffSpan> {
    let mut out: Vec<InlineDiffSpan> = Vec::with_capacity(raw.len());
    for sp in raw {
        if sp.start >= sp.end {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.emphasized == sp.emphasized && last.end == sp.start {
                last.end = sp.end;
                continue;
            }
        }
        out.push(sp);
    }
    out
}

/// Computes sub-line inline diff spans for a pair of lines `(old, new)`.
///
/// Uses bounded token LCS for lines up to `MAX_LCS_TOKENS` tokens and falls back to
/// exact O(N) token prefix/suffix trimming for huge lines so rendering stays instant.
pub fn compute_inline_diff_pair(
    old: &str,
    new: &str,
) -> (Vec<InlineDiffSpan>, Vec<InlineDiffSpan>) {
    if old == new {
        let a = if old.is_empty() {
            Vec::new()
        } else {
            vec![InlineDiffSpan {
                start: 0,
                end: old.len(),
                emphasized: false,
            }]
        };
        let b = if new.is_empty() {
            Vec::new()
        } else {
            vec![InlineDiffSpan {
                start: 0,
                end: new.len(),
                emphasized: false,
            }]
        };
        return (a, b);
    }

    let old_toks = tokenize_spans(old);
    let new_toks = tokenize_spans(new);

    // Strip common token prefix & suffix in O(N) first.
    let mut pref = 0usize;
    let min_len = old_toks.len().min(new_toks.len());
    while pref < min_len {
        let (os, oe) = old_toks[pref];
        let (ns, ne) = new_toks[pref];
        if old.get(os..oe) == new.get(ns..ne) {
            pref += 1;
        } else {
            break;
        }
    }

    let mut suff = 0usize;
    while pref + suff < min_len {
        let (os, oe) = old_toks[old_toks.len() - 1 - suff];
        let (ns, ne) = new_toks[new_toks.len() - 1 - suff];
        if old.get(os..oe) == new.get(ns..ne) {
            suff += 1;
        } else {
            break;
        }
    }

    let old_mid = &old_toks[pref..old_toks.len().saturating_sub(suff)];
    let new_mid = &new_toks[pref..new_toks.len().saturating_sub(suff)];

    let mut old_matched = vec![false; old_toks.len()];
    let mut new_matched = vec![false; new_toks.len()];
    for m in old_matched.iter_mut().take(pref) {
        *m = true;
    }
    for m in new_matched.iter_mut().take(pref) {
        *m = true;
    }
    for i in 0..suff {
        let oi = old_toks.len() - 1 - i;
        let ni = new_toks.len() - 1 - i;
        old_matched[oi] = true;
        new_matched[ni] = true;
    }

    if !old_mid.is_empty()
        && !new_mid.is_empty()
        && old_mid.len() <= MAX_LCS_TOKENS
        && new_mid.len() <= MAX_LCS_TOKENS
    {
        let m = old_mid.len();
        let n = new_mid.len();
        let cols = n + 1;
        let mut dp = vec![0u16; (m + 1) * cols];
        for i in (0..m).rev() {
            let (os, oe) = old_mid[i];
            let ot = old.get(os..oe).unwrap_or("");
            for j in (0..n).rev() {
                let (ns, ne) = new_mid[j];
                let nt = new.get(ns..ne).unwrap_or("");
                dp[i * cols + j] = if ot == nt {
                    dp[(i + 1) * cols + (j + 1)].saturating_add(1)
                } else {
                    dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
                };
            }
        }
        let mut i = 0usize;
        let mut j = 0usize;
        while i < m && j < n {
            let (os, oe) = old_mid[i];
            let (ns, ne) = new_mid[j];
            if old.get(os..oe) == new.get(ns..ne) {
                old_matched[pref + i] = true;
                new_matched[pref + j] = true;
                i += 1;
                j += 1;
            } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }

    let old_spans: Vec<InlineDiffSpan> = old_toks
        .iter()
        .enumerate()
        .map(|(idx, &(start, end))| InlineDiffSpan {
            start,
            end,
            emphasized: !old_matched[idx],
        })
        .collect();
    let new_spans: Vec<InlineDiffSpan> = new_toks
        .iter()
        .enumerate()
        .map(|(idx, &(start, end))| InlineDiffSpan {
            start,
            end,
            emphasized: !new_matched[idx],
        })
        .collect();

    (coalesce_spans(old_spans), coalesce_spans(new_spans))
}

fn similarity_passes(old_body: &str, new_body: &str, old_spans: &[InlineDiffSpan]) -> bool {
    let total = old_body.len().max(new_body.len());
    if total == 0 {
        return false;
    }
    let unchanged: usize = old_spans
        .iter()
        .filter(|s| !s.emphasized)
        .map(|s| s.end.saturating_sub(s.start))
        .sum();
    unchanged.saturating_mul(MIN_SIMILARITY_DEN) >= total.saturating_mul(MIN_SIMILARITY_NUM)
}

fn shift_spans_with_prefix(prefix_len: usize, spans: Vec<InlineDiffSpan>) -> Vec<InlineDiffSpan> {
    let mut out = Vec::with_capacity(spans.len() + 1);
    if prefix_len > 0 {
        out.push(InlineDiffSpan {
            start: 0,
            end: prefix_len,
            emphasized: false,
        });
    }
    for sp in spans {
        out.push(InlineDiffSpan {
            start: sp.start + prefix_len,
            end: sp.end + prefix_len,
            emphasized: sp.emphasized,
        });
    }
    coalesce_spans(out)
}

/// Pairs homologous removed (`-`) and added (`+`) lines within a contiguous diff hunk.
///
/// Only emits pairs whose unchanged byte similarity meets the Delta-style threshold (`>= 30%`)
/// so unrelated insertions/deletions do not produce noisy false highlights.
pub fn pair_hunk_lines(removed: &[&str], added: &[&str]) -> Vec<HunkLinePair> {
    let count = removed.len().min(added.len()).min(64);
    let mut pairs = Vec::new();
    for idx in 0..count {
        let r_line = removed[idx];
        let a_line = added[idx];
        let (r_pref, r_body) = if let Some(b) = r_line.strip_prefix('-') {
            (1usize, b)
        } else {
            (0usize, r_line)
        };
        let (a_pref, a_body) = if let Some(b) = a_line.strip_prefix('+') {
            (1usize, b)
        } else {
            (0usize, a_line)
        };
        let (r_raw, a_raw) = compute_inline_diff_pair(r_body, a_body);
        if similarity_passes(r_body, a_body, &r_raw) {
            pairs.push(HunkLinePair {
                removed_idx: idx,
                added_idx: idx,
                removed_spans: shift_spans_with_prefix(r_pref, r_raw),
                added_spans: shift_spans_with_prefix(a_pref, a_raw),
            });
        }
    }
    pairs
}
