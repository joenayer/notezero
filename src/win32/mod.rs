//! Native Win32 GUI layer for NoteZero (thin `unsafe` FFI wrapper over `windows-sys`).

pub mod agent_ui;
pub mod app;
pub mod app_events;
pub mod app_layout;
pub mod app_paint;
pub mod app_pointer;
pub mod async_load;
pub mod bookmarks_ui;
pub mod command_bar;
pub mod commands;
pub mod commands_editor;
pub mod commands_file;
pub mod compare_ui;
pub mod dialogs;
pub mod file_watch;
pub mod find_bar;
pub mod find_in_files_dialog;
pub mod find_in_files_worker;
pub mod fluent_controls;
pub mod fluent_draw;
pub mod focus_ui;
pub mod fold_ui;
pub mod goto_dialog;
pub mod large_file;
pub mod macro_ui;
pub mod md_live_win32;
pub mod menu;
pub mod modal_util;
pub mod multicursor_ui;
pub mod outline_bar;
pub mod palette_dialog;
pub mod parity_features;
pub mod print_win32;
pub mod reader_blocks;
mod reader_image;
pub mod reader_state;
pub mod reader_tables;
pub mod reader_view;
pub mod secret_ui;
pub mod session_io;
pub mod settings_dialog;
pub mod settings_dialog_paint;
pub mod single_instance;
pub mod source_highlight;
pub mod spellcheck_com;
pub mod status_bar;
pub mod tab_bar;
pub mod tab_bar_paint;
pub mod text_actions;
pub mod theme;
pub mod workspace_ui;

use notezero::core::encoding::Encoding;
use notezero::core::settings::ThemeMode;

// Menu & Accelerator Command IDs
pub const IDM_FILE_NEW_TAB: usize = 1001;
pub const IDM_FILE_NEW_WINDOW: usize = 1002;
pub const IDM_FILE_OPEN: usize = 1003;
pub const IDM_FILE_SAVE: usize = 1004;
pub const IDM_FILE_SAVE_AS: usize = 1005;
pub const IDM_FILE_SAVE_ALL: usize = 1006;
pub const IDM_FILE_EXPORT_HTML: usize = 1007;
pub const IDM_FILE_CLOSE_TAB: usize = 1008;
pub const IDM_FILE_EXIT: usize = 1009;
pub const IDM_FILE_AUTO_SAVE: usize = 1010;
pub const IDM_FILE_COMPARE_DISK: usize = 1011;
pub const IDM_FILE_PRINT: usize = 1012;
pub const IDM_FILE_REOPEN_CLOSED: usize = 1013;
pub const IDM_FILE_CLOSE_OTHERS: usize = 1014;
pub const IDM_FILE_CLOSE_RIGHT: usize = 1015;
pub const IDM_FILE_COPY_PATH: usize = 1016;
pub const IDM_FILE_OPEN_FOLDER: usize = 1017;
pub const IDM_FILE_MOVE_TAB_NEW_WINDOW: usize = 1018;
pub const IDM_FILE_OPEN_WORKSPACE: usize = 1019;
pub const IDM_FILE_QUICK_OPEN: usize = 1020;
pub const IDM_FILE_ZERO_PROMPT_SESSION: usize = 1021;
pub const IDM_FILE_EXPORT_PDF: usize = 1022;

pub const IDM_EDIT_UNDO: usize = 2001;
pub const IDM_EDIT_REDO: usize = 2002;
pub const IDM_EDIT_CUT: usize = 2003;
pub const IDM_EDIT_COPY: usize = 2004;
pub const IDM_EDIT_PASTE: usize = 2005;
pub const IDM_EDIT_PASTE_CLEAN: usize = 2006;
pub const IDM_EDIT_DELETE: usize = 2007;
pub const IDM_EDIT_FIND: usize = 2008;
pub const IDM_EDIT_FIND_NEXT: usize = 2009;
pub const IDM_EDIT_FIND_PREV: usize = 2010;
pub const IDM_EDIT_REPLACE: usize = 2011;
pub const IDM_EDIT_GOTO: usize = 2012;
pub const IDM_EDIT_SELECT_ALL: usize = 2013;
pub const IDM_EDIT_TIME_DATE: usize = 2014;
pub const IDM_EDIT_FONT: usize = 2015;
pub const IDM_EDIT_SETTINGS: usize = 2016;
pub const IDM_EDIT_COPY_RICH: usize = 2017;
pub const IDM_EDIT_CLEAN_AI: usize = 2018;
pub const IDM_EDIT_FORMAT_JSON: usize = 2019;
pub const IDM_EDIT_COMMAND_PALETTE: usize = 2020;
pub const IDM_EDIT_DUPLICATE_LINE: usize = 2021;
pub const IDM_EDIT_MOVE_LINE_UP: usize = 2022;
pub const IDM_EDIT_MOVE_LINE_DOWN: usize = 2023;
pub const IDM_EDIT_SORT_ASC: usize = 2024;
pub const IDM_EDIT_SORT_DESC: usize = 2025;
pub const IDM_EDIT_DEDUPE_LINES: usize = 2026;
pub const IDM_EDIT_TRIM_TRAILING: usize = 2027;
pub const IDM_EDIT_REMOVE_EMPTY: usize = 2028;
pub const IDM_EDIT_CASE_UPPER: usize = 2029;
pub const IDM_EDIT_CASE_LOWER: usize = 2030;
pub const IDM_EDIT_CASE_TITLE: usize = 2031;
pub const IDM_EDIT_MD_BOLD: usize = 2032;
pub const IDM_EDIT_MD_ITALIC: usize = 2033;
pub const IDM_EDIT_MD_CODE: usize = 2034;
pub const IDM_EDIT_READ_ONLY: usize = 2035;
pub const IDM_EDIT_FIND_IN_FILES: usize = 2036;
pub const IDM_BOOKMARK_TOGGLE: usize = 2040;
pub const IDM_BOOKMARK_NEXT: usize = 2041;
pub const IDM_BOOKMARK_PREV: usize = 2042;
pub const IDM_BOOKMARK_CLEAR: usize = 2043;
pub const IDM_BOOKMARK_INVERT: usize = 2044;
pub const IDM_BOOKMARK_COPY: usize = 2045;
pub const IDM_BOOKMARK_CUT: usize = 2046;
pub const IDM_BOOKMARK_DELETE: usize = 2047;
pub const IDM_BOOKMARK_DELETE_UNBOOKMARKED: usize = 2048;
pub const IDM_MACRO_TOGGLE_RECORD: usize = 2050;
pub const IDM_MACRO_PLAYBACK: usize = 2051;
pub const IDM_MACRO_SAVE: usize = 2052;
pub const IDM_MACRO_LOAD: usize = 2053;
pub const IDM_MC_ADD_BELOW: usize = 2060;
pub const IDM_MC_ADD_ABOVE: usize = 2061;
pub const IDM_MC_COPY_COLUMN: usize = 2062;
pub const IDM_MC_PASTE_COLUMN: usize = 2063;
pub const IDM_MC_CLEAR: usize = 2064;
pub const IDM_EDIT_SPELLCHECK: usize = 2065;
pub const IDM_EDIT_TOGGLE_SPELLCHECK: usize = 2066;
pub const IDM_EDIT_COPY_REDACTED: usize = 2067;
pub const IDM_EDIT_MD_INSERT_TABLE: usize = 2068;
pub const IDM_EDIT_MD_FORMAT_TABLE: usize = 2069;
pub const IDM_EDIT_MD_TABLE_ALIGN: usize = 2070;
pub const IDM_MC_COL_RIGHT: usize = 2071;
pub const IDM_MC_COL_LEFT: usize = 2072;
pub const IDM_MC_SELECT_ALL_OCCURRENCES: usize = 2073;

pub const IDM_VIEW_ZOOM_IN: usize = 3001;
pub const IDM_VIEW_ZOOM_OUT: usize = 3002;
pub const IDM_VIEW_ZOOM_RESET: usize = 3003;
pub const IDM_VIEW_STATUS_BAR: usize = 3004;
pub const IDM_VIEW_WORD_WRAP: usize = 3005;
pub const IDM_VIEW_MODE_READER: usize = 3006;
pub const IDM_VIEW_MODE_SPLIT: usize = 3007;
pub const IDM_VIEW_MODE_SOURCE: usize = 3008;
pub const IDM_VIEW_THEME_SYSTEM: usize = 3009;
pub const IDM_VIEW_THEME_LIGHT: usize = 3010;
pub const IDM_VIEW_THEME_DARK: usize = 3011;
pub const IDM_VIEW_OUTLINE: usize = 3012;
pub const IDM_VIEW_NEXT_TAB: usize = 3013;
pub const IDM_VIEW_PREV_TAB: usize = 3014;
pub const IDM_VIEW_THEME_PAPER: usize = 3015;
pub const IDM_VIEW_ACCENT_SYSTEM: usize = 3016;
pub const IDM_VIEW_ACCENT_PRESET: usize = 3017;
pub const IDM_VIEW_SYNC_SCROLL: usize = 3018;
pub const IDM_VIEW_FOLLOW_TAIL: usize = 3019;
pub const IDM_VIEW_FOCUS_MODE: usize = 3020;
pub const IDM_VIEW_TYPEWRITER_MODE: usize = 3021;
pub const IDM_VIEW_COMPARE_TABS: usize = 3022;
pub const IDM_VIEW_CLONE_OTHER_VIEW: usize = 3023;
pub const IDM_VIEW_DIFF_NEXT: usize = 3024;
pub const IDM_VIEW_DIFF_PREV: usize = 3025;
pub const IDM_VIEW_EXIT_COMPARE: usize = 3026;
pub const IDM_VIEW_WORKSPACE_TREE: usize = 3027;
pub const IDM_VIEW_MASK_SECRETS: usize = 3028;
pub const IDM_VIEW_LINE_NUMBERS: usize = 3029;
pub const IDM_VIEW_FOLD_TOGGLE: usize = 3030;
pub const IDM_VIEW_FOLD_ALL: usize = 3031;
pub const IDM_VIEW_UNFOLD_ALL: usize = 3032;

pub const IDM_ENC_UTF8: usize = 4001;
pub const IDM_ENC_UTF8_BOM: usize = 4002;
pub const IDM_ENC_UTF16_LE: usize = 4003;
pub const IDM_ENC_UTF16_BE: usize = 4004;
pub const IDM_ENC_ANSI: usize = 4005;

pub const IDM_EOL_CRLF: usize = 4101;
pub const IDM_EOL_LF: usize = 4102;
pub const IDM_EOL_CR: usize = 4103;

pub const IDM_HELP_ABOUT: usize = 5001;

// Child Control IDs
pub const IDC_EDITOR: usize = 6001;
pub const IDC_FIND_INPUT: usize = 6101;
pub const IDC_REPLACE_INPUT: usize = 6102;
pub const IDC_FIND_NEXT: usize = 6103;
pub const IDC_FIND_PREV: usize = 6104;
pub const IDC_REPLACE_NEXT: usize = 6105;
pub const IDC_REPLACE_ALL: usize = 6106;
pub const IDC_MATCH_CASE: usize = 6107;
pub const IDC_WRAP_AROUND: usize = 6108;
pub const IDC_FIND_CLOSE: usize = 6109;
pub const IDC_FIND_COUNT: usize = 6110;
pub const IDC_FIND_REGEX: usize = 6111;
pub const IDC_FIND_EXTENDED: usize = 6112;
pub const IDC_WHOLE_WORD: usize = 6113;

/// CLI options forwarded to the Win32 GUI startup.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub files: Vec<String>,
    pub force_encoding: Option<Encoding>,
    pub benchmark_exit: bool,
    pub theme_override: Option<ThemeMode>,
    pub new_window: bool,
    pub portable: bool,
}

/// Converts a Rust `&str` to a NUL-terminated UTF-16 vector for Win32 `*W` APIs.
#[inline(never)]
pub fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

/// Converts a UTF-16 slice (stopping at the first NUL if present) to a Rust `String`.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Launches the native Win32 NoteZero application.
pub fn run(opts: LaunchOptions) -> i32 {
    app::run_app(opts)
}
