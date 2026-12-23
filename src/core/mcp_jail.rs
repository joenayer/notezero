//! Canonicalized symlink-safe path jail for NoteZero's headless MCP server (`--mcp`).
//!
//! Supports both NoteZero native flags (`--read-root`, `--write-root`) and Craft-compatible
//! aliases (`--automation-read-root`, `--automation-write-root`) so any Craft-configured
//! agent can confine NoteZero with zero config changes.

use std::fs;
use std::path::{Component, Path, PathBuf};

fn err_io(prefix: &str, target: &str, e: &std::io::Error) -> String {
    format!("{prefix} '{target}': {e}")
}

fn err_msg(prefix: &str, target: &str, suffix: &str) -> String {
    let mut s = String::with_capacity(prefix.len() + target.len() + suffix.len() + 4);
    s.push_str(prefix);
    s.push_str(" '");
    s.push_str(target);
    s.push('\'');
    s.push_str(suffix);
    s
}

/// Root-confinement policy enforced by the MCP server for file reads and writes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct McpPathJail {
    read_roots: Vec<PathBuf>,
    write_roots: Vec<PathBuf>,
}

impl McpPathJail {
    /// Unrestricted policy (default when no `--read-root` / `--write-root` flags are passed).
    pub fn unrestricted() -> Self {
        Self::default()
    }

    /// Builds a path jail from raw root paths, canonicalizing existing roots.
    pub fn from_roots(read_roots: &[String], write_roots: &[String]) -> Result<Self, String> {
        let mut r = Vec::with_capacity(read_roots.len());
        for raw in read_roots {
            let canon = fs::canonicalize(raw).map_err(|e| err_io("Invalid read root", raw, &e))?;
            if canon.is_dir() {
                fs::read_dir(&canon).map_err(|e| err_io("Invalid read root", raw, &e))?;
            }
            r.push(canon);
        }
        let mut w = Vec::with_capacity(write_roots.len());
        for raw in write_roots {
            let canon = fs::canonicalize(raw).map_err(|e| err_io("Invalid write root", raw, &e))?;
            if canon.is_dir() {
                fs::read_dir(&canon).map_err(|e| err_io("Invalid write root", raw, &e))?;
            }
            w.push(canon);
        }
        Ok(Self {
            read_roots: r,
            write_roots: w,
        })
    }

    pub fn is_restricted(&self) -> bool {
        !self.read_roots.is_empty() || !self.write_roots.is_empty()
    }

    /// Validates that `raw_path` resolves (after symlink canonicalization) inside an allowed
    /// read root (or write root, since write roots implicitly permit reading).
    pub fn check_read(&self, raw_path: &str) -> Result<PathBuf, String> {
        let path = Path::new(raw_path);
        if self.read_roots.is_empty() && self.write_roots.is_empty() {
            return Ok(path.to_path_buf());
        }
        let canon = fs::canonicalize(path)
            .map_err(|e| err_io("Path denied or unreadable", raw_path, &e))?;
        if self.read_roots.iter().any(|root| canon.starts_with(root))
            || self.write_roots.iter().any(|root| canon.starts_with(root))
        {
            Ok(canon)
        } else {
            Err(err_msg(
                "Path",
                raw_path,
                " escapes allowed MCP read root(s)",
            ))
        }
    }

    /// Validates that `raw_path` resolves inside an allowed write root.
    /// If `--read-root` was specified without `--write-root`, writes are denied (read-only jail).
    pub fn check_write(&self, raw_path: &str) -> Result<PathBuf, String> {
        let path = Path::new(raw_path);
        if self.read_roots.is_empty() && self.write_roots.is_empty() {
            return Ok(path.to_path_buf());
        }
        if self.write_roots.is_empty() {
            return Err(err_msg(
                "Write denied for",
                raw_path,
                ": MCP server is confined to read-only root(s)",
            ));
        }
        let resolved = resolve_for_write(path)?;
        if self
            .write_roots
            .iter()
            .any(|root| resolved.starts_with(root))
        {
            Ok(resolved)
        } else {
            Err(err_msg(
                "Path",
                raw_path,
                " escapes allowed MCP write root(s)",
            ))
        }
    }
}

/// Canonicalizes an existing file or, for a not-yet-created file, canonicalizes its nearest
/// existing ancestor directory and appends clean normal path components (rejecting `..`).
fn resolve_for_write(path: &Path) -> Result<PathBuf, String> {
    let disp = path.to_string_lossy();
    if path.exists() {
        return fs::canonicalize(path).map_err(|e| err_io("Failed to canonicalize", &disp, &e));
    }
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path;
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            return Err(err_msg("Cannot resolve parent directory for", &disp, ""));
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            return Err(err_msg("Cannot resolve parent directory for", &disp, ""));
        };
        if parent.as_os_str().is_empty() {
            cur = Path::new(".");
            break;
        }
        cur = parent;
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(err_msg(
                "Parent traversal '..' not allowed in new write path",
                &disp,
                "",
            ));
        }
    }
    let cur_disp = cur.to_string_lossy();
    let mut base = fs::canonicalize(cur)
        .map_err(|e| err_io("Failed to canonicalize ancestor", &cur_disp, &e))?;
    for seg in tail.into_iter().rev() {
        base.push(seg);
    }
    Ok(base)
}

/// Verifies that an existing file at `path` is writable before an atomic temp-file + rename
/// write, preventing POSIX `rename(2)` or `MoveFileExW` from silently replacing read-only files.
/// Returns `Ok(Some(permissions))` when `path` exists and is writable, `Ok(None)` when `path`
/// does not yet exist, or `Err(io::Error)` (`PermissionDenied`, etc.) when `path` is read-only
/// or cannot be opened for writing.
pub fn ensure_writable_target(path: &Path) -> std::io::Result<Option<fs::Permissions>> {
    match fs::metadata(path) {
        Ok(meta) => {
            let perms = meta.permissions();
            if perms.readonly() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Permission denied: '{}' is read-only and cannot be overwritten",
                        path.display()
                    ),
                ));
            }
            // Probe OS-level write access (catches non-owner 0644 files, ACLs, locks) without
            // truncating or modifying the file.
            fs::OpenOptions::new().write(true).open(path)?;
            Ok(Some(perms))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
