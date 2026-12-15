# FerritePad

Ultra-lightweight, memory-safe **Rust + native Win32** recreation of Windows 11 Notepad with 100% parity and a standardized multi-format **Reader View**.

## Highlights
- **100% Safe Rust Core (`src/core/`, zero `unsafe`)**:
  - **CVE-2026-20841 Link Guard**: Allows only `http://`, `https://`, `mailto:`, `#anchor`, and safe relative document paths; blocks `file://`, `smb://`, UNC `\\`, `javascript:`, `data:`, `vbscript:`, and executable extensions.
  - **Encodings & Line Endings**: UTF-8, UTF-8 BOM, UTF-16 LE/BE (full surrogate pairs), Windows-1252 ANSI with `lossy_ansi` detection, CRLF/LF/CR conversion, `.LOG` auto-timestamping, and live char/word/line/reading-time counters.
  - **Standardized Reader View**: CommonMark + GFM (`pulldown-cmark`), GFM Callout Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`), YAML frontmatter tables, JSON/JSONL validator & pretty-printer, RFC-4180 CSV/TSV tables, `.log` level coloring, `.diff`/`.patch` hunks, YAML/TOML, clickable task checkboxes, Outline/TOC, LLM paste cleaner, and XSS-safe standalone HTML5 export.
- **Native Win32 GUI (`src/win32/`)**:
  - Owner-drawn double-buffered tab strip with format badges (`[MD]`, `[JSON]`, `[CSV]`, `[LOG]`, `[DIFF]`, `[TXT]`) and responsive `Reader | Split | Source` segmented pill.
  - Inline Find & Replace bar with accessible UIA labels, Match Case, Wrap Around, and live match counter.
  - Windows 11 Light/Dark/System theme with DWM dark titlebar and owner-drawn dark status bar.
  - Crash-safe atomic saves (`MoveFileExW`), drag-and-drop, external file auto-reload, and full Windows 11 Notepad keyboard shortcuts.

## CLI Usage
```bash
# Export any supported document to XSS-safe standalone HTML5 (Linux or Windows)
ferritepad --export-html fixtures/demo.md demo.html --dark

# Windows GUI launch flags
ferritepad.exe file1.md file2.json
ferritepad.exe /A legacy_ansi.txt
ferritepad.exe /W unicode_utf16.txt
ferritepad.exe --benchmark-exit
```

## Build & Verify
```bash
make verify
```
