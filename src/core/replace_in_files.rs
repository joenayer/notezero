//! Pure-Rust atomic `Replace in Files` engine (zero `unsafe`, zero panics).
//!
//! Recursively replaces matches across a directory tree using the same include/exclude
//! glob filters, VCS/build directory pruning, symlink refusal, binary detection, and
//! size caps as [`crate::core::find_in_files`]. Preserves each file's original encoding
//! and line ending (`UTF-8`, `UTF-8 BOM`, `UTF-16 LE/BE`, `CP1252`, `CRLF`/`LF`), skips
//! dirty open tabs so unsaved work is never clobbered, refuses lossy ANSI round-trips,
//! supports dry-run preview mode, and writes modified files atomically via
//! [`crate::core::mcp_jail::atomic_write_export_file`].

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::encoding::{decode_bytes, encode_bytes};
use crate::core::find_in_files::{
    canonical_key, is_likely_binary, validate_search_root, walk_filtered_files, FindInFilesOptions,
};
use crate::core::mcp_jail::atomic_write_export_file;
use crate::core::search::{replace_all_mode_bounded, SearchMode};

/// Default per-file output cap for Replace in Files (16 MiB) to prevent regex expansion bombs.
pub const DEFAULT_REPLACE_MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

/// Configuration for a recursive Replace in Files operation.
#[derive(Debug, Clone)]
pub struct ReplaceInFilesOptions {
    pub search: FindInFilesOptions,
    pub replacement: String,
    pub dry_run: bool,
    pub max_output_bytes: usize,
    /// Paths of tabs that currently have unsaved changes in the editor; skipped to prevent
    /// silently clobbering unsaved user edits on disk.
    pub skip_dirty_open_paths: Vec<PathBuf>,
}

impl ReplaceInFilesOptions {
    pub fn new(search: FindInFilesOptions, replacement: &str) -> Self {
        Self {
            search,
            replacement: replacement.to_owned(),
            dry_run: false,
            max_output_bytes: DEFAULT_REPLACE_MAX_OUTPUT_BYTES,
            skip_dirty_open_paths: Vec::new(),
        }
    }
}

/// Per-file outcome entry recorded for every file with `>= 1` replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReplaceOutcome {
    pub path: PathBuf,
    pub rel_path: String,
    pub replacements: usize,
    pub written: bool,
}

/// Aggregate summary of a Replace in Files run (dry-run or live).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceInFilesSummary {
    pub files_scanned: usize,
    pub files_modified: usize,
    pub total_replacements: usize,
    pub files_skipped_binary: usize,
    pub files_skipped_large: usize,
    pub files_skipped_dirty: usize,
    pub files_skipped_symlink: usize,
    pub files_errored: usize,
    pub cancelled: bool,
    pub outcomes: Vec<FileReplaceOutcome>,
    pub errors: Vec<String>,
}

#[inline(never)]
fn push_err(summary: &mut ReplaceInFilesSummary, rel: &str, msg: &str) {
    summary.files_errored += 1;
    if summary.errors.len() < 32 {
        let mut s = String::with_capacity(rel.len() + 2 + msg.len());
        s.push_str(rel);
        s.push_str(": ");
        s.push_str(msg);
        summary.errors.push(s);
    }
}

/// Recursively replaces matches under `opts.search.root` (or previews counts when `opts.dry_run`).
pub fn replace_in_directory(opts: &ReplaceInFilesOptions) -> Result<ReplaceInFilesSummary, String> {
    let never_cancel = AtomicBool::new(false);
    replace_in_directory_cancellable(opts, &never_cancel)
}

/// Cancellable variant of [`replace_in_directory`] for background worker threads.
pub fn replace_in_directory_cancellable(
    opts: &ReplaceInFilesOptions,
    cancel: &AtomicBool,
) -> Result<ReplaceInFilesSummary, String> {
    validate_search_root(&opts.search.root)?;
    let mut summary = ReplaceInFilesSummary::default();
    if cancel.load(Ordering::Relaxed) {
        summary.cancelled = true;
        return Ok(summary);
    }
    if opts.search.query.is_empty() {
        return Ok(summary);
    }
    if opts.search.mode == SearchMode::Regex {
        crate::core::regex::CompiledRegex::compile(
            &opts.search.query,
            opts.search.search_opts.case_sensitive,
        )
        .ok_or_else(|| "Invalid regular expression".to_owned())?;
    }

    let dirty_keys: Vec<String> = opts
        .skip_dirty_open_paths
        .iter()
        .map(|p| canonical_key(p))
        .collect();

    let mut skipped_symlinks = 0usize;
    let cancelled = walk_filtered_files(
        &opts.search,
        cancel,
        &mut skipped_symlinks,
        &mut |path, rel, meta| {
            let key = canonical_key(&path);
            if dirty_keys.contains(&key) {
                summary.files_skipped_dirty += 1;
                return true;
            }
            if meta.len() > opts.search.max_file_bytes as u64 {
                summary.files_skipped_large += 1;
                return true;
            }
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                Err(err) => {
                    push_err(&mut summary, &rel, &err.to_string());
                    return true;
                }
            };
            if is_likely_binary(&bytes) {
                summary.files_skipped_binary += 1;
                return true;
            }

            summary.files_scanned += 1;
            let decoded = decode_bytes(&bytes);
            if decoded.lossy_ansi {
                push_err(
                    &mut summary,
                    &rel,
                    "refused lossy ANSI/CP1252 decode; save as UTF-8 first",
                );
                return true;
            }
            let (replaced_text, count) = match replace_all_mode_bounded(
                &decoded.text,
                &opts.search.query,
                &opts.replacement,
                opts.search.search_opts,
                opts.search.mode,
                opts.max_output_bytes,
            ) {
                Ok(r) => r,
                Err(err) => {
                    push_err(&mut summary, &rel, &err);
                    return true;
                }
            };
            if count == 0 {
                return true;
            }

            let mut written = false;
            if !opts.dry_run {
                let (encoded, lossy) =
                    encode_bytes(&replaced_text, decoded.encoding, decoded.line_ending);
                if lossy {
                    push_err(
                        &mut summary,
                        &rel,
                        "refused lossy ANSI/CP1252 encode; replacement contains non-CP1252 characters",
                    );
                    return true;
                }
                if let Err(err) = atomic_write_export_file(&path, &encoded) {
                    push_err(&mut summary, &rel, &err.to_string());
                    return true;
                }
                written = true;
            }
            summary.files_modified += 1;
            summary.total_replacements += count;
            summary.outcomes.push(FileReplaceOutcome {
                path,
                rel_path: rel,
                replacements: count,
                written,
            });
            true
        },
    );
    summary.files_skipped_symlink = skipped_symlinks;
    if cancelled {
        summary.cancelled = true;
    }
    Ok(summary)
}
