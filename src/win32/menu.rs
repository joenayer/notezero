//! Windows 11 Notepad menu bar, keyboard accelerators, and dark-mode owner-drawn
//! responsive status bar.

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, FillRect, GetTextExtentPoint32W, LineTo, MoveToEx,
    SelectObject, SetBkMode, SetTextColor, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, HDC, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_F3, VK_F5, VK_OEM_MINUS, VK_OEM_PLUS, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreateAcceleratorTableW, CreateMenu, CreatePopupMenu, ACCEL, FALT,
    FCONTROL, FSHIFT, FVIRTKEY, HACCEL, HMENU, MF_BYCOMMAND, MF_CHECKED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED,
};

use crate::win32::theme::Palette;
use crate::win32::{
    to_wide, IDM_EDIT_COPY, IDM_EDIT_COPY_RICH, IDM_EDIT_CUT, IDM_EDIT_DELETE, IDM_EDIT_FIND,
    IDM_EDIT_FIND_NEXT, IDM_EDIT_FIND_PREV, IDM_EDIT_FONT, IDM_EDIT_GOTO, IDM_EDIT_PASTE,
    IDM_EDIT_PASTE_CLEAN, IDM_EDIT_REDO, IDM_EDIT_REPLACE, IDM_EDIT_SELECT_ALL, IDM_EDIT_SETTINGS,
    IDM_EDIT_TIME_DATE, IDM_EDIT_UNDO, IDM_ENC_ANSI, IDM_ENC_UTF16_BE, IDM_ENC_UTF16_LE,
    IDM_ENC_UTF8, IDM_ENC_UTF8_BOM, IDM_EOL_CR, IDM_EOL_CRLF, IDM_EOL_LF, IDM_FILE_CLOSE_TAB,
    IDM_FILE_EXIT, IDM_FILE_EXPORT_HTML, IDM_FILE_NEW_TAB, IDM_FILE_NEW_WINDOW, IDM_FILE_OPEN,
    IDM_FILE_SAVE, IDM_FILE_SAVE_ALL, IDM_FILE_SAVE_AS, IDM_HELP_ABOUT, IDM_VIEW_MODE_READER,
    IDM_VIEW_MODE_SOURCE, IDM_VIEW_MODE_SPLIT, IDM_VIEW_NEXT_TAB, IDM_VIEW_OUTLINE,
    IDM_VIEW_PREV_TAB, IDM_VIEW_STATUS_BAR, IDM_VIEW_THEME_DARK, IDM_VIEW_THEME_LIGHT,
    IDM_VIEW_THEME_SYSTEM, IDM_VIEW_WORD_WRAP, IDM_VIEW_ZOOM_IN, IDM_VIEW_ZOOM_OUT,
    IDM_VIEW_ZOOM_RESET,
};
use notezero::core::encoding::{Encoding, LineEnding, TextStats};
use notezero::core::settings::{ReaderMode, Settings, ThemeMode};

pub const STATUS_BAR_HEIGHT: i32 = 26;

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

/// Builds the full Windows 11 Notepad-compatible menu bar.
pub fn build_menu_bar() -> HMENU {
    unsafe {
        let bar = CreateMenu();

        let file_menu = CreatePopupMenu();
        add_item(file_menu, IDM_FILE_NEW_TAB, "New &tab\tCtrl+N");
        add_item(file_menu, IDM_FILE_NEW_WINDOW, "New &window\tCtrl+Shift+N");
        add_item(file_menu, IDM_FILE_OPEN, "&Open...\tCtrl+O");
        add_item(file_menu, IDM_FILE_SAVE, "&Save\tCtrl+S");
        add_item(file_menu, IDM_FILE_SAVE_AS, "Save &as...\tCtrl+Shift+S");
        add_item(file_menu, IDM_FILE_SAVE_ALL, "Save a&ll\tCtrl+Alt+S");
        add_sep(file_menu);
        add_item(file_menu, IDM_FILE_EXPORT_HTML, "&Export HTML...\tCtrl+E");
        add_sep(file_menu);
        add_item(file_menu, IDM_FILE_CLOSE_TAB, "&Close tab\tCtrl+W");
        add_item(file_menu, IDM_FILE_EXIT, "E&xit");

        let edit_menu = CreatePopupMenu();
        add_item(edit_menu, IDM_EDIT_UNDO, "&Undo\tCtrl+Z");
        add_item(edit_menu, IDM_EDIT_REDO, "&Redo\tCtrl+Y");
        add_sep(edit_menu);
        add_item(edit_menu, IDM_EDIT_CUT, "Cu&t\tCtrl+X");
        add_item(edit_menu, IDM_EDIT_COPY, "&Copy\tCtrl+C");
        add_item(
            edit_menu,
            IDM_EDIT_COPY_RICH,
            "Copy &Rich Text\tCtrl+Shift+C",
        );
        add_item(edit_menu, IDM_EDIT_PASTE, "&Paste\tCtrl+V");
        add_item(
            edit_menu,
            IDM_EDIT_PASTE_CLEAN,
            "Paste &clean (LLM unescape)\tCtrl+Shift+V",
        );
        add_item(edit_menu, IDM_EDIT_DELETE, "De&lete\tDel");
        add_sep(edit_menu);
        add_item(edit_menu, IDM_EDIT_FIND, "&Find...\tCtrl+F");
        add_item(edit_menu, IDM_EDIT_FIND_NEXT, "Find &next\tF3");
        add_item(edit_menu, IDM_EDIT_FIND_PREV, "Find &previous\tShift+F3");
        add_item(edit_menu, IDM_EDIT_REPLACE, "&Replace...\tCtrl+H");
        add_item(edit_menu, IDM_EDIT_GOTO, "&Go to...\tCtrl+G");
        add_sep(edit_menu);
        add_item(edit_menu, IDM_EDIT_SELECT_ALL, "Select &all\tCtrl+A");
        add_item(edit_menu, IDM_EDIT_TIME_DATE, "Time/&Date\tF5");
        add_sep(edit_menu);
        add_item(edit_menu, IDM_EDIT_FONT, "Fo&nt...");
        add_item(edit_menu, IDM_EDIT_SETTINGS, "Setti&ngs...");

        let view_menu = CreatePopupMenu();
        add_item(
            view_menu,
            IDM_VIEW_MODE_READER,
            "&Reader View\tCtrl+Shift+M",
        );
        add_item(view_menu, IDM_VIEW_MODE_SPLIT, "S&plit View");
        add_item(view_menu, IDM_VIEW_MODE_SOURCE, "&Source View");
        add_item(
            view_menu,
            IDM_VIEW_OUTLINE,
            "Document &Outline\tCtrl+Shift+O",
        );
        add_item(
            view_menu,
            IDM_EDIT_COPY_RICH,
            "Copy &Rich Text\tCtrl+Shift+C",
        );
        add_sep(view_menu);
        add_item(view_menu, IDM_VIEW_ZOOM_IN, "Zoom &in\tCtrl++");
        add_item(view_menu, IDM_VIEW_ZOOM_OUT, "Zoom &out\tCtrl+-");
        add_item(
            view_menu,
            IDM_VIEW_ZOOM_RESET,
            "&Restore default zoom\tCtrl+0",
        );
        add_sep(view_menu);
        add_item(view_menu, IDM_VIEW_STATUS_BAR, "&Status bar");
        add_item(view_menu, IDM_VIEW_WORD_WRAP, "&Word wrap\tAlt+Z");
        add_sep(view_menu);
        add_item(view_menu, IDM_VIEW_THEME_SYSTEM, "Theme: &System");
        add_item(view_menu, IDM_VIEW_THEME_LIGHT, "Theme: &Light");
        add_item(view_menu, IDM_VIEW_THEME_DARK, "Theme: &Dark");

        let enc_menu = CreatePopupMenu();
        add_item(enc_menu, IDM_ENC_UTF8, "UTF-8");
        add_item(enc_menu, IDM_ENC_UTF8_BOM, "UTF-8 with BOM");
        add_item(enc_menu, IDM_ENC_UTF16_LE, "UTF-16 LE");
        add_item(enc_menu, IDM_ENC_UTF16_BE, "UTF-16 BE");
        add_item(enc_menu, IDM_ENC_ANSI, "ANSI (Windows-1252)");
        add_sep(enc_menu);
        add_item(enc_menu, IDM_EOL_CRLF, "Windows (CRLF)");
        add_item(enc_menu, IDM_EOL_LF, "Unix (LF)");
        add_item(enc_menu, IDM_EOL_CR, "Macintosh (CR)");

        let help_menu = CreatePopupMenu();
        add_item(help_menu, IDM_HELP_ABOUT, "&About NoteZero");

        let f_w = to_wide("&File");
        let e_w = to_wide("&Edit");
        let v_w = to_wide("&View");
        let enc_w = to_wide("E&ncoding");
        let h_w = to_wide("&Help");

        AppendMenuW(bar, MF_POPUP, file_menu as usize, f_w.as_ptr());
        AppendMenuW(bar, MF_POPUP, edit_menu as usize, e_w.as_ptr());
        AppendMenuW(bar, MF_POPUP, view_menu as usize, v_w.as_ptr());
        AppendMenuW(bar, MF_POPUP, enc_menu as usize, enc_w.as_ptr());
        AppendMenuW(bar, MF_POPUP, help_menu as usize, h_w.as_ptr());
        bar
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
        mk(FCONTROL, b'W' as u16, IDM_FILE_CLOSE_TAB),
        mk(FCONTROL, b'Z' as u16, IDM_EDIT_UNDO),
        mk(FCONTROL, b'Y' as u16, IDM_EDIT_REDO),
        mk(FCONTROL | FSHIFT, b'C' as u16, IDM_EDIT_COPY_RICH),
        mk(FCONTROL | FSHIFT, b'V' as u16, IDM_EDIT_PASTE_CLEAN),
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
        mk(FCONTROL | FSHIFT, b'M' as u16, IDM_VIEW_MODE_READER),
        mk(FCONTROL | FSHIFT, b'O' as u16, IDM_VIEW_OUTLINE),
        mk(FCONTROL, VK_TAB, IDM_VIEW_NEXT_TAB),
        mk(FCONTROL | FSHIFT, VK_TAB, IDM_VIEW_PREV_TAB),
    ];
    unsafe { CreateAcceleratorTableW(table.as_ptr(), table.len() as i32) }
}

/// Synchronizes checkmarks in the menu bar with current settings and active tab state.
pub fn sync_menu_checks(hmenu: HMENU, settings: &Settings, enc: Encoding, eol: LineEnding) {
    let set = |id: usize, checked: bool| unsafe {
        CheckMenuItem(
            hmenu,
            id as u32,
            MF_BYCOMMAND | if checked { MF_CHECKED } else { MF_UNCHECKED },
        );
    };
    set(IDM_VIEW_STATUS_BAR, settings.status_bar);
    set(IDM_VIEW_OUTLINE, settings.show_outline);
    set(IDM_VIEW_WORD_WRAP, settings.word_wrap);
    set(
        IDM_VIEW_MODE_READER,
        settings.reader_mode == ReaderMode::Reader,
    );
    set(
        IDM_VIEW_MODE_SPLIT,
        settings.reader_mode == ReaderMode::Split,
    );
    set(
        IDM_VIEW_MODE_SOURCE,
        settings.reader_mode == ReaderMode::Source,
    );
    set(IDM_VIEW_THEME_SYSTEM, settings.theme == ThemeMode::System);
    set(IDM_VIEW_THEME_LIGHT, settings.theme == ThemeMode::Light);
    set(IDM_VIEW_THEME_DARK, settings.theme == ThemeMode::Dark);
    set(IDM_ENC_UTF8, enc == Encoding::Utf8);
    set(IDM_ENC_UTF8_BOM, enc == Encoding::Utf8Bom);
    set(IDM_ENC_UTF16_LE, enc == Encoding::Utf16Le);
    set(IDM_ENC_UTF16_BE, enc == Encoding::Utf16Be);
    set(IDM_ENC_ANSI, enc == Encoding::Ansi);
    set(IDM_EOL_CRLF, eol == LineEnding::Crlf);
    set(IDM_EOL_LF, eol == LineEnding::Lf);
    set(IDM_EOL_CR, eol == LineEnding::Cr);
}

pub struct StatusInfo<'a> {
    pub line: usize,
    pub col: usize,
    pub stats: TextStats,
    pub zoom_percent: i32,
    pub eol: LineEnding,
    pub encoding: Encoding,
    pub badge: &'a str,
    pub notice: Option<(&'a str, bool)>,
}

/// Paints the dark-mode-aware owner-drawn responsive status bar.
pub fn paint_status_bar(hdc: HDC, rect: RECT, palette: &Palette, info: &StatusInfo<'_>) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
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

        let face = to_wide("Segoe UI");
        let font = CreateFontW(-12, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let old_f = SelectObject(mem_dc, font);
        SetBkMode(mem_dc, TRANSPARENT as i32);
        SetTextColor(mem_dc, palette.text_muted);

        let left_text = if let Some((msg, is_warn)) = info.notice {
            if is_warn {
                format!("! {msg}")
            } else {
                format!("✓ {msg}")
            }
        } else if w >= 620 {
            format!(
                "Ln {}, Col {}   |   {} characters, {} words, {} min read",
                info.line, info.col, info.stats.chars, info.stats.words, info.stats.reading_minutes
            )
        } else {
            format!(
                "Ln {}, Col {}   |   {} chars",
                info.line, info.col, info.stats.chars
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
        let right_text = if w >= 520 {
            format!(
                "[{}]   |   {}%   |   {}   |   {}",
                info.badge,
                info.zoom_percent,
                info.eol.display_name(),
                info.encoding.display_name()
            )
        } else {
            format!(
                "[{}] {}% {} {}",
                info.badge,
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
        let right_left = (w - 12 - r_sz.cx - 8).max(w / 2);
        let mut left_r = RECT {
            left: 12,
            top: 1,
            right: (right_left - 8).max(24),
            bottom: h,
        };
        let mut right_r = RECT {
            left: right_left,
            top: 1,
            right: w - 12,
            bottom: h,
        };

        DrawTextW(
            mem_dc,
            lw.as_ptr(),
            -1,
            &mut left_r,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        SetTextColor(mem_dc, palette.text_muted);
        DrawTextW(
            mem_dc,
            rw.as_ptr(),
            -1,
            &mut right_r,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(mem_dc, old_f);
        DeleteObject(font);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
