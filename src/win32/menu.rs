//! Popup menus for the Fluent 2 Command Bar and keyboard accelerators.

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_ESCAPE, VK_F2, VK_F3, VK_F5, VK_F7, VK_F8, VK_F9, VK_LEFT, VK_OEM_COMMA,
    VK_OEM_MINUS, VK_OEM_PLUS, VK_RIGHT, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreateAcceleratorTableW, CreatePopupMenu, DestroyMenu,
    EnableMenuItem, TrackPopupMenuEx, ACCEL, FALT, FCONTROL, FSHIFT, FVIRTKEY, HACCEL, HMENU,
    MF_BYCOMMAND, MF_CHECKED, MF_ENABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, TPM_LEFTALIGN, TPM_LEFTBUTTON, TPM_TOPALIGN,
};

use crate::win32::command_bar::CommandMenu;
use crate::win32::{
    to_wide, IDM_BOOKMARK_CLEAR, IDM_BOOKMARK_COPY, IDM_BOOKMARK_CUT, IDM_BOOKMARK_DELETE,
    IDM_BOOKMARK_DELETE_UNBOOKMARKED, IDM_BOOKMARK_INVERT, IDM_BOOKMARK_NEXT, IDM_BOOKMARK_PREV,
    IDM_BOOKMARK_TOGGLE, IDM_EDIT_CASE_LOWER, IDM_EDIT_CASE_TITLE, IDM_EDIT_CASE_UPPER,
    IDM_EDIT_CLEAN_AI, IDM_EDIT_COMMAND_PALETTE, IDM_EDIT_COPY, IDM_EDIT_COPY_REDACTED,
    IDM_EDIT_COPY_RICH, IDM_EDIT_CUT, IDM_EDIT_DEDUPE_LINES, IDM_EDIT_DELETE,
    IDM_EDIT_DUPLICATE_LINE, IDM_EDIT_FIND, IDM_EDIT_FIND_IN_FILES, IDM_EDIT_FIND_NEXT,
    IDM_EDIT_FIND_PREV, IDM_EDIT_FONT, IDM_EDIT_FORMAT_JSON, IDM_EDIT_GOTO, IDM_EDIT_MD_BOLD,
    IDM_EDIT_MD_CODE, IDM_EDIT_MD_FORMAT_TABLE, IDM_EDIT_MD_INSERT_TABLE, IDM_EDIT_MD_ITALIC,
    IDM_EDIT_MD_TABLE_ALIGN, IDM_EDIT_MOVE_LINE_DOWN, IDM_EDIT_MOVE_LINE_UP, IDM_EDIT_PASTE,
    IDM_EDIT_PASTE_CLEAN, IDM_EDIT_READ_ONLY, IDM_EDIT_REDO, IDM_EDIT_REMOVE_EMPTY,
    IDM_EDIT_REPLACE, IDM_EDIT_SELECT_ALL, IDM_EDIT_SETTINGS, IDM_EDIT_SORT_ASC,
    IDM_EDIT_SORT_DESC, IDM_EDIT_SPELLCHECK, IDM_EDIT_TIME_DATE, IDM_EDIT_TOGGLE_SPELLCHECK,
    IDM_EDIT_TRIM_TRAILING, IDM_EDIT_UNDO, IDM_ENC_ANSI, IDM_ENC_UTF16_BE, IDM_ENC_UTF16_LE,
    IDM_ENC_UTF8, IDM_ENC_UTF8_BOM, IDM_EOL_CR, IDM_EOL_CRLF, IDM_EOL_LF, IDM_FILE_AUTO_SAVE,
    IDM_FILE_CLOSE_TAB, IDM_FILE_COMPARE_DISK, IDM_FILE_EXIT, IDM_FILE_EXPORT_HTML,
    IDM_FILE_EXPORT_PDF, IDM_FILE_NEW_TAB, IDM_FILE_NEW_WINDOW, IDM_FILE_OPEN,
    IDM_FILE_OPEN_WORKSPACE, IDM_FILE_PRINT, IDM_FILE_QUICK_OPEN, IDM_FILE_REOPEN_CLOSED,
    IDM_FILE_SAVE, IDM_FILE_SAVE_ALL, IDM_FILE_SAVE_AS, IDM_FILE_ZERO_PROMPT_SESSION,
    IDM_HELP_ABOUT, IDM_MACRO_LOAD, IDM_MACRO_PLAYBACK, IDM_MACRO_SAVE, IDM_MACRO_TOGGLE_RECORD,
    IDM_MC_ADD_ABOVE, IDM_MC_ADD_BELOW, IDM_MC_CLEAR, IDM_MC_COL_LEFT, IDM_MC_COL_RIGHT,
    IDM_MC_COPY_COLUMN, IDM_MC_PASTE_COLUMN, IDM_MC_SELECT_ALL_OCCURRENCES, IDM_VIEW_ACCENT_PRESET,
    IDM_VIEW_ACCENT_SYSTEM, IDM_VIEW_CLONE_OTHER_VIEW, IDM_VIEW_COMPARE_TABS, IDM_VIEW_DIFF_NEXT,
    IDM_VIEW_DIFF_PREV, IDM_VIEW_EXIT_COMPARE, IDM_VIEW_FOCUS_MODE, IDM_VIEW_FOLD_ALL,
    IDM_VIEW_FOLD_TOGGLE, IDM_VIEW_FOLLOW_TAIL, IDM_VIEW_LINE_NUMBERS, IDM_VIEW_MASK_SECRETS,
    IDM_VIEW_MODE_READER, IDM_VIEW_MODE_SOURCE, IDM_VIEW_MODE_SPLIT, IDM_VIEW_NEXT_TAB,
    IDM_VIEW_OUTLINE, IDM_VIEW_PREV_TAB, IDM_VIEW_STATUS_BAR, IDM_VIEW_SYNC_SCROLL,
    IDM_VIEW_THEME_DARK, IDM_VIEW_THEME_LIGHT, IDM_VIEW_THEME_PAPER, IDM_VIEW_THEME_SYSTEM,
    IDM_VIEW_TYPEWRITER_MODE, IDM_VIEW_UNFOLD_ALL, IDM_VIEW_WORD_WRAP, IDM_VIEW_WORKSPACE_TREE,
    IDM_VIEW_ZOOM_IN, IDM_VIEW_ZOOM_OUT, IDM_VIEW_ZOOM_RESET,
};
use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::settings::{AccentMode, ReaderMode, Settings, ThemeMode};

macro_rules! u16s {
    ($($x:expr),* $(,)?) => {
        &[$($x as u16),*]
    };
}

#[inline(never)]
fn add_item(menu: HMENU, id: usize, label: &str) {
    let w = to_wide(label);
    unsafe {
        AppendMenuW(menu, MF_STRING, id, w.as_ptr());
    }
}

#[inline(never)]
fn add_sep(menu: HMENU) {
    unsafe {
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    }
}

#[inline(never)]
fn populate_menu(menu: HMENU, ids: &[u16], labels: &str) {
    let mut lines = labels.split('\n');
    for &id in ids {
        if id == 0 {
            add_sep(menu);
        } else if let Some(lbl) = lines.next() {
            add_item(menu, id as usize, lbl);
        }
    }
}

#[inline(never)]
fn add_sub_spec(parent: HMENU, title: &str, ids: &[u16], labels: &str) {
    unsafe {
        let sub = CreatePopupMenu();
        populate_menu(sub, ids, labels);
        let w = to_wide(title);
        AppendMenuW(parent, MF_POPUP, sub as usize, w.as_ptr());
    }
}

#[inline(never)]
fn set_checks(menu: HMENU, pairs: &[(u16, bool)]) {
    unsafe {
        for &(id, checked) in pairs {
            CheckMenuItem(
                menu,
                id as u32,
                MF_BYCOMMAND | if checked { MF_CHECKED } else { MF_UNCHECKED },
            );
        }
    }
}

/// Owned set of native popup menus opened from the owner-drawn Fluent 2 Command Bar.
pub struct PopupMenus {
    pub file: HMENU,
    pub edit: HMENU,
    pub view: HMENU,
    pub encoding: HMENU,
    pub help: HMENU,
}

/// Active-tab flags synchronized into popup menu checkmarks & enabled states.
pub struct MenuTabState {
    pub enc: Encoding,
    pub eol: LineEnding,
    pub has_path: bool,
    pub follow_tail: bool,
    pub read_only: bool,
    pub has_closed_tabs: bool,
    pub focus_mode: bool,
    pub typewriter_mode: bool,
    pub macro_recording: bool,
}

impl PopupMenus {
    pub fn build() -> Self {
        unsafe {
            let file = CreatePopupMenu();
            populate_menu(
                file,
                u16s! {
                    IDM_FILE_NEW_TAB, IDM_FILE_NEW_WINDOW, IDM_FILE_OPEN, IDM_FILE_OPEN_WORKSPACE,
                    IDM_FILE_QUICK_OPEN, IDM_FILE_SAVE, IDM_FILE_SAVE_AS, IDM_FILE_SAVE_ALL,
                    IDM_FILE_AUTO_SAVE, IDM_FILE_ZERO_PROMPT_SESSION, 0, IDM_FILE_COMPARE_DISK,
                    IDM_FILE_EXPORT_HTML, IDM_FILE_EXPORT_PDF, IDM_FILE_PRINT, 0,
                    IDM_FILE_REOPEN_CLOSED, IDM_FILE_CLOSE_TAB, IDM_FILE_EXIT
                },
                concat!(
                    "New &tab\tCtrl+N\nNew &window\tCtrl+Shift+N\n&Open...\tCtrl+O\n",
                    "Open Folder as &Workspace...\n&Quick Open File...\tCtrl+Alt+O\n",
                    "&Save\tCtrl+S\nSave &as...\tCtrl+Shift+S\nSave a&ll\tCtrl+Alt+S\n",
                    "Auto-Sa&ve\n&Zero-Prompt Session Restore\nCompare with &Disk\n",
                    "&Export HTML...\tCtrl+E\nExport P&DF...\tCtrl+Alt+E\n",
                    "&Print / Save as PDF...\tCtrl+P\nReopen closed &tab\tCtrl+Shift+T\n",
                    "&Close tab\tCtrl+W\nE&xit",
                ),
            );

            let edit = CreatePopupMenu();
            populate_menu(
                edit,
                u16s! {
                    IDM_EDIT_UNDO, IDM_EDIT_REDO, 0, IDM_EDIT_CUT, IDM_EDIT_COPY,
                    IDM_EDIT_COPY_RICH, IDM_EDIT_COPY_REDACTED, IDM_EDIT_PASTE,
                    IDM_EDIT_PASTE_CLEAN, IDM_EDIT_CLEAN_AI, IDM_EDIT_FORMAT_JSON,
                    IDM_EDIT_DELETE, 0, IDM_EDIT_FIND, IDM_EDIT_FIND_IN_FILES,
                    IDM_EDIT_FIND_NEXT, IDM_EDIT_FIND_PREV, IDM_EDIT_REPLACE, IDM_EDIT_GOTO, 0,
                    IDM_EDIT_SELECT_ALL, IDM_EDIT_TIME_DATE, 0
                },
                concat!(
                    "&Undo\tCtrl+Z\n&Redo\tCtrl+Y\nCu&t\tCtrl+X\n&Copy\tCtrl+C\n",
                    "Copy &Rich Text\tCtrl+Shift+C\nCopy Redacted (Mask Secrets)\n",
                    "&Paste\tCtrl+V\nPaste &clean (LLM unescape)\tCtrl+Shift+V\n",
                    "Clean &AI Output\tCtrl+Shift+K\nPretty-Print &JSON\tCtrl+Shift+J\n",
                    "De&lete\tDel\n&Find...\tCtrl+F\nFind in F&iles...\tCtrl+Shift+F\n",
                    "Find &next\tF3\nFind &previous\tShift+F3\n&Replace...\tCtrl+H\n",
                    "&Go to...\tCtrl+G\nSelect &all\tCtrl+A\nTime/&Date\tF5",
                ),
            );
            add_sub_spec(
                edit,
                "&Line Operations",
                u16s! {
                    IDM_EDIT_DUPLICATE_LINE, IDM_EDIT_MOVE_LINE_UP, IDM_EDIT_MOVE_LINE_DOWN, 0,
                    IDM_EDIT_SORT_ASC, IDM_EDIT_SORT_DESC, IDM_EDIT_DEDUPE_LINES,
                    IDM_EDIT_REMOVE_EMPTY, IDM_EDIT_TRIM_TRAILING
                },
                concat!(
                    "Duplicate Line\tCtrl+D\nMove Line Up\tCtrl+Shift+Up\n",
                    "Move Line Down\tCtrl+Shift+Down\nSort Lines Ascending\n",
                    "Sort Lines Descending\nRemove Duplicate Lines\nRemove Empty Lines\n",
                    "Trim Trailing Whitespace",
                ),
            );
            add_sub_spec(
                edit,
                "Convert &Case",
                u16s! { IDM_EDIT_CASE_UPPER, IDM_EDIT_CASE_LOWER, IDM_EDIT_CASE_TITLE },
                "UPPERCASE\tCtrl+Shift+U\nlowercase\tCtrl+Shift+L\nTitle Case",
            );
            add_sub_spec(
                edit,
                "&Markdown Format",
                u16s! {
                    IDM_EDIT_MD_BOLD, IDM_EDIT_MD_ITALIC, IDM_EDIT_MD_CODE, 0,
                    IDM_EDIT_MD_INSERT_TABLE, IDM_EDIT_MD_FORMAT_TABLE, IDM_EDIT_MD_TABLE_ALIGN
                },
                concat!(
                    "Bold\tCtrl+B\nItalic\tCtrl+I\nInline Code\tCtrl+Shift+E\n",
                    "Insert Table\tCtrl+Alt+T\nFormat Table\tCtrl+Alt+G\n",
                    "Cycle Table Align\tCtrl+Alt+A",
                ),
            );
            add_sub_spec(
                edit,
                "&Bookmarks",
                u16s! {
                    IDM_BOOKMARK_TOGGLE, IDM_BOOKMARK_NEXT, IDM_BOOKMARK_PREV,
                    IDM_BOOKMARK_CLEAR, IDM_BOOKMARK_INVERT, 0, IDM_BOOKMARK_COPY,
                    IDM_BOOKMARK_CUT, IDM_BOOKMARK_DELETE, IDM_BOOKMARK_DELETE_UNBOOKMARKED
                },
                concat!(
                    "Toggle Bookmark\tCtrl+F2\nNext Bookmark\tF2\nPrevious Bookmark\tShift+F2\n",
                    "Clear All Bookmarks\nInvert Bookmarks\nCopy Bookmarked Lines\n",
                    "Cut Bookmarked Lines\nDelete Bookmarked Lines\nDelete Unbookmarked Lines",
                ),
            );
            add_sub_spec(
                edit,
                "&Macro",
                u16s! {
                    IDM_MACRO_TOGGLE_RECORD, IDM_MACRO_PLAYBACK, 0, IDM_MACRO_SAVE, IDM_MACRO_LOAD
                },
                concat!(
                    "Start/Stop Recording\tCtrl+Shift+R\nPlayback Macro\tCtrl+Alt+P\n",
                    "Save Macro (.nzmacro)...\nLoad Macro (.nzmacro)...",
                ),
            );
            add_sub_spec(
                edit,
                "Multi-&Cursor / Column",
                u16s! {
                    IDM_MC_ADD_BELOW, IDM_MC_ADD_ABOVE, IDM_MC_COL_RIGHT, IDM_MC_COL_LEFT, 0,
                    IDM_MC_SELECT_ALL_OCCURRENCES, 0,
                    IDM_MC_COPY_COLUMN, IDM_MC_PASTE_COLUMN, 0, IDM_MC_CLEAR
                },
                concat!(
                    "Add Caret Below\tAlt+Shift+Down\nAdd Caret Above\tAlt+Shift+Up\n",
                    "Extend Column Right\tAlt+Shift+Right\nExtend Column Left\tAlt+Shift+Left\n",
                    "Select All Occurrences\tAlt+F3\n",
                    "Copy Column Block\tAlt+Shift+C\nPaste Column Block\tAlt+Shift+V\n",
                    "Clear Multi-Cursor\tAlt+Shift+Esc",
                ),
            );
            populate_menu(
                edit,
                u16s! {
                    IDM_EDIT_SPELLCHECK, IDM_EDIT_TOGGLE_SPELLCHECK, IDM_EDIT_READ_ONLY, 0,
                    IDM_EDIT_FONT, IDM_EDIT_SETTINGS, 0, IDM_EDIT_COMMAND_PALETTE
                },
                concat!(
                    "Check &Spelling (OS)...\tF7\nOS Spellcheck Enabled\nRead-&Only\n",
                    "Fo&nt...\nSetti&ngs...\tCtrl+,\nCommand &Palette...\tCtrl+K",
                ),
            );

            let view = CreatePopupMenu();
            populate_menu(
                view,
                u16s! { IDM_VIEW_MODE_READER, IDM_VIEW_MODE_SPLIT, IDM_VIEW_MODE_SOURCE },
                "&Reader View\tCtrl+1\nS&plit View\tCtrl+2\n&Source View\tCtrl+3",
            );
            add_sub_spec(
                view,
                "C&ompare && Clone",
                u16s! {
                    IDM_VIEW_COMPARE_TABS, IDM_VIEW_CLONE_OTHER_VIEW, 0, IDM_VIEW_DIFF_NEXT,
                    IDM_VIEW_DIFF_PREV, 0, IDM_VIEW_EXIT_COMPARE
                },
                concat!(
                    "&Compare with Next Tab\tCtrl+Alt+D\nC&lone to Other View\tCtrl+Alt+C\n",
                    "&Next Difference\tAlt+F7\n&Previous Difference\tShift+Alt+F7\n",
                    "&Exit Compare / Clone\tCtrl+Alt+X",
                ),
            );
            populate_menu(
                view,
                u16s! {
                    IDM_VIEW_OUTLINE, IDM_VIEW_WORKSPACE_TREE, IDM_EDIT_COPY_RICH, 0,
                    IDM_VIEW_ZOOM_IN, IDM_VIEW_ZOOM_OUT, IDM_VIEW_ZOOM_RESET, 0,
                    IDM_VIEW_STATUS_BAR, IDM_VIEW_LINE_NUMBERS, IDM_VIEW_WORD_WRAP,
                    IDM_VIEW_SYNC_SCROLL, IDM_VIEW_FOCUS_MODE, IDM_VIEW_TYPEWRITER_MODE,
                    IDM_VIEW_FOLLOW_TAIL, IDM_VIEW_MASK_SECRETS, 0
                },
                concat!(
                    "Document &Outline\tCtrl+Shift+O\nWorkspace &Files\tCtrl+Shift+B\n",
                    "Copy &Rich Text\tCtrl+Shift+C\nZoom &in\tCtrl++\nZoom &out\tCtrl+-\n",
                    "&Restore default zoom\tCtrl+0\n&Status bar\n&Line Numbers\n",
                    "&Word wrap\tAlt+Z\nSync Split S&croll\nFoc&us Mode\tF8\n",
                    "T&ypewriter Mode\tF9\n&Follow File (Tail)\tCtrl+Alt+F\n",
                    "&Mask Detected Secrets",
                ),
            );
            add_sub_spec(
                view,
                "Code &Folding",
                u16s! { IDM_VIEW_FOLD_TOGGLE, IDM_VIEW_FOLD_ALL, IDM_VIEW_UNFOLD_ALL },
                "Toggle Fold\tCtrl+Alt+B\nFold All\tAlt+0\nUnfold All\tAlt+Shift+0",
            );
            add_sub_spec(
                view,
                "&Theme",
                u16s! {
                    IDM_VIEW_THEME_SYSTEM, IDM_VIEW_THEME_LIGHT, IDM_VIEW_THEME_DARK,
                    IDM_VIEW_THEME_PAPER, 0, IDM_VIEW_ACCENT_SYSTEM, IDM_VIEW_ACCENT_PRESET
                },
                concat!(
                    "&System\n&Light Mica\n&Dark Mica\nWarm &Paper\n",
                    "System DWM &Accent\n&Preset Accent",
                ),
            );

            let encoding = CreatePopupMenu();
            populate_menu(
                encoding,
                u16s! {
                    IDM_ENC_UTF8, IDM_ENC_UTF8_BOM, IDM_ENC_UTF16_LE, IDM_ENC_UTF16_BE,
                    IDM_ENC_ANSI, 0, IDM_EOL_CRLF, IDM_EOL_LF, IDM_EOL_CR
                },
                concat!(
                    "UTF-8\nUTF-8 with BOM\nUTF-16 LE\nUTF-16 BE\nANSI (Windows-1252)\n",
                    "Windows (CRLF)\nUnix (LF)\nMacintosh (CR)",
                ),
            );

            let help = CreatePopupMenu();
            add_item(help, IDM_HELP_ABOUT, "&About NoteZero");

            Self {
                file,
                edit,
                view,
                encoding,
                help,
            }
        }
    }

    pub fn for_command_menu(&self, which: CommandMenu) -> HMENU {
        match which {
            CommandMenu::File => self.file,
            CommandMenu::Edit => self.edit,
            CommandMenu::View => self.view,
            CommandMenu::Encoding => self.encoding,
            CommandMenu::Help => self.help,
        }
    }

    /// Synchronizes checkmarks across popup menus with current settings and active tab state.
    pub fn sync_checks(&self, settings: &Settings, tab: MenuTabState) {
        set_checks(
            self.file,
            &[
                (IDM_FILE_AUTO_SAVE as u16, settings.auto_save),
                (
                    IDM_FILE_ZERO_PROMPT_SESSION as u16,
                    settings.zero_prompt_session,
                ),
            ],
        );
        set_checks(
            self.edit,
            &[
                (
                    IDM_EDIT_TOGGLE_SPELLCHECK as u16,
                    settings.spellcheck_enabled,
                ),
                (IDM_EDIT_READ_ONLY as u16, tab.read_only),
                (IDM_MACRO_TOGGLE_RECORD as u16, tab.macro_recording),
            ],
        );
        unsafe {
            EnableMenuItem(
                self.file,
                IDM_FILE_COMPARE_DISK as u32,
                MF_BYCOMMAND | if tab.has_path { MF_ENABLED } else { MF_GRAYED },
            );
            EnableMenuItem(
                self.file,
                IDM_FILE_REOPEN_CLOSED as u32,
                MF_BYCOMMAND
                    | if tab.has_closed_tabs {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
            );
        }
        set_checks(
            self.view,
            &[
                (IDM_VIEW_STATUS_BAR as u16, settings.status_bar),
                (IDM_VIEW_LINE_NUMBERS as u16, settings.show_line_numbers),
                (IDM_VIEW_OUTLINE as u16, settings.show_outline),
                (IDM_VIEW_WORD_WRAP as u16, settings.word_wrap),
                (IDM_VIEW_SYNC_SCROLL as u16, settings.sync_scroll),
                (IDM_VIEW_FOCUS_MODE as u16, tab.focus_mode),
                (IDM_VIEW_TYPEWRITER_MODE as u16, tab.typewriter_mode),
                (IDM_VIEW_FOLLOW_TAIL as u16, tab.follow_tail),
                (IDM_VIEW_MASK_SECRETS as u16, settings.mask_secrets),
                (
                    IDM_VIEW_MODE_READER as u16,
                    settings.reader_mode == ReaderMode::Reader,
                ),
                (
                    IDM_VIEW_MODE_SPLIT as u16,
                    settings.reader_mode == ReaderMode::Split,
                ),
                (
                    IDM_VIEW_MODE_SOURCE as u16,
                    settings.reader_mode == ReaderMode::Source,
                ),
                (
                    IDM_VIEW_THEME_SYSTEM as u16,
                    settings.theme == ThemeMode::System,
                ),
                (
                    IDM_VIEW_THEME_LIGHT as u16,
                    settings.theme == ThemeMode::Light,
                ),
                (
                    IDM_VIEW_THEME_DARK as u16,
                    settings.theme == ThemeMode::Dark,
                ),
                (
                    IDM_VIEW_THEME_PAPER as u16,
                    settings.theme == ThemeMode::Paper,
                ),
                (
                    IDM_VIEW_ACCENT_SYSTEM as u16,
                    settings.accent_mode == AccentMode::System,
                ),
                (
                    IDM_VIEW_ACCENT_PRESET as u16,
                    settings.accent_mode == AccentMode::Preset,
                ),
            ],
        );
        set_checks(
            self.encoding,
            &[
                (IDM_ENC_UTF8 as u16, tab.enc == Encoding::Utf8),
                (IDM_ENC_UTF8_BOM as u16, tab.enc == Encoding::Utf8Bom),
                (IDM_ENC_UTF16_LE as u16, tab.enc == Encoding::Utf16Le),
                (IDM_ENC_UTF16_BE as u16, tab.enc == Encoding::Utf16Be),
                (IDM_ENC_ANSI as u16, tab.enc == Encoding::Ansi),
                (IDM_EOL_CRLF as u16, tab.eol == LineEnding::Crlf),
                (IDM_EOL_LF as u16, tab.eol == LineEnding::Lf),
                (IDM_EOL_CR as u16, tab.eol == LineEnding::Cr),
            ],
        );
    }
}

impl Drop for PopupMenus {
    fn drop(&mut self) {
        unsafe {
            for m in [self.file, self.edit, self.view, self.encoding, self.help] {
                if !m.is_null() {
                    DestroyMenu(m);
                }
            }
        }
    }
}

/// Opens a native Win32 popup menu anchored at screen coordinates `pt`.
pub fn show_popup_menu(hwnd: HWND, hmenu: HMENU, pt: POINT) {
    unsafe {
        TrackPopupMenuEx(
            hmenu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_LEFTBUTTON,
            pt.x,
            pt.y,
            hwnd,
            std::ptr::null(),
        );
    }
}

const fn mk_acc(f_virt: u8, key: u16, cmd: usize) -> ACCEL {
    ACCEL {
        fVirt: f_virt | FVIRTKEY,
        key,
        cmd: cmd as u16,
    }
}

/// Creates the Windows 11 Notepad keyboard accelerator table.
pub fn build_accelerators() -> HACCEL {
    const TABLE: &[ACCEL] = &[
        mk_acc(FCONTROL, b'N' as u16, IDM_FILE_NEW_TAB),
        mk_acc(FCONTROL, b'T' as u16, IDM_FILE_NEW_TAB),
        mk_acc(FCONTROL | FSHIFT, b'N' as u16, IDM_FILE_NEW_WINDOW),
        mk_acc(FCONTROL, b'O' as u16, IDM_FILE_OPEN),
        mk_acc(FCONTROL, b'S' as u16, IDM_FILE_SAVE),
        mk_acc(FCONTROL | FSHIFT, b'S' as u16, IDM_FILE_SAVE_AS),
        mk_acc(FCONTROL | FALT, b'S' as u16, IDM_FILE_SAVE_ALL),
        mk_acc(FCONTROL, b'E' as u16, IDM_FILE_EXPORT_HTML),
        mk_acc(FCONTROL | FALT, b'E' as u16, IDM_FILE_EXPORT_PDF),
        mk_acc(FCONTROL, b'P' as u16, IDM_FILE_PRINT),
        mk_acc(FCONTROL | FSHIFT, b'T' as u16, IDM_FILE_REOPEN_CLOSED),
        mk_acc(FCONTROL, b'W' as u16, IDM_FILE_CLOSE_TAB),
        mk_acc(FCONTROL, b'Z' as u16, IDM_EDIT_UNDO),
        mk_acc(FCONTROL, b'Y' as u16, IDM_EDIT_REDO),
        mk_acc(FCONTROL | FSHIFT, b'C' as u16, IDM_EDIT_COPY_RICH),
        mk_acc(FCONTROL | FSHIFT, b'V' as u16, IDM_EDIT_PASTE_CLEAN),
        mk_acc(FCONTROL | FSHIFT, b'K' as u16, IDM_EDIT_CLEAN_AI),
        mk_acc(FCONTROL | FSHIFT, b'J' as u16, IDM_EDIT_FORMAT_JSON),
        mk_acc(FCONTROL, b'D' as u16, IDM_EDIT_DUPLICATE_LINE),
        mk_acc(FCONTROL | FSHIFT, VK_UP, IDM_EDIT_MOVE_LINE_UP),
        mk_acc(FCONTROL | FSHIFT, VK_DOWN, IDM_EDIT_MOVE_LINE_DOWN),
        mk_acc(FCONTROL | FSHIFT, b'U' as u16, IDM_EDIT_CASE_UPPER),
        mk_acc(FCONTROL | FSHIFT, b'L' as u16, IDM_EDIT_CASE_LOWER),
        mk_acc(FCONTROL, b'B' as u16, IDM_EDIT_MD_BOLD),
        mk_acc(FCONTROL, b'I' as u16, IDM_EDIT_MD_ITALIC),
        mk_acc(FCONTROL | FSHIFT, b'E' as u16, IDM_EDIT_MD_CODE),
        mk_acc(FCONTROL | FALT, b'T' as u16, IDM_EDIT_MD_INSERT_TABLE),
        mk_acc(FCONTROL | FALT, b'G' as u16, IDM_EDIT_MD_FORMAT_TABLE),
        mk_acc(FCONTROL | FALT, b'A' as u16, IDM_EDIT_MD_TABLE_ALIGN),
        mk_acc(FCONTROL, b'K' as u16, IDM_EDIT_COMMAND_PALETTE),
        mk_acc(FCONTROL | FSHIFT, b'P' as u16, IDM_EDIT_COMMAND_PALETTE),
        mk_acc(FCONTROL | FSHIFT, b'F' as u16, IDM_EDIT_FIND_IN_FILES),
        mk_acc(FCONTROL | FALT, b'F' as u16, IDM_VIEW_FOLLOW_TAIL),
        mk_acc(FCONTROL, VK_F2, IDM_BOOKMARK_TOGGLE),
        mk_acc(0, VK_F2, IDM_BOOKMARK_NEXT),
        mk_acc(FSHIFT, VK_F2, IDM_BOOKMARK_PREV),
        mk_acc(0, VK_F8, IDM_VIEW_FOCUS_MODE),
        mk_acc(0, VK_F9, IDM_VIEW_TYPEWRITER_MODE),
        mk_acc(FCONTROL | FSHIFT, b'R' as u16, IDM_MACRO_TOGGLE_RECORD),
        mk_acc(FCONTROL | FALT, b'P' as u16, IDM_MACRO_PLAYBACK),
        mk_acc(FCONTROL | FALT, b'D' as u16, IDM_VIEW_COMPARE_TABS),
        mk_acc(FCONTROL | FALT, b'C' as u16, IDM_VIEW_CLONE_OTHER_VIEW),
        mk_acc(FCONTROL | FALT, b'X' as u16, IDM_VIEW_EXIT_COMPARE),
        mk_acc(FALT, VK_F7, IDM_VIEW_DIFF_NEXT),
        mk_acc(FSHIFT | FALT, VK_F7, IDM_VIEW_DIFF_PREV),
        mk_acc(FALT | FSHIFT, VK_DOWN, IDM_MC_ADD_BELOW),
        mk_acc(FALT | FSHIFT, VK_UP, IDM_MC_ADD_ABOVE),
        mk_acc(FALT | FSHIFT, VK_RIGHT, IDM_MC_COL_RIGHT),
        mk_acc(FALT | FSHIFT, VK_LEFT, IDM_MC_COL_LEFT),
        mk_acc(FALT | FSHIFT, b'C' as u16, IDM_MC_COPY_COLUMN),
        mk_acc(FALT | FSHIFT, b'V' as u16, IDM_MC_PASTE_COLUMN),
        mk_acc(FALT, VK_F3, IDM_MC_SELECT_ALL_OCCURRENCES),
        mk_acc(FALT | FSHIFT, VK_ESCAPE, IDM_MC_CLEAR),
        mk_acc(FCONTROL, b'F' as u16, IDM_EDIT_FIND),
        mk_acc(0, VK_F3, IDM_EDIT_FIND_NEXT),
        mk_acc(FSHIFT, VK_F3, IDM_EDIT_FIND_PREV),
        mk_acc(FCONTROL, b'H' as u16, IDM_EDIT_REPLACE),
        mk_acc(FCONTROL, b'G' as u16, IDM_EDIT_GOTO),
        mk_acc(FCONTROL, b'A' as u16, IDM_EDIT_SELECT_ALL),
        mk_acc(0, VK_F5, IDM_EDIT_TIME_DATE),
        mk_acc(FALT, b'Z' as u16, IDM_VIEW_WORD_WRAP),
        mk_acc(FCONTROL, VK_OEM_PLUS, IDM_VIEW_ZOOM_IN),
        mk_acc(FCONTROL, VK_OEM_MINUS, IDM_VIEW_ZOOM_OUT),
        mk_acc(FCONTROL, b'0' as u16, IDM_VIEW_ZOOM_RESET),
        mk_acc(FCONTROL, VK_OEM_COMMA, IDM_EDIT_SETTINGS),
        mk_acc(FCONTROL, b'1' as u16, IDM_VIEW_MODE_READER),
        mk_acc(FCONTROL, b'2' as u16, IDM_VIEW_MODE_SPLIT),
        mk_acc(FCONTROL, b'3' as u16, IDM_VIEW_MODE_SOURCE),
        mk_acc(FCONTROL | FSHIFT, b'M' as u16, IDM_VIEW_MODE_READER),
        mk_acc(FCONTROL | FSHIFT, b'O' as u16, IDM_VIEW_OUTLINE),
        mk_acc(FCONTROL | FSHIFT, b'B' as u16, IDM_VIEW_WORKSPACE_TREE),
        mk_acc(FCONTROL | FALT, b'O' as u16, IDM_FILE_QUICK_OPEN),
        mk_acc(0, VK_F7, IDM_EDIT_SPELLCHECK),
        mk_acc(FCONTROL | FALT, b'B' as u16, IDM_VIEW_FOLD_TOGGLE),
        mk_acc(FALT, b'0' as u16, IDM_VIEW_FOLD_ALL),
        mk_acc(FALT | FSHIFT, b'0' as u16, IDM_VIEW_UNFOLD_ALL),
        mk_acc(FCONTROL, VK_TAB, IDM_VIEW_NEXT_TAB),
        mk_acc(FCONTROL | FSHIFT, VK_TAB, IDM_VIEW_PREV_TAB),
    ];
    unsafe { CreateAcceleratorTableW(TABLE.as_ptr(), TABLE.len() as i32) }
}
