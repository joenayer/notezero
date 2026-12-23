//! Pure-Rust 2D geometric layout (`MathScene`) for visual LaTeX display math (`$$...$$`).
//! Zero `unsafe` code, zero external crates, zero `HashMap`/`HashSet`.

pub use crate::core::reader_math_ast::render_mathml;
use crate::core::reader_math_ast::{parse_math, Fence, MathNode};

pub(crate) const MAX_MATH_W: u32 = 960;
pub(crate) const MAX_MATH_H: u32 = 480;

/// A single positioned text run inside a 2D visual math scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MathGlyphRun {
    pub x: i32,
    pub y: i32,
    pub text: String,
    pub small: bool,
}

/// A 2D vector segment (fraction bar, radical hook/vinculum, or matrix fence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MathSeg {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

/// Pure geometric 2D layout for a LaTeX display equation (`$$...$$`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MathScene {
    pub width: u32,
    pub height: u32,
    pub runs: Vec<MathGlyphRun>,
    pub segs: Vec<MathSeg>,
}

#[derive(Clone, Copy)]
struct BoxM {
    w: i32,
    a: i32,
    d: i32,
    r0: usize,
    s0: usize,
}

struct Builder {
    runs: Vec<MathGlyphRun>,
    segs: Vec<MathSeg>,
}

impl Builder {
    fn shift_range(&mut self, r0: usize, r1: usize, s0: usize, s1: usize, dx: i32, dy: i32) {
        for r in &mut self.runs[r0..r1] {
            r.x = r.x.saturating_add(dx);
            r.y = r.y.saturating_add(dy);
        }
        for s in &mut self.segs[s0..s1] {
            s.x1 = s.x1.saturating_add(dx);
            s.y1 = s.y1.saturating_add(dy);
            s.x2 = s.x2.saturating_add(dx);
            s.y2 = s.y2.saturating_add(dy);
        }
    }

    fn shift(&mut self, r0: usize, s0: usize, dx: i32, dy: i32) {
        let (r1, s1) = (self.runs.len(), self.segs.len());
        self.shift_range(r0, r1, s0, s1, dx, dy);
    }

    fn seg(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        self.segs.push(MathSeg { x1, y1, x2, y2 });
    }

    fn layout(&mut self, node: &MathNode, small: bool) -> BoxM {
        let r0 = self.runs.len();
        let s0 = self.segs.len();
        match node {
            MathNode::Text(s) => {
                let t = s.trim();
                if t.is_empty() {
                    return BoxM {
                        w: 0,
                        a: 7,
                        d: 4,
                        r0,
                        s0,
                    };
                }
                let cw = if small { 6 } else { 8 };
                let w = (t.chars().count().min(64) as i32)
                    .saturating_mul(cw)
                    .max(cw);
                let (a, d) = if small { (6, 3) } else { (8, 5) };
                self.runs.push(MathGlyphRun {
                    x: 0,
                    y: -a,
                    text: t.to_owned(),
                    small,
                });
                BoxM { w, a, d, r0, s0 }
            }
            MathNode::Row(items) => {
                let (mut w, mut a, mut d) = (0i32, 8i32, 5i32);
                let gap = if small { 2 } else { 4 };
                for it in items {
                    let c = self.layout(it, small);
                    if c.w == 0 && self.runs.len() == c.r0 && self.segs.len() == c.s0 {
                        continue;
                    }
                    if w > 0 {
                        w = w.saturating_add(gap);
                    }
                    self.shift(c.r0, c.s0, w, 0);
                    w = w.saturating_add(c.w);
                    a = a.max(c.a);
                    d = d.max(c.d);
                }
                BoxM { w, a, d, r0, s0 }
            }
            MathNode::Frac(num, den) => {
                let n = self.layout(num, true);
                let d_box = self.layout(den, true);
                let w = n.w.max(d_box.w).saturating_add(12);
                let bar_y = -3i32;
                let n_dy = bar_y.saturating_sub(4).saturating_sub(n.d);
                let d_dy = bar_y.saturating_add(4).saturating_add(d_box.a);
                self.shift_range(n.r0, d_box.r0, n.s0, d_box.s0, (w - n.w) / 2, n_dy);
                self.shift(d_box.r0, d_box.s0, (w - d_box.w) / 2, d_dy);
                self.seg(2, bar_y, w.saturating_sub(2), bar_y);
                BoxM {
                    w,
                    a: n.a.saturating_sub(n_dy).max(12),
                    d: d_dy.saturating_add(d_box.d).max(12),
                    r0,
                    s0,
                }
            }
            MathNode::Sqrt { index, body } => {
                let b = self.layout(body, small);
                let idx_box = index.as_ref().map(|ix| self.layout(ix, true));
                let idx_w = idx_box.map_or(0, |ib| ib.w.saturating_add(2));
                let body_x = idx_w.saturating_add(12);
                let top_y = -b.a.saturating_add(4);
                let bot_y = b.d.saturating_add(1);
                let mid_y = (top_y + bot_y) / 2;
                let b_r_end = idx_box.map_or(self.runs.len(), |ib| ib.r0);
                let b_s_end = idx_box.map_or(self.segs.len(), |ib| ib.s0);
                self.shift_range(b.r0, b_r_end, b.s0, b_s_end, body_x, 0);
                let mut a = b.a.saturating_add(6);
                if let Some(ib) = idx_box {
                    self.shift(ib.r0, ib.s0, 0, mid_y.saturating_sub(ib.d + 2));
                    a = a.max(-mid_y + ib.a.saturating_add(ib.d) + 2);
                }
                let total_w = body_x.saturating_add(b.w).saturating_add(4);
                self.seg(idx_w, mid_y, idx_w + 4, bot_y);
                self.seg(idx_w + 4, bot_y, body_x - 2, top_y);
                self.seg(body_x - 2, top_y, total_w - 2, top_y);
                BoxM {
                    w: total_w,
                    a,
                    d: b.d.saturating_add(2),
                    r0,
                    s0,
                }
            }
            MathNode::Script { base, sub, sup } => {
                let b = self.layout(base, small);
                let (mut a, mut d, mut extra_w) = (b.a, b.d, 0i32);
                if let Some(s) = sub {
                    let sb = self.layout(s, true);
                    let dy = d.saturating_add(2);
                    self.shift(sb.r0, sb.s0, b.w.saturating_add(1), dy);
                    extra_w = extra_w.max(sb.w.saturating_add(2));
                    d = d.max(dy.saturating_add(sb.d));
                }
                if let Some(p) = sup {
                    let pb = self.layout(p, true);
                    let dy = -(a.saturating_sub(2));
                    self.shift(pb.r0, pb.s0, b.w.saturating_add(1), dy);
                    extra_w = extra_w.max(pb.w.saturating_add(2));
                    a = a.max(pb.a.saturating_sub(dy));
                }
                BoxM {
                    w: b.w.saturating_add(extra_w),
                    a,
                    d,
                    r0,
                    s0,
                }
            }
            MathNode::Matrix { fence, cols, cells } => {
                self.layout_matrix(*fence, *cols, cells, r0, s0)
            }
        }
    }

    fn layout_matrix(
        &mut self,
        fence: Fence,
        cols: usize,
        cells: &[MathNode],
        r0: usize,
        s0: usize,
    ) -> BoxM {
        let cols = cols.max(1);
        let used_cols = cols.min(8);
        let used_rows = cells.len().div_ceil(cols).min(8);
        let mut laid = Vec::with_capacity(cells.len());
        let mut col_w = [0i32; 8];
        let mut row_a = [8i32; 8];
        let mut row_d = [5i32; 8];
        for (idx, cell) in cells.iter().enumerate() {
            let (r, c) = ((idx / cols).min(7), (idx % cols).min(7));
            let b = self.layout(cell, false);
            col_w[c] = col_w[c].max(b.w);
            row_a[r] = row_a[r].max(b.a);
            row_d[r] = row_d[r].max(b.d);
            laid.push((b, self.runs.len(), self.segs.len()));
        }
        let (col_gap, row_gap) = (14, 8);
        let fence_w = if fence == Fence::None { 0 } else { 10 };
        let inner_w: i32 = col_w[..used_cols]
            .iter()
            .copied()
            .sum::<i32>()
            .saturating_add((used_cols.saturating_sub(1) as i32).saturating_mul(col_gap));
        let mut total_h = (used_rows.saturating_sub(1) as i32).saturating_mul(row_gap);
        for r in 0..used_rows {
            total_h = total_h.saturating_add(row_a[r].saturating_add(row_d[r]));
        }
        let top_y = -(total_h / 2);
        let bot_y = total_h + top_y;
        let total_w = inner_w.saturating_add(fence_w * 2).saturating_add(8);
        let (mut cur_y, mut cur_x) = (top_y, fence_w + 4);
        for (idx, (b, re, se)) in laid.into_iter().enumerate() {
            let (r, c) = ((idx / cols).min(7), (idx % cols).min(7));
            if c == 0 {
                cur_x = fence_w + 4;
                if r > 0 {
                    cur_y = cur_y.saturating_add(row_a[r - 1] + row_d[r - 1] + row_gap);
                }
            }
            let dx = cur_x + (col_w[c] - b.w) / 2;
            let dy = cur_y.saturating_add(row_a[r]);
            self.shift_range(b.r0, re, b.s0, se, dx, dy);
            cur_x = cur_x.saturating_add(col_w[c]).saturating_add(col_gap);
        }
        if fence != Fence::None {
            let (lx, rx) = (4, total_w.saturating_sub(5));
            self.seg(lx, top_y, lx, bot_y);
            self.seg(rx, top_y, rx, bot_y);
            if matches!(fence, Fence::Bracket | Fence::Paren | Fence::Brace) {
                let cap = if fence == Fence::Paren { 3 } else { 4 };
                self.seg(lx, top_y, lx + cap, top_y);
                self.seg(lx, bot_y, lx + cap, bot_y);
                self.seg(rx - cap, top_y, rx, top_y);
                self.seg(rx - cap, bot_y, rx, bot_y);
            } else if fence == Fence::DoublePipe {
                self.seg(lx + 3, top_y, lx + 3, bot_y);
                self.seg(rx - 3, top_y, rx - 3, bot_y);
            }
        }
        BoxM {
            w: total_w,
            a: (-top_y).max(10),
            d: bot_y.max(8),
            r0,
            s0,
        }
    }
}

/// Computes a bounded 2D geometric `MathScene` for a LaTeX display equation (`$$...$$`).
pub fn layout_math_scene(latex: &str) -> MathScene {
    let ast = parse_math(latex);
    let mut b = Builder {
        runs: Vec::new(),
        segs: Vec::new(),
    };
    let root = b.layout(&ast, false);
    let (pad_x, pad_y) = (18, 14);
    let width = ((root.w.saturating_add(pad_x * 2)).max(60) as u32).min(MAX_MATH_W);
    let height =
        ((root.a.saturating_add(root.d).saturating_add(pad_y * 2)).max(36) as u32).min(MAX_MATH_H);
    let dx = ((width as i32 - root.w) / 2).max(pad_x);
    let dy = pad_y.saturating_add(root.a);
    b.shift(0, 0, dx, dy);
    MathScene {
        width,
        height,
        runs: b.runs,
        segs: b.segs,
    }
}
