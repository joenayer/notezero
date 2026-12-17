//! Structured Mermaid diagram card parser for Markdown Reader Mode
//! — zero WebView2, zero external dependencies, 100% safe Rust.

use crate::core::reader::{AlertKind, DocBlock, DocSpan, ListItem, SpanStyle};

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
    let mut node_labels: Vec<(String, String)> = Vec::new();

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

fn parse_flowchart_edge(line: &str, labels: &mut Vec<(String, String)>) -> Option<String> {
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

fn resolve_mermaid_node(raw: &str, labels: &mut Vec<(String, String)>) -> String {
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
                            if let Some((_, val)) = labels.iter_mut().find(|(k, _)| k == id) {
                                val.clear();
                                val.push_str(inner);
                            } else {
                                labels.push((id.to_owned(), inner.to_owned()));
                            }
                        }
                        return inner.to_owned();
                    }
                }
            }
        }
    }
    let clean = trimmed.trim_matches('"');
    labels
        .iter()
        .find(|(k, _)| k == clean)
        .map(|(_, v)| v.clone())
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
