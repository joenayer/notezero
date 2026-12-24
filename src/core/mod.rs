//! 100% safe Rust core for NoteZero (zero `unsafe` code).

pub mod agent_tools;
pub mod bookmarks;
pub(crate) mod cab_inflate;
pub mod checkbox;
pub mod cli;
pub mod code_assist;
pub mod code_fold;
pub mod code_fold_edit;
pub(crate) mod code_outline;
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
pub mod md_list_edit;
pub mod md_live;
pub mod md_table_edit;
pub mod mermaid_raster;
pub mod mermaid_svg;
pub mod multi_cursor;
pub(crate) mod multi_cursor_block;
pub(crate) mod multi_cursor_ops;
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
pub mod replace_in_files;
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

/// Tiny, zero-allocation, guaranteed $O(n \log n)$ in-place heapsort backed by a
/// single non-generic core so sorting distinct types adds zero monomorphized heapsort bloat.
pub fn compact_sort_by<T, F: FnMut(&T, &T) -> std::cmp::Ordering>(slice: &mut [T], mut cmp: F) {
    heapsort_indices(slice.len(), &mut |a, b, do_swap| {
        if do_swap {
            slice.swap(a, b);
            false
        } else {
            cmp(&slice[a], &slice[b]) == std::cmp::Ordering::Less
        }
    });
}

#[inline(never)]
fn heapsort_indices(n: usize, op: &mut dyn FnMut(usize, usize, bool) -> bool) {
    if n < 2 {
        return;
    }
    fn sift(mut root: usize, end: usize, op: &mut dyn FnMut(usize, usize, bool) -> bool) {
        loop {
            let left = root * 2 + 1;
            if left >= end {
                break;
            }
            let right = left + 1;
            let child = if right < end && op(left, right, false) {
                right
            } else {
                left
            };
            if op(root, child, false) {
                op(root, child, true);
                root = child;
            } else {
                break;
            }
        }
    }
    for start in (0..n / 2).rev() {
        sift(start, n, op);
    }
    for end in (1..n).rev() {
        op(0, end, true);
        sift(0, end, op);
    }
}
