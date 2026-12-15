//! Crash-proof session journal serializer and deserializer (100% safe Rust, zero `unsafe`).
//!
//! Uses a compact, length-prefixed binary/UTF-8 framing format (`NZS1`) protected by a
//! 64-bit FNV-1a integrity checksum so arbitrary draft text (including `\r\n`, quotes,
//! Markdown, JSON, and Unicode) round-trips byte-for-byte and truncated or corrupted
//! journal files are rejected cleanly without panicking.

use crate::core::encoding::{Encoding, LineEnding};

const MAGIC: &[u8; 4] = b"NZS1";
const MAX_TABS: usize = 64;
/// Cap stored draft text per tab at 8 MiB to keep journal writes instant and bounded.
pub const MAX_DRAFT_BYTES: usize = 8 * 1024 * 1024;
/// Default continuous scratchpad recovery debounce interval (500 ms).
pub const DEFAULT_RECOVERY_DEBOUNCE_MS: u64 = 500;

/// Lightweight debounce scheduler for crash-proof `NZS1` scratchpad and dirty-tab flushes.
///
/// Tracks dirty state and edit/flush timestamps in milliseconds so Win32 can flush backups
/// every `debounce_ms` (default 500 ms) during continuous typing without redundant writes
/// when idle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecoveryScheduler {
    dirty: bool,
    dirty_since_ms: Option<u64>,
    last_edit_ms: u64,
    last_flush_ms: u64,
}

impl RecoveryScheduler {
    pub const fn new() -> Self {
        Self {
            dirty: false,
            dirty_since_ms: None,
            last_edit_ms: 0,
            last_flush_ms: 0,
        }
    }

    /// Marks the active session state as dirty at timestamp `now_ms`.
    pub fn mark_dirty(&mut self, now_ms: u64) {
        if !self.dirty {
            self.dirty = true;
            self.dirty_since_ms = Some(now_ms);
        }
        self.last_edit_ms = now_ms;
    }

    /// Returns `true` when unsaved edits exist and at least `debounce_ms` have elapsed
    /// since the first unflushed edit. Always returns `false` when idle/clean.
    pub fn should_flush(&self, now_ms: u64, debounce_ms: u64) -> bool {
        if !self.dirty {
            return false;
        }
        let since = self.dirty_since_ms.unwrap_or(self.last_edit_ms);
        now_ms.saturating_sub(since) >= debounce_ms
    }

    /// Clears the dirty flag and records the timestamp of the completed flush.
    pub fn mark_flushed(&mut self, now_ms: u64) {
        self.dirty = false;
        self.dirty_since_ms = None;
        self.last_flush_ms = now_ms;
    }

    /// Returns whether unflushed edits are currently pending.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Returns the timestamp of the most recent completed flush.
    pub fn last_flush_ms(&self) -> u64 {
        self.last_flush_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTab {
    pub path: Option<String>,
    pub title: String,
    pub encoding: Encoding,
    pub line_ending: LineEnding,
    pub dirty: bool,
    pub cursor_byte: usize,
    pub scroll_y: i32,
    pub draft_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub active_index: usize,
    pub tabs: Vec<SessionTab>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    Truncated,
    BadMagic,
    ChecksumMismatch,
    TooManyTabs,
    InvalidUtf8,
    InvalidEnumTag,
    TrailingBytes,
}

impl SessionSnapshot {
    /// Returns true if any tab in the snapshot carries unsaved draft text.
    pub fn has_unsaved_drafts(&self) -> bool {
        self.tabs.iter().any(|t| t.dirty && t.draft_text.is_some())
    }
}

/// Serializes `snapshot` into a checksum-protected `NZS1` byte buffer.
pub fn serialize_session(snapshot: &SessionSnapshot) -> Vec<u8> {
    let tab_count = snapshot.tabs.len().min(MAX_TABS);
    let active = if tab_count == 0 {
        0
    } else {
        snapshot.active_index.min(tab_count - 1)
    };

    let mut payload = Vec::with_capacity(256);
    push_u32(&mut payload, active as u32);
    push_u32(&mut payload, tab_count as u32);

    for tab in snapshot.tabs.iter().take(tab_count) {
        let mut flags: u8 = 0;
        if tab.dirty {
            flags |= 1;
        }
        let store_draft = tab
            .draft_text
            .as_deref()
            .filter(|s| s.len() <= MAX_DRAFT_BYTES);
        if store_draft.is_some() {
            flags |= 2;
        }
        if tab.path.is_some() {
            flags |= 4;
        }
        payload.push(flags);
        payload.push(encode_encoding(tab.encoding));
        payload.push(encode_eol(tab.line_ending));
        push_u64(&mut payload, tab.cursor_byte as u64);
        push_i32(&mut payload, tab.scroll_y);

        push_str(&mut payload, &tab.title);
        if let Some(ref p) = tab.path {
            push_str(&mut payload, p);
        }
        if let Some(draft) = store_draft {
            push_str(&mut payload, draft);
        }
    }

    let checksum = fnv1a_64(&payload);
    let mut out = Vec::with_capacity(4 + 8 + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

/// Deserializes and validates a `NZS1` session buffer.
pub fn deserialize_session(bytes: &[u8]) -> Result<SessionSnapshot, SessionError> {
    if bytes.len() < 12 {
        return Err(SessionError::Truncated);
    }
    if &bytes[..4] != MAGIC {
        return Err(SessionError::BadMagic);
    }
    let expected_hash = u64::from_le_bytes([
        bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
    ]);
    let payload = &bytes[12..];
    if fnv1a_64(payload) != expected_hash {
        return Err(SessionError::ChecksumMismatch);
    }

    let mut cur = Cursor::new(payload);
    let active_raw = cur.read_u32()? as usize;
    let tab_count = cur.read_u32()? as usize;
    if tab_count > MAX_TABS {
        return Err(SessionError::TooManyTabs);
    }

    let mut tabs = Vec::with_capacity(tab_count);
    for _ in 0..tab_count {
        let flags = cur.read_u8()?;
        let encoding = decode_encoding(cur.read_u8()?)?;
        let line_ending = decode_eol(cur.read_u8()?)?;
        let cursor_byte = cur.read_u64()? as usize;
        let scroll_y = cur.read_i32()?.max(0);

        let title = cur.read_str()?;
        let path = if (flags & 4) != 0 {
            Some(cur.read_str()?)
        } else {
            None
        };
        let draft_text = if (flags & 2) != 0 {
            Some(cur.read_str()?)
        } else {
            None
        };

        tabs.push(SessionTab {
            path,
            title,
            encoding,
            line_ending,
            dirty: (flags & 1) != 0,
            cursor_byte,
            scroll_y,
            draft_text,
        });
    }

    if !cur.is_eof() {
        return Err(SessionError::TrailingBytes);
    }

    let active_index = if tabs.is_empty() {
        0
    } else {
        active_raw.min(tabs.len() - 1)
    };

    Ok(SessionSnapshot { active_index, tabs })
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn is_eof(&self) -> bool {
        self.pos == self.buf.len()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], SessionError> {
        let end = self.pos.checked_add(n).ok_or(SessionError::Truncated)?;
        if end > self.buf.len() {
            return Err(SessionError::Truncated);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, SessionError> {
        Ok(self.take(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, SessionError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, SessionError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, SessionError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_str(&mut self) -> Result<String, SessionError> {
        let len = self.read_u32()? as usize;
        if len > MAX_DRAFT_BYTES {
            return Err(SessionError::Truncated);
        }
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| SessionError::InvalidUtf8)
    }
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    push_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn encode_encoding(enc: Encoding) -> u8 {
    match enc {
        Encoding::Utf8 => 0,
        Encoding::Utf8Bom => 1,
        Encoding::Utf16Le => 2,
        Encoding::Utf16Be => 3,
        Encoding::Ansi => 4,
    }
}

fn decode_encoding(tag: u8) -> Result<Encoding, SessionError> {
    match tag {
        0 => Ok(Encoding::Utf8),
        1 => Ok(Encoding::Utf8Bom),
        2 => Ok(Encoding::Utf16Le),
        3 => Ok(Encoding::Utf16Be),
        4 => Ok(Encoding::Ansi),
        _ => Err(SessionError::InvalidEnumTag),
    }
}

fn encode_eol(eol: LineEnding) -> u8 {
    match eol {
        LineEnding::Crlf => 0,
        LineEnding::Lf => 1,
        LineEnding::Cr => 2,
    }
}

fn decode_eol(tag: u8) -> Result<LineEnding, SessionError> {
    match tag {
        0 => Ok(LineEnding::Crlf),
        1 => Ok(LineEnding::Lf),
        2 => Ok(LineEnding::Cr),
        _ => Err(SessionError::InvalidEnumTag),
    }
}

fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
