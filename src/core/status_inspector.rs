//! Deterministic Status-Bar Selection Inspector (zero crates, zero false positives).
//! Decodes selected hex colors (`#RGB`/`#RRGGBB`), Unix timestamps (10-digit sec / 13-digit ms),
//! and unambiguous Base64 strings directly into a compact status-bar hint.

/// Inspects a trimmed single-line selection and returns a compact decoded hint when unambiguous.
pub fn inspect_selection(selection: &str) -> Option<String> {
    let trimmed = selection.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.contains(['\n', '\r']) {
        return None;
    }
    if let Some(rgb) = try_hex_color(trimmed) {
        return Some(rgb);
    }
    if let Some(ts) = try_unix_timestamp(trimmed) {
        return Some(ts);
    }
    if let Some(b64) = try_base64(trimmed) {
        return Some(b64);
    }
    None
}

fn try_hex_color(s: &str) -> Option<String> {
    let hex = s.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (r, g, b) = match hex.len() {
        6 => (
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
        ),
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            (r * 17, g * 17, b * 17)
        }
        _ => return None,
    };
    Some(format!("Color rgb({r}, {g}, {b})"))
}

fn try_unix_timestamp(s: &str) -> Option<String> {
    if !(s.len() == 10 || s.len() == 13) || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let raw: i64 = s.parse().ok()?;
    let (secs, is_ms) = if s.len() == 13 {
        if !(1_000_000_000_000..=2_200_000_000_000).contains(&raw) {
            return None;
        }
        (raw / 1000, true)
    } else {
        if !(1_000_000_000..=2_200_000_000).contains(&raw) {
            return None;
        }
        (raw, false)
    };
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    let unit = if is_ms { "ms" } else { "s" };
    Some(format!(
        "UTC {year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02} ({unit})"
    ))
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01 -> (Y, M, D)).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

fn try_base64(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() < 8 || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let has_padding = bytes.ends_with(b"=");
    let has_mixed =
        bytes.iter().any(u8::is_ascii_uppercase) && bytes.iter().any(u8::is_ascii_lowercase);
    let has_digit_or_sym = bytes
        .iter()
        .any(|b| b.is_ascii_digit() || matches!(b, b'+' | b'/' | b'-' | b'_'));
    if !has_padding && !(has_mixed && has_digit_or_sym) {
        return None;
    }
    let mut decoded = Vec::with_capacity((bytes.len() / 4) * 3);
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let chunk = &bytes[i..i + 4];
        i += 4;
        let a = b64_val(chunk[0])?;
        let b = b64_val(chunk[1])?;
        decoded.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = b64_val(chunk[2])?;
            decoded.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = b64_val(chunk[3])?;
                decoded.push((c << 6) | d);
            }
        } else if chunk[3] != b'=' {
            return None;
        }
    }
    let text = std::str::from_utf8(&decoded).ok()?;
    if text.is_empty()
        || !text
            .bytes()
            .all(|b| (0x20..=0x7E).contains(&b) || b == b'\t')
    {
        return None;
    }
    if !has_padding
        && !text
            .bytes()
            .any(|b| matches!(b, b' ' | b':' | b'{' | b'/' | b'=' | b'@'))
    {
        return None;
    }
    let preview: String = if text.chars().count() > 36 {
        let head: String = text.chars().take(36).collect();
        format!("{head}…")
    } else {
        text.to_owned()
    };
    Some(format!("Base64 → \"{preview}\""))
}
