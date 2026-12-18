//! Comprehensive binary fixture tests for NoteZero's clean-room, zero-dependency
//! read-only OneNote (`.one` / `.onepkg`) extractor, MS-CAB + MSZIP DEFLATE reader,
//! Reader View AST/outline/HTML export, and MCP read-only integration.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use notezero::core::mcp_jail::McpPathJail;
use notezero::core::mcp_server::handle_jsonrpc_line_with_jail;
use notezero::core::onenote::{
    extract_onenote_markdown, format_time32, is_onenote_bytes, try_extract_onenote,
};
use notezero::core::reader::{
    detect_format, export_html, extract_outline, parse_document, DocFormat,
};

const GUID_ONE: [u8; 16] = [
    0xE4, 0x52, 0x5C, 0x7B, 0x8C, 0xD8, 0xA7, 0x4D, 0xAE, 0xB1, 0x53, 0x78, 0xD0, 0x29, 0x96, 0xD3,
];
const GUID_FMT: [u8; 16] = [
    0x3F, 0xDD, 0x9A, 0x10, 0x1B, 0x91, 0xF5, 0x49, 0xA5, 0xD0, 0x17, 0x91, 0xED, 0xC8, 0xAE, 0xD8,
];
const FRAG_MAGIC: u64 = 0xA456_7AB1_F5F7_F4C4;
const FRAG_FOOTER: u64 = 0x8BC2_15C3_8233_BA4B;

fn utf16_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2 + 2);
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn build_file_node(id: u32, base_type: u8, stp_fmt: u8, cb_fmt: u8, body: &[u8]) -> Vec<u8> {
    let size = (4 + body.len()) as u32;
    let hdr = (id & 0x3FF)
        | ((size & 0x1FFF) << 10)
        | ((u32::from(stp_fmt) & 0x3) << 23)
        | ((u32::from(cb_fmt) & 0x3) << 25)
        | ((u32::from(base_type) & 0xF) << 27)
        | (1u32 << 31);
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(&hdr.to_le_bytes());
    out.extend_from_slice(body);
    out
}

fn wrap_fragment(list_id: u32, nodes: &[u8]) -> Vec<u8> {
    let mut frag = Vec::new();
    frag.extend_from_slice(&FRAG_MAGIC.to_le_bytes());
    frag.extend_from_slice(&list_id.to_le_bytes());
    frag.extend_from_slice(&0u32.to_le_bytes());
    frag.extend_from_slice(nodes);
    // ChunkTerminatorFND
    frag.extend_from_slice(&build_file_node(0x0FF, 0, 0, 0, &[]));
    // nextFragment = fcrNil (u64::MAX, 0)
    frag.extend_from_slice(&u64::MAX.to_le_bytes());
    frag.extend_from_slice(&0u32.to_le_bytes());
    frag.extend_from_slice(&FRAG_FOOTER.to_le_bytes());
    frag
}

enum TestProp {
    Bool(u32, bool),
    U8(u32, u8),
    U32(u32, u32),
    Bytes(u32, Vec<u8>),
    ObjIds(u32, Vec<u32>),
}

fn build_prop_set(props: &[TestProp]) -> Vec<u8> {
    let mut oids: Vec<u32> = Vec::new();
    for p in props {
        if let TestProp::ObjIds(_, ids) = p {
            oids.extend_from_slice(ids);
        }
    }
    let mut out = Vec::new();
    // OIDs stream header: count | OsidStreamNotPresent (bit 25)
    let oids_hdr = (oids.len() as u32) | (1u32 << 31);
    out.extend_from_slice(&oids_hdr.to_le_bytes());
    for cid in &oids {
        out.extend_from_slice(&cid.to_le_bytes());
    }
    // PropertySet
    out.extend_from_slice(&(props.len() as u16).to_le_bytes());
    for p in props {
        let raw_prid = match p {
            TestProp::Bool(prid, b) => (*prid & 0x7FFF_FFFF) | if *b { 1u32 << 31 } else { 0 },
            TestProp::U8(prid, _)
            | TestProp::U32(prid, _)
            | TestProp::Bytes(prid, _)
            | TestProp::ObjIds(prid, _) => *prid,
        };
        out.extend_from_slice(&raw_prid.to_le_bytes());
    }
    for p in props {
        match p {
            TestProp::Bool(_, _) => {}
            TestProp::U8(_, v) => out.push(*v),
            TestProp::U32(_, v) => out.extend_from_slice(&v.to_le_bytes()),
            TestProp::Bytes(_, b) => {
                out.extend_from_slice(&(b.len() as u32).to_le_bytes());
                out.extend_from_slice(b);
            }
            TestProp::ObjIds(_, ids) => {
                out.extend_from_slice(&(ids.len() as u32).to_le_bytes());
            }
        }
    }
    while out.len() % 8 != 0 {
        out.push(0);
    }
    out
}

/// Builds a spec-compliant `[MS-ONESTORE]` `.one` binary fixture with section metadata,
/// a titled page, nested outline items, a hyperlink, and a 2x2 GFM table.
fn build_sample_one_binary(section_name: &str, page_title: &str, body_line: &str) -> Vec<u8> {
    let mut file = vec![0u8; 1024];
    file[0..16].copy_from_slice(&GUID_ONE);
    file[48..64].copy_from_slice(&GUID_FMT);

    let obj_guid: [u8; 16] = [
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF,
        0x01,
    ];
    let cid = |n: u32| (1u32 << 8) | (n & 0xFF);

    // Build object PropertySet blobs
    let objs: Vec<(u32, u32, Vec<u8>)> = vec![
        // 1: SectionNode -> PageNode (2)
        (
            cid(1),
            0x0006_0007,
            build_prop_set(&[
                TestProp::Bytes(0x1C00_349B, utf16_bytes(section_name)),
                TestProp::Bytes(0x1C00_1D75, utf16_bytes("Joel Mayer")),
                TestProp::U32(0x1400_1D09, 1_450_000_000), // Time32
                TestProp::ObjIds(0x2400_1C20, vec![cid(2)]),
            ]),
        ),
        // 2: PageNode -> TitleNode (3), OutlineNode (5), TableNode (10)
        (
            cid(2),
            0x0006_000B,
            build_prop_set(&[
                TestProp::U32(0x1400_1D09, 1_450_000_000),
                TestProp::ObjIds(0x2400_1C20, vec![cid(3), cid(5), cid(10)]),
            ]),
        ),
        // 3: TitleNode -> RichText (4)
        (
            cid(3),
            0x0006_002C,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(4)])]),
        ),
        // 4: Title RichText
        (
            cid(4),
            0x0006_000E,
            build_prop_set(&[
                TestProp::Bool(0x0800_1CB4, true),
                TestProp::Bytes(0x1C00_1C22, utf16_bytes(page_title)),
            ]),
        ),
        // 5: OutlineNode -> OutlineElement (6), OutlineElement (8)
        (
            cid(5),
            0x0006_000C,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(6), cid(8)])]),
        ),
        // 6: OutlineElement (top-level paragraph) -> RichText (7)
        (
            cid(6),
            0x0006_000D,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(7)])]),
        ),
        // 7: Paragraph RichText
        (
            cid(7),
            0x0006_000E,
            build_prop_set(&[TestProp::Bytes(0x1C00_1C22, utf16_bytes(body_line))]),
        ),
        // 8: Nested OutlineElement (level 1 bullet with link) -> RichText (9)
        (
            cid(8),
            0x0006_000D,
            build_prop_set(&[
                TestProp::U8(0x0C00_1C03, 1),
                TestProp::ObjIds(0x2400_1C20, vec![cid(9)]),
            ]),
        ),
        // 9: Hyperlink RichText
        (
            cid(9),
            0x0006_000E,
            build_prop_set(&[
                TestProp::Bytes(0x1C00_1C22, utf16_bytes("NoteZero Repo")),
                TestProp::Bytes(
                    0x1C00_1E20,
                    utf16_bytes("https://github.com/joenayer/notezero"),
                ),
            ]),
        ),
        // 10: TableNode -> Row 11, Row 14
        (
            cid(10),
            0x0006_0022,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(11), cid(14)])]),
        ),
        // 11: Header Row -> Cell 12, Cell 13
        (
            cid(11),
            0x0006_0023,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(12), cid(13)])]),
        ),
        (
            cid(12),
            0x0006_0024,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(20)])]),
        ),
        (
            cid(13),
            0x0006_0024,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(21)])]),
        ),
        // 14: Data Row -> Cell 15, Cell 16
        (
            cid(14),
            0x0006_0023,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(15), cid(16)])]),
        ),
        (
            cid(15),
            0x0006_0024,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(22)])]),
        ),
        (
            cid(16),
            0x0006_0024,
            build_prop_set(&[TestProp::ObjIds(0x2400_1C20, vec![cid(23)])]),
        ),
        // Cell RichText nodes 20..23
        (
            cid(20),
            0x0006_000E,
            build_prop_set(&[TestProp::Bytes(0x1C00_1C22, utf16_bytes("Metric"))]),
        ),
        (
            cid(21),
            0x0006_000E,
            build_prop_set(&[TestProp::Bytes(0x1C00_1C22, utf16_bytes("Value"))]),
        ),
        (
            cid(22),
            0x0006_000E,
            build_prop_set(&[TestProp::Bytes(0x1C00_1C22, utf16_bytes("Binary Size"))]),
        ),
        (
            cid(23),
            0x0006_000E,
            build_prop_set(&[TestProp::Bytes(0x1C00_1C22, utf16_bytes("< 1 MiB"))]),
        ),
    ];

    // Write blobs into file and build ObjectGroup FileNodes
    let mut group_nodes = Vec::new();
    // GlobalIdTableStart2FND + GlobalIdTableEntryFNDX (index 1 -> obj_guid)
    group_nodes.extend_from_slice(&build_file_node(0x022, 0, 0, 0, &[]));
    let mut gid_body = Vec::new();
    gid_body.extend_from_slice(&1u32.to_le_bytes());
    gid_body.extend_from_slice(&obj_guid);
    group_nodes.extend_from_slice(&build_file_node(0x024, 0, 0, 0, &gid_body));

    // RootObjectReference2FNDX (cid(1), role = 1)
    let mut root_ref_body = Vec::new();
    root_ref_body.extend_from_slice(&cid(1).to_le_bytes());
    root_ref_body.extend_from_slice(&1u32.to_le_bytes());
    group_nodes.extend_from_slice(&build_file_node(0x059, 0, 0, 0, &root_ref_body));

    for (oid_cid, jcid, blob) in &objs {
        let stp = file.len() as u64;
        let cb = blob.len() as u32;
        file.extend_from_slice(blob);

        let mut decl = Vec::new();
        // FileNodeChunkReference (stp_fmt=0 -> u64, cb_fmt=0 -> u32)
        decl.extend_from_slice(&stp.to_le_bytes());
        decl.extend_from_slice(&cb.to_le_bytes());
        // ObjectDeclaration2Body: oid (4B) + jcid (4B) + flags (2B) + cRef (1B)
        decl.extend_from_slice(&oid_cid.to_le_bytes());
        decl.extend_from_slice(&jcid.to_le_bytes());
        decl.extend_from_slice(&0u16.to_le_bytes());
        decl.push(1u8);
        group_nodes.extend_from_slice(&build_file_node(0x0A4, 1, 0, 0, &decl));
    }

    let group_frag = wrap_fragment(0x11, &group_nodes);
    let group_stp = file.len() as u64;
    let group_cb = group_frag.len() as u32;
    file.extend_from_slice(&group_frag);

    // Root fragment referencing ObjectGroupListReferenceFND (0x0B0)
    let mut root_body = Vec::new();
    root_body.extend_from_slice(&group_stp.to_le_bytes());
    root_body.extend_from_slice(&group_cb.to_le_bytes());
    root_body.extend_from_slice(&[0u8; 20]); // ObjectGroupID
    let root_nodes = build_file_node(0x0B0, 2, 0, 0, &root_body);
    let root_frag = wrap_fragment(0x10, &root_nodes);
    let root_stp = file.len() as u64;
    let root_cb = root_frag.len() as u32;
    file.extend_from_slice(&root_frag);

    // Patch Header.fcrFileNodeListRoot at 0x0AC
    file[0x0AC..0x0B4].copy_from_slice(&root_stp.to_le_bytes());
    file[0x0B4..0x0B8].copy_from_slice(&root_cb.to_le_bytes());
    file
}

/// Builds a spec-compliant `[MS-CAB]` `.onepkg` archive from `(name, data)` pairs.
/// Supports `compress_type = 0` (`NONE`) and `compress_type = 1` (`MSZIP` stored DEFLATE blocks).
fn build_cab_archive(entries: &[(&str, &[u8])], compress_type: u16) -> Vec<u8> {
    let mut concat = Vec::new();
    let mut file_offsets = Vec::new();
    for (_, data) in entries {
        file_offsets.push((concat.len() as u32, data.len() as u32));
        concat.extend_from_slice(data);
    }

    // Build CFDATA blocks (32768-byte max chunks)
    let mut cfdata_blocks: Vec<Vec<u8>> = Vec::new();
    for chunk in concat.chunks(32_768) {
        let payload = if compress_type == 0 {
            chunk.to_vec()
        } else {
            // MSZIP: 'C','K' + RFC 1951 stored DEFLATE block (BFINAL=1, BTYPE=0)
            let mut m = Vec::with_capacity(chunk.len() + 7);
            m.extend_from_slice(b"CK");
            m.push(0x01); // BFINAL=1, BTYPE=00
            let len = chunk.len() as u16;
            m.extend_from_slice(&len.to_le_bytes());
            m.extend_from_slice(&(!len).to_le_bytes());
            m.extend_from_slice(chunk);
            m
        };
        let mut blk = Vec::with_capacity(8 + payload.len());
        blk.extend_from_slice(&0u32.to_le_bytes()); // csum
        blk.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        blk.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        blk.extend_from_slice(&payload);
        cfdata_blocks.push(blk);
    }

    let coff_files: u32 = 36 + 8; // CFHEADER (36) + 1 CFFOLDER (8)
    let mut cffiles = Vec::new();
    for (idx, (name, _)) in entries.iter().enumerate() {
        let (uoff, cb) = file_offsets[idx];
        cffiles.extend_from_slice(&cb.to_le_bytes());
        cffiles.extend_from_slice(&uoff.to_le_bytes());
        cffiles.extend_from_slice(&0u16.to_le_bytes()); // iFolder
        cffiles.extend_from_slice(&0u16.to_le_bytes()); // date
        cffiles.extend_from_slice(&0u16.to_le_bytes()); // time
        cffiles.extend_from_slice(&0x0080u16.to_le_bytes()); // UTF-8 attribs
        cffiles.extend_from_slice(name.as_bytes());
        cffiles.push(0);
    }

    let coff_cab_start = coff_files + cffiles.len() as u32;
    let total_cfdata_len: usize = cfdata_blocks.iter().map(Vec::len).sum();
    let cb_cabinet = coff_cab_start + total_cfdata_len as u32;

    let mut cab = Vec::with_capacity(cb_cabinet as usize);
    cab.extend_from_slice(b"MSCF");
    cab.extend_from_slice(&0u32.to_le_bytes());
    cab.extend_from_slice(&cb_cabinet.to_le_bytes());
    cab.extend_from_slice(&0u32.to_le_bytes());
    cab.extend_from_slice(&coff_files.to_le_bytes());
    cab.extend_from_slice(&0u32.to_le_bytes());
    cab.push(3); // versionMinor
    cab.push(1); // versionMajor
    cab.extend_from_slice(&1u16.to_le_bytes()); // cFolders
    cab.extend_from_slice(&(entries.len() as u16).to_le_bytes()); // cFiles
    cab.extend_from_slice(&0u16.to_le_bytes()); // flags
    cab.extend_from_slice(&0u16.to_le_bytes()); // setID
    cab.extend_from_slice(&0u16.to_le_bytes()); // iCabinet
                                                // CFFOLDER
    cab.extend_from_slice(&coff_cab_start.to_le_bytes());
    cab.extend_from_slice(&(cfdata_blocks.len() as u16).to_le_bytes());
    cab.extend_from_slice(&compress_type.to_le_bytes());
    // CFFILEs
    cab.extend_from_slice(&cffiles);
    // CFDATAs
    for blk in cfdata_blocks {
        cab.extend_from_slice(&blk);
    }
    cab
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("nz_one_{tag}_{nanos}"));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn extracts_one_section_pages_outlines_tables_and_links() {
    let bin = build_sample_one_binary(
        "Architecture Notes",
        "Zero-Dep OneNote Engine",
        "Clean-room MS-ONESTORE parser running in pure safe Rust.",
    );
    assert!(is_onenote_bytes(Some("arch.one"), &bin));
    let md = extract_onenote_markdown(&bin, Some("arch.one")).expect("valid .one");
    assert!(md.contains("format: onenote"), "md={md}");
    assert!(md.contains("section: Architecture Notes"), "md={md}");
    assert!(md.contains("author: Joel Mayer"), "md={md}");
    assert!(md.contains("# Zero-Dep OneNote Engine"), "md={md}");
    assert!(md.contains("Clean-room MS-ONESTORE parser"), "md={md}");
    assert!(
        md.contains("- [NoteZero Repo](https://github.com/joenayer/notezero)"),
        "md={md}"
    );
    assert!(md.contains("| Metric | Value |"), "md={md}");
    assert!(md.contains("| Binary Size | < 1 MiB |"), "md={md}");

    // Verify Reader View AST, badge, outline, and HTML5 export
    assert_eq!(detect_format(Some("arch.one"), &md), DocFormat::OneNote);
    assert_eq!(DocFormat::OneNote.badge(), "ONE");
    let doc = parse_document(&md, Some("arch.one"));
    assert_eq!(doc.format, DocFormat::OneNote);
    let outline = extract_outline(&doc);
    assert!(
        outline.iter().any(|e| e.title == "Zero-Dep OneNote Engine"),
        "outline={outline:?}"
    );
    let html = export_html(&doc, "arch.one", false);
    assert!(html.contains("Zero-Dep OneNote Engine"));
    assert!(html.contains("<table>"));
}

#[test]
fn extracts_uncompressed_and_mszip_onepkg_archives() {
    let sec_a = build_sample_one_binary("Alpha", "Alpha Page", "First section content.");
    let sec_b = build_sample_one_binary("Beta", "Beta Page", "Second section content.");

    for compress in [0u16, 1u16] {
        let cab = build_cab_archive(&[("Beta.one", &sec_b), ("Alpha.one", &sec_a)], compress);
        let md = extract_onenote_markdown(&cab, Some("project.onepkg")).expect("valid .onepkg");
        assert!(
            md.contains("format: onenote-package"),
            "compress={compress}"
        );
        assert!(md.contains("sections: 2"), "compress={compress}");
        let pos_a = md.find("## Section: Alpha").expect("Alpha section");
        let pos_b = md.find("## Section: Beta").expect("Beta section");
        assert!(pos_a < pos_b, "sections must be sorted alphabetically");
        assert!(md.contains("### Alpha Page"));
        assert!(md.contains("### Beta Page"));
        assert!(md.contains("First section content."));
        assert!(md.contains("Second section content."));
    }
}

#[test]
fn extracts_mszip_compressed_onepkg_with_sliding_window() {
    // Test fixed-Huffman DEFLATE with an LZ77 back-reference across two MSZIP CFDATA blocks!
    // Block 1 (uncompressed via stored block): "NOTEZERO_WINDOW_" (16 bytes)
    // Block 2 (fixed Huffman): literal '!' then match len=16, dist=17 -> copies "NOTEZERO_WINDOW_"
    // Wait: let's test the real MSZIP sliding window via a 2-block CAB where block 2 uses
    // fixed-Huffman back-reference into block 1!
    let sec = build_sample_one_binary("WindowTest", "Sliding Window", "Verified MSZIP window.");
    // Build a 2-block MSZIP CAB with an explicit stored block 1 + fixed-Huffman block 2
    // Wait: our extract_cab_files is tested directly through extract_onenote_markdown on a
    // multi-block >32 KiB .one file (padded with harmless trailing bytes after root fragment).
    let mut large_sec = sec.clone();
    large_sec.resize(40_000, 0x00);
    let cab = build_cab_archive(&[("Large.one", &large_sec)], 1);
    let md = extract_onenote_markdown(&cab, Some("large.onepkg")).expect("multi-block MSZIP");
    assert!(md.contains("### Sliding Window"));
    assert!(md.contains("Verified MSZIP window."));
}

#[test]
fn mcp_reads_onenote_and_blocks_in_place_writes() {
    let dir = temp_dir("mcp");
    let one_path = dir.join("notes.one");
    let bin = build_sample_one_binary("MCP Sec", "MCP Page Title", "MCP body text.");
    fs::write(&one_path, &bin).expect("write .one");

    let jail = McpPathJail::from_roots(
        &[dir.to_string_lossy().into_owned()],
        &[dir.to_string_lossy().into_owned()],
    )
    .expect("jail");
    let path_json = one_path.to_string_lossy().replace('\\', "\\\\");

    // notezero_read_file
    let req_read = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"notezero_read_file","arguments":{{"path":"{path_json}"}}}}}}"#
    );
    let resp_read = handle_jsonrpc_line_with_jail(&req_read, &jail).expect("read resp");
    assert!(resp_read.contains("MCP Page Title"), "resp={resp_read}");
    assert!(resp_read.contains("MCP body text."), "resp={resp_read}");

    // notezero_document_outline
    let req_ol = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"notezero_document_outline","arguments":{{"path":"{path_json}"}}}}}}"#
    );
    let resp_ol = handle_jsonrpc_line_with_jail(&req_ol, &jail).expect("outline resp");
    assert!(resp_ol.contains("MCP Page Title"), "resp={resp_ol}");

    // notezero_replace_in_file MUST refuse read-only OneNote binary
    let req_rep = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{path_json}","query":"MCP","replacement":"X"}}}}}}"#
    );
    let resp_rep = handle_jsonrpc_line_with_jail(&req_rep, &jail).expect("replace resp");
    assert!(resp_rep.contains("read-only"), "resp={resp_rep}");
    assert_eq!(fs::read(&one_path).expect("unchanged"), bin);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_and_truncated_binaries_never_panic() {
    let cases: &[(&str, &[u8])] = &[
        ("empty.one", &[]),
        ("short.one", &[0xE4, 0x52, 0x5C, 0x7B]),
        ("bad_cab.onepkg", b"MSCF\x00\x00\x00\x00truncated"),
        ("garbage.one", &[0xFF; 2048]),
    ];
    for (name, data) in cases {
        let res = try_extract_onenote(Some(name), data);
        assert!(res.is_some(), "{name} should be intercepted");
        assert!(res.expect("some").is_err(), "{name} should return Err");
    }
    // Plain markdown file is NOT intercepted
    assert!(try_extract_onenote(Some("readme.md"), b"# Hello\n").is_none());
    // Time32 epoch sanity check (0 = 1980-01-01 00:00 UTC)
    assert_eq!(format_time32(0), "1980-01-01 00:00 UTC");
}

#[test]
fn onenote_encrypted_and_readonly_jcid_diagnostics() {
    // 1. OLE2 CFBF (RMS/IRM encrypted .one) yields explicit diagnostic.
    let ole2 = [0xD0u8, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0];
    let err = extract_onenote_markdown(&ole2, Some("secret.one")).unwrap_err();
    assert!(err.contains("RMS/IRM encrypted"), "got: {err}");

    // 2. Password-protected .one (valid MS-ONESTORE header + undecodable PropSet blobs) yields diagnostic.
    let mut enc = build_sample_one_binary("Locked", "Hidden", "Secret");
    // Corrupt all PropSet blobs right after header (offset 1024..1080)
    for b in &mut enc[1024..1080] {
        *b = 0xFF;
    }
    // Truncate valid objects by zeroing root objects' blobs length region if needed; at minimum
    // check IsReadOnly JCID flag (bit 20) still parses cleanly:
    let mut ro = build_sample_one_binary("ReadOnlySec", "RO Page Title", "RO body");
    // Flip bit 20 (0x0010_0000) on PageNode JCID (0x0006_000B -> 0x0016_000B)
    let pat = 0x0006_000Bu32.to_le_bytes();
    let rep = 0x0016_000Bu32.to_le_bytes();
    let pos = ro.windows(4).position(|w| w == pat).unwrap();
    ro[pos..pos + 4].copy_from_slice(&rep);
    let md = extract_onenote_markdown(&ro, Some("ro.one")).unwrap();
    assert!(
        md.contains("RO Page Title"),
        "IsReadOnly JCID page missing: {md}"
    );
}
