# NoteZero Universal File Formats Reference

NoteZero turns raw text, data, config, and agent-generated files into instant, readable Windows 11 documents — with zero Electron, zero WebView2, and zero `unsafe` in `src/core/`.

Every supported format opens in under 60 ms, supports Per-Monitor DPI Fluent 2 typography (`Segoe UI Variable` + `Cascadia Mono`), and works across **Source**, **Split**, and **Reader** views.

---

## Supported File Formats

| Format | Extensions | Reader View Capabilities | Outline Anchors (`Ctrl+Shift+O`) |
| --- | --- | --- | --- |
| **Markdown** | `.md`, `.markdown` | CommonMark + GFM (`pulldown-cmark`), tables with automatic status pills (`DONE`, `IN PROGRESS`, `BLOCKED`, `DRAFT`), interactive clickable task checkboxes (`[ ]` / `[x]`), GFM Callout Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`), YAML frontmatter tables, fenced code blocks, and CVE-2026-20841 link protection | `#`–`######` headings with distinct H1–H6 indents |
| **CSV / TSV** | `.csv`, `.tsv` | RFC-4180 parser (quoted fields, embedded commas/newlines, escaped quotes) rendered as structured zebra-striped tables with proportional column widths, right-aligned numeric columns, and hard-clamped overflow handling for 10+ column sheets | Header & column anchors |
| **JSON / JSONL** | `.json`, `.jsonl` | Syntax validation badge (`Valid JSON`, `Valid JSONL` with record count, or `Invalid JSON` with error detail) plus deterministic pretty-printing | Top-level keys & sections |
| **YAML / TOML** | `.yaml`, `.yml`, `.toml` | Clean structured configuration presentation with preserved indentation, key-value hierarchy, and syntax-aware block styling | Top-level keys & `[table]` sections |
| **XML / HTML** | `.xml`, `.html` | Structured markup inspection with safe, non-executing text rendering (zero embedded browser engine, zero script execution) | Element & section markers |
| **Env / INI / Conf** | `.env`, `.ini`, `.conf` | Scannable key-value configuration view with **secret masking** for sensitive credentials (`*_KEY`, `*_SECRET`, `*_TOKEN`, `PASSWORD`, `AUTH`, etc.) so you can inspect or screen-share configs safely | `[section]` headers & keys |
| **Diff / Patch** | `.diff`, `.patch` | Unified diff renderer with distinct file header (`---` / `+++`), hunk header (`@@ ... @@`), added (`+`), removed (`-`), and context line styling plus `…` overflow clipping on long lines | Changed files & hunk anchors |
| **Log Files** | `.log` | Severity-level highlighting (`ERROR`/`FATAL`, `WARN`, `INFO`, `DEBUG`) for rapid incident triage, plus classic Windows Notepad `.LOG` first-line auto-timestamping | Timestamp / error markers |
| **Plain Text** | `.txt` (and any UTF-8/UTF-16/ANSI text file) | Full Windows 11 Notepad parity: UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1252 ANSI, CRLF/LF/CR conversion, word wrap, inline Find & Replace, Go to Line, and large-file fast paths | Line-based navigation (`Ctrl+G`) |

---

## Keyboard Shortcuts

### Core Navigation, Views & Formatting

| Action | Shortcut | Notes |
| --- | --- | --- |
| **Settings & Themes** | `Ctrl+,` | Switch between `System`, `Light Mica`, `Dark Mica`, and `Warm Paper` presets |
| **View Modes (Source / Split / Reader)** | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Switch instantly between raw Source (`Ctrl+1`), side-by-side Split (`Ctrl+2`), and formatted Reader (`Ctrl+3`) |
| **Toggle Reader View** | `Ctrl+Shift+M` | Quick toggle between Reader and Source |
| **Toggle Document Outline** | `Ctrl+Shift+O` | Show/hide the collapsible native Win32 outline sidebar with live active-item tracking |
| **Copy Rich Text (`CF_HTML`)** | `Ctrl+Shift+C` | Copy formatted HTML + plain-text fallback to the Windows clipboard |
| **Next / Previous Tab** | `Ctrl+Tab` / `Ctrl+Shift+Tab` | Cycle through open tabs (with horizontal tab scroll on overflow) |
| **Zoom Reset / In / Out** | `Ctrl+0` / `Ctrl++` / `Ctrl+-` | Per-monitor DPI-aware zoom scaling |

### Editing, Files & Export

| Action | Shortcut |
| --- | --- |
| New tab / New window | `Ctrl+N` (or `Ctrl+T`) / `Ctrl+Shift+N` |
| Open / Save / Save As / Save All | `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` / `Ctrl+Alt+S` |
| Close tab | `Ctrl+W` |
| Paste Clean (LLM JSON / `\n` unescaper) | `Ctrl+Shift+V` |
| Export XSS-safe standalone HTML5 | `Ctrl+E` |
| Find / Replace / Next / Previous | `Ctrl+F` / `Ctrl+H` / `F3` / `Shift+F3` |
| Go to Line / Insert Time & Date | `Ctrl+G` / `F5` |
| Toggle Word Wrap | `Alt+Z` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Y` |

---

## Copy Rich Text (`CF_HTML`) Workflow

When you press **`Ctrl+Shift+C`** (or click **Copy Rich** in the Fluent 2 Command Bar), NoteZero copies the active document in **two synchronized Windows clipboard formats** at once:

1. **`CF_HTML` (Version:0.9)**: Byte-exact `StartHTML`/`EndHTML`/`StartFragment`/`EndFragment` headers wrapping clean, inline-styled HTML generated from NoteZero's pure-Rust design tokens.
2. **`CF_UNICODETEXT`**: Plain-text fallback for terminals, code editors, and plain-text inputs.

### Why it matters
- **Paste cleanly anywhere**: Drop formatted headings, GFM callouts, zebra tables, status pills, and code blocks straight into **Microsoft Word**, **Outlook**, **Teams**, **Notion**, or **Google Docs** without losing layout or pasting raw Markdown syntax.
- **Safe by default (CVE-2026-20841)**: Every hyperlink passes through `src/core/security.rs` (`is_safe_link`) before entering the clipboard. Unsafe schemes (`file://`, `smb://`, UNC paths, `javascript:`, `data:`, `vbscript:`, `ms-msdt:`, executable targets) are stripped and neutralized automatically.
- **Theme-consistent**: Exported rich HTML uses NoteZero's semantic token palette rather than hardcoded ad-hoc colors, keeping contrast legible on light document canvases.

---

## Live Agent Reload & Crash-Proof Sessions

- **Live External Reload**: When an AI coding agent or CLI tool modifies a file open in NoteZero, unmodified tabs reload automatically while preserving scroll position and outline selection. If you have unsaved edits, NoteZero keeps your buffer intact and surfaces a non-blocking conflict notice in the status bar.
- **Crash-Proof Session Journal (`NZS1`)**: Open tabs, cursor positions, scroll offsets, and unsaved drafts are persisted atomically via `MoveFileExW` with a 64-bit FNV-1a integrity checksum under `%LOCALAPPDATA%\NoteZero\sessions\session.nzs`.
