//! Owner-drawn Windows 11 Fluent 2 tab strip layout, state, hit-testing, and tooltips.

use windows_sys::Win32::Foundation::RECT;

pub use crate::win32::tab_bar_paint::{paint_tab_bar, TabBarPaintCtx};
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::settings::ReaderMode;

#[derive(Debug, Clone)]
pub struct TabSummary {
    pub title: String,
    pub full_path: Option<String>,
    pub badge: &'static str,
    pub dirty: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabHit {
    #[default]
    None,
    ToggleOutline,
    CopyRichText,
    ScrollLeft,
    ScrollRight,
    SelectTab(usize),
    CloseTab(usize),
    NewTab,
    SetMode(ReaderMode),
}

#[derive(Default)]
pub struct TabBarState {
    pub scroll_offset: usize,
    pub hover: TabHit,
    pub pressed: TabHit,
    pub middle_pressed: TabHit,
    pub drag_tab: Option<(usize, i32, i32)>,
    pub drag_tear_off: bool,
}

impl TabBarState {
    pub fn scroll_by(&mut self, delta: isize, visible_slots: usize, tab_count: usize) -> bool {
        let slots = visible_slots.max(1);
        let max_off = tab_count.saturating_sub(slots);
        let next = (self.scroll_offset as isize + delta).clamp(0, max_off as isize) as usize;
        let changed = next != self.scroll_offset;
        self.scroll_offset = next;
        changed
    }

    pub fn ensure_visible(&mut self, active: usize, visible_slots: usize, tab_count: usize) {
        if tab_count == 0 {
            self.scroll_offset = 0;
            return;
        }
        let slots = visible_slots.max(1);
        if active < self.scroll_offset {
            self.scroll_offset = active;
        } else if active >= self.scroll_offset + slots {
            self.scroll_offset = active + 1 - slots;
        }
        let max_off = tab_count.saturating_sub(slots);
        if self.scroll_offset > max_off {
            self.scroll_offset = max_off;
        }
    }
}

pub(crate) struct VisibleTabRect {
    pub(crate) index: usize,
    pub(crate) tab_rect: RECT,
    pub(crate) close_rect: RECT,
}

pub(crate) struct TabLayout {
    pub(crate) outline_rect: RECT,
    pub(crate) scroll_left_rect: Option<RECT>,
    pub(crate) scroll_right_rect: Option<RECT>,
    pub(crate) visible_tabs: Vec<VisibleTabRect>,
    pub(crate) visible_slots: usize,
    pub(crate) add_rect: RECT,
    pub(crate) copy_rich_rect: RECT,
    pub(crate) pill_track_rect: RECT,
    pub(crate) pill_rects: [(ReaderMode, RECT); 3],
    pub(crate) compact: bool,
}

pub(crate) fn compute_layout(
    rect: RECT,
    tab_count: usize,
    scroll_offset: usize,
    metrics: &LayoutMetrics,
) -> TabLayout {
    let dpi = metrics.dpi;
    let width = (rect.right - rect.left).max(0);
    let compact = width < metrics.compact_tab_breakpoint;

    let pad_x = scale_dp(8, dpi);
    let gap = scale_dp(6, dpi);
    let btn_h = metrics.min_hit_target.min((rect.bottom - rect.top).max(1));
    let btn_top = rect.top + ((rect.bottom - rect.top) - btn_h) / 2;
    let btn_bottom = btn_top + btn_h;

    let outline_w = if compact {
        metrics.min_hit_target
    } else {
        scale_dp(86, dpi).max(metrics.min_hit_target)
    };
    let copy_w = if compact {
        metrics.min_hit_target
    } else {
        scale_dp(96, dpi).max(metrics.min_hit_target)
    };
    let pill_w = if compact {
        scale_dp(126, dpi)
    } else {
        scale_dp(198, dpi)
    };
    let add_w = metrics.min_hit_target;
    let scroll_btn_w = metrics.min_hit_target;

    let outline_rect = RECT {
        left: rect.left + pad_x,
        top: btn_top,
        right: rect.left + pad_x + outline_w,
        bottom: btn_bottom,
    };

    let pill_right = rect.right - pad_x;
    let pill_left = (pill_right - pill_w).max(outline_rect.right + scale_dp(72, dpi));
    let pill_track_rect = RECT {
        left: pill_left,
        top: btn_top,
        right: pill_right,
        bottom: btn_bottom,
    };
    let seg_w = (pill_right - pill_left) / 3;
    let pill_rects = [
        (
            ReaderMode::Reader,
            RECT {
                left: pill_left,
                top: btn_top,
                right: pill_left + seg_w,
                bottom: btn_bottom,
            },
        ),
        (
            ReaderMode::Split,
            RECT {
                left: pill_left + seg_w,
                top: btn_top,
                right: pill_left + seg_w * 2,
                bottom: btn_bottom,
            },
        ),
        (
            ReaderMode::Source,
            RECT {
                left: pill_left + seg_w * 2,
                top: btn_top,
                right: pill_right,
                bottom: btn_bottom,
            },
        ),
    ];

    let hide_copy = width < scale_dp(560, dpi);
    let copy_rich_rect = if hide_copy {
        RECT {
            left: pill_left - gap,
            top: btn_top,
            right: pill_left - gap,
            bottom: btn_bottom,
        }
    } else {
        RECT {
            left: (pill_left - gap - copy_w).max(outline_rect.right + scale_dp(40, dpi)),
            top: btn_top,
            right: (pill_left - gap).max(outline_rect.right + scale_dp(40, dpi)),
            bottom: btn_bottom,
        }
    };

    let tabs_zone_left = outline_rect.right + gap;
    let tabs_zone_right = if hide_copy {
        (pill_left - gap).max(tabs_zone_left)
    } else {
        (copy_rich_rect.left - gap).max(tabs_zone_left)
    };
    let min_tab_w = scale_dp(96, dpi);
    let max_tab_w = scale_dp(216, dpi);
    let total_avail = (tabs_zone_right - tabs_zone_left - add_w - gap).max(0);
    let overflowing = tab_count > 1 && (tab_count as i32) * min_tab_w > total_avail;

    let (tabs_start, tabs_end, scroll_left_rect, scroll_right_rect) = if overflowing {
        let sl = RECT {
            left: tabs_zone_left,
            top: btn_top,
            right: (tabs_zone_left + scroll_btn_w).min(tabs_zone_right),
            bottom: btn_bottom,
        };
        let sr_right = (tabs_zone_right - add_w - scale_dp(4, dpi)).max(sl.right);
        let sr = RECT {
            left: (sr_right - scroll_btn_w).max(sl.right),
            top: btn_top,
            right: sr_right,
            bottom: btn_bottom,
        };
        (
            sl.right + scale_dp(2, dpi),
            (sr.left - scale_dp(2, dpi)).max(sl.right),
            Some(sl),
            Some(sr),
        )
    } else {
        (
            tabs_zone_left,
            (tabs_zone_right - add_w - scale_dp(4, dpi)).max(tabs_zone_left),
            None,
            None,
        )
    };

    let avail_tabs_w = (tabs_end - tabs_start).max(0);
    let visible_slots = if tab_count == 0 || avail_tabs_w <= 0 {
        1
    } else if overflowing {
        (avail_tabs_w / min_tab_w).max(1) as usize
    } else {
        tab_count
    };
    let clamped_offset = scroll_offset.min(tab_count.saturating_sub(visible_slots));
    let shown_count = tab_count.saturating_sub(clamped_offset).min(visible_slots);
    let tab_w = if shown_count == 0 {
        scale_dp(160, dpi)
    } else {
        (avail_tabs_w / shown_count as i32).clamp(scale_dp(72, dpi), max_tab_w)
    };

    let tab_top = rect.top + scale_dp(4, dpi);
    let close_w = metrics
        .min_hit_target
        .min((tab_w / 3).max(scale_dp(24, dpi)));
    let mut visible_tabs = Vec::with_capacity(shown_count);
    let mut x = tabs_start;
    for idx in clamped_offset..(clamped_offset + shown_count) {
        let right = (x + tab_w - scale_dp(3, dpi)).min(tabs_end);
        if right <= x + scale_dp(24, dpi) {
            break;
        }
        let tr = RECT {
            left: x,
            top: tab_top,
            right,
            bottom: rect.bottom,
        };
        let close_h = (tr.bottom - tr.top - scale_dp(6, dpi)).clamp(scale_dp(18, dpi), btn_h);
        let close_top = tr.top + ((tr.bottom - tr.top) - close_h) / 2;
        let cr = RECT {
            left: (tr.right - close_w).max(tr.left + scale_dp(12, dpi)),
            top: close_top,
            right: tr.right,
            bottom: close_top + close_h,
        };
        visible_tabs.push(VisibleTabRect {
            index: idx,
            tab_rect: tr,
            close_rect: cr,
        });
        x += tab_w;
    }

    let add_left = if let Some(sr) = scroll_right_rect {
        sr.right + scale_dp(4, dpi)
    } else {
        (x + scale_dp(2, dpi)).min(tabs_zone_right - add_w)
    };
    let add_rect = RECT {
        left: add_left.max(tabs_zone_left),
        top: btn_top,
        right: (add_left + add_w).min(tabs_zone_right),
        bottom: btn_bottom,
    };

    TabLayout {
        outline_rect,
        scroll_left_rect,
        scroll_right_rect,
        visible_tabs,
        visible_slots,
        add_rect,
        copy_rich_rect,
        pill_track_rect,
        pill_rects,
        compact,
    }
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    r.right > r.left && x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Returns the number of visible tab slots for scrolling/auto-reveal calculations.
pub fn visible_tab_slots(rect: RECT, tab_count: usize, metrics: &LayoutMetrics) -> usize {
    compute_layout(rect, tab_count, 0, metrics).visible_slots
}

/// Hit-tests `(x, y)` inside the tab strip rectangle.
pub fn hit_test_tab_bar(
    rect: RECT,
    tab_count: usize,
    scroll_offset: usize,
    metrics: &LayoutMetrics,
    x: i32,
    y: i32,
) -> TabHit {
    if !pt_in_rect(rect, x, y) {
        return TabHit::None;
    }
    let layout = compute_layout(rect, tab_count, scroll_offset, metrics);
    if pt_in_rect(layout.outline_rect, x, y) {
        return TabHit::ToggleOutline;
    }
    if pt_in_rect(layout.copy_rich_rect, x, y) {
        return TabHit::CopyRichText;
    }
    for (mode, r) in layout.pill_rects {
        if pt_in_rect(r, x, y) {
            return TabHit::SetMode(mode);
        }
    }
    if let Some(sl) = layout.scroll_left_rect {
        if pt_in_rect(sl, x, y) {
            return TabHit::ScrollLeft;
        }
    }
    if let Some(sr) = layout.scroll_right_rect {
        if pt_in_rect(sr, x, y) {
            return TabHit::ScrollRight;
        }
    }
    if pt_in_rect(layout.add_rect, x, y) {
        return TabHit::NewTab;
    }
    for vt in &layout.visible_tabs {
        if pt_in_rect(vt.close_rect, x, y) {
            return TabHit::CloseTab(vt.index);
        }
        if pt_in_rect(vt.tab_rect, x, y) {
            return TabHit::SelectTab(vt.index);
        }
    }
    TabHit::None
}

/// Returns tooltip text for hovered tab strip items (full tab filenames & icon buttons).
pub fn tab_bar_tooltip(hit: TabHit, tabs: &[TabSummary]) -> Option<String> {
    match hit {
        TabHit::ToggleOutline => Some("Toggle Document Outline (Ctrl+Shift+O)".to_owned()),
        TabHit::CopyRichText => Some("Copy Rich Text as HTML (Ctrl+Shift+C)".to_owned()),
        TabHit::NewTab => Some("New Tab (Ctrl+N)".to_owned()),
        TabHit::ScrollLeft => Some("Scroll tabs left".to_owned()),
        TabHit::ScrollRight => Some("Scroll tabs right".to_owned()),
        TabHit::CloseTab(i) => tabs.get(i).map(|t| format!("Close {}", t.title)),
        TabHit::SelectTab(i) => tabs.get(i).map(|t| match t.full_path.as_deref() {
            Some(p) if !p.is_empty() => format!("{}\n{p}", t.title),
            _ => format!("{} (unsaved)", t.title),
        }),
        TabHit::SetMode(ReaderMode::Reader) => Some("Reader View (Ctrl+1)".to_owned()),
        TabHit::SetMode(ReaderMode::Split) => Some("Split View (Ctrl+2)".to_owned()),
        TabHit::SetMode(ReaderMode::Source) => Some("Source View (Ctrl+3)".to_owned()),
        TabHit::None => None,
    }
}
