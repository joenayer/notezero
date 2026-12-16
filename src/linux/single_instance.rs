//! Unix domain socket single-instance IPC for NoteZero on Linux.
//!
//! Ensures opening additional files from a file manager or terminal forwards them as new
//! tabs into the single running NoteZero process instead of spawning duplicate processes.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

fn socket_path() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("notezero.sock");
        }
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_owned());
    PathBuf::from(format!("/tmp/notezero-{user}.sock"))
}

fn resolve_abs(raw: &str) -> String {
    let p = Path::new(raw);
    if p.is_absolute() {
        return raw.to_owned();
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(p).to_string_lossy().into_owned())
        .unwrap_or_else(|_| raw.to_owned())
}

/// Attempts to forward `files` to an already-running Linux NoteZero instance.
/// Returns `true` when forwarded (caller should exit immediately with code 0).
pub fn try_forward_to_existing(files: &[String]) -> bool {
    let path = socket_path();
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return false;
    };
    let payload: String = files
        .iter()
        .map(|f| resolve_abs(f))
        .collect::<Vec<_>>()
        .join("\n");
    let _ = stream.write_all(payload.as_bytes());
    let _ = stream.write_all(b"\n");
    true
}

pub struct IpcServer {
    listener: UnixListener,
    path: PathBuf,
}

impl IpcServer {
    pub fn bind() -> Option<Self> {
        let path = socket_path();
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).ok()?;
        let _ = listener.set_nonblocking(true);
        Some(Self { listener, path })
    }

    /// Drains any pending incoming file-open requests without blocking the GTK main loop.
    pub fn poll_incoming(&self) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok((mut stream, _)) = self.listener.accept() {
            let mut buf = String::new();
            let _ = stream.read_to_string(&mut buf);
            for line in buf.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_owned());
                }
            }
        }
        out
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
