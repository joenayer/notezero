# NoteZero

[![CI](https://github.com/joenayer/notezero/actions/workflows/ci.yml/badge.svg)](https://github.com/joenayer/notezero/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/joenayer/notezero?include_prereleases&label=release)](https://github.com/joenayer/notezero/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-0067C0.svg)](LICENSE)
[![Platform: Windows 11](https://img.shields.io/badge/platform-Windows%2011%20x64-0078D4.svg)](#build-from-source)

**The 690 KB Windows 11 Notepad for the agentic era — zero bloat, zero Electron, zero telemetry, zero unsafe.**

NoteZero is an ultra-lightweight, memory-safe **Rust + native Win32** replacement for Windows 11 Notepad. It ships as a single standalone ~690 KB `.exe` with Pure Windows 11 Fluent (Light & Dark Mica) styling, a collapsible Document Outline sidebar, 1-click Copy Rich Text (`CF_HTML`), a multi-format Reader View, and built-in **CVE-2026-20841** link protection.

## Verified Windows 11 Benchmarks

Measured live on Windows 11 x64 (`v0.1.0` `notezero.exe`, **715,776 bytes / 699.0 KB** stripped standalone binary):

| Metric | Windows 11 Notepad | NoteZero (Rust + Win32) |
| --- | --- | --- |
| Deployed footprint | ~151 MB (MSIX + WinUI/XAML) | **699.0 KB** single standalone `.exe` |
| Native startup (`--benchmark-exit`) | ~350–600 ms | **56.20 ms min / 67.90 ms avg** (5 runs) |
| Idle memory | ~45–60 MB Private | **2.13 MB Private / 13.19 MB Working Set** |
| Real Markdown doc (`Q1-Plan.md`) | ~50+ MB Private | **2.29 MB Private / 13.66 MB Working Set** |
| 14.5 MB large file | ~154.6 MB Private | **~44.4 MB Private** |
| Core memory safety (`src/core/`) | C++ / WinRT | **100% Safe Rust (`0 unsafe`, 47 tests)** |
| Telemetry & AI upsells | Built-in | **Zero** |

## Feature Highlights

- **Pure Windows 11 Fluent (Light & Dark Mica)**: Hardware-native DWM Mica backdrop and rounded corners, `#FFFFFF` reading canvas, `#F3F5F9` Fluent chrome, `#F7F9FC` outline surface, `#0067C0` Fluent blue accents, soft blue GFM callouts, crisp zebra tables with automatic status pills (`DONE`, `IN PROGRESS`, `BLOCKED`, `DRAFT`, etc.), Per-Monitor V2 High-DPI font scaling, and ClearType Segoe UI typography.
- **Collapsible Document Outline Sidebar (`Ctrl+Shift+O`)**: 210px native Win32 sidebar powered by a 100% safe-Rust extractor supporting Markdown `#`–`######` headings plus section/key anchors for JSON, YAML, TOML, Diff/Patch, and CSV/TSV. Click any item to jump across Reader, Split, and Source views with live active-item tracking.
- **Interactive Task Checkboxes, Crash-Proof Session Journal & Live Agent Reload**: Click GFM task checkboxes directly in Reader View (preserving scroll & `\r\n`), recover open tabs and unsaved drafts via atomic FNV-1a-checksummed `NZS1` session journaling (`%LOCALAPPDATA%\NoteZero\sessions\session.nzs`), and auto-reload external AI-agent edits live with non-blocking dirty-conflict status notices.
- **1-Click Copy Rich Text (`Ctrl+Shift+C`)**: Writes byte-exact Windows `CF_HTML` (Version:0.9) inline-styled HTML alongside a `CF_UNICODETEXT` plain-text fallback for clean pasting into Word, Outlook, Teams, Notion, and Google Docs.
- **Multi-Format Reader View**: CommonMark + GFM (`pulldown-cmark`), GFM Callout Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`), YAML frontmatter tables, JSON/JSONL validator & pretty-printer, RFC-4180 CSV/TSV tables with proportional column widths, `.log` level coloring, `.diff`/`.patch` hunks, YAML/TOML, clickable task checkboxes, LLM paste unescaper (`Ctrl+Shift+V`), and XSS-safe standalone HTML5 export (`Ctrl+E`).
- **Full Windows 11 Notepad Parity**: Multi-tab bar, UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI, CRLF/LF/CR conversion, `.LOG` auto-timestamp, crash-safe atomic save (`MoveFileExW`), external file reload, inline Find & Replace, drag-and-drop, and `%APPDATA%\NoteZero\notezero.ini` persistence.

## Keyboard Shortcuts

| Action | Shortcut |
| --- | --- |
| New tab / New window | `Ctrl+N` (or `Ctrl+T`) / `Ctrl+Shift+N` |
| Open / Save / Save As / Save All | `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` / `Ctrl+Alt+S` |
| Close tab / Next tab / Previous tab | `Ctrl+W` / `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Toggle Reader View | `Ctrl+Shift+M` |
| Toggle Document Outline sidebar | `Ctrl+Shift+O` |
| Copy Rich Text (`CF_HTML` + plain text) | `Ctrl+Shift+C` |
| Paste Clean (LLM JSON/newline unescape) | `Ctrl+Shift+V` |
| Export XSS-safe standalone HTML5 | `Ctrl+E` |
| Find / Replace / Find Next / Find Previous | `Ctrl+F` / `Ctrl+H` / `F3` / `Shift+F3` |
| Go to Line / Insert Time & Date | `Ctrl+G` / `F5` |
| Zoom In / Zoom Out / Reset Zoom | `Ctrl++` / `Ctrl+-` / `Ctrl+0` |
| Toggle Word Wrap | `Alt+Z` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Y` |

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

Or run `make verify` to execute the full local verification pipeline. See [`CONTRIBUTING.md`](CONTRIBUTING.md), [`AGENTS.md`](AGENTS.md), and [`DESIGN.md`](DESIGN.md) for engineering invariants and design tokens.

## License

MIT — see [`LICENSE`](LICENSE).
