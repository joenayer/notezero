//! Pure-Rust LaTeX display math AST parser and HTML5 MathML renderer.
//! Zero `unsafe` code, zero external crates, zero `HashMap`/`HashSet`.

use crate::core::reader_math::render_latex_math;
use crate::core::security::escape_html;

const MAX_DEPTH: usize = 20;
const MAX_ROW_ITEMS: usize = 64;
const MAX_MATRIX_DIM: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fence {
    None,
    Paren,
    Bracket,
    Pipe,
    Brace,
    DoublePipe,
}

impl Fence {
    fn from_env(name: &str) -> Option<Self> {
        match name {
            "matrix" => Some(Self::None),
            "pmatrix" => Some(Self::Paren),
            "bmatrix" => Some(Self::Bracket),
            "vmatrix" => Some(Self::Pipe),
            "Bmatrix" => Some(Self::Brace),
            "Vmatrix" => Some(Self::DoublePipe),
            _ => None,
        }
    }

    fn delimiters(self) -> (&'static str, &'static str) {
        match self {
            Self::None => ("", ""),
            Self::Paren => ("(", ")"),
            Self::Bracket => ("[", "]"),
            Self::Pipe => ("|", "|"),
            Self::Brace => ("{", "}"),
            Self::DoublePipe => ("‖", "‖"),
        }
    }
}

pub(crate) enum MathNode {
    Text(String),
    Row(Vec<MathNode>),
    Frac(Box<MathNode>, Box<MathNode>),
    Sqrt {
        index: Option<Box<MathNode>>,
        body: Box<MathNode>,
    },
    Script {
        base: Box<MathNode>,
        sub: Option<Box<MathNode>>,
        sup: Option<Box<MathNode>>,
    },
    Matrix {
        fence: Fence,
        cols: usize,
        cells: Vec<MathNode>,
    },
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn parse_row(&mut self, stop: Option<char>, depth: usize) -> MathNode {
        if depth >= MAX_DEPTH {
            return MathNode::Text(String::new());
        }
        let mut items = Vec::new();
        while self.pos < self.src.len() && items.len() < MAX_ROW_ITEMS {
            self.skip_ws();
            let Some(ch) = self.peek() else { break };
            if stop == Some(ch) {
                self.bump();
                break;
            }
            let Some(mut atom) = self.parse_atom(depth) else {
                break;
            };
            let mut sub: Option<MathNode> = None;
            let mut sup: Option<MathNode> = None;
            for _ in 0..2 {
                self.skip_ws();
                match self.peek() {
                    Some('_') if sub.is_none() => {
                        self.bump();
                        sub = Some(self.parse_arg(depth + 1));
                    }
                    Some('^') if sup.is_none() => {
                        self.bump();
                        sup = Some(self.parse_arg(depth + 1));
                    }
                    _ => break,
                }
            }
            if sub.is_some() || sup.is_some() {
                atom = MathNode::Script {
                    base: Box::new(atom),
                    sub: sub.map(Box::new),
                    sup: sup.map(Box::new),
                };
            }
            items.push(atom);
        }
        if items.len() == 1 {
            items.pop().unwrap_or_else(|| MathNode::Text(String::new()))
        } else {
            MathNode::Row(items)
        }
    }

    fn parse_arg(&mut self, depth: usize) -> MathNode {
        self.skip_ws();
        if self.peek() == Some('{') {
            self.bump();
            self.parse_row(Some('}'), depth)
        } else {
            self.parse_atom(depth)
                .unwrap_or_else(|| MathNode::Text(String::new()))
        }
    }

    fn parse_atom(&mut self, depth: usize) -> Option<MathNode> {
        self.skip_ws();
        let ch = self.peek()?;
        if ch == '{' {
            self.bump();
            return Some(self.parse_row(Some('}'), depth + 1));
        }
        if ch == '}' {
            self.bump();
            return Some(MathNode::Text(String::new()));
        }
        if ch == '\\' {
            return Some(self.parse_command(depth));
        }
        if ch.is_ascii_digit() {
            let start = self.pos;
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() || c == '.' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            return Some(MathNode::Text(self.src[start..self.pos].to_owned()));
        }
        self.bump();
        Some(MathNode::Text(ch.to_string()))
    }

    fn parse_command(&mut self, depth: usize) -> MathNode {
        let cmd_start = self.pos;
        self.bump(); // '\'
        let Some(next) = self.peek() else {
            return MathNode::Text(String::new());
        };
        if !next.is_ascii_alphabetic() {
            self.bump();
            return MathNode::Text(match next {
                ',' | ';' | ':' | ' ' => " ".to_owned(),
                _ => next.to_string(),
            });
        }
        let name_start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphabetic() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let cmd = &self.src[name_start..self.pos];
        match cmd {
            "frac" | "dfrac" | "tfrac" => {
                let num = self.parse_arg(depth + 1);
                let den = self.parse_arg(depth + 1);
                MathNode::Frac(Box::new(num), Box::new(den))
            }
            "sqrt" => {
                self.skip_ws();
                let idx = if self.peek() == Some('[') {
                    self.bump();
                    Some(Box::new(self.parse_row(Some(']'), depth + 1)))
                } else {
                    None
                };
                let body = self.parse_arg(depth + 1);
                MathNode::Sqrt {
                    index: idx,
                    body: Box::new(body),
                }
            }
            "begin" => self.parse_matrix_env(depth + 1),
            "left" | "right" => {
                self.skip_ws();
                match self.bump() {
                    Some('.') | None => MathNode::Text(String::new()),
                    Some('\\') => MathNode::Text(self.bump().unwrap_or(' ').to_string()),
                    Some(d) => MathNode::Text(d.to_string()),
                }
            }
            "text" | "mathrm" | "mathbf" | "mathit" | "operatorname" => self.parse_arg(depth + 1),
            "quad" | "qquad" => MathNode::Text("  ".to_owned()),
            _ => MathNode::Text(render_latex_math(&self.src[cmd_start..self.pos])),
        }
    }

    fn parse_matrix_env(&mut self, depth: usize) -> MathNode {
        self.skip_ws();
        let env = if self.peek() == Some('{') {
            self.bump();
            let s = self.pos;
            let end = self
                .rest()
                .find('}')
                .map_or(self.src.len(), |r| self.pos + r);
            let name = self.src[s..end].trim();
            self.pos = (end + 1).min(self.src.len());
            name
        } else {
            ""
        };
        let fence = Fence::from_env(env).unwrap_or(Fence::Bracket);
        let mut end_tag = String::with_capacity(env.len() + 6);
        end_tag.push_str("\\end{");
        end_tag.push_str(env);
        end_tag.push('}');
        let body = if let Some(rel) = self.rest().find(&end_tag) {
            let b = &self.src[self.pos..self.pos + rel];
            self.pos += rel + end_tag.len();
            b
        } else {
            let b = self.rest();
            self.pos = self.src.len();
            b
        };
        let mut raw_rows: Vec<&str> = Vec::new();
        let mut max_cols = 0usize;
        for raw_row in body.split("\\\\").take(MAX_MATRIX_DIM) {
            let trimmed = raw_row.trim();
            if !trimmed.is_empty() {
                max_cols = max_cols.max(trimmed.split('&').take(MAX_MATRIX_DIM).count());
                raw_rows.push(trimmed);
            }
        }
        if raw_rows.is_empty() || max_cols == 0 {
            return MathNode::Text(env.to_owned());
        }
        let mut cells = Vec::with_capacity(raw_rows.len() * max_cols);
        for trimmed in raw_rows {
            let mut count = 0;
            for cell in trimmed.split('&').take(MAX_MATRIX_DIM) {
                let mut p = Parser::new(cell.trim());
                cells.push(p.parse_row(None, depth + 1));
                count += 1;
            }
            while count < max_cols {
                cells.push(MathNode::Text(String::new()));
                count += 1;
            }
        }
        MathNode::Matrix {
            fence,
            cols: max_cols,
            cells,
        }
    }
}

pub(crate) fn parse_math(latex: &str) -> MathNode {
    let mut p = Parser::new(latex.trim());
    p.parse_row(None, 0)
}

/// Renders a LaTeX display math expression into standards-compliant, HTML-escaped MathML.
pub fn render_mathml(latex: &str) -> String {
    let ast = parse_math(latex);
    let mut out = String::with_capacity(latex.len() * 3 + 48);
    out.push_str("<math display=\"block\" class=\"math-block\">");
    emit_mathml(&ast, &mut out);
    out.push_str("</math>");
    out
}

fn push_leaf(out: &mut String, tag: &str, text: &str) {
    out.push('<');
    out.push_str(tag);
    out.push('>');
    out.push_str(&escape_html(text));
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

fn emit_pair(out: &mut String, tag: &str, a: &MathNode, b: &MathNode) {
    out.push('<');
    out.push_str(tag);
    out.push_str("><mrow>");
    emit_mathml(a, out);
    out.push_str("</mrow><mrow>");
    emit_mathml(b, out);
    out.push_str("</mrow></");
    out.push_str(tag);
    out.push('>');
}

fn emit_mathml(node: &MathNode, out: &mut String) {
    match node {
        MathNode::Text(s) => {
            let t = s.trim();
            if t.is_empty() {
                return;
            }
            let tag = if t.chars().all(|c| c.is_ascii_digit() || c == '.') {
                "mn"
            } else if t.chars().all(|c| c.is_alphabetic()) {
                "mi"
            } else {
                "mo"
            };
            push_leaf(out, tag, t);
        }
        MathNode::Row(items) => {
            out.push_str("<mrow>");
            for it in items {
                emit_mathml(it, out);
            }
            out.push_str("</mrow>");
        }
        MathNode::Frac(num, den) => emit_pair(out, "mfrac", num, den),
        MathNode::Sqrt { index, body } => match index {
            Some(idx) => emit_pair(out, "mroot", body, idx),
            None => {
                out.push_str("<msqrt><mrow>");
                emit_mathml(body, out);
                out.push_str("</mrow></msqrt>");
            }
        },
        MathNode::Script { base, sub, sup } => match (sub, sup) {
            (Some(s), Some(p)) => {
                out.push_str("<msubsup><mrow>");
                emit_mathml(base, out);
                out.push_str("</mrow><mrow>");
                emit_mathml(s, out);
                out.push_str("</mrow><mrow>");
                emit_mathml(p, out);
                out.push_str("</mrow></msubsup>");
            }
            (Some(s), None) => emit_pair(out, "msub", base, s),
            (None, Some(p)) => emit_pair(out, "msup", base, p),
            (None, None) => emit_mathml(base, out),
        },
        MathNode::Matrix { fence, cols, cells } => {
            let (l, r) = fence.delimiters();
            out.push_str("<mrow>");
            if !l.is_empty() {
                push_leaf(out, "mo", l);
            }
            out.push_str("<mtable>");
            if *cols > 0 {
                for row in cells.chunks(*cols) {
                    out.push_str("<mtr>");
                    for cell in row {
                        out.push_str("<mtd>");
                        emit_mathml(cell, out);
                        out.push_str("</mtd>");
                    }
                    out.push_str("</mtr>");
                }
            }
            out.push_str("</mtable>");
            if !r.is_empty() {
                push_leaf(out, "mo", r);
            }
            out.push_str("</mrow>");
        }
    }
}
