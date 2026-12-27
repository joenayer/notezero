//! Live source-editor syntax highlighting, bracket matching, and auto-indent for Linux GTK 3 (#97).
//! Uses NoteZero's zero-dependency `core::syntax` and `core::code_assist` modules with a 64 KiB
//! byte guard so large files stay instant without main-thread stutter.

use std::ffi::{c_int, c_uint};

use notezero::core::code_assist::{
    compute_auto_indent, find_matching_bracket, utf8_byte_to_char_offset,
};
use notezero::core::design_tokens::SemanticPalette;
use notezero::core::md_live::{
    compute_markdown_enter, is_markdown_path, MdEnterAction, MAX_LIVE_MD_BYTES,
};
use notezero::core::settings::ThemeMode;
use notezero::core::syntax::{detect_lang_from_path, tokenize_code_line, SyntaxTokenKind};

use crate::linux::actions::char_to_byte;
use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkTextBuffer, GtkTextIter, GtkWidget, GDK_CONTROL_MASK,
    GDK_MOD1_MASK,
};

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
/// Removes only `syn_*` tags so active `bracket_match_*` highlights stay intact.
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
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if !table.is_null() {
        for th in [ThemeMode::Dark, ThemeMode::Paper, ThemeMode::Light] {
            for kind in [
                SyntaxTokenKind::Keyword,
                SyntaxTokenKind::StringLit,
                SyntaxTokenKind::Comment,
                SyntaxTokenKind::Number,
                SyntaxTokenKind::TypeName,
                SyntaxTokenKind::MacroOrAttr,
            ] {
                if let Some(name) = tag_name(kind, th) {
                    let cname = cstr(name);
                    if !(gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null() {
                        (gtk.gtk_text_buffer_remove_tag_by_name)(buf, cname.as_ptr(), &start, &end);
                    }
                }
            }
        }
    }

    let spans = collect_highlight_spans(path, text);
    if spans.is_empty() {
        crate::linux::md_live_gtk::apply_gtk_live_markdown(gtk, buf, path, text, theme);
        return;
    }
    crate::linux::md_live_gtk::remove_md_tags(gtk, buf);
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

fn bracket_tag_name(theme: ThemeMode) -> &'static str {
    match theme_suffix(theme) {
        "dark" => "bracket_match_dark",
        "paper" => "bracket_match_paper",
        _ => "bracket_match_light",
    }
}

fn ensure_bracket_tag(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode) {
    unsafe {
        let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
        if table.is_null() {
            return;
        }
        let cname = cstr(bracket_tag_name(theme));
        if (gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null() {
            let p = match theme {
                ThemeMode::Dark => SemanticPalette::dark_mica(),
                ThemeMode::Paper => SemanticPalette::warm_paper(),
                ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
            };
            let bg = cstr(&p.find_highlight_bg.to_css_hex());
            let null: *const std::ffi::c_char = std::ptr::null();
            (gtk.gtk_text_buffer_create_tag)(
                buf,
                cname.as_ptr(),
                cstr("background").as_ptr(),
                bg.as_ptr(),
                null,
            );
        }
    }
}

/// Maximum character radius read from GTK `GtkTextBuffer` on cursor movement (`mark-set`)
/// so bracket matching never copies an entire multi-megabyte document on arrow-key presses.
const BRACKET_WINDOW_CHARS: usize = 8192;

/// Reads a bounded character window `[win_start, win_end)` from `buf` as an owned UTF-8 `String`.
unsafe fn read_buffer_window(
    gtk: &GtkLib,
    buf: GtkTextBuffer,
    win_start: usize,
    win_end: usize,
) -> String {
    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut s_it, win_start as c_int);
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut e_it, win_end as c_int);
    let ptr = (gtk.gtk_text_buffer_get_text)(buf, &s_it, &e_it, 1);
    if ptr.is_null() {
        return String::new();
    }
    let out = std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned();
    (gtk.g_free)(ptr.cast());
    out
}

/// Highlights the matching bracket pair around the active insert cursor in `buf` using a
/// bounded window read (`<= 16K` chars) rather than copying the full buffer.
pub(crate) unsafe fn update_bracket_match(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode) {
    ensure_bracket_tag(gtk, buf, theme);
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if !table.is_null() {
        let mut start = GtkTextIter::zeroed();
        let mut end = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut start, 0);
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut end, -1);
        for name in [
            "bracket_match_dark",
            "bracket_match_paper",
            "bracket_match_light",
        ] {
            let cname = cstr(name);
            if !(gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null() {
                (gtk.gtk_text_buffer_remove_tag_by_name)(buf, cname.as_ptr(), &start, &end);
            }
        }
    }
    let char_count = (gtk.gtk_text_buffer_get_char_count)(buf).max(0) as usize;
    if char_count == 0 {
        return;
    }
    let mark = (gtk.gtk_text_buffer_get_insert)(buf);
    let mut cur_it = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut cur_it, mark);
    let cur_char = (gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;
    let win_start = cur_char.saturating_sub(BRACKET_WINDOW_CHARS);
    let win_end = cur_char
        .saturating_add(BRACKET_WINDOW_CHARS)
        .min(char_count);
    let window = read_buffer_window(gtk, buf, win_start, win_end);
    if window.len() > MAX_LIVE_SYNTAX_BYTES * 2 {
        return;
    }
    let local_cur_byte = char_to_byte(&window, cur_char - win_start);
    if let Some((a_b, b_b)) = find_matching_bracket(&window, local_cur_byte) {
        let cname = cstr(bracket_tag_name(theme));
        for ch_off in [
            win_start + utf8_byte_to_char_offset(&window, a_b),
            win_start + utf8_byte_to_char_offset(&window, b_b),
        ] {
            let mut s_it = GtkTextIter::zeroed();
            let mut e_it = GtkTextIter::zeroed();
            (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut s_it, ch_off as c_int);
            (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut e_it, (ch_off + 1) as c_int);
            (gtk.gtk_text_buffer_apply_tag_by_name)(buf, cname.as_ptr(), &s_it, &e_it);
        }
    }
}

/// Connects Linux GTK 3 auto-indent (`key-press-event`) and live bracket matching (`mark-set`).
pub(crate) unsafe fn connect_editor_assist(
    gtk: &GtkLib,
    src_view: GtkWidget,
    src_buf: GtkTextBuffer,
    app_ptr: GPointer,
) {
    gtk.connect(
        src_view,
        "key-press-event",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int, GCallback>(
            on_src_key_press,
        ),
        app_ptr,
    );
    gtk.connect(
        src_buf,
        "mark-set",
        std::mem::transmute::<
            unsafe extern "C" fn(GPointer, *const GtkTextIter, GPointer, GPointer),
            GCallback,
        >(on_src_mark_set),
        app_ptr,
    );
    crate::linux::large_file_gtk::connect_large_undo_signals(gtk, src_buf, app_ptr);
}

unsafe extern "C" fn on_src_mark_set(
    buf: GPointer,
    _iter: *const GtkTextIter,
    mark: GPointer,
    data: GPointer,
) {
    if crate::linux::gtk_ffi::is_change_suppressed() {
        return;
    }
    let app = &*(data as *const crate::linux::LinuxApp);
    crate::linux::status_inspector_gtk::on_mark_set(app, buf, mark);
    if mark != (app.gtk.gtk_text_buffer_get_insert)(buf) {
        return;
    }
    update_bracket_match(&app.gtk, buf, app.theme);
    if let Some(tab) = app
        .tabs
        .iter()
        .find(|t| (app.gtk.gtk_text_view_get_buffer)(t.src_view) == buf)
    {
        crate::linux::md_live_gtk::refresh_gtk_md_focus(
            &app.gtk,
            buf,
            tab.path.as_deref(),
            app.theme,
        );
    }
    crate::linux::focus_and_goto_gtk::on_cursor_moved(app, buf);
}

enum GtkEnterOp {
    Insert(String),
    ClearPrefix(c_int),
}

unsafe extern "C" fn on_src_key_press(src_view: GPointer, ev: GPointer, data: GPointer) -> c_int {
    if crate::linux::md_live_gtk::try_handle_gtk_table_key(src_view, ev, data) != 0 {
        return 1;
    }
    const GDK_KEY_RETURN: c_uint = 0xff0d;
    const GDK_KEY_KP_ENTER: c_uint = 0xff8d;
    let (buf, mut cur_it, op, insert_fn, delete_fn, get_iter_fn) = {
        let app = &*(data as *const crate::linux::LinuxApp);
        let mut keyval: c_uint = 0;
        let mut state: c_uint = 0;
        (app.gtk.gdk_event_get_keyval)(ev, &mut keyval);
        (app.gtk.gdk_event_get_state)(ev, &mut state);
        if (keyval != GDK_KEY_RETURN && keyval != GDK_KEY_KP_ENTER)
            || (state & (GDK_CONTROL_MASK | GDK_MOD1_MASK)) != 0
        {
            return 0;
        }
        let mut tab_path: Option<String> = None;
        if let Some(tab) = app.tabs.iter().find(|t| t.src_view == src_view) {
            if tab.read_only {
                return 0;
            }
            tab_path = tab.path.clone();
        }
        let buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        if (app.gtk.gtk_text_buffer_get_selection_bounds)(buf, &mut s_it, &mut e_it) != 0 {
            return 0;
        }
        let mark = (app.gtk.gtk_text_buffer_get_insert)(buf);
        let mut cur_it = GtkTextIter::zeroed();
        (app.gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut cur_it, mark);
        let cur_char = (app.gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;
        let op = if is_markdown_path(tab_path.as_deref()) {
            let char_count = (app.gtk.gtk_text_buffer_get_char_count)(buf).max(0) as usize;
            let win_start = if cur_char > MAX_LIVE_MD_BYTES {
                cur_char.saturating_sub(2048)
            } else {
                0
            };
            let win_end = cur_char.saturating_add(512).min(char_count);
            let ctx = read_buffer_window(&app.gtk, buf, win_start, win_end);
            let cur_b = char_to_byte(&ctx, cur_char.saturating_sub(win_start));
            match compute_markdown_enter(&ctx, cur_b) {
                Some(MdEnterAction::Insert(ins)) => Some(GtkEnterOp::Insert(ins)),
                Some(MdEnterAction::ClearEmptyPrefix(prefix_bytes)) => {
                    let start_b = cur_b.saturating_sub(prefix_bytes);
                    if ctx.is_char_boundary(start_b) && ctx.is_char_boundary(cur_b) {
                        let prefix_chars = ctx[start_b..cur_b].chars().count();
                        let del_start = cur_char.saturating_sub(prefix_chars) as c_int;
                        Some(GtkEnterOp::ClearPrefix(del_start))
                    } else {
                        None
                    }
                }
                None => None,
            }
        } else {
            None
        };
        let final_op = match op {
            Some(md_op) => md_op,
            None => {
                let win_start = cur_char.saturating_sub(2048);
                let line_ctx = read_buffer_window(&app.gtk, buf, win_start, cur_char);
                let line_start = line_ctx.rfind('\n').map_or(0, |i| i + 1);
                let use_tabs = line_ctx[line_start..].starts_with('\t');
                let indent = compute_auto_indent(&line_ctx, line_ctx.len(), use_tabs, 4);
                if indent.is_empty() {
                    return 0;
                }
                GtkEnterOp::Insert(format!("\n{indent}"))
            }
        };
        (
            buf,
            cur_it,
            final_op,
            app.gtk.gtk_text_buffer_insert,
            app.gtk.gtk_text_buffer_delete,
            app.gtk.gtk_text_buffer_get_iter_at_offset,
        )
    };
    // `&LinuxApp` is dropped before mutating `buf` (which synchronously fires `"changed"`).
    match op {
        GtkEnterOp::Insert(ins) => {
            insert_fn(buf, &mut cur_it, ins.as_ptr().cast(), ins.len() as c_int);
        }
        GtkEnterOp::ClearPrefix(del_start) => {
            let mut del_it = GtkTextIter::zeroed();
            get_iter_fn(buf, &mut del_it, del_start);
            delete_fn(buf, &mut del_it, &mut cur_it);
        }
    }
    1
}

/// Refreshes live syntax highlighting for `app.tabs[idx]` after suppressed buffer writes or Save As.
pub(crate) unsafe fn refresh_tab_syntax(app: &crate::linux::LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    if (app.gtk.gtk_text_buffer_get_char_count)(src_buf).max(0) as usize > MAX_LIVE_SYNTAX_BYTES {
        return;
    }
    let text = app.gtk.read_buffer(src_buf);
    apply_live_syntax(&app.gtk, src_buf, tab.path.as_deref(), &text, app.theme);
    update_bracket_match(&app.gtk, src_buf, app.theme);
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
