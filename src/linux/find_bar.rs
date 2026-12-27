//! Linux GTK 3 Find + Replace bar with Match Case (`Aa`), Whole Word (`Word`),
//! Regex (`.*`), Extended (`\n`), and Find Prev / Next parity with Win32 (#99).

use std::ffi::{c_int, CStr};

use notezero::core::regex::CompiledRegex;
use notezero::core::search::{find_all_mode, MatchSpan, SearchMode, SearchOptions};
use notezero::core::settings::ReaderMode;

use crate::linux::actions::{byte_to_char, char_to_byte};
use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkTextIter, GtkWidget, GTK_ORIENTATION_HORIZONTAL,
    GTK_ORIENTATION_VERTICAL,
};
use crate::linux::reader_interactive::{
    guarded_replace_all, guarded_replace_first, record_undo_transition, reject_if_read_only,
    set_status_notice,
};
use crate::linux::{reader_search_gtk, search_badge_gtk, session_io, LinuxApp};

/// Widgets composing the collapsible Linux Find + Replace bar.
pub(crate) struct FindBarWidgets {
    pub(crate) find_box: GtkWidget,
    pub(crate) find_entry: GtkWidget,
    pub(crate) match_badge: GtkWidget,
    pub(crate) find_prev_btn: GtkWidget,
    pub(crate) find_next_btn: GtkWidget,
    pub(crate) chk_case: GtkWidget,
    pub(crate) chk_whole_word: GtkWidget,
    pub(crate) chk_regex: GtkWidget,
    pub(crate) chk_extended: GtkWidget,
    pub(crate) replace_row: GtkWidget,
    pub(crate) replace_entry: GtkWidget,
    pub(crate) replace_btn: GtkWidget,
    pub(crate) replace_all_btn: GtkWidget,
}

impl FindBarWidgets {
    pub(crate) unsafe fn options(&self, gtk: &GtkLib) -> SearchOptions {
        SearchOptions {
            case_sensitive: (gtk.gtk_toggle_button_get_active)(self.chk_case) != 0,
            whole_word: (gtk.gtk_toggle_button_get_active)(self.chk_whole_word) != 0,
            wrap_around: true,
        }
    }

    pub(crate) unsafe fn mode(&self, gtk: &GtkLib) -> SearchMode {
        let regex = (gtk.gtk_toggle_button_get_active)(self.chk_regex) != 0;
        let extended = (gtk.gtk_toggle_button_get_active)(self.chk_extended) != 0;
        resolve_search_mode(regex, extended)
    }
}

/// Resolves mutually prioritized search mode matching Win32 `FindBar::mode()`.
pub(crate) fn resolve_search_mode(regex: bool, extended: bool) -> SearchMode {
    if regex {
        SearchMode::Regex
    } else if extended {
        SearchMode::Extended
    } else {
        SearchMode::Normal
    }
}

/// Picks the next or previous match index with wrap-around from `last_char_offset`.
pub(crate) fn select_match_index(
    char_starts: &[usize],
    last_char_offset: Option<usize>,
    forward: bool,
) -> Option<usize> {
    if char_starts.is_empty() {
        return None;
    }
    match (last_char_offset, forward) {
        (None, true) => Some(0),
        (None, false) => Some(char_starts.len() - 1),
        (Some(last), true) => Some(char_starts.iter().position(|&off| off > last).unwrap_or(0)),
        (Some(last), false) => Some(
            char_starts
                .iter()
                .rposition(|&off| off < last)
                .unwrap_or(char_starts.len() - 1),
        ),
    }
}

/// Builds the 2-row Find + Replace bar (`Ctrl+F` / `Ctrl+H`) packed at the top of `root_box`.
pub(crate) unsafe fn build_find_bar(gtk: &GtkLib, root_box: GtkWidget) -> FindBarWidgets {
    let find_box = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 4);

    let find_row = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let find_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(find_entry, "Find");
    (gtk.gtk_entry_set_placeholder_text)(
        find_entry,
        cstr("Find in document (Enter / Shift+Enter)…").as_ptr(),
    );
    let find_prev_btn = (gtk.gtk_button_new_with_label)(cstr("Prev").as_ptr());
    let match_badge = (gtk.gtk_label_new)(cstr("").as_ptr());
    gtk.set_accessible_name(match_badge, "Match Count");
    gtk.set_accessible_name(find_prev_btn, "Find Previous");
    let find_next_btn = (gtk.gtk_button_new_with_label)(cstr("Next").as_ptr());
    gtk.set_accessible_name(find_next_btn, "Find Next");
    let chk_case = (gtk.gtk_check_button_new_with_label)(cstr("Aa").as_ptr());
    gtk.set_accessible_name(chk_case, "Match Case");
    let chk_whole_word = (gtk.gtk_check_button_new_with_label)(cstr("Word").as_ptr());
    gtk.set_accessible_name(chk_whole_word, "Whole Word");
    let chk_regex = (gtk.gtk_check_button_new_with_label)(cstr(".*").as_ptr());
    gtk.set_accessible_name(chk_regex, "Regular Expression");
    let chk_extended = (gtk.gtk_check_button_new_with_label)(cstr("\\n").as_ptr());
    gtk.set_accessible_name(chk_extended, "Extended Escapes");

    (gtk.gtk_box_pack_start)(find_row, find_entry, 1, 1, 6);
    (gtk.gtk_box_pack_start)(find_row, match_badge, 0, 0, 4);
    (gtk.gtk_box_pack_start)(find_row, find_prev_btn, 0, 0, 2);
    (gtk.gtk_box_pack_start)(find_row, find_next_btn, 0, 0, 2);
    (gtk.gtk_box_pack_start)(find_row, chk_case, 0, 0, 2);
    (gtk.gtk_box_pack_start)(find_row, chk_whole_word, 0, 0, 2);
    (gtk.gtk_box_pack_start)(find_row, chk_regex, 0, 0, 2);
    (gtk.gtk_box_pack_start)(find_row, chk_extended, 0, 0, 4);
    (gtk.gtk_box_pack_start)(find_box, find_row, 0, 0, 2);

    let replace_row = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let replace_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(replace_entry, "Replace");
    (gtk.gtk_entry_set_placeholder_text)(replace_entry, cstr("Replace with…").as_ptr());
    let replace_btn = (gtk.gtk_button_new_with_label)(cstr("Replace").as_ptr());
    let replace_all_btn = (gtk.gtk_button_new_with_label)(cstr("Replace All").as_ptr());
    (gtk.gtk_box_pack_start)(replace_row, replace_entry, 1, 1, 6);
    (gtk.gtk_box_pack_start)(replace_row, replace_btn, 0, 0, 2);
    (gtk.gtk_box_pack_start)(replace_row, replace_all_btn, 0, 0, 4);
    (gtk.gtk_box_pack_start)(find_box, replace_row, 0, 0, 2);

    (gtk.gtk_box_pack_start)(root_box, find_box, 0, 0, 4);
    FindBarWidgets {
        find_box,
        find_entry,
        match_badge,
        find_prev_btn,
        find_next_btn,
        chk_case,
        chk_whole_word,
        chk_regex,
        chk_extended,
        replace_row,
        replace_entry,
        replace_btn,
        replace_all_btn,
    }
}

/// Advances past a no-op zero-width replacement (e.g. `^` or `a*?` -> `""`) by one UTF-8 char.
pub(crate) fn advance_after_replace(
    before: &str,
    after: &str,
    from_byte: usize,
    next_byte: usize,
) -> usize {
    if after == before && next_byte == from_byte {
        next_byte + after[next_byte..].chars().next().map_or(0, char::len_utf8)
    } else {
        next_byte
    }
}

/// Connects all Linux Find + Replace bar signals to `app_ptr`.
pub(crate) unsafe fn connect_signals(app: &LinuxApp, app_ptr: GPointer) {
    let cb = |f: unsafe extern "C" fn(GPointer, GPointer)| -> GCallback {
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(f)
    };
    app.gtk.connect(
        app.find_bar.find_entry,
        "activate",
        cb(on_find_activate),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.find_entry,
        "changed",
        cb(on_find_criteria_changed),
        app_ptr,
    );
    for chk in [
        app.find_bar.chk_case,
        app.find_bar.chk_whole_word,
        app.find_bar.chk_regex,
        app.find_bar.chk_extended,
    ] {
        app.gtk
            .connect(chk, "toggled", cb(on_find_criteria_changed), app_ptr);
    }
    app.gtk.connect(
        app.find_bar.find_prev_btn,
        "clicked",
        cb(on_find_prev),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.find_next_btn,
        "clicked",
        cb(on_find_activate),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.replace_entry,
        "activate",
        cb(on_replace_next),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.replace_btn,
        "clicked",
        cb(on_replace_next),
        app_ptr,
    );
    app.gtk.connect(
        app.find_bar.replace_all_btn,
        "clicked",
        cb(on_replace_all),
        app_ptr,
    );
}

pub(crate) unsafe fn read_entry_text(app: &LinuxApp, entry: GtkWidget) -> String {
    let raw = (app.gtk.gtk_entry_get_text)(entry);
    if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    }
}

/// Advances to the next/previous match, or opens & focuses the Find bar if hidden and empty.
pub(crate) unsafe fn find_next_or_open(app: &mut LinuxApp, forward: bool) {
    if !app.find_visible && read_entry_text(app, app.find_bar.find_entry).is_empty() {
        crate::linux::actions::open_find_bar(app, false);
        return;
    }
    find_in_active(app, forward);
}

/// Finds, selects, and scrolls to the next (`forward = true`) or previous (`forward = false`)
/// match in the active tab's source view using full `SearchOptions` and `SearchMode`.
pub(crate) unsafe fn find_in_active(app: &mut LinuxApp, forward: bool) {
    let query = read_entry_text(app, app.find_bar.find_entry);
    let Some(idx) = app.active_index() else {
        return;
    };
    if query.is_empty() {
        reader_search_gtk::clear_reader_find_highlights(app, idx);
        search_badge_gtk::refresh_find_badge(app);
        set_status_notice(app, "Find: enter search text");
        return;
    }
    let opts = app.find_bar.options(&app.gtk);
    let mode = app.find_bar.mode(&app.gtk);
    if mode == SearchMode::Regex && CompiledRegex::compile(&query, opts.case_sensitive).is_none() {
        reader_search_gtk::clear_reader_find_highlights(app, idx);
        search_badge_gtk::refresh_find_badge(app);
        set_status_notice(app, &format!("Find '{query}': invalid regex"));
        return;
    }
    if app.mode == ReaderMode::Reader {
        reader_search_gtk::find_in_reader_active(app, idx, &query, opts, mode, forward);
        search_badge_gtk::refresh_find_badge(app);
        return;
    }
    reader_search_gtk::sync_reader_highlights_for_split(app, idx, &query, opts, mode);
    let src_view = app.tabs[idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let text = app.gtk.read_buffer(src_buf);
    let spans: Vec<MatchSpan> = find_all_mode(&text, &query, opts, mode);
    if spans.is_empty() {
        app.last_find_char_offset = None;
        search_badge_gtk::refresh_find_badge(app);
        set_status_notice(app, &format!("Find '{query}': 0 matches"));
        return;
    }
    let char_starts: Vec<usize> = spans.iter().map(|m| byte_to_char(&text, m.start)).collect();
    let Some(next_pos) = select_match_index(&char_starts, app.last_find_char_offset, forward)
    else {
        return;
    };
    let char_start = char_starts[next_pos];
    let char_end = byte_to_char(&text, spans[next_pos].end);
    app.last_find_char_offset = Some(char_start);

    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut s_it, char_start as c_int);
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut e_it, char_end as c_int);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &s_it, &e_it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut s_it, 0.15, 0, 0.0, 0.5);

    set_status_notice(
        app,
        &format!("Find '{query}': match {}/{}", next_pos + 1, spans.len()),
    );
    search_badge_gtk::refresh_find_badge(app);
}

/// Replaces the next match at or after the active selection/caret in the current Linux tab.
pub(crate) unsafe fn replace_next_in_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let query = read_entry_text(app, app.find_bar.find_entry);
    if query.is_empty() {
        set_status_notice(app, "Replace: enter search text");
        return;
    }
    let opts = app.find_bar.options(&app.gtk);
    let mode = app.find_bar.mode(&app.gtk);
    if mode == SearchMode::Regex && CompiledRegex::compile(&query, opts.case_sensitive).is_none() {
        set_status_notice(app, &format!("Replace '{query}': invalid regex"));
        return;
    }
    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        app.tabs[idx].fold.unfold_all();
        crate::linux::fold_gutter_gtk::reload_projected_buffer(app, idx);
    }
    let replacement = read_entry_text(app, app.find_bar.replace_entry);
    let src_view = app.tabs[idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let text = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);

    let mut sel_start = GtkTextIter::zeroed();
    let mut sel_end = GtkTextIter::zeroed();
    let start_char =
        if (app.gtk.gtk_text_buffer_get_selection_bounds)(src_buf, &mut sel_start, &mut sel_end)
            != 0
        {
            (app.gtk.gtk_text_iter_get_offset)(&sel_start).max(0) as usize
        } else {
            let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
            (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut sel_start, mark);
            (app.gtk.gtk_text_iter_get_offset)(&sel_start).max(0) as usize
        };
    let from_byte = char_to_byte(&text, start_char);
    let Ok(Some((updated, next_byte))) = guarded_replace_first(
        app.tabs[idx].read_only,
        &text,
        &query,
        &replacement,
        from_byte,
        opts,
        mode,
    ) else {
        set_status_notice(app, &format!("Replace '{query}': 0 matches"));
        return;
    };

    app.tabs[idx].full_text = updated.clone();
    {
        let _suppress = crate::linux::gtk_ffi::SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, &updated);
    }
    crate::linux::source_highlight::refresh_tab_syntax(app, idx);
    crate::linux::fold_gutter_gtk::queue_gutter_redraw(app, idx);
    record_undo_transition(&mut app.tabs[idx], &text, &updated);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    let adv_byte = advance_after_replace(&text, &updated, from_byte, next_byte);
    let next_char = byte_to_char(&updated, adv_byte);
    app.last_find_char_offset = Some(next_char);
    let mut it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut it, next_char as c_int);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &it, &it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut it, 0.15, 0, 0.0, 0.5);
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    search_badge_gtk::refresh_find_badge(app);
    set_status_notice(app, &format!("Replaced 1 occurrence of '{query}'"));
}

/// Replaces every occurrence of the Find query with the Replace text in the current Linux tab.
pub(crate) unsafe fn replace_all_in_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let query = read_entry_text(app, app.find_bar.find_entry);
    if query.is_empty() {
        set_status_notice(app, "Replace All: enter search text");
        return;
    }
    let opts = app.find_bar.options(&app.gtk);
    let mode = app.find_bar.mode(&app.gtk);
    if mode == SearchMode::Regex && CompiledRegex::compile(&query, opts.case_sensitive).is_none() {
        set_status_notice(app, &format!("Replace All '{query}': invalid regex"));
        return;
    }
    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        app.tabs[idx].fold.unfold_all();
        crate::linux::fold_gutter_gtk::reload_projected_buffer(app, idx);
    }
    let replacement = read_entry_text(app, app.find_bar.replace_entry);
    let src_view = app.tabs[idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let text = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let (updated, count) = match guarded_replace_all(
        app.tabs[idx].read_only,
        &text,
        &query,
        &replacement,
        opts,
        mode,
    ) {
        Ok(res) => res,
        Err(msg) => {
            set_status_notice(app, &msg);
            return;
        }
    };
    if count == 0 {
        set_status_notice(app, &format!("Replace All '{query}': 0 matches"));
        return;
    }

    app.tabs[idx].full_text = updated.clone();
    {
        let _suppress = crate::linux::gtk_ffi::SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, &updated);
    }
    crate::linux::source_highlight::refresh_tab_syntax(app, idx);
    crate::linux::fold_gutter_gtk::queue_gutter_redraw(app, idx);
    record_undo_transition(&mut app.tabs[idx], &text, &updated);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.last_find_char_offset = None;
    crate::linux::macros_gtk::record_macro_step(
        app,
        notezero::core::macros::MacroStep::ReplaceAll {
            query: query.clone(),
            replacement,
            case_sensitive: opts.case_sensitive,
            whole_word: opts.whole_word,
            mode,
        },
    );
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    search_badge_gtk::refresh_find_badge(app);
    set_status_notice(app, &format!("Replaced {count} occurrence(s) of '{query}'"));
}

pub(crate) unsafe extern "C" fn on_toggle_find(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.find_visible = !app.find_visible;
    (app.gtk.gtk_widget_set_visible)(app.find_bar.find_box, i32::from(app.find_visible));
    if !app.find_visible {
        app.replace_visible = false;
        (app.gtk.gtk_widget_set_visible)(app.find_bar.replace_row, 0);
        if let Some(idx) = app.active_index() {
            reader_search_gtk::clear_reader_find_highlights(app, idx);
        }
        search_badge_gtk::clear_find_badge(app);
    } else {
        (app.gtk.gtk_widget_set_visible)(app.find_bar.replace_row, i32::from(app.replace_visible));
        (app.gtk.gtk_widget_grab_focus)(app.find_bar.find_entry);
        search_badge_gtk::refresh_find_badge(app);
    }
}

pub(crate) unsafe extern "C" fn on_find_criteria_changed(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.last_find_char_offset = None;
    if let Some(idx) = app.active_index() {
        reader_search_gtk::clear_reader_find_highlights(app, idx);
    }
    search_badge_gtk::refresh_find_badge(app);
}

pub(crate) unsafe extern "C" fn on_find_activate(_w: GPointer, data: GPointer) {
    find_in_active(&mut *(data as *mut LinuxApp), true);
}

pub(crate) unsafe extern "C" fn on_find_prev(_w: GPointer, data: GPointer) {
    find_in_active(&mut *(data as *mut LinuxApp), false);
}

pub(crate) unsafe extern "C" fn on_replace_next(_w: GPointer, data: GPointer) {
    replace_next_in_active(&mut *(data as *mut LinuxApp));
}

pub(crate) unsafe extern "C" fn on_replace_all(_w: GPointer, data: GPointer) {
    replace_all_in_active(&mut *(data as *mut LinuxApp));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_99_linux_find_bar_mode_resolution_and_match_navigation() {
        assert_eq!(resolve_search_mode(false, false), SearchMode::Normal);
        assert_eq!(resolve_search_mode(false, true), SearchMode::Extended);
        assert_eq!(resolve_search_mode(true, false), SearchMode::Regex);
        assert_eq!(resolve_search_mode(true, true), SearchMode::Regex);

        let starts = [0, 12, 25];
        // First search starts at index 0 (never skips match at offset 0).
        assert_eq!(select_match_index(&starts, None, true), Some(0));
        assert_eq!(select_match_index(&starts, Some(0), true), Some(1));
        assert_eq!(select_match_index(&starts, Some(25), true), Some(0));
        assert_eq!(select_match_index(&starts, None, false), Some(2));
        assert_eq!(select_match_index(&starts, Some(0), false), Some(2));
        assert_eq!(select_match_index(&starts, Some(25), false), Some(1));
        assert_eq!(select_match_index(&[], None, true), None);

        // Verify whole_word, case-insensitive, Regex (lazy), and Extended replace modes.
        let ww_opts = SearchOptions {
            case_sensitive: false,
            whole_word: true,
            wrap_around: true,
        };
        let Ok((ww_out, ww_count)) = guarded_replace_all(
            false,
            "foo Foo foobar barfoo",
            "foo",
            "bar",
            ww_opts,
            SearchMode::Normal,
        ) else {
            panic!("expected whole-word replace to succeed");
        };
        assert_eq!(ww_count, 2);
        assert_eq!(ww_out, "bar bar foobar barfoo");

        let cs_opts = SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap_around: true,
        };
        let Ok((re_out, re_count)) = guarded_replace_all(
            false,
            r#""a" and "b""#,
            r#""(.*?)""#,
            "[$1]",
            cs_opts,
            SearchMode::Regex,
        ) else {
            panic!("expected regex replace to succeed");
        };
        assert_eq!(re_count, 2);
        assert_eq!(re_out, "[a] and [b]");

        let Ok((ext_out, ext_count)) =
            guarded_replace_all(false, "a\nb\nc", r"\n", ", ", cs_opts, SearchMode::Extended)
        else {
            panic!("expected extended replace to succeed");
        };
        assert_eq!(ext_count, 2);
        assert_eq!(ext_out, "a, b, c");
    }

    #[test]
    fn issue_99_linux_find_bar_edge_cases_and_bounds() {
        let cs = SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap_around: true,
        };
        // Bounded Replace All rejects output exceeding MAX_MACRO_OUTPUT_BYTES.
        let big_rep = "X".repeat(1024);
        let big_in = "a".repeat(20_000);
        let err = guarded_replace_all(false, &big_in, "a", &big_rep, cs, SearchMode::Normal);
        assert!(err.is_err(), "expected bounded replace overflow error");

        // Zero-width empty replacements advance by 1 UTF-8 char instead of stalling.
        let sample = "ébc";
        let Ok(Some((after_caret, nb))) =
            guarded_replace_first(false, sample, "^", "", 0, cs, SearchMode::Regex)
        else {
            panic!("expected ^ regex match");
        };
        assert_eq!(after_caret, sample);
        assert_eq!(advance_after_replace(sample, &after_caret, 0, nb), 2);
        let Ok(Some((after_lazy, nb2))) =
            guarded_replace_first(false, "xyz", "a*?", "", 0, cs, SearchMode::Regex)
        else {
            panic!("expected a*? regex match");
        };
        assert_eq!(advance_after_replace("xyz", &after_lazy, 0, nb2), 1);

        // Invalid regex is rejected cleanly.
        assert!(CompiledRegex::compile("[unclosed", true).is_none());

        // Multibyte UTF-8 char_to_byte / byte_to_char round-trip.
        let utf8 = "héllo 🚀 world";
        let b = char_to_byte(utf8, 6);
        assert_eq!(&utf8[b..], "🚀 world");
        assert_eq!(byte_to_char(utf8, b), 6);
    }
}
