//! Low-level PDF 1.4 object serializer, image XObject encoder, xref writer, and string-escaping
//! helpers for `reader_pdf`.

use crate::core::image_codec::DecodedImage;
use crate::core::mermaid_svg::{arrow_head_points, MermaidScene};
use crate::core::reader_math_visual::MathScene;

pub(crate) struct Bookmark {
    pub(crate) title: String,
    pub(crate) page_idx: usize,
    pub(crate) y_pt: i32,
}

pub(crate) struct PdfImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: Vec<u8>,
    pub(crate) rle: bool,
}

/// Composites an RGBA image over white and encodes it with PDF 1.4 `/RunLengthDecode` when
/// compression shrinks the payload, otherwise keeping raw 24-bit `/DeviceRGB` bytes.
#[inline(never)]
pub(crate) fn encode_pdf_image(img: &DecodedImage) -> PdfImage {
    let pixel_count = (img.width as usize).saturating_mul(img.height as usize);
    let mut rgb = Vec::with_capacity(pixel_count.saturating_mul(3));
    for px in img.rgba.as_chunks::<4>().0.iter().take(pixel_count) {
        let a = u16::from(px[3]);
        let inv = 255u16.saturating_sub(a);
        rgb.push(((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8);
        rgb.push(((u16::from(px[1]) * a + 255 * inv + 127) / 255) as u8);
        rgb.push(((u16::from(px[2]) * a + 255 * inv + 127) / 255) as u8);
    }
    let rle_data = rle_encode_pdf(&rgb);
    if rle_data.len() < rgb.len() {
        PdfImage {
            width: img.width,
            height: img.height,
            data: rle_data,
            rle: true,
        }
    } else {
        PdfImage {
            width: img.width,
            height: img.height,
            data: rgb,
            rle: false,
        }
    }
}

fn rle_encode_pdf(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() / 2 + 16);
    let mut i = 0usize;
    while i < src.len() {
        let b = src[i];
        let mut run = 1usize;
        while i + run < src.len() && run < 128 && src[i + run] == b {
            run += 1;
        }
        if run >= 3 {
            out.push((257 - run) as u8);
            out.push(b);
            i += run;
            continue;
        }
        let lit_start = i;
        let mut lit = 0usize;
        while i < src.len() && lit < 128 {
            if i + 2 < src.len() && src[i] == src[i + 1] && src[i] == src[i + 2] {
                break;
            }
            i += 1;
            lit += 1;
        }
        if lit > 0 {
            out.push((lit - 1) as u8);
            out.extend_from_slice(&src[lit_start..lit_start + lit]);
        }
    }
    out.push(128);
    out
}

fn push_obj_raw(
    out: &mut Vec<u8>,
    offs: &mut Vec<usize>,
    id: usize,
    header: &[u8],
    stream: Option<&[u8]>,
) {
    offs.push(out.len());
    let mut id_s = String::with_capacity(12);
    push_usize(&mut id_s, id);
    out.extend_from_slice(id_s.as_bytes());
    out.extend_from_slice(b" 0 obj\n");
    out.extend_from_slice(header);
    if let Some(bytes) = stream {
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\nendstream");
    }
    out.extend_from_slice(b"\nendobj\n");
}

fn push_ref(out: &mut String, prefix: &str, id: usize) {
    out.push_str(prefix);
    push_usize(out, id);
    out.push_str(" 0 R");
}

fn push_kv_usize(out: &mut String, prefix: &str, val: usize) {
    out.push_str(prefix);
    push_usize(out, val);
}

#[inline(never)]
pub(crate) fn serialize_pdf(
    pages: &[String],
    outlines: &[Bookmark],
    images: &[PdfImage],
    title: &str,
) -> Vec<u8> {
    let page_count = pages.len();
    let first_page_obj = 8usize;
    let outlines_root = first_page_obj + page_count * 2;
    let first_img_obj = if outlines.is_empty() {
        outlines_root
    } else {
        outlines_root + 1 + outlines.len()
    };
    let mut out = Vec::with_capacity(4096 + page_count * 1024);
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = Vec::new();

    let mut buf = String::with_capacity(256);

    buf.push_str("<< /Type /Catalog /Pages 2 0 R");
    if !outlines.is_empty() {
        push_ref(&mut buf, " /Outlines ", outlines_root);
    }
    buf.push_str(" >>");
    push_obj_raw(&mut out, &mut offsets, 1, buf.as_bytes(), None);

    buf.clear();
    buf.push_str("<< /Type /Pages /Kids [");
    for i in 0..page_count {
        push_ref(
            &mut buf,
            if i > 0 { " " } else { "" },
            first_page_obj + i * 2,
        );
    }
    push_kv_usize(&mut buf, "] /Count ", page_count);
    buf.push_str(" >>");
    push_obj_raw(&mut out, &mut offsets, 2, buf.as_bytes(), None);

    for (idx, name) in [
        (3, "Helvetica"),
        (4, "Helvetica-Bold"),
        (5, "Helvetica-Oblique"),
        (6, "Courier"),
    ] {
        buf.clear();
        buf.push_str("<< /Type /Font /Subtype /Type1 /BaseFont /");
        buf.push_str(name);
        buf.push_str(" /Encoding /WinAnsiEncoding >>");
        push_obj_raw(&mut out, &mut offsets, idx, buf.as_bytes(), None);
    }

    buf.clear();
    buf.push_str("<< /Title (");
    push_pdf_escaped(&mut buf, title);
    buf.push_str(") /Creator (NoteZero) /Producer (NoteZero Pure-Rust PDF 1.4) >>");
    push_obj_raw(&mut out, &mut offsets, 7, buf.as_bytes(), None);

    let mut xobj_res = String::new();
    if !images.is_empty() {
        xobj_res.push_str(" /XObject <<");
        for idx in 0..images.len() {
            push_kv_usize(&mut xobj_res, " /Im", idx + 1);
            push_ref(&mut xobj_res, " ", first_img_obj + idx);
        }
        xobj_res.push_str(" >>");
    }

    for (i, stream) in pages.iter().enumerate() {
        let pid = first_page_obj + i * 2;
        buf.clear();
        buf.push_str(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R >>",
        );
        buf.push_str(&xobj_res);
        push_ref(&mut buf, " >> /Contents ", pid + 1);
        buf.push_str(" >>");
        push_obj_raw(&mut out, &mut offsets, pid, buf.as_bytes(), None);

        buf.clear();
        push_kv_usize(&mut buf, "<< /Length ", stream.len());
        buf.push_str(" >>");
        push_obj_raw(
            &mut out,
            &mut offsets,
            pid + 1,
            buf.as_bytes(),
            Some(stream.as_bytes()),
        );
    }

    if !outlines.is_empty() {
        let first_item = outlines_root + 1;
        buf.clear();
        buf.push_str("<< /Type /Outlines");
        push_ref(&mut buf, " /First ", first_item);
        push_ref(&mut buf, " /Last ", outlines_root + outlines.len());
        push_kv_usize(&mut buf, " /Count ", outlines.len());
        buf.push_str(" >>");
        push_obj_raw(&mut out, &mut offsets, outlines_root, buf.as_bytes(), None);

        for (i, bm) in outlines.iter().enumerate() {
            let id = first_item + i;
            let pobj = first_page_obj + bm.page_idx.min(page_count.saturating_sub(1)) * 2;
            buf.clear();
            buf.push_str("<< /Title (");
            push_pdf_escaped(&mut buf, &bm.title);
            push_ref(&mut buf, ") /Parent ", outlines_root);
            if i > 0 {
                push_ref(&mut buf, " /Prev ", id - 1);
            }
            if i + 1 < outlines.len() {
                push_ref(&mut buf, " /Next ", id + 1);
            }
            push_ref(&mut buf, " /Dest [", pobj);
            buf.push_str(" /XYZ");
            push_nums(&mut buf, &[54, bm.y_pt], " null] >>");
            push_obj_raw(&mut out, &mut offsets, id, buf.as_bytes(), None);
        }
    }

    for (idx, img) in images.iter().enumerate() {
        let id = first_img_obj + idx;
        buf.clear();
        buf.push_str("<< /Type /XObject /Subtype /Image");
        push_kv_usize(&mut buf, " /Width ", img.width as usize);
        push_kv_usize(&mut buf, " /Height ", img.height as usize);
        buf.push_str(" /ColorSpace /DeviceRGB /BitsPerComponent 8");
        if img.rle {
            buf.push_str(" /Filter /RunLengthDecode");
        }
        push_kv_usize(&mut buf, " /Length ", img.data.len());
        buf.push_str(" >>");
        push_obj_raw(&mut out, &mut offsets, id, buf.as_bytes(), Some(&img.data));
    }

    let xref_offset = out.len();
    let total_objs = offsets.len() + 1;
    buf.clear();
    push_kv_usize(&mut buf, "xref\n0 ", total_objs);
    buf.push_str("\n0000000000 65535 f \n");
    for off in &offsets {
        push_zero_padded_10(&mut buf, *off);
        buf.push_str(" 00000 n \n");
    }
    push_kv_usize(&mut buf, "trailer\n<< /Size ", total_objs);
    push_kv_usize(
        &mut buf,
        " /Root 1 0 R /Info 7 0 R >>\nstartxref\n",
        xref_offset,
    );
    buf.push_str("\n%%EOF\n");
    out.extend_from_slice(buf.as_bytes());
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

pub(crate) fn wrap_text(text: &str, max_chars: usize) -> Vec<String> {
    let limit = max_chars.max(4);
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        let mut cur_len = 0usize;
        for word in para.split_whitespace() {
            let wlen = word.chars().count();
            if cur_len > 0 && cur_len + 1 + wlen > limit {
                lines.push(std::mem::take(&mut cur));
                cur_len = 0;
            }
            if wlen > limit {
                if !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                    cur_len = 0;
                }
                let mut chunk = String::new();
                let mut clen = 0;
                for ch in word.chars() {
                    chunk.push(ch);
                    clen += 1;
                    if clen >= limit {
                        lines.push(std::mem::take(&mut chunk));
                        clen = 0;
                    }
                }
                if !chunk.is_empty() {
                    cur = chunk;
                    cur_len = clen;
                }
            } else {
                if cur_len > 0 {
                    cur.push(' ');
                    cur_len += 1;
                }
                cur.push_str(word);
                cur_len += wlen;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

pub(crate) fn push_nums(out: &mut String, nums: &[i32], suffix: &str) {
    for &n in nums {
        out.push(' ');
        push_i32(out, n);
    }
    out.push_str(suffix);
}

#[inline(never)]
pub(crate) fn push_rect_op(
    out: &mut String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    gray: &str,
    stroke_w: Option<&str>,
) {
    out.push_str(gray);
    if let Some(sw) = stroke_w {
        out.push_str(" G ");
        out.push_str(sw);
        out.push_str(" w");
        push_nums(out, &[x, y, w, h], " re S\n");
    } else {
        out.push_str(" g");
        push_nums(out, &[x, y, w, h], " re f\n");
    }
}

#[inline(never)]
pub(crate) fn push_seg(
    out: &mut String,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    width: &str,
    gray: &str,
) {
    out.push_str(gray);
    out.push_str(" G ");
    out.push_str(width);
    out.push_str(" w");
    push_nums(out, &[x1, y1], " m");
    push_nums(out, &[x2, y2], " l S\n");
}

#[inline(never)]
pub(crate) fn push_vec_text(
    out: &mut String,
    x: i32,
    y: i32,
    font_tag: &str,
    size: i32,
    gray: &str,
    text: &str,
) {
    out.push_str(gray);
    out.push_str(" g BT ");
    out.push_str(font_tag);
    push_nums(out, &[size], " Tf");
    push_nums(out, &[x, y], " Td (");
    push_pdf_escaped(out, text);
    out.push_str(") Tj ET\n");
}

#[inline(never)]
pub(crate) fn push_mermaid_vector_ops(
    out: &mut String,
    scene: &MermaidScene,
    x: i32,
    top_y: i32,
    dw: i32,
    dh: i32,
) {
    let (sw, sh, bot_y) = (scene.width as i32, scene.height as i32, top_y - dh);
    push_rect_op(out, x, bot_y, dw, dh, "0.97", None);
    push_rect_op(out, x, bot_y, dw, dh, "0.84", Some("0.7"));
    for ar in &scene.arrows {
        let (x1, y1) = (x + (ar.x1 * dw) / sw, top_y - (ar.y1 * dh) / sh);
        let (x2, y2) = (x + (ar.x2 * dw) / sw, top_y - (ar.y2 * dh) / sh);
        if ar.dashed {
            out.push_str("[3 2] 0 d ");
        }
        push_seg(out, x1, y1, x2, y2, "0.9", "0.35");
        if ar.dashed {
            out.push_str("[] 0 d ");
        } else {
            let pts = arrow_head_points(ar.x1, ar.y1, ar.x2, ar.y2);
            out.push_str("0.35 g");
            for (k, &(px, py)) in pts.iter().enumerate() {
                let op = match k {
                    0 => " m",
                    1 => " l",
                    _ => " l f\n",
                };
                push_nums(out, &[x + (px * dw) / sw, top_y - (py * dh) / sh], op);
            }
        }
        if let Some(lbl) = &ar.label {
            push_vec_text(out, (x1 + x2) / 2, (y1 + y2) / 2 + 2, "/F1", 7, "0.3", lbl);
        }
    }
    for bx in &scene.boxes {
        let rx = x + (bx.x * dw) / sw;
        let rw = ((bx.w * dw) / sw).max(6);
        let rh = ((bx.h * dh) / sh).max(8);
        let ry = top_y - ((bx.y + bx.h) * dh) / sh;
        push_rect_op(
            out,
            rx,
            ry,
            rw,
            rh,
            if bx.accent { "0.92" } else { "1.0" },
            None,
        );
        push_rect_op(out, rx, ry, rw, rh, "0.35", Some("0.8"));
        let label = truncate_chars(&bx.label, ((rw / 5).max(3)) as usize);
        push_vec_text(
            out,
            rx + 4,
            ry + (rh - 7).max(2) / 2,
            "/F2",
            8,
            "0.12",
            &label,
        );
    }
}

#[inline(never)]
pub(crate) fn push_math_vector_ops(
    out: &mut String,
    scene: &MathScene,
    src: &str,
    x: i32,
    top_y: i32,
    dw: i32,
    dh: i32,
) {
    let (sw, sh, bot_y) = (scene.width as i32, scene.height as i32, top_y - dh);
    push_rect_op(out, x, bot_y, dw, dh, "0.97", None);
    push_rect_op(out, x, bot_y, dw, dh, "0.86", Some("0.6"));
    for seg in &scene.segs {
        push_seg(
            out,
            x + (seg.x1 * dw) / sw,
            top_y - (seg.y1 * dh) / sh,
            x + (seg.x2 * dw) / sw,
            top_y - (seg.y2 * dh) / sh,
            "0.9",
            "0.15",
        );
    }
    for run in &scene.runs {
        let sz = if run.small { 8 } else { 11 };
        push_vec_text(
            out,
            x + (run.x * dw) / sw,
            top_y - ((run.y + sz) * dh) / sh,
            "/F3",
            sz,
            "0.10",
            &run.text,
        );
    }
    out.push_str("BT 3 Tr /F1 8 Tf");
    push_nums(out, &[x, bot_y], " Td (");
    push_pdf_escaped(out, src);
    out.push_str(") Tj 0 Tr ET\n");
}
