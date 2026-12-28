//! Pure-Rust Pango font description parsing, CSS family sanitization, and GTK 3 stylesheet
//! rendering extracted from `font_accent_gtk.rs` (Rule 160).

use notezero::core::design_tokens::SemanticPalette;

pub(super) const MIN_FONT_PT: i32 = 8;
pub(super) const MAX_FONT_PT: i32 = 72;
pub(super) const MAX_FONT_NAME_CHARS: usize = 64;

/// Sanitizes a font family name for safe interpolation into GTK 3 CSS `font-family` rules.
pub(super) fn sanitize_css_font_family_impl(font_name: &str) -> String {
    let primary = font_name
        .split(',')
        .find(|part| !part.trim().is_empty())
        .unwrap_or("");
    let cleaned: String = primary
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '\'' | '"' | '\\' | ';' | '{' | '}' | ',' | '(' | ')')
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(MAX_FONT_NAME_CHARS).collect();
    let trimmed = truncated.trim();
    if trimmed.is_empty() {
        "monospace".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn is_pango_style_token(tok: &str) -> bool {
    const STYLES: &str = "regular normal roman bold semibold semi-bold demibold demi-bold \
        extrabold extra-bold ultrabold ultra-bold heavy black light extralight extra-light \
        ultralight ultra-light thin medium book italic oblique condensed semi-condensed \
        semicondensed extra-condensed ultra-condensed expanded semi-expanded extra-expanded \
        ultra-expanded";
    STYLES
        .split_ascii_whitespace()
        .any(|s| tok.eq_ignore_ascii_case(s))
}

/// Parses a Pango font description string (e.g. `"JetBrains Mono Bold 12"`, `"Noto Sans, 12"`,
/// `"JetBrains Mono 12px"`, `"Ubuntu Mono 13.5"`) returned by `gtk_font_chooser_get_font` into
/// `(sanitized_family, clamped_pt_size)`.
pub(super) fn parse_pango_font_description_impl(desc: &str) -> Option<(String, i32)> {
    let mut tokens: Vec<&str> = desc.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    let size_tok = tokens.pop()?;
    let (num_str, is_px) = if size_tok.len() > 2
        && size_tok.is_char_boundary(size_tok.len() - 2)
        && size_tok[size_tok.len() - 2..].eq_ignore_ascii_case("px")
    {
        (&size_tok[..size_tok.len() - 2], true)
    } else {
        (size_tok, false)
    };
    let size_f: f64 = num_str.parse().ok()?;
    if !size_f.is_finite() || size_f <= 0.0 {
        return None;
    }
    let pt_f = if is_px { size_f * 3.0 / 4.0 } else { size_f };
    let pt = (pt_f.round() as i32).clamp(MIN_FONT_PT, MAX_FONT_PT);
    let mut cleaned_tokens: Vec<&str> = tokens
        .into_iter()
        .map(|t| t.trim_matches(','))
        .filter(|t| !t.is_empty())
        .collect();
    if cleaned_tokens.is_empty() {
        return None;
    }
    while cleaned_tokens.len() > 1
        && cleaned_tokens
            .last()
            .is_some_and(|t| is_pango_style_token(t))
    {
        cleaned_tokens.pop();
    }
    let raw_family = cleaned_tokens.join(" ");
    let family = sanitize_css_font_family_impl(&raw_family);
    Some((family, pt))
}

/// Formats a Pango font description (`"<family> <pt>"`) to initialize `GtkFontChooserDialog`.
pub(super) fn format_pango_font_description_impl(font_name: &str, font_size: i32) -> String {
    let family = sanitize_css_font_family_impl(font_name);
    let pt = font_size.clamp(MIN_FONT_PT, MAX_FONT_PT);
    format!("{family} {pt}")
}

/// Computes the effective GTK CSS pixel font size from `font_size_pt` (96 DPI: `pt * 4 / 3`)
/// scaled by `zoom_pct` (`50..=300`), floored at `8px`.
pub(super) fn effective_font_px_impl(font_size_pt: i32, zoom_pct: i32) -> i32 {
    let pt = font_size_pt.clamp(MIN_FONT_PT, MAX_FONT_PT);
    let base_px = (pt * 4 + 1) / 3;
    ((base_px * zoom_pct.clamp(50, 300)) / 100).max(8)
}

/// Renders the GTK 3 CSS stylesheet from a resolved `SemanticPalette`, font family, and pixel size.
pub(super) fn render_gtk_css_stylesheet(
    p: &SemanticPalette,
    font_name: &str,
    font_px: i32,
) -> String {
    let font_px = font_px.max(8);
    let family = sanitize_css_font_family_impl(font_name);
    let font_decl = if family.eq_ignore_ascii_case("monospace") {
        "monospace".to_owned()
    } else {
        format!("'{family}', monospace")
    };
    format!(
        "window, box, notebook, headerbar {{ background-color: {mica}; color: {fg}; }}\n\
         textview, textview text {{ background-color: {canvas}; color: {fg}; font-family: {font_decl}; font-size: {font_px}px; }}\n\
         headerbar button, box button {{ background: {surface}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 10px; }}\n\
         headerbar button:hover, box button:hover {{ background: {hover}; }}\n\
         notebook header {{ background-color: {mica}; border-bottom: 1px solid {border}; }}\n\
         notebook tab {{ padding: 6px 12px; color: {muted}; }}\n\
         notebook tab:checked {{ background-color: {canvas}; color: {fg}; border-bottom: 2px solid {accent}; }}\n\
         entry {{ background-color: {canvas}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 8px; }}\n",
        mica = p.mica_base.to_css_hex(),
        canvas = p.canvas_bg.to_css_hex(),
        surface = p.pane_bg.to_css_hex(),
        hover = p.hover_bg.to_css_hex(),
        border = p.control_stroke.to_css_hex(),
        fg = p.text_primary.to_css_hex(),
        muted = p.text_secondary.to_css_hex(),
        accent = p.accent.to_css_hex(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_160_font_accent_css_pango_parsing_and_stylesheet() {
        // 1. CSS font family sanitization blocks injection chars, commas, parens, control chars.
        assert_eq!(
            sanitize_css_font_family_impl("JetBrains Mono"),
            "JetBrains Mono"
        );
        assert_eq!(
            sanitize_css_font_family_impl("JetBrains Mono, monospace"),
            "JetBrains Mono"
        );
        assert_eq!(
            sanitize_css_font_family_impl(", , Cascadia Code, monospace"),
            "Cascadia Code"
        );
        assert_eq!(
            sanitize_css_font_family_impl("  Fira'Code\"; } body (x) \\ \0\r\n  "),
            "FiraCode body x"
        );
        assert_eq!(sanitize_css_font_family_impl("   \n\t  "), "monospace");
        assert_eq!(sanitize_css_font_family_impl("';{}()\\"), "monospace");
        assert_eq!(
            sanitize_css_font_family_impl(&"A".repeat(100))
                .chars()
                .count(),
            MAX_FONT_NAME_CHARS
        );

        // 2. Pango style tokens & description parsing handle styles, commas, px units, clamping, & bad sizes.
        assert!(is_pango_style_token("EXTRA-BOLD"));
        assert!(is_pango_style_token("Semi-Bold"));
        assert!(is_pango_style_token("Ultra-Expanded"));
        assert!(!is_pango_style_token(""));
        assert!(!is_pango_style_token("Cascadia"));
        assert_eq!(
            parse_pango_font_description_impl("JetBrains Mono 12"),
            Some(("JetBrains Mono".to_owned(), 12))
        );
        assert_eq!(
            parse_pango_font_description_impl("Noto Sans, 12"),
            Some(("Noto Sans".to_owned(), 12))
        );
        assert_eq!(
            parse_pango_font_description_impl("JetBrains Mono 12px"),
            Some(("JetBrains Mono".to_owned(), 9))
        );
        assert_eq!(
            parse_pango_font_description_impl("Fira Code 16PX"),
            Some(("Fira Code".to_owned(), 12))
        );
        assert_eq!(
            parse_pango_font_description_impl("Fira Code Semi-Bold Italic 14.4"),
            Some(("Fira Code".to_owned(), 14))
        );
        assert_eq!(
            parse_pango_font_description_impl("DejaVu Sans Mono Ultra-Condensed Italic 16px"),
            Some(("DejaVu Sans Mono".to_owned(), 12))
        );
        assert_eq!(
            parse_pango_font_description_impl("Ubuntu Mono Regular 4"),
            Some(("Ubuntu Mono".to_owned(), MIN_FONT_PT))
        );
        assert_eq!(
            parse_pango_font_description_impl("Cascadia Mono Bold 120"),
            Some(("Cascadia Mono".to_owned(), MAX_FONT_PT))
        );
        assert_eq!(
            parse_pango_font_description_impl("Book 11"),
            Some(("Book".to_owned(), 11))
        );
        assert_eq!(parse_pango_font_description_impl("Noto Sans 日本"), None);
        assert_eq!(parse_pango_font_description_impl(" , , 12"), None);
        assert_eq!(parse_pango_font_description_impl("OnlyFamily"), None);
        assert_eq!(parse_pango_font_description_impl("BadSize 0"), None);
        assert_eq!(parse_pango_font_description_impl("BadSize -10"), None);
        assert_eq!(parse_pango_font_description_impl("BadSize NaN"), None);
        assert_eq!(parse_pango_font_description_impl("BadSize inf"), None);
        assert_eq!(parse_pango_font_description_impl("BadSize -inf"), None);

        // 3. Formatting Pango font description clamps size and sanitizes family.
        assert_eq!(
            format_pango_font_description_impl("DejaVu Sans Mono", 13),
            "DejaVu Sans Mono 13"
        );
        assert_eq!(format_pango_font_description_impl("", 2), "monospace 8");
        assert_eq!(
            format_pango_font_description_impl("IBM Plex Mono", 0),
            "IBM Plex Mono 8"
        );
        assert_eq!(format_pango_font_description_impl("Inter", 99), "Inter 72");

        // 4. Effective pixel sizing respects font_size_pt and zoom_pct with 8px floor & upper bound.
        assert_eq!(effective_font_px_impl(12, 100), 16);
        assert_eq!(effective_font_px_impl(11, 125), 18);
        assert_eq!(effective_font_px_impl(12, 150), 24);
        assert_eq!(effective_font_px_impl(8, 50), 8);
        assert_eq!(effective_font_px_impl(12, 10), 8);
        assert_eq!(effective_font_px_impl(12, 999), 48);
        assert_eq!(effective_font_px_impl(72, 300), 288);

        // 5. Stylesheet rendering quotes custom families and leaves bare monospace unquoted.
        let pal = SemanticPalette::dark_mica();
        let css_named = render_gtk_css_stylesheet(&pal, "IBM Plex Mono';}", 18);
        assert!(css_named.contains("font-family: 'IBM Plex Mono', monospace;"));
        assert!(css_named.contains("font-size: 18px;"));
        assert!(css_named.contains(&pal.accent.to_css_hex()));

        let css_mono = render_gtk_css_stylesheet(&pal, "Monospace", 16);
        assert!(css_mono.contains("font-family: monospace;"));
        let css_floor = render_gtk_css_stylesheet(&pal, "Inter", 0);
        assert!(css_floor.contains("font-size: 8px;"));
    }
}
