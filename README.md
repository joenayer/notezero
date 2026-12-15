# NoteZero

[![CI](https://github.com/joenayer/notezero/actions/workflows/ci.yml/badge.svg)](https://github.com/joenayer/notezero/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/joenayer/notezero?include_prereleases&label=release)](https://github.com/joenayer/notezero/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-0067C0.svg)](LICENSE)
[![Platform: Windows 11](https://img.shields.io/badge/platform-Windows%2011%20x64-0078D4.svg)](#build-from-source)

**The 751.5 KB Windows 11 Notepad & universal file reader for the agentic era — zero bloat, zero Electron, zero WebView2, zero telemetry, zero `unsafe` in core.**

NoteZero is an ultra-lightweight, memory-safe **Rust + native Win32** replacement for Windows 11 Notepad. It ships as a single standalone **751.5 KB** `.exe` with a full **Fluent 2 Design System** (`System`, `Light Mica`, `Dark Mica`, `Warm Paper` + WCAG-clamped Windows DWM accent + Per-Monitor V2 DPI scaling), a **Universal Multi-Format Reader** (`.md`, `.csv`/`.tsv`, `.json`/`.jsonl`, `.yaml`/`.toml`, `.xml`/`.html`, `.env`/`.ini`/`.conf`, `.diff`/`.patch`, `.log`, `.txt`), a collapsible Document Outline sidebar, 1-click Copy Rich Text (`CF_HTML`), and built-in **CVE-2026-20841** link protection.

## Verified `v0.1.1` Windows 11 Benchmarks

Measured live on Windows 11 x64 (`v0.1.1` `notezero.exe`, **769,536 bytes / 751.5 KB** stripped standalone binary, 144 DPI / 150% scale):

| Metric | NoteZero `v0.1.1` (Rust + Win32) | Windows 11 Notepad (MSIX/WinUI) | WebView2 / Electron Editors |
| --- | --- | --- | --- |
| Deployed footprint | **751.5 KB** single `.exe` | ~151 MB | ~150–400+ MB |
| Warm startup (`--benchmark-exit`) | **50.3 ms** min (56.0 ms avg) | ~350–600 ms | ~800–2,500 ms |
| Cold startup (`--benchmark-exit`) | **95.9 ms** min (109.5 ms avg) | ~600–1,200 ms | ~1,500–4,000 ms |
| Real Markdown doc (`Q1-Plan.md`) | **2.59 MB** Private (14.37 MB WS) | ~50+ MB Private | ~150–300+ MB Private |
| Idle / large-file memory | **2.85 MB** idle / ~44.4 MB (14.5 MB file) | ~45–60 MB idle / **~155 MB** (14.5 MB file) | ~150+ MB idle / 300+ MB |
| Core memory safety (`src/core/`) | **100% Safe Rust (`0 unsafe`, 52 tests)** | C++ / WinRT | JS / C++ Chromium |
| Telemetry & AI upsells | **Zero** | Built-in | Varies |

## Fluent 2 Design System

NoteZero pairs Win32 speed with native Windows 11 craft:

- **4 Curated Theme Presets (`src/core/design_tokens.rs`)**: `System` (follows Windows light/dark live via `WM_SETTINGCHANGE`/`WM_THEMECHANGED`), `Light Mica`, `Dark Mica`, and `Warm Paper` — selectable in-app (`Ctrl+,`) or via `--theme light|dark|paper|system`.
- **WCAG-Clamped Windows DWM Accent**: Reads your live Windows accent color (`HKCU\...\DWM\AccentColor`) and clamps contrast automatically against every surface token for WCAG 2.1 readability.
- **Per-Monitor V2 DPI Scaling**: Every chrome dimension (`LayoutMetrics::for_dpi(dpi)`, `>= 32dp` ergonomic hit targets, `WM_DPICHANGED`, `WM_GETMINMAXINFO` 480×320dp floor) and cached font (`Segoe UI Variable`, `Cascadia Mono`, `Segoe Fluent Icons`) scales crisply across mixed-DPI monitors.
- **Dark-Mode-Aware Fluent 2 Command Bar**: Owner-drawn `36dp` native Command Bar (`File`, `Edit`, `View`, `Encoding`, `Help` + Settings) with dark-mode-aware native popup menus (`uxtheme.dll` + `DarkMode_Explorer`) and an embedded multi-resolution Fluent app icon.

## Universal Multi-Format Reader

Open any developer, data, config, or AI-agent output file and read it cleanly without launching a browser or IDE — see the full **[Universal File Formats Reference (`docs/FILE_FORMATS.md`)](docs/FILE_FORMATS.md)**:

- **Markdown (`.md`, `.markdown`)**: CommonMark + GFM (`pulldown-cmark`), GFM Callout Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`), YAML frontmatter tables, automatic table status pills (`DONE`, `IN PROGRESS`, `BLOCKED`, `DRAFT`), and **interactive clickable task checkboxes**.
- **Tables & Data (`.csv`, `.tsv`, `.json`, `.jsonl`)**: RFC-4180 CSV/TSV zebra tables with proportional widths and 10+ column clamping, plus JSON/JSONL validation badges and pretty-printing.
- **Configs & Secrets (`.yaml`, `.yml`, `.toml`, `.xml`, `.html`, `.env`, `.ini`, `.conf`)**: Structured key-value readability with secret masking for `.env`/config credentials and zero script execution.
- **Diffs, Logs & Plain Text (`.diff`, `.patch`, `.log`, `.txt`)**: Unified diff hunk coloring, `.log` severity highlighting + `.LOG` auto-timestamping, and full Windows 11 Notepad parity (UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI, CRLF/LF/CR conversion, inline Find & Replace, drag-and-drop).
- **Agentic Productivity**: Collapsible Document Outline (`Ctrl+Shift+O`), 1-click **Copy Rich Text (`CF_HTML`)** (`Ctrl+Shift+C`) for clean pasting into Word/Outlook/Teams/Notion/Google Docs, LLM paste unescaper (`Ctrl+Shift+V`), crash-proof FNV-1a-checksummed `NZS1` session journal, and live external auto-reload when AI agents edit files on disk.

## 1-Command Windows 11 Explorer Integration (Zero Admin)

Add **"Open with NoteZero"** to the Windows 11 right-click menu and register NoteZero in the **"Open with"** list for all 17 supported file types — strictly under `HKCU:\Software\Classes` (zero Administrator/UAC prompt, defaulting to Drive D at `D:\notezero\notezero.exe`):

```powershell
# Install (defaults to D:\notezero\notezero.exe; add -WhatIf for a dry run)
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_context_menu.ps1

# Custom path example
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_context_menu.ps1 -ExePath "D:\tools\notezero\notezero.exe"

# Uninstall cleanly (zero leftover keys)
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall_context_menu.ps1
```

## Keyboard Shortcuts

| Action | Shortcut |
| --- | --- |
| Settings & Themes | `Ctrl+,` |
| Source / Split / Reader View | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| Toggle Reader View | `Ctrl+Shift+M` |
| Toggle Document Outline sidebar | `Ctrl+Shift+O` |
| Copy Rich Text (`CF_HTML` + plain text) | `Ctrl+Shift+C` |
| Paste Clean (LLM JSON/newline unescape) | `Ctrl+Shift+V` |
| Export XSS-safe standalone HTML5 | `Ctrl+E` |
| New tab / New window / Close tab | `Ctrl+N` (or `Ctrl+T`) / `Ctrl+Shift+N` / `Ctrl+W` |
| Next tab / Previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Open / Save / Save As / Save All | `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` / `Ctrl+Alt+S` |
| Find / Replace / Find Next / Find Previous | `Ctrl+F` / `Ctrl+H` / `F3` / `Shift+F3` |
| Go to Line / Insert Time & Date | `Ctrl+G` / `F5` |
| Zoom In / Zoom Out / Reset Zoom | `Ctrl++` / `Ctrl+-` / `Ctrl+0` |
| Toggle Word Wrap / Undo / Redo | `Alt+Z` / `Ctrl+Z` / `Ctrl+Y` |

## Security (CVE-2026-20841)

NoteZero mitigates Windows 11 Notepad's Markdown link execution vulnerability (**CVE-2026-20841**) at the core parser/sanitizer layer (`src/core/security.rs`):

- **Strict Link Allowlist (`is_safe_link`)**: Permits only `http://`, `https://`, `mailto:`, `#anchor`, and safe relative document paths.
- **Blocked Payloads**: Rejects `file://`, `smb://`, UNC (`\\server\share`, `//server/share`), `javascript:`, `data:`, `vbscript:`, `ms-msdt:`, `search-ms:`, local drive paths, `..` traversal, control characters, and executable extensions across Reader clicks, HTML5 export, and `CF_HTML` clipboard copy.
- **Memory & XSS Safety**: `src/core/` is enforced at **0 `unsafe`** blocks, and all exported HTML is entity-escaped and tested against `fixtures/worst_case.md`.

See [`SECURITY.md`](SECURITY.md) for full details and vulnerability reporting instructions.

## CLI Usage

```bash
# Export any supported document to XSS-safe standalone HTML5 (Linux or Windows)
notezero --export-html fixtures/demo.md demo.html --dark

# Windows GUI launch flags
notezero.exe Q1-Plan.md notes.json
notezero.exe --theme paper Q1-Plan.md
notezero.exe /A legacy_ansi.txt
notezero.exe /W unicode_utf16.txt
notezero.exe --benchmark-exit
```

## Build from Source

### Cross-compile Windows x64 from Linux / WSL
```bash
rustup target add x86_64-pc-windows-gnu
sudo apt-get install -y gcc-mingw-w64-x86-64

# Run formatting, Clippy, unit/integration tests, guardrails, and Windows x64 release build
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
python3 scripts/verify_guardrails.py
cargo build --release --target x86_64-pc-windows-gnu
# Output: target/x86_64-pc-windows-gnu/release/notezero.exe
```

Or run `make verify` to execute the full local verification pipeline. See [`docs/FILE_FORMATS.md`](docs/FILE_FORMATS.md), [`CONTRIBUTING.md`](CONTRIBUTING.md), [`AGENTS.md`](AGENTS.md), and [`DESIGN.md`](DESIGN.md) for format details, engineering invariants, and design tokens.

## License

MIT — see [`LICENSE`](LICENSE).
