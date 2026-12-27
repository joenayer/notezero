//! Character encoding detection/conversion (UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1252 ANSI),
//! line ending detection/conversion (CRLF/LF/CR), `.LOG` detection, and text metrics.

/// Supported text encodings matching Windows 11 Notepad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Ansi,
}

impl Encoding {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Ansi => "ANSI",
        }
    }

    pub fn from_config(s: &str) -> Self {
        let t = s.trim();
        if t.eq_ignore_ascii_case("utf8bom")
            || t.eq_ignore_ascii_case("utf-8-bom")
            || t.eq_ignore_ascii_case("utf-8 with bom")
        {
            Self::Utf8Bom
        } else if t.eq_ignore_ascii_case("utf16le")
            || t.eq_ignore_ascii_case("utf-16le")
            || t.eq_ignore_ascii_case("utf-16 le")
        {
            Self::Utf16Le
        } else if t.eq_ignore_ascii_case("utf16be")
            || t.eq_ignore_ascii_case("utf-16be")
            || t.eq_ignore_ascii_case("utf-16 be")
        {
            Self::Utf16Be
        } else if t.eq_ignore_ascii_case("ansi")
            || t.eq_ignore_ascii_case("windows-1252")
            || t.eq_ignore_ascii_case("cp1252")
        {
            Self::Ansi
        } else {
            Self::Utf8
        }
    }

    pub fn to_config(self) -> &'static str {
        match self {
            Self::Utf8 => "utf8",
            Self::Utf8Bom => "utf8bom",
            Self::Utf16Le => "utf16le",
            Self::Utf16Be => "utf16be",
            Self::Ansi => "ansi",
        }
    }
}

/// Supported line ending formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Crlf,
    Lf,
    Cr,
}

impl LineEnding {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Crlf => "Windows (CRLF)",
            Self::Lf => "Unix (LF)",
            Self::Cr => "Macintosh (CR)",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Crlf => "CRLF",
            Self::Lf => "LF",
            Self::Cr => "CR",
        }
    }

    pub fn from_config(s: &str) -> Self {
        let t = s.trim();
        if t.eq_ignore_ascii_case("lf") || t.eq_ignore_ascii_case("unix") {
            Self::Lf
        } else if t.eq_ignore_ascii_case("cr") || t.eq_ignore_ascii_case("mac") {
            Self::Cr
        } else {
            Self::Crlf
        }
    }

    pub fn to_config(self) -> &'static str {
        match self {
            Self::Crlf => "crlf",
            Self::Lf => "lf",
            Self::Cr => "cr",
        }
    }
}

/// Result of decoding raw file bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeResult {
    pub text: String,
    pub encoding: Encoding,
    pub line_ending: LineEnding,
    pub lossy_ansi: bool,
}

/// Text statistics for status bar and reader metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextStats {
    pub chars: usize,
    pub words: usize,
    pub lines: usize,
    pub bytes: usize,
    pub reading_minutes: usize,
}

/// Windows-1252 mapping for bytes `0x80..=0x9F`. `None` indicates undefined cp1252 slot.
const CP1252_80_9F: [Option<char>; 32] = [
    Some('\u{20AC}'), // 0x80
    None,             // 0x81
    Some('\u{201A}'), // 0x82
    Some('\u{0192}'), // 0x83
    Some('\u{201E}'), // 0x84
    Some('\u{2026}'), // 0x85
    Some('\u{2020}'), // 0x86
    Some('\u{2021}'), // 0x87
    Some('\u{02C6}'), // 0x88
    Some('\u{2030}'), // 0x89
    Some('\u{0160}'), // 0x8A
    Some('\u{2039}'), // 0x8B
    Some('\u{0152}'), // 0x8C
    None,             // 0x8D
    Some('\u{017D}'), // 0x8E
    None,             // 0x8F
    None,             // 0x90
    Some('\u{2018}'), // 0x91
    Some('\u{2019}'), // 0x92
    Some('\u{201C}'), // 0x93
    Some('\u{201D}'), // 0x94
    Some('\u{2022}'), // 0x95
    Some('\u{2013}'), // 0x96
    Some('\u{2014}'), // 0x97
    Some('\u{02DC}'), // 0x98
    Some('\u{2122}'), // 0x99
    Some('\u{0161}'), // 0x9A
    Some('\u{203A}'), // 0x9B
    Some('\u{0153}'), // 0x9C
    None,             // 0x9D
    Some('\u{017E}'), // 0x9E
    Some('\u{0178}'), // 0x9F
];

fn decode_cp1252(bytes: &[u8]) -> (String, bool) {
    let mut out = String::with_capacity(bytes.len());
    let mut lossy = false;
    for &b in bytes {
        if (0x80..=0x9F).contains(&b) {
            if let Some(ch) = CP1252_80_9F[(b - 0x80) as usize] {
                out.push(ch);
            } else {
                out.push(char::REPLACEMENT_CHARACTER);
                lossy = true;
            }
        } else {
            out.push(char::from(b));
        }
    }
    (out, lossy)
}

fn cp1252_byte(ch: char) -> Option<u8> {
    let code = ch as u32;
    if code <= 0x7F || (0xA0..=0xFF).contains(&code) {
        Some(code as u8)
    } else {
        CP1252_80_9F
            .iter()
            .position(|&c| c == Some(ch))
            .map(|idx| 0x80 + idx as u8)
    }
}

fn encode_cp1252(text: &str) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(text.len());
    let mut lossy = false;
    for ch in text.chars() {
        if let Some(b) = cp1252_byte(ch) {
            out.push(b);
        } else {
            out.push(b'?');
            lossy = true;
        }
    }
    (out, lossy)
}

/// Counts Unicode scalar values in `text` that cannot be represented in Windows-1252 (ANSI).
pub fn count_lossy_ansi_chars(text: &str) -> usize {
    text.chars().filter(|&ch| cp1252_byte(ch).is_none()).count()
}

/// Explicit user decision when saving a buffer whose characters would be lost under the active encoding (#205).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LossySaveChoice {
    SaveAsUtf8,
    SaveLossy,
    Cancel,
}

/// Resolved bytes and target encoding after confirming a lossy-encoding save (#205).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossySavePlan {
    pub bytes: Vec<u8>,
    pub encoding: Encoding,
    pub upgraded_to_utf8: bool,
}

/// Formats the warning message shown before a lossy ANSI save would replace Unicode characters with `?`.
pub fn format_lossy_save_warning(encoding: Encoding, lossy_count: usize) -> String {
    let noun = if lossy_count == 1 {
        "Unicode character"
    } else {
        "Unicode characters"
    };
    format!(
        "{lossy_count} {noun} cannot be saved in {} and would be replaced with '?'.\n\nSave as UTF-8 instead?",
        encoding.display_name()
    )
}

/// Resolves the bytes and target encoding for a lossy-encoding save based on the user's explicit choice (#205).
pub fn resolve_lossy_save(
    text: &str,
    encoding: Encoding,
    line_ending: LineEnding,
    choice: LossySaveChoice,
    already_encoded: Option<Vec<u8>>,
) -> Option<LossySavePlan> {
    match choice {
        LossySaveChoice::Cancel => None,
        LossySaveChoice::SaveAsUtf8 => Some(LossySavePlan {
            bytes: encode_bytes(text, Encoding::Utf8, line_ending).0,
            encoding: Encoding::Utf8,
            upgraded_to_utf8: true,
        }),
        LossySaveChoice::SaveLossy => Some(LossySavePlan {
            bytes: already_encoded.unwrap_or_else(|| encode_bytes(text, encoding, line_ending).0),
            encoding,
            upgraded_to_utf8: false,
        }),
    }
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| {
            if big_endian {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        })
        .collect();
    char::decode_utf16(units)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Decodes raw bytes with automatic BOM/UTF-8/Windows-1252 detection.
/// Returned `text` is normalized to LF (`\n`) internally while preserving detected `line_ending`.
pub fn decode_bytes(bytes: &[u8]) -> DecodeResult {
    let (raw_text, encoding, lossy_ansi) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        match std::str::from_utf8(&bytes[3..]) {
            Ok(s) => (s.to_owned(), Encoding::Utf8Bom, false),
            Err(_) => {
                let (s, lossy) = decode_cp1252(&bytes[3..]);
                (s, Encoding::Ansi, lossy)
            }
        }
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        (decode_utf16(&bytes[2..], false), Encoding::Utf16Le, false)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        (decode_utf16(&bytes[2..], true), Encoding::Utf16Be, false)
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        (s.to_owned(), Encoding::Utf8, false)
    } else {
        let (s, lossy) = decode_cp1252(bytes);
        (s, Encoding::Ansi, lossy)
    };

    let line_ending = detect_line_ending(&raw_text);
    let normalized = if raw_text.as_bytes().contains(&b'\r') {
        convert_line_ending(&raw_text, LineEnding::Lf)
    } else {
        raw_text
    };
    DecodeResult {
        text: normalized,
        encoding,
        line_ending,
        lossy_ansi,
    }
}

/// Decodes raw bytes forcing a specific encoding (e.g., CLI `/A` flag for ANSI).
pub fn decode_bytes_with(bytes: &[u8], encoding: Encoding) -> DecodeResult {
    let (raw_text, lossy_ansi) = match encoding {
        Encoding::Utf8 => (String::from_utf8_lossy(bytes).into_owned(), false),
        Encoding::Utf8Bom => {
            let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            (String::from_utf8_lossy(body).into_owned(), false)
        }
        Encoding::Utf16Le => {
            let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
            (decode_utf16(body, false), false)
        }
        Encoding::Utf16Be => {
            let body = bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes);
            (decode_utf16(body, true), false)
        }
        Encoding::Ansi => decode_cp1252(bytes),
    };
    let line_ending = detect_line_ending(&raw_text);
    let normalized = if raw_text.as_bytes().contains(&b'\r') {
        convert_line_ending(&raw_text, LineEnding::Lf)
    } else {
        raw_text
    };
    DecodeResult {
        text: normalized,
        encoding,
        line_ending,
        lossy_ansi,
    }
}

/// Encodes text using the requested `Encoding` and `LineEnding`.
/// Returns `(bytes, lossy_ansi)`.
pub fn encode_bytes(text: &str, encoding: Encoding, line_ending: LineEnding) -> (Vec<u8>, bool) {
    let formatted = convert_line_ending(text, line_ending);
    match encoding {
        Encoding::Utf8 => (formatted.into_bytes(), false),
        Encoding::Utf8Bom => {
            let mut out = Vec::with_capacity(formatted.len() + 3);
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(formatted.as_bytes());
            (out, false)
        }
        Encoding::Utf16Le => {
            let mut out = Vec::with_capacity(formatted.len() * 2 + 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for unit in formatted.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            (out, false)
        }
        Encoding::Utf16Be => {
            let mut out = Vec::with_capacity(formatted.len() * 2 + 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for unit in formatted.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            (out, false)
        }
        Encoding::Ansi => encode_cp1252(&formatted),
    }
}

/// Detects the dominant line ending in `text`. Defaults to `LineEnding::Crlf` if no newlines exist.
pub fn detect_line_ending(text: &str) -> LineEnding {
    let bytes = text.as_bytes();
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    crlf += 1;
                    i += 2;
                } else {
                    cr += 1;
                    i += 1;
                }
            }
            b'\n' => {
                lf += 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    if crlf == 0 && lf == 0 && cr == 0 {
        return LineEnding::Crlf;
    }
    if crlf >= lf && crlf >= cr {
        LineEnding::Crlf
    } else if lf >= cr {
        LineEnding::Lf
    } else {
        LineEnding::Cr
    }
}

/// Converts all line endings in `text` to `target` using linear byte-slice copying.
pub fn convert_line_ending(text: &str, target: LineEnding) -> String {
    let bytes = text.as_bytes();
    if target == LineEnding::Lf && !bytes.contains(&b'\r') {
        return text.to_owned();
    }
    let sep = match target {
        LineEnding::Crlf => "\r\n",
        LineEnding::Lf => "\n",
        LineEnding::Cr => "\r",
    };
    let extra = if target == LineEnding::Crlf {
        bytes.iter().filter(|&&b| b == b'\n').count()
    } else {
        0
    };
    let mut out = String::with_capacity(text.len() + extra);
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\r' || b == b'\n' {
            if i > start {
                out.push_str(&text[start..i]);
            }
            out.push_str(sep);
            if b == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
            start = i;
        } else {
            i += 1;
        }
    }
    if start < bytes.len() {
        out.push_str(&text[start..]);
    }
    out
}

/// Converts LF-normalized UTF-8 text directly into a NUL-terminated UTF-16 CRLF buffer
/// for Win32 `SetWindowTextW`, avoiding an intermediate CRLF `String` allocation.
pub fn to_utf16_crlf_nul(text: &str) -> Vec<u16> {
    let bytes = text.as_bytes();
    let nl_count = bytes.iter().filter(|&&b| b == b'\n').count();
    let mut out = Vec::with_capacity(bytes.len() + nl_count + 1);
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            if b == b'\r' {
                out.push(b'\r' as u16);
                out.push(b'\n' as u16);
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
            } else if b == b'\n' {
                out.push(b'\r' as u16);
                out.push(b'\n' as u16);
                i += 1;
            } else {
                out.push(b as u16);
                i += 1;
            }
        } else {
            let ch = text[i..]
                .chars()
                .next()
                .unwrap_or(char::REPLACEMENT_CHARACTER);
            let mut buf = [0u16; 2];
            out.extend_from_slice(ch.encode_utf16(&mut buf));
            i += ch.len_utf8();
        }
    }
    out.push(0);
    out
}

/// Returns true if the document begins with `.LOG` on its first line (classic Notepad feature).
pub fn is_dot_log(text: &str) -> bool {
    let first_line = text.lines().next().unwrap_or("");
    first_line.trim_end_matches('\r') == ".LOG"
}

/// Computes character, word, line, byte counts, and estimated reading time in a single pass.
pub fn compute_stats(text: &str) -> TextStats {
    if text.is_empty() {
        return TextStats {
            chars: 0,
            words: 0,
            lines: 1,
            bytes: 0,
            reading_minutes: 0,
        };
    }
    let mut chars = 0usize;
    let mut words = 0usize;
    let mut newlines = 0usize;
    let mut in_word = false;
    for ch in text.chars() {
        chars += 1;
        if ch == '\n' {
            newlines += 1;
        }
        if ch.is_whitespace() {
            in_word = false;
        } else if !in_word {
            in_word = true;
            words += 1;
        }
    }
    let lines = newlines + 1;
    let bytes = text.len();
    let reading_minutes = if words == 0 { 0 } else { words.div_ceil(200) };
    TextStats {
        chars,
        words,
        lines,
        bytes,
        reading_minutes,
    }
}

/// Computes 1-based `(line, col)` in Unicode scalar values for a byte offset into `text`.
pub fn cursor_line_col(text: &str, byte_offset: usize) -> (usize, usize) {
    let clamped = byte_offset.min(text.len());
    let mut safe_end = clamped;
    while safe_end > 0 && !text.is_char_boundary(safe_end) {
        safe_end -= 1;
    }
    let prefix = &text[..safe_end];
    let mut line = 1usize;
    let mut col = 1usize;
    for ch in prefix.chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else if ch != '\r' {
            col += 1;
        }
    }
    (line, col)
}

#[cfg(test)]
#[path = "encoding_tests.rs"]
mod tests;
