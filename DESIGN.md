# DESIGN.md — NoteZero Design System

**NoteZero** — *The 690 KB Windows 11 Notepad for the agentic era — zero bloat, zero Electron, zero telemetry, zero unsafe.*

## Aesthetic Direction: Pure Windows 11 Fluent (Light Mica)
NoteZero embraces native Windows 11 Fluent clarity: crisp hierarchy, generous reading measure (320px–780px centered column), zero visual noise, and instant GDI ClearType rendering with hardware-native DWM Mica backdrop (`DWMWA_SYSTEMBACKDROP_TYPE = 2`) and rounded corners (`DWMWA_WINDOW_CORNER_PREFERENCE = 2`).

## Color Tokens

| Token | Light Mica (Default) | Dark Mica | Usage |
|---|---|---|---|
| `window_bg` | `#FFFFFF` | `#1E1E1E` | Reading canvas & source editor |
| `tab_strip_bg` / `surface_bg` | `#F3F5F9` | `#202226` | Fluent tab chrome, Find bar & status bar |
| `outline_bg` | `#F7F9FC` | `#23262B` | Collapsible Document Outline left sidebar |
| `outline_active_bg` | `#E6F1FB` | `#1D344A` | Active Outline row highlight |
| `callout_bg` | `#F0F6FC` | `#1C2836` | Soft blue GFM Callout card surface |
| `accent` | `#0067C0` | `#60CDFF` | Active tab top indicator bar, active pills, links |
| `text_primary` | `#1B1F24` | `#EBEDF0` | Primary body & heading ink |
| `text_muted` | `#5B6572` | `#A0A8B2` | Metadata, status bar, deep sub-headings |
| `border` | `#E0E5EC` | `#3A3D44` | Hairline dividers & table borders |
| `code_bg` | `#F3F5F9` | `#2A2D33` | Inline code pills & fenced code cards |
| `table_stripe_bg` | `#F8FAFC` | `#24272C` | Alternating table row zebra fill |

### Status Pills (Automatic in Reader Tables)
- **Success** (`DONE`, `PASS`, `ACTIVE`, `SHIPPED`, `READY`, `ON TRACK`): `#DFF6DD` fill / `#0F7B0F` ink (Light), `#1C4228` / `#6CCB5F` (Dark).
- **Warning** (`IN PROGRESS`, `PENDING`, `WARN`, `WIP`, `REVIEW`, `AT RISK`): `#FFF4CE` fill / `#9D5D00` ink (Light), `#4A3A14` / `#FCE100` (Dark).
- **Error** (`BLOCKED`, `FAIL`, `ERROR`, `CRITICAL`, `DELAYED`): `#FDE7E9` fill / `#C42B1C` ink (Light), `#522024` / `#FF99A4` (Dark).
- **Info** (`INFO`, `DRAFT`, `PLANNED`, `NEW`, `TODO`, `OPEN`): `#E6F1FB` fill / `#0067C0` ink (Light), `#1D344A` / `#60CDFF` (Dark).

## Typography
- **UI & Reader Body**: `Segoe UI` (15px body, 28px H1, 22px H2, 18px H3, 16px H4, 13px tabs/outline, 12px status bar), ClearType anti-aliased and smoothly zoomable (25%–500%).
- **Code & Source Editor**: `Consolas` (13.5px Reader code, user-configurable Source font).

## Signature Surfaces
1. **Fluent Tab Strip (40px)**: Left `☰ Outline` toggle, format-badged tabs (`MD`, `JSON`, `CSV`, `LOG`, `DIFF`, `YAML`, `TOML`, `TXT`) with 2px `#0067C0` active accent bar, 1-click `Copy Rich` pill, and responsive `Reader | Split | Source` segmented control.
2. **Collapsible Document Outline (210px)**: Extracts Markdown `#`–`######` headings plus JSON/YAML/TOML/Diff/CSV anchors, tracks scroll/cursor position with a 3px Fluent blue left indicator pill, and jumps seamlessly across Reader, Split, and Source views (`Ctrl+Shift+O`).
3. **1-Click Copy Rich Text (`Ctrl+Shift+C`)**: Writes byte-exact Windows `CF_HTML` (Version:0.9) inline-styled HTML alongside `CF_UNICODETEXT` fallback with non-blocking status bar confirmation (`✓ Copied rich text`).
4. **CVE-2026-20841 Link Guard**: Strictly allows `http://`, `https://`, `mailto:`, `#anchor`, and safe relative document paths; blocks `file://`, `smb://`, UNC `\\`, `javascript:`, `data:`, `vbscript:`, and executable extensions across Reader clicks, HTML5 export, and `CF_HTML` copy.
