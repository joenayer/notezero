//! Popup menus for the Fluent 2 Command Bar, keyboard accelerators, and DPI-scaled
//! dark-mode owner-drawn responsive status bar.

use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, GetTextExtentPoint32W, LineTo, MoveToEx, SelectObject,
    SetBkMode, SetTextColor, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, HDC, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_F3, VK_F5, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PLUS, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreateAcceleratorTableW, CreatePopupMenu, DestroyMenu,
    EnableMenuItem, TrackPopupMenuEx, ACCEL, FALT, FCONTROL, FSHIFT, FVIRTKEY, HACCEL, HMENU,
    MF_BYCOMMAND, MF_CHECKED, MF_ENABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, TPM_LEFTALIGN, TPM_LEFTBUTTON, TPM_TOPALIGN,
};

use crate::win32::command_bar::CommandMenu;
use crate::win32::theme::{Palette, UiFonts};
use crate::win32::{
    to_wide, IDM_EDIT_CLEAN_AI, IDM_EDIT_COMMAND_PALETTE, IDM_EDIT_COPY, IDM_EDIT_COPY_RICH,
    IDM_EDIT_CUT, IDM_EDIT_DELETE, IDM_EDIT_FIND, IDM_EDIT_FIND_NEXT, IDM_EDIT_FIND_PREV,
    IDM_EDIT_FONT, IDM_EDIT_FORMAT_JSON, IDM_EDIT_GOTO, IDM_EDIT_PASTE, IDM_EDIT_PASTE_CLEAN,
    IDM_EDIT_REDO, IDM_EDIT_REPLACE, IDM_EDIT_SELECT_ALL, IDM_EDIT_SETTINGS, IDM_EDIT_TIME_DATE,
    IDM_EDIT_UNDO, IDM_ENC_ANSI, IDM_ENC_UTF16_BE, IDM_ENC_UTF16_LE, IDM_ENC_UTF8,
    IDM_ENC_UTF8_BOM, IDM_EOL_CR, IDM_EOL_CRLF, IDM_EOL_LF, IDM_FILE_AUTO_SAVE, IDM_FILE_CLOSE_TAB,
    IDM_FILE_COMPARE_DISK, IDM_FILE_EXIT, IDM_FILE_EXPORT_HTML, IDM_FILE_NEW_TAB,
    IDM_FILE_NEW_WINDOW, IDM_FILE_OPEN, IDM_FILE_PRINT, IDM_FILE_REOPEN_CLOSED, IDM_FILE_SAVE,
    IDM_FILE_SAVE_ALL, IDM_FILE_SAVE_AS, IDM_HELP_ABOUT, IDM_VIEW_ACCENT_PRESET,
    IDM_VIEW_ACCENT_SYSTEM, IDM_VIEW_FOLLOW_TAIL, IDM_VIEW_MODE_READER, IDM_VIEW_MODE_SOURCE,
    IDM_VIEW_MODE_SPLIT, IDM_VIEW_NEXT_TAB, IDM_VIEW_OUTLINE, IDM_VIEW_PREV_TAB,
    IDM_VIEW_STATUS_BAR, IDM_VIEW_SYNC_SCROLL, IDM_VIEW_THEME_DARK, IDM_VIEW_THEME_LIGHT,
    IDM_VIEW_THEME_PAPER, IDM_VIEW_THEME_SYSTEM, IDM_VIEW_WORD_WRAP, IDM_VIEW_ZOOM_IN,
    IDM_VIEW_ZOOM_OUT, IDM_VIEW_ZOOM_RESET,
};
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::encoding::{Encoding, LineEnding, TextStats};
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

impl PopupMenus {
    pub fn build() -> Self {
        unsafe {
            let file = CreatePopupMenu();
            add_item(file, IDM_FILE_NEW_TAB, "New &tab\tCtrl+N");
            add_item(file, IDM_FILE_NEW_WINDOW, "New &window\tCtrl+Shift+N");
            add_item(file, IDM_FILE_OPEN, "&Open...\tCtrl+O");
            add_item(file, IDM_FILE_SAVE, "&Save\tCtrl+S");
            add_item(file, IDM_FILE_SAVE_AS, "Save &as...\tCtrl+Shift+S");
            add_item(file, IDM_FILE_SAVE_ALL, "Save a&ll\tCtrl+Alt+S");
            add_item(file, IDM_FILE_AUTO_SAVE, "Auto-Sa&ve");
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
            add_item(edit, IDM_EDIT_FIND_NEXT, "Find &next\tF3");
            add_item(edit, IDM_EDIT_FIND_PREV, "Find &previous\tShift+F3");
            add_item(edit, IDM_EDIT_REPLACE, "&Replace...\tCtrl+H");
            add_item(edit, IDM_EDIT_GOTO, "&Go to...\tCtrl+G");
            add_sep(edit);
            add_item(edit, IDM_EDIT_SELECT_ALL, "Select &all\tCtrl+A");
            add_item(edit, IDM_EDIT_TIME_DATE, "Time/&Date\tF5");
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
            add_item(view, IDM_VIEW_OUTLINE, "Document &Outline\tCtrl+Shift+O");
            add_item(view, IDM_EDIT_COPY_RICH, "Copy &Rich Text\tCtrl+Shift+C");
            add_sep(view);
            add_item(view, IDM_VIEW_ZOOM_IN, "Zoom &in\tCtrl++");
            add_item(view, IDM_VIEW_ZOOM_OUT, "Zoom &out\tCtrl+-");
            add_item(view, IDM_VIEW_ZOOM_RESET, "&Restore default zoom\tCtrl+0");
            add_sep(view);
            add_item(view, IDM_VIEW_STATUS_BAR, "&Status bar");
            add_item(view, IDM_VIEW_WORD_WRAP, "&Word wrap\tAlt+Z");
            add_item(view, IDM_VIEW_SYNC_SCROLL, "Sync Split S&croll");
            add_item(
                view,
                IDM_VIEW_FOLLOW_TAIL,
                "&Follow File (Tail)\tCtrl+Shift+F",
            );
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
    pub fn sync_checks(
        &self,
        settings: &Settings,
        enc: Encoding,
        eol: LineEnding,
        has_path: bool,
        follow_tail: bool,
        has_closed_tabs: bool,
    ) {
        let set = |menu: HMENU, id: usize, checked: bool| unsafe {
            CheckMenuItem(
                menu,
                id as u32,
                MF_BYCOMMAND | if checked { MF_CHECKED } else { MF_UNCHECKED },
            );
        };
        set(self.file, IDM_FILE_AUTO_SAVE, settings.auto_save);
        unsafe {
            EnableMenuItem(
                self.file,
                IDM_FILE_COMPARE_DISK as u32,
                MF_BYCOMMAND | if has_path { MF_ENABLED } else { MF_GRAYED },
            );
            EnableMenuItem(
                self.file,
                IDM_FILE_REOPEN_CLOSED as u32,
                MF_BYCOMMAND
                    | if has_closed_tabs {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
            );
        }
        set(self.view, IDM_VIEW_STATUS_BAR, settings.status_bar);
        set(self.view, IDM_VIEW_OUTLINE, settings.show_outline);
        set(self.view, IDM_VIEW_WORD_WRAP, settings.word_wrap);
        set(self.view, IDM_VIEW_SYNC_SCROLL, settings.sync_scroll);
        set(self.view, IDM_VIEW_FOLLOW_TAIL, follow_tail);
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
        set(self.encoding, IDM_ENC_UTF8, enc == Encoding::Utf8);
        set(self.encoding, IDM_ENC_UTF8_BOM, enc == Encoding::Utf8Bom);
        set(self.encoding, IDM_ENC_UTF16_LE, enc == Encoding::Utf16Le);
        set(self.encoding, IDM_ENC_UTF16_BE, enc == Encoding::Utf16Be);
        set(self.encoding, IDM_ENC_ANSI, enc == Encoding::Ansi);
        set(self.encoding, IDM_EOL_CRLF, eol == LineEnding::Crlf);
        set(self.encoding, IDM_EOL_LF, eol == LineEnding::Lf);
        set(self.encoding, IDM_EOL_CR, eol == LineEnding::Cr);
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
        mk(FCONTROL, b'K' as u16, IDM_EDIT_COMMAND_PALETTE),
        mk(FCONTROL | FSHIFT, b'P' as u16, IDM_EDIT_COMMAND_PALETTE),
        mk(FCONTROL | FSHIFT, b'F' as u16, IDM_VIEW_FOLLOW_TAIL),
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
        mk(FCONTROL, VK_TAB, IDM_VIEW_NEXT_TAB),
        mk(FCONTROL | FSHIFT, VK_TAB, IDM_VIEW_PREV_TAB),
    ];
    unsafe { CreateAcceleratorTableW(table.as_ptr(), table.len() as i32) }
}

pub struct StatusInfo<'a> {
    pub line: usize,
    pub col: usize,
    pub stats: TextStats,
    pub zoom_percent: i32,
    pub eol: LineEnding,
    pub encoding: Encoding,
    pub badge: &'a str,
    pub auto_save: bool,
    pub follow_tail: bool,
    pub notice: Option<(&'a str, bool)>,
}

fn format_with_commas(n: usize) -> String {
    let digits = n.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn pluralize<'a>(n: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if n == 1 {
        singular
    } else {
        plural
    }
}

/// Paints the DPI-scaled dark-mode-aware owner-drawn responsive status bar.
pub fn paint_status_bar(
    hdc: HDC,
    rect: RECT,
    palette: &Palette,
    fonts: &UiFonts,
    metrics: &LayoutMetrics,
    info: &StatusInfo<'_>,
) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let dpi = metrics.dpi;
    let pad_x = scale_dp(12, dpi);
    let gap = scale_dp(10, dpi);
    let wide_left = scale_dp(640, dpi);
    let wide_right = scale_dp(520, dpi);
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg = CreateSolidBrush(palette.surface_bg);
        FillRect(mem_dc, &local, bg);
        DeleteObject(bg);

        let pen = CreatePen(PS_SOLID, 1, palette.border);
        let old_p = SelectObject(mem_dc, pen);
        MoveToEx(mem_dc, 0, 0, std::ptr::null_mut());
        LineTo(mem_dc, w, 0);
        SelectObject(mem_dc, old_p);
        DeleteObject(pen);

        let old_f = SelectObject(mem_dc, fonts.small);
        SetBkMode(mem_dc, TRANSPARENT as i32);
        SetTextColor(mem_dc, palette.text_muted);

        let chars_str = format_with_commas(info.stats.chars);
        let words_str = format_with_commas(info.stats.words);
        let char_unit = pluralize(info.stats.chars, "character", "characters");
        let word_unit = pluralize(info.stats.words, "word", "words");

        let left_text = if let Some((msg, is_warn)) = info.notice {
            if is_warn {
                format!("! {msg}")
            } else {
                format!("✓ {msg}")
            }
        } else if w >= wide_left {
            format!(
                "Ln {}, Col {}   |   {} {}, {} {}, {} min read",
                format_with_commas(info.line),
                format_with_commas(info.col),
                chars_str,
                char_unit,
                words_str,
                word_unit,
                info.stats.reading_minutes
            )
        } else {
            format!(
                "Ln {}, Col {}   |   {} {}",
                format_with_commas(info.line),
                format_with_commas(info.col),
                chars_str,
                char_unit
            )
        };

        if let Some((_, is_warn)) = info.notice {
            SetTextColor(
                mem_dc,
                if is_warn {
                    palette.alert_warning
                } else {
                    palette.accent
                },
            );
        }

        let right_text = if w >= wide_right {
            let auto_seg = if info.auto_save {
                "   |   Auto-Save"
            } else {
                ""
            };
            let tail_seg = if info.follow_tail { "   |   Tail" } else { "" };
            format!(
                "[{}]{}{}   |   {}%   |   {}   |   {}",
                info.badge,
                auto_seg,
                tail_seg,
                info.zoom_percent,
                info.eol.display_name(),
                info.encoding.display_name()
            )
        } else {
            let auto_seg = if info.auto_save { " Auto-Save" } else { "" };
            let tail_seg = if info.follow_tail { " Tail" } else { "" };
            format!(
                "[{}]{}{} {}% {} {}",
                info.badge,
                auto_seg,
                tail_seg,
                info.zoom_percent,
                info.eol.short_name(),
                info.encoding.display_name()
            )
        };

        let lw = to_wide(&left_text);
        let rw = to_wide(&right_text);
        let mut r_sz = SIZE { cx: 0, cy: 0 };
        let rw_len = rw.len().saturating_sub(1) as i32;
        if rw_len > 0 {
            GetTextExtentPoint32W(mem_dc, rw.as_ptr(), rw_len, &mut r_sz);
        }

        // Dynamic right allocation: never crowd left below 40% width, and ellipsize both if needed.
        let inner_w = (w - pad_x * 2).max(1);
        let max_right_w = ((inner_w * 55) / 100).max(scale_dp(80, dpi));
        let right_w = r_sz.cx.min(max_right_w);
        let right_left = (w - pad_x - right_w).max(pad_x + gap);
        let left_right = (right_left - gap).max(pad_x + scale_dp(24, dpi));

        let mut left_r = RECT {
            left: pad_x,
            top: 1,
            right: left_right,
            bottom: h,
        };
        let mut right_r = RECT {
            left: right_left,
            top: 1,
            right: w - pad_x,
            bottom: h,
        };

        DrawTextW(
            mem_dc,
            lw.as_ptr(),
            -1,
            &mut left_r,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SetTextColor(mem_dc, palette.text_muted);
        DrawTextW(
            mem_dc,
            rw.as_ptr(),
            -1,
            &mut right_r,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        SelectObject(mem_dc, old_f);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
