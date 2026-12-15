# NoteZero

**The 690 KB Windows 11 Notepad for the agentic era — zero bloat, zero Electron, zero telemetry, zero unsafe.**

NoteZero is an ultra-lightweight, memory-safe **Rust + native Win32** replacement for Windows 11 Notepad featuring Pure Windows 11 Fluent (Light Mica) styling, a collapsible Document Outline sidebar, 1-click Copy Rich Text (`CF_HTML`), a multi-format Reader View, and built-in CVE-2026-20841 link protection.

## NoteZero vs. Windows 11 Notepad

| Metric | Windows 11 Notepad | NoteZero (Rust + Win32) |
|---|---|---|
| Deployed footprint | ~151 MB (MSIX + WinUI/XAML) | **~690 KB** single standalone `.exe` |
| Idle Private Memory | ~45–60 MB | **~2.1–2.5 MB** |
| 14.5 MB file Private Memory | ~154.6 MB | **~44.4 MB** |
| Cold startup | ~350–600 ms | **~42–60 ms** |
| Memory safety (`src/core/`) | C++ / WinRT | **100% Safe Rust (`0 unsafe`)** |
| Telemetry & AI upsells | Built-in | **Zero** |

## Highlights
- **Pure Windows 11 Fluent (Light Mica) + Dark Mode**: `#FFFFFF` reading canvas, `#F3F5F9` Fluent chrome, `#F7F9FC` outline surface, `#0067C0` Windows Fluent blue active tab indicator & accents, soft blue GFM callouts, crisp tables with automatic status pills, Segoe UI ClearType typography, and DWM Mica backdrop.
- **Collapsible Document Outline Sidebar (`Ctrl+Shift+O`)**: 210px native Win32 left panel powered by a 100% safe-Rust extractor supporting Markdown `#`–`######` headings plus section/key anchors for JSON, YAML, TOML, Diff/Patch, and CSV/TSV. Click any item to jump across Reader, Split, and Source views with live active-item tracking.
- **1-Click Copy Rich Text (`Ctrl+Shift+C`)**: Copies inline-styled Fluent HTML in Windows `CF_HTML` (Version:0.9) format plus `CF_UNICODETEXT` plain-text fallback for clean pasting into Word, Outlook, Teams, Notion, and Google Docs.
- **Standardized Multi-Format Reader View**: CommonMark + GFM (`pulldown-cmark`), GFM Callout Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`), YAML frontmatter tables, JSON/JSONL validator & pretty-printer, RFC-4180 CSV/TSV tables with proportional column sizing, `.log` level coloring, `.diff`/`.patch` hunks, YAML/TOML, clickable task checkboxes, LLM paste cleaner (`Ctrl+Shift+V`), and XSS-safe standalone HTML5 export (`Ctrl+E`).
- **CVE-2026-20841 Link Guard**: Allows only `http://`, `https://`, `mailto:`, `#anchor`, and safe relative document paths; blocks `file://`, `smb://`, UNC `\\`, `javascript:`, `data:`, `vbscript:`, and executable extensions across Reader clicks, HTML5 export, and `CF_HTML` rich-text copy.
- **Full Notepad Parity**: UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI, CRLF/LF/CR conversion, `.LOG` auto-timestamp, crash-safe atomic save (`MoveFileExW`), external file auto-reload, inline Find & Replace, drag-and-drop, and `%APPDATA%\NoteZero\notezero.ini` persistence.

## CLI Usage
```bash
# Export any supported document to XSS-safe standalone HTML5 (Linux or Windows)
notezero --export-html fixtures/demo.md demo.html --dark

# Windows GUI launch flags
notezero.exe Q1-Plan.md notes.json
notezero.exe /A legacy_ansi.txt
notezero.exe /W unicode_utf16.txt
notezero.exe --benchmark-exit
```

## Build & Verify
```bash
make verify
```
