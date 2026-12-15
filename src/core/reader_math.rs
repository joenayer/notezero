//! Native Unicode math typography (`$$...$$` / `$...$`) and structured Mermaid diagram cards
//! for Markdown Reader Mode — zero WebView2, zero external dependencies, 100% safe Rust.

use std::collections::HashMap;

use crate::core::reader::{AlertKind, DocBlock, DocSpan, ListItem, SpanStyle};

/// Pre-processes Markdown text to convert display (`$$...$$`) and inline (`$...$`) LaTeX math
/// into crisp native Unicode math while skipping fenced/inline code and currency amounts
/// (e.g. `$19.99` and `$49.99`). Preserves exact line counts for accurate `source_line` mapping.
pub fn preprocess_markdown_math(markdown: &str) -> String {
    if !markdown.contains('$') {
        return markdown.to_owned();
    }

    let lines: Vec<&str> = markdown.split('\n').collect();
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut in_fence: Option<char> = None;
    let mut i = 0;

    while i < lines.len() {
        let raw_line = lines[i];
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();

        // Track fenced code blocks (``` or ~~~) and leave them completely untouched.
        if let Some(fence_ch) = in_fence {
            out_lines.push(line.to_owned());
            if is_fence_delimiter(trimmed, fence_ch) {
                in_fence = None;
            }
            i += 1;
            continue;
        }
        if let Some(fence_ch) = opening_fence_char(trimmed) {
            in_fence = Some(fence_ch);
            out_lines.push(line.to_owned());
            i += 1;
            continue;
        }

        // Single-line display math: `$$ ... $$`
        if trimmed.starts_with("$$") && trimmed.ends_with("$$") && trimmed.len() > 4 {
            let inner = trimmed[2..trimmed.len() - 2].trim();
            if !inner.is_empty() {
                out_lines.push(render_latex_math(inner));
                i += 1;
                continue;
            }
        }

        // Multi-line display math: opening `$$` on its own line through closing `$$`
        if trimmed == "$$" {
            let mut end_idx = None;
            for (offset, candidate) in lines[i + 1..].iter().enumerate() {
                let c = candidate.strip_suffix('\r').unwrap_or(candidate).trim();
                if c == "$$" {
                    end_idx = Some(i + 1 + offset);
                    break;
                }
            }
            if let Some(close) = end_idx {
                let mut inner_parts = Vec::new();
                for inner_line in &lines[i + 1..close] {
                    let clean = inner_line.strip_suffix('\r').unwrap_or(inner_line).trim();
                    if !clean.is_empty() {
                        inner_parts.push(clean);
                    }
                }
                let rendered = render_latex_math(&inner_parts.join(" "));
                out_lines.push(rendered);
                // Emit empty lines to preserve exact line numbering for downstream headings.
                for _ in i + 1..=close {
                    out_lines.push(String::new());
                }
                i = close + 1;
                continue;
            }
        }

        out_lines.push(replace_inline_math_in_line(line));
        i += 1;
    }

    out_lines.join("\n")
}

/// Maximum recursion depth for nested LaTeX groups (`^{...}`, `\frac`, `\sqrt`) to prevent
/// stack overflow on pathological input (especially on Windows' 1 MiB default thread stack).
const MAX_MATH_DEPTH: usize = 32;

/// Converts a LaTeX math expression into native Unicode typography.
pub fn render_latex_math(latex: &str) -> String {
    render_latex_math_inner(latex, 0)
}

fn render_latex_math_inner(latex: &str, depth: usize) -> String {
    let trimmed = latex.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if depth >= MAX_MATH_DEPTH {
        return trimmed.to_owned();
    }

    let chars: Vec<char> = trimmed.chars().collect();
    let mut out = String::with_capacity(trimmed.len() * 2);
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '\\' => {
                i += 1;
                if i >= chars.len() {
                    break;
                }
                if chars[i].is_ascii_alphabetic() {
                    let start = i;
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let cmd: String = chars[start..i].iter().collect();
                    handle_latex_command(&cmd, &chars, &mut i, &mut out, depth);
                } else {
                    match chars[i] {
                        ',' | ';' | ':' => out.push(' '),
                        '!' => {}
                        '{' | '}' | '\\' | '%' | '$' | '_' | '#' => out.push(chars[i]),
                        other => out.push(other),
                    }
                    i += 1;
                }
            }
            '^' => {
                i += 1;
                if let Some(arg) = consume_math_arg(&chars, &mut i) {
                    let rendered_arg = render_latex_math_inner(&arg, depth + 1);
                    if let Some(sup) = to_superscript(&rendered_arg) {
                        out.push_str(&sup);
                    } else {
                        out.push('^');
                        if rendered_arg.chars().count() > 1 {
                            out.push('(');
                            out.push_str(&rendered_arg);
                            out.push(')');
                        } else {
                            out.push_str(&rendered_arg);
                        }
                    }
                }
            }
            '_' => {
                i += 1;
                if let Some(arg) = consume_math_arg(&chars, &mut i) {
                    let rendered_arg = render_latex_math_inner(&arg, depth + 1);
                    if let Some(sub) = to_subscript(&rendered_arg) {
                        out.push_str(&sub);
                    } else {
                        out.push('_');
                        if rendered_arg.chars().count() > 1 {
                            out.push('(');
                            out.push_str(&rendered_arg);
                            out.push(')');
                        } else {
                            out.push_str(&rendered_arg);
                        }
                    }
                }
            }
            '{' | '}' => {
                i += 1;
            }
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }

    collapse_extra_spaces(&out)
}

/// Parses a `mermaid` fenced code block into a structured `DocBlock::Alert` (`AlertKind::Note`)
/// card with human-readable flow edges, participants, or diagram items.
pub fn parse_mermaid_card(code: &str, source_line: usize) -> DocBlock {
    let mut non_empty_lines: Vec<&str> = Vec::new();
    for raw in code.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        non_empty_lines.push(trimmed);
    }

    let first = non_empty_lines.first().copied().unwrap_or("");
    let (diagram_label, kind) = detect_mermaid_kind(first);
    let body_lines = if non_empty_lines.len() > 1 {
        &non_empty_lines[1..]
    } else {
        &[]
    };

    let title_style = SpanStyle {
        bold: true,
        ..Default::default()
    };
    let mut blocks: Vec<DocBlock> = vec![DocBlock::Paragraph {
        source_line,
        spans: vec![DocSpan {
            text: format!("Mermaid Diagram · {diagram_label}"),
            style: title_style,
        }],
    }];

    let (summary_note, items) = extract_mermaid_details(kind, body_lines, source_line);
    if let Some(note) = summary_note {
        blocks.push(DocBlock::Paragraph {
            source_line,
            spans: vec![DocSpan::plain(note)],
        });
    }

    if !items.is_empty() {
        blocks.push(DocBlock::List { items });
    } else {
        blocks.push(DocBlock::CodeBlock {
            lang: "mermaid".to_owned(),
            code: code.to_owned(),
            source_line,
        });
    }

    DocBlock::Alert {
        kind: AlertKind::Note,
        blocks,
        source_line,
    }
}

// --- Inline Math Detection (Currency-Safe) ---

fn replace_inline_math_in_line(line: &str) -> String {
    if !line.contains('$') {
        return line.to_owned();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut in_code_ticks: usize = 0;

    while i < bytes.len() {
        // Respect inline code spans (`...`).
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let tick_len = i - start;
            if in_code_ticks == 0 {
                in_code_ticks = tick_len;
            } else if in_code_ticks == tick_len {
                in_code_ticks = 0;
            }
            out.push_str(&line[start..i]);
            continue;
        }

        if in_code_ticks > 0 {
            let ch = line[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }

        // Preserve escaped `\$`.
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'$' {
            out.push_str("\\$");
            i += 2;
            continue;
        }

        // Inline display math `$$...$$` embedded in a line.
        if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'$' {
            if let Some(rel_end) = line[i + 2..].find("$$") {
                let inner = line[i + 2..i + 2 + rel_end].trim();
                if !inner.is_empty() {
                    out.push_str(&render_latex_math(inner));
                    i = i + 2 + rel_end + 2;
                    continue;
                }
            }
        }

        // Inline `$...$` with strict currency non-collision guards.
        if bytes[i] == b'$' {
            let prev_is_alnum = i > 0 && bytes[i - 1].is_ascii_alphanumeric();
            if !prev_is_alnum {
                if let Some((end_idx, inner)) = find_inline_math_span(line, i) {
                    out.push_str(&render_latex_math(inner));
                    i = end_idx + 1;
                    continue;
                }
            }
        }

        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_inline_math_span(line: &str, open_idx: usize) -> Option<(usize, &str)> {
    let bytes = line.as_bytes();
    let start = open_idx + 1;
    if start >= bytes.len() || bytes[start].is_ascii_whitespace() || bytes[start] == b'$' {
        return None;
    }

    let mut j = start;
    while j < bytes.len() {
        if bytes[j] == b'\\' && j + 1 < bytes.len() {
            j += 2;
            continue;
        }
        if bytes[j] == b'$' {
            let inner = &line[start..j];
            let next_is_digit = j + 1 < bytes.len() && bytes[j + 1].is_ascii_digit();
            if is_valid_inline_math(inner, next_is_digit) {
                return Some((j, inner));
            }
            return None;
        }
        j += 1;
    }
    None
}

fn is_valid_inline_math(inner: &str, next_is_digit: bool) -> bool {
    if inner.is_empty() || next_is_digit {
        return false;
    }
    if inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace) {
        return false;
    }
    // Reject digit/currency-only spans like `$100$`, `$19.99$`, `$1,200$`.
    let has_non_currency_char = inner
        .chars()
        .any(|c| !c.is_ascii_digit() && !matches!(c, '.' | ',' | '+' | '-' | ' ' | '%'));
    if !has_non_currency_char {
        return false;
    }
    // Reject spans starting with a digit followed by prose spaces (e.g. `$19.99 and $49.99`).
    if inner.as_bytes()[0].is_ascii_digit()
        && inner.contains(' ')
        && !inner.contains('\\')
        && !inner.contains('=')
        && !inner.contains('^')
        && !inner.contains('_')
    {
        return false;
    }
    true
}

fn opening_fence_char(trimmed: &str) -> Option<char> {
    if trimmed.starts_with("```") {
        Some('`')
    } else if trimmed.starts_with("~~~") {
        Some('~')
    } else {
        None
    }
}

fn is_fence_delimiter(trimmed: &str, ch: char) -> bool {
    let mut count = 0;
    for c in trimmed.chars() {
        if c == ch {
            count += 1;
        } else {
            return false;
        }
    }
    count >= 3
}

// --- LaTeX Command & Script Helpers ---

fn handle_latex_command(cmd: &str, chars: &[char], i: &mut usize, out: &mut String, depth: usize) {
    match cmd {
        "frac" | "dfrac" | "tfrac" => {
            let num = consume_math_arg(chars, i).unwrap_or_default();
            let den = consume_math_arg(chars, i).unwrap_or_default();
            let r_num = render_latex_math_inner(&num, depth + 1);
            let r_den = render_latex_math_inner(&den, depth + 1);
            format_fraction(&r_num, &r_den, out);
            return;
        }
        "sqrt" => {
            // Optional root index `[n]`
            skip_spaces(chars, i);
            if *i < chars.len() && chars[*i] == '[' {
                *i += 1;
                let start = *i;
                while *i < chars.len() && chars[*i] != ']' {
                    *i += 1;
                }
                let deg: String = chars[start..*i].iter().collect();
                if *i < chars.len() {
                    *i += 1;
                }
                if let Some(sup) = to_superscript(deg.trim()) {
                    out.push_str(&sup);
                }
            }
            out.push('√');
            if let Some(arg) = consume_math_arg(chars, i) {
                let rendered = render_latex_math_inner(&arg, depth + 1);
                if is_simple_token(&rendered) {
                    out.push_str(&rendered);
                } else {
                    out.push('(');
                    out.push_str(&rendered);
                    out.push(')');
                }
            }
            return;
        }
        "text" | "mathrm" | "mathbf" | "mathit" | "mathsf" | "mathtt" | "operatorname" => {
            if let Some(arg) = consume_math_arg(chars, i) {
                out.push_str(&arg);
            }
            return;
        }
        "left" | "right" | "displaystyle" | "textstyle" => return,
        "quad" | "qquad" => {
            out.push(' ');
            return;
        }
        _ => {}
    }

    if let Some(sym) = lookup_latex_symbol(cmd) {
        out.push_str(sym);
    } else {
        out.push_str(cmd);
    }
}

fn format_fraction(num: &str, den: &str, out: &mut String) {
    if is_simple_token(num) {
        out.push_str(num);
    } else {
        out.push('(');
        out.push_str(num);
        out.push(')');
    }
    out.push('/');
    if is_simple_token(den) {
        out.push_str(den);
    } else {
        out.push('(');
        out.push_str(den);
        out.push(')');
    }
}

fn is_simple_token(s: &str) -> bool {
    !s.is_empty()
        && !s.contains(' ')
        && !s.contains('+')
        && !s.contains('-')
        && !s.contains('=')
        && !s.contains('/')
}

fn skip_spaces(chars: &[char], i: &mut usize) {
    while *i < chars.len() && chars[*i].is_whitespace() {
        *i += 1;
    }
}

fn consume_math_arg(chars: &[char], i: &mut usize) -> Option<String> {
    skip_spaces(chars, i);
    if *i >= chars.len() {
        return None;
    }
    if chars[*i] == '{' {
        *i += 1;
        let start = *i;
        let mut depth = 1usize;
        while *i < chars.len() && depth > 0 {
            if chars[*i] == '{' {
                depth += 1;
            } else if chars[*i] == '}' {
                depth -= 1;
                if depth == 0 {
                    let arg: String = chars[start..*i].iter().collect();
                    *i += 1;
                    return Some(arg);
                }
            }
            *i += 1;
        }
        return Some(chars[start..*i].iter().collect());
    }
    if chars[*i] == '\\' {
        let start = *i;
        *i += 1;
        while *i < chars.len() && chars[*i].is_ascii_alphabetic() {
            *i += 1;
        }
        return Some(chars[start..*i].iter().collect());
    }
    let ch = chars[*i];
    *i += 1;
    Some(ch.to_string())
}

const LATEX_SYMBOL_PAIRS: &str = "\
alpha α beta β gamma γ delta δ epsilon ε varepsilon ε zeta ζ eta η \
theta θ vartheta θ iota ι kappa κ lambda λ mu μ nu ν xi ξ pi π varpi π \
rho ρ varrho ρ sigma σ varsigma σ tau τ upsilon υ phi φ varphi φ chi χ psi ψ omega ω \
Gamma Γ Delta Δ Theta Θ Lambda Λ Xi Ξ Pi Π Sigma Σ Upsilon Υ Phi Φ Psi Ψ Omega Ω \
sum ∑ prod ∏ int ∫ iint ∬ oint ∮ partial ∂ nabla ∇ \
le ≤ leq ≤ ge ≥ geq ≥ neq ≠ ne ≠ approx ≈ equiv ≡ sim ∼ infty ∞ \
pm ± mp ∓ times × div ÷ cdot · circ ∘ \
to → rightarrow → leftarrow ← leftrightarrow ↔ Rightarrow ⇒ implies ⇒ \
Leftarrow ⇐ Leftrightarrow ⇔ iff ⇔ mapsto ↦ \
in ∈ notin ∉ subset ⊂ subseteq ⊆ cup ∪ cap ∩ emptyset ∅ varnothing ∅ \
forall ∀ exists ∃ neg ¬ lnot ¬ land ∧ wedge ∧ lor ∨ vee ∨ \
dots … ldots … cdots … degree ° angle ∠ perp ⊥ parallel ∥";

const SUPERSCRIPT_KEYS: &str = "0123456789+-=()nixyabcdekmt ";
const SUPERSCRIPT_VALS: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱˣʸᵃᵇᶜᵈᵉᵏᵐᵗ ";
const SUBSCRIPT_KEYS: &str = "0123456789+-=()aeijkmnoprstuvx ";
const SUBSCRIPT_VALS: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑᵢⱼₖₘₙₒₚᵣₛₜᵤᵥₓ ";

fn lookup_latex_symbol(cmd: &str) -> Option<&'static str> {
    let mut it = LATEX_SYMBOL_PAIRS.split_whitespace();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        if k == cmd {
            return Some(v);
        }
    }
    None
}

fn map_script_chars(s: &str, keys: &str, vals: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len() * 3);
    for ch in s.chars() {
        let idx = keys.chars().position(|k| k == ch)?;
        let mapped = vals.chars().nth(idx)?;
        out.push(mapped);
    }
    Some(out)
}

fn to_superscript(s: &str) -> Option<String> {
    map_script_chars(s, SUPERSCRIPT_KEYS, SUPERSCRIPT_VALS)
}

fn to_subscript(s: &str) -> Option<String> {
    map_script_chars(s, SUBSCRIPT_KEYS, SUBSCRIPT_VALS)
}

fn collapse_extra_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch == ' ' {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_owned()
}

// --- Structured Mermaid Diagram Parser ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MermaidKind {
    Flowchart,
    Sequence,
    Class,
    State,
    Er,
    Gantt,
    Pie,
    Generic,
}

fn detect_mermaid_kind(header: &str) -> (&'static str, MermaidKind) {
    let token = header.split_whitespace().next().unwrap_or("");
    let lower = token.to_ascii_lowercase();
    if lower == "flowchart" || lower == "graph" {
        ("Flowchart", MermaidKind::Flowchart)
    } else if lower == "sequencediagram" {
        ("Sequence Diagram", MermaidKind::Sequence)
    } else if lower == "classdiagram" {
        ("Class Diagram", MermaidKind::Class)
    } else if lower.starts_with("statediagram") {
        ("State Diagram", MermaidKind::State)
    } else if lower == "erdiagram" {
        ("ER Diagram", MermaidKind::Er)
    } else if lower == "gantt" {
        ("Gantt Chart", MermaidKind::Gantt)
    } else if lower == "pie" {
        ("Pie Chart", MermaidKind::Pie)
    } else {
        ("Diagram", MermaidKind::Generic)
    }
}

fn extract_mermaid_details(
    kind: MermaidKind,
    lines: &[&str],
    source_line: usize,
) -> (Option<String>, Vec<ListItem>) {
    let mut participants: Vec<String> = Vec::new();
    let mut entries: Vec<String> = Vec::new();
    let mut node_labels: HashMap<String, String> = HashMap::new();

    for &raw in lines {
        let line = raw.trim().trim_end_matches(';');
        if line.is_empty()
            || line.starts_with("classDef ")
            || line.starts_with("style ")
            || line.starts_with("linkStyle ")
            || line == "end"
        {
            continue;
        }

        match kind {
            MermaidKind::Flowchart => {
                if let Some(edge) = parse_flowchart_edge(line, &mut node_labels) {
                    entries.push(edge);
                } else if let Some(sub) = line.strip_prefix("subgraph ") {
                    entries.push(format!("Subgraph: {}", clean_mermaid_node(sub)));
                }
            }
            MermaidKind::Sequence => {
                if let Some(p) = line
                    .strip_prefix("participant ")
                    .or_else(|| line.strip_prefix("actor "))
                {
                    let name = p.split(" as ").last().unwrap_or(p).trim();
                    if !name.is_empty() {
                        participants.push(name.to_owned());
                    }
                } else if let Some(msg) = parse_sequence_message(line) {
                    entries.push(msg);
                }
            }
            MermaidKind::State => {
                if let Some(edge) = parse_state_transition(line) {
                    entries.push(edge);
                }
            }
            MermaidKind::Class | MermaidKind::Er => {
                if let Some(rel) = parse_generic_arrow(line) {
                    entries.push(rel);
                } else if let Some(cls) = line.strip_prefix("class ") {
                    entries.push(format!("Class {}", cls.trim_end_matches('{').trim()));
                }
            }
            MermaidKind::Gantt | MermaidKind::Pie => {
                if let Some(title) = line.strip_prefix("title ") {
                    participants.push(title.trim().to_owned());
                } else if let Some(sec) = line.strip_prefix("section ") {
                    entries.push(format!("Section: {}", sec.trim()));
                } else if line.contains(':') {
                    entries.push(line.replace('"', ""));
                }
            }
            MermaidKind::Generic => {
                if let Some(rel) = parse_generic_arrow(line) {
                    entries.push(rel);
                }
            }
        }
    }

    let summary = if !participants.is_empty() {
        let label = match kind {
            MermaidKind::Sequence => "Participants",
            MermaidKind::Gantt | MermaidKind::Pie => "Title",
            _ => "Summary",
        };
        Some(format!("{label}: {}", participants.join(", ")))
    } else {
        None
    };

    let items = entries
        .into_iter()
        .enumerate()
        .map(|(idx, text)| ListItem {
            depth: 0,
            ordered: false,
            index: idx as u64,
            task: None,
            source_line: source_line + idx + 1,
            spans: vec![DocSpan::plain(text)],
        })
        .collect();

    (summary, items)
}

fn parse_flowchart_edge(line: &str, labels: &mut HashMap<String, String>) -> Option<String> {
    let connectors = ["-.->", "==>", "-->", "---", "->"];
    for conn in connectors {
        if let Some((lhs, rhs)) = line.split_once(conn) {
            let from = resolve_mermaid_node(lhs, labels);
            let rhs_trim = rhs.trim();
            let (label, to_raw) = if let Some(rest) = rhs_trim.strip_prefix('|') {
                if let Some((lbl, target)) = rest.split_once('|') {
                    (Some(lbl.trim()), target.trim())
                } else {
                    (None, rhs_trim)
                }
            } else {
                (None, rhs_trim)
            };
            let to = resolve_mermaid_node(to_raw, labels);
            if !from.is_empty() && !to.is_empty() {
                return Some(match label {
                    Some(lbl) if !lbl.is_empty() => format!("{from} → {to} ({lbl})"),
                    _ => format!("{from} → {to}"),
                });
            }
        }
    }
    None
}

fn resolve_mermaid_node(raw: &str, labels: &mut HashMap<String, String>) -> String {
    let trimmed = raw.trim();
    for (open, close) in [
        ("((", "))"),
        ("([", "])"),
        ("[[", "]]"),
        ("[", "]"),
        ("(", ")"),
        ("{", "}"),
    ] {
        if let Some(start) = trimmed.find(open) {
            if let Some(end) = trimmed.rfind(close) {
                if end > start + open.len() {
                    let id = trimmed[..start].trim();
                    let inner = trimmed[start + open.len()..end].trim().trim_matches('"');
                    if !inner.is_empty() {
                        if !id.is_empty() {
                            labels.insert(id.to_owned(), inner.to_owned());
                        }
                        return inner.to_owned();
                    }
                }
            }
        }
    }
    let clean = trimmed.trim_matches('"');
    labels
        .get(clean)
        .cloned()
        .unwrap_or_else(|| clean.to_owned())
}

fn parse_sequence_message(line: &str) -> Option<String> {
    let arrows = ["-->>", "->>", "-->", "->", "--x", "-x"];
    for arrow in arrows {
        if let Some((lhs, rhs)) = line.split_once(arrow) {
            let from = lhs.trim();
            let (to, msg) = match rhs.split_once(':') {
                Some((t, m)) => (t.trim(), Some(m.trim())),
                None => (rhs.trim(), None),
            };
            if !from.is_empty() && !to.is_empty() {
                return Some(match msg {
                    Some(m) if !m.is_empty() => format!("{from} → {to}: {m}"),
                    _ => format!("{from} → {to}"),
                });
            }
        }
    }
    None
}

fn parse_state_transition(line: &str) -> Option<String> {
    let (lhs, rhs) = line.split_once("-->")?;
    let from = normalize_state_name(lhs.trim());
    let (to_raw, label) = match rhs.split_once(':') {
        Some((t, l)) => (t.trim(), Some(l.trim())),
        None => (rhs.trim(), None),
    };
    let to = normalize_state_name(to_raw);
    Some(match label {
        Some(lbl) if !lbl.is_empty() => format!("{from} → {to} ({lbl})"),
        _ => format!("{from} → {to}"),
    })
}

fn normalize_state_name(raw: &str) -> String {
    if raw == "[*]" {
        "Start/End".to_owned()
    } else {
        raw.to_owned()
    }
}

fn parse_generic_arrow(line: &str) -> Option<String> {
    let arrows = ["<|--", "*--", "o--", "||--o{", "}o--||", "-->", "->"];
    for arrow in arrows {
        if let Some((lhs, rhs)) = line.split_once(arrow) {
            let from = clean_mermaid_node(lhs);
            let (to_raw, label) = match rhs.split_once(':') {
                Some((t, l)) => (t.trim(), Some(l.trim())),
                None => (rhs.trim(), None),
            };
            let to = clean_mermaid_node(to_raw);
            if !from.is_empty() && !to.is_empty() {
                return Some(match label {
                    Some(lbl) if !lbl.is_empty() => format!("{from} → {to} ({lbl})"),
                    _ => format!("{from} → {to}"),
                });
            }
        }
    }
    None
}

fn clean_mermaid_node(raw: &str) -> String {
    let trimmed = raw.trim();
    for (open, close) in [
        ("((", "))"),
        ("([", "])"),
        ("[[", "]]"),
        ("[", "]"),
        ("(", ")"),
        ("{", "}"),
    ] {
        if let Some(start) = trimmed.find(open) {
            if let Some(end) = trimmed.rfind(close) {
                if end > start + open.len() {
                    let inner = trimmed[start + open.len()..end].trim().trim_matches('"');
                    if !inner.is_empty() {
                        return inner.to_owned();
                    }
                }
            }
        }
    }
    trimmed.trim_matches('"').to_owned()
}
