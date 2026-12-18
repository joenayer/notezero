//! Clean-room, zero-dependency, 100% safe Rust `[MS-CAB]` archive reader and
//! RFC 1951 DEFLATE (MSZIP) decompressor for `.onepkg` OneNote package files.
//!
//! Supports `typeCompress == 0` (`NONE`) and `typeCompress == 1` (`MSZIP`, `'C','K'`
//! block header + raw DEFLATE with a 32 KiB LZ77 sliding window carried across
//! consecutive `CFDATA` blocks within the same `CFFOLDER`).

/// Hard cap on uncompressed folder output to guard against decompression bombs (32 MiB).
const MAX_FOLDER_OUTPUT_BYTES: usize = 32 * 1024 * 1024;
const MAX_HUFF_BITS: usize = 15;

/// A single extracted file entry from a Microsoft Cabinet (`.cab` / `.onepkg`) archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CabEntry {
    pub name: String,
    pub data: Vec<u8>,
}

struct CabFolder {
    coff_cab_start: usize,
    c_cfdata: usize,
    compress_type: u16,
}

struct CabFileMeta {
    cb_file: usize,
    uoff_folder_start: usize,
    i_folder: usize,
    name: String,
}

/// Returns `true` when `bytes` begins with the `[MS-CAB]` `"MSCF"` signature.
pub fn is_cab_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 36 && &bytes[0..4] == b"MSCF"
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, String> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| "Truncated CAB header".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| "Truncated CAB header".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn skip_nul_string(buf: &[u8], off: &mut usize) -> Result<(), String> {
    while *off < buf.len() {
        let b = buf[*off];
        *off += 1;
        if b == 0 {
            return Ok(());
        }
    }
    Err("Unterminated string in CAB header".to_string())
}

fn read_nul_string(buf: &[u8], off: &mut usize, is_utf8: bool) -> Result<String, String> {
    let start = *off;
    while *off < buf.len() && buf[*off] != 0 {
        *off += 1;
    }
    if *off >= buf.len() {
        return Err("Unterminated filename in CAB directory".to_string());
    }
    let raw = &buf[start..*off];
    *off += 1;
    if is_utf8 {
        Ok(String::from_utf8_lossy(raw).into_owned())
    } else {
        Ok(raw.iter().map(|&b| b as char).collect())
    }
}

/// Extracts all files from an `[MS-CAB]` / `.onepkg` byte buffer.
pub fn extract_cab_files(bytes: &[u8]) -> Result<Vec<CabEntry>, String> {
    if !is_cab_bytes(bytes) {
        return Err("Not a valid Microsoft Cabinet (.onepkg) archive".to_string());
    }
    let coff_files = read_u32_le(bytes, 16)? as usize;
    let c_folders = read_u16_le(bytes, 26)? as usize;
    let c_files = read_u16_le(bytes, 28)? as usize;
    let flags = read_u16_le(bytes, 30)?;

    let mut pos = 36usize;
    let mut cb_cffolder = 0usize;
    let mut cb_cfdata = 0usize;
    if (flags & 0x0004) != 0 {
        let cb_cfheader = read_u16_le(bytes, pos)? as usize;
        cb_cffolder = *bytes
            .get(pos + 2)
            .ok_or_else(|| "Truncated CAB reserve header".to_string())?
            as usize;
        cb_cfdata = *bytes
            .get(pos + 3)
            .ok_or_else(|| "Truncated CAB reserve header".to_string())?
            as usize;
        pos = pos
            .checked_add(4 + cb_cfheader)
            .ok_or_else(|| "CAB header offset overflow".to_string())?;
    }
    if (flags & 0x0001) != 0 {
        skip_nul_string(bytes, &mut pos)?;
        skip_nul_string(bytes, &mut pos)?;
    }
    if (flags & 0x0002) != 0 {
        skip_nul_string(bytes, &mut pos)?;
        skip_nul_string(bytes, &mut pos)?;
    }

    let mut folders = Vec::with_capacity(c_folders.min(64));
    for _ in 0..c_folders {
        let coff_cab_start = read_u32_le(bytes, pos)? as usize;
        let c_cfdata = read_u16_le(bytes, pos + 4)? as usize;
        let type_compress = read_u16_le(bytes, pos + 6)? & 0x000F;
        pos = pos
            .checked_add(8 + cb_cffolder)
            .ok_or_else(|| "CAB folder offset overflow".to_string())?;
        folders.push(CabFolder {
            coff_cab_start,
            c_cfdata,
            compress_type: type_compress,
        });
    }

    let mut files = Vec::with_capacity(c_files.min(256));
    let mut fpos = coff_files;
    for _ in 0..c_files {
        let cb_file = read_u32_le(bytes, fpos)? as usize;
        let uoff_folder_start = read_u32_le(bytes, fpos + 4)? as usize;
        let i_folder = read_u16_le(bytes, fpos + 8)? as usize;
        let attribs = read_u16_le(bytes, fpos + 14)?;
        fpos = fpos
            .checked_add(16)
            .ok_or_else(|| "CAB file entry overflow".to_string())?;
        let name = read_nul_string(bytes, &mut fpos, (attribs & 0x0080) != 0)?;
        files.push(CabFileMeta {
            cb_file,
            uoff_folder_start,
            i_folder,
            name,
        });
    }

    let mut folder_buffers: Vec<Option<Vec<u8>>> = vec![None; folders.len()];
    let mut entries = Vec::with_capacity(files.len());
    for meta in files {
        let Some(folder) = folders.get(meta.i_folder) else {
            return Err(format!(
                "CAB file '{}' references invalid folder",
                meta.name
            ));
        };
        if folder_buffers[meta.i_folder].is_none() {
            let decoded = decompress_folder(bytes, folder, cb_cfdata)?;
            folder_buffers[meta.i_folder] = Some(decoded);
        }
        let Some(buf) = folder_buffers[meta.i_folder].as_ref() else {
            continue;
        };
        let end = meta
            .uoff_folder_start
            .checked_add(meta.cb_file)
            .ok_or_else(|| "CAB file slice overflow".to_string())?;
        let slice = buf
            .get(meta.uoff_folder_start..end)
            .ok_or_else(|| format!("CAB file '{}' exceeds folder bounds", meta.name))?;
        entries.push(CabEntry {
            name: meta.name,
            data: slice.to_vec(),
        });
    }
    Ok(entries)
}

fn decompress_folder(
    bytes: &[u8],
    folder: &CabFolder,
    cb_cfdata_reserve: usize,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = folder.coff_cab_start;
    for _ in 0..folder.c_cfdata {
        let cb_data = read_u16_le(bytes, pos + 4)? as usize;
        let cb_uncomp = read_u16_le(bytes, pos + 6)? as usize;
        pos = pos
            .checked_add(8 + cb_cfdata_reserve)
            .ok_or_else(|| "CFDATA offset overflow".to_string())?;
        let end = pos
            .checked_add(cb_data)
            .ok_or_else(|| "CFDATA payload overflow".to_string())?;
        let payload = bytes
            .get(pos..end)
            .ok_or_else(|| "Truncated CFDATA block in CAB".to_string())?;
        pos = end;

        if out.len().saturating_add(cb_uncomp) > MAX_FOLDER_OUTPUT_BYTES {
            return Err("CAB folder exceeds 32 MiB safety limit".to_string());
        }

        match folder.compress_type {
            0 => out.extend_from_slice(payload),
            1 => {
                if payload.len() < 2 || &payload[0..2] != b"CK" {
                    return Err("Invalid MSZIP block signature (expected 'CK')".to_string());
                }
                let start_len = out.len();
                inflate_raw_into(&payload[2..], &mut out, MAX_FOLDER_OUTPUT_BYTES)?;
                if cb_uncomp > 0 && out.len().saturating_sub(start_len) != cb_uncomp {
                    return Err("MSZIP block uncompressed length mismatch".to_string());
                }
            }
            2 => return Err("Unsupported CAB compression: Quantum".to_string()),
            3 => return Err("Unsupported CAB compression: LZX".to_string()),
            other => return Err(format!("Unsupported CAB compression type {other}")),
        }
    }
    Ok(out)
}

/// Pure-Rust RFC 1951 raw DEFLATE decompressor that appends into `out`, naturally
/// preserving the trailing 32 KiB LZ77 sliding window across MSZIP `CFDATA` blocks.
pub fn inflate_raw_into(input: &[u8], out: &mut Vec<u8>, max_out: usize) -> Result<(), String> {
    let mut reader = BitReader::new(input);
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => inflate_stored(&mut reader, out, max_out)?,
            1 => {
                let (litlen, dist) = build_fixed_tables()?;
                inflate_huffman(&mut reader, &litlen, &dist, out, max_out)?;
            }
            2 => {
                let (litlen, dist) = read_dynamic_tables(&mut reader)?;
                inflate_huffman(&mut reader, &litlen, &dist, out, max_out)?;
            }
            _ => return Err("Invalid DEFLATE block type (3)".to_string()),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(())
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u64,
    bit_cnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn fill(&mut self, need: u32) {
        while self.bit_cnt < need && self.byte_pos < self.data.len() {
            self.bit_buf |= u64::from(self.data[self.byte_pos]) << self.bit_cnt;
            self.byte_pos += 1;
            self.bit_cnt += 8;
        }
    }

    fn read_bits(&mut self, n: u32) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        self.fill(n);
        if self.bit_cnt < n {
            return Err("Unexpected EOF in DEFLATE stream".to_string());
        }
        let val = (self.bit_buf & ((1u64 << n) - 1)) as u32;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop_bits = self.bit_cnt % 8;
        self.bit_buf >>= drop_bits;
        self.bit_cnt -= drop_bits;
    }

    fn read_u16_aligned(&mut self) -> Result<u16, String> {
        let lo = self.read_bits(8)? as u8;
        let hi = self.read_bits(8)? as u8;
        Ok(u16::from_le_bytes([lo, hi]))
    }
}

struct HuffTable {
    counts: [u16; MAX_HUFF_BITS + 1],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; MAX_HUFF_BITS + 1];
        for &len in lengths {
            let l = len as usize;
            if l > MAX_HUFF_BITS {
                return Err("Huffman code length exceeds 15 bits".to_string());
            }
            if l > 0 {
                counts[l] = counts[l].saturating_add(1);
            }
        }
        let mut offsets = [0u16; MAX_HUFF_BITS + 1];
        let mut total = 0u16;
        for bits in 1..=MAX_HUFF_BITS {
            offsets[bits] = total;
            total = total.saturating_add(counts[bits]);
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            let l = len as usize;
            if l > 0 {
                let idx = offsets[l] as usize;
                if idx < symbols.len() {
                    symbols[idx] = sym as u16;
                    offsets[l] = offsets[l].saturating_add(1);
                }
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: usize = 0;
        for len in 1..=MAX_HUFF_BITS {
            code |= reader.read_bits(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                let sym_idx = index + (code - first) as usize;
                return self
                    .symbols
                    .get(sym_idx)
                    .copied()
                    .ok_or_else(|| "Invalid Huffman symbol index".to_string());
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("Invalid Huffman code in DEFLATE stream".to_string())
    }
}

fn inflate_stored(
    reader: &mut BitReader<'_>,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), String> {
    reader.align_byte();
    let len = reader.read_u16_aligned()? as usize;
    let nlen = reader.read_u16_aligned()?;
    if (len as u16) != !nlen {
        return Err("Corrupt stored DEFLATE block length".to_string());
    }
    if out.len().saturating_add(len) > max_out {
        return Err("DEFLATE output exceeds safety limit".to_string());
    }
    for _ in 0..len {
        out.push(reader.read_bits(8)? as u8);
    }
    Ok(())
}

fn build_fixed_tables() -> Result<(HuffTable, HuffTable), String> {
    let mut lit_lens = [0u8; 288];
    for item in lit_lens.iter_mut().take(144) {
        *item = 8;
    }
    for item in lit_lens.iter_mut().skip(144).take(112) {
        *item = 9;
    }
    for item in lit_lens.iter_mut().skip(256).take(24) {
        *item = 7;
    }
    for item in lit_lens.iter_mut().skip(280).take(8) {
        *item = 8;
    }
    let dist_lens = [5u8; 32];
    Ok((
        HuffTable::from_lengths(&lit_lens)?,
        HuffTable::from_lengths(&dist_lens)?,
    ))
}

fn read_dynamic_tables(reader: &mut BitReader<'_>) -> Result<(HuffTable, HuffTable), String> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("Invalid dynamic Huffman table header".to_string());
    }
    let mut cl_lens = [0u8; 19];
    for i in 0..hclen {
        cl_lens[ORDER[i]] = reader.read_bits(3)? as u8;
    }
    let cl_table = HuffTable::from_lengths(&cl_lens)?;
    let total = hlit + hdist;
    let mut lens = Vec::with_capacity(total);
    while lens.len() < total {
        let sym = cl_table.decode(reader)?;
        match sym {
            0..=15 => lens.push(sym as u8),
            16 => {
                let prev = *lens
                    .last()
                    .ok_or_else(|| "Repeat code 16 with no prior length".to_string())?;
                let repeat = reader.read_bits(2)? as usize + 3;
                for _ in 0..repeat {
                    if lens.len() < total {
                        lens.push(prev);
                    }
                }
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;
                for _ in 0..repeat {
                    if lens.len() < total {
                        lens.push(0);
                    }
                }
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;
                for _ in 0..repeat {
                    if lens.len() < total {
                        lens.push(0);
                    }
                }
            }
            _ => return Err("Invalid code-length symbol".to_string()),
        }
    }
    let lit = HuffTable::from_lengths(&lens[..hlit])?;
    let dist = HuffTable::from_lengths(&lens[hlit..total])?;
    Ok((lit, dist))
}

fn inflate_huffman(
    reader: &mut BitReader<'_>,
    litlen: &HuffTable,
    dist_tbl: &HuffTable,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), String> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u32; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    loop {
        let sym = litlen.decode(reader)?;
        if sym < 256 {
            if out.len() >= max_out {
                return Err("DEFLATE output exceeds safety limit".to_string());
            }
            out.push(sym as u8);
        } else if sym == 256 {
            break;
        } else {
            let lidx = (sym as usize).saturating_sub(257);
            if lidx >= LEN_BASE.len() {
                return Err("Invalid DEFLATE length symbol".to_string());
            }
            let length = usize::from(LEN_BASE[lidx]) + reader.read_bits(LEN_EXTRA[lidx])? as usize;
            let dsym = dist_tbl.decode(reader)? as usize;
            if dsym >= DIST_BASE.len() {
                return Err("Invalid DEFLATE distance symbol".to_string());
            }
            let dist = usize::from(DIST_BASE[dsym]) + reader.read_bits(DIST_EXTRA[dsym])? as usize;
            if dist == 0 || dist > out.len() {
                return Err("DEFLATE back-reference exceeds window".to_string());
            }
            if out.len().saturating_add(length) > max_out {
                return Err("DEFLATE output exceeds safety limit".to_string());
            }
            for _ in 0..length {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inflates_real_rfc1951_deflate_and_carried_mszip_window() {
        let compressed: &[u8] = &[
            243, 203, 47, 73, 141, 74, 45, 202, 87, 240, 207, 75, 245, 3, 178, 21, 124, 131, 163,
            60, 3, 20, 138, 115, 50, 83, 50, 243, 210, 21, 202, 51, 243, 82, 242, 203, 21, 74, 82,
            139, 75, 20, 21, 252, 134, 177, 90, 0,
        ];
        let mut out = Vec::new();
        inflate_raw_into(compressed, &mut out, 4096).expect("deflate");
        assert_eq!(
            out,
            b"NoteZero OneNote MSZIP sliding window test! ".repeat(6)
        );

        // Carry 86-byte window from Block 1 into Block 2 (7-byte LZ77 back-ref stream)
        let prefix = b"MSZIP_CARRIED_WINDOW_DICTIONARY_0123456789_".repeat(2);
        let mut carried = prefix.clone();
        let b2: &[u8] = &[163, 141, 82, 87, 63, 23, 0];
        inflate_raw_into(b2, &mut carried, 4096).expect("carried window");
        let mut expected = prefix.clone();
        expected.extend_from_slice(&prefix);
        expected.extend_from_slice(b"END");
        assert_eq!(carried, expected);
    }
}
