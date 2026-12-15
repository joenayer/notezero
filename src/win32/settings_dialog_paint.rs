//! GDI double-buffered painting for the native Windows 11 Fluent 2 Settings dialog.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC,
    DeleteObject, EndPaint, FillRect, SelectObject, SetBkMode, DT_CENTER, DT_LEFT, PAINTSTRUCT,
    SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

use notezero::core::design_tokens::scale_dp;
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};

use crate::win32::fluent_controls::{draw_label, rc, DrawCtx, SettingsHit};
use crate::win32::fluent_draw::fill_and_stroke_round_rect;
use crate::win32::settings_dialog::SettingsDlgState;

pub(crate) fn paint_settings_dialog(st: &mut SettingsDlgState<'_>) {
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let hdc = unsafe { BeginPaint(st.hwnd, &mut ps) };
    let mut cr = RECT {
        left: 0,
        top: 0,
        right: 476,
        bottom: 464,
    };
    unsafe {
        GetClientRect(st.hwnd, &mut cr);
    }
    let w = (cr.right - cr.left).max(1);
    let h = (cr.bottom - cr.top).max(1);
    let dpi = st.dpi;
    let p = st.app.palette;
    let f = &st.fonts;
    let settings = &st.app.settings;

    st.hits.clear();

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);
        let bg = CreateSolidBrush(p.surface_bg);
        FillRect(mem_dc, &cr, bg);
        DeleteObject(bg);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let pad = scale_dp(18, dpi);
        let card_pad = scale_dp(14, dpi);
        let card_rad = scale_dp(8, dpi);
        let ctrl_rad = scale_dp(4, dpi);
        let row_h = scale_dp(34, dpi);
        let card_gap = scale_dp(12, dpi);
        let inner_w = w - pad * 2;
        let old_font = SelectObject(mem_dc, f.ui_semibold);

        // Header
        let mut y = scale_dp(14, dpi);
        draw_label(
            mem_dc,
            rc(pad, y, w - pad, y + scale_dp(22, dpi)),
            "Settings",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        y += scale_dp(22, dpi);
        draw_label(
            mem_dc,
            rc(pad, y, w - pad, y + scale_dp(18, dpi)),
            "Changes apply immediately and are saved to notezero.ini",
            f.small,
            p.text_muted,
            DT_LEFT,
        );
        y += scale_dp(24, dpi);

        // Card 1: Theme & Accent (neutral elevated pane_bg + subtle divider border)
        let card1_h = card_pad * 2 + row_h * 2 + scale_dp(10, dpi);
        let card1 = rc(pad, y, pad + inner_w, y + card1_h);
        fill_and_stroke_round_rect(mem_dc, card1, p.pane_bg, p.border, card_rad);

        let r1_top = y + card_pad;
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r1_top,
                pad + scale_dp(120, dpi),
                r1_top + row_h,
            ),
            "Theme",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        let theme_seg = rc(
            pad + scale_dp(122, dpi),
            r1_top + scale_dp(2, dpi),
            pad + inner_w - card_pad,
            r1_top + row_h - scale_dp(2, dpi),
        );
        let theme_opts = [
            ("System", SettingsHit::Theme(ThemeMode::System)),
            ("Light Mica", SettingsHit::Theme(ThemeMode::Light)),
            ("Dark Mica", SettingsHit::Theme(ThemeMode::Dark)),
            ("Warm Paper", SettingsHit::Theme(ThemeMode::Paper)),
        ];
        let mut dctx = DrawCtx {
            hdc: mem_dc,
            palette: &p,
            fonts: f,
            hover: st.hover,
            pressed: st.pressed,
            dpi,
            hits: &mut st.hits,
        };
        dctx.segmented(theme_seg, &theme_opts, SettingsHit::Theme(settings.theme));

        let r2_top = r1_top + row_h + scale_dp(10, dpi);
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r2_top,
                pad + scale_dp(120, dpi),
                r2_top + row_h,
            ),
            "Accent",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        let accent_seg = rc(
            pad + scale_dp(122, dpi),
            r2_top + scale_dp(2, dpi),
            pad + inner_w - card_pad,
            r2_top + row_h - scale_dp(2, dpi),
        );
        let accent_opts = [
            ("Windows Accent", SettingsHit::Accent(AccentMode::System)),
            ("NoteZero Blue", SettingsHit::Accent(AccentMode::Preset)),
        ];
        dctx.segmented(
            accent_seg,
            &accent_opts,
            SettingsHit::Accent(settings.accent_mode),
        );

        y = card1.bottom + card_gap;

        // Card 2: Default View Mode, Word Wrap, Document Outline, Sync Split Scroll, Auto-Save
        let card2_h = card_pad * 2 + row_h * 5 + scale_dp(32, dpi);
        let card2 = rc(pad, y, pad + inner_w, y + card2_h);
        fill_and_stroke_round_rect(mem_dc, card2, p.pane_bg, p.border, card_rad);

        let r3_top = y + card_pad;
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r3_top,
                pad + scale_dp(146, dpi),
                r3_top + row_h,
            ),
            "Default View Mode",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        let view_seg = rc(
            pad + scale_dp(152, dpi),
            r3_top + scale_dp(2, dpi),
            pad + inner_w - card_pad,
            r3_top + row_h - scale_dp(2, dpi),
        );
        let view_opts = [
            ("Reader", SettingsHit::ViewMode(ReaderMode::Reader)),
            ("Split", SettingsHit::ViewMode(ReaderMode::Split)),
            ("Source", SettingsHit::ViewMode(ReaderMode::Source)),
        ];
        dctx.segmented(
            view_seg,
            &view_opts,
            SettingsHit::ViewMode(settings.reader_mode),
        );

        let r4_top = r3_top + row_h + scale_dp(8, dpi);
        dctx.toggle_row(
            rc(
                pad + card_pad,
                r4_top,
                pad + inner_w - card_pad,
                r4_top + row_h,
            ),
            "Word Wrap",
            if settings.word_wrap { "On" } else { "Off" },
            settings.word_wrap,
            SettingsHit::WordWrap,
        );

        let r5_top = r4_top + row_h + scale_dp(8, dpi);
        dctx.toggle_row(
            rc(
                pad + card_pad,
                r5_top,
                pad + inner_w - card_pad,
                r5_top + row_h,
            ),
            "Document Outline",
            if settings.show_outline {
                "Show"
            } else {
                "Hide"
            },
            settings.show_outline,
            SettingsHit::Outline,
        );

        let r5b_top = r5_top + row_h + scale_dp(8, dpi);
        dctx.toggle_row(
            rc(
                pad + card_pad,
                r5b_top,
                pad + inner_w - card_pad,
                r5b_top + row_h,
            ),
            "Sync Split Scroll",
            if settings.sync_scroll { "On" } else { "Off" },
            settings.sync_scroll,
            SettingsHit::SyncScroll,
        );

        let r5c_top = r5b_top + row_h + scale_dp(8, dpi);
        dctx.toggle_row(
            rc(
                pad + card_pad,
                r5c_top,
                pad + inner_w - card_pad,
                r5c_top + row_h,
            ),
            "Auto-Save",
            if settings.auto_save { "On" } else { "Off" },
            settings.auto_save,
            SettingsHit::AutoSave,
        );

        y = card2.bottom + card_gap;

        // Card 3: Editor Font Size & Choose Font
        let card3_h = card_pad * 2 + row_h + scale_dp(18, dpi);
        let card3 = rc(pad, y, pad + inner_w, y + card3_h);
        fill_and_stroke_round_rect(mem_dc, card3, p.pane_bg, p.border, card_rad);

        let r6_top = y + card_pad;
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r6_top,
                pad + scale_dp(190, dpi),
                r6_top + scale_dp(20, dpi),
            ),
            "Editor Font Size",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r6_top + scale_dp(20, dpi),
                pad + scale_dp(210, dpi),
                r6_top + scale_dp(40, dpi),
            ),
            &settings.font_name,
            f.small,
            p.text_muted,
            DT_LEFT,
        );

        let ctrl_top = r6_top + scale_dp(6, dpi);
        let ctrl_bot = ctrl_top + scale_dp(30, dpi);
        let choose_w = scale_dp(106, dpi);
        let choose_r = rc(
            card3.right - card_pad - choose_w,
            ctrl_top,
            card3.right - card_pad,
            ctrl_bot,
        );
        dctx.button(
            choose_r,
            "Choose Font...",
            false,
            SettingsHit::ChooseFont,
            ctrl_rad,
        );

        let step_w = scale_dp(30, dpi);
        let val_w = scale_dp(48, dpi);
        let gap = scale_dp(6, dpi);
        let inc_r = rc(
            choose_r.left - gap - step_w,
            ctrl_top,
            choose_r.left - gap,
            ctrl_bot,
        );
        let val_r = rc(inc_r.left - val_w, ctrl_top, inc_r.left, ctrl_bot);
        let dec_r = rc(val_r.left - step_w, ctrl_top, val_r.left, ctrl_bot);
        dctx.button(dec_r, "−", false, SettingsHit::FontDec, ctrl_rad);
        let pt_lbl = format!("{} pt", settings.font_size);
        draw_label(
            mem_dc,
            val_r,
            &pt_lbl,
            f.ui_semibold,
            p.text_primary,
            DT_CENTER,
        );
        dctx.button(inc_r, "+", false, SettingsHit::FontInc, ctrl_rad);

        // Footer Done button
        let done_w = scale_dp(92, dpi);
        let done_h = scale_dp(32, dpi);
        let done_r = rc(
            w - pad - done_w,
            (h - pad - done_h).max(card3.bottom + scale_dp(12, dpi)),
            w - pad,
            (h - pad).max(card3.bottom + scale_dp(12, dpi) + done_h),
        );
        dctx.button(done_r, "Done", true, SettingsHit::Close, ctrl_rad);

        SelectObject(mem_dc, old_font);
        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
    unsafe {
        EndPaint(st.hwnd, &ps);
    }
}
