//! CVE-2026-20841 link/protocol validator and HTML escaping utilities.

const BLOCKED_EXTENSIONS: &[&str] = &[
    ".exe",
    ".bat",
    ".cmd",
    ".com",
    ".pif",
    ".scr",
    ".ps1",
    ".psm1",
    ".psd1",
    ".vbs",
    ".vbe",
    ".js",
    ".jse",
    ".wsf",
    ".wsh",
    ".msi",
    ".msp",
    ".hta",
    ".cpl",
    ".msc",
    ".jar",
    ".lnk",
    ".url",
    ".reg",
    ".dll",
    ".sys",
    ".sh",
    ".bash",
    ".zsh",
    ".py",
    ".rb",
    ".pl",
    ".php",
    ".app",
    ".dmg",
    ".pkg",
    ".deb",
    ".rpm",
    ".iso",
    ".img",
    ".vhd",
    ".vhdx",
    ".inf",
    ".scf",
    ".chm",
    ".appref-ms",
    ".diagcab",
    ".mht",
    ".mhtml",
    ".settingcontent-ms",
    ".library-ms",
    ".search-ms",
];

/// Validates whether a hyperlink target is safe to open (mitigates CVE-2026-20841).
///
/// Allows only:
/// - `http://` and `https://` URLs
/// - `mailto:` addresses
/// - `#anchor` in-document fragments
/// - Safe relative document paths (no traversal, no UNC, no drive letters, no executable extensions)
///
/// Explicitly blocks `file://`, `smb://`, UNC `\\` or `//`, `javascript:`, `data:`, `vbscript:`,
/// `ms-msdt:`, `search-ms:`, control characters, and executable file extensions.
pub fn is_safe_link(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return false;
    }

    // Block UNC paths and protocol-relative URLs (\\server\share or //server/share)
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return false;
    }

    // Fragment-only links are safe
    if trimmed.starts_with('#') {
        return true;
    }

    // Block HTML-entity-encoded colons before the first path/query/fragment separator
    // (e.g. `javascript&#58;alert(1)` or `javascript&colon;alert(1)` — CVE-2026-20841).
    let lower = trimmed.to_ascii_lowercase();
    let before_path = lower.split(['/', '\\', '?']).next().unwrap_or("");
    let before_frag = match before_path.find('#') {
        Some(idx) if idx > 0 && before_path.as_bytes()[idx - 1] == b'&' => before_path,
        Some(idx) => &before_path[..idx],
        None => before_path,
    };
    if before_frag.contains("&#") || before_frag.contains("&colon;") {
        return false;
    }

    // Check for explicit scheme (RFC 3986: ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":")
    if let Some(colon_idx) = lower.find(':') {
        let before_colon = &lower[..colon_idx];
        // Block Windows drive-letter paths like C:\foo or C:/foo
        if before_colon.len() == 1 && before_colon.bytes().all(|b| b.is_ascii_alphabetic()) {
            return false;
        }
        let looks_like_scheme = !before_colon.is_empty()
            && !before_colon.contains('/')
            && !before_colon.contains('\\')
            && !before_colon.contains('?')
            && !before_colon.contains('#');
        if looks_like_scheme {
            if lower.starts_with("https://") || lower.starts_with("http://") {
                let rest = if lower.starts_with("https://") {
                    &trimmed[8..]
                } else {
                    &trimmed[7..]
                };
                return !rest.is_empty() && !rest.starts_with('/');
            }
            if lower.starts_with("mailto:") {
                let addr = &trimmed[7..];
                return !addr.is_empty() && addr.contains('@') && !addr.contains('\\');
            }
            return false;
        }
    }

    // Relative path: reject backslashes, colons (NTFS ADS / drive letters), parent traversal,
    // and executable extensions (stripping Windows trailing dots/spaces).
    if trimmed.contains('\\') || trimmed.contains(':') {
        return false;
    }
    let raw_path_part = lower.split(['?', '#']).next().unwrap_or("");
    let path_part = raw_path_part.trim_end_matches(|c: char| c == '.' || c.is_ascii_whitespace());
    if path_part.is_empty() {
        return false;
    }
    for seg in raw_path_part.split('/') {
        if seg.trim() == ".." {
            return false;
        }
    }
    for ext in BLOCKED_EXTENSIONS {
        if path_part.ends_with(ext) {
            return false;
        }
    }

    true
}

/// Escapes text for safe inclusion inside HTML element bodies.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Escapes text for safe inclusion inside double-quoted HTML attributes.
pub fn escape_html_attr(input: &str) -> String {
    escape_html(input)
}
