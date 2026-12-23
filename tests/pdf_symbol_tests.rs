use notezero::core::reader::{export_pdf, parse_markdown};

#[test]
fn pdf_export_renders_latex_greek_and_math_operators_via_symbol_font_issue_116() {
    let md = "\
# Math Operators

$$
\\sum_{i=1}^{n} \\alpha_i \\times \\beta_i = \\int_0^\\infty e^{-x^2} dx \\div \\pi
$$

Inline operators: $\\partial f / \\partial x \\approx \\nabla \\cdot \\forall x \\in S \\exists y \\Rightarrow \\infty \\Leftrightarrow \\alpha + \\beta \\le \\gamma$ and $e^{-x^2}$.
";
    let doc = parse_markdown(md);
    let pdf = export_pdf(&doc, "Math Operators");

    assert!(pdf.starts_with(b"%PDF-1.4\n"));
    let s = String::from_utf8_lossy(&pdf);
    assert!(
        s.contains("/BaseFont /Symbol >>"),
        "PDF must register Standard 14 /Symbol Type1 font without /WinAnsiEncoding"
    );
    assert!(
        s.contains("/F5 8 0 R"),
        "Page /Resources must declare /F5 pointing to /Symbol"
    );
    assert!(
        !s.contains("(?) Tj") && !s.contains('?'),
        "LaTeX Greek letters and math operators must not degrade into literal '?'"
    );
    // Display math: \sum (0xE5=\345), \int (0xF2=\362), \infty (0xA5=\245), \alpha ('a'),
    // \beta ('b'), \pi ('p'), \times (0xB4=\264), \div (0xB8=\270).
    assert!(
        s.contains("/F5 11 Tf (\\345) Tj"),
        "\\sum must render with /Symbol byte 0xE5 (\\345)"
    );
    assert!(
        s.contains("/F5 11 Tf (\\362) Tj"),
        "\\int must render with /Symbol byte 0xF2 (\\362)"
    );
    assert!(
        s.contains("/F5 8 Tf (\\245) Tj") || s.contains("/F5 11 Tf (\\245) Tj"),
        "\\infty must render with /Symbol byte 0xA5 (\\245)"
    );
    assert!(
        s.contains("/F5 11 Tf (a) Tj")
            && s.contains("/F5 11 Tf (b) Tj")
            && s.contains("/F5 11 Tf (p) Tj"),
        "\\alpha, \\beta, \\pi must render via /F5 Symbol font"
    );
    assert!(
        s.contains("\\264") && s.contains("\\270"),
        "\\times (0xB4) and \\div (0xB8) must render via /F5 Symbol font"
    );
    // Inline math: \partial (0xB6=\266), \nabla (0xD1=\321), \approx (0xBB=\273), \in (0xCE=\316),
    // \forall (0x22='"'), \exists (0x24='$'), \Rightarrow (0xDE=\336), \Leftrightarrow (0xDB=\333).
    assert!(
        s.contains("\\266")
            && s.contains("\\321")
            && s.contains("\\327")
            && s.contains("\\273")
            && s.contains("\\316")
            && s.contains("\\243")
            && s.contains("(\") Tj")
            && s.contains("($) Tj")
            && s.contains("(g) Tj")
            && s.contains("\\336")
            && s.contains("\\333"),
        "Inline math operators must render via /Symbol encoding bytes"
    );
}

#[test]
fn pdf_export_handles_non_symbol_math_fallbacks_without_question_marks() {
    let md = "Non-Symbol operators: $\\iint_D \\oint_C \\mp \\circ \\mapsto \\parallel$ and $x^2 + y_i$.\n";
    let doc = parse_markdown(md);
    let pdf = export_pdf(&doc, "Fallbacks");
    let s = String::from_utf8_lossy(&pdf);
    assert!(
        !s.contains("(?) Tj") && !s.contains("?"),
        "Supported non-Symbol math operators and Unicode scripts must not emit '?'"
    );
    assert!(
        s.contains("iint")
            && s.contains("oint")
            && s.contains("-/+")
            && s.contains("|->")
            && s.contains("||")
    );
}
