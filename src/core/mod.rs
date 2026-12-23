//! 100% safe Rust core for NoteZero (zero `unsafe` code).

pub mod agent_tools;
pub mod bookmarks;
pub(crate) mod cab_inflate;
pub mod checkbox;
pub mod cli;
pub mod code_assist;
pub mod command_palette;
pub mod command_spec;
pub mod design_tokens;
pub mod diff_engine;
pub mod encoding;
pub mod file_watch;
pub mod find_in_files;
pub mod focus_mode;
pub mod image_codec;
pub mod inline_diff;
pub(crate) mod json_fmt;
pub mod load_progress;
pub mod macros;
pub mod mcp_jail;
pub mod mcp_json;
pub(crate) mod mcp_schema;
pub mod mcp_server;
pub mod md_live;
pub mod md_table_edit;
pub mod mermaid_raster;
pub mod mermaid_svg;
pub mod multi_cursor;
pub mod onenote;
pub(crate) mod onenote_store;
pub(crate) mod onenote_util;
pub mod reader;
pub mod reader_cache;
pub mod reader_formats;
pub mod reader_html;
pub mod reader_html_doc;
pub mod reader_html_rich;
pub mod reader_image;
pub mod reader_markdown;
pub mod reader_math;
pub(crate) mod reader_math_ast;
pub mod reader_math_visual;
pub(crate) mod reader_md_inline;
pub(crate) mod reader_md_tables;
pub mod reader_mermaid;
pub mod reader_outline;
pub mod reader_pdf;
pub(crate) mod reader_pdf_ser;
pub(crate) mod reader_pdf_symbol;
pub mod reader_search;
pub mod reader_structured;
pub mod reader_xml;
pub mod regex;
pub(crate) mod regex_parse;
pub mod search;
pub mod search_badge;
pub mod secret_shield;
pub mod security;
pub mod session;
pub mod settings;
pub mod spellcheck;
pub mod split_compare;
pub mod status_inspector;
pub mod sync_scroll;
pub mod syntax;
pub mod text_ops;
pub mod undo;
pub mod wikilinks;
pub mod workspace;

/// Tiny, zero-allocation, guaranteed $O(n \log n)$ in-place heapsort that avoids
/// stamping out ~6 KiB of `core::slice::sort` (`driftsort`/`ipnsort`) per monomorphized type.
pub fn compact_sort_by<T, F: FnMut(&T, &T) -> std::cmp::Ordering>(slice: &mut [T], mut cmp: F) {
    heapsort_dyn(slice, &mut cmp);
}

fn heapsort_dyn<T>(slice: &mut [T], cmp: &mut dyn FnMut(&T, &T) -> std::cmp::Ordering) {
    let n = slice.len();
    if n < 2 {
        return;
    }
    fn sift<T>(
        s: &mut [T],
        mut root: usize,
        end: usize,
        cmp: &mut dyn FnMut(&T, &T) -> std::cmp::Ordering,
    ) {
        loop {
            let left = root * 2 + 1;
            if left >= end {
                break;
            }
            let right = left + 1;
            let child = if right < end && cmp(&s[left], &s[right]) == std::cmp::Ordering::Less {
                right
            } else {
                left
            };
            if cmp(&s[root], &s[child]) == std::cmp::Ordering::Less {
                s.swap(root, child);
                root = child;
            } else {
                break;
            }
        }
    }
    for start in (0..n / 2).rev() {
        sift(slice, start, n, cmp);
    }
    for end in (1..n).rev() {
        slice.swap(0, end);
        sift(slice, 0, end, cmp);
    }
}
