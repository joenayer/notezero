//! Low-level binary readers and `[MS-ONE]` property/timestamp helpers shared by
//! `onenote_store` and `onenote`. 100% safe Rust, zero dependencies.

use crate::core::onenote_store::{ExtGuid, PropVal, StoreObject};

pub const PRID_ELEMENT_CHILD_NODES: u32 = 0x2400_1C20;
pub const PRID_CONTENT_CHILD_NODES: u32 = 0x2400_1C1F;

pub fn read_u16(buf: &[u8], off: usize) -> Result<u16, String> {
    let s = buf
        .get(off..off + 2)
        .ok_or_else(|| "Unexpected EOF reading u16".to_string())?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

pub fn read_u32(buf: &[u8], off: usize) -> Result<u32, String> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| "Unexpected EOF reading u32".to_string())?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn read_u64(buf: &[u8], off: usize) -> Result<u64, String> {
    let s = buf
        .get(off..off + 8)
        .ok_or_else(|| "Unexpected EOF reading u64".to_string())?;
    Ok(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

pub fn read_ext_guid(buf: &[u8], off: usize) -> Result<ExtGuid, String> {
    let slice = buf
        .get(off..off + 20)
        .ok_or_else(|| "Truncated ExtendedGUID".to_string())?;
    let mut guid = [0u8; 16];
    guid.copy_from_slice(&slice[0..16]);
    let n = u32::from_le_bytes([slice[16], slice[17], slice[18], slice[19]]);
    Ok(ExtGuid { guid, n })
}

pub fn read_fcr64x32(buf: &[u8], off: usize) -> Result<(u64, u64), String> {
    let stp = read_u64(buf, off)?;
    let cb = u64::from(read_u32(buf, off + 8)?);
    Ok((stp, cb))
}

pub fn is_fcr_empty(stp: u64, cb: u64) -> bool {
    cb == 0 || stp == 0 || stp == u64::MAX
}

pub fn read_fnd_chunk_ref(
    buf: &[u8],
    pos: &mut usize,
    stp_fmt: u8,
    cb_fmt: u8,
) -> Result<(u64, u64), String> {
    let (stp, is_nil) = match stp_fmt {
        0 => {
            let v = read_u64(buf, *pos)?;
            *pos += 8;
            (v, v == u64::MAX)
        }
        1 => {
            let v = read_u32(buf, *pos)?;
            *pos += 4;
            (u64::from(v), v == u32::MAX)
        }
        2 => {
            let v = read_u16(buf, *pos)?;
            *pos += 2;
            (u64::from(v) * 8, v == u16::MAX)
        }
        _ => {
            let v = read_u32(buf, *pos)?;
            *pos += 4;
            (u64::from(v) * 8, v == u32::MAX)
        }
    };
    let cb = match cb_fmt {
        0 => {
            let v = read_u32(buf, *pos)?;
            *pos += 4;
            u64::from(v)
        }
        1 => {
            let v = read_u64(buf, *pos)?;
            *pos += 8;
            v
        }
        2 => {
            let v = *buf.get(*pos).ok_or_else(|| "Truncated cb8".to_string())?;
            *pos += 1;
            u64::from(v) * 8
        }
        _ => {
            let v = read_u16(buf, *pos)?;
            *pos += 2;
            u64::from(v) * 8
        }
    };
    Ok(if is_nil { (u64::MAX, 0) } else { (stp, cb) })
}

pub fn child_oids(obj: &StoreObject) -> Vec<ExtGuid> {
    let mut out = Vec::new();
    for p in &obj.props {
        if p.prid == PRID_ELEMENT_CHILD_NODES || p.prid == PRID_CONTENT_CHILD_NODES {
            match &p.val {
                PropVal::ObjIds(ids) => out.extend_from_slice(ids),
                PropVal::ObjId(id) => out.push(*id),
                _ => {}
            }
        }
    }
    out
}

pub fn prop_string(obj: &StoreObject, prid: u32) -> Option<String> {
    obj.props
        .iter()
        .find_map(|p| match (&p.val, p.prid == prid) {
            (PropVal::Bytes(b), true) => Some(decode_utf16_le(b)),
            _ => None,
        })
}

pub fn prop_extended_ascii(obj: &StoreObject, prid: u32) -> Option<String> {
    obj.props
        .iter()
        .find_map(|p| match (&p.val, p.prid == prid) {
            (PropVal::Bytes(b), true) => Some(
                b.iter()
                    .take_while(|&&c| c != 0)
                    .map(|&c| c as char)
                    .collect(),
            ),
            _ => None,
        })
}

pub fn prop_bool(obj: &StoreObject, prid: u32) -> bool {
    obj.props
        .iter()
        .any(|p| p.prid == prid && matches!(p.val, PropVal::Bool(true)))
}

pub fn prop_u8(obj: &StoreObject, prid: u32) -> Option<u8> {
    obj.props
        .iter()
        .find_map(|p| match (&p.val, p.prid == prid) {
            (PropVal::U8(v), true) => Some(*v),
            _ => None,
        })
}

pub fn prop_u32(obj: &StoreObject, prid: u32) -> Option<u32> {
    obj.props
        .iter()
        .find_map(|p| match (&p.val, p.prid == prid) {
            (PropVal::U32(v), true) => Some(*v),
            _ => None,
        })
}

pub fn decode_utf16_le(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let u = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        if u == 0 {
            break;
        }
        units.push(u);
        i += 2;
    }
    String::from_utf16_lossy(&units)
}

pub fn sanitize_onenote_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\0' | '\u{FDD0}'..='\u{FDEF}' | '\u{FFFC}' | '\u{FEFF}' => {}
            '\r' => out.push('\n'),
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// Formats `[MS-ONE]` `Time32` (seconds since `1980-01-01T00:00:00Z`) as `YYYY-MM-DD HH:MM UTC`.
pub fn format_time32(secs_since_1980: u32) -> String {
    let unix_secs = u64::from(secs_since_1980) + 315_532_800;
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {hh:02}:{mm:02} UTC")
}
