//! Exhaustive WCAG 2.1 contrast matrix, dynamic DWM accent clamping,
//! Fluent 2 DPI layout monotonicity, and typography scale tests for `core::design_tokens`.

use notezero::core::design_tokens::{
    contrast_ratio, ensure_contrast, scale_dp, LayoutMetrics, Rgb, SemanticPalette, TypeScale,
};
use notezero::core::reader::{
    export_html_with_palette, format_cf_html_with_palette, parse_markdown,
};
use notezero::core::settings::ThemeMode;

fn assert_palette_wcag_matrix(name: &str, p: SemanticPalette) {
    // 1. Primary text >= 7.0:1 (WCAG AAA) across all 7 reading/UI surfaces
    let primary_surfaces = [
        ("canvas_bg", p.canvas_bg),
        ("pane_bg", p.pane_bg),
        ("mica_base", p.mica_base),
        ("callout_bg", p.callout_bg),
        ("code_bg", p.code_bg),
        ("table_stripe_bg", p.table_stripe_bg),
        ("outline_active_bg", p.outline_active_bg),
    ];
    for (surface_name, bg) in primary_surfaces {
        let ratio = contrast_ratio(p.text_primary, bg);
        assert!(
            ratio >= 7.0,
            "{name}: text_primary vs {surface_name} contrast {ratio:.2}:1 < 7.0:1 (AAA)"
        );
    }

    // 2. Secondary text & accent >= 4.5:1 (WCAG AA) against canvas_bg and mica_base
    for (surface_name, bg) in [("canvas_bg", p.canvas_bg), ("mica_base", p.mica_base)] {
        let sec = contrast_ratio(p.text_secondary, bg);
        assert!(
            sec >= 4.5,
            "{name}: text_secondary vs {surface_name} contrast {sec:.2}:1 < 4.5:1 (AA)"
        );
        let acc = contrast_ratio(p.accent, bg);
        assert!(
            acc >= 4.5,
            "{name}: accent vs {surface_name} contrast {acc:.2}:1 < 4.5:1 (AA)"
        );
    }

    // 3. Accent foreground on accent fill >= 4.5:1 (WCAG AA)
    let acc_fg = contrast_ratio(p.accent_fg, p.accent);
    assert!(
        acc_fg >= 4.5,
        "{name}: accent_fg vs accent contrast {acc_fg:.2}:1 < 4.5:1 (AA)"
    );

    // 4. All 5 GFM Callout alert tokens >= 4.5:1 (WCAG AA) against callout_bg
    let alerts = [
        ("alert_note", p.alert_note),
        ("alert_tip", p.alert_tip),
        ("alert_important", p.alert_important),
        ("alert_warning", p.alert_warning),
        ("alert_caution", p.alert_caution),
    ];
    for (alert_name, fg) in alerts {
        let ratio = contrast_ratio(fg, p.callout_bg);
        assert!(
            ratio >= 4.5,
            "{name}: {alert_name} vs callout_bg contrast {ratio:.2}:1 < 4.5:1 (AA)"
        );
    }

    // 5. All 4 status pill foreground/background pairs >= 4.5:1 (WCAG AA)
    let pills = [
        ("pill_ok", p.pill_ok_fg, p.pill_ok_bg),
        ("pill_warn", p.pill_warn_fg, p.pill_warn_bg),
        ("pill_err", p.pill_err_fg, p.pill_err_bg),
        ("pill_info", p.pill_info_fg, p.pill_info_bg),
    ];
    for (pill_name, fg, bg) in pills {
        let ratio = contrast_ratio(fg, bg);
        assert!(
            ratio >= 4.5,
            "{name}: {pill_name} fg vs bg contrast {ratio:.2}:1 < 4.5:1 (AA)"
        );
    }

    // 6. Interactive control stroke >= 3.0:1 (WCAG 2.1 SC 1.4.11) against canvas_bg and mica_base
    for (surface_name, bg) in [("canvas_bg", p.canvas_bg), ("mica_base", p.mica_base)] {
        let stroke = contrast_ratio(p.control_stroke, bg);
        assert!(
            stroke >= 3.0,
            "{name}: control_stroke vs {surface_name} contrast {stroke:.2}:1 < 3.0:1 (SC 1.4.11)"
        );
    }
}

#[test]
fn wcag_contrast_matrix_passes_for_all_three_curated_presets() {
    assert_palette_wcag_matrix("light_mica", SemanticPalette::light_mica());
    assert_palette_wcag_matrix("dark_mica", SemanticPalette::dark_mica());
    assert_palette_wcag_matrix("warm_paper", SemanticPalette::warm_paper());

    assert_eq!(
        SemanticPalette::for_theme(ThemeMode::System, false),
        SemanticPalette::light_mica()
    );
    assert_eq!(
        SemanticPalette::for_theme(ThemeMode::System, true),
        SemanticPalette::dark_mica()
    );
    assert_eq!(
        SemanticPalette::for_theme(ThemeMode::Paper, true),
        SemanticPalette::warm_paper()
    );
}

#[test]
fn ensure_contrast_clamps_24_extreme_dwm_accents_across_all_modes() {
    let extreme_accents: [(&str, Rgb); 24] = [
        ("pure_yellow", Rgb::new(255, 255, 0)),
        ("lemon", Rgb::new(255, 245, 120)),
        ("neon_green", Rgb::new(0, 255, 0)),
        ("lime", Rgb::new(164, 255, 64)),
        ("pure_cyan", Rgb::new(0, 255, 255)),
        ("ice_cyan", Rgb::new(160, 240, 255)),
        ("pure_white", Rgb::new(255, 255, 255)),
        ("near_white", Rgb::new(245, 245, 245)),
        ("silver", Rgb::new(192, 192, 192)),
        ("mid_gray", Rgb::new(128, 128, 128)),
        ("charcoal", Rgb::new(40, 40, 40)),
        ("near_black", Rgb::new(12, 12, 12)),
        ("pure_black", Rgb::new(0, 0, 0)),
        ("pure_red", Rgb::new(255, 0, 0)),
        ("crimson", Rgb::new(180, 16, 24)),
        ("hot_pink", Rgb::new(255, 105, 180)),
        ("magenta", Rgb::new(255, 0, 255)),
        ("deep_purple", Rgb::new(72, 12, 168)),
        ("lavender", Rgb::new(210, 185, 255)),
        ("pure_blue", Rgb::new(0, 0, 255)),
        ("navy", Rgb::new(10, 20, 90)),
        ("orange", Rgb::new(255, 140, 0)),
        ("amber", Rgb::new(255, 191, 0)),
        ("teal", Rgb::new(0, 128, 128)),
    ];

    let presets = [
        ("light_mica", SemanticPalette::light_mica()),
        ("dark_mica", SemanticPalette::dark_mica()),
        ("warm_paper", SemanticPalette::warm_paper()),
    ];

    for (preset_name, base) in presets {
        for (accent_name, raw_accent) in extreme_accents {
            let direct = ensure_contrast(raw_accent, base.canvas_bg, 4.5, !base.dark);
            let direct_ratio = contrast_ratio(direct, base.canvas_bg);
            assert!(
                direct_ratio >= 4.5,
                "{preset_name} + {accent_name}: ensure_contrast gave {direct_ratio:.2}:1 < 4.5:1"
            );

            let derived = base.with_system_accent(raw_accent);
            let vs_canvas = contrast_ratio(derived.accent, derived.canvas_bg);
            let vs_mica = contrast_ratio(derived.accent, derived.mica_base);
            let fg_vs_acc = contrast_ratio(derived.accent_fg, derived.accent);

            assert!(
                vs_canvas >= 4.5,
                "{preset_name} + {accent_name}: accent vs canvas_bg {vs_canvas:.2}:1 < 4.5:1"
            );
            assert!(
                vs_mica >= 4.5,
                "{preset_name} + {accent_name}: accent vs mica_base {vs_mica:.2}:1 < 4.5:1"
            );
            assert!(
                fg_vs_acc >= 4.5,
                "{preset_name} + {accent_name}: accent_fg vs accent {fg_vs_acc:.2}:1 < 4.5:1"
            );
        }
    }
}

#[test]
fn layout_metrics_dpi_scaling_is_monotonic_and_ergonomic() {
    let dpis = [96_u32, 120, 144, 168, 192, 240, 288];
    let mut prev: Option<LayoutMetrics> = None;

    for dpi in dpis {
        let m = LayoutMetrics::for_dpi(dpi);
        let min_hit = scale_dp(32, dpi);

        // Ergonomic hit-target invariants
        assert_eq!(m.min_hit_target, min_hit);
        assert!(m.tab_bar_h >= min_hit);
        assert!(m.command_bar_h >= min_hit);
        assert!(m.find_bar_h >= min_hit);
        assert!(m.find_bar_replace_h >= m.find_bar_h);
        assert!(m.outline_header_h >= min_hit);
        assert!(m.outline_row_h >= min_hit);
        assert!(m.checkbox_hit >= min_hit);
        assert!(m.checkbox_visual < m.checkbox_hit);

        // Status bar & reading measure invariants
        assert!(m.status_bar_h >= scale_dp(28, dpi));
        assert!(m.reader_max_col_w >= scale_dp(720, dpi));
        assert!(m.reader_max_col_w <= scale_dp(760, dpi));
        assert!(m.reader_min_col_w < m.reader_max_col_w);
        assert!(m.split_outline_auto_collapse_w > m.outline_auto_collapse_w);
        assert!(m.min_window_w > m.min_window_h);

        // Strictly monotonic scaling across increasing DPIs
        if let Some(p) = prev {
            assert!(m.tab_bar_h > p.tab_bar_h);
            assert!(m.command_bar_h > p.command_bar_h);
            assert!(m.status_bar_h > p.status_bar_h);
            assert!(m.find_bar_h > p.find_bar_h);
            assert!(m.find_bar_replace_h > p.find_bar_replace_h);
            assert!(m.min_hit_target > p.min_hit_target);
            assert!(m.outline_w > p.outline_w);
            assert!(m.outline_header_h > p.outline_header_h);
            assert!(m.outline_row_h > p.outline_row_h);
            assert!(m.reader_max_col_w > p.reader_max_col_w);
            assert!(m.reader_min_col_w > p.reader_min_col_w);
            assert!(m.reader_side_pad > p.reader_side_pad);
            assert!(m.checkbox_visual > p.checkbox_visual);
            assert!(m.checkbox_hit > p.checkbox_hit);
            assert!(m.compact_tab_breakpoint > p.compact_tab_breakpoint);
            assert!(m.outline_auto_collapse_w > p.outline_auto_collapse_w);
            assert!(m.split_outline_auto_collapse_w > p.split_outline_auto_collapse_w);
            assert!(m.min_window_w > p.min_window_w);
            assert!(m.min_window_h > p.min_window_h);
        }
        prev = Some(m);
    }
}

#[test]
fn rgb_colorref_hex_and_type_scale_invariants() {
    let accent = Rgb::new(0x00, 0x67, 0xC0);
    assert_eq!(accent.to_colorref(), 0x00C0_6700);
    assert_eq!(accent.to_css_hex(), "#0067c0");
    assert!((contrast_ratio(Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)) - 21.0).abs() < 0.01);

    let ts = TypeScale::canonical();
    assert_eq!(ts.display_font, ("Segoe UI Variable Display", "Segoe UI"));
    assert_eq!(ts.text_font, ("Segoe UI Variable Text", "Segoe UI"));
    assert_eq!(ts.small_font, ("Segoe UI Variable Small", "Segoe UI"));
    assert_eq!(ts.mono_font, ("Cascadia Mono", "Consolas"));
    assert_eq!(ts.icon_font, ("Segoe Fluent Icons", "Segoe MDL2 Assets"));
    assert!((ts.body.leading_ratio() - 1.60).abs() < 0.01);
    assert_eq!(ts.body.scaled_px(96, 100), 15);
    assert_eq!(ts.body.scaled_px(192, 100), 30);

    // Warm Paper HTML5 and CF_HTML export use Warm Paper tokens directly
    let doc = parse_markdown("# Paper\n\n> [!WARNING]\n> Check contrast.\n");
    let paper = SemanticPalette::warm_paper();
    let html = export_html_with_palette(&doc, "Paper", &paper);
    assert!(html.contains(&paper.canvas_bg.to_css_hex()));
    assert!(html.contains(&paper.alert_warning.to_css_hex()));
    let cf = format_cf_html_with_palette(&doc, &paper);
    assert!(cf.contains(&paper.alert_warning.to_css_hex()));
}
