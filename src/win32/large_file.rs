//! Zero-copy fast-path helpers for instant large-file opening, capped Reader View preview,
//! and O(log N) viewport culling. Pure safe Rust with zero Win32 FFI dependencies so it can
//! be unit-tested on both Linux and Windows.

use std::ops::Range;

use notezero::core::encoding::{
    compute_stats, decode_bytes, decode_bytes_with, to_utf16_crlf_nul, Encoding, LineEnding,
    TextStats,
};
use notezero::core::reader::{DocBlock, DocFormat, Document};
use notezero::core::settings::ReaderMode;

/// Files larger than 256 KiB auto-disable Win32 `EDIT` word wrap, open directly in Source
/// mode, skip full-buffer `UndoStack` snapshots, and debounce `EN_CHANGE` syncs.
pub(crate) const LARGE_FILE_THRESHOLD: usize = 256 * 1024;

/// Maximum byte prefix parsed synchronously when a user switches a large file to Reader/Split.
pub(crate) const READER_PREVIEW_MAX_BYTES: usize = 256 * 1024;

/// Vertical overscan margin (in 96-DPI logical pixels) kept around the visible Reader viewport.
pub(crate) const VIEWPORT_CULL_MARGIN_DP: i32 = 200;

/// Initial UTF-8 byte prefix loaded synchronously into Win32 `EDIT` for instant first paint.
pub(crate) const INITIAL_EDIT_CHUNK_BYTES: usize = 128 * 1024;

/// Incremental UTF-8 byte chunk appended per timer tick while hydrating a large file.
pub(crate) const HYDRATE_CHUNK_BYTES: usize = 512 * 1024;

/// Returns `true` when `byte_len` exceeds the large-file fast-path threshold (256 KiB).
pub(crate) fn is_large_file(byte_len: usize) -> bool {
    byte_len > LARGE_FILE_THRESHOLD
}

/// Chooses the initial `ReaderMode` when opening a file: plain text or any file larger than
/// `LARGE_FILE_THRESHOLD` opens directly in `ReaderMode::Source` to avoid synchronous AST parsing.
pub(crate) fn initial_view_mode(format: DocFormat, byte_len: usize) -> ReaderMode {
    if is_large_file(byte_len) || !format.supports_reader_default() {
        ReaderMode::Source
    } else {
        ReaderMode::Reader
    }
}

/// Decodes raw file bytes into LF-normalized text, detected `Encoding`, `LineEnding`, and
/// `TextStats`. Uses a single-pass in-place compaction fast path for ASCII UTF-8/UTF-8-BOM
/// files (zero redundant multi-MB allocations).
pub(crate) fn fast_decode_owned(
    mut bytes: Vec<u8>,
    force_enc: Option<Encoding>,
) -> (String, Encoding, LineEnding, TextStats) {
    let can_ascii_fast = match force_enc {
        None => !bytes.starts_with(&[0xFF, 0xFE]) && !bytes.starts_with(&[0xFE, 0xFF]),
        Some(Encoding::Utf8 | Encoding::Utf8Bom) => true,
        Some(_) => false,
    };

    if can_ascii_fast {
        let (has_bom, start) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            (true, 3usize)
        } else {
            (false, 0usize)
        };
        if bytes[start..].is_ascii() {
            let encoding = match force_enc {
                Some(enc) => enc,
                None if has_bom => Encoding::Utf8Bom,
                None => Encoding::Utf8,
            };
            let (line_ending, stats) = compact_ascii_to_lf_and_stats(&mut bytes, start);
            let text = String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            return (text, encoding, line_ending, stats);
        }
    }

    let decoded = match force_enc {
        Some(enc) => decode_bytes_with(&bytes, enc),
        None => decode_bytes(&bytes),
    };
    drop(bytes);
    let stats = compute_stats(&decoded.text);
    (decoded.text, decoded.encoding, decoded.line_ending, stats)
}

/// In-place single-pass ASCII CRLF/CR -> LF compaction combined with line-ending detection and
/// exact `TextStats` computation.
fn compact_ascii_to_lf_and_stats(bytes: &mut Vec<u8>, start: usize) -> (LineEnding, TextStats) {
    let len = bytes.len();
    if start >= len {
        bytes.clear();
        return (
            LineEnding::Crlf,
            TextStats {
                chars: 0,
                words: 0,
                lines: 1,
                bytes: 0,
                reading_minutes: 0,
            },
        );
    }

    let mut read = start;
    let mut write = 0usize;
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;
    let mut words = 0usize;
    let mut newlines = 0usize;
    let mut in_word = false;

    while read < len {
        let b = bytes[read];
        let out_b = if b == b'\r' {
            if read + 1 < len && bytes[read + 1] == b'\n' {
                crlf += 1;
                read += 2;
            } else {
                cr += 1;
                read += 1;
            }
            newlines += 1;
            in_word = false;
            b'\n'
        } else if b == b'\n' {
            lf += 1;
            read += 1;
            newlines += 1;
            in_word = false;
            b'\n'
        } else {
            read += 1;
            if b.is_ascii_whitespace() {
                in_word = false;
            } else if !in_word {
                in_word = true;
                words += 1;
            }
            b
        };
        bytes[write] = out_b;
        write += 1;
    }
    bytes.truncate(write);

    let line_ending = if crlf >= lf && crlf >= cr {
        LineEnding::Crlf
    } else if lf >= cr {
        LineEnding::Lf
    } else {
        LineEnding::Cr
    };
    let reading_minutes = if words == 0 { 0 } else { words.div_ceil(200) };
    let stats = TextStats {
        chars: write,
        words,
        lines: newlines + 1,
        bytes: write,
        reading_minutes,
    };
    (line_ending, stats)
}

/// Converts LF-normalized UTF-8 text into a NUL-terminated UTF-16 CRLF buffer for Win32
/// `SetWindowTextW`, using a tight branch-minimal ASCII fast path when possible.
pub(crate) fn fast_utf16_crlf_nul(text: &str) -> Vec<u16> {
    if !text.is_ascii() {
        return to_utf16_crlf_nul(text);
    }
    let bytes = text.as_bytes();
    let nl_count = bytes.iter().filter(|&&b| b == b'\n').count();
    let mut out = Vec::with_capacity(bytes.len() + nl_count + 1);
    for &b in bytes {
        if b == b'\n' {
            out.push(b'\r' as u16);
            out.push(b'\n' as u16);
        } else {
            out.push(b as u16);
        }
    }
    out.push(0);
    out
}

/// Slices a UTF-8 char-boundary-safe prefix up to `max_bytes`, preferring the last newline
/// boundary in the second half of the window so Reader View doesn't split a line mid-token.
pub(crate) fn slice_reader_prefix(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let slice = &text[..end];
    if let Some(nl) = slice.rfind('\n') {
        if nl >= max_bytes / 2 {
            return &slice[..=nl];
        }
    }
    slice
}

/// Formats a byte count cleanly for the large-file Reader preview banner (e.g., `"5.2 MB"`).
pub(crate) fn format_file_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        let mib = 1024u64 * 1024u64;
        let tenths = (bytes as u64).saturating_mul(10).saturating_add(mib / 2) / mib;
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// Parses a `Document` for Reader View with explicit Secret Shield control (`mask_secrets`).
pub(crate) fn parse_reader_document_cached_opts(
    cache: &mut notezero::core::reader_cache::IncrementalReaderCache,
    text: &str,
    path: Option<&str>,
    mask_secrets: bool,
) -> Document {
    if text.len() <= READER_PREVIEW_MAX_BYTES {
        return cache.parse_document_with_options(text, path, mask_secrets);
    }
    let prefix = slice_reader_prefix(text, READER_PREVIEW_MAX_BYTES);
    let mut doc = cache.parse_document_with_options(prefix, path, mask_secrets);
    let size_label = format_file_size(text.len());
    doc.blocks.insert(
        0,
        DocBlock::Badge {
            label: format!("Large file ({size_label})"),
            ok: false,
            detail: "showing first 256 KB in Reader View; switch to Source for full file"
                .to_owned(),
        },
    );
    doc
}

/// Parses a `Document` for Reader View, capping multi-MB files to `READER_PREVIEW_MAX_BYTES`
/// and prepending a subtle notice banner directing the user to Source view for the full file.
pub(crate) fn parse_reader_document(text: &str, path: Option<&str>) -> Document {
    parse_reader_document_with_options(text, path, true)
}

pub(crate) fn parse_reader_document_with_options(
    text: &str,
    path: Option<&str>,
    mask_secrets: bool,
) -> Document {
    if text.len() <= READER_PREVIEW_MAX_BYTES {
        return notezero::core::reader::parse_document_with_options(text, path, mask_secrets);
    }
    let prefix = slice_reader_prefix(text, READER_PREVIEW_MAX_BYTES);
    let mut doc = notezero::core::reader::parse_document_with_options(prefix, path, mask_secrets);
    let size_label = format_file_size(text.len());
    doc.blocks.insert(
        0,
        DocBlock::Badge {
            label: format!("Large file ({size_label})"),
            ok: false,
            detail: "showing first 256 KB in Reader View; switch to Source for full file"
                .to_owned(),
        },
    );
    doc
}

/// Returns the half-open index range of top-level blocks overlapping
/// `[scroll_y - margin, scroll_y + view_h + margin]` in $O(\log B)$ time.
pub(crate) fn visible_block_range(
    block_tops: &[i32],
    block_bottoms: &[i32],
    scroll_y: i32,
    view_h: i32,
    margin: i32,
) -> Range<usize> {
    let n = block_tops.len().min(block_bottoms.len());
    if n == 0 {
        return 0..0;
    }
    let min_y = scroll_y.saturating_sub(margin);
    let max_y = scroll_y.saturating_add(view_h).saturating_add(margin);
    let start = block_bottoms[..n].partition_point(|&b| b < min_y);
    let end = block_tops[..n].partition_point(|&t| t <= max_y);
    start..end.max(start).min(n)
}

/// Returns a UTF-8 char-boundary-safe end offset for the next chunk starting at `start`
/// (up to `max_bytes`), preferring a newline boundary so lines are never split mid-token.
pub(crate) fn next_chunk_end(text: &str, start: usize, max_bytes: usize) -> usize {
    if start >= text.len() {
        return text.len();
    }
    let target = start.saturating_add(max_bytes).min(text.len());
    if target >= text.len() {
        return text.len();
    }
    let mut end = target;
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    if end == start {
        end = target;
        while end < text.len() && !text.is_char_boundary(end) {
            end += 1;
        }
        return end;
    }
    let window = &text[start..end];
    if let Some(nl) = window.rfind('\n') {
        if nl >= max_bytes / 2 {
            return start + nl + 1;
        }
    }
    end
}

/// Merges an edited hydrated `EDIT` prefix with any unhydrated tail of `full_text`,
/// returning `(merged_text, new_hydrated_bytes)` without dropping or slicing mid-UTF-8.
pub(crate) fn merge_hydrated_prefix(
    mut edited_prefix: String,
    full_text: &str,
    hydrated_bytes: usize,
) -> (String, usize) {
    let new_hydrated = edited_prefix.len();
    let mut tail_start = hydrated_bytes.min(full_text.len());
    while tail_start < full_text.len() && !full_text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    if tail_start < full_text.len() {
        edited_prefix.push_str(&full_text[tail_start..]);
    }
    (edited_prefix, new_hydrated)
}

/// Maps a Win32 `EDIT` UTF-16 CRLF character offset back to a UTF-8 byte offset in LF text.
pub(crate) fn utf16_crlf_offset_in_lf(lf_text: &str, u16_pos: usize) -> usize {
    let mut u16_seen = 0usize;
    let mut lf_bytes = 0usize;
    for ch in lf_text.chars() {
        if u16_seen >= u16_pos {
            break;
        }
        u16_seen += if ch == '\n' { 2 } else { ch.len_utf16() };
        lf_bytes += ch.len_utf8();
    }
    lf_bytes
}

/// Maps 1-based `(line, col)` (where `col` is UTF-16 units on that line) to a UTF-8 byte
/// offset in LF text without UTF-16-decoding every preceding line (fast for files > 256 KiB).
pub(crate) fn line_col_to_utf8_byte(lf_text: &str, line: usize, col: usize) -> usize {
    let target_line = line.max(1);
    let target_u16 = col.saturating_sub(1);
    let bytes = lf_text.as_bytes();
    let mut cur_line = 1usize;
    let mut line_start = 0usize;
    if target_line > 1 {
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\n' {
                cur_line += 1;
                line_start = i + 1;
                if cur_line == target_line {
                    break;
                }
            }
        }
        if cur_line < target_line {
            return lf_text.len();
        }
    }
    let mut u16_seen = 0usize;
    let mut offset = line_start;
    for ch in lf_text[line_start..].chars() {
        if ch == '\n' || u16_seen >= target_u16 {
            break;
        }
        u16_seen += ch.len_utf16();
        offset += ch.len_utf8();
    }
    offset
}

/// Maps a 1-char-per-newline UTF-16 offset (`RICHEDIT50W`) back into a UTF-8 byte offset in `lf_text`.
pub(crate) fn utf16_single_nl_offset_in_lf(lf_text: &str, u16_pos: usize) -> usize {
    let mut seen = 0usize;
    for (idx, ch) in lf_text.char_indices() {
        if seen >= u16_pos {
            return idx;
        }
        seen += ch.len_utf16();
    }
    lf_text.len()
}

/// Maps a UTF-16 editor offset back to a UTF-8 byte offset in LF-normalized `lf_text`,
/// accounting for 1-char `\r` (`RICHEDIT50W`) vs 2-char `\r\n` (`EDIT`) line breaks.
pub(crate) fn utf16_offset_to_utf8_mode(lf_text: &str, u16_pos: usize, is_richedit: bool) -> usize {
    if is_richedit {
        utf16_single_nl_offset_in_lf(lf_text, u16_pos)
    } else {
        utf16_crlf_offset_in_lf(lf_text, u16_pos)
    }
}

pub(crate) fn resolve_caret_byte_mode(
    lf_text: &str,
    u16_pos: usize,
    line: usize,
    col: usize,
    moved: bool,
    prev_byte: usize,
    is_richedit: bool,
) -> usize {
    if !is_large_file(lf_text.len()) {
        utf16_offset_to_utf8_mode(lf_text, u16_pos, is_richedit)
    } else if moved {
        line_col_to_utf8_byte(lf_text, line, col)
    } else {
        prev_byte
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_utf16_mode_handles_richedit_vs_edit_with_surrogates() {
        let s = "a\n😀\nb";
        // 'a'(1) + '\n'(1 rich / 2 edit) + '😀'(2) + '\n'(1 rich / 2 edit) -> 'b' at byte 7
        let b_byte = s.rfind('b').unwrap_or(0);
        assert_eq!(utf16_offset_to_utf8_mode(s, 5, true), b_byte);
        assert_eq!(utf16_offset_to_utf8_mode(s, 7, false), b_byte);
        assert_eq!(resolve_caret_byte_mode(s, 5, 3, 1, true, 0, true), b_byte);
        assert_eq!(resolve_caret_byte_mode(s, 7, 3, 1, true, 0, false), b_byte);
    }
}
