//! Low-level PDF 1.4 object serializer, xref writer, and string-escaping helpers for `reader_pdf`.

pub(crate) struct Bookmark {
    pub(crate) title: String,
    pub(crate) page_idx: usize,
    pub(crate) y_pt: i32,
}

#[inline(never)]
pub(crate) fn serialize_pdf(pages: &[String], outlines: &[Bookmark], title: &str) -> Vec<u8> {
    let page_count = pages.len();
    let first_page_obj = 8usize;
    let outlines_root = first_page_obj + page_count * 2;
    let mut out = Vec::with_capacity(4096 + page_count * 1024);
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = Vec::new();

    let push_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, id: usize, body: &str| {
        offs.push(buf.len());
        let mut hdr = String::new();
        push_usize(&mut hdr, id);
        hdr.push_str(" 0 obj\n");
        buf.extend_from_slice(hdr.as_bytes());
        buf.extend_from_slice(body.as_bytes());
        buf.extend_from_slice(b"\nendobj\n");
    };

    let mut catalog = String::from("<< /Type /Catalog /Pages 2 0 R");
    if !outlines.is_empty() {
        catalog.push_str(" /Outlines ");
        push_usize(&mut catalog, outlines_root);
        catalog.push_str(" 0 R");
    }
    catalog.push_str(" >>");
    push_obj(&mut out, &mut offsets, 1, &catalog);

    let mut kids = String::from("<< /Type /Pages /Kids [");
    for i in 0..page_count {
        if i > 0 {
            kids.push(' ');
        }
        push_usize(&mut kids, first_page_obj + i * 2);
        kids.push_str(" 0 R");
    }
    kids.push_str("] /Count ");
    push_usize(&mut kids, page_count);
    kids.push_str(" >>");
    push_obj(&mut out, &mut offsets, 2, &kids);

    for (idx, name) in [
        (3, "Helvetica"),
        (4, "Helvetica-Bold"),
        (5, "Helvetica-Oblique"),
        (6, "Courier"),
    ] {
        let mut f = String::from("<< /Type /Font /Subtype /Type1 /BaseFont /");
        f.push_str(name);
        f.push_str(" /Encoding /WinAnsiEncoding >>");
        push_obj(&mut out, &mut offsets, idx, &f);
    }

    let mut info = String::from("<< /Title (");
    push_pdf_escaped(&mut info, title);
    info.push_str(") /Creator (NoteZero) /Producer (NoteZero Pure-Rust PDF 1.4) >>");
    push_obj(&mut out, &mut offsets, 7, &info);

    for (i, stream) in pages.iter().enumerate() {
        let pid = first_page_obj + i * 2;
        let mut page = String::from("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R >> >> /Contents ");
        push_usize(&mut page, pid + 1);
        page.push_str(" 0 R >>");
        push_obj(&mut out, &mut offsets, pid, &page);

        let mut content = String::from("<< /Length ");
        push_usize(&mut content, stream.len());
        content.push_str(" >>\nstream\n");
        content.push_str(stream);
        content.push_str("endstream");
        push_obj(&mut out, &mut offsets, pid + 1, &content);
    }

    if !outlines.is_empty() {
        let first_item = outlines_root + 1;
        let mut root = String::from("<< /Type /Outlines /First ");
        push_usize(&mut root, first_item);
        root.push_str(" 0 R /Last ");
        push_usize(&mut root, outlines_root + outlines.len());
        root.push_str(" 0 R /Count ");
        push_usize(&mut root, outlines.len());
        root.push_str(" >>");
        push_obj(&mut out, &mut offsets, outlines_root, &root);

        for (i, bm) in outlines.iter().enumerate() {
            let id = first_item + i;
            let pobj = first_page_obj + bm.page_idx.min(page_count.saturating_sub(1)) * 2;
            let mut item = String::from("<< /Title (");
            push_pdf_escaped(&mut item, &bm.title);
            item.push_str(") /Parent ");
            push_usize(&mut item, outlines_root);
            item.push_str(" 0 R");
            if i > 0 {
                item.push_str(" /Prev ");
                push_usize(&mut item, id - 1);
                item.push_str(" 0 R");
            }
            if i + 1 < outlines.len() {
                item.push_str(" /Next ");
                push_usize(&mut item, id + 1);
                item.push_str(" 0 R");
            }
            item.push_str(" /Dest [");
            push_usize(&mut item, pobj);
            item.push_str(" 0 R /XYZ 54 ");
            push_i32(&mut item, bm.y_pt);
            item.push_str(" null] >>");
            push_obj(&mut out, &mut offsets, id, &item);
        }
    }

    let xref_offset = out.len();
    let total_objs = offsets.len() + 1;
    let mut xref = String::from("xref\n0 ");
    push_usize(&mut xref, total_objs);
    xref.push_str("\n0000000000 65535 f \n");
    for off in &offsets {
        push_zero_padded_10(&mut xref, *off);
        xref.push_str(" 00000 n \n");
    }
    xref.push_str("trailer\n<< /Size ");
    push_usize(&mut xref, total_objs);
    xref.push_str(" /Root 1 0 R /Info 7 0 R >>\nstartxref\n");
    push_usize(&mut xref, xref_offset);
    xref.push_str("\n%%EOF\n");
    out.extend_from_slice(xref.as_bytes());
    out
}

pub(crate) fn push_pdf_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\r' | '\n' | '\t' => out.push(' '),
            ' '..='~' => out.push(ch),
            '—' | '–' | '−' => out.push_str("--"),
            '“' | '”' => out.push('"'),
            '‘' | '’' => out.push('\''),
            '•' => out.push('*'),
            '…' => out.push_str("..."),
            '≤' => out.push_str("<="),
            '≥' => out.push_str(">="),
            '≠' => out.push_str("!="),
            '±' => out.push_str("+/-"),
            '×' => out.push('x'),
            '÷' => out.push('/'),
            '→' => out.push_str("->"),
            '←' => out.push_str("<-"),
            _ if matches!(ch as u32, 0..=0x1F | 0x7F..=0x9F) => {}
            _ => out.push('?'),
        }
    }
}

pub(crate) fn push_i32(out: &mut String, n: i32) {
    if n < 0 {
        out.push('-');
        push_usize(out, n.unsigned_abs() as usize);
    } else {
        push_usize(out, n as usize);
    }
}

pub(crate) fn push_usize(out: &mut String, mut n: usize) {
    if n == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = 0;
    while n > 0 {
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        i += 1;
    }
    while i > 0 {
        i -= 1;
        out.push(buf[i] as char);
    }
}

fn push_zero_padded_10(out: &mut String, mut n: usize) {
    let mut buf = [b'0'; 10];
    let mut i = 10;
    while i > 0 && n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    for b in buf {
        out.push(b as char);
    }
}
