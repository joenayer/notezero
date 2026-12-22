//! Live source-editor syntax highlighting for Linux GTK 3 using `GtkTextTag`s (#97).
//! Uses NoteZero's zero-dependency `core::syntax` tokenizer with a 256 KiB byte guard so
//! large files stay instant without main-thread stutter.

use std::ffi::c_int;

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::settings::ThemeMode;
use notezero::core::syntax::{detect_lang_from_path, tokenize_code_line, SyntaxTokenKind};

use crate::linux::gtk_ffi::{cstr, GtkLib, GtkTextBuffer, GtkTextIter};

/// Maximum buffer size (64 KiB) for synchronous live syntax highlighting.
pub(crate) const MAX_LIVE_SYNTAX_BYTES: usize = 64 * 1024;

/// A character-offset-addressed syntax highlight span for `GtkTextBuffer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CharHighlightSpan {
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) kind: SyntaxTokenKind,
}

fn theme_suffix(theme: ThemeMode) -> &'static str {
    match theme {
        ThemeMode::Dark => "dark",
        ThemeMode::Paper => "paper",
        ThemeMode::Light | ThemeMode::System => "light",
    }
}

fn tag_name(kind: SyntaxTokenKind, theme: ThemeMode) -> Option<&'static str> {
    match (kind, theme_suffix(theme)) {
        (SyntaxTokenKind::Keyword, "dark") => Some("syn_kw_dark"),
        (SyntaxTokenKind::StringLit, "dark") => Some("syn_str_dark"),
        (SyntaxTokenKind::Comment, "dark") => Some("syn_cmt_dark"),
        (SyntaxTokenKind::Number, "dark") => Some("syn_num_dark"),
        (SyntaxTokenKind::TypeName, "dark") => Some("syn_typ_dark"),
        (SyntaxTokenKind::MacroOrAttr, "dark") => Some("syn_mac_dark"),
        (SyntaxTokenKind::Keyword, "paper") => Some("syn_kw_paper"),
        (SyntaxTokenKind::StringLit, "paper") => Some("syn_str_paper"),
        (SyntaxTokenKind::Comment, "paper") => Some("syn_cmt_paper"),
        (SyntaxTokenKind::Number, "paper") => Some("syn_num_paper"),
        (SyntaxTokenKind::TypeName, "paper") => Some("syn_typ_paper"),
        (SyntaxTokenKind::MacroOrAttr, "paper") => Some("syn_mac_paper"),
        (SyntaxTokenKind::Keyword, _) => Some("syn_kw_light"),
        (SyntaxTokenKind::StringLit, _) => Some("syn_str_light"),
        (SyntaxTokenKind::Comment, _) => Some("syn_cmt_light"),
        (SyntaxTokenKind::Number, _) => Some("syn_num_light"),
        (SyntaxTokenKind::TypeName, _) => Some("syn_typ_light"),
        (SyntaxTokenKind::MacroOrAttr, _) => Some("syn_mac_light"),
        (SyntaxTokenKind::Plain, _) => None,
    }
}

/// Tokenizes `text` into non-plain UTF-8 char-offset highlight spans for `path`.
/// Returns an empty `Vec` for plain text, unknown extensions, or files > `MAX_LIVE_SYNTAX_BYTES`.
pub(crate) fn collect_highlight_spans(path: Option<&str>, text: &str) -> Vec<CharHighlightSpan> {
    if text.is_empty() || text.len() > MAX_LIVE_SYNTAX_BYTES {
        return Vec::new();
    }
    let Some(lang) = detect_lang_from_path(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut line_char_start: usize = 0;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if !line.is_empty() {
            let mut byte_cursor: usize = 0;
            let mut char_cursor: usize = line_char_start;
            for span in tokenize_code_line(lang, line) {
                if span.start > byte_cursor {
                    char_cursor += line[byte_cursor..span.start].chars().count();
                }
                let span_chars = line[span.start..span.end].chars().count();
                if span.kind != SyntaxTokenKind::Plain && span_chars > 0 {
                    out.push(CharHighlightSpan {
                        start_char: char_cursor,
                        end_char: char_cursor + span_chars,
                        kind: span.kind,
                    });
                }
                char_cursor += span_chars;
                byte_cursor = span.end;
            }
        }
        line_char_start += raw_line.chars().count() + 1;
    }
    out
}

unsafe fn ensure_syntax_tags(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode) {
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
    let specs = [
        (SyntaxTokenKind::Keyword, p.accent.to_css_hex()),
        (SyntaxTokenKind::StringLit, p.alert_tip.to_css_hex()),
        (SyntaxTokenKind::Comment, p.text_secondary.to_css_hex()),
        (SyntaxTokenKind::Number, p.alert_warning.to_css_hex()),
        (SyntaxTokenKind::TypeName, p.alert_important.to_css_hex()),
        (SyntaxTokenKind::MacroOrAttr, p.alert_note.to_css_hex()),
    ];
    for (kind, hex) in specs {
        let Some(name) = tag_name(kind, theme) else {
            continue;
        };
        let cname = cstr(name);
        if (gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null() {
            let chex = cstr(&hex);
            (gtk.gtk_text_buffer_create_tag)(
                buf,
                cname.as_ptr(),
                cstr("foreground").as_ptr(),
                chex.as_ptr(),
                null,
            );
        }
    }
}

/// Applies live syntax highlighting tags to an editable GTK 3 source buffer.
pub(crate) unsafe fn apply_live_syntax(
    gtk: &GtkLib,
    buf: GtkTextBuffer,
    path: Option<&str>,
    text: &str,
    theme: ThemeMode,
) {
    let mut start = GtkTextIter::zeroed();
    let mut end = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut start, 0);
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut end, -1);
    (gtk.gtk_text_buffer_remove_all_tags)(buf, &start, &end);

    let spans = collect_highlight_spans(path, text);
    if spans.is_empty() {
        return;
    }
    ensure_syntax_tags(gtk, buf, theme);
    let cached = [
        tag_name(SyntaxTokenKind::Keyword, theme).map(cstr),
        tag_name(SyntaxTokenKind::StringLit, theme).map(cstr),
        tag_name(SyntaxTokenKind::Comment, theme).map(cstr),
        tag_name(SyntaxTokenKind::Number, theme).map(cstr),
        tag_name(SyntaxTokenKind::TypeName, theme).map(cstr),
        tag_name(SyntaxTokenKind::MacroOrAttr, theme).map(cstr),
    ];
    for sp in spans {
        let slot = match sp.kind {
            SyntaxTokenKind::Keyword => 0,
            SyntaxTokenKind::StringLit => 1,
            SyntaxTokenKind::Comment => 2,
            SyntaxTokenKind::Number => 3,
            SyntaxTokenKind::TypeName => 4,
            SyntaxTokenKind::MacroOrAttr => 5,
            SyntaxTokenKind::Plain => continue,
        };
        let Some(ref cname) = cached[slot] else {
            continue;
        };
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut s_it, sp.start_char as c_int);
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut e_it, sp.end_char as c_int);
        (gtk.gtk_text_buffer_apply_tag_by_name)(buf, cname.as_ptr(), &s_it, &e_it);
    }
}

/// Refreshes live syntax highlighting for `app.tabs[idx]` after suppressed buffer writes or Save As.
pub(crate) unsafe fn refresh_tab_syntax(app: &crate::linux::LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    let text = app.gtk.read_buffer(src_buf);
    apply_live_syntax(&app.gtk, src_buf, tab.path.as_deref(), &text, app.theme);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_live_syntax_spans_utf8_and_size_guard() {
        // Rust snippet with multibyte UTF-8 comment + keyword + string + number.
        let src = "// café\nlet x = 42;\nprintln!(\"hi\");\n";
        let spans = collect_highlight_spans(Some("demo.rs"), src);
        assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::Comment));
        assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::Keyword));
        assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::Number));
        assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::MacroOrAttr));
        assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::StringLit));

        // Verify char offsets match actual UTF-8 chars ("let" starts at char 8 after "// café\n").
        let kw = spans.iter().find(|s| s.kind == SyntaxTokenKind::Keyword);
        assert!(kw.is_some());
        if let Some(k) = kw {
            let slice: String = src
                .chars()
                .skip(k.start_char)
                .take(k.end_char - k.start_char)
                .collect();
            assert_eq!(slice, "let");
        }

        // Plain text and oversized files return empty (zero overhead).
        assert!(collect_highlight_spans(Some("notes.txt"), src).is_empty());
        let huge = "let a = 1;\n".repeat((MAX_LIVE_SYNTAX_BYTES / 11) + 10);
        assert!(collect_highlight_spans(Some("huge.rs"), &huge).is_empty());
    }
}
