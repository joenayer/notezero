//! Folder-as-Workspace file tree indexer & fuzzy Quick Open (`Ctrl+Alt+P`) core engine.
//!
//! Pure-Rust, zero-dependency recursive scanner with bounded file/depth caps, default
//! build/VCS directory exclusions, expand/collapse tree state, and fuzzy file search
//! reusing `crate::core::command_palette::fuzzy_score`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::core::command_palette::fuzzy_score;

pub const MAX_WORKSPACE_FILES: usize = 4096;
pub const MAX_WORKSPACE_DEPTH: usize = 10;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    "__pycache__",
    ".next",
    ".venv",
    "venv",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub name: String,
    pub rel_path: String,
    pub full_path: PathBuf,
    pub is_dir: bool,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRow {
    pub name: String,
    pub rel_path: String,
    pub full_path: PathBuf,
    pub is_dir: bool,
    pub depth: usize,
    pub expanded: bool,
}

#[derive(Debug, Default, Clone)]
pub struct WorkspaceTree {
    root: Option<PathBuf>,
    entries: Vec<WorkspaceEntry>,
    expanded_dirs: Vec<String>,
    total_files: usize,
    truncated: bool,
}

impl WorkspaceTree {
    /// Scans `root` into a sorted, bounded `WorkspaceTree` (dirs first, then files).
    pub fn scan(root: &Path) -> Self {
        let mut tree = Self {
            root: Some(root.to_path_buf()),
            entries: Vec::new(),
            expanded_dirs: Vec::new(),
            total_files: 0,
            truncated: false,
        };
        tree.walk_dir(root, "", 0);
        tree
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn root_name(&self) -> String {
        self.root
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| "Workspace".to_owned())
    }

    pub fn entries(&self) -> &[WorkspaceEntry] {
        &self.entries
    }

    pub fn total_files(&self) -> usize {
        self.total_files
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    pub fn toggle_dir(&mut self, rel_path: &str) {
        if let Some(pos) = self.expanded_dirs.iter().position(|d| d == rel_path) {
            self.expanded_dirs.swap_remove(pos);
        } else {
            self.expanded_dirs.push(rel_path.to_owned());
        }
    }

    /// Returns currently visible tree rows respecting collapsed ancestor directories.
    pub fn visible_rows(&self) -> Vec<WorkspaceRow> {
        let mut rows = Vec::new();
        let mut collapsed_prefix: Option<&str> = None;

        for e in &self.entries {
            if let Some(pref) = collapsed_prefix {
                if e.rel_path.starts_with(pref)
                    && e.rel_path.as_bytes().get(pref.len()) == Some(&b'/')
                {
                    continue;
                }
                collapsed_prefix = None;
            }
            let expanded = e.is_dir && self.expanded_dirs.iter().any(|d| d == &e.rel_path);
            if e.is_dir && !expanded {
                collapsed_prefix = Some(e.rel_path.as_str());
            }
            rows.push(WorkspaceRow {
                name: e.name.clone(),
                rel_path: e.rel_path.clone(),
                full_path: e.full_path.clone(),
                is_dir: e.is_dir,
                depth: e.depth,
                expanded,
            });
        }
        rows
    }

    /// Fuzzy-searches non-directory workspace files using `fuzzy_score` (best matches first).
    pub fn fuzzy_search_files(&self, query: &str, limit: usize) -> Vec<&WorkspaceEntry> {
        let q = query.trim();
        if q.is_empty() {
            return self
                .entries
                .iter()
                .filter(|e| !e.is_dir)
                .take(limit)
                .collect();
        }
        let mut scored: Vec<(i32, &WorkspaceEntry)> = self
            .entries
            .iter()
            .filter(|e| !e.is_dir)
            .filter_map(|e| {
                let s_name = fuzzy_score(q, &e.name).map(|s| s + 20);
                let s_path = fuzzy_score(q, &e.rel_path);
                let best = match (s_name, s_path) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                }?;
                Some((best, e))
            })
            .collect();
        crate::core::compact_sort_by(&mut scored, |a, b| {
            b.0.cmp(&a.0).then_with(|| a.1.rel_path.cmp(&b.1.rel_path))
        });
        scored.into_iter().take(limit).map(|(_, e)| e).collect()
    }

    fn walk_dir(&mut self, dir: &Path, rel_prefix: &str, depth: usize) {
        if depth > MAX_WORKSPACE_DEPTH || self.total_files >= MAX_WORKSPACE_FILES {
            if self.total_files >= MAX_WORKSPACE_FILES {
                self.truncated = true;
            }
            return;
        }
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };
        let mut dirs: Vec<(String, PathBuf)> = Vec::new();
        let mut files: Vec<(String, PathBuf)> = Vec::new();

        for item in read_dir.flatten() {
            let path = item.path();
            let Some(name_os) = path.file_name() else {
                continue;
            };
            let name = name_os.to_string_lossy().into_owned();
            let Ok(ft) = item.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if IGNORED_DIRS.iter().any(|ig| ig.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                dirs.push((name, path));
            } else if ft.is_file() {
                files.push((name, path));
            }
        }

        let custom_order = read_folder_order(dir);
        let cmp_ci = |a: &(String, PathBuf), b: &(String, PathBuf)| {
            let ord_a = order_rank(&custom_order, &a.0);
            let ord_b = order_rank(&custom_order, &b.0);
            ord_a
                .cmp(&ord_b)
                .then_with(|| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()))
        };
        crate::core::compact_sort_by(&mut dirs, cmp_ci);
        crate::core::compact_sort_by(&mut files, cmp_ci);

        for (name, path) in dirs {
            if self.total_files >= MAX_WORKSPACE_FILES {
                self.truncated = true;
                return;
            }
            let rel_path = if rel_prefix.is_empty() {
                name.clone()
            } else {
                format!("{rel_prefix}/{name}")
            };
            self.entries.push(WorkspaceEntry {
                name,
                rel_path: rel_path.clone(),
                full_path: path.clone(),
                is_dir: true,
                depth,
            });
            self.walk_dir(&path, &rel_path, depth + 1);
        }

        for (name, path) in files {
            if self.total_files >= MAX_WORKSPACE_FILES {
                self.truncated = true;
                return;
            }
            let rel_path = if rel_prefix.is_empty() {
                name.clone()
            } else {
                format!("{rel_prefix}/{name}")
            };
            self.total_files += 1;
            self.entries.push(WorkspaceEntry {
                name,
                rel_path,
                full_path: path,
                is_dir: false,
                depth,
            });
        }
    }
}

/// Optional folder-as-notebook ordering convention: honors `_order.txt` (one name per line,
/// `#` comments ignored) or `notebook.toml` (`order = ["a.md", "b.md"]`) inside any folder.
fn read_folder_order(dir: &Path) -> Vec<String> {
    let order_txt = dir.join("_order.txt");
    if let Ok(raw) = fs::read_to_string(&order_txt) {
        let mut out = Vec::new();
        for line in raw.lines() {
            let t = line.trim().trim_start_matches('\u{feff}');
            if !t.is_empty() && !t.starts_with('#') {
                out.push(t.to_ascii_lowercase());
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    let nb_toml = dir.join("notebook.toml");
    if let Ok(raw) = fs::read_to_string(&nb_toml) {
        return parse_notebook_toml_order(&raw);
    }
    Vec::new()
}

fn parse_notebook_toml_order(raw: &str) -> Vec<String> {
    let mut in_array = false;
    let mut out = Vec::new();
    for line in raw.lines() {
        let cleaned = line.split('#').next().unwrap_or("").trim();
        if !in_array {
            if let Some(rest) = cleaned.strip_prefix("order") {
                let rest = rest.trim_start();
                if let Some(after_eq) = rest.strip_prefix('=') {
                    if let Some(idx) = after_eq.find('[') {
                        in_array = true;
                        extract_quoted_items(&after_eq[idx + 1..], &mut out, &mut in_array);
                    }
                }
            }
        } else {
            extract_quoted_items(cleaned, &mut out, &mut in_array);
        }
        if !in_array && !out.is_empty() {
            break;
        }
    }
    out
}

fn extract_quoted_items(chunk: &str, out: &mut Vec<String>, in_array: &mut bool) {
    let mut chars = chunk.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ']' {
            *in_array = false;
            return;
        }
        if c == '"' || c == '\'' {
            let quote = c;
            let mut item = String::new();
            for ch in chars.by_ref() {
                if ch == quote {
                    break;
                }
                item.push(ch);
            }
            let t = item.trim();
            if !t.is_empty() {
                out.push(t.to_ascii_lowercase());
            }
        }
    }
}

fn order_rank(order: &[String], name: &str) -> usize {
    if order.is_empty() {
        return usize::MAX;
    }
    let lower = name.to_ascii_lowercase();
    order.iter().position(|o| o == &lower).unwrap_or(usize::MAX)
}
