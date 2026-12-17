//! Split-View Two-Document Compare & Clone to Other View core engine.
//!
//! Pure-Rust, zero-dependency logic for side-by-side two-tab diffing with hunk
//! navigation (`Next Difference` / `Previous Difference`) and live Clone View.

use crate::core::diff_engine::{compute_unified_diff, DiffSummary};
use crate::core::reader::{parse_document, DiffLineKind, DocBlock, DocFormat, Document};

/// Secondary pane display mode in Split View.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecondaryPaneMode {
    #[default]
    Off,
    /// Right pane renders a live diff comparing the active tab against `right_tab`.
    CompareTab { right_tab: usize },
    /// Right pane renders an independent live clone of the active tab.
    CloneActive,
}

/// Session state for Split-View Two-Document Compare & Clone to Other View.
#[derive(Debug, Default, Clone)]
pub struct SplitCompareSession {
    pub mode: SecondaryPaneMode,
    pub hunks: Vec<usize>,
    pub cached_left_gen: u64,
    pub cached_right_gen: u64,
    pub cached_doc: Option<Document>,
}

impl SplitCompareSession {
    pub fn is_active(&self) -> bool {
        self.mode != SecondaryPaneMode::Off
    }

    pub fn start_compare(&mut self, right_tab: usize) {
        self.mode = SecondaryPaneMode::CompareTab { right_tab };
        self.cached_doc = None;
    }

    pub fn start_clone(&mut self) {
        self.mode = SecondaryPaneMode::CloneActive;
        self.hunks.clear();
        self.cached_doc = None;
    }

    pub fn exit(&mut self) {
        self.mode = SecondaryPaneMode::Off;
        self.hunks.clear();
        self.cached_doc = None;
    }

    pub fn set_hunks(&mut self, hunks: Vec<usize>) {
        self.hunks = hunks;
    }

    /// Returns the next 1-based hunk line strictly greater than `current_line`, wrapping around.
    pub fn next_hunk_line(&self, current_line: usize) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        self.hunks
            .iter()
            .copied()
            .find(|&l| l > current_line)
            .or_else(|| self.hunks.first().copied())
    }

    /// Returns the previous 1-based hunk line strictly less than `current_line`, wrapping around.
    pub fn prev_hunk_line(&self, current_line: usize) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        self.hunks
            .iter()
            .rev()
            .copied()
            .find(|&l| l < current_line)
            .or_else(|| self.hunks.last().copied())
    }
}

/// Builds a live `Document` comparing two tabs side-by-side along with its `DiffSummary`
/// and 1-based source line numbers of each diff hunk for next/prev navigation.
pub fn build_two_doc_compare_document(
    left_title: &str,
    left_text: &str,
    right_title: &str,
    right_text: &str,
) -> (Document, DiffSummary, Vec<usize>) {
    let summary = compute_unified_diff(left_text, right_text, 3);
    let left_name = if left_title.trim().is_empty() {
        "Left"
    } else {
        left_title.trim()
    };
    let right_name = if right_title.trim().is_empty() {
        "Right"
    } else {
        right_title.trim()
    };

    let detail = format!(
        "+{} added · -{} removed · {} ↔ {}",
        summary.added, summary.removed, left_name, right_name
    );

    let mut blocks = Vec::new();
    blocks.push(DocBlock::Badge {
        label: DocFormat::Diff.badge().to_owned(),
        ok: summary.is_identical,
        detail,
    });

    let mut hunks = Vec::new();
    if summary.is_identical {
        blocks.push(DocBlock::DiffLine {
            kind: DiffLineKind::Context,
            text: format!("No differences between {left_name} and {right_name}."),
            source_line: 1,
        });
    } else {
        blocks.push(DocBlock::DiffLine {
            kind: DiffLineKind::Header,
            text: format!("--- {left_name}"),
            source_line: 1,
        });
        blocks.push(DocBlock::DiffLine {
            kind: DiffLineKind::Header,
            text: format!("+++ {right_name}"),
            source_line: 1,
        });

        let mut cur_left_line: usize = 1;
        for line in summary.unified_text.lines() {
            if line.starts_with("--- ") || line.starts_with("+++ ") {
                continue;
            }
            if let Some(hunk_line) = parse_hunk_start_line(line) {
                cur_left_line = hunk_line;
                if hunks.last().copied() != Some(hunk_line) {
                    hunks.push(hunk_line);
                }
                blocks.push(DocBlock::DiffLine {
                    kind: DiffLineKind::Hunk,
                    text: line.to_owned(),
                    source_line: cur_left_line,
                });
            } else if line.starts_with('+') {
                blocks.push(DocBlock::DiffLine {
                    kind: DiffLineKind::Added,
                    text: line.to_owned(),
                    source_line: cur_left_line,
                });
            } else if line.starts_with('-') {
                blocks.push(DocBlock::DiffLine {
                    kind: DiffLineKind::Removed,
                    text: line.to_owned(),
                    source_line: cur_left_line,
                });
                cur_left_line = cur_left_line.saturating_add(1);
            } else {
                blocks.push(DocBlock::DiffLine {
                    kind: DiffLineKind::Context,
                    text: line.to_owned(),
                    source_line: cur_left_line,
                });
                cur_left_line = cur_left_line.saturating_add(1);
            }
        }
    }

    let doc = Document {
        format: DocFormat::Diff,
        blocks,
    };
    (doc, summary, hunks)
}

/// Builds a live cloned `Document` for Notepad++-style "Clone to Other View".
pub fn build_clone_document(title: &str, text: &str) -> Document {
    parse_document(text, Some(title))
}

fn parse_hunk_start_line(line: &str) -> Option<usize> {
    let rest = line.strip_prefix("@@ -")?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<usize>().ok().map(|n| n.max(1))
}
