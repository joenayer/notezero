<p align="center"><img src="assets/hero.svg" alt="NoteZero — Sub-1 MiB native Windows and Linux Notepad replacement" width="100%" /></p>

# NoteZero

[![CI](https://github.com/joenayer/notezero/actions/workflows/ci.yml/badge.svg)](https://github.com/joenayer/notezero/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/joenayer/notezero?include_prereleases&label=release)](https://github.com/joenayer/notezero/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-0067C0.svg)](LICENSE)
[![Platform: Windows & Linux](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20x64-0078D4.svg)](#build-from-source)

**A sub-1 MiB native Windows 10/11 & Linux Notepad replacement and universal file reader — written in Rust (Win32 + GTK 3) with zero Electron, zero WebView2, zero telemetry, and zero `unsafe` in core.**

NoteZero `v1.7.0` ships as a single standalone **sub-1 MiB** native executable on both **Windows x64 (`989.0 KiB`)** and **Linux x64 (`763.4 KiB`, zero-crate GTK 3 on X11 & Wayland)**. Opening multiple files from Explorer or the shell automatically forwards them into tabs in **one single process** (`2.8 MB` Private Memory for 5 open files vs. `40.5 MB` for Windows 11 Notepad — or pass `--new-window` / `-n` for separate windows). It pairs native startup speed and low memory overhead with a **Fluent 2 Design System** (`System`, `Light Mica`, `Dark Mica`, `Warm Paper`, dynamic `gdiplus.dll` anti-aliased vector rendering, WCAG-clamped DWM accent, Per-Monitor V2 DPI scaling), **Portable Mode** (`--portable` or `portable.txt`), **Native Command Palette (`Ctrl+K`)**, **Native Go To Line Modal (`Ctrl+G`)**, **Syntax-Highlighted Code Blocks**, **Follow File (Tail)**, **AI Output Cleanup & JSON Formatter**, **Instant Large-File Open** (`5 MB` in `~127 ms`, `20 MB` in `~166 ms`), a **43-extension / 13-format (incl. OneNote `.one`/`.onepkg`) Universal Reader**, **Document Outline**, **Copy Rich Text (`CF_HTML`)**, and hardened **CVE-2026-20841** + offline CSP protection.


<p align="center"><img src="assets/benchmarks.svg" alt="NoteZero vs Windows 11 Notepad benchmark chart" width="100%" /></p>

## Verified Windows 11 Benchmarks (`v1.0.0` Baseline on Drive D)

Measured live on Windows 11 x64 (`144 DPI / 150%` scale, local SSD, stripped `x86_64-pc-windows-gnu` `notezero.exe` via `[System.Diagnostics.Process]::Start`). See [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) for full methodology and release progression.

| Metric | NoteZero `v1.0.0` (Measured) | Notes |
| --- | --- | --- |
| Standalone binary size | **989.0 KiB** Win64 (`1,012,736 B`) / **763.4 KiB** Linux x64 (`781,728 B`) | Single native binary, 0 WebView2 / Electron runtime |
| Single-instance 5-file RAM (Windows 11) | **1 process, 2.8 MB** Private (`15.41 MB` WS) | vs. Windows 11 Notepad **40.5 MB** (`39.4 MB` + `1.1 MB` COM Surrogate) |
| Empty startup (`--benchmark-exit`, 5 runs) | **115.5 ms** min / **159.5 ms** avg | Cold-launched native Win32 process |
| 5 MB `.txt` open (`5.13 MB`, 3 runs) | **121.6 ms** min / **127.4 ms** avg | Progressive hydration (`WM_SETREDRAW`) |
| 20 MB `.txt` open (`20.52 MB`, 3 runs) | **156.0 ms** min / **166.3 ms** avg | Progressive hydration (`13.3×` faster than `v0.2.1`) |
| Live memory & GDI handles | **2.75 MB** Private (`15.19 MB` WS), **44 → 44** GDI | Interactive Reader View (`Responding=True`, 0 leaks) |
| Core safety & test suite (`v1.7.0`) | **135/135** tests, **38/38** guardrails (`< 600L`/file), **0 `unsafe`** in core, **0 `.unwrap()`/`.expect()`** in `src/` | Enforced in CI via `CONSTRAINTS.md` & `scripts/verify_guardrails.py` |

## Feature & Benchmark Comparison

| Capability | NoteZero `v1.7.0` | Windows 11 Notepad | Markpad `v2.9.4` |
| --- | --- | --- | --- |
| Runtime & binary footprint | **Sub-1 MiB** single `.exe` (Rust + Win32, 0 WebView2/Electron) | ~151 MB MSIX (WinUI 3) | Web/runtime-backed Markdown desktop app |
| Instant Large-File Open (`5–20 MB`) | **Yes** (`~127 ms` 5 MB / `~166 ms` 20 MB; progressive hydration) | Slow on multi-MB wrap / ~155 MB RAM | Markdown-focused |
| Synchronized Split Scroll | **Yes** (bidirectional with anti-jitter lock) | No | Yes |
| 500 ms Scratchpad Recovery | **Yes** (continuous atomic `NZS1` journal + FNV-1a checksum) | Tab session restore | Yes |
| Auto-Save | **Yes** (idle-debounced, conflict-guarded) | No | Yes |
| Compare External Changes | **Yes** (`Compare with Disk` + Reload / Diff Tab / Keep Local prompt) | No | Yes |
| Native Unicode Math & Mermaid Cards | **Yes** (`$...$`/`$$...$$` Unicode TeX + pure-Rust Mermaid cards, zero CDN) | No | Yes (Web/JS rendering) |
| Print / Save as PDF | **Yes** (`Ctrl+P` zero-CDN `@media print` HTML export) | Yes | Yes |
| 19 Universal Formats | **Yes** (`.md`, `.csv`/`.tsv`, `.json`/`.jsonl`, `.yaml`/`.toml`, `.xml`/`.html`, `.env`/`.ini`/`.conf`, `.diff`/`.patch`, `.log`, `.txt`) | Plain text & basic Markdown | Markdown-focused |
| CVE-2026-20841 Link Guard & `.env` Secret Masking | **Yes** (strict link allowlist + `••••••••` masking across Reader, HTML5 & `CF_HTML`) | Patched via OS updates; no `.env` masking | N/A |
| Telemetry & AI upsells | **Zero** | Built-in | None / varies |

## Fluent 2 Design System

- **4 Theme Presets (`src/core/design_tokens.rs`)**: `System` (follows Windows light/dark live via `WM_SETTINGCHANGE`/`WM_THEMECHANGED`), `Light Mica`, `Dark Mica`, and `Warm Paper` — configured via the native Settings dialog (`Ctrl+,`) or `--theme light|dark|paper|system`.
- **Dynamic `gdiplus.dll` Vector Craft (`src/win32/fluent_draw.rs`)**: Runtime-loaded GDI+ with automatic GDI fallback for anti-aliased rounded tabs, segmented view pills, callout cards, status pills, checkboxes, and drag-scrollable overlay scrollbars.
- **WCAG-Clamped Windows DWM Accent**: Reads `HKCU\...\DWM\AccentColor` and clamps contrast automatically (`>= 7.0:1` primary text AAA, `>= 4.5:1` accents/alerts/pills AA, `>= 3.0:1` interactive strokes).
- **Per-Monitor V2 DPI Scaling**: Every chrome metric (`LayoutMetrics::for_dpi(dpi)`, `>= 32dp` hit targets, `WM_DPICHANGED`, `480×320dp` minimum window floor) and cached font (`Segoe UI Variable`, `Cascadia Mono`, `Segoe Fluent Icons`) scales across mixed-DPI displays.

## Universal Multi-Format Reader (19 File Types)

See [`docs/FILE_FORMATS.md`](docs/FILE_FORMATS.md) for the complete format matrix:

- **Markdown (`.md`, `.markdown`)**: CommonMark + GFM (`pulldown-cmark`), GFM Callout Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`), YAML frontmatter tables, status pills (`DONE`, `IN PROGRESS`, `BLOCKED`, `DRAFT`), clickable task checkboxes, native Unicode TeX math (`$...$` / `$$...$$`, currency-safe), and pure-Rust Mermaid summary cards.
- **Tables & Data (`.csv`, `.tsv`, `.json`, `.jsonl`)**: RFC-4180 CSV/TSV zebra tables with proportional widths and wide-table clamping, plus JSON/JSONL validation badges and pretty-printing.
- **Configs & Markup (`.yaml`, `.yml`, `.toml`, `.xml`, `.html`, `.htm`, `.env`, `.ini`, `.conf`)**: Structured key-value and literal non-executing markup views with screenshare-safe `.env`/config secret masking (`••••••••`) preserved in `Copy Rich Text` (`CF_HTML` + `CF_UNICODETEXT`) and print export.
- **Diffs, Logs & Plain Text (`.diff`, `.patch`, `.log`, `.txt`)**: Unified diff hunk coloring, soft-wrapped `.log` severity highlighting + `.LOG` auto-timestamping, and full Notepad encoding/newline parity (UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI, CRLF/LF/CR).
- **Workflow & Recovery**: Collapsible Document Outline (`Ctrl+Shift+O`), draggable Split View divider with bidirectional synchronized scroll, 1-click **Copy** pill on every Reader View code block, 1-click **Copy Rich Text (`CF_HTML`)** (`Ctrl+Shift+C`), middle-click tab close, `Ctrl+Mouse Wheel` zoom, LLM paste unescaper (`Ctrl+Shift+V`), 500 ms atomic `NZS1` scratchpad recovery, idle-debounced Auto-Save, `Compare with Disk`, and zero-CDN `Ctrl+P` Print / Save as PDF.

## 1-Command Windows 11 Installer & Explorer Integration (Zero Admin)

Installs `notezero.exe`, adds **"Open with NoteZero"** to the Windows 11 right-click menu, and registers NoteZero in **"Open with"** for all **19 supported file types** strictly under `HKCU:\Software\Classes` (zero UAC prompt, defaulting to `D:\notezero\notezero.exe`):

```powershell
# One-line SHA-256 verified Windows install from GitHub Releases (optional -InstallDir "D:\notezero" -Portable)
irm https://raw.githubusercontent.com/joenayer/notezero/main/scripts/install.ps1 | iex

# Full local install (binary + Explorer integration, optional -CreateStartMenuShortcut)
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_notezero.ps1 -SourceExe .\notezero.exe

# Or register Explorer context menu only (add -WhatIf for a dry run)
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_context_menu.ps1

# Uninstall Explorer integration cleanly (zero leftover keys)
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall_context_menu.ps1
```

## Keyboard Shortcuts

| Action | Shortcut |
| --- | --- |
| Command Palette (fuzzy commands, tabs & recent files) | `Ctrl+K` / `Ctrl+Shift+P` |
| Settings & Themes | `Ctrl+,` |
| Reader / Split / Source View | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| Toggle Reader View | `Ctrl+Shift+M` |
| Toggle Document Outline sidebar | `Ctrl+Shift+O` |
| Follow File (Live Tail) | `Ctrl+Shift+F` |
| Reopen Closed Tab | `Ctrl+Shift+T` |
| Clean AI Output / Pretty-Print JSON | `Ctrl+Shift+K` / `Ctrl+Shift+J` |
| Print / Save as PDF (zero-CDN) | `Ctrl+P` |
| Copy Rich Text (`CF_HTML` + plain text) | `Ctrl+Shift+C` |
| Paste Clean (LLM JSON/newline unescape) | `Ctrl+Shift+V` |
| Export XSS-safe standalone HTML5 | `Ctrl+E` |
| Cycle focus between Editor & Reader panes | `F6` |
| New tab / New window / Close tab | `Ctrl+N` (or `Ctrl+T`) / `Ctrl+Shift+N` / `Ctrl+W` (or Middle-Click tab) |
| Next tab / Previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Open / Save / Save As / Save All | `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` / `Ctrl+Alt+S` |
| Find / Replace / Find Next / Find Previous | `Ctrl+F` / `Ctrl+H` / `F3` / `Shift+F3` |
| Go to Line / Insert Time & Date | `Ctrl+G` / `F5` |
| Zoom In / Zoom Out / Reset Zoom | `Ctrl++` / `Ctrl+-` / `Ctrl+0` (or `Ctrl+Mouse Wheel`) |
| Toggle Word Wrap / Undo / Redo | `Alt+Z` / `Ctrl+Z` / `Ctrl+Y` |

## Security (CVE-2026-20841)

NoteZero mitigates Windows 11 Notepad's Markdown link execution vulnerability (**CVE-2026-20841**) in `src/core/security.rs`:

- **Strict Link Allowlist (`is_safe_link`)**: Permits only `http://`, `https://`, `mailto:`, `#anchor`, and safe relative document paths.
- **Blocked Payloads**: Rejects `file://`, `smb://`, UNC (`\\server\share`, `//server/share`), `javascript:`, `data:`, `vbscript:`, `ms-msdt:`, `search-ms:`, local drive paths, `..` traversal, control characters, NTFS Alternate Data Streams (`:`), trailing-dot/space `ShellExecuteW` bypasses (`payload.exe.`, `payload.bat `), and executable/dangerous extensions (`.exe`, `.bat`, `.ps1`, `.chm`, `.appref-ms`, `.diagcab`, `.mht`, `.mhtml`) across Reader clicks, HTML5 export, `Ctrl+P` print export, and `CF_HTML` clipboard copy.
- **Offline CSP & Atomic Temp Files**: Exported HTML includes strict offline `Content-Security-Policy` headers, and all atomic save/print operations use unique `create_new(true)` PID+sequence temp files (Rule 14).
- **Memory & Panic Safety**: `src/core/` is enforced at **0 `unsafe`** blocks and **0 panics/unwraps** in production code by `scripts/verify_guardrails.py`.

See [`SECURITY.md`](SECURITY.md) for vulnerability reporting instructions.

## CLI Usage

```bash
# Export any supported document to XSS-safe standalone HTML5 (Linux or Windows)
notezero --export-html fixtures/demo.md demo.html --dark

# GUI launch flags (Windows 10/11 & Linux GTK 3)
notezero Q1-Plan.md notes.json         # Opens in tabs inside the single running instance
notezero --new-window Q1-Plan.md       # Explicitly open a separate window (-n)
notezero --portable Q1-Plan.md         # Zero-registry portable mode (or place portable.txt beside binary)
notezero --theme paper Q1-Plan.md
notezero /A legacy_ansi.txt
notezero /W unicode_utf16.txt
notezero --benchmark-exit
```

## Build from Source

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt-get install -y gcc-mingw-w64-x86-64

# Format, Clippy (host + Windows x64), tests, guardrails, and Windows x64 release build
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings
cargo test --all-targets
python3 scripts/verify_guardrails.py
cargo build --release --target x86_64-pc-windows-gnu
# Output: target/x86_64-pc-windows-gnu/release/notezero.exe
```

Or run `make verify` to execute the full local verification gate.

## Documentation

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — `src/core/` vs `src/win32/` boundary, progressive large-file hydration, `NZS1` journal, design tokens, and SDLC guardrails.
- [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) — Reproducible benchmark methodology and verified `v0.2.1` → `v0.3.0` results.
- [`docs/FILE_FORMATS.md`](docs/FILE_FORMATS.md) — Universal 43-extension / 13-format (incl. OneNote `.one`/`.onepkg`) reader reference and `CF_HTML` workflow.
- [`DESIGN.md`](DESIGN.md) — 3-layer Fluent 2 design token specification and WCAG invariants.
- [`CONTRIBUTING.md`](CONTRIBUTING.md) & [`AGENTS.md`](AGENTS.md) — Contributor workflow and engineering invariants.

## License

MIT — see [`LICENSE`](LICENSE).
