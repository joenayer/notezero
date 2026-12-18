//! Zero-dependency `[[WikiLinks]]`, lightweight folder backlinks, and workspace
//! `#tag` / `todo:` rollup index for NoteZero's Markdown PKM workflow (zero SQLite).

use std::fs;
use std::path::{Path, PathBuf};

use crate::core::checkbox::find_task_marker;

pub const WIKILINK_SCHEME: &str = "wikilink:";

const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    "__pycache__",
    ".venv",
    "venv",
];

/// A single backlink occurrence pointing to a target note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklinkHit {
    pub rel_path: String,
    pub full_path: PathBuf,
    pub line_1based: usize,
    pub snippet: String,
}

/// A workspace `#tag` or open `todo:` item surfaced in Quick Open / Find-in-Files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkmPaletteItem {
    pub label: String,
    pub full_path: PathBuf,
    pub line_1based: usize,
}

/// Parses `[[target]]`, `[[target|alias]]`, or `[[target#heading|alias]]` starting at `start`.
/// Returns `(display_label, raw_target, next_byte_index)`.
pub fn parse_wikilink_at(input: &str, start: usize) -> Option<(String, String, usize)> {
    let bytes = input.as_bytes();
    if start + 4 > bytes.len() || bytes[start] != b'[' || bytes[start + 1] != b'[' {
        return None;
    }
    let body_start = start + 2;
    let scan_end = (body_start + 242).min(bytes.len());
    let mut end_pos = None;
    let mut j = body_start;
    while j + 1 < scan_end {
        let b = bytes[j];
        if b == b']' && bytes[j + 1] == b']' {
            end_pos = Some(j);
            break;
        }
        if b == b'\n' || b == b'\r' || b == b'[' || b == b']' {
            return None;
        }
        j += 1;
    }
    let end_abs = end_pos?;
    let inner = input.get(body_start..end_abs)?;
    if inner.is_empty() || inner.len() > 240 {
        return None;
    }
    let (target_raw, alias_opt) = match inner.split_once('|') {
        Some((t, a)) => (t.trim(), Some(a.trim())),
        None => (inner.trim(), None),
    };
    if target_raw.is_empty() {
        return None;
    }
    let display = match alias_opt {
        Some(a) if !a.is_empty() => a.to_owned(),
        _ => target_raw.to_owned(),
    };
    Some((display, target_raw.to_owned(), end_abs + 2))
}

/// Resolves a `[[target]]` note name against the active file's directory first, then
/// `workspace_root` (if open). Matches `<target>`, `<target>.md`, or case-insensitive stem.
pub fn resolve_wikilink(
    raw_target: &str,
    active_file: Option<&Path>,
    workspace_root: Option<&Path>,
) -> Option<PathBuf> {
    let note_part = raw_target
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .replace('\\', "/");
    if note_part.is_empty() || note_part.contains("..") {
        return None;
    }
    let active_dir = active_file.and_then(Path::parent);
    if let Some(dir) = active_dir {
        if let Some(found) = probe_dir_direct(dir, &note_part) {
            return Some(found);
        }
    }
    if let Some(root) = workspace_root {
        if let Some(found) = probe_dir_direct(root, &note_part) {
            return Some(found);
        }
        let target_lower = note_part.to_ascii_lowercase();
        let target_md_lower = if target_lower.ends_with(".md") {
            target_lower.clone()
        } else {
            format!("{target_lower}.md")
        };
        let mut found = None;
        let mut budget = 1024usize;
        search_workspace_note(
            root,
            &target_lower,
            &target_md_lower,
            0,
            &mut budget,
            &mut found,
        );
        if found.is_some() {
            return found;
        }
    }
    None
}

fn probe_dir_direct(dir: &Path, note_part: &str) -> Option<PathBuf> {
    let exact = dir.join(note_part);
    if exact.is_file() {
        return Some(exact);
    }
    if !note_part.to_ascii_lowercase().ends_with(".md") {
        let with_md = dir.join(format!("{note_part}.md"));
        if with_md.is_file() {
            return Some(with_md);
        }
    }
    // Case-insensitive single-directory scan for filename match on Linux/case-sensitive FS.
    let target_stem = note_part.to_ascii_lowercase();
    let target_md = format!("{target_stem}.md");
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let nl = name.to_ascii_lowercase();
                if nl == target_stem || nl == target_md {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn search_workspace_note(
    dir: &Path,
    target_lower: &str,
    target_md_lower: &str,
    depth: usize,
    budget: &mut usize,
    found: &mut Option<PathBuf>,
) {
    if found.is_some() || depth > 8 || *budget == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if found.is_some() || *budget == 0 {
            return;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if ft.is_dir() {
            if !IGNORED_DIRS.iter().any(|ig| ig.eq_ignore_ascii_case(name)) {
                search_workspace_note(
                    &path,
                    target_lower,
                    target_md_lower,
                    depth + 1,
                    budget,
                    found,
                );
            }
        } else if ft.is_file() {
            *budget = budget.saturating_sub(1);
            let nl = name.to_ascii_lowercase();
            if nl == target_lower || nl == target_md_lower {
                *found = Some(path);
                return;
            }
        }
    }
}

/// Scans `root_dir` for Markdown files containing `[[<stem>]]` backlinks to `note_path`.
pub fn find_backlinks(note_path: &Path, root_dir: &Path, limit: usize) -> Vec<BacklinkHit> {
    let Some(stem) = note_path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let stem_lower = stem.to_ascii_lowercase();
    if stem_lower.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut file_budget = 512usize;
    walk_markdown_files(root_dir, "", 0, &mut file_budget, &mut |rel, full| {
        if hits.len() >= limit || full == note_path {
            return;
        }
        let Ok(raw) = fs::read_to_string(full) else {
            return;
        };
        for (idx, line) in raw.lines().enumerate() {
            if line_has_wikilink_to(line, &stem_lower) {
                hits.push(BacklinkHit {
                    rel_path: rel.to_owned(),
                    full_path: full.to_path_buf(),
                    line_1based: idx + 1,
                    snippet: line.trim().chars().take(120).collect(),
                });
                if hits.len() >= limit {
                    return;
                }
            }
        }
    });
    hits
}

fn line_has_wikilink_to(line: &str, stem_lower: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if bytes[i] == b'[' && bytes[i + 1] == b'[' {
            if let Some((_, target, next_i)) = parse_wikilink_at(line, i) {
                let note = target.split('#').next().unwrap_or("").trim();
                let note_stem = Path::new(note)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(note);
                if note_stem.eq_ignore_ascii_case(stem_lower) {
                    return true;
                }
                i = next_i;
                continue;
            }
        }
        i += 1;
    }
    false
}

/// Builds a lightweight `#tag` + open `todo:` rollup across Markdown files in `root_dir`.
pub fn scan_workspace_pkm_index(root_dir: &Path, max_items: usize) -> Vec<PkmPaletteItem> {
    let mut out = Vec::new();
    let mut file_budget = 512usize;
    walk_markdown_files(root_dir, "", 0, &mut file_budget, &mut |rel, full| {
        if out.len() >= max_items {
            return;
        }
        let Ok(meta) = fs::metadata(full) else {
            return;
        };
        if meta.len() > 262_144 {
            return;
        }
        let Ok(raw) = fs::read_to_string(full) else {
            return;
        };
        let mut seen_tags: Vec<String> = Vec::new();
        let mut in_fence = false;
        let mut in_fm = false;
        for (idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if idx == 0 && trimmed == "---" {
                in_fm = true;
                continue;
            }
            if in_fm {
                if trimmed == "---" || trimmed == "..." {
                    in_fm = false;
                    continue;
                }
                if let Some(rest) = trimmed
                    .strip_prefix("tags:")
                    .or_else(|| trimmed.strip_prefix("Tags:"))
                {
                    for tok in rest
                        .trim()
                        .trim_matches(|c| c == '[' || c == ']')
                        .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    {
                        let tag = tok
                            .trim()
                            .trim_matches(|c| c == '"' || c == '\'' || c == '#');
                        if is_valid_tag(tag) {
                            let lower = tag.to_ascii_lowercase();
                            if !seen_tags.iter().any(|t| t == &lower) {
                                seen_tags.push(lower.clone());
                                out.push(PkmPaletteItem {
                                    label: format!("#{lower} — {rel}"),
                                    full_path: full.to_path_buf(),
                                    line_1based: idx + 1,
                                });
                            }
                        }
                    }
                }
                continue;
            }
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            // Open GFM task checkbox (`- [ ] ...`)
            if let Some((bracket_off, false)) = find_task_marker(line) {
                let task_text = line[bracket_off + 3..].trim();
                if !task_text.is_empty() && out.len() < max_items {
                    let preview: String = task_text.chars().take(72).collect();
                    out.push(PkmPaletteItem {
                        label: format!("todo: {preview} — {rel}:L{}", idx + 1),
                        full_path: full.to_path_buf(),
                        line_1based: idx + 1,
                    });
                }
            }
            // Inline `#tag` tokens (not ATX headings or hex colors)
            for tag in extract_inline_tags(line) {
                if out.len() >= max_items {
                    break;
                }
                if !seen_tags.iter().any(|t| t == &tag) {
                    seen_tags.push(tag.clone());
                    out.push(PkmPaletteItem {
                        label: format!("#{tag} — {rel}"),
                        full_path: full.to_path_buf(),
                        line_1based: idx + 1,
                    });
                }
            }
        }
    });
    out
}

fn extract_inline_tags(line: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let boundary = i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'(' | b'[' | b',');
            if boundary && i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric()
                        || matches!(bytes[end], b'-' | b'_' | b'/'))
                {
                    end += 1;
                }
                let cand = &line[start..end];
                if is_valid_tag(cand) {
                    tags.push(cand.to_ascii_lowercase());
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    tags
}

fn is_valid_tag(tag: &str) -> bool {
    let len = tag.len();
    if !(2..=40).contains(&len) {
        return false;
    }
    let bytes = tag.as_bytes();
    if !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    // Reject 3- or 6-char pure hex color tokens like `fff` or `1a2b3c`
    if (len == 3 || len == 6) && bytes.iter().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/'))
}

/// Split frontmatter output: compact pills + remaining long/custom key-value rows.
pub type FrontmatterSplit<'a> = (Vec<(String, bool)>, Vec<(&'a str, &'a str)>);

/// Extracts compact Fluent 2 frontmatter pills (`tags:` split into `#tag` chips; `status`,
/// `date`, `updated`, `author`, `category`, `priority`, `type` as `key: value` chips) and
/// returns `(pills, remaining_entries)` so long/custom properties still render as a table.
pub fn split_frontmatter_pills(entries: &[(String, String)]) -> FrontmatterSplit<'_> {
    let mut pills = Vec::new();
    let mut extra = Vec::new();
    for (k, v) in entries {
        let kl = k.to_ascii_lowercase();
        if kl == "tags" || kl == "tag" {
            for raw in v
                .trim_matches(|c| c == '[' || c == ']')
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
            {
                let t = raw
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'' || c == '#');
                if !t.is_empty() {
                    pills.push((format!("#{t}"), true));
                }
            }
        } else if matches!(
            kl.as_str(),
            "status" | "date" | "updated" | "author" | "category" | "priority" | "type"
        ) && v.len() <= 48
        {
            pills.push((format!("{k}: {v}"), false));
        } else {
            extra.push((k.as_str(), v.as_str()));
        }
    }
    (pills, extra)
}

fn walk_markdown_files<F: FnMut(&str, &Path)>(
    dir: &Path,
    rel_prefix: &str,
    depth: usize,
    budget: &mut usize,
    cb: &mut F,
) {
    if depth > 8 || *budget == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if *budget == 0 {
            return;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let rel = if rel_prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{rel_prefix}/{name}")
        };
        if ft.is_dir() {
            if !IGNORED_DIRS.iter().any(|ig| ig.eq_ignore_ascii_case(name)) {
                walk_markdown_files(&path, &rel, depth + 1, budget, cb);
            }
        } else if ft.is_file() {
            let nl = name.to_ascii_lowercase();
            if nl.ends_with(".md") || nl.ends_with(".markdown") {
                *budget = budget.saturating_sub(1);
                cb(&rel, &path);
            }
        }
    }
}

/// Converts a Markdown heading title or `#anchor` fragment into a GitHub-style slug
/// (lowercased alphanumerics separated by single `-`).
pub fn slugify_heading(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_dash = true;
    for ch in text.trim().chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Returns `true` when `title` matches a `#heading` or `[[#Heading]]` anchor fragment
/// either by case-insensitive substring or by GitHub-style slug comparison.
pub fn heading_matches_anchor(title: &str, anchor: &str) -> bool {
    let needle = anchor.trim().trim_start_matches('#').trim();
    if needle.is_empty() {
        return false;
    }
    if title
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
    {
        return true;
    }
    let s_title = slugify_heading(title);
    let s_anchor = slugify_heading(needle);
    !s_anchor.is_empty() && (s_title == s_anchor || s_title.contains(&s_anchor))
}
