//! Zero-dependency recursive workspace search (Find in Files, `Ctrl+Shift+F`).
//!
//! Supports comma/semicolon glob include & exclude filters (`*.rs, *.md, !target/**`),
//! default VCS/build directory pruning, UTF-16 BOM-aware binary detection, symlink-loop
//! protection, open-tab buffer priority, and full Normal / Extended / Regex matching.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::encoding::decode_bytes;
use crate::core::search::{find_all_mode, SearchMode, SearchOptions};

pub(crate) const DEFAULT_SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", ".hg", ".svn"];
const DEFAULT_MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const DEFAULT_MAX_MATCHES_PER_FILE: usize = 200;
const DEFAULT_MAX_TOTAL_MATCHES: usize = 5_000;
const MAX_LINE_PREVIEW_CHARS: usize = 512;

/// Configuration for a recursive Find in Files search.
#[derive(Debug, Clone)]
pub struct FindInFilesOptions {
    pub root: PathBuf,
    pub query: String,
    pub include_globs: String,
    pub exclude_globs: String,
    pub search_opts: SearchOptions,
    pub mode: SearchMode,
    pub include_hidden: bool,
    pub max_file_bytes: usize,
    pub max_matches_per_file: usize,
    pub max_total_matches: usize,
}

impl FindInFilesOptions {
    pub fn new(root: PathBuf, query: &str) -> Self {
        Self {
            root,
            query: query.to_owned(),
            include_globs: String::new(),
            exclude_globs: String::new(),
            search_opts: SearchOptions::default(),
            mode: SearchMode::Normal,
            include_hidden: false,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_matches_per_file: DEFAULT_MAX_MATCHES_PER_FILE,
            max_total_matches: DEFAULT_MAX_TOTAL_MATCHES,
        }
    }
}

/// Single match result returned by `search_directory`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    pub path: PathBuf,
    pub rel_path: String,
    pub line_1based: usize,
    pub col_1based: usize,
    pub match_start_in_line: usize,
    pub match_len: usize,
    pub line_text: String,
}

/// Aggregate result of a Find in Files scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindInFilesSummary {
    pub matches: Vec<FileMatch>,
    pub files_searched: usize,
    pub files_matched: usize,
    pub files_skipped_binary: usize,
    pub files_skipped_large: usize,
    pub truncated: bool,
    pub cancelled: bool,
}

/// Checks if a byte slice looks like a binary file.
/// Recognizes UTF-16 LE/BE BOMs first so UTF-16 text files are not falsely skipped.
pub fn is_likely_binary(bytes: &[u8]) -> bool {
    if bytes.len() >= 2
        && ((bytes[0] == 0xFF && bytes[1] == 0xFE) || (bytes[0] == 0xFE && bytes[1] == 0xFF))
    {
        return false;
    }
    let check_len = bytes.len().min(8192);
    bytes[..check_len].contains(&0)
}

/// Parses comma/semicolon-separated include and exclude glob filter strings.
/// Tokens starting with `!` inside `include` are moved to the exclude list.
/// Bare patterns without `/` (like `*.rs`) are normalized to `**/*.rs`.
pub fn parse_glob_filters(include: &str, exclude: &str) -> (Vec<String>, Vec<String>) {
    let mut includes = Vec::new();
    let mut excludes = Vec::new();
    for raw in include.split([',', ';']) {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some(neg) = tok.strip_prefix('!') {
            let clean = neg.trim();
            if !clean.is_empty() {
                excludes.push(normalize_glob(clean));
            }
        } else {
            includes.push(normalize_glob(tok));
        }
    }
    for raw in exclude.split([',', ';']) {
        let tok = raw.trim().trim_start_matches('!').trim();
        if !tok.is_empty() {
            excludes.push(normalize_glob(tok));
        }
    }
    (includes, excludes)
}

fn normalize_glob(raw: &str) -> String {
    let norm = raw.replace('\\', "/");
    if norm.contains('/') {
        norm
    } else {
        let mut out = String::with_capacity(3 + norm.len());
        out.push_str("**/");
        out.push_str(&norm);
        out
    }
}

/// Matches a relative `/` path against a glob supporting `*`, `?`, `**`, and `{a,b}`.
pub fn glob_match(pattern: &str, text: &str, case_insensitive: bool) -> bool {
    let pat = pattern.replace('\\', "/");
    let txt = text.replace('\\', "/");
    if let (Some(open), Some(close)) = (pat.find('{'), pat.find('}')) {
        if open < close {
            let prefix = &pat[..open];
            let suffix = &pat[close + 1..];
            for alt in pat[open + 1..close].split(',') {
                let mut expanded = String::with_capacity(prefix.len() + alt.len() + suffix.len());
                expanded.push_str(prefix);
                expanded.push_str(alt.trim());
                expanded.push_str(suffix);
                if glob_match(&expanded, &txt, case_insensitive) {
                    return true;
                }
            }
            return false;
        }
    }
    let p_chars: Vec<char> = if case_insensitive {
        pat.chars().map(|c| c.to_ascii_lowercase()).collect()
    } else {
        pat.chars().collect()
    };
    let t_chars: Vec<char> = if case_insensitive {
        txt.chars().map(|c| c.to_ascii_lowercase()).collect()
    } else {
        txt.chars().collect()
    };
    glob_match_chars(&p_chars, &t_chars)
}

fn glob_match_chars(pat: &[char], txt: &[char]) -> bool {
    let m = pat.len();
    let n = txt.len();
    let mut dp = vec![vec![false; n + 1]; m + 1];
    dp[0][0] = true;

    let mut pi = 0usize;
    while pi < m {
        if pi + 1 < m && pat[pi] == '*' && pat[pi + 1] == '*' {
            // `**/` can match zero path segments; `**` matches any chars including `/`.
            let step = if pi + 2 < m && pat[pi + 2] == '/' {
                3
            } else {
                2
            };
            let next_pi = pi + step;
            for ti in 0..=n {
                if dp[pi][ti] {
                    // Match zero or more characters; if `**/`, must either match 0 chars
                    // or end right after a `/` boundary.
                    dp[next_pi][ti] = true;
                    for end in (ti + 1)..=n {
                        if step == 2 || txt[end - 1] == '/' {
                            dp[next_pi][end] = true;
                        }
                    }
                }
            }
            pi = next_pi;
            continue;
        }
        let pc = pat[pi];
        let next_pi = pi + 1;
        for ti in 0..=n {
            if !dp[pi][ti] {
                continue;
            }
            if pc == '*' {
                dp[next_pi][ti] = true;
                let mut end = ti;
                while end < n && txt[end] != '/' {
                    end += 1;
                    dp[next_pi][end] = true;
                }
            } else if pc == '?' {
                if ti < n && txt[ti] != '/' {
                    dp[next_pi][ti + 1] = true;
                }
            } else if ti < n && txt[ti] == pc {
                dp[next_pi][ti + 1] = true;
            }
        }
        pi = next_pi;
    }
    dp[m][n]
}

/// Normalizes a filesystem path into a canonical comparison key (resolving symlinks and
/// relative segments where possible, stripping Windows `\\?\` verbatim prefixes, normalizing
/// separators to `/`, and ASCII-lowercasing on Windows).
pub fn canonical_key(p: &Path) -> String {
    let resolved = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let s = stripped.replace('\\', "/");
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s
    }
}

/// Validates that `root` exists, is a directory, and is readable before starting a search.
/// Fails loudly with an OS diagnostic instead of silently reporting 0 matches.
pub fn validate_search_root(root: &Path) -> Result<(), String> {
    let meta = fs::metadata(root)
        .map_err(|err| format!("Failed to access search root '{}': {err}", root.display()))?;
    if !meta.is_dir() {
        return Err(format!(
            "Search root '{}' is not a directory",
            root.display()
        ));
    }
    fs::read_dir(root)
        .map_err(|err| format!("Failed to read search root '{}': {err}", root.display()))?;
    Ok(())
}

/// Validates that `opts.query` compiles when `opts.mode == SearchMode::Regex`.
/// Fails loudly instead of silently reporting 0 matches on malformed patterns.
pub fn validate_search_query(opts: &FindInFilesOptions) -> Result<(), &'static str> {
    if opts.mode == SearchMode::Regex
        && crate::core::regex::CompiledRegex::compile(&opts.query, opts.search_opts.case_sensitive)
            .is_none()
    {
        return Err("Invalid regular expression");
    }
    Ok(())
}

/// Recursively searches `opts.root` for `opts.query`, preferring `open_buffers` for any
/// file currently open in memory.
pub fn search_directory(
    opts: &FindInFilesOptions,
    open_buffers: &[(PathBuf, String)],
) -> FindInFilesSummary {
    let never_cancel = AtomicBool::new(false);
    search_directory_cancellable(opts, open_buffers, &never_cancel)
}

/// Walks `opts.root` in deterministic sorted DFS order applying default VCS/build directory
/// pruning, symlink refusal, hidden-file filtering, and include/exclude glob filters.
/// Returns `true` if cancelled; stops early when `on_file` returns `false`.
pub(crate) fn walk_filtered_files(
    opts: &FindInFilesOptions,
    cancel: &AtomicBool,
    skipped_symlinks: &mut usize,
    on_file: &mut dyn FnMut(PathBuf, String, &fs::Metadata) -> bool,
) -> bool {
    let (includes, excludes) = parse_glob_filters(&opts.include_globs, &opts.exclude_globs);
    let case_insensitive_glob = cfg!(windows);
    let mut stack = vec![opts.root.clone()];
    let mut stopped = false;
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        if stopped {
            break;
        }
        let Ok(read_dir) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<PathBuf> = read_dir.filter_map(Result::ok).map(|e| e.path()).collect();
        crate::core::compact_sort_by(&mut entries, |a, b| a.cmp(b));

        // Push subdirectories in reverse so pop() visits them in sorted order.
        let mut subdirs = Vec::new();
        for path in entries {
            if cancel.load(Ordering::Relaxed) {
                return true;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                *skipped_symlinks += 1;
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            if !opts.include_hidden && name.starts_with('.') {
                continue;
            }
            let rel = path
                .strip_prefix(&opts.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");

            if meta.is_dir() {
                if DEFAULT_SKIP_DIRS
                    .iter()
                    .any(|&d| name.eq_ignore_ascii_case(d))
                {
                    continue;
                }
                let mut dir_probe = String::with_capacity(rel.len() + 2);
                dir_probe.push_str(&rel);
                dir_probe.push_str("/x");
                if excludes.iter().any(|g| {
                    glob_match(g, &rel, case_insensitive_glob)
                        || glob_match(g, &dir_probe, case_insensitive_glob)
                }) {
                    continue;
                }
                subdirs.push(path);
                continue;
            }

            if !meta.is_file() {
                continue;
            }
            if !includes.is_empty()
                && !includes
                    .iter()
                    .any(|g| glob_match(g, &rel, case_insensitive_glob))
            {
                continue;
            }
            if excludes
                .iter()
                .any(|g| glob_match(g, &rel, case_insensitive_glob))
            {
                continue;
            }

            if !on_file(path, rel, &meta) {
                stopped = true;
                break;
            }
        }
        for sd in subdirs.into_iter().rev() {
            stack.push(sd);
        }
    }
    cancel.load(Ordering::Relaxed)
}

/// Cancellable variant of [`search_directory`] for off-UI-thread background workers.
/// Checks `cancel` at directory, file, and per-match boundaries so large trees stop promptly.
pub fn search_directory_cancellable(
    opts: &FindInFilesOptions,
    open_buffers: &[(PathBuf, String)],
    cancel: &AtomicBool,
) -> FindInFilesSummary {
    let mut summary = FindInFilesSummary::default();
    if cancel.load(Ordering::Relaxed) {
        summary.cancelled = true;
        return summary;
    }
    if opts.query.is_empty() || !opts.root.exists() {
        return summary;
    }
    let open_keys: Vec<(String, &str)> = open_buffers
        .iter()
        .map(|(p, text)| (canonical_key(p), text.as_str()))
        .collect();
    let mut skipped_symlinks = 0usize;
    let cancelled = walk_filtered_files(
        opts,
        cancel,
        &mut skipped_symlinks,
        &mut |path, rel, meta| {
            let key = canonical_key(&path);
            let open_text = open_keys.iter().find(|(k, _)| *k == key).map(|(_, t)| *t);

            let owned_text;
            let content = if let Some(t) = open_text {
                t
            } else {
                if meta.len() > opts.max_file_bytes as u64 {
                    summary.files_skipped_large += 1;
                    return true;
                }
                let Ok(bytes) = fs::read(&path) else {
                    return true;
                };
                if is_likely_binary(&bytes) {
                    summary.files_skipped_binary += 1;
                    return true;
                }
                owned_text = decode_bytes(&bytes).text;
                owned_text.as_str()
            };

            summary.files_searched += 1;
            collect_file_matches(&path, &rel, content, opts, cancel, &mut summary);
            !summary.truncated && !summary.cancelled
        },
    );
    if cancelled {
        summary.cancelled = true;
    }
    summary
}

fn collect_file_matches(
    path: &Path,
    rel_path: &str,
    content: &str,
    opts: &FindInFilesOptions,
    cancel: &AtomicBool,
    summary: &mut FindInFilesSummary,
) {
    let spans = find_all_mode(content, &opts.query, opts.search_opts, opts.mode);
    if spans.is_empty() {
        return;
    }
    summary.files_matched += 1;
    let mut line_starts = vec![0usize];
    for (idx, b) in content.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }

    for (per_file, span) in spans.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        if per_file >= opts.max_matches_per_file {
            break;
        }
        if summary.matches.len() >= opts.max_total_matches {
            summary.truncated = true;
            break;
        }
        let line_idx = match line_starts.binary_search(&span.start) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = line_starts.get(line_idx).copied().unwrap_or(0);
        let line_end_raw = line_starts
            .get(line_idx + 1)
            .map_or(content.len(), |&next| next.saturating_sub(1));
        let raw_line = content
            .get(line_start..line_end_raw)
            .unwrap_or("")
            .trim_end_matches('\r');
        let col_1based = content
            .get(line_start..span.start)
            .map_or(1, |prefix| prefix.chars().count() + 1);
        let match_start_in_line = span.start.saturating_sub(line_start);
        let match_len = span.end.saturating_sub(span.start);

        let line_text = truncate_preview(raw_line, MAX_LINE_PREVIEW_CHARS);
        summary.matches.push(FileMatch {
            path: path.to_path_buf(),
            rel_path: rel_path.to_owned(),
            line_1based: line_idx + 1,
            col_1based,
            match_start_in_line,
            match_len,
            line_text,
        });
    }
}

fn truncate_preview(line: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in line.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

/// Returns `true` when an open tab has any unsaved content or metadata changes
/// (`dirty`, `meta_dirty`, or pending `editor_dirty` buffer sync) and must not be
/// overwritten or reloaded silently by Replace in Files (and should arm Auto-Save).
#[inline]
pub fn is_tab_unsaved(dirty: bool, meta_dirty: bool, editor_dirty: bool) -> bool {
    dirty || meta_dirty || editor_dirty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_134_is_tab_unsaved_covers_dirty_meta_dirty_and_editor_dirty() {
        assert!(!is_tab_unsaved(false, false, false));
        for &(dirty, meta_dirty, editor_dirty) in &[
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, false),
            (true, false, true),
            (false, true, true),
            (true, true, true),
        ] {
            assert!(
                is_tab_unsaved(dirty, meta_dirty, editor_dirty),
                "expected unsaved for ({dirty}, {meta_dirty}, {editor_dirty})"
            );
        }
    }

    #[test]
    fn rule_138_is_tab_unsaved_guards_win32_detach_reuse_and_session_decisions() {
        // Exhaustively verify all 8 (dirty, meta_dirty, editor_dirty) states.
        for dirty in [false, true] {
            for meta_dirty in [false, true] {
                for editor_dirty in [false, true] {
                    assert_eq!(
                        is_tab_unsaved(dirty, meta_dirty, editor_dirty),
                        dirty || meta_dirty || editor_dirty,
                        "mismatch for ({dirty}, {meta_dirty}, {editor_dirty})"
                    );
                }
            }
        }

        // Clearing only dirty on save/reload/discard while editor_dirty stays true
        // would leave the tab spuriously unsaved; clearing editor_dirty alongside
        // dirty and meta_dirty restores clean state.
        let (mut dirty, mut meta_dirty, mut editor_dirty) = (true, true, true);
        assert!(is_tab_unsaved(dirty, meta_dirty, editor_dirty));
        dirty = false;
        meta_dirty = false;
        assert!(is_tab_unsaved(dirty, meta_dirty, editor_dirty));
        editor_dirty = false;
        assert!(!is_tab_unsaved(dirty, meta_dirty, editor_dirty));

        // Clearing editor_dirty alone must not mask an outstanding meta_dirty flag.
        assert!(is_tab_unsaved(false, true, true));
        assert!(is_tab_unsaved(false, true, false));
    }
}
