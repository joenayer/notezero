//! Linux GTK 3 Typora Focus Mode (`F8`), Typewriter Mode (`F9`), and Go To Line (`Ctrl+G`).

use std::ffi::{c_char, c_int, CStr};
use std::sync::atomic::{AtomicBool, Ordering};

use notezero::core::design_tokens::focus_dim_hex;
use notezero::core::focus_mode::active_paragraph_range;
use notezero::core::search::parse_goto_line;
use notezero::core::settings::ThemeMode;

use crate::linux::gtk_ffi::{cstr, GCallback, GPointer, GtkLib, GtkTextBuffer, GtkTextIter};
use crate::linux::{large_file_gtk, outline_and_bookmarks_gtk, LinuxApp};

const RESP_CANCEL: c_int = 0;
const RESP_GO: c_int = 1;

const ALL_DIM_TAGS: [&str; 3] = [
    "nz_focus_dim_dark",
    "nz_focus_dim_light",
    "nz_focus_dim_paper",
];

static GOTO_ACTIVE: AtomicBool = AtomicBool::new(false);

struct GotoGuard;
impl Drop for GotoGuard {
    fn drop(&mut self) {
        GOTO_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Per-window state for Typora Focus Mode (`F8`) and Typewriter Mode (`F9`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FocusModeState {
    pub(crate) focus_enabled: bool,
    pub(crate) typewriter_enabled: bool,
}

impl FocusModeState {
    pub(crate) fn toggle_focus(&mut self) -> bool {
        self.focus_enabled = !self.focus_enabled;
        self.focus_enabled
    }

    pub(crate) fn toggle_typewriter(&mut self) -> bool {
        self.typewriter_enabled = !self.typewriter_enabled;
        self.typewriter_enabled
    }
}

/// Returns the theme-keyed GTK tag name and muted foreground hex color for Focus Mode dimming.
pub(crate) fn focus_dim_tag_and_color(theme: ThemeMode) -> (&'static str, &'static str) {
    let tag = match theme {
        ThemeMode::Dark => "nz_focus_dim_dark",
        ThemeMode::Light | ThemeMode::System => "nz_focus_dim_light",
        ThemeMode::Paper => "nz_focus_dim_paper",
    };
    (tag, focus_dim_hex(theme))
}

/// Computes 0-based UTF-8 character offset ranges `(start_char, end_char)` outside the active
/// Typora block (paragraph, ATX heading, fenced code block, or blockquote) containing
/// `cursor_line_0based`.
pub(crate) fn compute_focus_dim_char_ranges(
    text: &str,
    cursor_line_0based: usize,
) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return Vec::new();
    }
    // Normalize CRLF and standalone CR so active_paragraph_range matches line_at_char_offset
    // and GTK's GtkTextIter line model across LF, CRLF, standalone CR, and trailing newlines.
    let active = if text.contains('\r') {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        active_paragraph_range(&normalized, cursor_line_0based)
    } else {
        active_paragraph_range(text, cursor_line_0based)
    };
    let mut line_starts: Vec<usize> = vec![0];
    let mut total_chars = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        total_chars += 1;
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
                total_chars += 1;
            }
            line_starts.push(total_chars);
        } else if ch == '\n' {
            line_starts.push(total_chars);
        }
    }
    let line_count = line_starts.len();
    let start_line = active.start_line.min(line_count.saturating_sub(1));
    let end_line = active.end_line.min(line_count.saturating_sub(1));

    let active_start_char = line_starts[start_line];
    let active_end_char = if end_line + 1 < line_count {
        line_starts[end_line + 1]
    } else {
        total_chars
    };

    let mut ranges = Vec::new();
    if active_start_char > 0 {
        ranges.push((0, active_start_char));
    }
    if active_end_char < total_chars {
        ranges.push((active_end_char, total_chars));
    }
    ranges
}

/// Formats the Go To Line prompt showing total lines and current 1-based line.
pub(crate) fn format_goto_prompt(current_line_1based: usize, total_lines: usize) -> String {
    let total = total_lines.max(1);
    let cur = current_line_1based.clamp(1, total);
    format!("Line number (1–{total}) — current: {cur}")
}

/// Validates raw Go To Line input against `1..=total_lines` via `core::search::parse_goto_line`.
pub(crate) fn resolve_goto_input(raw: &str, total_lines: usize) -> Result<usize, String> {
    let total = total_lines.max(1);
    parse_goto_line(raw, total).ok_or_else(|| format!("Enter a line number between 1 and {total}."))
}

unsafe fn clear_focus_dim_tags(gtk: &GtkLib, buf: GtkTextBuffer) {
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if table.is_null() {
        return;
    }
    let mut start = GtkTextIter::zeroed();
    let mut end = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut start, 0);
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut end, -1);
    for name in ALL_DIM_TAGS {
        let cname = cstr(name);
        if !(gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null() {
            (gtk.gtk_text_buffer_remove_tag_by_name)(buf, cname.as_ptr(), &start, &end);
        }
    }
}

unsafe fn ensure_focus_dim_tag(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode) -> &'static str {
    let (tag_name, hex) = focus_dim_tag_and_color(theme);
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if table.is_null() {
        return tag_name;
    }
    let cname = cstr(tag_name);
    if (gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null() {
        let prop = cstr("foreground");
        let val = cstr(hex);
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cname.as_ptr(),
            prop.as_ptr(),
            val.as_ptr(),
            std::ptr::null::<c_char>(),
        );
    }
    tag_name
}

unsafe fn apply_focus_dim_to_buf(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode, bytes: usize) {
    clear_focus_dim_tags(gtk, buf);
    if bytes > large_file_gtk::LARGE_FILE_THRESHOLD {
        return;
    }
    let text = gtk.read_buffer(buf);
    if text.is_empty() {
        return;
    }
    let mark = (gtk.gtk_text_buffer_get_insert)(buf);
    let mut cur_it = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut cur_it, mark);
    let char_off = (gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;
    let cursor_line = outline_and_bookmarks_gtk::line_at_char_offset(&text, char_off);
    let dim_ranges = compute_focus_dim_char_ranges(&text, cursor_line);
    if dim_ranges.is_empty() {
        return;
    }
    let tag_name = ensure_focus_dim_tag(gtk, buf, theme);
    let cname = cstr(tag_name);
    for (s_off, e_off) in dim_ranges {
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut s_it, s_off as c_int);
        (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut e_it, e_off as c_int);
        (gtk.gtk_text_buffer_apply_tag_by_name)(buf, cname.as_ptr(), &s_it, &e_it);
    }
}

unsafe fn center_typewriter_view(gtk: &GtkLib, src_view: GPointer, buf: GtkTextBuffer) {
    let mark = (gtk.gtk_text_buffer_get_insert)(buf);
    let mut cur_it = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut cur_it, mark);
    (gtk.gtk_text_view_scroll_to_iter)(src_view, &mut cur_it, 0.0, 1, 0.0, 0.5);
}

/// Applies or clears Focus Mode dimming and Typewriter centering for tab `idx`.
pub(crate) unsafe fn sync_focus_and_typewriter(app: &LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    if app.focus.focus_enabled {
        apply_focus_dim_to_buf(&app.gtk, buf, app.theme, tab.stats.bytes);
    } else {
        clear_focus_dim_tags(&app.gtk, buf);
    }
    if app.focus.typewriter_enabled {
        center_typewriter_view(&app.gtk, tab.src_view, buf);
    }
}

/// Refreshes Focus Mode dimming across all open tabs (called after theme change or toggle).
pub(crate) unsafe fn refresh_all_tabs_focus(app: &LinuxApp) {
    for idx in 0..app.tabs.len() {
        let buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
        if app.focus.focus_enabled {
            apply_focus_dim_to_buf(&app.gtk, buf, app.theme, app.tabs[idx].stats.bytes);
        } else {
            clear_focus_dim_tags(&app.gtk, buf);
        }
    }
}

/// Cursor-movement hook invoked from `source_highlight::on_src_mark_set`.
pub(crate) unsafe fn on_cursor_moved(app: &LinuxApp, buf: GtkTextBuffer) {
    if !app.focus.focus_enabled && !app.focus.typewriter_enabled {
        return;
    }
    let Some(idx) = app
        .tabs
        .iter()
        .position(|t| (app.gtk.gtk_text_view_get_buffer)(t.src_view) == buf)
    else {
        return;
    };
    sync_focus_and_typewriter(app, idx);
}

/// Toggles Typora Focus Mode (`F8`) and updates the active status notice.
pub(crate) unsafe fn toggle_focus_mode(app: &mut LinuxApp) {
    let enabled = app.focus.toggle_focus();
    refresh_all_tabs_focus(app);
    let msg = if enabled {
        "Focus Mode: ON (active paragraph highlighted — F8 to toggle)"
    } else {
        "Focus Mode: OFF"
    };
    app.status_notice = Some(msg.to_owned());
    if let Some(idx) = app.active_index() {
        app.refresh_reader_and_status(idx);
    }
}

/// Toggles Typora Typewriter Mode (`F9`) and updates the active status notice.
pub(crate) unsafe fn toggle_typewriter_mode(app: &mut LinuxApp) {
    let enabled = app.focus.toggle_typewriter();
    let msg = if enabled {
        "Typewriter Mode: ON (cursor vertically centered — F9 to toggle)"
    } else {
        "Typewriter Mode: OFF"
    };
    app.status_notice = Some(msg.to_owned());
    if let Some(idx) = app.active_index() {
        app.refresh_reader_and_status(idx);
    }
}

struct GotoDialogData {
    gtk: *const GtkLib,
    dialog: GPointer,
}

unsafe extern "C" fn on_goto_entry_activate(_entry: GPointer, data: GPointer) {
    if data.is_null() {
        return;
    }
    let info = &*(data as *const GotoDialogData);
    ((*info.gtk).gtk_dialog_response)(info.dialog, RESP_GO);
}

unsafe extern "C" fn on_goto_dialog_destroy(_dlg: GPointer, data: GPointer) {
    if !data.is_null() {
        drop(Box::from_raw(data as *mut GotoDialogData));
    }
}

/// Runs the modal Go To Line dialog using raw `GtkLib` + parent `GtkWidget` pointers so no
/// `&mut LinuxApp` borrow is held alive across GTK's nested `gtk_dialog_run` main loop.
unsafe fn run_goto_modal(
    gtk: *const GtkLib,
    parent: GPointer,
    cur_line_1based: usize,
    total_lines: usize,
) -> Option<String> {
    let g = &*gtk;
    let dlg = (g.gtk_dialog_new)();
    (g.gtk_window_set_title)(dlg, cstr("Go To Line (Ctrl+G)").as_ptr());
    (g.gtk_window_set_transient_for)(dlg, parent);
    let area = (g.gtk_dialog_get_content_area)(dlg);

    let prompt = format_goto_prompt(cur_line_1based, total_lines);
    let lbl = (g.gtk_label_new)(cstr(&prompt).as_ptr());
    (g.gtk_label_set_xalign)(lbl, 0.0);
    (g.gtk_box_pack_start)(area, lbl, 0, 0, 8);

    let entry = (g.gtk_entry_new)();
    g.set_accessible_name(entry, "Go To Line Number");
    (g.gtk_entry_set_text)(entry, cstr(&cur_line_1based.to_string()).as_ptr());
    (g.gtk_entry_set_placeholder_text)(entry, cstr("Line number…").as_ptr());
    (g.gtk_box_pack_start)(area, entry, 0, 0, 6);

    (g.gtk_dialog_add_button)(dlg, cstr("Cancel").as_ptr(), RESP_CANCEL);
    (g.gtk_dialog_add_button)(dlg, cstr("Go").as_ptr(), RESP_GO);

    let cb_ptr: GPointer = Box::into_raw(Box::new(GotoDialogData { gtk, dialog: dlg })).cast();
    g.connect(
        entry,
        "activate",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
            on_goto_entry_activate,
        ),
        cb_ptr,
    );
    g.connect(
        dlg,
        "destroy",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
            on_goto_dialog_destroy,
        ),
        cb_ptr,
    );

    (g.gtk_widget_show_all)(dlg);
    (g.gtk_widget_grab_focus)(entry);
    let resp = (g.gtk_dialog_run)(dlg);
    let raw_input = if resp == RESP_GO {
        let ptr = (g.gtk_entry_get_text)(entry);
        if ptr.is_null() {
            Some(String::new())
        } else {
            Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
        }
    } else {
        None
    };
    (g.gtk_widget_destroy)(dlg);
    raw_input
}

/// Opens the native Linux GTK 3 Go To Line modal dialog (`Ctrl+G`) and jumps to the target line.
pub(crate) unsafe fn open_goto_line_dialog(app: &mut LinuxApp) {
    if GOTO_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let _guard = GotoGuard;
    let app_ptr: *mut LinuxApp = app;
    let (target_view, total_lines, cur_line_1based, gtk_ptr, parent_win) = {
        let app_ref = &*app_ptr;
        let Some(idx) = app_ref.active_index() else {
            return;
        };
        let target_view = app_ref.tabs[idx].src_view;
        let total_lines = app_ref.tabs[idx].stats.lines.max(1);
        let cur_line_1based =
            outline_and_bookmarks_gtk::current_cursor_line_0based(app_ref, idx).saturating_add(1);
        (
            target_view,
            total_lines,
            cur_line_1based,
            &app_ref.gtk as *const GtkLib,
            app_ref.window,
        )
    };

    let Some(raw_input) = run_goto_modal(gtk_ptr, parent_win, cur_line_1based, total_lines) else {
        return;
    };

    let app = &mut *app_ptr;
    let Some(still_idx) = app.tabs.iter().position(|t| t.src_view == target_view) else {
        return;
    };
    if app.active_index() != Some(still_idx) {
        (app.gtk.gtk_notebook_set_current_page)(app.notebook, still_idx as c_int);
    }
    let live_total = app.tabs[still_idx].stats.lines.max(1);
    match resolve_goto_input(&raw_input, live_total) {
        Ok(line_1based) => {
            outline_and_bookmarks_gtk::jump_active_tab_to_line(app, line_1based.saturating_sub(1));
            app.status_notice = Some(format!("Jumped to line {line_1based}"));
            app.refresh_reader_and_status(still_idx);
        }
        Err(err) => {
            app.status_notice = Some(err);
            app.refresh_reader_and_status(still_idx);
        }
    }
}

/// Returns `true` when a view-mode switch (`Ctrl+1`/`Ctrl+2`/`Ctrl+3`/`F11`/View button)
/// should restore keyboard focus to the active tab's target pane (#169).
pub(crate) fn should_restore_focus_on_mode_change(
    overlay_open: bool,
    active_tab: Option<usize>,
) -> bool {
    !overlay_open && active_tab.is_some()
}

/// Restores keyboard focus (immediate + coalesced deferred) to the active tab's target pane
/// (`src_view` for Split/Source, `rdr_view` for Reader-Only) after view-mode visibility
/// changes in `apply_mode_all_tabs`, without stealing focus from active overlays/Find Bar (#169).
pub(crate) unsafe fn restore_active_pane_focus_for_mode(app: &mut LinuxApp) {
    let overlay_open = !app.palette_state.is_null()
        || !app.workspace.quick_open_state.is_null()
        || app.find_visible;
    let active_idx = app.active_index();
    if let Some(idx) =
        active_idx.filter(|&i| should_restore_focus_on_mode_change(overlay_open, Some(i)))
    {
        crate::linux::tab_ops_gtk::focus_tab_pane(app, idx);
        crate::linux::tab_ops_gtk::schedule_focus_active_tab(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_dim_char_ranges_handles_paragraphs_fences_headings_and_utf8() {
        assert!(compute_focus_dim_char_ranges("", 0).is_empty());
        assert!(compute_focus_dim_char_ranges("Single paragraph", 0).is_empty());

        let doc = "# Heading Café\n\nParagraph 🚀 one\nline two\n\n```rust\nlet x = 1;\n\nlet y = 2;\n```\n\n> Quote 1\n> Quote 2";
        // Cursor on heading (line 0): only text after line 0 is dimmed.
        let r0 = compute_focus_dim_char_ranges(doc, 0);
        assert_eq!(r0.len(), 1);
        assert_eq!(r0[0].0, "# Heading Café\n".chars().count());
        assert_eq!(r0[0].1, doc.chars().count());

        // Cursor inside paragraph (line 3): both before and after ranges are dimmed.
        let r3 = compute_focus_dim_char_ranges(doc, 3);
        assert_eq!(r3.len(), 2);
        let active_mid: String = doc.chars().skip(r3[0].1).take(r3[1].0 - r3[0].1).collect();
        assert_eq!(active_mid, "Paragraph 🚀 one\nline two\n");

        // Cursor inside fenced code block (line 7, blank line inside fence): entire fence stays lit.
        let r7 = compute_focus_dim_char_ranges(doc, 7);
        assert_eq!(r7.len(), 2);
        let active_fence: String = doc.chars().skip(r7[0].1).take(r7[1].0 - r7[0].1).collect();
        assert_eq!(active_fence, "```rust\nlet x = 1;\n\nlet y = 2;\n```\n");

        // Cursor on trailing blockquote (line 11): only text before blockquote is dimmed.
        let r11 = compute_focus_dim_char_ranges(doc, 11);
        assert_eq!(r11.len(), 1);
        assert_eq!(r11[0].0, 0);
        let active_quote: String = doc.chars().skip(r11[0].1).collect();
        assert_eq!(active_quote, "> Quote 1\n> Quote 2");

        // CRLF, standalone CR, and trailing newline parity with line_at_char_offset.
        let crlf = "Para 1\r\n\r\nPara 2\r\n";
        let r_crlf = compute_focus_dim_char_ranges(crlf, 2);
        assert_eq!(r_crlf.len(), 1);
        assert_eq!(r_crlf[0].0, 0);
        let active_crlf: String = crlf.chars().skip(r_crlf[0].1).collect();
        assert_eq!(active_crlf, "Para 2\r\n");

        let cr = "Line A\r\rLine B";
        let r_cr = compute_focus_dim_char_ranges(cr, 2);
        assert_eq!(r_cr.len(), 1);
        let active_cr: String = cr.chars().skip(r_cr[0].1).collect();
        assert_eq!(active_cr, "Line B");
    }

    #[test]
    fn goto_input_resolution_validates_bounds_and_formats_prompt() {
        assert_eq!(
            format_goto_prompt(4, 120),
            "Line number (1–120) — current: 4"
        );
        assert_eq!(format_goto_prompt(0, 0), "Line number (1–1) — current: 1");
        assert_eq!(resolve_goto_input("1", 50), Ok(1));
        assert_eq!(resolve_goto_input("  42  ", 50), Ok(42));
        assert_eq!(resolve_goto_input("50", 50), Ok(50));
        assert_eq!(resolve_goto_input("51", 50), Ok(50));
        assert_eq!(resolve_goto_input("9999", 50), Ok(50));
        assert!(resolve_goto_input("0", 50).is_err());
        assert!(resolve_goto_input("-3", 50).is_err());
        assert!(resolve_goto_input("abc", 50).is_err());
        assert!(resolve_goto_input("   ", 50).is_err());
    }

    #[test]
    fn focus_mode_state_toggles_and_theme_colors_are_distinct() {
        let mut st = FocusModeState::default();
        assert!(!st.focus_enabled && !st.typewriter_enabled);
        assert!(st.toggle_focus());
        assert!(!st.toggle_focus());
        assert!(st.toggle_typewriter());
        assert!(!st.toggle_typewriter());
        let (td, cd) = focus_dim_tag_and_color(ThemeMode::Dark);
        let (tl, cl) = focus_dim_tag_and_color(ThemeMode::Light);
        let (ts, cs) = focus_dim_tag_and_color(ThemeMode::System);
        let (tp, cp) = focus_dim_tag_and_color(ThemeMode::Paper);
        assert_eq!((tl, cl), (ts, cs));
        assert_ne!(td, tl);
        assert_ne!(tl, tp);
        assert_ne!(td, tp);
        assert_ne!(cd, cl);
        assert_ne!(cl, cp);
        assert_ne!(cd, cp);
    }

    #[test]
    fn issue_169_mode_switch_focus_restoration_guards() {
        use crate::linux::actions::startup_focus_uses_source;
        use notezero::core::settings::ReaderMode;

        // Restores focus only when an active tab exists and no modal overlay is open.
        assert!(should_restore_focus_on_mode_change(false, Some(0)));
        assert!(should_restore_focus_on_mode_change(false, Some(2)));
        assert!(!should_restore_focus_on_mode_change(false, None));
        assert!(!should_restore_focus_on_mode_change(true, Some(0)));
        assert!(!should_restore_focus_on_mode_change(true, None));

        // Split and Source route keyboard focus to Editor (`src_view`); Reader routes to `rdr_view`.
        assert!(startup_focus_uses_source(ReaderMode::Split));
        assert!(startup_focus_uses_source(ReaderMode::Source));
        assert!(!startup_focus_uses_source(ReaderMode::Reader));
    }
}
