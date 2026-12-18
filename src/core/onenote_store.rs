//! Clean-room, zero-dependency, 100% safe Rust `[MS-ONESTORE]` binary store parser.
//!
//! Traverses `Header -> FileNodeListFragment -> ObjectSpaceManifestList ->
//! RevisionManifestList -> ObjectGroupList -> ObjectDeclaration2* -> ObjectSpaceObjectPropSet`
//! to extract typed `[MS-ONE]` objects (`JCID`, `ExtendedGUID`, `PropertySet`).

use crate::core::onenote_util::{
    is_fcr_empty, read_ext_guid, read_fcr64x32, read_fnd_chunk_ref, read_u16, read_u32, read_u64,
};

/// `{7B5C52E4-D88C-4DA7-AEB1-5378D02996D3}` (`.one` section file).
pub const GUID_FILE_TYPE_ONE: [u8; 16] = [
    0xE4, 0x52, 0x5C, 0x7B, 0x8C, 0xD8, 0xA7, 0x4D, 0xAE, 0xB1, 0x53, 0x78, 0xD0, 0x29, 0x96, 0xD3,
];
/// `{43FF2FA1-EFD9-4C76-9EE2-10EA5722765F}` (`.onetoc2` table-of-contents file).
pub const GUID_FILE_TYPE_ONETOC2: [u8; 16] = [
    0xA1, 0x2F, 0xFF, 0x43, 0xD9, 0xEF, 0x76, 0x4C, 0x9E, 0xE2, 0x10, 0xEA, 0x57, 0x22, 0x76, 0x5F,
];
/// `{109ADD3F-911B-49F5-A5D0-1791EDC8AED8}` (`MS-ONESTORE` file format GUID).
pub const GUID_FILE_FORMAT: [u8; 16] = [
    0x3F, 0xDD, 0x9A, 0x10, 0x1B, 0x91, 0xF5, 0x49, 0xA5, 0xD0, 0x17, 0x91, 0xED, 0xC8, 0xAE, 0xD8,
];

const FRAGMENT_HEADER_MAGIC: u64 = 0xA456_7AB1_F5F7_F4C4;
const FRAGMENT_FOOTER_MAGIC: u64 = 0x8BC2_15C3_8233_BA4B;
const MAX_FRAGMENTS: usize = 4096;
const MAX_DEPTH: usize = 32;
const MAX_OBJECTS: usize = 65_536;

/// `[MS-ONESTORE]` `ExtendedGUID` (16-byte GUID + 4-byte `n`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtGuid {
    pub guid: [u8; 16],
    pub n: u32,
}

/// Decoded property value inside a `[MS-ONESTORE]` `PropertySet`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropVal {
    NoData,
    Bool(bool),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    Bytes(Vec<u8>),
    ObjId(ExtGuid),
    ObjIds(Vec<ExtGuid>),
}

/// A single decoded property (`PropertyID` + value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropEntry {
    pub prid: u32,
    pub val: PropVal,
}

/// A decoded `[MS-ONESTORE]` object declaration + its `PropertySet`.
#[derive(Debug, Clone)]
pub struct StoreObject {
    pub oid: ExtGuid,
    pub jcid: u32,
    pub props: Vec<PropEntry>,
}

/// Parsed `[MS-ONESTORE]` store containing all latest-revision objects and root OIDs.
#[derive(Debug, Clone, Default)]
pub struct OneStore {
    pub is_toc: bool,
    pub root_oids: Vec<ExtGuid>,
    pub objects: Vec<StoreObject>,
    pub prop_set_errors: usize,
}

impl OneStore {
    pub fn find_object(&self, oid: &ExtGuid) -> Option<&StoreObject> {
        self.objects.iter().find(|o| &o.oid == oid)
    }

    fn upsert_object(&mut self, obj: StoreObject) {
        if let Some(slot) = self.objects.iter_mut().find(|o| o.oid == obj.oid) {
            *slot = obj;
        } else if self.objects.len() < MAX_OBJECTS {
            self.objects.push(obj);
        }
    }
}

/// Returns `true` when `bytes` has a valid `[MS-ONESTORE]` `.one` or `.onetoc2` header.
pub fn is_onestore_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 1024 {
        return false;
    }
    let ft = &bytes[0..16];
    let ff = &bytes[48..64];
    (ft == GUID_FILE_TYPE_ONE || ft == GUID_FILE_TYPE_ONETOC2) && ff == GUID_FILE_FORMAT
}

/// Parses a `[MS-ONESTORE]` `.one` or `.onetoc2` byte buffer into `OneStore`.
pub fn parse_onestore(bytes: &[u8]) -> Result<OneStore, String> {
    if bytes.len() < 1024 {
        return Err("OneNote file is smaller than the 1024-byte MS-ONESTORE header".to_string());
    }
    let ft = &bytes[0..16];
    let ff = &bytes[48..64];
    if ff != GUID_FILE_FORMAT {
        return Err(
            "Invalid MS-ONESTORE file format GUID (file may be legacy OneNote 2003 or encrypted)"
                .to_string(),
        );
    }
    let is_toc = if ft == GUID_FILE_TYPE_ONE {
        false
    } else if ft == GUID_FILE_TYPE_ONETOC2 {
        true
    } else {
        return Err("Unsupported MS-ONESTORE file type GUID".to_string());
    };

    let (root_stp, root_cb) = read_fcr64x32(bytes, 0x0AC)?;
    if is_fcr_empty(root_stp, root_cb) {
        return Err("MS-ONESTORE header has empty root FileNodeList reference".to_string());
    }

    let mut ctx = ParseCtx {
        bytes,
        store: OneStore {
            is_toc,
            root_oids: Vec::new(),
            objects: Vec::new(),
            prop_set_errors: 0,
        },
        visited_stps: Vec::new(),
        prev_global_ids: Vec::new(),
    };
    let mut global_ids: Vec<(u32, [u8; 16])> = Vec::new();
    ctx.walk_fragment_chain(root_stp, root_cb, &mut global_ids, 0)?;
    Ok(ctx.store)
}

struct FileNodeMeta {
    id: u32,
    base_type: u8,
    stp_fmt: u8,
    cb_fmt: u8,
}

struct ParseCtx<'a> {
    bytes: &'a [u8],
    store: OneStore,
    visited_stps: Vec<u64>,
    prev_global_ids: Vec<(u32, [u8; 16])>,
}

impl<'a> ParseCtx<'a> {
    fn walk_fragment_chain(
        &mut self,
        mut stp: u64,
        mut cb: u64,
        global_ids: &mut Vec<(u32, [u8; 16])>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        while !is_fcr_empty(stp, cb) {
            if self.visited_stps.len() >= MAX_FRAGMENTS || self.visited_stps.contains(&stp) {
                break;
            }
            self.visited_stps.push(stp);

            let start = usize::try_from(stp).map_err(|_| "Fragment offset overflow".to_string())?;
            let len = usize::try_from(cb).map_err(|_| "Fragment size overflow".to_string())?;
            if len < 36 {
                break;
            }
            let end = start
                .checked_add(len)
                .ok_or_else(|| "Fragment end overflow".to_string())?;
            let Some(frag) = self.bytes.get(start..end) else {
                break;
            };
            if read_u64(frag, 0)? != FRAGMENT_HEADER_MAGIC {
                break;
            }
            let footer_ok = read_u64(frag, len - 8)? == FRAGMENT_FOOTER_MAGIC;
            let _ = footer_ok;

            let nodes_end = len - 20;
            let mut pos = 16usize;
            while pos + 4 <= nodes_end {
                let hdr = read_u32(frag, pos)?;
                let fnd_id = hdr & 0x3FF;
                let size = ((hdr >> 10) & 0x1FFF) as usize;
                let stp_fmt = ((hdr >> 23) & 0x3) as u8;
                let cb_fmt = ((hdr >> 25) & 0x3) as u8;
                let base_type = ((hdr >> 27) & 0xF) as u8;

                if fnd_id == 0x0FF || fnd_id == 0x000 || size < 4 {
                    break;
                }
                if pos + size > nodes_end {
                    break;
                }
                let fnd = &frag[pos + 4..pos + size];
                let meta = FileNodeMeta {
                    id: fnd_id,
                    base_type,
                    stp_fmt,
                    cb_fmt,
                };
                self.handle_file_node(meta, fnd, global_ids, depth)?;
                pos += size;
            }

            let (next_stp, next_cb) = read_fcr64x32(frag, len - 20)?;
            stp = next_stp;
            cb = next_cb;
        }
        Ok(())
    }

    fn handle_file_node(
        &mut self,
        meta: FileNodeMeta,
        fnd: &[u8],
        global_ids: &mut Vec<(u32, [u8; 16])>,
        depth: usize,
    ) -> Result<(), String> {
        let mut cursor = 0usize;
        let chunk_ref = if meta.base_type == 1 || meta.base_type == 2 {
            Some(read_fnd_chunk_ref(
                fnd,
                &mut cursor,
                meta.stp_fmt,
                meta.cb_fmt,
            )?)
        } else {
            None
        };

        match meta.id {
            // ObjectSpaceManifestListReferenceFND (0x008), RevisionManifestListReferenceFND (0x010),
            // ObjectGroupListReferenceFND (0x0B0)
            0x008 | 0x010 | 0x0B0 => {
                if let Some((ref_stp, ref_cb)) = chunk_ref {
                    let mut child_ids = if meta.id == 0x008 {
                        Vec::new()
                    } else {
                        global_ids.clone()
                    };
                    self.walk_fragment_chain(ref_stp, ref_cb, &mut child_ids, depth + 1)?;
                    if meta.id == 0x010 {
                        *global_ids = child_ids;
                    }
                }
            }
            // GlobalIdTableStartFNDX (0x021) / GlobalIdTableStart2FND (0x022)
            0x021 | 0x022 => {
                if !global_ids.is_empty() {
                    self.prev_global_ids = global_ids.clone();
                }
                global_ids.clear();
            }
            // GlobalIdTableEntryFNDX: index (u32) + guid (16B)
            0x024 => {
                if fnd.len() >= cursor + 20 {
                    let idx = read_u32(fnd, cursor)?;
                    let mut guid = [0u8; 16];
                    guid.copy_from_slice(&fnd[cursor + 4..cursor + 20]);
                    upsert_global_id(global_ids, idx, guid);
                }
            }
            // GlobalIdTableEntry2FNDX: remap iIndexMapFrom -> iIndexMapTo from prior table
            0x025 => {
                if fnd.len() >= cursor + 8 {
                    let from_idx = read_u32(fnd, cursor)?;
                    let to_idx = read_u32(fnd, cursor + 4)?;
                    if let Some((_, guid)) =
                        self.prev_global_ids.iter().find(|(k, _)| *k == from_idx)
                    {
                        upsert_global_id(global_ids, to_idx, *guid);
                    }
                }
            }
            // GlobalIdTableEntry3FNDX: copy range from prior table
            0x026 => {
                if fnd.len() >= cursor + 12 {
                    let from_start = read_u32(fnd, cursor)?;
                    let count = read_u32(fnd, cursor + 4)?.min(1024);
                    let to_start = read_u32(fnd, cursor + 8)?;
                    for off in 0..count {
                        let Some(src_k) = from_start.checked_add(off) else {
                            break;
                        };
                        let Some(dst_k) = to_start.checked_add(off) else {
                            break;
                        };
                        if let Some((_, guid)) =
                            self.prev_global_ids.iter().find(|(k, _)| *k == src_k)
                        {
                            upsert_global_id(global_ids, dst_k, *guid);
                        }
                    }
                }
            }
            // RootObjectReference2FNDX: oidRoot (CompactID, 4B) + RootRole (u32)
            0x059 => {
                if fnd.len() >= cursor + 8 {
                    let cid = read_u32(fnd, cursor)?;
                    let role = read_u32(fnd, cursor + 4)?;
                    if role == 1 {
                        let oid = resolve_compact_id(cid, global_ids);
                        if !self.store.root_oids.contains(&oid) {
                            self.store.root_oids.push(oid);
                        }
                    }
                }
            }
            // RootObjectReference3FND: oidRoot (ExtendedGUID, 20B) + RootRole (u32)
            0x05A => {
                if fnd.len() >= cursor + 24 {
                    let oid = read_ext_guid(fnd, cursor)?;
                    let role = read_u32(fnd, cursor + 20)?;
                    if role == 1 && !self.store.root_oids.contains(&oid) {
                        self.store.root_oids.push(oid);
                    }
                }
            }
            // ObjectDeclaration2RefCountFND (0x0A4), ObjectDeclaration2LargeRefCountFND (0x0A5),
            // ReadOnlyObjectDeclaration2RefCountFND (0x0C4), ReadOnlyObjectDeclaration2LargeRefCountFND (0x0C5)
            0x0A4 | 0x0A5 | 0x0C4 | 0x0C5 => {
                if let Some((blob_stp, blob_cb)) = chunk_ref {
                    if fnd.len() >= cursor + 8 {
                        let oid_cid = read_u32(fnd, cursor)?;
                        let jcid = read_u32(fnd, cursor + 4)?;
                        let oid = resolve_compact_id(oid_cid, global_ids);
                        if !is_fcr_empty(blob_stp, blob_cb) {
                            match self.parse_object_prop_set(blob_stp, blob_cb, global_ids) {
                                Ok(props) => {
                                    self.store.upsert_object(StoreObject { oid, jcid, props });
                                }
                                Err(_) => {
                                    self.store.prop_set_errors =
                                        self.store.prop_set_errors.saturating_add(1);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn parse_object_prop_set(
        &self,
        stp: u64,
        cb: u64,
        global_ids: &[(u32, [u8; 16])],
    ) -> Result<Vec<PropEntry>, String> {
        let start = usize::try_from(stp).map_err(|_| "PropSet offset overflow".to_string())?;
        let len = usize::try_from(cb).map_err(|_| "PropSet size overflow".to_string())?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| "PropSet end overflow".to_string())?;
        let buf = self
            .bytes
            .get(start..end)
            .ok_or_else(|| "PropSet out of bounds".to_string())?;

        let mut pos = 0usize;
        let (oids_hdr, oids) = read_compact_id_stream(buf, &mut pos, global_ids)?;
        // [MS-ONESTORE] §2.6.1 ObjectSpaceObjectStreamHeader:
        // bit 31 = OsidStreamNotPresent, bit 30 = ExtendedStreamsPresent.
        let osid_absent = ((oids_hdr >> 31) & 1) != 0;
        let ext_on_oids = ((oids_hdr >> 30) & 1) != 0;
        let mut osids = Vec::new();
        let mut ctx_ids = Vec::new();
        if !osid_absent {
            let (osids_hdr, parsed_osids) = read_compact_id_stream(buf, &mut pos, global_ids)?;
            osids = parsed_osids;
            let ext_present = ext_on_oids || ((osids_hdr >> 30) & 1) != 0;
            if ext_present {
                let (_, parsed_ctx) = read_compact_id_stream(buf, &mut pos, global_ids)?;
                ctx_ids = parsed_ctx;
            }
        } else if ext_on_oids {
            let (_, parsed_ctx) = read_compact_id_stream(buf, &mut pos, global_ids)?;
            ctx_ids = parsed_ctx;
        }

        let mut streams = IdStreams {
            oids: &oids,
            oid_idx: 0,
            osids: &osids,
            osid_idx: 0,
            ctx_ids: &ctx_ids,
            ctx_idx: 0,
        };
        parse_property_set(buf, &mut pos, &mut streams, 0)
    }
}

struct IdStreams<'a> {
    oids: &'a [ExtGuid],
    oid_idx: usize,
    osids: &'a [ExtGuid],
    osid_idx: usize,
    ctx_ids: &'a [ExtGuid],
    ctx_idx: usize,
}

impl<'a> IdStreams<'a> {
    fn take_oids(&mut self, count: usize) -> Vec<ExtGuid> {
        let end = self.oid_idx.saturating_add(count).min(self.oids.len());
        let out = self.oids[self.oid_idx..end].to_vec();
        self.oid_idx = end;
        out
    }

    fn take_osids(&mut self, count: usize) -> Vec<ExtGuid> {
        let end = self.osid_idx.saturating_add(count).min(self.osids.len());
        let out = self.osids[self.osid_idx..end].to_vec();
        self.osid_idx = end;
        out
    }

    fn take_ctx(&mut self, count: usize) -> Vec<ExtGuid> {
        let end = self.ctx_idx.saturating_add(count).min(self.ctx_ids.len());
        let out = self.ctx_ids[self.ctx_idx..end].to_vec();
        self.ctx_idx = end;
        out
    }
}

fn parse_property_set(
    buf: &[u8],
    pos: &mut usize,
    streams: &mut IdStreams<'_>,
    depth: usize,
) -> Result<Vec<PropEntry>, String> {
    if depth > 8 || *pos + 2 > buf.len() {
        return Ok(Vec::new());
    }
    let c_props = read_u16(buf, *pos)? as usize;
    *pos += 2;
    let prids_bytes = c_props.saturating_mul(4);
    if *pos + prids_bytes > buf.len() {
        return Err("Truncated PropertySet rgPrids".to_string());
    }
    let mut prids = Vec::with_capacity(c_props.min(256));
    for _ in 0..c_props {
        prids.push(read_u32(buf, *pos)?);
        *pos += 4;
    }

    let mut entries = Vec::with_capacity(prids.len());
    for prid in prids {
        let ptype = (prid >> 26) & 0x1F;
        let bool_val = ((prid >> 31) & 1) != 0;
        let val = read_prop_value(buf, pos, ptype, bool_val, streams, depth)?;
        entries.push(PropEntry {
            prid: prid & 0x7FFF_FFFF,
            val,
        });
    }
    Ok(entries)
}

fn read_prop_value(
    buf: &[u8],
    pos: &mut usize,
    ptype: u32,
    bool_val: bool,
    streams: &mut IdStreams<'_>,
    depth: usize,
) -> Result<PropVal, String> {
    match ptype {
        0x01 => Ok(PropVal::NoData),
        0x02 => Ok(PropVal::Bool(bool_val)),
        0x03 => {
            let v = *buf
                .get(*pos)
                .ok_or_else(|| "Truncated u8 prop".to_string())?;
            *pos += 1;
            Ok(PropVal::U8(v))
        }
        0x04 => {
            let v = read_u16(buf, *pos)?;
            *pos += 2;
            Ok(PropVal::U16(v))
        }
        0x05 => {
            let v = read_u32(buf, *pos)?;
            *pos += 4;
            Ok(PropVal::U32(v))
        }
        0x06 => {
            let v = read_u64(buf, *pos)?;
            *pos += 8;
            Ok(PropVal::U64(v))
        }
        0x07 => {
            let cb = read_u32(buf, *pos)? as usize;
            *pos += 4;
            let end = pos
                .checked_add(cb)
                .ok_or_else(|| "Prop length overflow".to_string())?;
            let slice = buf
                .get(*pos..end)
                .ok_or_else(|| "Truncated bytes prop".to_string())?;
            *pos = end;
            Ok(PropVal::Bytes(slice.to_vec()))
        }
        0x08 | 0x0A | 0x0C => {
            let ids = match ptype {
                0x08 => streams.take_oids(1),
                0x0A => streams.take_osids(1),
                _ => streams.take_ctx(1),
            };
            Ok(ids.first().copied().map_or(PropVal::NoData, PropVal::ObjId))
        }
        0x09 | 0x0B | 0x0D => {
            let count = read_u32(buf, *pos)? as usize;
            *pos += 4;
            let ids = match ptype {
                0x09 => streams.take_oids(count),
                0x0B => streams.take_osids(count),
                _ => streams.take_ctx(count),
            };
            Ok(PropVal::ObjIds(ids))
        }
        0x10 => {
            let count = read_u32(buf, *pos)? as usize;
            *pos += 4;
            if count > 0 {
                let ip = read_u32(buf, *pos)?;
                *pos += 4;
                let (it, ib) = ((ip >> 26) & 0x1F, ((ip >> 31) & 1) != 0);
                for _ in 0..count {
                    let _ = read_prop_value(buf, pos, it, ib, streams, depth + 1)?;
                }
            }
            Ok(PropVal::NoData)
        }
        0x11 => {
            let _ = parse_property_set(buf, pos, streams, depth + 1)?;
            Ok(PropVal::NoData)
        }
        _ => Err(format!("Unknown MS-ONESTORE property type 0x{ptype:02X}")),
    }
}

fn read_compact_id_stream(
    buf: &[u8],
    pos: &mut usize,
    global_ids: &[(u32, [u8; 16])],
) -> Result<(u32, Vec<ExtGuid>), String> {
    let hdr = read_u32(buf, *pos)?;
    *pos += 4;
    let count = (hdr & 0x00FF_FFFF) as usize;
    let byte_len = count.saturating_mul(4);
    if *pos + byte_len > buf.len() {
        return Err("Truncated CompactID stream".to_string());
    }
    let mut out = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        let cid = read_u32(buf, *pos)?;
        *pos += 4;
        out.push(resolve_compact_id(cid, global_ids));
    }
    Ok((hdr, out))
}

fn upsert_global_id(global_ids: &mut Vec<(u32, [u8; 16])>, idx: u32, guid: [u8; 16]) {
    if let Some(slot) = global_ids.iter_mut().find(|(k, _)| *k == idx) {
        slot.1 = guid;
    } else {
        global_ids.push((idx, guid));
    }
}

fn resolve_compact_id(cid: u32, global_ids: &[(u32, [u8; 16])]) -> ExtGuid {
    let n = cid & 0xFF;
    let idx = cid >> 8;
    let guid = global_ids
        .iter()
        .find(|(k, _)| *k == idx)
        .map_or([0u8; 16], |(_, g)| *g);
    ExtGuid { guid, n }
}
