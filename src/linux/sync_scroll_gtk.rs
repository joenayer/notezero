//! Bidirectional split-view synchronized scrolling for Linux GTK 3 using `core::sync_scroll`.
//!
//! Dynamically loads `GtkScrolledWindow` / `GtkAdjustment` symbols from `libgtk-3.so.0` via
//! `dlopen`/`dlsym` (zero extra crates, zero Win64 PE delta) and maps vertical scroll offsets
//! proportionally between the Source editor and Reader View panes with RAII re-entrancy guards.

use std::ffi::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use notezero::core::settings::ReaderMode;
use notezero::core::sync_scroll::SyncScrollGuard;

use crate::linux::gtk_ffi::{is_change_suppressed, GCallback, GPointer, GtkWidget};
use crate::linux::LinuxApp;

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

#[derive(Clone, Copy)]
struct ScrollFfi {
    gtk_scrolled_window_get_vadjustment: unsafe extern "C" fn(GtkWidget) -> GPointer,
    gtk_adjustment_get_value: unsafe extern "C" fn(GPointer) -> f64,
    gtk_adjustment_get_lower: unsafe extern "C" fn(GPointer) -> f64,
    gtk_adjustment_get_upper: unsafe extern "C" fn(GPointer) -> f64,
    gtk_adjustment_get_page_size: unsafe extern "C" fn(GPointer) -> f64,
    gtk_adjustment_set_value: unsafe extern "C" fn(GPointer, f64),
}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &[u8]) -> Option<T> {
    let ptr = dlsym(handle, name.as_ptr().cast());
    if ptr.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy::<*mut c_void, T>(&ptr))
    }
}

fn scroll_ffi() -> Option<&'static ScrollFfi> {
    static CELL: OnceLock<Option<ScrollFfi>> = OnceLock::new();
    CELL.get_or_init(|| unsafe {
        let handle = dlopen(c"libgtk-3.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL);
        if handle.is_null() {
            return None;
        }
        Some(ScrollFfi {
            gtk_scrolled_window_get_vadjustment: load_sym(
                handle,
                b"gtk_scrolled_window_get_vadjustment\0",
            )?,
            gtk_adjustment_get_value: load_sym(handle, b"gtk_adjustment_get_value\0")?,
            gtk_adjustment_get_lower: load_sym(handle, b"gtk_adjustment_get_lower\0")?,
            gtk_adjustment_get_upper: load_sym(handle, b"gtk_adjustment_get_upper\0")?,
            gtk_adjustment_get_page_size: load_sym(handle, b"gtk_adjustment_get_page_size\0")?,
            gtk_adjustment_set_value: load_sym(handle, b"gtk_adjustment_set_value\0")?,
        })
    })
    .as_ref()
}

static SYNC_SCROLL_DEPTH: AtomicUsize = AtomicUsize::new(0);

/// RAII guard preventing bidirectional GTK `"value-changed"` re-entrancy feedback loops.
pub(crate) struct SyncScrollReentrancyGuard(std::marker::PhantomData<*const ()>);

impl SyncScrollReentrancyGuard {
    pub(crate) fn enter() -> Self {
        SYNC_SCROLL_DEPTH.fetch_add(1, Ordering::SeqCst);
        Self(std::marker::PhantomData)
    }
}

impl Drop for SyncScrollReentrancyGuard {
    fn drop(&mut self) {
        SYNC_SCROLL_DEPTH.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Returns `true` while a programmatic synchronized scroll adjustment is in progress.
pub(crate) fn is_sync_scroll_suppressed() -> bool {
    SYNC_SCROLL_DEPTH.load(Ordering::SeqCst) > 0
}

/// Snapshot of a `GtkAdjustment` vertical scroll range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollRange {
    pub(crate) value: f64,
    pub(crate) lower: f64,
    pub(crate) upper: f64,
    pub(crate) page_size: f64,
}

impl ScrollRange {
    fn is_valid(self) -> bool {
        self.value.is_finite()
            && self.lower.is_finite()
            && self.upper.is_finite()
            && self.page_size.is_finite()
            && (self.upper - self.lower).is_finite()
            && self.upper >= self.lower
            && self.page_size >= 0.0
    }

    fn max_scroll(self) -> f64 {
        (self.upper - self.lower - self.page_size).max(0.0)
    }
}

fn clamp_px_i32(v: f64) -> i32 {
    if !v.is_finite() || v <= 0.0 {
        0
    } else if v >= i32::MAX as f64 {
        i32::MAX
    } else {
        v.round() as i32
    }
}

/// Computes the target destination `GtkAdjustment` value for a split-view scroll sync event
/// using `notezero::core::sync_scroll::SyncScrollGuard`.
///
/// Returns `None` if coordinates are non-finite/overflowing, if the destination pane has no
/// scrollable range, or if `SyncScrollGuard` suppresses a duplicate/reciprocal/locked offset.
/// When the source pane shrinks to fit its viewport (`src.max_scroll() < 1.0`), syncs the
/// destination back to `dst.lower` so it is never stranded mid-document.
pub(crate) fn compute_synced_scroll_value(
    guard: &mut SyncScrollGuard,
    from_source: bool,
    src: ScrollRange,
    dst: ScrollRange,
) -> Option<f64> {
    if !src.is_valid() || !dst.is_valid() || dst.max_scroll() < 1.0 {
        return None;
    }
    let src_pos = if src.max_scroll() < 1.0 {
        0
    } else {
        clamp_px_i32((src.value - src.lower).max(0.0))
    };
    let src_content = clamp_px_i32(src.upper - src.lower);
    let src_page = clamp_px_i32(src.page_size).max(1);
    let dst_content = clamp_px_i32(dst.upper - dst.lower);
    let dst_page = clamp_px_i32(dst.page_size).max(1);

    let target_offset = if from_source {
        guard.sync_from_editor(src_pos, src_content, src_page, dst_content, dst_page)?
    } else {
        guard.sync_from_reader(src_pos, src_content, src_page, dst_content, dst_page)?
    };
    let dst_max = (dst.upper - dst.page_size).max(dst.lower);
    Some((dst.lower + target_offset as f64).clamp(dst.lower, dst_max))
}

unsafe fn read_adjustment(ffi: &ScrollFfi, adj: GPointer) -> ScrollRange {
    ScrollRange {
        value: (ffi.gtk_adjustment_get_value)(adj),
        lower: (ffi.gtk_adjustment_get_lower)(adj),
        upper: (ffi.gtk_adjustment_get_upper)(adj),
        page_size: (ffi.gtk_adjustment_get_page_size)(adj),
    }
}

/// Connects bidirectional `"value-changed"` signals on a tab's Source and Reader scrollbars.
pub(crate) unsafe fn connect_tab_sync_scroll(
    app: &LinuxApp,
    src_scroll: GtkWidget,
    rdr_scroll: GtkWidget,
    self_ptr: GPointer,
) {
    let Some(ffi) = scroll_ffi() else {
        return;
    };
    let src_adj = (ffi.gtk_scrolled_window_get_vadjustment)(src_scroll);
    let rdr_adj = (ffi.gtk_scrolled_window_get_vadjustment)(rdr_scroll);
    if !src_adj.is_null() {
        app.gtk.connect(
            src_adj,
            "value-changed",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
                on_src_vadj_changed,
            ),
            self_ptr,
        );
    }
    if !rdr_adj.is_null() {
        app.gtk.connect(
            rdr_adj,
            "value-changed",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
                on_rdr_vadj_changed,
            ),
            self_ptr,
        );
    }
}

unsafe fn handle_vadj_changed(adj: GPointer, data: GPointer, from_source: bool) {
    if data.is_null() || adj.is_null() || is_sync_scroll_suppressed() || is_change_suppressed() {
        return;
    }
    let Some(ffi) = scroll_ffi() else {
        return;
    };
    // Compute `(dst_adj, target)` and release `&mut LinuxApp` BEFORE invoking GTK FFI.
    let pending: Option<(GPointer, f64)> = {
        let app = &mut *(data as *mut LinuxApp);
        if !app.sync_scroll_enabled || app.mode != ReaderMode::Split {
            return;
        }
        let Some(idx) = app.active_index() else {
            return;
        };
        let Some(tab) = app.tabs.get_mut(idx) else {
            return;
        };
        let src_adj = (ffi.gtk_scrolled_window_get_vadjustment)(tab.src_scroll);
        let rdr_adj = (ffi.gtk_scrolled_window_get_vadjustment)(tab.rdr_scroll);
        let expected = if from_source { src_adj } else { rdr_adj };
        let dst_adj = if from_source { rdr_adj } else { src_adj };
        if expected != adj || dst_adj.is_null() {
            return;
        }
        let src_range = read_adjustment(ffi, adj);
        let dst_range = read_adjustment(ffi, dst_adj);
        compute_synced_scroll_value(
            &mut tab.sync_scroll_guard,
            from_source,
            src_range,
            dst_range,
        )
        .filter(|&target| (target - dst_range.value).abs() >= 0.5)
        .map(|target| (dst_adj, target))
    };
    if let Some((dst_adj, target)) = pending {
        let _guard = SyncScrollReentrancyGuard::enter();
        (ffi.gtk_adjustment_set_value)(dst_adj, target);
    }
}

unsafe extern "C" fn on_src_vadj_changed(adj: GPointer, data: GPointer) {
    handle_vadj_changed(adj, data, true);
}

unsafe extern "C" fn on_rdr_vadj_changed(adj: GPointer, data: GPointer) {
    handle_vadj_changed(adj, data, false);
}

/// Immediately aligns the active tab's Reader pane to the Source pane when Split Sync Scroll is ON.
unsafe fn align_active_tab_now(app: &mut LinuxApp) {
    if !app.sync_scroll_enabled || app.mode != ReaderMode::Split {
        return;
    }
    let Some(ffi) = scroll_ffi() else {
        return;
    };
    let pending: Option<(GPointer, f64)> = {
        let Some(idx) = app.active_index() else {
            return;
        };
        let Some(tab) = app.tabs.get_mut(idx) else {
            return;
        };
        let src_adj = (ffi.gtk_scrolled_window_get_vadjustment)(tab.src_scroll);
        let rdr_adj = (ffi.gtk_scrolled_window_get_vadjustment)(tab.rdr_scroll);
        if src_adj.is_null() || rdr_adj.is_null() {
            return;
        }
        let src_range = read_adjustment(ffi, src_adj);
        let dst_range = read_adjustment(ffi, rdr_adj);
        compute_synced_scroll_value(&mut tab.sync_scroll_guard, true, src_range, dst_range)
            .filter(|&t| (t - dst_range.value).abs() >= 0.5)
            .map(|t| (rdr_adj, t))
    };
    if let Some((rdr_adj, target)) = pending {
        let _guard = SyncScrollReentrancyGuard::enter();
        (ffi.gtk_adjustment_set_value)(rdr_adj, target);
    }
}

/// Toggles split-view synchronized scrolling, resets tab scroll guards, aligns the active tab
/// when enabled, persists `settings.ini`, and displays a transient status-bar notice.
pub(crate) unsafe fn toggle_sync_scroll(app: &mut LinuxApp) {
    app.sync_scroll_enabled = !app.sync_scroll_enabled;
    for tab in &mut app.tabs {
        tab.sync_scroll_guard.reset();
    }
    if app.sync_scroll_enabled {
        align_active_tab_now(app);
    }
    crate::linux::settings_io_gtk::persist_settings(app);
    let msg = if app.sync_scroll_enabled {
        "Sync Scroll: ON"
    } else {
        "Sync Scroll: OFF"
    };
    crate::linux::reader_interactive::set_status_notice(app, msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_sync_scroll_math_reentrancy_and_guards() {
        let mut guard = SyncScrollGuard::new();
        let src_base = ScrollRange {
            value: 0.0,
            lower: 0.0,
            upper: 1000.0,
            page_size: 200.0,
        };
        let dst_base = ScrollRange {
            value: 0.0,
            lower: 0.0,
            upper: 2200.0,
            page_size: 200.0,
        };

        // 1. Source -> Reader proportional sync at 0%, 50%, 100% + duplicate suppression.
        assert_eq!(
            compute_synced_scroll_value(&mut guard, true, src_base, dst_base),
            Some(0.0)
        );
        assert_eq!(
            compute_synced_scroll_value(&mut guard, true, src_base, dst_base),
            None
        );
        let src_mid = ScrollRange {
            value: 400.0,
            ..src_base
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, true, src_mid, dst_base),
            Some(1000.0)
        );
        // Cross-direction echo suppression: immediate Reader -> Source at 1000.0 is suppressed.
        let rdr_echo = ScrollRange {
            value: 1000.0,
            ..dst_base
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, false, rdr_echo, src_mid),
            None
        );
        let src_end = ScrollRange {
            value: 800.0,
            ..src_base
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, true, src_end, dst_base),
            Some(2000.0)
        );

        // 2. Reader -> Source proportional sync + non-zero lower offset + OOB value clamping.
        guard.reset();
        let rdr_mid = ScrollRange {
            value: 1010.0,
            lower: 10.0,
            upper: 2210.0,
            page_size: 200.0,
        };
        let src_offset = ScrollRange {
            value: 20.0,
            lower: 20.0,
            upper: 1020.0,
            page_size: 200.0,
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, false, rdr_mid, src_offset),
            Some(420.0)
        );
        let rdr_below = ScrollRange {
            value: -50.0,
            ..rdr_mid
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, false, rdr_below, src_offset),
            Some(20.0)
        );
        let rdr_above = ScrollRange {
            value: 9999.0,
            ..rdr_mid
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, false, rdr_above, src_offset),
            Some(820.0)
        );

        // 3. Shrinking source (non-scrollable) syncs scrollable dst back to dst.lower (never strands).
        guard.reset();
        let shrunk_src = ScrollRange {
            value: 0.0,
            lower: 0.0,
            upper: 150.0,
            page_size: 200.0,
        };
        let stranded_dst = ScrollRange {
            value: 900.0,
            ..dst_base
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, true, shrunk_src, stranded_dst),
            Some(0.0)
        );

        // 4. Unscrollable destination (exact zero range) & non-finite/overflowing inputs return None.
        let exact_zero_dst = ScrollRange {
            value: 0.0,
            lower: 0.0,
            upper: 200.0,
            page_size: 200.0,
        };
        assert_eq!(
            compute_synced_scroll_value(&mut guard, true, src_mid, exact_zero_dst),
            None
        );
        for bad in [
            ScrollRange {
                value: f64::NAN,
                ..src_base
            },
            ScrollRange {
                lower: f64::NEG_INFINITY,
                ..src_base
            },
            ScrollRange {
                upper: f64::INFINITY,
                ..src_base
            },
            ScrollRange {
                page_size: f64::NAN,
                ..src_base
            },
            ScrollRange {
                value: 0.0,
                lower: -f64::MAX,
                upper: f64::MAX,
                page_size: 100.0,
            },
        ] {
            assert_eq!(
                compute_synced_scroll_value(&mut guard, true, bad, dst_base),
                None
            );
        }

        // 5. RAII SyncScrollReentrancyGuard supports nested enter/drop and unwinds cleanly on panic.
        assert!(!is_sync_scroll_suppressed());
        {
            let _outer = SyncScrollReentrancyGuard::enter();
            assert!(is_sync_scroll_suppressed());
            {
                let _inner = SyncScrollReentrancyGuard::enter();
                assert!(is_sync_scroll_suppressed());
            }
            assert!(is_sync_scroll_suppressed());
        }
        assert!(!is_sync_scroll_suppressed());
        let panicked = std::panic::catch_unwind(|| {
            let _g = SyncScrollReentrancyGuard::enter();
            assert!(is_sync_scroll_suppressed());
            panic!("intentional unwind check");
        });
        assert!(panicked.is_err());
        assert!(!is_sync_scroll_suppressed());
    }
}
