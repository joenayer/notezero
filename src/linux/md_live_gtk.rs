//! Linux GTK 3 Typora-style live inline Markdown styling & smart Enter continuation (#98 Slice 1).
//! Zero hardcoded colors — every color derives from `SemanticPalette`.

use std::ffi::{c_int, c_uint};

use notezero::core::code_assist::clamp_char_boundary;
use notezero::core::design_tokens::SemanticPalette;
use notezero::core::md_live::{
    collect_markdown_live_spans_focused, is_markdown_path, MdLiveKind, MAX_LIVE_MD_BYTES,
};
use notezero::core::md_table_edit::{
    format_markdown_table, insert_markdown_table, table_cycle_col_align, table_smart_enter,
    table_tab_navigate, TableEdit, MAX_TABLE_EDIT_BYTES,
};
use notezero::core::settings::ThemeMode;

use crate::linux::gtk_ffi::{
    cstr, GPointer, GtkLib, GtkTextBuffer, GtkTextIter, GDK_CONTROL_MASK, GDK_MOD1_MASK,
    GDK_SHIFT_MASK,
};

const PANGO_WEIGHT_BOLD: c_int = 700;
const PANGO_STYLE_ITALIC: c_int = 2;
const PANGO_UNDERLINE_SINGLE: c_int = 1;

/// A character-offset live Markdown span for GTK `GtkTextBuffer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GtkMdSpan {
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) kind: MdLiveKind,
}

/// Converts UTF-8 byte spans from `collect_markdown_live_spans_focused` into GTK char-offset spans.
pub(crate) fn collect_gtk_md_spans(
    path: Option<&str>,
    text: &str,
    focus: Option<(usize, usize)>,
) -> Vec<GtkMdSpan> {
    if !is_markdown_path(path) || text.is_empty() || text.len() > MAX_LIVE_MD_BYTES {
        return Vec::new();
    }
    let raw = collect_markdown_live_spans_focused(text, focus);
    if raw.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut prev_start_b = 0usize;
    let mut prev_start_c = 0usize;
    for sp in raw {
        let sc = if sp.start >= prev_start_b {
            prev_start_c + text[prev_start_b..sp.start].chars().count()
        } else {
            text[..sp.start].chars().count()
        };
        let ec = sc + text[sp.start..sp.end].chars().count();
        prev_start_b = sp.start;
        prev_start_c = sc;
        if ec > sc {
            out.push(GtkMdSpan {
                start_char: sc,
                end_char: ec,
                kind: sp.kind,
            });
        }
    }
    out
}

fn md_tag_name(kind: MdLiveKind, theme: ThemeMode) -> &'static str {
    let dark = matches!(theme, ThemeMode::Dark);
    let paper = matches!(theme, ThemeMode::Paper);
    match (kind, dark, paper) {
        (MdLiveKind::Heading1, true, _) => "md_h1_dark",
        (MdLiveKind::Heading1, false, true) => "md_h1_paper",
        (MdLiveKind::Heading1, false, false) => "md_h1_light",
        (MdLiveKind::Heading2, true, _) => "md_h2_dark",
        (MdLiveKind::Heading2, false, true) => "md_h2_paper",
        (MdLiveKind::Heading2, false, false) => "md_h2_light",
        (MdLiveKind::Heading3, true, _) => "md_h3_dark",
        (MdLiveKind::Heading3, false, true) => "md_h3_paper",
        (MdLiveKind::Heading3, false, false) => "md_h3_light",
        (MdLiveKind::Heading4, true, _) => "md_h4_dark",
        (MdLiveKind::Heading4, false, true) => "md_h4_paper",
        (MdLiveKind::Heading4, false, false) => "md_h4_light",
        (MdLiveKind::Bold, _, _) => "md_bold",
        (MdLiveKind::Italic, _, _) => "md_italic",
        (MdLiveKind::Strike, true, _) => "md_strike_dark",
        (MdLiveKind::Strike, false, true) => "md_strike_paper",
        (MdLiveKind::Strike, false, false) => "md_strike_light",
        (MdLiveKind::InlineCode, true, _) => "md_code_dark",
        (MdLiveKind::InlineCode, false, true) => "md_code_paper",
        (MdLiveKind::InlineCode, false, false) => "md_code_light",
        (MdLiveKind::LinkText, true, _) => "md_link_dark",
        (MdLiveKind::LinkText, false, true) => "md_link_paper",
        (MdLiveKind::LinkText, false, false) => "md_link_light",
        (MdLiveKind::Quote, true, _) => "md_quote_dark",
        (MdLiveKind::Quote, false, true) => "md_quote_paper",
        (MdLiveKind::Quote, false, false) => "md_quote_light",
        (MdLiveKind::CodeFence, true, _) => "md_fence_dark",
        (MdLiveKind::CodeFence, false, true) => "md_fence_paper",
        (MdLiveKind::CodeFence, false, false) => "md_fence_light",
        (MdLiveKind::TaskDone, true, _) => "md_done_dark",
        (MdLiveKind::TaskDone, false, true) => "md_done_paper",
        (MdLiveKind::TaskDone, false, false) => "md_done_light",
        (MdLiveKind::Marker, true, _) => "md_mark_dark",
        (MdLiveKind::Marker, false, true) => "md_mark_paper",
        (MdLiveKind::Marker, false, false) => "md_mark_light",
        (MdLiveKind::HiddenMarker, _, _) => "md_mark_hidden",
    }
}

const ALL_MD_KINDS: [MdLiveKind; 14] = [
    MdLiveKind::Heading1,
    MdLiveKind::Heading2,
    MdLiveKind::Heading3,
    MdLiveKind::Heading4,
    MdLiveKind::Bold,
    MdLiveKind::Italic,
    MdLiveKind::Strike,
    MdLiveKind::InlineCode,
    MdLiveKind::LinkText,
    MdLiveKind::Quote,
    MdLiveKind::CodeFence,
    MdLiveKind::TaskDone,
    MdLiveKind::Marker,
    MdLiveKind::HiddenMarker,
];

/// Removes all `md_*` live Markdown tags from `buf` without disturbing `bracket_match_*` tags.
pub(crate) unsafe fn remove_md_tags(gtk: &GtkLib, buf: GtkTextBuffer) {
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if table.is_null() {
        return;
    }
    let (mut start, mut end) = (GtkTextIter::zeroed(), GtkTextIter::zeroed());
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut start, 0);
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut end, -1);
    let rm = |name: &str| {
        let cname = cstr(name);
        if !(gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null() {
            (gtk.gtk_text_buffer_remove_tag_by_name)(buf, cname.as_ptr(), &start, &end);
        }
    };
    for name in ["md_bold", "md_italic", "md_mark_hidden"] {
        rm(name);
    }
    for th in [ThemeMode::Dark, ThemeMode::Paper, ThemeMode::Light] {
        for kind in ALL_MD_KINDS {
            if !matches!(
                kind,
                MdLiveKind::Bold | MdLiveKind::Italic | MdLiveKind::HiddenMarker
            ) {
                rm(md_tag_name(kind, th));
            }
        }
    }
}

unsafe fn ensure_md_tags(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode) {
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
    let accent = cstr(&p.accent.to_css_hex());
    let muted = cstr(&p.text_secondary.to_css_hex());
    let tip = cstr(&p.alert_tip.to_css_hex());
    let note = cstr(&p.alert_note.to_css_hex());
    let code_bg = cstr(&p.code_bg.to_css_hex());

    let missing = |name: &str| -> bool {
        let cname = cstr(name);
        (gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null()
    };

    for (kind, scale) in [
        (MdLiveKind::Heading1, 1.45_f64),
        (MdLiveKind::Heading2, 1.28_f64),
        (MdLiveKind::Heading3, 1.14_f64),
        (MdLiveKind::Heading4, 1.0_f64),
    ] {
        let name = md_tag_name(kind, theme);
        if missing(name) {
            (gtk.gtk_text_buffer_create_tag)(
                buf,
                cstr(name).as_ptr(),
                cstr("weight").as_ptr(),
                PANGO_WEIGHT_BOLD,
                cstr("scale").as_ptr(),
                scale,
                cstr("foreground").as_ptr(),
                accent.as_ptr(),
                null,
            );
        }
    }
    for (name, prop, val) in [
        ("md_bold", cstr("weight"), PANGO_WEIGHT_BOLD),
        ("md_italic", cstr("style"), PANGO_STYLE_ITALIC),
        ("md_mark_hidden", cstr("invisible"), 1 as c_int),
    ] {
        if missing(name) {
            (gtk.gtk_text_buffer_create_tag)(buf, cstr(name).as_ptr(), prop.as_ptr(), val, null);
        }
    }
    for kind in [MdLiveKind::Strike, MdLiveKind::TaskDone] {
        let name = md_tag_name(kind, theme);
        if missing(name) {
            (gtk.gtk_text_buffer_create_tag)(
                buf,
                cstr(name).as_ptr(),
                cstr("strikethrough").as_ptr(),
                1 as c_int,
                cstr("foreground").as_ptr(),
                muted.as_ptr(),
                null,
            );
        }
    }
    for (kind, fg) in [
        (MdLiveKind::InlineCode, &tip),
        (MdLiveKind::CodeFence, &note),
    ] {
        let name = md_tag_name(kind, theme);
        if missing(name) {
            (gtk.gtk_text_buffer_create_tag)(
                buf,
                cstr(name).as_ptr(),
                cstr("foreground").as_ptr(),
                fg.as_ptr(),
                cstr("background").as_ptr(),
                code_bg.as_ptr(),
                null,
            );
        }
    }
    let link_name = md_tag_name(MdLiveKind::LinkText, theme);
    if missing(link_name) {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr(link_name).as_ptr(),
            cstr("foreground").as_ptr(),
            accent.as_ptr(),
            cstr("underline").as_ptr(),
            PANGO_UNDERLINE_SINGLE,
            null,
        );
    }
    let quote_name = md_tag_name(MdLiveKind::Quote, theme);
    if missing(quote_name) {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr(quote_name).as_ptr(),
            cstr("style").as_ptr(),
            PANGO_STYLE_ITALIC,
            cstr("foreground").as_ptr(),
            muted.as_ptr(),
            null,
        );
    }
    let mark_name = md_tag_name(MdLiveKind::Marker, theme);
    if missing(mark_name) {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr(mark_name).as_ptr(),
            cstr("foreground").as_ptr(),
            muted.as_ptr(),
            null,
        );
    }
}

type FocusEntry = (usize, usize, usize, usize, bool);

std::thread_local! {
    // Per-buffer cache: (buf_ptr, char_count, active_start_char, active_end_char, is_single_line)
    static GTK_MD_FOCUS_CACHE: std::cell::RefCell<Vec<FocusEntry>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

unsafe fn read_gtk_focus_chars(gtk: &GtkLib, buf: GtkTextBuffer) -> (usize, usize) {
    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    if (gtk.gtk_text_buffer_get_selection_bounds)(buf, &mut s_it, &mut e_it) != 0 {
        let sc = (gtk.gtk_text_iter_get_offset)(&s_it).max(0) as usize;
        let ec = (gtk.gtk_text_iter_get_offset)(&e_it).max(0) as usize;
        (sc.min(ec), sc.max(ec))
    } else {
        let mark = (gtk.gtk_text_buffer_get_insert)(buf);
        let mut cur_it = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut cur_it, mark);
        let c = (gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;
        (c, c)
    }
}

fn update_gtk_focus_cache(buf: GtkTextBuffer, text: &str, focus_bytes: (usize, usize)) {
    let (a, b) =
        notezero::core::md_live::active_lines_byte_range(text, focus_bytes.0, focus_bytes.1);
    let sc = text[..a].chars().count();
    let ec = sc + text[a..b].chars().count();
    let single = !text[a..b].contains('\n');
    let total = text.chars().count();
    let key = buf as usize;
    GTK_MD_FOCUS_CACHE.with(|c| {
        let mut v = c.borrow_mut();
        if let Some(slot) = v.iter_mut().find(|e| e.0 == key) {
            *slot = (key, total, sc, ec, single);
        } else {
            if v.len() >= 64 {
                v.remove(0);
            }
            v.push((key, total, sc, ec, single));
        }
    });
}

fn gtk_focus_unchanged(buf: GtkTextBuffer, char_count: usize, sc: usize, ec: usize) -> bool {
    let key = buf as usize;
    GTK_MD_FOCUS_CACHE.with(|c| {
        c.borrow().iter().any(|&(k, len, a, b, single)| {
            k == key && len == char_count && single && sc >= a && ec <= b
        })
    })
}

/// Applies Typora-style live Markdown tags (with focus-aware syntax hiding) to `buf`.
pub(crate) unsafe fn apply_gtk_live_markdown(
    gtk: &GtkLib,
    buf: GtkTextBuffer,
    path: Option<&str>,
    text: &str,
    theme: ThemeMode,
) -> bool {
    remove_md_tags(gtk, buf);
    let (sc, ec) = read_gtk_focus_chars(gtk, buf);
    let focus = (gtk_char_to_byte(text, sc), gtk_char_to_byte(text, ec));
    update_gtk_focus_cache(buf, text, focus);
    let spans = collect_gtk_md_spans(path, text, Some(focus));
    if spans.is_empty() {
        return false;
    }
    ensure_md_tags(gtk, buf, theme);
    let mut cached = Vec::with_capacity(ALL_MD_KINDS.len());
    for kind in ALL_MD_KINDS {
        cached.push(cstr(md_tag_name(kind, theme)));
    }
    for sp in spans {
        let slot = match sp.kind {
            MdLiveKind::Heading1 => 0,
            MdLiveKind::Heading2 => 1,
            MdLiveKind::Heading3 => 2,
            MdLiveKind::Heading4 => 3,
            MdLiveKind::Bold => 4,
            MdLiveKind::Italic => 5,
            MdLiveKind::Strike => 6,
            MdLiveKind::InlineCode => 7,
            MdLiveKind::LinkText => 8,
            MdLiveKind::Quote => 9,
            MdLiveKind::CodeFence => 10,
            MdLiveKind::TaskDone => 11,
            MdLiveKind::Marker => 12,
            MdLiveKind::HiddenMarker => 13,
        };
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut s_it, sp.start_char as c_int);
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut e_it, sp.end_char as c_int);
        (gtk.gtk_text_buffer_apply_tag_by_name)(buf, cached[slot].as_ptr(), &s_it, &e_it);
    }
    true
}

/// Refreshes focus-aware Markdown syntax hiding on cursor movement (`mark-set`) for Markdown tabs.
pub(crate) unsafe fn refresh_gtk_md_focus(
    gtk: &GtkLib,
    buf: GtkTextBuffer,
    path: Option<&str>,
    theme: ThemeMode,
) {
    if !is_markdown_path(path) {
        return;
    }
    let char_count = (gtk.gtk_text_buffer_get_char_count)(buf).max(0) as usize;
    if char_count == 0 || char_count > MAX_LIVE_MD_BYTES {
        return;
    }
    let (sc, ec) = read_gtk_focus_chars(gtk, buf);
    if gtk_focus_unchanged(buf, char_count, sc, ec) {
        return;
    }
    let text = gtk.read_buffer(buf);
    if text.len() > MAX_LIVE_MD_BYTES {
        return;
    }
    apply_gtk_live_markdown(gtk, buf, path, &text, theme);
}

fn gtk_byte_to_char(s: &str, byte_idx: usize) -> c_int {
    let b = clamp_char_boundary(s, byte_idx);
    s[..b].chars().count() as c_int
}

fn gtk_char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

/// Handles Typora-style Markdown table keyboard shortcuts on Linux GTK 3:
/// - `Tab` / `Shift+Tab`: cell navigation + auto-row append at table end
/// - `Enter`: insert new row below (or exit on empty body row)
/// - `Ctrl+Alt+T`: insert 3x2 Markdown table
/// - `Ctrl+Alt+G`: format Markdown table
/// - `Ctrl+Alt+A`: cycle current column alignment
///
/// Returns `1` if handled, `0` otherwise.
pub(crate) unsafe fn try_handle_gtk_table_key(
    src_view: GPointer,
    ev: GPointer,
    data: GPointer,
) -> c_int {
    const GDK_KEY_TAB: c_uint = 0xff09;
    const GDK_KEY_ISO_LEFT_TAB: c_uint = 0xfe20;
    const GDK_KEY_RETURN: c_uint = 0xff0d;
    const GDK_KEY_KP_ENTER: c_uint = 0xff8d;
    let planned = {
        let app = &*(data as *const crate::linux::LinuxApp);
        let mut keyval: c_uint = 0;
        let mut state: c_uint = 0;
        (app.gtk.gdk_event_get_keyval)(ev, &mut keyval);
        (app.gtk.gdk_event_get_state)(ev, &mut state);
        let ctrl = (state & GDK_CONTROL_MASK) != 0;
        let alt = (state & GDK_MOD1_MASK) != 0;
        let shift = (state & GDK_SHIFT_MASK) != 0;
        let is_tab = !ctrl && !alt && (keyval == GDK_KEY_TAB || keyval == GDK_KEY_ISO_LEFT_TAB);
        let is_enter = !ctrl && !alt && (keyval == GDK_KEY_RETURN || keyval == GDK_KEY_KP_ENTER);
        let is_ctrl_alt = ctrl && alt && matches!(keyval, 0x74 | 0x54 | 0x67 | 0x47 | 0x61 | 0x41);
        if !is_tab && !is_enter && !is_ctrl_alt {
            return 0;
        }
        let Some(tab) = app.tabs.iter().find(|t| t.src_view == src_view) else {
            return 0;
        };
        if tab.read_only
            || (!is_ctrl_alt && tab.path.is_some() && !is_markdown_path(tab.path.as_deref()))
        {
            return 0;
        }
        let buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
        let char_count = (app.gtk.gtk_text_buffer_get_char_count)(buf).max(0) as usize;
        if char_count > MAX_TABLE_EDIT_BYTES {
            return 0;
        }
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        let has_sel =
            (app.gtk.gtk_text_buffer_get_selection_bounds)(buf, &mut s_it, &mut e_it) != 0;
        if is_enter && has_sel {
            return 0;
        }
        let mark = (app.gtk.gtk_text_buffer_get_insert)(buf);
        let mut cur_it = GtkTextIter::zeroed();
        (app.gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut cur_it, mark);
        let cur_char = (app.gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;
        let text = app.gtk.read_buffer(buf);
        if text.len() > MAX_TABLE_EDIT_BYTES {
            return 0;
        }
        let cur_byte = gtk_char_to_byte(&text, cur_char);
        let edit_opt: Option<TableEdit> = if is_tab {
            let reverse = shift || keyval == GDK_KEY_ISO_LEFT_TAB;
            table_tab_navigate(&text, cur_byte, reverse)
        } else if is_enter {
            table_smart_enter(&text, cur_byte)
        } else if matches!(keyval, 0x74 | 0x54) {
            let (md, sel_s, sel_e) = insert_markdown_table(3, 2);
            let need_nl = cur_byte > 0 && !text[..cur_byte].ends_with('\n');
            let prefix = if need_nl { "\n" } else { "" };
            let mut full = String::with_capacity(prefix.len() + md.len() + 1);
            full.push_str(prefix);
            full.push_str(&md);
            full.push('\n');
            Some(TableEdit {
                replace_start: cur_byte,
                replace_end: cur_byte,
                replacement: full,
                select_start: cur_byte + prefix.len() + sel_s,
                select_end: cur_byte + prefix.len() + sel_e,
            })
        } else if matches!(keyval, 0x67 | 0x47) {
            format_markdown_table(&text, cur_byte)
        } else {
            table_cycle_col_align(&text, cur_byte)
        };
        let Some(edit) = edit_opt else {
            return 0;
        };
        let rep_s = gtk_byte_to_char(&text, edit.replace_start);
        let rep_e = gtk_byte_to_char(&text, edit.replace_end);
        let (sel_s, sel_e) =
            if edit.replace_start == edit.replace_end && edit.replacement.is_empty() {
                (
                    gtk_byte_to_char(&text, edit.select_start),
                    gtk_byte_to_char(&text, edit.select_end),
                )
            } else {
                let mut updated = String::with_capacity(text.len() + edit.replacement.len());
                updated.push_str(&text[..clamp_char_boundary(&text, edit.replace_start)]);
                updated.push_str(&edit.replacement);
                updated.push_str(&text[clamp_char_boundary(&text, edit.replace_end)..]);
                (
                    gtk_byte_to_char(&updated, edit.select_start),
                    gtk_byte_to_char(&updated, edit.select_end),
                )
            };
        (
            buf,
            rep_s,
            rep_e,
            edit.replacement,
            sel_s,
            sel_e,
            app.gtk.gtk_text_buffer_get_iter_at_offset,
            app.gtk.gtk_text_buffer_delete,
            app.gtk.gtk_text_buffer_insert,
            app.gtk.gtk_text_buffer_select_range,
            app.gtk.gtk_text_buffer_begin_user_action,
            app.gtk.gtk_text_buffer_end_user_action,
        )
    };
    let (buf, rep_s, rep_e, repl, sel_s, sel_e, get_iter, del_fn, ins_fn, sel_fn, beg, end) =
        planned;
    if rep_s != rep_e || !repl.is_empty() {
        beg(buf);
        let (mut s_it, mut e_it) = (GtkTextIter::zeroed(), GtkTextIter::zeroed());
        get_iter(buf, &mut s_it, rep_s);
        get_iter(buf, &mut e_it, rep_e);
        if rep_s != rep_e {
            let suppress_del = should_suppress_delete_snapshot(rep_s, rep_e, &repl);
            let prev = if suppress_del {
                let app = &mut *(data as *mut crate::linux::LinuxApp);
                std::mem::replace(&mut app.suppress_change, true)
            } else {
                false
            };
            del_fn(buf, &mut s_it, &mut e_it);
            if suppress_del {
                (*(data as *mut crate::linux::LinuxApp)).suppress_change = prev;
            }
        }
        if !repl.is_empty() {
            get_iter(buf, &mut s_it, rep_s);
            ins_fn(buf, &mut s_it, repl.as_ptr().cast(), repl.len() as c_int);
        }
        end(buf);
    }
    let (mut ss_it, mut se_it) = (GtkTextIter::zeroed(), GtkTextIter::zeroed());
    get_iter(buf, &mut ss_it, sel_s);
    get_iter(buf, &mut se_it, sel_e);
    sel_fn(buf, &ss_it, &se_it);
    1
}

/// Returns `true` when a GTK delete+insert replacement must suppress `on_buffer_changed` during
/// the intermediate `delete` so `Ctrl+Z` undoes the replacement atomically (#109).
pub(crate) fn should_suppress_delete_snapshot(rep_s: c_int, rep_e: c_int, repl: &str) -> bool {
    rep_s != rep_e && !repl.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_98_gtk_md_spans_handle_utf8_and_non_markdown() {
        let src = "# Café\n**bold**";
        let spans = collect_gtk_md_spans(Some("doc.md"), src, Some((0, 0)));
        let h1 = spans.iter().find(|s| s.kind == MdLiveKind::Heading1);
        assert!(h1.is_some());
        if let Some(h) = h1 {
            assert_eq!((h.start_char, h.end_char), (2, 6));
        }
        assert!(spans.iter().any(|s| s.kind == MdLiveKind::HiddenMarker));
        assert!(collect_gtk_md_spans(Some("main.rs"), src, Some((0, 0))).is_empty());
    }

    #[test]
    fn issue_109_suppresses_intermediate_delete_snapshot_only_on_replace() {
        assert!(should_suppress_delete_snapshot(10, 42, "| a | b |\n"));
        assert!(!should_suppress_delete_snapshot(10, 10, "| a | b |\n"));
        assert!(!should_suppress_delete_snapshot(10, 42, ""));
        assert!(!should_suppress_delete_snapshot(10, 10, ""));
    }
}
