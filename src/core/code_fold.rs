//! Pure-Rust, zero-dependency Code Folding engine for NoteZero.
//! Supports brace-delimited code (`{...}` / `[...]`), indentation-based languages
//! (Python / YAML), and Markdown headings + fenced code blocks.

pub use crate::core::code_fold_edit::{
    hidden_line_mask, project_editable_view, reconcile_projected_edit, visible_source_line_map,
    FoldProjection,
};

const MAX_FOLD_DEPTH: usize = 64;

/// Structural category of a foldable region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldKind {
    Brace,
    Indent,
    Heading,
    Fence,
}

/// A foldable multi-line region (0-based inclusive line range, `end_line > start_line`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldRegion {
    pub start_line: usize,
    pub end_line: usize,
    pub level: u8,
    pub kind: FoldKind,
}

/// A single visible line produced by projecting a document through `FoldState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleLine {
    pub source_line: usize,
    pub text: String,
    pub folded_hidden: usize,
}

/// Tracks collapsed fold header lines (0-based, sorted, deduplicated).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FoldState {
    collapsed: Vec<usize>,
}

impl FoldState {
    pub fn is_collapsed(&self, start_line: usize) -> bool {
        self.collapsed.binary_search(&start_line).is_ok()
    }

    pub fn collapsed_count(&self) -> usize {
        self.collapsed.len()
    }

    pub fn is_empty(&self) -> bool {
        self.collapsed.is_empty()
    }

    /// Toggles the region starting at `line`, or the innermost region enclosing `line`.
    /// Returns `Some(true)` if now collapsed, `Some(false)` if expanded, `None` if none covers `line`.
    pub fn toggle_at(&mut self, regions: &[FoldRegion], line: usize) -> Option<bool> {
        let target = regions.iter().find(|r| r.start_line == line).or_else(|| {
            regions
                .iter()
                .filter(|r| r.start_line <= line && line <= r.end_line)
                .max_by_key(|r| r.start_line)
        })?;
        match self.collapsed.binary_search(&target.start_line) {
            Ok(pos) => {
                self.collapsed.remove(pos);
                Some(false)
            }
            Err(pos) => {
                self.collapsed.insert(pos, target.start_line);
                Some(true)
            }
        }
    }

    /// Collapses every detected fold region.
    pub fn fold_all(&mut self, regions: &[FoldRegion]) {
        self.collapsed.clear();
        for r in regions {
            if let Err(pos) = self.collapsed.binary_search(&r.start_line) {
                self.collapsed.insert(pos, r.start_line);
            }
        }
    }

    /// Expands all collapsed fold regions.
    pub fn unfold_all(&mut self) {
        self.collapsed.clear();
    }

    /// Collapses only regions at nesting `level` (replacing prior collapsed set).
    pub fn fold_level(&mut self, regions: &[FoldRegion], level: u8) {
        self.collapsed.clear();
        for r in regions {
            if r.level == level {
                if let Err(pos) = self.collapsed.binary_search(&r.start_line) {
                    self.collapsed.insert(pos, r.start_line);
                }
            }
        }
    }

    /// Returns `true` if `line` is hidden inside any currently collapsed region.
    pub fn is_line_hidden(&self, regions: &[FoldRegion], line: usize) -> bool {
        regions
            .iter()
            .any(|r| self.is_collapsed(r.start_line) && line > r.start_line && line <= r.end_line)
    }

    /// If `start_line` is collapsed, returns the number of hidden lines (`end_line - start_line`).
    pub fn hidden_count_at(&self, regions: &[FoldRegion], start_line: usize) -> Option<usize> {
        if !self.is_collapsed(start_line) {
            return None;
        }
        regions
            .iter()
            .find(|r| r.start_line == start_line)
            .map(|r| r.end_line.saturating_sub(r.start_line))
    }

    /// Returns the sorted slice of currently collapsed 0-based header start lines.
    pub fn collapsed_lines(&self) -> &[usize] {
        &self.collapsed
    }

    /// Replaces the collapsed start-line set (normalized sorted & deduplicated in O(C log C)).
    pub(crate) fn set_collapsed(&mut self, mut lines: Vec<usize>) {
        crate::core::compact_sort_by(&mut lines, |a, b| a.cmp(b));
        lines.dedup();
        self.collapsed = lines;
    }

    /// Drops collapsed start lines that no longer match any region after edits (O(C log R)).
    pub fn reconcile_on_edit(&mut self, regions: &[FoldRegion]) {
        self.collapsed.retain(|&line| {
            regions
                .binary_search_by_key(&line, |r| r.start_line)
                .is_ok()
        });
    }

    /// Projects `text` into visible lines, omitting lines inside collapsed regions.
    pub fn project_visible(&self, text: &str, regions: &[FoldRegion]) -> Vec<VisibleLine> {
        let mut out = Vec::new();
        for (idx, raw) in text.lines().enumerate() {
            if self.is_line_hidden(regions, idx) {
                continue;
            }
            let clean = raw.strip_suffix('\r').unwrap_or(raw);
            let hidden = self.hidden_count_at(regions, idx).unwrap_or(0);
            out.push(VisibleLine {
                source_line: idx,
                text: clean.to_owned(),
                folded_hidden: hidden,
            });
        }
        out
    }

    /// Renders a lossless folded text view annotating collapsed headers with `… [N lines]`.
    pub fn render_folded_text(&self, text: &str, regions: &[FoldRegion]) -> String {
        let visible = self.project_visible(text, regions);
        let mut out = String::with_capacity(text.len());
        for (i, line) in visible.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&line.text);
            if line.folded_hidden > 0 {
                out.push_str(" … [");
                push_usize(&mut out, line.folded_hidden);
                out.push_str(if line.folded_hidden == 1 {
                    " line]"
                } else {
                    " lines]"
                });
            }
        }
        out
    }
}

fn push_usize(out: &mut String, mut n: usize) {
    let mut buf = [0u8; 20];
    let mut len = 0;
    if n == 0 {
        out.push('0');
        return;
    }
    while n > 0 {
        buf[len] = b'0' + (n % 10) as u8;
        n /= 10;
        len += 1;
    }
    while len > 0 {
        len -= 1;
        out.push(buf[len] as char);
    }
}

/// Detects all foldable regions in `text`, selecting strategy by file extension or content.
pub fn detect_fold_regions(text: &str, path_or_ext: Option<&str>) -> Vec<FoldRegion> {
    if text.is_empty() {
        return Vec::new();
    }
    let ext = path_or_ext
        .and_then(|p| p.rsplit('.').next())
        .map(str::to_ascii_lowercase);
    let in_list = |list: &str| {
        ext.as_deref()
            .is_some_and(|e| list.split(' ').any(|k| k == e))
    };
    let mut regions = if in_list("md markdown mdown mkd mdx") {
        detect_markdown_regions(text)
    } else if in_list("py pyw yaml yml nim coffee") {
        detect_indent_regions(text)
    } else {
        detect_brace_regions(text, ext.as_deref())
    };
    finalize_regions(&mut regions);
    regions
}

fn finalize_regions(regions: &mut Vec<FoldRegion>) {
    // Insertion sort avoids monomorphizing heapsort_dyn::<FoldRegion> in Win64 PE.
    for i in 1..regions.len() {
        let mut j = i;
        while j > 0 {
            let a = regions[j - 1];
            let b = regions[j];
            let swap = a.start_line > b.start_line
                || (a.start_line == b.start_line && a.end_line < b.end_line);
            if !swap {
                break;
            }
            regions.swap(j - 1, j);
            j -= 1;
        }
    }
    // Keep at most one (outermost) region per header line.
    let mut write = 0usize;
    for read in 0..regions.len() {
        if write > 0 && regions[write - 1].start_line == regions[read].start_line {
            continue;
        }
        regions[write] = regions[read];
        write += 1;
    }
    regions.truncate(write);
}

fn detect_brace_regions(text: &str, ext: Option<&str>) -> Vec<FoldRegion> {
    const SQ_EXTS: &str = "js mjs cjs jsx ts mts cts tsx css scss sass less vue svelte html htm xml php sql sh bash zsh rb lua pl pm dart groovy ps1";
    const JS_EXTS: &str = "js mjs cjs jsx ts mts cts tsx";
    let allow_sq_strings = ext.is_some_and(|e| SQ_EXTS.split(' ').any(|k| k == e));
    let js_templates = ext.is_some_and(|e| JS_EXTS.split(' ').any(|k| k == e));
    let bt_escapes = ext != Some("go");
    let mut regions = Vec::new();
    let mut stack: Vec<(u8, usize, u8)> = Vec::new();
    let mut tpl_expr_braces: Vec<usize> = Vec::new();
    let mut overflow_depth = [0usize; 2];
    let mut in_block_comment = false;
    let mut quote: u8 = 0;

    for (line_idx, raw_line) in text.lines().enumerate() {
        let bytes = raw_line.strip_suffix('\r').unwrap_or(raw_line).as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if in_block_comment {
                if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    in_block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if quote != 0 {
                let escapes = quote != b'`' || bt_escapes;
                if escapes && b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                } else if js_templates
                    && quote == b'`'
                    && b == b'$'
                    && i + 1 < bytes.len()
                    && bytes[i + 1] == b'{'
                    && tpl_expr_braces.len() < MAX_FOLD_DEPTH
                {
                    tpl_expr_braces.push(0);
                    quote = 0;
                    i += 2;
                } else {
                    if b == quote {
                        quote = 0;
                    }
                    i += 1;
                }
                continue;
            }
            if b == b'/' && i + 1 < bytes.len() {
                if bytes[i + 1] == b'/' {
                    break;
                }
                if bytes[i + 1] == b'*' {
                    in_block_comment = true;
                    i += 2;
                    continue;
                }
            }
            if b == b'"' || b == b'`' || (allow_sq_strings && b == b'\'') {
                quote = b;
                i += 1;
                continue;
            }
            if b == b'\'' {
                // Skip char literals like '{' or '\'' without tripping on Rust lifetimes ('a).
                if i + 2 < bytes.len() && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' {
                    i += 3;
                    continue;
                }
                if i + 3 < bytes.len() && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' {
                    i += 4;
                    continue;
                }
                i += 1;
                continue;
            }
            if b == b'{' {
                if let Some(depth) = tpl_expr_braces.last_mut() {
                    *depth = depth.saturating_add(1);
                }
            } else if b == b'}' {
                if let Some(depth) = tpl_expr_braces.last_mut() {
                    if *depth == 0 {
                        tpl_expr_braces.pop();
                        quote = b'`';
                        i += 1;
                        continue;
                    }
                    *depth -= 1;
                }
            }
            if b == b'{' || b == b'[' {
                let slot = usize::from(b == b'[');
                if stack.len() < MAX_FOLD_DEPTH && overflow_depth[0] == 0 && overflow_depth[1] == 0
                {
                    let closer = if b == b'{' { b'}' } else { b']' };
                    let level = stack.len().min(u8::MAX as usize) as u8;
                    stack.push((closer, line_idx, level));
                } else {
                    overflow_depth[slot] = overflow_depth[slot].saturating_add(1);
                }
            } else if b == b'}' || b == b']' {
                let slot = usize::from(b == b']');
                if overflow_depth[slot] > 0 {
                    overflow_depth[slot] -= 1;
                } else if let Some(pos) = stack.iter().rposition(|&(c, _, _)| c == b) {
                    let (_, start_line, level) = stack[pos];
                    stack.truncate(pos);
                    if line_idx > start_line {
                        regions.push(FoldRegion {
                            start_line,
                            end_line: line_idx,
                            level,
                            kind: FoldKind::Brace,
                        });
                    }
                }
            }
            i += 1;
        }
        // Single-quoted strings in JS/TS/CSS/etc. cannot span unescaped newlines; resetting
        // prevents an apostrophe in JSX/TSX text nodes (e.g. `<p>Don't</p>`) from swallowing EOF.
        if quote == b'\'' {
            quote = 0;
        }
    }
    regions
}

fn line_indent(line: &str) -> usize {
    let mut cols = 0usize;
    for b in line.bytes() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4,
            _ => break,
        }
    }
    cols
}

fn is_blank_or_hash_comment(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.starts_with('#')
}

fn detect_indent_regions(text: &str) -> Vec<FoldRegion> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut regions = Vec::new();
    let mut levels: Vec<usize> = Vec::new();

    for (i, &line) in lines.iter().enumerate() {
        if is_blank_or_hash_comment(line) {
            continue;
        }
        let cur = line_indent(line);
        while levels.last().is_some_and(|&top| top >= cur) {
            levels.pop();
        }
        let Some(first_child) = lines
            .iter()
            .enumerate()
            .skip(i + 1)
            .find_map(|(j, l)| (!is_blank_or_hash_comment(l)).then_some(j))
        else {
            continue;
        };
        if line_indent(lines[first_child]) <= cur {
            continue;
        }
        let mut end = first_child;
        for (j, &l) in lines.iter().enumerate().skip(first_child + 1) {
            if is_blank_or_hash_comment(l) {
                continue;
            }
            if line_indent(l) <= cur {
                break;
            }
            end = j;
        }
        if end > i {
            let level = levels.len().min(u8::MAX as usize) as u8;
            regions.push(FoldRegion {
                start_line: i,
                end_line: end,
                level,
                kind: FoldKind::Indent,
            });
            if levels.len() < MAX_FOLD_DEPTH {
                levels.push(cur);
            }
        }
    }
    regions
}

fn heading_level(line: &str) -> Option<u8> {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    match trimmed.as_bytes().get(hashes) {
        None | Some(b' ' | b'\t') => Some(hashes as u8),
        _ => None,
    }
}

fn detect_markdown_regions(text: &str) -> Vec<FoldRegion> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut regions = Vec::new();
    let mut heading_stack: Vec<(u8, usize)> = Vec::new();
    let mut open_fence: Option<(u8, usize, usize)> = None;

    for (idx, &line) in lines.iter().enumerate() {
        if let Some((fc, flen, start_line)) = open_fence {
            if crate::core::reader_markdown::is_closing_fence(line, fc, flen) {
                if idx > start_line {
                    let level = heading_stack.len().min(u8::MAX as usize) as u8;
                    regions.push(FoldRegion {
                        start_line,
                        end_line: idx,
                        level,
                        kind: FoldKind::Fence,
                    });
                }
                open_fence = None;
            }
            continue;
        }
        if let Some((fc, flen, _)) = crate::core::reader_markdown::parse_opening_fence(line) {
            open_fence = Some((fc, flen, idx));
            continue;
        }
        if let Some(lvl) = heading_level(line) {
            while let Some(&(top_lvl, start_line)) = heading_stack.last() {
                if top_lvl >= lvl {
                    heading_stack.pop();
                    let end = last_non_blank(&lines, start_line, idx.saturating_sub(1));
                    if end > start_line {
                        regions.push(FoldRegion {
                            start_line,
                            end_line: end,
                            level: top_lvl.saturating_sub(1),
                            kind: FoldKind::Heading,
                        });
                    }
                } else {
                    break;
                }
            }
            heading_stack.push((lvl, idx));
        }
    }
    let last_idx = lines.len().saturating_sub(1);
    while let Some((top_lvl, start_line)) = heading_stack.pop() {
        let end = last_non_blank(&lines, start_line, last_idx);
        if end > start_line {
            regions.push(FoldRegion {
                start_line,
                end_line: end,
                level: top_lvl.saturating_sub(1),
                kind: FoldKind::Heading,
            });
        }
    }
    regions
}

fn last_non_blank(lines: &[&str], start: usize, end: usize) -> usize {
    let mut cur = end.min(lines.len().saturating_sub(1));
    while cur > start && lines[cur].trim().is_empty() {
        cur -= 1;
    }
    cur
}
