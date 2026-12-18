//! Clean-room, zero-dependency, 100% safe Rust read-only OneNote (`.one` / `.onepkg`)
//! text and outline extractor producing structured Markdown for NoteZero's Reader View,
//! CLI HTML export, and MCP server.

use crate::core::cab_inflate::{extract_cab_files, is_cab_bytes};
use crate::core::compact_sort_by;
use crate::core::onenote_store::{
    is_onestore_bytes, parse_onestore, ExtGuid, OneStore, PropVal, StoreObject,
};
pub use crate::core::onenote_util::format_time32;
use crate::core::onenote_util::{
    child_oids, prop_bool, prop_extended_ascii, prop_string, prop_u32, prop_u8,
    sanitize_onenote_text,
};

// [MS-ONE] JCIDs
const JCID_SECTION_NODE: u32 = 0x0006_0007;
const JCID_PAGE_SERIES_NODE: u32 = 0x0006_0008;
const JCID_PAGE_NODE: u32 = 0x0006_000B;
const JCID_OUTLINE_NODE: u32 = 0x0006_000C;
const JCID_OUTLINE_ELEMENT_NODE: u32 = 0x0006_000D;
const JCID_RICH_TEXT_OE_NODE: u32 = 0x0006_000E;
const JCID_IMAGE_NODE: u32 = 0x0006_0011;
const JCID_NUMBER_LIST_NODE: u32 = 0x0006_0012;
const JCID_OUTLINE_GROUP: u32 = 0x0006_0019;
const JCID_TABLE_NODE: u32 = 0x0006_0022;
const JCID_TABLE_ROW_NODE: u32 = 0x0006_0023;
const JCID_TABLE_CELL_NODE: u32 = 0x0006_0024;
const JCID_TITLE_NODE: u32 = 0x0006_002C;
const JCID_PAGE_META_DATA: u32 = 0x0002_0030;
const JCID_SECTION_META_DATA: u32 = 0x0002_0031;
const JCID_EMBEDDED_FILE_NODE: u32 = 0x0006_0035;
const JCID_PAGE_MANIFEST_NODE: u32 = 0x0006_0037;

// [MS-ONE] PropertyIDs (masked with 0x7FFF_FFFF)
const PRID_RICH_EDIT_TEXT_UNICODE: u32 = 0x1C00_1C22;
const PRID_TEXT_EXTENDED_ASCII: u32 = 0x1C00_3498;
const PRID_CACHED_TITLE_STRING: u32 = 0x1C00_1CF3;
const PRID_CACHED_TITLE_FROM_PAGE: u32 = 0x1C00_1D3C;
const PRID_IS_TITLE_TEXT: u32 = 0x0800_1CB4;
const PRID_OUTLINE_CHILD_LEVEL: u32 = 0x0C00_1C03;
const PRID_CREATION_TIMESTAMP: u32 = 0x1400_1D09;
const PRID_LAST_MODIFIED_TIME: u32 = 0x1400_1D7A;
const PRID_AUTHOR: u32 = 0x1C00_1D75;
const PRID_SECTION_DISPLAY_NAME: u32 = 0x1C00_349B;
const PRID_WZ_HYPERLINK_URL: u32 = 0x1C00_1E20;
const PRID_LIST_NODES: u32 = 0x2400_1C26;

/// Returns `true` when the filename has a `.one` or `.onepkg` extension (case-insensitive).
pub fn is_onenote_extension(filename: Option<&str>) -> bool {
    let Some(name) = filename else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".one") || lower.ends_with(".onepkg")
}

/// Returns `true` when either the filename or binary header identifies a `.one`/`.onepkg` file.
pub fn is_onenote_bytes(filename: Option<&str>, bytes: &[u8]) -> bool {
    if is_onestore_bytes(bytes) {
        return true;
    }
    if is_onenote_extension(filename) {
        return true;
    }
    is_cab_bytes(bytes) && filename.is_some_and(|n| n.to_ascii_lowercase().ends_with(".onepkg"))
}

/// Intercepts `.one` / `.onepkg` binary bytes before plain-text decoding.
/// Returns `None` for non-OneNote files, or `Some(Ok(markdown))` / `Some(Err(diagnostic))`.
pub fn try_extract_onenote(filename: Option<&str>, bytes: &[u8]) -> Option<Result<String, String>> {
    if !is_onenote_bytes(filename, bytes) {
        return None;
    }
    Some(extract_onenote_markdown(bytes, filename))
}

/// Extracts structured Markdown (YAML frontmatter + section/page headings, outlines, lists,
/// tables, and links) from a `.one` section or `.onepkg` Cabinet package.
const OLE2_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

pub fn extract_onenote_markdown(bytes: &[u8], filename: Option<&str>) -> Result<String, String> {
    if bytes.len() >= 8 && bytes[..8] == OLE2_MAGIC {
        return Err(
            "OneNote file is RMS/IRM encrypted (OLE2 container) and cannot be read without decryption"
                .to_string(),
        );
    }
    if is_cab_bytes(bytes) {
        return extract_onepkg_markdown(bytes, filename);
    }
    if is_onestore_bytes(bytes) {
        let store = parse_onestore(bytes)?;
        if store.objects.is_empty() && store.prop_set_errors > 0 {
            return Err(
                "OneNote section appears to be password-protected or encrypted (0 readable object sets)"
                    .to_string(),
            );
        }
        return Ok(render_section_markdown(&store, filename, false));
    }
    Err(
        "File does not have a valid OneNote (.one) or OneNote Package (.onepkg) binary header"
            .to_string(),
    )
}

fn extract_onepkg_markdown(bytes: &[u8], filename: Option<&str>) -> Result<String, String> {
    let entries = extract_cab_files(bytes)?;
    let mut sections: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in entries {
        let lower = entry.name.to_ascii_lowercase();
        if lower.ends_with(".one") && is_onestore_bytes(&entry.data) {
            sections.push((entry.name, entry.data));
        }
    }
    if sections.is_empty() {
        return Err("OneNote package (.onepkg) contains no readable .one sections".to_string());
    }
    compact_sort_by(&mut sections, |a, b| {
        a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase())
    });

    let source = base_filename(filename).unwrap_or("notebook.onepkg");
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str("format: onenote-package\n");
    out.push_str(&format!("source: {}\n", yaml_safe(source)));
    out.push_str(&format!("sections: {}\n", sections.len()));
    out.push_str("---\n\n");
    out.push_str(&format!("# {}\n\n", strip_ext(source)));

    for (idx, (sec_name, sec_bytes)) in sections.iter().enumerate() {
        if idx > 0 {
            out.push_str("\n---\n\n");
        }
        let sec_label = strip_ext(base_filename(Some(sec_name)).unwrap_or(sec_name));
        out.push_str(&format!("## Section: {sec_label}\n\n"));
        match parse_onestore(sec_bytes) {
            Ok(store) => {
                let body = render_section_markdown(&store, Some(sec_name), true);
                out.push_str(body.trim());
                out.push('\n');
            }
            Err(err) => {
                out.push_str(&format!(
                    "> [!WARNING]\n> Could not parse `{sec_name}`: {err}\n"
                ));
            }
        }
    }
    Ok(out)
}

fn render_section_markdown(store: &OneStore, filename: Option<&str>, embedded: bool) -> String {
    let meta = collect_section_meta(store, filename);
    let pages = collect_pages(store);
    let mut out = String::new();
    if !embedded {
        let fmt_label = if store.is_toc {
            "onenote-toc"
        } else {
            "onenote"
        };
        out.push_str(&format!("---\nformat: {fmt_label}\n"));
        if let Some(src) = base_filename(filename) {
            out.push_str(&format!("source: {}\n", yaml_safe(src)));
        }
        if !meta.section_name.is_empty() {
            out.push_str(&format!("section: {}\n", yaml_safe(&meta.section_name)));
        }
        out.push_str(&format!("pages: {}\n", pages.len()));
        if !meta.author.is_empty() {
            out.push_str(&format!("author: {}\n", yaml_safe(&meta.author)));
        }
        if let Some(ts) = meta.created {
            out.push_str(&format!("created: {}\n", format_time32(ts)));
        }
        if let Some(ts) = meta.modified {
            out.push_str(&format!("modified: {}\n", format_time32(ts)));
        }
        out.push_str("---\n\n");
    }

    let heading_prefix = if embedded { "###" } else { "#" };
    if pages.is_empty() {
        let fallback_lines = collect_orphan_text(store);
        if fallback_lines.is_empty() {
            out.push_str("> [!NOTE]\n> This OneNote section contains no readable text nodes.\n");
        } else {
            if !embedded && !meta.section_name.is_empty() {
                out.push_str(&format!("# {}\n\n", meta.section_name));
            }
            for line in fallback_lines {
                out.push_str(&line);
                out.push_str("\n\n");
            }
        }
        return out;
    }

    for (idx, page) in pages.iter().enumerate() {
        if idx > 0 {
            out.push_str("\n---\n\n");
        }
        let title = if page.title.is_empty() {
            format!("Untitled Page {}", idx + 1)
        } else {
            page.title.clone()
        };
        out.push_str(&format!("{heading_prefix} {title}\n\n"));
        if let Some(ts) = page.created {
            out.push_str(&format!("*Created: {}*\n\n", format_time32(ts)));
        }
        out.push_str(&page.body);
        if !page.body.ends_with('\n') && !page.body.is_empty() {
            out.push('\n');
        }
    }
    out
}

struct SectionMeta {
    section_name: String,
    author: String,
    created: Option<u32>,
    modified: Option<u32>,
}

struct RenderedPage {
    title: String,
    created: Option<u32>,
    body: String,
}

fn collect_section_meta(store: &OneStore, filename: Option<&str>) -> SectionMeta {
    let mut section_name = String::new();
    let mut author = String::new();
    let mut created = None;
    let mut modified = None;

    for obj in &store.objects {
        if (obj.jcid & 0x000F_FFFF == JCID_SECTION_META_DATA
            || obj.jcid & 0x000F_FFFF == JCID_SECTION_NODE)
            && section_name.is_empty()
        {
            if let Some(s) = prop_string(obj, PRID_SECTION_DISPLAY_NAME) {
                section_name = s;
            }
        }
        if author.is_empty() {
            if let Some(a) = prop_string(obj, PRID_AUTHOR) {
                author = a;
            }
        }
        if created.is_none() {
            created = prop_u32(obj, PRID_CREATION_TIMESTAMP);
        }
        if let Some(m) = prop_u32(obj, PRID_LAST_MODIFIED_TIME) {
            modified = Some(modified.map_or(m, |cur: u32| cur.max(m)));
        }
    }
    if section_name.is_empty() {
        if let Some(src) = base_filename(filename) {
            section_name = strip_ext(src).to_string();
        }
    }
    SectionMeta {
        section_name,
        author,
        created,
        modified,
    }
}

fn collect_pages(store: &OneStore) -> Vec<RenderedPage> {
    let mut page_oids: Vec<ExtGuid> = Vec::new();
    for root in &store.root_oids {
        collect_page_oids_from(store, *root, &mut page_oids, 0);
    }
    // Also pick up any PageNode not reached via root_oids
    for obj in &store.objects {
        if obj.jcid & 0x000F_FFFF == JCID_PAGE_NODE && !page_oids.contains(&obj.oid) {
            page_oids.push(obj.oid);
        }
    }

    let mut pages = Vec::new();
    for oid in page_oids {
        if let Some(page_obj) = store.find_object(&oid) {
            pages.push(render_page(store, page_obj));
        }
    }
    pages
}

fn collect_page_oids_from(store: &OneStore, oid: ExtGuid, out: &mut Vec<ExtGuid>, depth: usize) {
    if depth > 16 {
        return;
    }
    let Some(obj) = store.find_object(&oid) else {
        return;
    };
    if obj.jcid & 0x000F_FFFF == JCID_PAGE_NODE {
        if !out.contains(&oid) {
            out.push(oid);
        }
        return;
    }
    if matches!(
        obj.jcid,
        JCID_SECTION_NODE | JCID_PAGE_SERIES_NODE | JCID_PAGE_MANIFEST_NODE
    ) {
        for child in child_oids(obj) {
            collect_page_oids_from(store, child, out, depth + 1);
        }
    }
}

fn render_page(store: &OneStore, page_obj: &StoreObject) -> RenderedPage {
    let mut title = prop_string(page_obj, PRID_CACHED_TITLE_STRING)
        .or_else(|| prop_string(page_obj, PRID_CACHED_TITLE_FROM_PAGE))
        .unwrap_or_default();
    let created = prop_u32(page_obj, PRID_CREATION_TIMESTAMP);
    let mut body = String::new();
    let mut visited: Vec<ExtGuid> = Vec::new();

    for child_oid in child_oids(page_obj) {
        let Some(child) = store.find_object(&child_oid) else {
            continue;
        };
        if child.jcid & 0x000F_FFFF == JCID_TITLE_NODE {
            let t = extract_subtree_text(store, child, 0);
            if !t.is_empty() {
                title = t;
            }
        } else {
            render_block_node(store, child, 0, &mut title, &mut body, &mut visited, 0);
        }
    }
    if title.is_empty() {
        for obj in &store.objects {
            if obj.jcid & 0x000F_FFFF == JCID_PAGE_META_DATA {
                if let Some(t) = prop_string(obj, PRID_CACHED_TITLE_STRING)
                    .or_else(|| prop_string(obj, PRID_CACHED_TITLE_FROM_PAGE))
                {
                    title = t;
                    break;
                }
            }
        }
    }
    RenderedPage {
        title: title.trim().to_string(),
        created,
        body,
    }
}

fn render_block_node(
    store: &OneStore,
    obj: &StoreObject,
    indent: usize,
    title_slot: &mut String,
    out: &mut String,
    visited: &mut Vec<ExtGuid>,
    depth: usize,
) {
    if depth > 24 || visited.contains(&obj.oid) {
        return;
    }
    visited.push(obj.oid);

    match obj.jcid & 0x000F_FFFF {
        JCID_OUTLINE_NODE | JCID_OUTLINE_GROUP => {
            for c in child_oids(obj) {
                if let Some(ch) = store.find_object(&c) {
                    render_block_node(store, ch, indent, title_slot, out, visited, depth + 1);
                }
            }
        }
        JCID_OUTLINE_ELEMENT_NODE => {
            let level = prop_u8(obj, PRID_OUTLINE_CHILD_LEVEL)
                .map_or(indent, |l| indent.max(usize::from(l)));
            let is_list = has_list_marker(store, obj);
            let mut direct_text = Vec::new();
            let mut nested_children = Vec::new();

            for c in child_oids(obj) {
                if let Some(ch) = store.find_object(&c) {
                    if ch.jcid & 0x000F_FFFF == JCID_RICH_TEXT_OE_NODE {
                        if prop_bool(ch, PRID_IS_TITLE_TEXT) && title_slot.is_empty() {
                            *title_slot = extract_rich_text(ch);
                        } else {
                            let t = extract_rich_text(ch);
                            if !t.is_empty() {
                                direct_text.push(t);
                            }
                        }
                    } else if ch.jcid != JCID_NUMBER_LIST_NODE {
                        nested_children.push(ch);
                    }
                }
            }

            for text in direct_text {
                if is_list || level > 0 {
                    let spaces = "  ".repeat(level.min(6));
                    let marker = if is_numbered_list(store, obj) {
                        "1."
                    } else {
                        "-"
                    };
                    out.push_str(&format!("{spaces}{marker} {text}\n"));
                } else {
                    out.push_str(&text);
                    out.push_str("\n\n");
                }
            }
            for ch in nested_children {
                render_block_node(store, ch, level + 1, title_slot, out, visited, depth + 1);
            }
        }
        JCID_RICH_TEXT_OE_NODE => {
            let text = extract_rich_text(obj);
            if !text.is_empty() {
                if prop_bool(obj, PRID_IS_TITLE_TEXT) && title_slot.is_empty() {
                    *title_slot = text;
                } else {
                    out.push_str(&text);
                    out.push_str("\n\n");
                }
            }
        }
        JCID_TABLE_NODE => {
            render_table(store, obj, out);
        }
        JCID_IMAGE_NODE => {
            out.push_str("*[Embedded image]*\n\n");
        }
        JCID_EMBEDDED_FILE_NODE => {
            out.push_str("*[Embedded file attachment]*\n\n");
        }
        _ => {
            for c in child_oids(obj) {
                if let Some(ch) = store.find_object(&c) {
                    render_block_node(store, ch, indent, title_slot, out, visited, depth + 1);
                }
            }
        }
    }
}

fn render_table(store: &OneStore, table_obj: &StoreObject, out: &mut String) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for row_oid in child_oids(table_obj) {
        let Some(row_obj) = store.find_object(&row_oid) else {
            continue;
        };
        if row_obj.jcid != JCID_TABLE_ROW_NODE {
            continue;
        }
        let mut cells = Vec::new();
        for cell_oid in child_oids(row_obj) {
            let Some(cell_obj) = store.find_object(&cell_oid) else {
                continue;
            };
            if cell_obj.jcid & 0x000F_FFFF == JCID_TABLE_CELL_NODE {
                let txt = extract_subtree_text(store, cell_obj, 0)
                    .replace('|', "\\|")
                    .replace('\n', " ");
                cells.push(txt);
            }
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    if rows.is_empty() {
        return;
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    if !out.ends_with("\n\n") && !out.is_empty() {
        out.push('\n');
    }
    for (r_idx, row) in rows.iter().enumerate() {
        out.push('|');
        for c_idx in 0..cols {
            let val = row.get(c_idx).map(String::as_str).unwrap_or("");
            out.push_str(&format!(" {val} |"));
        }
        out.push('\n');
        if r_idx == 0 {
            out.push('|');
            for _ in 0..cols {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out.push('\n');
}

fn extract_subtree_text(store: &OneStore, obj: &StoreObject, depth: usize) -> String {
    if depth > 12 {
        return String::new();
    }
    if obj.jcid & 0x000F_FFFF == JCID_RICH_TEXT_OE_NODE {
        return extract_rich_text(obj);
    }
    let mut parts = Vec::new();
    for c in child_oids(obj) {
        if let Some(ch) = store.find_object(&c) {
            let s = extract_subtree_text(store, ch, depth + 1);
            if !s.is_empty() {
                parts.push(s);
            }
        }
    }
    parts.join(" ")
}

fn collect_orphan_text(store: &OneStore) -> Vec<String> {
    let mut lines = Vec::new();
    for obj in &store.objects {
        if obj.jcid & 0x000F_FFFF == JCID_RICH_TEXT_OE_NODE {
            let t = extract_rich_text(obj);
            if !t.is_empty() {
                lines.push(t);
            }
        }
    }
    lines
}

fn extract_rich_text(obj: &StoreObject) -> String {
    let raw = prop_string(obj, PRID_RICH_EDIT_TEXT_UNICODE)
        .or_else(|| prop_extended_ascii(obj, PRID_TEXT_EXTENDED_ASCII))
        .unwrap_or_default();
    let cleaned = sanitize_onenote_text(&raw);
    if cleaned.is_empty() {
        return String::new();
    }
    if let Some(url) = prop_string(obj, PRID_WZ_HYPERLINK_URL) {
        let u = sanitize_onenote_text(&url);
        if !u.is_empty() && !cleaned.contains(&u) {
            return format!("[{cleaned}]({u})");
        }
    }
    cleaned
}

fn has_list_marker(store: &OneStore, obj: &StoreObject) -> bool {
    obj.props.iter().any(|p| {
        p.prid == PRID_LIST_NODES && matches!(&p.val, PropVal::ObjIds(ids) if !ids.is_empty())
    }) || child_oids(obj).iter().any(|id| {
        store
            .find_object(id)
            .is_some_and(|o| o.jcid & 0x000F_FFFF == JCID_NUMBER_LIST_NODE)
    })
}

fn is_numbered_list(store: &OneStore, obj: &StoreObject) -> bool {
    obj.props.iter().any(|p| {
        p.prid == PRID_LIST_NODES
            && matches!(&p.val, PropVal::ObjIds(ids) if ids.iter().any(|id| {
                store.find_object(id).is_some_and(|o| o.jcid & 0x000F_FFFF == JCID_NUMBER_LIST_NODE)
            }))
    }) || child_oids(obj).iter().any(|id| {
        store
            .find_object(id)
            .is_some_and(|o| o.jcid & 0x000F_FFFF == JCID_NUMBER_LIST_NODE)
    })
}

fn base_filename(path: Option<&str>) -> Option<&str> {
    path.map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p))
}

fn strip_ext(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn yaml_safe(s: &str) -> String {
    s.replace(['\n', '\r', ':'], " ").trim().to_string()
}
