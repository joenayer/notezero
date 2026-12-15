# RustyPad Brand Identity & Design Language

> **Oxidized Copper + Obsidian Slate / Warm Alabaster** — precision-engineered native Rust + Win32 craft for Windows 11.

---

## 1. Brand Positioning

RustyPad is an ultra-lightweight, memory-safe **Rust + native Win32** recreation of Windows 11 Notepad with a standardized multi-format **Reader View**. Its visual identity bridges two worlds:

- **Industrial Rust Precision**: Oxidized Warm Copper-Rust (`#D96B27`) signals systems-level reliability, zero-unsafe core engineering, and crisp mechanical responsiveness.
- **Editorial Calm**: Obsidian Slate (`#1E1F22`) in Dark Mode and Warm Alabaster (`#FAF8F5`) in Light Mode eliminate eye strain during long reading and editing sessions, letting typography, structured tables, and semantic format badges lead.

---

## 2. Semantic Color Tokens

Every surface, border, text role, and accent is defined as a pair of **Dark Mode** and **Light Mode** semantic tokens and mirrored identically across Win32 GDI (`src/win32/theme.rs`) and standalone HTML5 exports (`src/core/reader_html.rs`).

### Surfaces, Borders & Typography

| Semantic Token | Role | Dark Mode (Obsidian) | Light Mode (Alabaster) |
| :--- | :--- | :--- | :--- |
| `bg_surface` | Primary window & editor canvas | `#1E1F22` (Obsidian Slate) | `#FAF8F5` (Warm Alabaster) |
| `bg_elevated` | Tab strip, titlebar, Find bar, status bar | `#272A30` (Mica Charcoal) | `#F0ECE6` (Warm Stone) |
| `bg_card` | Code cards, inline code, table zebra stripes | `#23262C` | `#F5F2EC` |
| `border_subtle` | Hairlines, card outlines, table gridlines | `#343840` | `#DDD6CC` |
| `text_primary` | Headings, body copy, active tab label | `#F2F4F8` | `#1E1F22` |
| `text_secondary` | Metadata, inactive tabs, status bar, line comments | `#A6AEBC` | `#5C626E` |

### Semantic Accents & Tints

| Semantic Token | Role | Dark Mode | Light Mode |
| :--- | :--- | :--- | :--- |
| `accent_primary` | Links, active tab indicator, primary emphasis | `#D96B27` (Warm Copper-Rust) | `#C45A1B` (Warm Copper-Rust) |
| `accent_primary_hover` | Hover state / active pill fill | `#E57A35` | `#D96B27` (white `#FFFFFF` text) |
| `accent_primary_tint` | Callout `[!NOTE]` / `[!IMPORTANT]` surface tint | `#33241C` | `#FDF1E8` |
| `accent_warn` | Warnings, JSON/YAML/TOML badges, `[!WARNING]` | `#E5A93C` (Amber Gold) | `#B87D14` (pill `#E5A93C`) |
| `accent_warn_tint` | `[!WARNING]` card surface tint | `#332B1D` | `#FBF3E0` |
| `accent_success` | Valid badges, CSV/TSV pills, diff additions, `[!TIP]` | `#4D8B68` (Crisp Sage Green) | `#357350` (pill `#4D8B68`) |
| `accent_success_tint` | `[!TIP]` & diff-added surface tint | `#1D2D24` | `#E9F4EE` |
| `accent_danger` | Errors, invalid JSON, diff removals, `[!CAUTION]` | `#D94B4B` (Oxidized Crimson) | `#C03535` |
| `accent_danger_tint` | `[!CAUTION]` & diff-removed surface tint | `#331E1E` | `#FBECEC` |

---

## 3. Typography Scale

RustyPad uses Windows 11's native variable font stack with clean fallbacks for Windows 10 and cross-platform HTML exports:

- **Display Headings (H1–H2)**: `Segoe UI Variable Display` (fallback: `Segoe UI`, `system-ui`, `sans-serif`)
- **UI Chrome & Reader Body (H3–H6, Paragraphs, Tabs, Find Bar, Status Bar)**: `Segoe UI Variable Text` (fallback: `Segoe UI`, `system-ui`, `sans-serif`)
- **Source Editor, Code Cards, Inline Code, Logs & Diffs**: `Cascadia Code` (fallback: `Consolas`, `monospace`)

| Level | Base Size (100% Zoom) | Weight | Line Height / Spacing |
| :--- | :--- | :--- | :--- |
| H1 | `28 px` | `700` (Bold) | `1.3` + subtle bottom divider (`border_subtle`) |
| H2 | `22 px` | `700` (Bold) | `1.3` + subtle bottom divider (`border_subtle`) |
| H3 | `18 px` | `600` (SemiBold) | `1.35` |
| H4–H6 | `16 px` | `600` (SemiBold) | `1.35` |
| Body | `15 px` | `400` (Regular) | `1.65` (centered reading column `320 px`–`780 px`) |
| Inline & Fenced Code | `13.5 px` | `400` (Regular) | `Cascadia Code` / `Consolas` |
| UI Tab / Find / Badge | `12 px`–`13 px` | `400` / `600` | ClearType (`CLEARTYPE_QUALITY = 5`) |

---

## 4. Format Badge Pill Semantics

Each tab displays a compact rounded format pill (`4 px` radius) color-coded by document type so users can scan open files at a glance:

| Format Badge | File Types | Pill Fill | Pill Text |
| :--- | :--- | :--- | :--- |
| `MD` | `.md`, `.markdown` | Warm Copper-Rust `#D96B27` | `#FFFFFF` |
| `CSV` / `TSV` | `.csv`, `.tsv` | Crisp Sage Green `#4D8B68` | `#FFFFFF` |
| `JSON` / `YAML` / `TOML` | `.json`, `.jsonl`, `.yaml`, `.yml`, `.toml` | Amber Gold `#E5A93C` | `#1E1F22` |
| `LOG` | `.log` | Slate Amber `#D98A2B` | `#1E1F22` |
| `DIFF` | `.diff`, `.patch` | Copper-Teal `#4D8B68` (accent `#D96B27` hunks) | `#FFFFFF` |
| `TXT` | Plain text / untitled | `bg_card` (`#23262C` / `#F5F2EC`) | `text_secondary` |

---

## 5. Tab Strip & `Reader | Split | Source` Segmented Pill

- **Height**: `38 px` double-buffered owner-drawn GDI strip over `bg_elevated` (`#272A30` / `#F0ECE6`).
- **Active Tab**: Filled with `bg_surface` (`#1E1F22` / `#FAF8F5`) so it merges seamlessly into the canvas, crowned with a **`2 px` Warm Copper-Rust (`#D96B27`) top accent bar**.
- **Dirty Indicator**: Subtle `●` prefix before the tab title when unsaved changes exist.
- **Segmented Mode Pill**: Anchored on the right inside a subtle rounded track (`bg_card` + `border_subtle`).
  - Active segment (`Reader`, `Split`, or `Source`) uses **Warm Copper-Rust `#D96B27`** fill with crisp `#FFFFFF` SemiBold text.
  - Responsive collapse below `560 px` window width (`Read | Split | Src`).

---

## 6. GFM Callout Alert Cards

GitHub-Flavored Markdown callouts render as rounded cards with a `4 px` semantic left accent bar, bold semantic title, and a subtle tinted card fill:

| Callout | Accent Bar & Title | Surface Tint (Dark / Light) |
| :--- | :--- | :--- |
| `[!NOTE]` | Warm Copper-Rust (`#D96B27` / `#C45A1B`) | `#33241C` / `#FDF1E8` |
| `[!TIP]` | Crisp Sage Green (`#4D8B68` / `#357350`) | `#1D2D24` / `#E9F4EE` |
| `[!IMPORTANT]` | Bright Copper (`#E57A35` / `#D96B27`) | `#33241C` / `#FDF1E8` |
| `[!WARNING]` | Amber Gold (`#E5A93C` / `#B87D14`) | `#332B1D` / `#FBF3E0` |
| `[!CAUTION]` | Oxidized Crimson (`#D94B4B` / `#C03535`) | `#331E1E` / `#FBECEC` |

---

## 7. Iconography & Brand Assets

All brand assets live under `assets/`:

- **`assets/rustypad-icon.svg`**: Master vector emblem — Obsidian Slate squircle (`#1E1F22` → `#272A30`) with subtle `#343840` rim, folded Warm Alabaster document page (`#FAF8F5`) with dog-ear crease, oxidized Warm Copper-Rust (`#D96B27` → `#E5A93C`) fountain-pen nib, and precision Rust gear-tooth arc.
- **`assets/rustypad.ico`**: Multi-resolution Windows icon (`16×16`, `32×32`, `48×48`, `256×256` PNG-in-ICO) generated directly from the brand geometry for Explorer, taskbar, and Alt-Tab crispness at 100%–200% DPI.
- **`assets/social-preview.svg`**: `1280×640` repository social preview banner combining the Obsidian Slate canvas, RustyPad emblem, wordmark, and verified Windows 11 performance metric pills.

---

## 8. Win32 GDI Implementation Notes

- **Color Encoding**: Win32 `COLORREF` uses `0x00BBGGRR` byte order via `theme::rgb(r, g, b)`.
- **Flicker-Free Rendering**: Tab bar, Reader View, and Status Bar all paint into an offscreen compatible memory DC (`CreateCompatibleDC` + `CreateCompatibleBitmap`) and blit once via `BitBlt(..., SRCCOPY)`.
- **DWM Immersive Dark Titlebar**: Dynamically binds `DwmSetWindowAttribute` from `dwmapi.dll` with attribute `20` (`DWMWA_USE_IMMERSIVE_DARK_MODE`, fallback `19`).
- **Font Resolution**: `theme::resolve_font_face` checks installed GDI font families via `EnumFontFamiliesExW` so Windows 11 uses `Segoe UI Variable Text`, `Segoe UI Variable Display`, and `Cascadia Code` natively while older Windows 10 builds fall back cleanly to `Segoe UI` and `Consolas`.
