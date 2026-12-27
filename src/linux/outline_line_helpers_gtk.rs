//! Pure-Rust line/char-offset conversion helpers for Linux GTK 3 Outline & Bookmarks.

/// Converts a 1-based `OutlineEntry::source_line` to a 0-based editor line index.
pub(crate) fn outline_entry_target_line_0based(source_line_1based: usize) -> usize {
    source_line_1based.saturating_sub(1)
}

/// Returns the 0-based logical line index containing `char_offset` in `text`.
/// Handles LF (`\n`), CRLF (`\r\n` as a single break), and standalone CR (`\r`).
pub(crate) fn line_at_char_offset(text: &str, char_offset: usize) -> usize {
    let mut line = 0usize;
    let mut chars = text.chars().enumerate().peekable();
    while let Some((idx, ch)) = chars.next() {
        if idx >= char_offset {
            break;
        }
        if ch == '\n' {
            line += 1;
        } else if ch == '\r' {
            line += 1;
            if let Some(&(next_idx, '\n')) = chars.peek() {
                if next_idx < char_offset {
                    let _ = chars.next();
                } else {
                    break;
                }
            }
        }
    }
    line
}

/// Returns the starting Unicode scalar (`char`) offset of `target_line_0based` in `text`.
/// Handles LF (`\n`), CRLF (`\r\n` as a single break), and standalone CR (`\r`).
pub(crate) fn char_offset_for_line(text: &str, target_line_0based: usize) -> usize {
    if target_line_0based == 0 {
        return 0;
    }
    let mut cur_line = 0usize;
    let mut offset = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        offset += 1;
        if ch == '\n' {
            cur_line += 1;
            if cur_line == target_line_0based {
                return offset;
            }
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                offset += 1;
            }
            cur_line += 1;
            if cur_line == target_line_0based {
                return offset;
            }
        }
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::super::{
        navigate_bookmark_target, next_encoding, next_line_ending, toggle_bookmark_status,
    };
    use super::*;
    use notezero::core::bookmarks::BookmarkSet;
    use notezero::core::encoding::{Encoding, LineEnding};

    #[test]
    fn line_and_char_offset_round_trip_with_utf8_and_bounds() {
        assert_eq!(line_at_char_offset("", 0), 0);
        assert_eq!(char_offset_for_line("", 0), 0);
        assert_eq!(char_offset_for_line("", 3), 0);
        assert_eq!(line_at_char_offset("single", 4), 0);

        let text = "héllo\n世界\nrust";
        assert_eq!(line_at_char_offset(text, 0), 0);
        assert_eq!(line_at_char_offset(text, 5), 0);
        assert_eq!(line_at_char_offset(text, 6), 1);
        assert_eq!(line_at_char_offset(text, 9), 2);
        assert_eq!(line_at_char_offset(text, 999), 2);

        assert_eq!(char_offset_for_line(text, 0), 0);
        assert_eq!(char_offset_for_line(text, 1), 6);
        assert_eq!(char_offset_for_line(text, 2), 9);
        assert_eq!(char_offset_for_line(text, 50), text.chars().count());

        // CRLF, CR-only, and trailing newline
        let crlf = "a\r\nb\r\nc";
        assert_eq!(char_offset_for_line(crlf, 1), 3);
        assert_eq!(char_offset_for_line(crlf, 2), 6);
        assert_eq!(line_at_char_offset(crlf, 3), 1);
        assert_eq!(line_at_char_offset(crlf, 6), 2);

        let cr_only = "a\rb\rc";
        assert_eq!(char_offset_for_line(cr_only, 1), 2);
        assert_eq!(char_offset_for_line(cr_only, 2), 4);
        assert_eq!(line_at_char_offset(cr_only, 2), 1);
        assert_eq!(line_at_char_offset(cr_only, 4), 2);

        let trailing = "a\nb\n";
        assert_eq!(char_offset_for_line(trailing, 2), 4);
        assert_eq!(line_at_char_offset(trailing, 4), 2);
    }

    #[test]
    fn bookmark_toggle_and_wrap_around_navigation() {
        let mut set = BookmarkSet::default();
        assert!(navigate_bookmark_target(&set, 0, true).is_none());
        set.clear();
        assert!(set.is_empty());

        // Single-bookmark wrap-around (before, on, after)
        let msg1 = toggle_bookmark_status(&mut set, 2);
        assert!(msg1.contains("line 3") && msg1.contains("1 total"));
        assert_eq!(
            navigate_bookmark_target(&set, 0, true).map(|x| x.0),
            Some(2)
        );
        assert_eq!(
            navigate_bookmark_target(&set, 2, true).map(|x| x.0),
            Some(2)
        );
        assert_eq!(
            navigate_bookmark_target(&set, 5, false).map(|x| x.0),
            Some(2)
        );
        assert_eq!(
            navigate_bookmark_target(&set, 2, false).map(|x| x.0),
            Some(2)
        );

        let msg2 = toggle_bookmark_status(&mut set, 7);
        assert!(msg2.contains("line 8") && msg2.contains("2 total"));

        let (next1, lbl1) = navigate_bookmark_target(&set, 0, true).expect("next from 0");
        assert_eq!(next1, 2);
        assert!(lbl1.contains("line 3"));

        let (next2, _) = navigate_bookmark_target(&set, 7, true).expect("wrap forward");
        assert_eq!(next2, 2);

        let (prev1, _) = navigate_bookmark_target(&set, 2, false).expect("wrap backward");
        assert_eq!(prev1, 7);

        let removed = toggle_bookmark_status(&mut set, 2);
        assert!(removed.contains("Removed") && removed.contains("1 remaining"));

        set.clear();
        assert!(set.is_empty());
        assert!(navigate_bookmark_target(&set, 0, true).is_none());
    }

    #[test]
    fn encoding_and_line_ending_cycles_cover_all_variants() {
        let mut enc = Encoding::Utf8;
        let mut seen_enc = Vec::new();
        for _ in 0..5 {
            assert!(!seen_enc.contains(&enc));
            seen_enc.push(enc);
            enc = next_encoding(enc);
        }
        assert_eq!(enc, Encoding::Utf8);
        assert_eq!(seen_enc.len(), 5);

        let mut eol = LineEnding::Lf;
        let mut seen_eol = Vec::new();
        for _ in 0..3 {
            assert!(!seen_eol.contains(&eol));
            seen_eol.push(eol);
            eol = next_line_ending(eol);
        }
        assert_eq!(eol, LineEnding::Lf);
        assert_eq!(seen_eol.len(), 3);
    }

    #[test]
    fn rule_156_outline_line_offset_crlf_cr_and_utf8_boundaries() {
        assert_eq!(outline_entry_target_line_0based(0), 0);
        assert_eq!(outline_entry_target_line_0based(1), 0);
        assert_eq!(outline_entry_target_line_0based(usize::MAX), usize::MAX - 1);

        // Mid-CRLF boundary: offset 1 sits on '\r' (line 0), offset 2 on '\n' (line 1),
        // offset 3 on 'b' (still line 1 — CRLF never double-increments).
        let mid_crlf = "a\r\nb";
        assert_eq!(line_at_char_offset(mid_crlf, 1), 0);
        assert_eq!(line_at_char_offset(mid_crlf, 2), 1);
        assert_eq!(line_at_char_offset(mid_crlf, 3), 1);

        // Consecutive empty lines across mixed CRLF, LF, and standalone CR.
        let mixed = "\r\n\n\r";
        assert_eq!(char_offset_for_line(mixed, 0), 0);
        assert_eq!(char_offset_for_line(mixed, 1), 2);
        assert_eq!(char_offset_for_line(mixed, 2), 3);
        assert_eq!(char_offset_for_line(mixed, 3), 4);
        assert_eq!(line_at_char_offset(mixed, 2), 1);
        assert_eq!(line_at_char_offset(mixed, 3), 2);
        assert_eq!(line_at_char_offset(mixed, 4), 3);

        // Multi-byte emoji + CJK + accented Latin round-trip across mixed line breaks.
        let unicode = "🚀\r\n日本語\rcafé";
        for line in 0..=2 {
            let off = char_offset_for_line(unicode, line);
            assert_eq!(line_at_char_offset(unicode, off), line);
        }
        assert_eq!(char_offset_for_line(unicode, 1), 3);
        assert_eq!(char_offset_for_line(unicode, 2), 7);
    }
}
