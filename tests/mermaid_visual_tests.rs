//! TDD tests for #98 Slice 5: Native pure-Rust visual Mermaid diagram layout,
//! inline SVG HTML export, and RGBA bitmap rasterization (zero external crates).

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::mermaid_svg::{
    parse_mermaid_alert_scene, render_mermaid_rgba, render_mermaid_svg, MermaidBox, MermaidScene,
};
use notezero::core::reader::{export_html, parse_markdown, AlertKind, DocBlock, DocSpan};

#[test]
fn mermaid_scene_builds_flowchart_nodes_and_edges() {
    let md = "```mermaid\nflowchart LR\n  A[Editor] --> B[Diff]\n  B -->|changed| C[Reader]\n```\n";
    let doc = parse_markdown(md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let scene = parse_mermaid_alert_scene(blocks);
    assert!(scene.is_some(), "expected Flowchart MermaidScene");
    if let Some(sc) = scene {
        assert_eq!(sc.title, "Mermaid Diagram · Flowchart");
        assert_eq!(sc.boxes.len(), 3, "expected 3 distinct flowchart nodes");
        assert_eq!(sc.arrows.len(), 2, "expected 2 directed edges");
        assert_eq!(sc.arrows[1].label.as_deref(), Some("changed"));
        assert!(sc.width >= 200 && sc.height >= 80);
    }
}

#[test]
fn mermaid_scene_builds_sequence_lifelines_and_messages() {
    let md = "```mermaid\nsequenceDiagram\n  participant User\n  participant Disk\n  User->>Disk: Save NZS1\n  Disk-->>User: OK\n```\n";
    let doc = parse_markdown(md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let scene = parse_mermaid_alert_scene(blocks);
    assert!(scene.is_some(), "expected Sequence MermaidScene");
    if let Some(sc) = scene {
        assert_eq!(sc.boxes.len(), 2, "expected 2 participant boxes");
        let dashed = sc.arrows.iter().filter(|a| a.dashed).count();
        let solid: Vec<_> = sc.arrows.iter().filter(|a| !a.dashed).collect();
        assert_eq!(dashed, 2, "expected 2 vertical lifelines");
        assert_eq!(solid.len(), 2, "expected 2 sequence message arrows");
        assert_eq!(solid[0].label.as_deref(), Some("Save NZS1"));
        assert_eq!(solid[1].label.as_deref(), Some("OK"));
    }
}

#[test]
fn mermaid_scene_builds_pie_bars_and_ignores_normal_alerts() {
    let md = "```mermaid\npie\n  title Usage\n  \"Rust\" : 70\n  \"C\" : 30\n```\n";
    let doc = parse_markdown(md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let scene = parse_mermaid_alert_scene(blocks);
    assert!(scene.is_some(), "expected Pie MermaidScene");
    if let Some(sc) = scene {
        assert_eq!(sc.boxes.len(), 2, "expected 2 proportional pie bars");
        assert!(
            sc.boxes[0].w > sc.boxes[1].w,
            "70% bar must be wider than 30% bar"
        );
    }

    // Ordinary GFM [!NOTE] alert must NOT be treated as a Mermaid diagram
    let normal = vec![DocBlock::Paragraph {
        source_line: 1,
        spans: vec![DocSpan::plain("Just a normal note")],
    }];
    assert!(parse_mermaid_alert_scene(&normal).is_none());
    let _ = AlertKind::Note;
}

#[test]
fn mermaid_svg_escapes_xml_and_embeds_in_html_export() {
    let md = "```mermaid\nflowchart TD\n  A[<script>alert(1)</script>] --> B[Safe & Clean]\n```\n";
    let doc = parse_markdown(md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let scene = parse_mermaid_alert_scene(blocks);
    assert!(scene.is_some());
    if let Some(sc) = scene {
        let svg = render_mermaid_svg(&sc, &SemanticPalette::light_mica());
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("</svg>"));
        assert!(svg.contains("<rect "));
        assert!(svg.contains("&lt;script&gt;"));
        assert!(!svg.contains("<script>"));
    }

    let html = export_html(&doc, "Mermaid", false);
    assert!(
        html.contains("<svg "),
        "export_html must embed inline Mermaid SVG"
    );
    assert!(
        !html.contains("<script>alert(1)"),
        "SVG labels must be XML-escaped"
    );
}

#[test]
fn mermaid_rgba_rasterizes_bounded_visual_diagram() {
    let md = "```mermaid\nflowchart LR\n  A[Start] --> B[End]\n```\n";
    let doc = parse_markdown(md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let scene = parse_mermaid_alert_scene(blocks);
    assert!(scene.is_some());
    if let Some(sc) = scene {
        let img = render_mermaid_rgba(&sc, &SemanticPalette::dark_mica());
        assert!(img.width >= 200 && img.width <= 1200);
        assert!(img.height >= 80 && img.height <= 1200);
        assert_eq!(
            img.rgba.len(),
            (img.width as usize) * (img.height as usize) * 4
        );
        // Must contain more than 1 unique pixel color (background + boxes/text/arrows)
        let first = [img.rgba[0], img.rgba[1], img.rgba[2], img.rgba[3]];
        assert!(img.rgba.as_chunks::<4>().0.iter().any(|px| px != &first));
    }
}

#[test]
fn mermaid_sequence_6_participants_25_messages_stays_within_canvas_bounds() {
    let mut md = String::from("```mermaid\nsequenceDiagram\n");
    for i in 0..25 {
        let a = format!("P{}", i % 6);
        let b = format!("P{}", (i + 1) % 6);
        md.push_str(&format!("  {a}->>{b}: Msg {i}\n"));
    }
    md.push_str("```\n");
    let doc = parse_markdown(&md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let sc = parse_mermaid_alert_scene(blocks).expect("expected Sequence MermaidScene");
    assert_eq!(sc.boxes.len(), 6);
    assert!(sc.width <= 960 && sc.height <= 1000);
    for bx in &sc.boxes {
        assert!(bx.x >= 0 && bx.x + bx.w <= sc.width as i32);
        assert!(bx.y >= 0 && bx.y + bx.h <= sc.height as i32);
    }
    for ar in &sc.arrows {
        assert!(ar.x1 >= 0 && ar.x1 <= sc.width as i32);
        assert!(ar.x2 >= 0 && ar.x2 <= sc.width as i32);
        assert!(ar.y1 >= 0 && ar.y1 <= sc.height as i32);
        assert!(ar.y2 >= 0 && ar.y2 <= sc.height as i32);
    }
}

#[test]
fn mermaid_pie_large_values_avoid_u32_overflow() {
    let md = "```mermaid\npie\n  \"Alpha\" : 10000000\n  \"Beta\" : 30000000\n```\n";
    let doc = parse_markdown(md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let sc = parse_mermaid_alert_scene(blocks).expect("expected Pie MermaidScene");
    assert_eq!(sc.boxes.len(), 2);
    assert_eq!(sc.boxes[0].label, "Alpha (25%)");
    assert_eq!(sc.boxes[1].label, "Beta (75%)");
    assert!(sc.boxes[1].w > sc.boxes[0].w * 2);
}

#[test]
fn mermaid_state_diagram_and_arrow_title_xml_escaping() {
    let md = "```mermaid\nstateDiagram-v2\n  Idle --> Active : <run&go>\n```\n";
    let doc = parse_markdown(md);
    let blocks = match doc.blocks.first() {
        Some(DocBlock::Alert { blocks, .. }) => blocks,
        other => panic!("expected Mermaid Alert block, got {other:?}"),
    };
    let mut sc = parse_mermaid_alert_scene(blocks).expect("expected State MermaidScene");
    assert_eq!(sc.title, "Mermaid Diagram · State Diagram");
    sc.title = "Mermaid <\"&'>".to_owned();
    let svg = render_mermaid_svg(&sc, &SemanticPalette::light_mica());
    assert!(svg.contains("&lt;run&amp;go&gt;"));
    assert!(svg.contains("Mermaid &lt;&quot;&amp;&#39;&gt;"));
    assert!(!svg.contains("<run&go>"));
}

#[test]
fn mermaid_raster_handles_degenerate_and_extreme_boxes_without_panic() {
    let scene = MermaidScene {
        title: "Edge".to_owned(),
        width: 240,
        height: 120,
        boxes: vec![
            MermaidBox {
                x: 10,
                y: 10,
                w: 0,
                h: 0,
                label: "zero".to_owned(),
                accent: false,
            },
            MermaidBox {
                x: 10,
                y: 10,
                w: -5,
                h: -5,
                label: "neg".to_owned(),
                accent: true,
            },
            MermaidBox {
                x: i32::MAX - 2,
                y: i32::MAX - 2,
                w: 100,
                h: 100,
                label: "overflow".to_owned(),
                accent: false,
            },
        ],
        arrows: Vec::new(),
    };
    let img = render_mermaid_rgba(&scene, &SemanticPalette::light_mica());
    assert_eq!(img.width, 240);
    assert_eq!(img.height, 120);
    assert_eq!(img.rgba.len(), 240 * 120 * 4);
}
