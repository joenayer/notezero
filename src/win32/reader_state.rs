//! Scroll, anchor, hit-region state, and token splitting for `reader_view`.

use windows_sys::Win32::Foundation::RECT;

use notezero::core::reader::OutlineEntry;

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
