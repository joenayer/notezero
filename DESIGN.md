# DESIGN.md — NoteZero Design System

**NoteZero** — *The 690 KB Windows 11 Notepad for the agentic era — zero bloat, zero Electron, zero telemetry, zero unsafe.*

All design tokens live in a single pure-Rust source of truth (`src/core/design_tokens.rs`) shared across Win32 GDI/DWM surfaces, HTML5 export, and `CF_HTML` rich-text copy, verified automatically by `tests/design_system_tests.rs` and `scripts/verify_guardrails.py`.

## 3-Layer Default Font, Color & Sizing Decision Framework

### Layer 1: Optical-Size Typography (`TypeScale`)
NoteZero defaults to Windows 11 Fluent 2 variable optical-size faces with clean fallback chains for Windows 10 and headless export:

| Role | Primary Family | Fallback | Size / Leading (`dp`) | Weight |
|---|---|---|---|---|
| **H1 (Display)** | `Segoe UI Variable Display` | `Segoe UI` | `28 / 36` | `700` |
| **H2 (Display)** | `Segoe UI Variable Display` | `Segoe UI` | `22 / 29` | `700` |
| **H3 (Text)** | `Segoe UI Variable Text` | `Segoe UI` | `18 / 25` | `600` |
| **H4 (Text)** | `Segoe UI Variable Text` | `Segoe UI` | `16 / 23` | `600` |
| **Body (Reader)** | `Segoe UI Variable Text` | `Segoe UI` | `15 / 24` (`1.60×`) | `400` |
| **Code / Source** | `Cascadia Mono` | `Consolas` | `13.5 / 21` | `400` |
| **UI Chrome** | `Segoe UI Variable Text` | `Segoe UI` | `13 / 18` | `400` |
| **Small / Status** | `Segoe UI Variable Small` | `Segoe UI` | `12 / 16` | `400` |
| **Glyph Icons** | `Segoe Fluent Icons` | `Segoe MDL2 Assets` | DPI-scaled | `400` |

### Layer 2: Semantic Color Architecture & Contrast Guardrails (`SemanticPalette`)
- **System-first defaults**: `Settings::default().theme = ThemeMode::System` (auto-follows Windows 11 Light/Dark) and `accent_mode = AccentMode::System` (reads DWM system accent when enabled).
- **3 Curated Presets**: `light_mica()`, `dark_mica()`, and `warm_paper()` (`ThemeMode::Paper` low-glare editorial sepia).
- **WCAG 2.1 Invariants** (enforced in CI by `tests/design_system_tests.rs`):
  - `text_primary` >= **7.0:1 (AAA)** across `canvas_bg`, `pane_bg`, `mica_base`, `callout_bg`, `code_bg`, `table_stripe_bg`, and `outline_active_bg`.
  - `text_secondary`, `accent` vs `canvas_bg`/`mica_base`, `accent_fg` vs `accent`, all 5 `alert_*` vs `callout_bg`, and all 4 `pill_*` pairs >= **4.5:1 (AA)**.
  - `control_stroke` >= **3.0:1 (SC 1.4.11)** against `canvas_bg` and `mica_base`, kept strictly separate from decorative `divider` hairlines.
  - **Dynamic Accent Clamping**: `SemanticPalette::with_system_accent()` routes any Windows DWM accent through `ensure_contrast()` so extreme user colors (yellow, neon green, cyan, near-white/near-black) ALWAYS satisfy >= `4.5:1` against both `canvas_bg` and `mica_base`.

| Token | Light Mica | Dark Mica | Warm Paper | Usage |
|---|---|---|---|---|
| `mica_base` | `#F3F5F9` | `#202226` | `#EFEAE0` | Tab strip, command bar, status bar |
| `pane_bg` | `#F7F9FC` | `#23262B` | `#F4EFE6` | Document Outline sidebar & cards |
| `canvas_bg` | `#FFFFFF` | `#1E1E1E` | `#FBF8F1` | Reading canvas & source editor |
| `callout_bg` | `#F0F6FC` | `#1C2836` | `#F2ECE1` | GFM Callout card surface |
| `code_bg` | `#F3F5F9` | `#2A2D33` | `#F0EAE0` | Inline code pills & fenced code blocks |
| `table_stripe_bg` | `#F8FAFC` | `#24272C` | `#F5F0E6` | Alternating table row zebra fill |
| `outline_active_bg` | `#E6F1FB` | `#1D344A` | `#E6DFD1` | Active Outline row highlight |
| `hover_bg` / `pressed_bg` | `#E9EEF5` / `#DCE4EE` | `#2E323A` / `#383D47` | `#E8E1D4` / `#DDD5C5` | Interactive hover & press states |
| `divider` | `#E0E5EC` | `#3A3D44` | `#DDD6C7` | Decorative hairline rules |
| `control_stroke` | `#767E8A` | `#8B949E` | `#756E62` | Interactive borders (`>= 3.0:1`) |
| `text_primary` | `#1B1F24` | `#EBEDF0` | `#221F1A` | Primary body & heading ink (`>= 7.0:1`) |
| `text_secondary` | `#57606A` | `#A0A8B2` | `#595349` | Metadata, status bar, muted ink |
| `accent` / `accent_fg` | `#0067C0` / `#FFFFFF` | `#60CDFF` / `#121212` | `#005A9E` / `#FFFFFF` | Active indicators, links, primary pills |
| `alert_note` / `tip` / `important` | `#0067C0` / `#0F7B0F` / `#6F42C1` | `#60CDFF` / `#6CCB5F` / `#C297FF` | `#005A9E` / `#0D6E0D` / `#6B3FA0` | GFM Callout accents (`>= 4.5:1`) |
| `alert_warning` / `caution` | `#9D5D00` / `#C42B1C` | `#FCE100` / `#FF99A4` | `#8A4F00` / `#B52618` | Warning (`4.82:1+`) & Caution alerts |

### Layer 3: Fluent 2 DPI-Scaled Layout & Ergonomics (`LayoutMetrics`)
Every pixel dimension scales via `scale_dp(dp, dpi) = ((dp * dpi) + 48) / 96` and is verified strictly monotonic across `96–288` DPI (`100%–300%`):

- **Chrome**: `tab_bar_h = 40dp`, `command_bar_h = 36dp`, `status_bar_h = 28dp`, `find_bar_h = 42dp`, `find_bar_replace_h = 80dp`.
- **Ergonomic Hit Targets**: `min_hit_target = 32dp` (every interactive button, `+`/`×`, outline row, toolbar control, and task `checkbox_hit = 32dp` around `checkbox_visual = 18dp`).
- **Reading Measure & Responsive Breakpoints**: `outline_w = 248dp` (`outline_header_h = 36dp`, `outline_row_h = 34dp`), `reader_max_col_w = 740dp`, `reader_min_col_w = 320dp`, `reader_side_pad = 24dp`, `compact_tab_breakpoint = 720dp`, `outline_auto_collapse_w = 720dp`, `split_outline_auto_collapse_w = 880dp`, `min_window = 480×320dp`.

## Signature Surfaces
1. **Fluent Tab Strip (`40dp`)**: Left `☰ Outline` toggle, format-badged tabs (`MD`, `JSON`, `CSV`, `LOG`, `DIFF`, `YAML`, `TOML`, `TXT`), 1-click `Copy Rich` pill, and responsive `Reader | Split | Source` segmented control.
2. **Collapsible Document Outline (`248dp`)**: Extracts Markdown `#`–`######` headings plus JSON/YAML/TOML/Diff/CSV anchors, tracks scroll/cursor position, and auto-collapses cleanly below `720dp` (`880dp` in Split view).
3. **1-Click Copy Rich Text (`Ctrl+Shift+C`)**: Writes byte-exact Windows `CF_HTML` (Version:0.9) inline-styled HTML sourced from `SemanticPalette` alongside `CF_UNICODETEXT` fallback.
4. **CVE-2026-20841 Link Guard**: Strictly allows `http://`, `https://`, `mailto:`, `#anchor`, and safe relative document paths; blocks `file://`, `smb://`, UNC `\\`, `javascript:`, `data:`, `vbscript:`, and executable extensions across Reader clicks, HTML5 export, and `CF_HTML` copy.
