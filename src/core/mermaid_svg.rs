//! Pure-Rust visual Mermaid diagram layout and inline SVG export (#98 Slice 5).
//! Zero `unsafe` code, zero external crates, zero `HashMap`/`HashSet`.

use std::fmt::{self, Write as _};

use crate::core::design_tokens::{Rgb, SemanticPalette};
pub use crate::core::mermaid_raster::render_mermaid_rgba;
use crate::core::reader::{spans_plain_text, DocBlock};
use crate::core::security::escape_html;

const MAX_NODES: usize = 24;
const MAX_EDGES: usize = 32;
pub(crate) const MAX_CANVAS_W: u32 = 960;
pub(crate) const MAX_CANVAS_H: u32 = 1000;

/// A rounded node or proportional bar in a visual Mermaid scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MermaidBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub label: String,
    pub accent: bool,
}

/// A directed connector arrow (or dashed guideline when `dashed == true`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MermaidArrow {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
    pub label: Option<String>,
    pub dashed: bool,
}

/// Pure geometric layout for a Mermaid Flowchart, State, Sequence, or Pie diagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MermaidScene {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub boxes: Vec<MermaidBox>,
    pub arrows: Vec<MermaidArrow>,
}

struct Hex(Rgb);

impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0.r, self.0.g, self.0.b)
    }
}

/// Recognizes a Mermaid `DocBlock::Alert` card and builds a visual `MermaidScene`.
/// Returns `None` for ordinary GFM alerts or unsupported/empty Mermaid blocks.
pub fn parse_mermaid_alert_scene(blocks: &[DocBlock]) -> Option<MermaidScene> {
    let title = match blocks.first()? {
        DocBlock::Paragraph { spans, .. } => spans_plain_text(spans),
        _ => return None,
    };
    let kind_id: u8 = match title.strip_prefix("Mermaid Diagram · ")? {
        "Flowchart" | "State Diagram" => 0,
        "Sequence Diagram" => 1,
        "Pie Chart" => 2,
        _ => return None,
    };
    let mut summary = String::new();
    let mut items: Vec<String> = Vec::new();
    for blk in &blocks[1..] {
        match blk {
            DocBlock::Paragraph { spans, .. } => summary = spans_plain_text(spans),
            DocBlock::List { items: list } => {
                for it in list.iter().take(MAX_EDGES) {
                    let t = spans_plain_text(&it.spans);
                    if !t.is_empty() {
                        items.push(t);
                    }
                }
            }
            _ => {}
        }
    }
    if items.is_empty() {
        return None;
    }
    if kind_id == 2 {
        build_pie_scene(title, &items)
    } else {
        build_graph_scene(title, &summary, &items, kind_id == 1)
    }
}

fn intern_box(boxes: &mut Vec<MermaidBox>, name: &str, max: usize) -> Option<usize> {
    let t = name.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(i) = boxes.iter().position(|b| b.label == t) {
        return Some(i);
    }
    if boxes.len() >= max {
        return None;
    }
    boxes.push(MermaidBox {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        label: t.to_owned(),
        accent: false,
    });
    Some(boxes.len() - 1)
}

fn split_edge(item: &str, seq: bool) -> Option<(&str, &str, &str)> {
    let (lhs, r) = item.split_once(" → ")?;
    let (rhs, lbl) = if seq {
        match r.split_once(": ") {
            Some((a, b)) => (a, b.trim()),
            None => (r, ""),
        }
    } else {
        match r.rfind(" (").filter(|_| r.ends_with(')')) {
            Some(o) => (&r[..o], &r[o + 2..r.len() - 1]),
            None => (r, ""),
        }
    };
    Some((lhs, rhs, lbl))
}

fn build_graph_scene(
    title: String,
    summary: &str,
    items: &[String],
    seq: bool,
) -> Option<MermaidScene> {
    let max_nodes = if seq { 6 } else { MAX_NODES };
    let mut boxes = Vec::new();
    if seq {
        if let Some(rest) = summary.strip_prefix("Participants: ") {
            for p in rest.split(',') {
                let _ = intern_box(&mut boxes, p, max_nodes);
            }
        }
    }
    let mut edges = [(0u8, 0u8); MAX_EDGES];
    let mut labels = [""; MAX_EDGES];
    let mut n_edges = 0usize;
    let max_edges = if seq { 23 } else { MAX_EDGES };
    for item in items.iter().take(max_edges) {
        if let Some((lhs, rhs, lbl)) = split_edge(item, seq) {
            if let (Some(a), Some(b)) = (
                intern_box(&mut boxes, lhs, max_nodes),
                intern_box(&mut boxes, rhs, max_nodes),
            ) {
                edges[n_edges] = (a as u8, b as u8);
                labels[n_edges] = lbl;
                n_edges += 1;
            }
        }
    }
    if boxes.is_empty() || n_edges == 0 {
        return None;
    }
    let cols = if seq { boxes.len() } else { boxes.len().min(3) };
    let (sx, sy, bw, bh, y0) = if seq {
        (152, 0, 120, 34, 40)
    } else {
        (210, 86, 152, 38, 42)
    };
    let bottom_y = 98 + n_edges as i32 * 38;
    let mut arrows = Vec::new();
    for (i, bx) in boxes.iter_mut().enumerate() {
        bx.x = 20 + (i % cols) as i32 * sx;
        bx.y = y0 + (i / cols) as i32 * sy;
        bx.w = bw;
        bx.h = bh;
        if seq {
            arrows.push(MermaidArrow {
                x1: bx.x + 60,
                y1: 74,
                x2: bx.x + 60,
                y2: bottom_y,
                label: None,
                dashed: true,
            });
        }
    }
    for pos in 0..n_edges {
        let (a, b) = edges[pos];
        let lbl = labels[pos];
        let (Some(ba), Some(bb)) = (boxes.get(usize::from(a)), boxes.get(usize::from(b))) else {
            continue;
        };
        let (x1, y1, x2, y2) = if seq {
            let y = 98 + pos as i32 * 38;
            let x1 = ba.x + 60;
            (x1, y, if a == b { x1 + 48 } else { bb.x + 60 }, y)
        } else if ba.y == bb.y {
            if ba.x <= bb.x {
                (ba.x + bw, ba.y + 19, bb.x, bb.y + 19)
            } else {
                (ba.x, ba.y + 19, bb.x + bw, bb.y + 19)
            }
        } else if ba.y < bb.y {
            (ba.x + 76, ba.y + bh, bb.x + 76, bb.y)
        } else {
            (ba.x + 76, ba.y, bb.x + 76, bb.y + bh)
        };
        arrows.push(MermaidArrow {
            x1,
            y1,
            x2,
            y2,
            label: (!lbl.is_empty()).then(|| lbl.to_owned()),
            dashed: false,
        });
    }
    let rows = boxes.len().div_ceil(cols);
    let (w, h) = if seq {
        (40 + cols as i32 * sx - 32, bottom_y + 20)
    } else {
        (40 + cols as i32 * sx - 58, 62 + rows as i32 * sy - 48)
    };
    Some(MermaidScene {
        title,
        width: w.clamp(240, MAX_CANVAS_W as i32) as u32,
        height: h.clamp(96, MAX_CANVAS_H as i32) as u32,
        boxes,
        arrows,
    })
}

fn build_pie_scene(title: String, items: &[String]) -> Option<MermaidScene> {
    let mut rows = [("", 0u32); 12];
    let mut total = 0u32;
    for (slot, item) in rows.iter_mut().zip(items.iter()) {
        if let Some((k, s)) = item.split_once(':') {
            if let Some(v) = s
                .trim()
                .split('.')
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|&v| v > 0)
            {
                *slot = (k.trim(), v);
                total = total.saturating_add(v);
            }
        }
    }
    if total == 0 {
        return None;
    }
    let tot = u64::from(total);
    let mut boxes = Vec::new();
    for (name, val) in rows {
        if val == 0 {
            continue;
        }
        let v64 = u64::from(val);
        let pct = ((v64 * 100 + tot / 2) / tot) as u32;
        let w = ((v64 * 460 + tot / 2) / tot) as i32;
        let mut label = String::new();
        let _ = write!(label, "{name} ({pct}%)");
        boxes.push(MermaidBox {
            x: 20,
            y: 42 + boxes.len() as i32 * 38,
            w: w.clamp(72, 460),
            h: 26,
            label,
            accent: true,
        });
    }
    Some(MermaidScene {
        title,
        width: 500,
        height: (62 + boxes.len() as i32 * 38).clamp(96, MAX_CANVAS_H as i32) as u32,
        boxes,
        arrows: Vec::new(),
    })
}

/// Computes the 3 vertices of a crisp 8-direction arrowhead pointing from `(x1, y1)` to `(x2, y2)`.
pub fn arrow_head_points(x1: i32, y1: i32, x2: i32, y2: i32) -> [(i32, i32); 3] {
    let dx = x2.cmp(&x1) as i32;
    let dy = y2.cmp(&y1) as i32;
    let (dx, dy) = if dx == 0 && dy == 0 { (1, 0) } else { (dx, dy) };
    [
        (x2, y2),
        (x2 - dx * 7 - dy * 4, y2 - dy * 7 + dx * 4),
        (x2 - dx * 7 + dy * 4, y2 - dy * 7 - dx * 4),
    ]
}

/// Renders a `MermaidScene` as a self-contained, XML-escaped inline `<svg>` using `palette`.
pub fn render_mermaid_svg(scene: &MermaidScene, palette: &SemanticPalette) -> String {
    let title = escape_html(&scene.title);
    let mut s = String::new();
    let _ = write!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {0} {1}\" width=\"{0}\" height=\"{1}\" role=\"img\" aria-label=\"{title}\"><defs><marker id=\"ma\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto\"><path d=\"M0 0L10 5L0 10z\" fill=\"{6}\"/></marker></defs><style>svg{{max-width:100%;height:auto;border-radius:8px;border:1px solid {2};background:{3};font:12px sans-serif}}.m{{fill:{4};font-weight:600}}.t{{fill:{4};font-size:11px;text-anchor:middle}}.b{{fill:{5};stroke:{2}}}.a{{fill:{6}}}.l{{stroke:{6};stroke-width:1.8;marker-end:url(#ma)}}.d{{stroke:{2};stroke-dasharray:4}}.f{{fill:{7};text-anchor:middle}}.af{{fill:{8}}}</style><text x=\"16\" y=\"24\" class=\"m\">{title}</text>",
        scene.width,
        scene.height,
        Hex(palette.divider),
        Hex(palette.code_bg),
        Hex(palette.text_secondary),
        Hex(palette.pane_bg),
        Hex(palette.accent),
        Hex(palette.text_primary),
        Hex(palette.accent_fg),
    );
    for ar in &scene.arrows {
        let _ = write!(
            s,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" class=\"{}\"/>",
            ar.x1,
            ar.y1,
            ar.x2,
            ar.y2,
            if ar.dashed { "d" } else { "l" },
        );
        if let Some(lbl) = &ar.label {
            let _ = write!(
                s,
                "<text x=\"{}\" y=\"{}\" class=\"t\">{}</text>",
                (ar.x1 + ar.x2) / 2,
                (ar.y1 + ar.y2) / 2 - 6,
                escape_html(lbl),
            );
        }
    }
    for bx in &scene.boxes {
        let (rc, tc, tx) = if bx.accent {
            ("a", "af", bx.x + 10)
        } else {
            ("b", "f", bx.x + bx.w / 2)
        };
        let _ = write!(
            s,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\" class=\"{rc}\"/><text x=\"{tx}\" y=\"{}\" class=\"{tc}\">{}</text>",
            bx.x,
            bx.y,
            bx.w,
            bx.h,
            bx.y + bx.h / 2 + 4,
            escape_html(&bx.label),
        );
    }
    s.push_str("</svg>");
    s
}
