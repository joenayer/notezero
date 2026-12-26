//! Delta-style sub-line word/token inline diff highlighting for Linux GTK 3 Reader
//! backed by `notezero::core::inline_diff`.
//!
//! Pairs homologous `DiffLineKind::Removed` / `DiffLineKind::Added` lines within
//! contiguous diff hunks and emits GTK `GtkTextTag` segments (`diff_add` + `diff_add_em`,
//! `diff_del` + `diff_del_em`) matching Win32 `reader_blocks.rs` parity.

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::inline_diff::{pair_hunk_lines, InlineDiffSpan};
use notezero::core::reader::{DiffLineKind, DocBlock};
use notezero::core::settings::ThemeMode;

use crate::linux::gtk_ffi::{cstr, GtkLib, GtkTextBuffer};

const PANGO_WEIGHT_BOLD: std::ffi::c_int = 700;

/// Computes optional sub-line inline diff spans for each block in `blocks`.
///
/// Returns an empty `Vec` immediately when `blocks` lacks either `DiffLineKind::Removed`
/// or `DiffLineKind::Added` entries so non-diff or one-sided documents incur zero allocation.
pub(crate) fn compute_diff_inline_spans(blocks: &[DocBlock]) -> Vec<Option<Vec<InlineDiffSpan>>> {
    let mut has_removed = false;
    let mut has_added = false;
    for b in blocks {
        match b {
            DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                ..
            } => has_removed = true,
            DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                ..
            } => has_added = true,
            _ => {}
        }
        if has_removed && has_added {
            break;
        }
    }
    if !has_removed || !has_added {
        return Vec::new();
    }
    let mut out: Vec<Option<Vec<InlineDiffSpan>>> = vec![None; blocks.len()];
    let mut i = 0usize;
    while i < blocks.len() {
        let mut rem_idx = Vec::new();
        let mut rem_txt = Vec::new();
        while i < blocks.len() {
            if let DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                text,
                ..
            } = &blocks[i]
            {
                rem_idx.push(i);
                rem_txt.push(text.as_str());
                i += 1;
            } else {
                break;
            }
        }
        if rem_idx.is_empty() {
            i += 1;
            continue;
        }
        let mut add_idx = Vec::new();
        let mut add_txt = Vec::new();
        while i < blocks.len() {
            if let DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                text,
                ..
            } = &blocks[i]
            {
                add_idx.push(i);
                add_txt.push(text.as_str());
                i += 1;
            } else {
                break;
            }
        }
        if !add_idx.is_empty() {
            for pair in pair_hunk_lines(&rem_txt, &add_txt) {
                if let Some(&bi) = rem_idx.get(pair.removed_idx) {
                    out[bi] = Some(pair.removed_spans);
                }
                if let Some(&bi) = add_idx.get(pair.added_idx) {
                    out[bi] = Some(pair.added_spans);
                }
            }
        }
    }
    out
}

/// Builds GTK styled segments `(text, tags)` for a single `DocBlock::DiffLine`,
/// overlaying `diff_add_em` / `diff_del_em` on emphasized sub-line token spans.
///
/// Validates that `inline_spans` forms a contiguous, non-overlapping, UTF-8-safe
/// partition of `0..text.len()`; otherwise falls back intact to the full line.
pub(crate) fn build_diff_line_segments(
    kind: DiffLineKind,
    text: &str,
    inline_spans: Option<&[InlineDiffSpan]>,
) -> Vec<(String, Vec<&'static str>)> {
    let base_tag = match kind {
        DiffLineKind::Added => "diff_add",
        DiffLineKind::Removed => "diff_del",
        DiffLineKind::Hunk | DiffLineKind::Header => "diff_hunk",
        DiffLineKind::Context => "code_block",
    };
    let em_tag = match kind {
        DiffLineKind::Added => Some("diff_add_em"),
        DiffLineKind::Removed => Some("diff_del_em"),
        _ => None,
    };

    if let (Some(spans), Some(em)) = (inline_spans, em_tag) {
        if !spans.is_empty() {
            let mut segs: Vec<(String, Vec<&'static str>)> = Vec::with_capacity(spans.len() + 1);
            let mut cursor = 0usize;
            let mut valid = true;
            for sp in spans {
                if sp.start != cursor || sp.start >= sp.end {
                    valid = false;
                    break;
                }
                let Some(slice) = text.get(sp.start..sp.end) else {
                    valid = false;
                    break;
                };
                let tags = if sp.emphasized {
                    vec![base_tag, em]
                } else {
                    vec![base_tag]
                };
                segs.push((slice.to_owned(), tags));
                cursor = sp.end;
            }
            if valid && cursor == text.len() && !segs.is_empty() {
                segs.push(("\n".to_owned(), vec![base_tag]));
                return segs;
            }
        }
    }

    vec![(format!("{text}\n"), vec![base_tag])]
}

/// Registers theme-aware `diff_add_em` and `diff_del_em` GTK text tags on `buf`
/// using `SemanticPalette` tokens matching Win32 `reader_blocks.rs`.
pub(crate) unsafe fn ensure_inline_diff_tags(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode) {
    if buf.is_null() {
        return;
    }
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if table.is_null() {
        return;
    }
    let p = match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    };
    let null: *const std::ffi::c_char = std::ptr::null();
    let has = |name: &str| -> bool {
        let cname = cstr(name);
        !(gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null()
    };

    if !has("diff_add_em") {
        let fg = cstr(&p.pill_ok_fg.to_css_hex());
        let bg = cstr(&p.pill_ok_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("diff_add_em").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("background").as_ptr(),
            bg.as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    if !has("diff_del_em") {
        let fg = cstr(&p.pill_err_fg.to_css_hex());
        let bg = cstr(&p.pill_err_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("diff_del_em").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("background").as_ptr(),
            bg.as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::reader_tags::build_styled_segments_with_hits;

    #[test]
    fn linux_inline_diff_hunk_pairing_and_styled_segments() {
        // 1. Fast path: non-diff, Added-only, and Removed-only documents allocate zero slots.
        let plain = vec![DocBlock::DiffLine {
            kind: DiffLineKind::Context,
            text: " unchanged".to_owned(),
            source_line: 1,
        }];
        assert!(compute_diff_inline_spans(&plain).is_empty());
        let added_only = vec![DocBlock::DiffLine {
            kind: DiffLineKind::Added,
            text: "+only added".to_owned(),
            source_line: 1,
        }];
        assert!(compute_diff_inline_spans(&added_only).is_empty());
        let removed_only = vec![DocBlock::DiffLine {
            kind: DiffLineKind::Removed,
            text: "-only removed".to_owned(),
            source_line: 1,
        }];
        assert!(compute_diff_inline_spans(&removed_only).is_empty());

        // 2. Paired Removed/Added hunk produces exact sub-line emphasis tags in Reader output.
        let blocks = vec![
            DocBlock::DiffLine {
                kind: DiffLineKind::Hunk,
                text: "@@ -1,2 +1,2 @@".to_owned(),
                source_line: 1,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                text: "-let timeout = 30;".to_owned(),
                source_line: 2,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                text: "+let timeout = 60;".to_owned(),
                source_line: 2,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Context,
                text: " fn main() {}".to_owned(),
                source_line: 3,
            },
        ];

        let spans = compute_diff_inline_spans(&blocks);
        assert_eq!(spans.len(), 4);
        assert!(spans[0].is_none());
        assert!(spans[1].is_some());
        assert!(spans[2].is_some());
        assert!(spans[3].is_none());

        let styled = build_styled_segments_with_hits(&blocks, &[]);
        let full_text: String = styled.segments.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            full_text,
            "@@ -1,2 +1,2 @@\n-let timeout = 30;\n+let timeout = 60;\n fn main() {}\n"
        );
        assert!(styled.segments.iter().any(|(s, tags)| s == "30"
            && tags.contains(&"diff_del")
            && tags.contains(&"diff_del_em")));
        assert!(styled.segments.iter().any(|(s, tags)| s == "60"
            && tags.contains(&"diff_add")
            && tags.contains(&"diff_add_em")));

        // Leading '-'/'+' prefix and trailing '\n' carry only base_tag (no emphasis leak).
        let del_segs = build_diff_line_segments(
            DiffLineKind::Removed,
            "-let timeout = 30;",
            spans[1].as_deref(),
        );
        assert!(del_segs[0].0.starts_with('-'));
        assert_eq!(del_segs[0].1, vec!["diff_del"]);
        assert_eq!(del_segs.last(), Some(&("\n".to_owned(), vec!["diff_del"])));
        let add_segs = build_diff_line_segments(
            DiffLineKind::Added,
            "+let timeout = 60;",
            spans[2].as_deref(),
        );
        assert!(add_segs[0].0.starts_with('+'));
        assert_eq!(add_segs[0].1, vec!["diff_add"]);
        assert_eq!(add_segs.last(), Some(&("\n".to_owned(), vec!["diff_add"])));

        // 3. Multibyte UTF-8 tokens highlight cleanly without byte-boundary panics.
        let utf8_blocks = vec![
            DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                text: "-café alpha".to_owned(),
                source_line: 1,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                text: "+café beta".to_owned(),
                source_line: 1,
            },
        ];
        let utf8_styled = build_styled_segments_with_hits(&utf8_blocks, &[]);
        assert!(utf8_styled
            .segments
            .iter()
            .any(|(s, tags)| s == "alpha" && tags.contains(&"diff_del_em")));
        assert!(utf8_styled
            .segments
            .iter()
            .any(|(s, tags)| s == "beta" && tags.contains(&"diff_add_em")));

        // 4. Malformed, partial-valid, mid-UTF-8, gapped, overlapping, or unsorted spans
        //    fall back intact to the full line without silent truncation or panics.
        let bad_spans = [
            InlineDiffSpan {
                start: 100,
                end: 200,
                emphasized: true,
            },
            InlineDiffSpan {
                start: 5,
                end: 2,
                emphasized: false,
            },
        ];
        assert_eq!(
            build_diff_line_segments(DiffLineKind::Added, "+ok", Some(&bad_spans)),
            vec![("+ok\n".to_owned(), vec!["diff_add"])]
        );
        // Partial-valid + mid-UTF-8-boundary ('é' occupies bytes 4..6 in "-café")
        let mid_utf8_spans = [
            InlineDiffSpan {
                start: 0,
                end: 4,
                emphasized: false,
            },
            InlineDiffSpan {
                start: 4,
                end: 5,
                emphasized: true,
            },
            InlineDiffSpan {
                start: 5,
                end: 6,
                emphasized: false,
            },
        ];
        assert_eq!(
            build_diff_line_segments(DiffLineKind::Removed, "-café", Some(&mid_utf8_spans)),
            vec![("-café\n".to_owned(), vec!["diff_del"])]
        );
        // Gapped/truncated and overlapping spans
        let gapped = [InlineDiffSpan {
            start: 0,
            end: 2,
            emphasized: false,
        }];
        assert_eq!(
            build_diff_line_segments(DiffLineKind::Added, "+ok", Some(&gapped)),
            vec![("+ok\n".to_owned(), vec!["diff_add"])]
        );
        let overlapping = [
            InlineDiffSpan {
                start: 0,
                end: 2,
                emphasized: false,
            },
            InlineDiffSpan {
                start: 1,
                end: 3,
                emphasized: true,
            },
        ];
        assert_eq!(
            build_diff_line_segments(DiffLineKind::Added, "+ok", Some(&overlapping)),
            vec![("+ok\n".to_owned(), vec!["diff_add"])]
        );
        // Inline spans on non-Added/Removed lines are ignored.
        let valid_span = [InlineDiffSpan {
            start: 0,
            end: 4,
            emphasized: true,
        }];
        assert_eq!(
            build_diff_line_segments(DiffLineKind::Context, " ctx", Some(&valid_span)),
            vec![(" ctx\n".to_owned(), vec!["code_block"])]
        );

        // 5. Multi-line hunk & consecutive hunks separated by Context pair independently.
        let multi = vec![
            DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                text: "-let a = 1;".to_owned(),
                source_line: 1,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                text: "-let b = 2;".to_owned(),
                source_line: 2,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                text: "+let a = 10;".to_owned(),
                source_line: 1,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                text: "+let b = 20;".to_owned(),
                source_line: 2,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Context,
                text: " sep".to_owned(),
                source_line: 3,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                text: "-only removed".to_owned(),
                source_line: 4,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Context,
                text: " ctx".to_owned(),
                source_line: 5,
            },
            DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                text: "+later added".to_owned(),
                source_line: 6,
            },
        ];
        let multi_spans = compute_diff_inline_spans(&multi);
        assert!(multi_spans[0].is_some() && multi_spans[1].is_some());
        assert!(multi_spans[2].is_some() && multi_spans[3].is_some());
        assert!(multi_spans[4].is_none());
        // Unpaired Removed separated by Context from Added stays None.
        assert!(multi_spans[5].is_none() && multi_spans[7].is_none());
    }
}
