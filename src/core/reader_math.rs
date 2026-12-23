//! Native Unicode math typography (`$$...$$` / `$...$`) and structured Mermaid diagram cards
//! for Markdown Reader Mode — zero WebView2, zero external dependencies, 100% safe Rust.

pub use crate::core::reader_mermaid::parse_mermaid_card;

/// Pre-processes Markdown text to convert display (`$$...$$`) and inline (`$...$`) LaTeX math
/// into crisp native Unicode math while skipping fenced/inline code and currency amounts
/// (e.g. `$19.99` and `$49.99`). Preserves exact line counts for accurate `source_line` mapping.
pub fn preprocess_markdown_math(markdown: &str) -> String {
    preprocess_math_inner(markdown, true)
}

/// Pre-processes inline `$...$` LaTeX math while leaving display `$$...$$` blocks intact for
/// `parse_display_math_block` so Reader Mode and HTML export can typeset 2D visual math & MathML.
pub(crate) fn preprocess_inline_math_only(markdown: &str) -> String {
    preprocess_math_inner(markdown, false)
}

fn preprocess_math_inner(markdown: &str, convert_display: bool) -> String {
    if !markdown.contains('$') {
        return markdown.to_owned();
    }

    let lines: Vec<&str> = markdown.split('\n').collect();
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut in_fence: Option<(u8, usize)> = None;
    let mut i = 0;

    while i < lines.len() {
        let raw_line = lines[i];
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();

        // Track fenced code blocks (``` or ~~~) identically to reader_markdown / reader_cache.
        if let Some((fc, flen)) = in_fence {
            out_lines.push(line.to_owned());
            if crate::core::reader_markdown::is_closing_fence(line, fc, flen) {
                in_fence = None;
            }
            i += 1;
            continue;
        }
        if let Some((fc, flen, _)) = crate::core::reader_markdown::parse_opening_fence(line) {
            in_fence = Some((fc, flen));
            out_lines.push(line.to_owned());
            i += 1;
            continue;
        }

        // Single-line display math: `$$ ... $$`
        if trimmed.starts_with("$$") && trimmed.ends_with("$$") && trimmed.len() > 4 {
            let inner = trimmed[2..trimmed.len() - 2].trim();
            if !inner.is_empty() {
                if convert_display {
                    out_lines.push(render_latex_math(inner));
                } else {
                    out_lines.push(line.to_owned());
                }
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
                if convert_display {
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
                } else {
                    for raw in &lines[i..=close] {
                        out_lines.push(raw.strip_suffix('\r').unwrap_or(raw).to_owned());
                    }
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

/// Parses a single-line (`$$ ... $$`) or multi-line (`$$\n...\n$$`) display math block at `lines[i]`.
pub(crate) fn parse_display_math_block(
    lines: &[&str],
    i: usize,
    src_line: usize,
) -> Option<(crate::core::reader::DocBlock, usize)> {
    let trimmed = lines[i].trim();
    if trimmed.starts_with("$$") && trimmed.ends_with("$$") && trimmed.len() > 4 {
        let inner = trimmed[2..trimmed.len() - 2].trim();
        if !inner.is_empty() {
            return Some((
                crate::core::reader::DocBlock::MathBlock {
                    latex: inner.to_owned(),
                    fallback: render_latex_math(inner),
                    source_line: src_line,
                },
                i + 1,
            ));
        }
    }
    if trimmed == "$$" {
        for (offset, candidate) in lines[i + 1..].iter().enumerate() {
            if candidate.trim() == "$$" {
                let close = i + 1 + offset;
                let mut parts = Vec::new();
                for l in &lines[i + 1..close] {
                    let c = l.trim();
                    if !c.is_empty() {
                        parts.push(c);
                    }
                }
                if !parts.is_empty() {
                    let latex = parts.join(" ");
                    let fallback = render_latex_math(&latex);
                    return Some((
                        crate::core::reader::DocBlock::MathBlock {
                            latex,
                            fallback,
                            source_line: src_line,
                        },
                        close + 1,
                    ));
                }
                return None;
            }
        }
    }
    None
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
            '^' | '_' => {
                i += 1;
                if let Some(arg) = consume_math_arg(&chars, &mut i) {
                    let rendered_arg = render_latex_math_inner(&arg, depth + 1);
                    let mapped = if ch == '^' {
                        to_superscript(&rendered_arg)
                    } else {
                        to_subscript(&rendered_arg)
                    };
                    if let Some(script) = mapped {
                        out.push_str(&script);
                    } else {
                        out.push(ch);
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
                push_grouped(&rendered, out);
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

fn push_grouped(s: &str, out: &mut String) {
    if is_simple_token(s) {
        out.push_str(s);
    } else {
        out.push('(');
        out.push_str(s);
        out.push(')');
    }
}

fn format_fraction(num: &str, den: &str, out: &mut String) {
    push_grouped(num, out);
    out.push('/');
    push_grouped(den, out);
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
