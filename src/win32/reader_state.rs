//! Scroll, anchor, hit-region state, and token splitting for `reader_view`.

use windows_sys::Win32::Foundation::RECT;

use notezero::core::reader::OutlineEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarHit {
    #[default]
    None,
    Thumb,
    Track,
}

#[derive(Debug, Clone)]
pub enum ReaderHit {
    Link(String),
    TaskCheckbox(usize),
}

#[derive(Clone)]
pub(crate) struct HitRegion {
    pub(crate) rect: RECT,
    pub(crate) target: ReaderHit,
}

#[derive(Default)]
pub struct ReaderViewState {
    pub scroll_y: i32,
    pub content_height: i32,
    pub anchors: Vec<(usize, i32)>,
    pub(crate) hits: Vec<HitRegion>,
    pub scrollbar_hovered: bool,
    pub scrollbar_dragging: bool,
    pub scrollbar_drag_offset: i32,
    pub(crate) scrollbar_track: Option<RECT>,
    pub(crate) scrollbar_thumb: Option<RECT>,
}

impl ReaderViewState {
    pub fn scroll_by(&mut self, delta: i32, viewport_h: i32) {
        let max_scroll = (self.content_height - viewport_h).max(0);
        self.scroll_y = (self.scroll_y + delta).clamp(0, max_scroll);
    }

    pub fn clamp_scroll(&mut self, viewport_h: i32) {
        let max_scroll = (self.content_height - viewport_h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, max_scroll);
    }

    /// Scrolls the Reader View directly to the rendered y-offset for `source_line`.
    pub fn scroll_to_source_line(&mut self, source_line: usize, viewport_h: i32) {
        if let Some((_, y_doc)) = self
            .anchors
            .iter()
            .find(|(ln, _)| *ln == source_line)
            .or_else(|| self.anchors.iter().rev().find(|(ln, _)| *ln <= source_line))
        {
            let max_scroll = (self.content_height - viewport_h).max(0);
            self.scroll_y = (*y_doc - 16).clamp(0, max_scroll);
        }
    }

    /// Returns the `source_line` of the currently visible outline section at `scroll_y`.
    pub fn active_outline_line(&self, entries: &[OutlineEntry]) -> usize {
        let threshold = self.scroll_y + 44;
        let mut active = entries.first().map_or(1, |e| e.source_line);
        for entry in entries {
            if let Some((_, y_doc)) = self.anchors.iter().find(|(ln, _)| *ln == entry.source_line) {
                if *y_doc <= threshold {
                    active = entry.source_line;
                }
            }
        }
        active
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<ReaderHit> {
        for h in &self.hits {
            if x >= h.rect.left && x < h.rect.right && y >= h.rect.top && y < h.rect.bottom {
                return Some(h.target.clone());
            }
        }
        None
    }

    pub fn hit_test_scrollbar(&self, x: i32, y: i32) -> ScrollbarHit {
        if let Some(t) = self.scrollbar_thumb {
            if x >= t.left && x < t.right && y >= t.top && y < t.bottom {
                return ScrollbarHit::Thumb;
            }
        }
        if let Some(tr) = self.scrollbar_track {
            if x >= tr.left && x < tr.right && y >= tr.top && y < tr.bottom {
                return ScrollbarHit::Track;
            }
        }
        ScrollbarHit::None
    }

    pub fn thumb_top(&self) -> Option<i32> {
        self.scrollbar_thumb.map(|r| r.top)
    }

    pub fn thumb_height(&self) -> i32 {
        self.scrollbar_thumb
            .map_or(24, |r| (r.bottom - r.top).max(1))
    }

    pub fn scroll_to_thumb_top(&mut self, desired_thumb_top: i32, viewport_h: i32) {
        let (Some(track), Some(thumb)) = (self.scrollbar_track, self.scrollbar_thumb) else {
            return;
        };
        let track_h = (track.bottom - track.top).max(1);
        let thumb_h = (thumb.bottom - thumb.top).clamp(1, track_h);
        let travel = (track_h - thumb_h).max(1);
        let rel = (desired_thumb_top - track.top).clamp(0, travel);
        let max_scroll = (self.content_height - viewport_h).max(0);
        self.scroll_y = ((rel as f32 / travel as f32) * max_scroll as f32).round() as i32;
        self.clamp_scroll(viewport_h);
    }
}

pub(crate) fn split_tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if i > start {
                out.push(&text[start..i]);
            }
            out.push("\n");
            i += 1;
            start = i;
        } else if bytes[i] == b' ' {
            let end = i + 1;
            out.push(&text[start..end]);
            i = end;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < bytes.len() {
        out.push(&text[start..]);
    }
    out
}
