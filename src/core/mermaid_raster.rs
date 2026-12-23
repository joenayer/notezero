//! Pure-Rust bounded RGBA software rasterizer for `MermaidScene` (#98 Slice 5).
//! Zero `unsafe` code, zero external crates, zero hardcoded colors (all tokens from `SemanticPalette`).

use crate::core::design_tokens::{Rgb, SemanticPalette};
use crate::core::image_codec::DecodedImage;
use crate::core::mermaid_svg::{arrow_head_points, MermaidScene, MAX_CANVAS_H, MAX_CANVAS_W};
use crate::core::reader_math_visual::{MathScene, MAX_MATH_H, MAX_MATH_W};

/// Rasterizes a 2D `MathScene` into a bounded RGBA `DecodedImage` for native GTK Reader View.
pub fn render_math_rgba(scene: &MathScene, palette: &SemanticPalette) -> DecodedImage {
    let w = scene.width.clamp(60, MAX_MATH_W);
    let h = scene.height.clamp(36, MAX_MATH_H);
    let mut c = Canvas::new(w, h, palette.code_bg);
    c.stroke_rect(0, 0, w as i32, h as i32, palette.divider);
    for seg in &scene.segs {
        c.draw_line(seg.x1, seg.y1, seg.x2, seg.y2, palette.text_primary, false);
    }
    for run in &scene.runs {
        let col = if run.small {
            palette.text_secondary
        } else {
            palette.text_primary
        };
        c.draw_text(run.x, run.y, &run.text, col);
    }
    DecodedImage {
        width: w,
        height: h,
        rgba: c.rgba,
    }
}

/// Rasterizes a `MermaidScene` into a bounded RGBA `DecodedImage` for native Win32/GTK Reader View.
pub fn render_mermaid_rgba(scene: &MermaidScene, palette: &SemanticPalette) -> DecodedImage {
    let w = scene.width.clamp(200, MAX_CANVAS_W);
    let h = scene.height.clamp(80, MAX_CANVAS_H);
    let mut c = Canvas::new(w, h, palette.code_bg);
    c.stroke_rect(0, 0, w as i32, h as i32, palette.divider);
    c.draw_text(14, 14, &scene.title, palette.text_secondary);

    for ar in &scene.arrows {
        if ar.dashed {
            c.draw_line(ar.x1, ar.y1, ar.x2, ar.y2, palette.divider, true);
            continue;
        }
        c.draw_line(ar.x1, ar.y1, ar.x2, ar.y2, palette.accent, false);
        let pts = arrow_head_points(ar.x1, ar.y1, ar.x2, ar.y2);
        c.draw_line(
            pts[0].0,
            pts[0].1,
            pts[1].0,
            pts[1].1,
            palette.accent,
            false,
        );
        c.draw_line(
            pts[0].0,
            pts[0].1,
            pts[2].0,
            pts[2].1,
            palette.accent,
            false,
        );
        c.draw_line(
            pts[1].0,
            pts[1].1,
            pts[2].0,
            pts[2].1,
            palette.accent,
            false,
        );
        if let Some(lbl) = &ar.label {
            let tw = (lbl.chars().count().min(20) as i32) * 6;
            let mx = ((ar.x1 + ar.x2) / 2 - tw / 2).max(6);
            let my = ((ar.y1 + ar.y2) / 2 - 12).max(4);
            c.draw_text(mx, my, lbl, palette.text_secondary);
        }
    }
    for bx in &scene.boxes {
        if bx.w <= 0 || bx.h <= 0 {
            continue;
        }
        let fill = if bx.accent {
            palette.accent
        } else {
            palette.pane_bg
        };
        let stroke = if bx.accent {
            palette.accent
        } else {
            palette.divider
        };
        let tfg = if bx.accent {
            palette.accent_fg
        } else {
            palette.text_primary
        };
        c.fill_rect(bx.x, bx.y, bx.w, bx.h, fill);
        c.stroke_rect(bx.x, bx.y, bx.w, bx.h, stroke);
        let max_chars = ((bx.w.saturating_sub(12)).max(6) / 6) as usize;
        let shown: String = bx.label.chars().take(max_chars).collect();
        let tx = if bx.accent {
            bx.x.saturating_add(8)
        } else {
            bx.x.saturating_add(
                (bx.w.saturating_sub((shown.chars().count() as i32) * 6) / 2).max(6),
            )
        };
        c.draw_text(
            tx,
            bx.y.saturating_add(bx.h.saturating_sub(7) / 2),
            &shown,
            tfg,
        );
    }
    DecodedImage {
        width: w,
        height: h,
        rgba: c.rgba,
    }
}

struct Canvas {
    w: i32,
    h: i32,
    rgba: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32, bg: Rgb) -> Self {
        let count = (w as usize).saturating_mul(h as usize);
        let mut rgba = Vec::with_capacity(count * 4);
        for _ in 0..count {
            rgba.extend_from_slice(&[bg.r, bg.g, bg.b, 255]);
        }
        Self {
            w: w as i32,
            h: h as i32,
            rgba,
        }
    }

    fn put(&mut self, x: i32, y: i32, col: Rgb) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let idx = ((y * self.w + x) as usize) * 4;
            if idx + 3 < self.rgba.len() {
                self.rgba[idx] = col.r;
                self.rgba[idx + 1] = col.g;
                self.rgba[idx + 2] = col.b;
                self.rgba[idx + 3] = 255;
            }
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.w);
        let y1 = y.saturating_add(h).min(self.h);
        for py in y0..y1 {
            for px in x0..x1 {
                self.put(px, py, col);
            }
        }
    }

    fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.w);
        let y1 = y.saturating_add(h).min(self.h);
        let right = x.saturating_add(w - 1);
        let bottom = y.saturating_add(h - 1);
        for px in x0..x1 {
            self.put(px, y, col);
            self.put(px, bottom, col);
        }
        for py in y0..y1 {
            self.put(x, py, col);
            self.put(right, py, col);
        }
    }

    fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, col: Rgb, dashed: bool) {
        let mut x = x0;
        let mut y = y0;
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut step = 0i32;
        loop {
            if !dashed || (step / 4) % 2 == 0 {
                self.put(x, y, col);
            }
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
            step += 1;
            if step > 4096 {
                break;
            }
        }
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &str, col: Rgb) {
        if x >= self.w || y >= self.h || y < -7 {
            return;
        }
        let mut cx = x;
        for ch in text.chars() {
            if cx >= self.w {
                break;
            }
            let bits = glyph_5x7(ch.to_ascii_uppercase());
            for (row, &mask) in bits.iter().enumerate() {
                for bit in 0..5 {
                    if (mask & (1 << (4 - bit))) != 0 {
                        self.put(cx.saturating_add(bit), y.saturating_add(row as i32), col);
                    }
                }
            }
            cx = cx.saturating_add(6);
        }
    }
}

static FONT_AZ: [[u8; 7]; 26] = [
    [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
    [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
    [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
    [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
    [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
    [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
    [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
    [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
    [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
    [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
    [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
    [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
    [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
    [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
    [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
    [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
    [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
    [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
    [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
    [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
];

static FONT_09: [[u8; 7]; 10] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
    [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
    [0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E],
];

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A'..='Z' => FONT_AZ[(ch as usize) - ('A' as usize)],
        '0'..='9' => FONT_09[(ch as usize) - ('0' as usize)],
        '-' | '−' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '{' => [0x06, 0x04, 0x04, 0x08, 0x04, 0x04, 0x06],
        '}' => [0x0C, 0x04, 0x04, 0x02, 0x04, 0x04, 0x0C],
        '*' | '×' => [0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x00],
        '^' => [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '±' => [0x04, 0x04, 0x1F, 0x04, 0x04, 0x00, 0x1F],
        '÷' => [0x00, 0x04, 0x00, 0x1F, 0x00, 0x04, 0x00],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        '.' | '·' => [0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '%' => [0x19, 0x1A, 0x02, 0x04, 0x08, 0x0B, 0x13],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        ' ' => [0x00; 7],
        _ => [0x00, 0x00, 0x0E, 0x0A, 0x0E, 0x00, 0x00],
    }
}
