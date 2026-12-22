//! Popup menus for the Fluent 2 Command Bar and keyboard accelerators.

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_ESCAPE, VK_F2, VK_F3, VK_F5, VK_F7, VK_F8, VK_F9, VK_OEM_COMMA, VK_OEM_MINUS,
    VK_OEM_PLUS, VK_TAB, VK_UP,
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
    IDM_FILE_NEW_TAB, IDM_FILE_NEW_WINDOW, IDM_FILE_OPEN, IDM_FILE_OPEN_WORKSPACE, IDM_FILE_PRINT,
    IDM_FILE_QUICK_OPEN, IDM_FILE_REOPEN_CLOSED, IDM_FILE_SAVE, IDM_FILE_SAVE_ALL,
    IDM_FILE_SAVE_AS, IDM_FILE_ZERO_PROMPT_SESSION, IDM_HELP_ABOUT, IDM_MACRO_LOAD,
    IDM_MACRO_PLAYBACK, IDM_MACRO_SAVE, IDM_MACRO_TOGGLE_RECORD, IDM_MC_ADD_ABOVE,
    IDM_MC_ADD_BELOW, IDM_MC_CLEAR, IDM_MC_COPY_COLUMN, IDM_MC_PASTE_COLUMN,
    IDM_VIEW_ACCENT_PRESET, IDM_VIEW_ACCENT_SYSTEM, IDM_VIEW_CLONE_OTHER_VIEW,
    IDM_VIEW_COMPARE_TABS, IDM_VIEW_DIFF_NEXT, IDM_VIEW_DIFF_PREV, IDM_VIEW_EXIT_COMPARE,
    IDM_VIEW_FOCUS_MODE, IDM_VIEW_FOLLOW_TAIL, IDM_VIEW_LINE_NUMBERS, IDM_VIEW_MASK_SECRETS,
    IDM_VIEW_MODE_READER, IDM_VIEW_MODE_SOURCE, IDM_VIEW_MODE_SPLIT, IDM_VIEW_NEXT_TAB,
    IDM_VIEW_OUTLINE, IDM_VIEW_PREV_TAB, IDM_VIEW_STATUS_BAR, IDM_VIEW_SYNC_SCROLL,
    IDM_VIEW_THEME_DARK, IDM_VIEW_THEME_LIGHT, IDM_VIEW_THEME_PAPER, IDM_VIEW_THEME_SYSTEM,
    IDM_VIEW_TYPEWRITER_MODE, IDM_VIEW_WORD_WRAP, IDM_VIEW_WORKSPACE_TREE, IDM_VIEW_ZOOM_IN,
    IDM_VIEW_ZOOM_OUT, IDM_VIEW_ZOOM_RESET,
};
use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::settings::{AccentMode, ReaderMode, Settings, ThemeMode};

fn add_item(menu: HMENU, id: usize, label: &str) {
    let w = to_wide(label);
    unsafe {
        AppendMenuW(menu, MF_STRING, id, w.as_ptr());
    }
}

fn add_sep(menu: HMENU) {
    unsafe {
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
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
            add_item(file, IDM_FILE_NEW_TAB, "New &tab\tCtrl+N");
            add_item(file, IDM_FILE_NEW_WINDOW, "New &window\tCtrl+Shift+N");
            add_item(file, IDM_FILE_OPEN, "&Open...\tCtrl+O");
            add_item(
                file,
                IDM_FILE_OPEN_WORKSPACE,
                "Open Folder as &Workspace...",
            );
            add_item(file, IDM_FILE_QUICK_OPEN, "&Quick Open File...\tCtrl+Alt+O");
            add_item(file, IDM_FILE_SAVE, "&Save\tCtrl+S");
            add_item(file, IDM_FILE_SAVE_AS, "Save &as...\tCtrl+Shift+S");
            add_item(file, IDM_FILE_SAVE_ALL, "Save a&ll\tCtrl+Alt+S");
            add_item(file, IDM_FILE_AUTO_SAVE, "Auto-Sa&ve");
            add_item(
                file,
                IDM_FILE_ZERO_PROMPT_SESSION,
                "&Zero-Prompt Session Restore",
            );
            add_sep(file);
            add_item(file, IDM_FILE_COMPARE_DISK, "Compare with &Disk");
            add_item(file, IDM_FILE_EXPORT_HTML, "&Export HTML...\tCtrl+E");
            add_item(file, IDM_FILE_PRINT, "&Print / Save as PDF...\tCtrl+P");
            add_sep(file);
            add_item(
                file,
                IDM_FILE_REOPEN_CLOSED,
                "Reopen closed &tab\tCtrl+Shift+T",
            );
            add_item(file, IDM_FILE_CLOSE_TAB, "&Close tab\tCtrl+W");
            add_item(file, IDM_FILE_EXIT, "E&xit");

            let edit = CreatePopupMenu();
            add_item(edit, IDM_EDIT_UNDO, "&Undo\tCtrl+Z");
            add_item(edit, IDM_EDIT_REDO, "&Redo\tCtrl+Y");
            add_sep(edit);
            add_item(edit, IDM_EDIT_CUT, "Cu&t\tCtrl+X");
            add_item(edit, IDM_EDIT_COPY, "&Copy\tCtrl+C");
            add_item(edit, IDM_EDIT_COPY_RICH, "Copy &Rich Text\tCtrl+Shift+C");
            add_item(edit, IDM_EDIT_COPY_REDACTED, "Copy Redacted (Mask Secrets)");
            add_item(edit, IDM_EDIT_PASTE, "&Paste\tCtrl+V");
            add_item(
                edit,
                IDM_EDIT_PASTE_CLEAN,
                "Paste &clean (LLM unescape)\tCtrl+Shift+V",
            );
            add_item(edit, IDM_EDIT_CLEAN_AI, "Clean &AI Output\tCtrl+Shift+K");
            add_item(
                edit,
                IDM_EDIT_FORMAT_JSON,
                "Pretty-Print &JSON\tCtrl+Shift+J",
            );
            add_item(edit, IDM_EDIT_DELETE, "De&lete\tDel");
            add_sep(edit);
            add_item(edit, IDM_EDIT_FIND, "&Find...\tCtrl+F");
            add_item(
                edit,
                IDM_EDIT_FIND_IN_FILES,
                "Find in F&iles...\tCtrl+Shift+F",
            );
            add_item(edit, IDM_EDIT_FIND_NEXT, "Find &next\tF3");
            add_item(edit, IDM_EDIT_FIND_PREV, "Find &previous\tShift+F3");
            add_item(edit, IDM_EDIT_REPLACE, "&Replace...\tCtrl+H");
            add_item(edit, IDM_EDIT_GOTO, "&Go to...\tCtrl+G");
            add_sep(edit);
            add_item(edit, IDM_EDIT_SELECT_ALL, "Select &all\tCtrl+A");
            add_item(edit, IDM_EDIT_TIME_DATE, "Time/&Date\tF5");
            add_sep(edit);
            let add_sub = |title: &str, items: &[(usize, &str)]| {
                let sub = CreatePopupMenu();
                for &(id, lbl) in items {
                    if id == 0 {
                        add_sep(sub);
                    } else {
                        add_item(sub, id, lbl);
                    }
                }
                let w = to_wide(title);
                AppendMenuW(edit, MF_POPUP, sub as usize, w.as_ptr());
            };
            add_sub(
                "&Line Operations",
                &[
                    (IDM_EDIT_DUPLICATE_LINE, "Duplicate Line\tCtrl+D"),
                    (IDM_EDIT_MOVE_LINE_UP, "Move Line Up\tCtrl+Shift+Up"),
                    (IDM_EDIT_MOVE_LINE_DOWN, "Move Line Down\tCtrl+Shift+Down"),
                    (0, ""),
                    (IDM_EDIT_SORT_ASC, "Sort Lines Ascending"),
                    (IDM_EDIT_SORT_DESC, "Sort Lines Descending"),
                    (IDM_EDIT_DEDUPE_LINES, "Remove Duplicate Lines"),
                    (IDM_EDIT_REMOVE_EMPTY, "Remove Empty Lines"),
                    (IDM_EDIT_TRIM_TRAILING, "Trim Trailing Whitespace"),
                ],
            );
            add_sub(
                "Convert &Case",
                &[
                    (IDM_EDIT_CASE_UPPER, "UPPERCASE\tCtrl+Shift+U"),
                    (IDM_EDIT_CASE_LOWER, "lowercase\tCtrl+Shift+L"),
                    (IDM_EDIT_CASE_TITLE, "Title Case"),
                ],
            );
            add_sub(
                "&Markdown Format",
                &[
                    (IDM_EDIT_MD_BOLD, "Bold\tCtrl+B"),
                    (IDM_EDIT_MD_ITALIC, "Italic\tCtrl+I"),
                    (IDM_EDIT_MD_CODE, "Inline Code\tCtrl+Shift+E"),
                    (0, ""),
                    (IDM_EDIT_MD_INSERT_TABLE, "Insert Table\tCtrl+Alt+T"),
                    (IDM_EDIT_MD_FORMAT_TABLE, "Format Table\tCtrl+Alt+G"),
                    (IDM_EDIT_MD_TABLE_ALIGN, "Cycle Table Align\tCtrl+Alt+A"),
                ],
            );
            add_sub(
                "&Bookmarks",
                &[
                    (IDM_BOOKMARK_TOGGLE, "Toggle Bookmark\tCtrl+F2"),
                    (IDM_BOOKMARK_NEXT, "Next Bookmark\tF2"),
                    (IDM_BOOKMARK_PREV, "Previous Bookmark\tShift+F2"),
                    (IDM_BOOKMARK_CLEAR, "Clear All Bookmarks"),
                    (IDM_BOOKMARK_INVERT, "Invert Bookmarks"),
                    (0, ""),
                    (IDM_BOOKMARK_COPY, "Copy Bookmarked Lines"),
                    (IDM_BOOKMARK_CUT, "Cut Bookmarked Lines"),
                    (IDM_BOOKMARK_DELETE, "Delete Bookmarked Lines"),
                    (
                        IDM_BOOKMARK_DELETE_UNBOOKMARKED,
                        "Delete Unbookmarked Lines",
                    ),
                ],
            );
            add_sub(
                "&Macro",
                &[
                    (
                        IDM_MACRO_TOGGLE_RECORD,
                        "Start/Stop Recording\tCtrl+Shift+R",
                    ),
                    (IDM_MACRO_PLAYBACK, "Playback Macro\tCtrl+Alt+P"),
                    (0, ""),
                    (IDM_MACRO_SAVE, "Save Macro (.nzmacro)..."),
                    (IDM_MACRO_LOAD, "Load Macro (.nzmacro)..."),
                ],
            );
            add_sub(
                "Multi-&Cursor / Column",
                &[
                    (IDM_MC_ADD_BELOW, "Add Caret Below\tAlt+Shift+Down"),
                    (IDM_MC_ADD_ABOVE, "Add Caret Above\tAlt+Shift+Up"),
                    (0, ""),
                    (IDM_MC_COPY_COLUMN, "Copy Column Block\tAlt+Shift+C"),
                    (IDM_MC_PASTE_COLUMN, "Paste Column Block\tAlt+Shift+V"),
                    (0, ""),
                    (IDM_MC_CLEAR, "Clear Multi-Cursor\tAlt+Shift+Esc"),
                ],
            );
            add_item(edit, IDM_EDIT_SPELLCHECK, "Check &Spelling (OS)...\tF7");
            add_item(edit, IDM_EDIT_TOGGLE_SPELLCHECK, "OS Spellcheck Enabled");
            add_item(edit, IDM_EDIT_READ_ONLY, "Read-&Only");
            add_sep(edit);
            add_item(edit, IDM_EDIT_FONT, "Fo&nt...");
            add_item(edit, IDM_EDIT_SETTINGS, "Setti&ngs...\tCtrl+,");
            add_sep(edit);
            add_item(
                edit,
                IDM_EDIT_COMMAND_PALETTE,
                "Command &Palette...\tCtrl+K",
            );

            let view = CreatePopupMenu();
            add_item(view, IDM_VIEW_MODE_READER, "&Reader View\tCtrl+1");
            add_item(view, IDM_VIEW_MODE_SPLIT, "S&plit View\tCtrl+2");
            add_item(view, IDM_VIEW_MODE_SOURCE, "&Source View\tCtrl+3");
            let cmp_sub = CreatePopupMenu();
            add_item(
                cmp_sub,
                IDM_VIEW_COMPARE_TABS,
                "&Compare with Next Tab\tCtrl+Alt+D",
            );
            add_item(
                cmp_sub,
                IDM_VIEW_CLONE_OTHER_VIEW,
                "C&lone to Other View\tCtrl+Alt+C",
            );
            add_sep(cmp_sub);
            add_item(cmp_sub, IDM_VIEW_DIFF_NEXT, "&Next Difference\tAlt+F7");
            add_item(
                cmp_sub,
                IDM_VIEW_DIFF_PREV,
                "&Previous Difference\tShift+Alt+F7",
            );
            add_sep(cmp_sub);
            add_item(
                cmp_sub,
                IDM_VIEW_EXIT_COMPARE,
                "&Exit Compare / Clone\tCtrl+Alt+X",
            );
            let cmp_lbl = to_wide("C&ompare && Clone");
            AppendMenuW(view, MF_POPUP, cmp_sub as usize, cmp_lbl.as_ptr());
            add_item(view, IDM_VIEW_OUTLINE, "Document &Outline\tCtrl+Shift+O");
            add_item(
                view,
                IDM_VIEW_WORKSPACE_TREE,
                "Workspace &Files\tCtrl+Shift+B",
            );
            add_item(view, IDM_EDIT_COPY_RICH, "Copy &Rich Text\tCtrl+Shift+C");
            add_sep(view);
            add_item(view, IDM_VIEW_ZOOM_IN, "Zoom &in\tCtrl++");
            add_item(view, IDM_VIEW_ZOOM_OUT, "Zoom &out\tCtrl+-");
            add_item(view, IDM_VIEW_ZOOM_RESET, "&Restore default zoom\tCtrl+0");
            add_sep(view);
            add_item(view, IDM_VIEW_STATUS_BAR, "&Status bar");
            add_item(view, IDM_VIEW_LINE_NUMBERS, "&Line Numbers");
            add_item(view, IDM_VIEW_WORD_WRAP, "&Word wrap\tAlt+Z");
            add_item(view, IDM_VIEW_SYNC_SCROLL, "Sync Split S&croll");
            add_item(view, IDM_VIEW_FOCUS_MODE, "Foc&us Mode\tF8");
            add_item(view, IDM_VIEW_TYPEWRITER_MODE, "T&ypewriter Mode\tF9");
            add_item(
                view,
                IDM_VIEW_FOLLOW_TAIL,
                "&Follow File (Tail)\tCtrl+Alt+F",
            );
            add_item(view, IDM_VIEW_MASK_SECRETS, "&Mask Detected Secrets");
            add_sep(view);

            let theme_sub = CreatePopupMenu();
            add_item(theme_sub, IDM_VIEW_THEME_SYSTEM, "&System");
            add_item(theme_sub, IDM_VIEW_THEME_LIGHT, "&Light Mica");
            add_item(theme_sub, IDM_VIEW_THEME_DARK, "&Dark Mica");
            add_item(theme_sub, IDM_VIEW_THEME_PAPER, "Warm &Paper");
            add_sep(theme_sub);
            add_item(theme_sub, IDM_VIEW_ACCENT_SYSTEM, "System DWM &Accent");
            add_item(theme_sub, IDM_VIEW_ACCENT_PRESET, "&Preset Accent");
            let theme_lbl = to_wide("&Theme");
            AppendMenuW(view, MF_POPUP, theme_sub as usize, theme_lbl.as_ptr());

            let encoding = CreatePopupMenu();
            add_item(encoding, IDM_ENC_UTF8, "UTF-8");
            add_item(encoding, IDM_ENC_UTF8_BOM, "UTF-8 with BOM");
            add_item(encoding, IDM_ENC_UTF16_LE, "UTF-16 LE");
            add_item(encoding, IDM_ENC_UTF16_BE, "UTF-16 BE");
            add_item(encoding, IDM_ENC_ANSI, "ANSI (Windows-1252)");
            add_sep(encoding);
            add_item(encoding, IDM_EOL_CRLF, "Windows (CRLF)");
            add_item(encoding, IDM_EOL_LF, "Unix (LF)");
            add_item(encoding, IDM_EOL_CR, "Macintosh (CR)");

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
        let set = |menu: HMENU, id: usize, checked: bool| unsafe {
            CheckMenuItem(
                menu,
                id as u32,
                MF_BYCOMMAND | if checked { MF_CHECKED } else { MF_UNCHECKED },
            );
        };
        set(self.file, IDM_FILE_AUTO_SAVE, settings.auto_save);
        set(
            self.file,
            IDM_FILE_ZERO_PROMPT_SESSION,
            settings.zero_prompt_session,
        );
        set(
            self.edit,
            IDM_EDIT_TOGGLE_SPELLCHECK,
            settings.spellcheck_enabled,
        );
        set(self.edit, IDM_EDIT_READ_ONLY, tab.read_only);
        set(self.edit, IDM_MACRO_TOGGLE_RECORD, tab.macro_recording);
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
        set(self.view, IDM_VIEW_STATUS_BAR, settings.status_bar);
        set(self.view, IDM_VIEW_LINE_NUMBERS, settings.show_line_numbers);
        set(self.view, IDM_VIEW_OUTLINE, settings.show_outline);
        set(self.view, IDM_VIEW_WORD_WRAP, settings.word_wrap);
        set(self.view, IDM_VIEW_SYNC_SCROLL, settings.sync_scroll);
        set(self.view, IDM_VIEW_FOCUS_MODE, tab.focus_mode);
        set(self.view, IDM_VIEW_TYPEWRITER_MODE, tab.typewriter_mode);
        set(self.view, IDM_VIEW_FOLLOW_TAIL, tab.follow_tail);
        set(self.view, IDM_VIEW_MASK_SECRETS, settings.mask_secrets);
        set(
            self.view,
            IDM_VIEW_MODE_READER,
            settings.reader_mode == ReaderMode::Reader,
        );
        set(
            self.view,
            IDM_VIEW_MODE_SPLIT,
            settings.reader_mode == ReaderMode::Split,
        );
        set(
            self.view,
            IDM_VIEW_MODE_SOURCE,
            settings.reader_mode == ReaderMode::Source,
        );
        set(
            self.view,
            IDM_VIEW_THEME_SYSTEM,
            settings.theme == ThemeMode::System,
        );
        set(
            self.view,
            IDM_VIEW_THEME_LIGHT,
            settings.theme == ThemeMode::Light,
        );
        set(
            self.view,
            IDM_VIEW_THEME_DARK,
            settings.theme == ThemeMode::Dark,
        );
        set(
            self.view,
            IDM_VIEW_THEME_PAPER,
            settings.theme == ThemeMode::Paper,
        );
        set(
            self.view,
            IDM_VIEW_ACCENT_SYSTEM,
            settings.accent_mode == AccentMode::System,
        );
        set(
            self.view,
            IDM_VIEW_ACCENT_PRESET,
            settings.accent_mode == AccentMode::Preset,
        );
        set(self.encoding, IDM_ENC_UTF8, tab.enc == Encoding::Utf8);
        set(
            self.encoding,
            IDM_ENC_UTF8_BOM,
            tab.enc == Encoding::Utf8Bom,
        );
        set(
            self.encoding,
            IDM_ENC_UTF16_LE,
            tab.enc == Encoding::Utf16Le,
        );
        set(
            self.encoding,
            IDM_ENC_UTF16_BE,
            tab.enc == Encoding::Utf16Be,
        );
        set(self.encoding, IDM_ENC_ANSI, tab.enc == Encoding::Ansi);
        set(self.encoding, IDM_EOL_CRLF, tab.eol == LineEnding::Crlf);
        set(self.encoding, IDM_EOL_LF, tab.eol == LineEnding::Lf);
        set(self.encoding, IDM_EOL_CR, tab.eol == LineEnding::Cr);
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

/// Creates the Windows 11 Notepad keyboard accelerator table.
pub fn build_accelerators() -> HACCEL {
    let mk = |f_virt: u8, key: u16, cmd: usize| ACCEL {
        fVirt: f_virt | FVIRTKEY,
        key,
        cmd: cmd as u16,
    };
    let table = [
        mk(FCONTROL, b'N' as u16, IDM_FILE_NEW_TAB),
        mk(FCONTROL, b'T' as u16, IDM_FILE_NEW_TAB),
        mk(FCONTROL | FSHIFT, b'N' as u16, IDM_FILE_NEW_WINDOW),
        mk(FCONTROL, b'O' as u16, IDM_FILE_OPEN),
        mk(FCONTROL, b'S' as u16, IDM_FILE_SAVE),
        mk(FCONTROL | FSHIFT, b'S' as u16, IDM_FILE_SAVE_AS),
        mk(FCONTROL | FALT, b'S' as u16, IDM_FILE_SAVE_ALL),
        mk(FCONTROL, b'E' as u16, IDM_FILE_EXPORT_HTML),
        mk(FCONTROL, b'P' as u16, IDM_FILE_PRINT),
        mk(FCONTROL | FSHIFT, b'T' as u16, IDM_FILE_REOPEN_CLOSED),
        mk(FCONTROL, b'W' as u16, IDM_FILE_CLOSE_TAB),
        mk(FCONTROL, b'Z' as u16, IDM_EDIT_UNDO),
        mk(FCONTROL, b'Y' as u16, IDM_EDIT_REDO),
        mk(FCONTROL | FSHIFT, b'C' as u16, IDM_EDIT_COPY_RICH),
        mk(FCONTROL | FSHIFT, b'V' as u16, IDM_EDIT_PASTE_CLEAN),
        mk(FCONTROL | FSHIFT, b'K' as u16, IDM_EDIT_CLEAN_AI),
        mk(FCONTROL | FSHIFT, b'J' as u16, IDM_EDIT_FORMAT_JSON),
        mk(FCONTROL, b'D' as u16, IDM_EDIT_DUPLICATE_LINE),
        mk(FCONTROL | FSHIFT, VK_UP, IDM_EDIT_MOVE_LINE_UP),
        mk(FCONTROL | FSHIFT, VK_DOWN, IDM_EDIT_MOVE_LINE_DOWN),
        mk(FCONTROL | FSHIFT, b'U' as u16, IDM_EDIT_CASE_UPPER),
        mk(FCONTROL | FSHIFT, b'L' as u16, IDM_EDIT_CASE_LOWER),
        mk(FCONTROL, b'B' as u16, IDM_EDIT_MD_BOLD),
        mk(FCONTROL, b'I' as u16, IDM_EDIT_MD_ITALIC),
        mk(FCONTROL | FSHIFT, b'E' as u16, IDM_EDIT_MD_CODE),
        mk(FCONTROL | FALT, b'T' as u16, IDM_EDIT_MD_INSERT_TABLE),
        mk(FCONTROL | FALT, b'G' as u16, IDM_EDIT_MD_FORMAT_TABLE),
        mk(FCONTROL | FALT, b'A' as u16, IDM_EDIT_MD_TABLE_ALIGN),
        mk(FCONTROL, b'K' as u16, IDM_EDIT_COMMAND_PALETTE),
        mk(FCONTROL | FSHIFT, b'P' as u16, IDM_EDIT_COMMAND_PALETTE),
        mk(FCONTROL | FSHIFT, b'F' as u16, IDM_EDIT_FIND_IN_FILES),
        mk(FCONTROL | FALT, b'F' as u16, IDM_VIEW_FOLLOW_TAIL),
        mk(FCONTROL, VK_F2, IDM_BOOKMARK_TOGGLE),
        mk(0, VK_F2, IDM_BOOKMARK_NEXT),
        mk(FSHIFT, VK_F2, IDM_BOOKMARK_PREV),
        mk(0, VK_F8, IDM_VIEW_FOCUS_MODE),
        mk(0, VK_F9, IDM_VIEW_TYPEWRITER_MODE),
        mk(FCONTROL | FSHIFT, b'R' as u16, IDM_MACRO_TOGGLE_RECORD),
        mk(FCONTROL | FALT, b'P' as u16, IDM_MACRO_PLAYBACK),
        mk(FCONTROL | FALT, b'D' as u16, IDM_VIEW_COMPARE_TABS),
        mk(FCONTROL | FALT, b'C' as u16, IDM_VIEW_CLONE_OTHER_VIEW),
        mk(FCONTROL | FALT, b'X' as u16, IDM_VIEW_EXIT_COMPARE),
        mk(FALT, VK_F7, IDM_VIEW_DIFF_NEXT),
        mk(FSHIFT | FALT, VK_F7, IDM_VIEW_DIFF_PREV),
        mk(FALT | FSHIFT, VK_DOWN, IDM_MC_ADD_BELOW),
        mk(FALT | FSHIFT, VK_UP, IDM_MC_ADD_ABOVE),
        mk(FALT | FSHIFT, b'C' as u16, IDM_MC_COPY_COLUMN),
        mk(FALT | FSHIFT, b'V' as u16, IDM_MC_PASTE_COLUMN),
        mk(FALT | FSHIFT, VK_ESCAPE, IDM_MC_CLEAR),
        mk(FCONTROL, b'F' as u16, IDM_EDIT_FIND),
        mk(0, VK_F3, IDM_EDIT_FIND_NEXT),
        mk(FSHIFT, VK_F3, IDM_EDIT_FIND_PREV),
        mk(FCONTROL, b'H' as u16, IDM_EDIT_REPLACE),
        mk(FCONTROL, b'G' as u16, IDM_EDIT_GOTO),
        mk(FCONTROL, b'A' as u16, IDM_EDIT_SELECT_ALL),
        mk(0, VK_F5, IDM_EDIT_TIME_DATE),
        mk(FALT, b'Z' as u16, IDM_VIEW_WORD_WRAP),
        mk(FCONTROL, VK_OEM_PLUS, IDM_VIEW_ZOOM_IN),
        mk(FCONTROL, VK_OEM_MINUS, IDM_VIEW_ZOOM_OUT),
        mk(FCONTROL, b'0' as u16, IDM_VIEW_ZOOM_RESET),
        mk(FCONTROL, VK_OEM_COMMA, IDM_EDIT_SETTINGS),
        mk(FCONTROL, b'1' as u16, IDM_VIEW_MODE_READER),
        mk(FCONTROL, b'2' as u16, IDM_VIEW_MODE_SPLIT),
        mk(FCONTROL, b'3' as u16, IDM_VIEW_MODE_SOURCE),
        mk(FCONTROL | FSHIFT, b'M' as u16, IDM_VIEW_MODE_READER),
        mk(FCONTROL | FSHIFT, b'O' as u16, IDM_VIEW_OUTLINE),
        mk(FCONTROL | FSHIFT, b'B' as u16, IDM_VIEW_WORKSPACE_TREE),
        mk(FCONTROL | FALT, b'O' as u16, IDM_FILE_QUICK_OPEN),
        mk(0, VK_F7, IDM_EDIT_SPELLCHECK),
        mk(FCONTROL, VK_TAB, IDM_VIEW_NEXT_TAB),
        mk(FCONTROL | FSHIFT, VK_TAB, IDM_VIEW_PREV_TAB),
    ];
    unsafe { CreateAcceleratorTableW(table.as_ptr(), table.len() as i32) }
}
