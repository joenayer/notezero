//! Regression tests for #98 Slice 6: Native Pure-Rust Visual LaTeX Display Math
//! (stacked fractions, radicals, matrices, scripts, MathML HTML export, and 2D RGBA raster).

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::mermaid_raster::render_math_rgba;
use notezero::core::reader::{
    document_plain_text, export_html, format_cf_html, parse_markdown, DocBlock,
};
use notezero::core::reader_math_visual::{layout_math_scene, render_mathml};

#[test]
fn math_visual_stacked_fraction_layout_and_mathml() {
    let latex = r"\frac{x + 1}{y^2}";
    let scene = layout_math_scene(latex);
    assert!(scene.width >= 60 && scene.width <= 960);
    assert!(scene.height >= 36 && scene.height <= 480);

    // Must contain a horizontal fraction bar segment.
    let bar = scene
        .segs
        .iter()
        .find(|s| s.y1 == s.y2 && (s.x2 - s.x1).abs() >= 12)
        .expect("fraction bar segment missing");
    // Numerator run sits above bar; denominator run sits below bar.
    assert!(
        scene.runs.iter().any(|r| r.y < bar.y1),
        "numerator should be above fraction bar: {scene:?}"
    );
    assert!(
        scene.runs.iter().any(|r| r.y > bar.y1),
        "denominator should be below fraction bar: {scene:?}"
    );

    let mml = render_mathml(latex);
    assert!(mml.starts_with("<math display=\"block\""));
    assert!(mml.contains("<mfrac>"), "mml={mml}");
    assert!(mml.contains("<msup>"), "mml={mml}");
    assert!(mml.ends_with("</math>"));
}

#[test]
fn math_visual_radical_and_nth_root() {
    let sq = r"\sqrt{x^2 + y^2}";
    let scene = layout_math_scene(sq);
    // Radical draws at least 3 segments (tick, rise, vinculum).
    assert!(scene.segs.len() >= 3, "segs={:?}", scene.segs);
    let mml_sq = render_mathml(sq);
    assert!(mml_sq.contains("<msqrt>"), "mml={mml_sq}");

    let cube = r"\sqrt[3]{a + b}";
    let scene_cube = layout_math_scene(cube);
    assert!(scene_cube.runs.iter().any(|r| r.text == "3" && r.small));
    let mml_cube = render_mathml(cube);
    assert!(mml_cube.contains("<mroot>"), "mml={mml_cube}");
}

#[test]
fn math_visual_matrix_rows_columns_and_fences() {
    let mat = r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}";
    let scene = layout_math_scene(mat);
    // Left and right bracket/paren fence segments.
    assert!(scene.segs.len() >= 4, "matrix fences missing: {scene:?}");
    let ys: Vec<i32> = scene
        .runs
        .iter()
        .filter(|r| matches!(r.text.as_str(), "a" | "b" | "c" | "d"))
        .map(|r| r.y)
        .collect();
    assert_eq!(ys.len(), 4, "runs={:?}", scene.runs);
    assert_eq!(ys[0], ys[1], "row 1 cells should share y");
    assert_eq!(ys[2], ys[3], "row 2 cells should share y");
    assert!(ys[2] > ys[0], "row 2 should sit below row 1");

    let mml = render_mathml(mat);
    assert!(mml.contains("<mtable>"), "mml={mml}");
    assert!(mml.contains("<mtr>"), "mml={mml}");
    assert!(mml.contains("<mtd>"), "mml={mml}");
    assert!(mml.contains("<mo>(</mo>"), "mml={mml}");
    assert!(mml.contains("<mo>)</mo>"), "mml={mml}");
}

#[test]
fn math_visual_markdown_block_plain_text_and_html_export() {
    let md =
        "# Quadratic\n\n$$\nx = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\n$$\n\nInline $E = mc^2$.\n";
    let doc = parse_markdown(md);
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, DocBlock::MathBlock { .. })),
        "expected DocBlock::MathBlock in {doc:?}"
    );
    let plain = document_plain_text(&doc);
    assert!(plain.contains("±"), "plain={plain}");
    assert!(plain.contains("E = mc²"), "plain={plain}");

    let html = export_html(&doc, "Quadratic", true);
    assert!(html.contains("<math display=\"block\""), "html={html}");
    assert!(html.contains("<mfrac>"), "html={html}");
    assert!(html.contains("<msqrt>"), "html={html}");

    let cf = format_cf_html(&doc, false);
    assert!(cf.contains("<math display=\"block\""), "cf={cf}");
    assert!(cf.contains("<mfrac>"), "cf={cf}");

    let sub_mml = render_mathml(r"x_i + y_0^2");
    assert!(sub_mml.contains("<msub>"), "sub_mml={sub_mml}");
    assert!(sub_mml.contains("<msubsup>"), "sub_mml={sub_mml}");
}

#[test]
fn math_visual_xss_escaping_and_dos_bounds() {
    let xss = r"<script>alert(1)</script> + \frac{<b>x</b>}{y}";
    let mml = render_mathml(xss);
    assert!(!mml.contains("<script>"), "raw script tag leaked: {mml}");
    assert!(!mml.contains("<b>"), "raw html tag leaked: {mml}");
    assert!(mml.contains("&lt;"), "expected escaped < in {mml}");

    let deep = format!("{}{}{}", r"\frac{".repeat(300), "x", "}{1}".repeat(300));
    let scene = layout_math_scene(&deep);
    assert!(scene.width <= 960 && scene.height <= 480);
    assert!(!render_mathml(&deep).is_empty());

    let big_mat = format!(
        r"\begin{{bmatrix}}{}\end{{bmatrix}}",
        (0..40)
            .map(|_| "1 & 2 & 3 & 4 & 5 & 6 & 7 & 8 & 9 & 10")
            .collect::<Vec<_>>()
            .join(r" \\ ")
    );
    let mat_scene = layout_math_scene(&big_mat);
    assert!(mat_scene.width <= 960 && mat_scene.height <= 480);
}

#[test]
fn math_visual_rgba_raster_is_bounded_and_non_blank() {
    let scene = layout_math_scene(r"\frac{\alpha + \beta}{\sqrt{2}}");
    let pal = SemanticPalette::dark_mica();
    let img = render_math_rgba(&scene, &pal);
    assert_eq!(
        img.rgba.len(),
        (img.width as usize) * (img.height as usize) * 4
    );
    assert!(img.width >= 60 && img.width <= 960);
    assert!(img.height >= 36 && img.height <= 480);
    let bg = [pal.code_bg.r, pal.code_bg.g, pal.code_bg.b, 255];
    let non_bg = img
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| **px != bg)
        .count();
    assert!(non_bg > 20, "rasterized math image appears blank");
}

#[test]
fn math_visual_rgba_raster_renders_distinct_math_operator_glyphs() {
    let pal = SemanticPalette::light_mica();
    let plus = render_math_rgba(&layout_math_scene("+"), &pal);
    let eq = render_math_rgba(&layout_math_scene("="), &pal);
    let unknown = render_math_rgba(&layout_math_scene("\u{2603}"), &pal);
    assert_ne!(
        plus.rgba, unknown.rgba,
        "'+' must render as a real glyph, not the fallback tofu box"
    );
    assert_ne!(
        eq.rgba, unknown.rgba,
        "'=' must render as a real glyph, not the fallback tofu box"
    );
    assert_ne!(plus.rgba, eq.rgba, "'+' and '=' must render distinctly");
    for op in ["+", "=", ",", "[", "]", "{", "}", "*", "^", "_"] {
        let img = render_math_rgba(&layout_math_scene(op), &pal);
        assert_ne!(
            img.rgba, unknown.rgba,
            "operator {op:?} rendered as fallback tofu box"
        );
    }
}
