//! Linux GTK 3 large-file ASCII fast-decode, UTF-8 prefix slicing, size formatting, and O(prefix) buffer reads.

use std::ffi::{c_int, CStr};

use notezero::core::encoding::{
    compute_stats, decode_bytes, decode_bytes_with, Encoding, LineEnding, TextStats,
};

use crate::linux::gtk_ffi::{GtkLib, GtkTextBuffer, GtkTextIter};

/// Decodes raw file bytes into LF-normalized text, `Encoding`, `LineEnding`, and `TextStats`.
/// Uses an in-place single-pass fast path for ASCII UTF-8/UTF-8-BOM files (zero redundant copy).
pub(crate) fn fast_decode_owned_impl(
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

fn compact_ascii_to_lf_and_stats(bytes: &mut Vec<u8>, start: usize) -> (LineEnding, TextStats) {
    let len = bytes.len();
    if start >= len {
        bytes.clear();
        let stats = TextStats {
            chars: 0,
            words: 0,
            lines: 1,
            bytes: 0,
            reading_minutes: 0,
        };
        return (LineEnding::Crlf, stats);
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

/// Slices a UTF-8 char-boundary-safe prefix up to `max_bytes`, preferring a newline boundary.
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

/// Formats a byte count cleanly for the large-file Reader preview banner (e.g., `"20.0 MB"`).
pub(crate) fn format_file_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        let mib = 1024u64 * 1024u64;
        let tenths = (bytes as u64).saturating_mul(10).saturating_add(mib / 2) / mib;
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// Reads at most `max_chars` characters from a `GtkTextBuffer` in O(prefix) time.
pub(crate) unsafe fn read_buffer_prefix(
    gtk: &GtkLib,
    buf: GtkTextBuffer,
    max_chars: c_int,
) -> String {
    let total = (gtk.gtk_text_buffer_get_char_count)(buf);
    if total <= max_chars {
        return gtk.read_buffer(buf);
    }
    let mut start = GtkTextIter::zeroed();
    let mut end = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_start_iter)(buf, &mut start);
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut end, max_chars);
    let raw = (gtk.gtk_text_buffer_get_text)(buf, &start, &end, 1);
    if raw.is_null() {
        return String::new();
    }
    let s = CStr::from_ptr(raw).to_string_lossy().into_owned();
    (gtk.g_free)(raw.cast());
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_150_fast_decode_owned_compacts_ascii_in_place_and_computes_stats() {
        let raw = b"\xEF\xBB\xBF{\"a\":1}\r\n{\"b\":2}\r{\"c\":3}".to_vec();
        let (text, enc, eol, stats) = fast_decode_owned_impl(raw, None);
        assert_eq!(text, "{\"a\":1}\n{\"b\":2}\n{\"c\":3}");
        assert_eq!(enc, Encoding::Utf8Bom);
        assert_eq!(eol, LineEnding::Crlf);
        assert_eq!(stats.lines, 3);
        assert_eq!(stats.words, 3);
        assert_eq!(stats.bytes, text.len());
    }

    #[test]
    fn rule_155_large_file_decode_ascii_utf8_prefix_and_size_formatting() {
        // LF and CR majority detection + BOM-only empty file.
        let (bom_only, enc, eol, stats) = fast_decode_owned_impl(b"\xEF\xBB\xBF".to_vec(), None);
        assert!(bom_only.is_empty());
        assert_eq!(enc, Encoding::Utf8Bom);
        assert_eq!(eol, LineEnding::Crlf);
        assert_eq!(stats.words, 0);
        assert_eq!(stats.reading_minutes, 0);

        let (lf_txt, _, lf_eol, lf_stats) =
            fast_decode_owned_impl(b"one\ntwo\nthree\r\n".to_vec(), None);
        assert_eq!(lf_txt, "one\ntwo\nthree\n");
        assert_eq!(lf_eol, LineEnding::Lf);
        assert_eq!(lf_stats.words, 3);
        assert_eq!(lf_stats.reading_minutes, 1);

        let (cr_txt, _, cr_eol, _) = fast_decode_owned_impl(b"a\rb\rc".to_vec(), None);
        assert_eq!(cr_txt, "a\nb\nc");
        assert_eq!(cr_eol, LineEnding::Cr);

        // Forced ANSI bypasses ASCII fast path and preserves ANSI encoding.
        let (ansi_txt, ansi_enc, _, _) =
            fast_decode_owned_impl(b"caf\xE9\n".to_vec(), Some(Encoding::Ansi));
        assert_eq!(ansi_txt, "café\n");
        assert_eq!(ansi_enc, Encoding::Ansi);

        // UTF-16 LE BOM bypasses ASCII fast path cleanly.
        let utf16_le = vec![0xFF, 0xFE, b'H', 0x00, b'i', 0x00];
        let (u16_txt, u16_enc, _, _) = fast_decode_owned_impl(utf16_le, None);
        assert_eq!(u16_txt, "Hi");
        assert_eq!(u16_enc, Encoding::Utf16Le);

        // slice_reader_prefix: passthrough, UTF-8 char boundary backoff, and early-newline fallback.
        assert_eq!(slice_reader_prefix("short", 10), "short");
        assert_eq!(slice_reader_prefix("a🚀b", 3), "a");
        assert_eq!(slice_reader_prefix("x\nabcdefghij", 8), "x\nabcdef");

        // format_file_size boundaries (0 B, 1 B, 1 KiB, just under 1 MiB, 1 MiB).
        assert_eq!(format_file_size(0), "0 KB");
        assert_eq!(format_file_size(1), "1 KB");
        assert_eq!(format_file_size(1024), "1 KB");
        assert_eq!(format_file_size(1024 * 1024 - 1), "1024 KB");
        assert_eq!(format_file_size(1024 * 1024), "1.0 MB");
    }
}
