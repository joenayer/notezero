//! Linux GTK 3 interactive click-to-fold gutter, lossless live collapsed-region editing,
//! and Cairo line-number / fold-chevron / multi-cursor bar rendering.

use std::ffi::{c_char, c_double, c_int, c_uint, c_void, CStr};

use notezero::core::code_fold::{
    detect_fold_regions, project_editable_view, reconcile_projected_edit, visible_source_line_map,
    FoldRegion,
};
use notezero::core::design_tokens::{Rgb, SemanticPalette};

use crate::linux::gtk_ffi::{cstr, GCallback, GPointer, GtkTextBuffer, GtkTextIter, GtkWidget};
use crate::linux::{source_highlight, LinuxApp, LinuxTab};

const RTLD_LAZY: c_int = 1;
const GDK_BUTTON_PRESS_MASK: c_int = 1 << 8;
const GTK_TEXT_WINDOW_TEXT: c_int = 2;
const MAX_GUTTER_FOLD_BYTES: usize = 2 * 1024 * 1024;
const GUTTER_WIDTH_PX: c_int = 54;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

unsafe fn sym<T>(handle: *mut c_void, name: &'static [u8]) -> Option<T> {
    if handle.is_null() {
        return None;
    }
    let ptr = dlsym(handle, name.as_ptr().cast());
    if ptr.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&ptr))
    }
}

/// Optional GTK 3 + Cairo FFI symbols for the interactive fold gutter and multi-cursor editing.
pub(crate) struct GutterFfi {
    pub gtk_drawing_area_new: unsafe extern "C" fn() -> GtkWidget,
    pub gtk_widget_queue_draw: unsafe extern "C" fn(GtkWidget),
    pub gtk_widget_add_events: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_widget_has_focus: unsafe extern "C" fn(GtkWidget) -> c_int,
    pub gtk_widget_get_allocated_width: unsafe extern "C" fn(GtkWidget) -> c_int,
    pub gtk_widget_get_allocated_height: unsafe extern "C" fn(GtkWidget) -> c_int,
    pub gtk_scrolled_window_get_vadjustment: unsafe extern "C" fn(GtkWidget) -> GPointer,
    pub gtk_text_view_get_line_yrange:
        unsafe extern "C" fn(GtkWidget, *const GtkTextIter, *mut c_int, *mut c_int),
    pub gtk_text_view_get_line_at_y:
        unsafe extern "C" fn(GtkWidget, *mut GtkTextIter, c_int, *mut c_int),
    pub gtk_text_view_buffer_to_window_coords:
        unsafe extern "C" fn(GtkWidget, c_int, c_int, c_int, *mut c_int, *mut c_int),
    pub gtk_text_buffer_get_line_count: unsafe extern "C" fn(GtkTextBuffer) -> c_int,
    pub gtk_text_buffer_get_iter_at_line:
        unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter, c_int),
    pub gtk_text_iter_get_line: unsafe extern "C" fn(*const GtkTextIter) -> c_int,
    pub gtk_text_iter_get_line_offset: unsafe extern "C" fn(*const GtkTextIter) -> c_int,
    pub gtk_clipboard_wait_for_text: unsafe extern "C" fn(GPointer) -> *mut c_char,
    pub gdk_keyval_to_unicode: unsafe extern "C" fn(c_uint) -> u32,
    pub cairo_set_source_rgb: unsafe extern "C" fn(GPointer, c_double, c_double, c_double),
    pub cairo_paint: unsafe extern "C" fn(GPointer),
    pub cairo_rectangle: unsafe extern "C" fn(GPointer, c_double, c_double, c_double, c_double),
    pub cairo_fill: unsafe extern "C" fn(GPointer),
    pub cairo_select_font_face: unsafe extern "C" fn(GPointer, *const c_char, c_int, c_int),
    pub cairo_set_font_size: unsafe extern "C" fn(GPointer, c_double),
    pub cairo_move_to: unsafe extern "C" fn(GPointer, c_double, c_double),
    pub cairo_show_text: unsafe extern "C" fn(GPointer, *const c_char),
}

impl GutterFfi {
    pub(crate) fn load() -> Option<Self> {
        unsafe {
            let gtk = dlopen(c"libgtk-3.so.0".as_ptr(), RTLD_LAZY);
            let cairo = dlopen(c"libcairo.so.2".as_ptr(), RTLD_LAZY);
            let gdk = dlopen(c"libgdk-3.so.0".as_ptr(), RTLD_LAZY);
            Some(Self {
                gtk_drawing_area_new: sym(gtk, b"gtk_drawing_area_new\0")?,
                gtk_widget_queue_draw: sym(gtk, b"gtk_widget_queue_draw\0")?,
                gtk_widget_add_events: sym(gtk, b"gtk_widget_add_events\0")?,
                gtk_widget_has_focus: sym(gtk, b"gtk_widget_has_focus\0")?,
                gtk_widget_get_allocated_width: sym(gtk, b"gtk_widget_get_allocated_width\0")?,
                gtk_widget_get_allocated_height: sym(gtk, b"gtk_widget_get_allocated_height\0")?,
                gtk_scrolled_window_get_vadjustment: sym(
                    gtk,
                    b"gtk_scrolled_window_get_vadjustment\0",
                )?,
                gtk_text_view_get_line_yrange: sym(gtk, b"gtk_text_view_get_line_yrange\0")?,
                gtk_text_view_get_line_at_y: sym(gtk, b"gtk_text_view_get_line_at_y\0")?,
                gtk_text_view_buffer_to_window_coords: sym(
                    gtk,
                    b"gtk_text_view_buffer_to_window_coords\0",
                )?,
                gtk_text_buffer_get_line_count: sym(gtk, b"gtk_text_buffer_get_line_count\0")?,
                gtk_text_buffer_get_iter_at_line: sym(gtk, b"gtk_text_buffer_get_iter_at_line\0")?,
                gtk_text_iter_get_line: sym(gtk, b"gtk_text_iter_get_line\0")?,
                gtk_text_iter_get_line_offset: sym(gtk, b"gtk_text_iter_get_line_offset\0")?,
                gtk_clipboard_wait_for_text: sym(gtk, b"gtk_clipboard_wait_for_text\0")?,
                gdk_keyval_to_unicode: sym(gdk, b"gdk_keyval_to_unicode\0")?,
                cairo_set_source_rgb: sym(cairo, b"cairo_set_source_rgb\0")?,
                cairo_paint: sym(cairo, b"cairo_paint\0")?,
                cairo_rectangle: sym(cairo, b"cairo_rectangle\0")?,
                cairo_fill: sym(cairo, b"cairo_fill\0")?,
                cairo_select_font_face: sym(cairo, b"cairo_select_font_face\0")?,
                cairo_set_font_size: sym(cairo, b"cairo_set_font_size\0")?,
                cairo_move_to: sym(cairo, b"cairo_move_to\0")?,
                cairo_show_text: sym(cairo, b"cairo_show_text\0")?,
            })
        }
    }
}

fn rgb_to_cairo(c: Rgb) -> (f64, f64, f64) {
    (
        f64::from(c.r) / 255.0,
        f64::from(c.g) / 255.0,
        f64::from(c.b) / 255.0,
    )
}

/// Computes fold regions for a Linux tab (bounded to avoid OOM on giant files).
pub(crate) fn tab_fold_regions(text: &str, path: Option<&str>) -> Vec<FoldRegion> {
    if text.len() > MAX_GUTTER_FOLD_BYTES {
        return Vec::new();
    }
    detect_fold_regions(text, path)
}

/// Returns the authoritative full text for `tab` (preserving hidden folded lines).
pub(crate) unsafe fn tab_full_text(gtk: &crate::linux::gtk_ffi::GtkLib, tab: &LinuxTab) -> String {
    if !tab.fold.collapsed_lines().is_empty() {
        tab.full_text.clone()
    } else {
        gtk.read_buffer((gtk.gtk_text_view_get_buffer)(tab.src_view))
    }
}

/// Returns the authoritative full document text for `tab`, reconciling edits if folded.
pub(crate) fn reconcile_linux_edit(tab: &mut LinuxTab, edited_visible: &str) -> String {
    if tab.fold.collapsed_lines().is_empty() {
        if crate::linux::large_file_gtk::is_large_file(edited_visible.len()) {
            tab.full_text.clear();
            return edited_visible.to_owned();
        }
        tab.full_text = edited_visible.to_owned();
        return tab.full_text.clone();
    }
    let path = tab.path.clone();
    let merged = reconcile_projected_edit(
        &tab.full_text,
        edited_visible,
        &mut tab.fold,
        path.as_deref(),
    );
    tab.full_text = merged.clone();
    merged
}

/// Re-projects `tab.full_text` into `tab.src_view` according to `tab.fold` without triggering
/// a spurious `changed` signal.
pub(crate) unsafe fn reload_projected_buffer(app: &mut LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let regions = tab_fold_regions(&tab.full_text, tab.path.as_deref());
    let projected = if !tab.fold.collapsed_lines().is_empty() {
        project_editable_view(&tab.full_text, &regions, &tab.fold).text
    } else {
        tab.full_text.clone()
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    {
        let _suppress = crate::linux::gtk_ffi::SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, &projected);
        source_highlight::apply_live_syntax(
            &app.gtk,
            src_buf,
            tab.path.as_deref(),
            &projected,
            app.theme,
        );
    }
    queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
}

pub(crate) unsafe fn queue_gutter_redraw(app: &LinuxApp, idx: usize) {
    let (Some(ffi), Some(tab)) = (&app.gutter_ffi, app.tabs.get(idx)) else {
        return;
    };
    if !tab.gutter_area.is_null() {
        (ffi.gtk_widget_queue_draw)(tab.gutter_area);
    }
}

/// Creates a `GtkDrawingArea` fold gutter packed alongside `src_scroll` and wires signals.
pub(crate) unsafe fn build_gutter_widget(
    app: &LinuxApp,
    src_scroll: GtkWidget,
    app_ptr: GPointer,
) -> (GtkWidget, GtkWidget) {
    let wrap = (app.gtk.gtk_box_new)(crate::linux::gtk_ffi::GTK_ORIENTATION_HORIZONTAL, 0);
    let mut gutter_area = std::ptr::null_mut();
    if let Some(ref ffi) = app.gutter_ffi {
        gutter_area = (ffi.gtk_drawing_area_new)();
        (app.gtk.gtk_widget_set_size_request)(gutter_area, GUTTER_WIDTH_PX, -1);
        (ffi.gtk_widget_add_events)(gutter_area, GDK_BUTTON_PRESS_MASK);
        app.gtk.connect(
            gutter_area,
            "draw",
            std::mem::transmute::<
                unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int,
                GCallback,
            >(on_gutter_draw),
            app_ptr,
        );
        app.gtk.connect(
            gutter_area,
            "button-press-event",
            std::mem::transmute::<
                unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int,
                GCallback,
            >(on_gutter_click),
            app_ptr,
        );
        let vadj = (ffi.gtk_scrolled_window_get_vadjustment)(src_scroll);
        if !vadj.is_null() {
            app.gtk.connect(
                vadj,
                "value-changed",
                std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
                    on_scroll_changed,
                ),
                app_ptr,
            );
        }
        (app.gtk.gtk_box_pack_start)(wrap, gutter_area, 0, 0, 0);
    }
    (app.gtk.gtk_box_pack_start)(wrap, src_scroll, 1, 1, 0);
    (wrap, gutter_area)
}

unsafe extern "C" fn on_scroll_changed(_adj: GPointer, data: GPointer) {
    let app = &*(data as *const LinuxApp);
    if let Some(idx) = app.active_index() {
        queue_gutter_redraw(app, idx);
    }
}

unsafe extern "C" fn on_gutter_draw(widget: GPointer, cr: GPointer, data: GPointer) -> c_int {
    let app = &*(data as *const LinuxApp);
    let Some(ref ffi) = app.gutter_ffi else {
        return 0;
    };
    let Some(tab) = app.tabs.iter().find(|t| t.gutter_area == widget) else {
        return 0;
    };
    let w = f64::from((ffi.gtk_widget_get_allocated_width)(widget));
    let h = f64::from((ffi.gtk_widget_get_allocated_height)(widget));
    let pal = SemanticPalette::for_theme(app.theme, true);
    let (bg_r, bg_g, bg_b) = rgb_to_cairo(pal.pane_bg);
    (ffi.cairo_set_source_rgb)(cr, bg_r, bg_g, bg_b);
    (ffi.cairo_paint)(cr);
    let (br_r, br_g, br_b) = rgb_to_cairo(pal.divider);
    (ffi.cairo_set_source_rgb)(cr, br_r, br_g, br_b);
    (ffi.cairo_rectangle)(cr, (w - 1.0).max(0.0), 0.0, 1.0, h);
    (ffi.cairo_fill)(cr);

    let buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
    let line_count = (ffi.gtk_text_buffer_get_line_count)(buf).max(1) as usize;
    let regions = tab_fold_regions(&tab.full_text, tab.path.as_deref());
    let vis_map = visible_source_line_map(&tab.full_text, &regions, &tab.fold);

    let mut top_buf_y: c_int = 0;
    let mut dummy_x: c_int = 0;
    (app.gtk.gtk_text_view_window_to_buffer_coords)(
        tab.src_view,
        GTK_TEXT_WINDOW_TEXT,
        0,
        0,
        &mut dummy_x,
        &mut top_buf_y,
    );
    let mut start_iter = GtkTextIter::zeroed();
    let mut line_top: c_int = 0;
    (ffi.gtk_text_view_get_line_at_y)(tab.src_view, &mut start_iter, top_buf_y, &mut line_top);
    let first_vis = (ffi.gtk_text_iter_get_line)(&start_iter).max(0) as usize;

    let (mut_r, mut_g, mut_b) = rgb_to_cairo(pal.text_secondary);
    let (acc_r, acc_g, acc_b) = rgb_to_cairo(pal.accent);
    let font_sz = (11.5 * f64::from(app.zoom_pct) / 100.0).clamp(8.0, 22.0);
    (ffi.cairo_select_font_face)(cr, cstr("monospace").as_ptr(), 0, 0);
    (ffi.cairo_set_font_size)(cr, font_sz);

    for vis_line in first_vis..line_count {
        let mut iter = GtkTextIter::zeroed();
        (ffi.gtk_text_buffer_get_iter_at_line)(buf, &mut iter, vis_line as c_int);
        let mut by: c_int = 0;
        let mut lh: c_int = 0;
        (ffi.gtk_text_view_get_line_yrange)(tab.src_view, &iter, &mut by, &mut lh);
        let mut wx: c_int = 0;
        let mut wy: c_int = 0;
        (ffi.gtk_text_view_buffer_to_window_coords)(
            tab.src_view,
            GTK_TEXT_WINDOW_TEXT,
            0,
            by,
            &mut wx,
            &mut wy,
        );
        if f64::from(wy) > h {
            break;
        }
        let src_line = vis_map.get(vis_line).copied().unwrap_or(vis_line);
        if tab.multi_cursor.is_multi()
            && tab.multi_cursor.carets().iter().any(|c| c.line == src_line)
        {
            (ffi.cairo_set_source_rgb)(cr, acc_r, acc_g, acc_b);
            (ffi.cairo_rectangle)(
                cr,
                0.0,
                f64::from(wy) + 1.0,
                3.0,
                f64::from(lh.max(4)) - 2.0,
            );
            (ffi.cairo_fill)(cr);
        }
        let baseline = f64::from(wy) + f64::from(lh).min(font_sz * 1.4) * 0.78;
        let num_str = cstr(&format!("{:>4}", src_line + 1));
        (ffi.cairo_set_source_rgb)(cr, mut_r, mut_g, mut_b);
        (ffi.cairo_move_to)(cr, 4.0, baseline);
        (ffi.cairo_show_text)(cr, num_str.as_ptr());

        if regions
            .binary_search_by_key(&src_line, |r| r.start_line)
            .is_ok()
        {
            let collapsed = tab.fold.is_collapsed(src_line);
            if collapsed {
                (ffi.cairo_set_source_rgb)(cr, acc_r, acc_g, acc_b);
            } else {
                (ffi.cairo_set_source_rgb)(cr, mut_r, mut_g, mut_b);
            }
            let glyph = cstr(if collapsed { "▸" } else { "▾" });
            (ffi.cairo_move_to)(cr, (w - 15.0).max(28.0), baseline);
            (ffi.cairo_show_text)(cr, glyph.as_ptr());
        }
    }
    0
}

unsafe extern "C" fn on_gutter_click(widget: GPointer, ev: GPointer, data: GPointer) -> c_int {
    let app = &mut *(data as *mut LinuxApp);
    let Some(ref ffi) = app.gutter_ffi else {
        return 0;
    };
    let Some(idx) = app.tabs.iter().position(|t| t.gutter_area == widget) else {
        return 0;
    };
    let mut btn: c_uint = 0;
    if (app.gtk.gdk_event_get_button)(ev, &mut btn) == 0 || btn != 1 {
        return 0;
    }
    let mut x = 0.0f64;
    let mut y = 0.0f64;
    if (app.gtk.gdk_event_get_coords)(ev, &mut x, &mut y) == 0 {
        return 0;
    }
    let mut bx: c_int = 0;
    let mut by: c_int = 0;
    (app.gtk.gtk_text_view_window_to_buffer_coords)(
        app.tabs[idx].src_view,
        GTK_TEXT_WINDOW_TEXT,
        0,
        y as c_int,
        &mut bx,
        &mut by,
    );
    let mut iter = GtkTextIter::zeroed();
    let mut line_top: c_int = 0;
    (ffi.gtk_text_view_get_line_at_y)(app.tabs[idx].src_view, &mut iter, by, &mut line_top);
    let vis_line = (ffi.gtk_text_iter_get_line)(&iter).max(0) as usize;

    let regions = tab_fold_regions(&app.tabs[idx].full_text, app.tabs[idx].path.as_deref());
    let vis_map = visible_source_line_map(&app.tabs[idx].full_text, &regions, &app.tabs[idx].fold);
    let src_line = vis_map.get(vis_line).copied().unwrap_or(vis_line);
    if regions
        .binary_search_by_key(&src_line, |r| r.start_line)
        .is_ok()
    {
        if let Some(collapsed) = app.tabs[idx].fold.toggle_at(&regions, src_line) {
            app.status_notice = Some(format!(
                "{} fold at line {}",
                if collapsed { "Collapsed" } else { "Expanded" },
                src_line + 1
            ));
            reload_projected_buffer(app, idx);
            return 1;
        }
    }
    0
}

/// Toggles the enclosing fold region at the active editor cursor (`Ctrl+Shift+[`).
pub(crate) unsafe fn toggle_fold_at_cursor(app: &mut LinuxApp) {
    let (Some(idx), Some(ref ffi)) = (app.active_index(), &app.gutter_ffi) else {
        return;
    };
    let buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    let mark = (app.gtk.gtk_text_buffer_get_insert)(buf);
    let mut iter = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut iter, mark);
    let vis_line = (ffi.gtk_text_iter_get_line)(&iter).max(0) as usize;
    let regions = tab_fold_regions(&app.tabs[idx].full_text, app.tabs[idx].path.as_deref());
    let vis_map = visible_source_line_map(&app.tabs[idx].full_text, &regions, &app.tabs[idx].fold);
    let src_line = vis_map.get(vis_line).copied().unwrap_or(vis_line);
    if let Some(collapsed) = app.tabs[idx].fold.toggle_at(&regions, src_line) {
        app.status_notice = Some(format!(
            "{} fold at line {}",
            if collapsed { "Collapsed" } else { "Expanded" },
            src_line + 1
        ));
        reload_projected_buffer(app, idx);
    }
}

/// Unfolds all collapsed regions in the active Linux tab (`Ctrl+Shift+]`).
pub(crate) unsafe fn unfold_all_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        app.tabs[idx].fold.unfold_all();
        app.status_notice = Some("Unfolded all regions".to_owned());
        reload_projected_buffer(app, idx);
    }
}

/// Helper to read UTF-8 clipboard text on Linux GTK 3.
pub(crate) unsafe fn read_gtk_clipboard(app: &LinuxApp) -> Option<String> {
    let ffi = app.gutter_ffi.as_ref()?;
    let disp = (app.gtk.gdk_display_get_default)();
    if disp.is_null() {
        return None;
    }
    let cb = (app.gtk.gtk_clipboard_get_default)(disp);
    if cb.is_null() {
        return None;
    }
    let raw = (ffi.gtk_clipboard_wait_for_text)(cb);
    if raw.is_null() {
        return None;
    }
    let out = CStr::from_ptr(raw).to_string_lossy().into_owned();
    (app.gtk.g_free)(raw.cast());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::code_fold::FoldState;
    use notezero::core::settings::ThemeMode;

    #[test]
    fn linux_fold_gutter_lossless_projection_and_reconcile() {
        let src = "fn a() {\n    let x = 1;\n    let y = 2;\n}\nfn b() {\n    let z = 3;\n}\n";
        let regions = tab_fold_regions(src, Some("demo.rs"));
        assert_eq!(regions.len(), 2);
        let mut fold = FoldState::default();
        assert_eq!(fold.toggle_at(&regions, regions[0].start_line), Some(true));
        let proj = project_editable_view(src, &regions, &fold);
        assert!(proj.text.contains("fn a() {"));
        assert!(!proj.text.contains("let x = 1;"));
        let edited = proj.text.replace("let z = 3;", "let z = 99;");
        let merged = reconcile_projected_edit(src, &edited, &mut fold, Some("demo.rs"));
        assert!(merged.contains("let x = 1;"));
        assert!(merged.contains("let y = 2;"));
        assert!(merged.contains("let z = 99;"));
    }

    #[test]
    fn linux_gutter_palette_rgb_stays_in_unit_range() {
        for mode in [ThemeMode::Dark, ThemeMode::Light, ThemeMode::Paper] {
            let pal = SemanticPalette::for_theme(mode, true);
            let (r, g, b) = rgb_to_cairo(pal.accent);
            assert!((0.0..=1.0).contains(&r));
            assert!((0.0..=1.0).contains(&g));
            assert!((0.0..=1.0).contains(&b));
        }
    }
}
