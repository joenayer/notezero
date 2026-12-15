<p align="center">
  <img src="assets/social-preview.svg" alt="RustyPad — Ultra-lightweight Rust + native Win32 Notepad & Multi-Format Reader" width="100%"/>
</p>

<h1 align="center">RustyPad</h1>

<p align="center">
  <strong>Ultra-lightweight, memory-safe Rust + native Win32 recreation of Windows 11 Notepad with a standardized multi-format Reader View.</strong>
</p>

<p align="center">
  <code>~675 KB Standalone .exe</code> ·
  <code>2.19 MB Live RAM</code> ·
  <code>~42 ms Cold Startup</code> ·
  <code>Zero Unsafe Core</code> ·
  <code>CVE-2026-20841 Guard</code>
</p>

---

## Verified Live Windows 11 Benchmarks

Measured live on Windows 11 (`x86_64`) against inbox **Windows 11 Notepad (`11.2609.11.0`)**:

| Metric | RustyPad (`rustypad.exe`) | Windows 11 Notepad (`11.2609.11.0`) | Advantage |
| :--- | :---: | :---: | :---: |
| **Deployed Footprint** | **~675 KB** (single standalone `.exe`) | `151.35 MB` (MSIX package) | **~224× smaller** |
| **Cold Startup Latency** | **41.55 – 57.68 ms** | ~300+ ms | **~5–7× faster** |
| **Idle Private Memory** | **2.10 MB** | ~65+ MB | **~30× less RAM** |
| **Markdown (`demo.md`) Private Memory** | **2.19 MB** | ~75+ MB | **~34× less RAM** |
| **14.51 MB Stress (`big_10mb.txt`)** | **44.38 MB PM · 1.35 s responsive** | `154.61 MB` PM | **3.5× less RAM** |
| **Runtime Dependencies** | **Zero** (pure Win32 GDI + `pulldown-cmark`) | WinUI 3 / Windows App SDK / WebView | Zero bloat |

---

## Standardized Multi-Format Reader View

Switch seamlessly between **`Reader | Split | Source`** using the Warm Copper-Rust segmented pill in the tab strip (or `Ctrl+Shift+M` / `Ctrl+Shift+S`). RustyPad automatically detects and formats structured documents without spawning a browser engine:

| Format | Extensions | Badge | Capabilities |
| :--- | :--- | :---: | :--- |
| **Markdown (GFM)** | `.md`, `.markdown` | `MD` | CommonMark + GFM tables with proportional column sizing, task checkboxes (clickable in-place), strikethrough, YAML frontmatter table, H1–H6 Outline/TOC, and all 5 GFM Callout Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`) |
| **Tabular Data** | `.csv`, `.tsv` | `CSV` / `TSV` | RFC-4180 parser with embedded newlines, quoted fields, row/column count badge, and zebra-striped GDI tables |
| **Structured Config** | `.json`, `.jsonl`, `.yaml`, `.toml` | `JSON` / `YAML` / `TOML` | Syntax validation badge, pretty-printed code cards, and structured property tables |
| **Logs** | `.log` | `LOG` | Level-aware semantic coloring (`FATAL`/`ERROR`, `WARN`, `INFO`, `DEBUG`) and `.LOG` auto-timestamping |
| **Patches & Diffs** | `.diff`, `.patch` | `DIFF` | Unified diff rendering with semantic addition/removal tints and Copper-Rust hunk headers |
| **Plain Text** | `.txt` | `TXT` | Full Win32 `EDIT` (`EM_SETLIMITTEXT(0)`), UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI, CRLF/LF/CR conversion, and LLM paste cleaner |

---

## Brand Identity & Design Language

RustyPad ships with a cohesive **Oxidized Copper + Obsidian Slate / Warm Alabaster** design system documented in [`DESIGN.md`](DESIGN.md) and mirrored identically across Win32 GDI (`src/win32/`) and standalone HTML5 exports (`src/core/reader_html.rs`):

- **Dark Mode**: Obsidian Slate (`#1E1F22`) canvas, Mica Charcoal (`#272A30`) tab strip & chrome, `#23262C` code cards, Warm Copper-Rust (`#D96B27`) active tab bar & segmented pill, and DWM immersive dark titlebar.
- **Light Mode**: Warm Alabaster (`#FAF8F5`) canvas, Warm Stone (`#F0ECE6`) tab strip, `#F5F2EC` cards, and Warm Copper-Rust (`#C45A1B` / `#D96B27`) accents.
- **Typography**: `Segoe UI Variable Display` / `Segoe UI Variable Text` (with `Segoe UI` fallback) for UI & editorial prose, paired with `Cascadia Code` (with `Consolas` fallback) for source editing, code cards, logs, and diffs.
- **Brand Assets**: Master vector icon ([`assets/rustypad-icon.svg`](assets/rustypad-icon.svg)), multi-resolution Windows icon ([`assets/rustypad.ico`](assets/rustypad.ico)), and social preview banner ([`assets/social-preview.svg`](assets/social-preview.svg)).

---

## Security: CVE-2026-20841 Link Guard & Zero-Unsafe Core

- **CVE-2026-20841 Protection (`src/core/security.rs`)**: Every link clicked in Reader View or emitted during HTML5 export is strictly validated against an explicit allowlist (`http://`, `https://`, `mailto:`, `#anchor`, and safe relative document paths). Dangerous schemes and targets (`file://`, `smb://`, UNC `\\server\share`, `javascript:`, `data:`, `vbscript:`, `.exe`/`.bat`/`.cmd`/`.ps1`/`.lnk`/`.msi`) are unconditionally blocked before `ShellExecuteW` or HTML rendering.
- **100% Safe Rust Core**: `src/core/` contains **zero `unsafe`** blocks, enforced automatically by `scripts/verify_guardrails.py`.
- **XSS-Safe Standalone HTML5 Export**: All text nodes and attributes are HTML-escaped and styled with self-contained inline CSS — no external CDN requests or scripts.
- **Crash-Safe Atomic Saves**: File writes use temporary sibling staging and atomic `MoveFileExW` replacement alongside external modification auto-reload on window activation.

---

## CLI & GUI Usage

```bash
# Export any supported document to XSS-safe standalone HTML5 (Linux or Windows)
rustypad --export-html fixtures/demo.md demo.html --dark
rustypad --export-html fixtures/demo.md demo-light.html

# Windows GUI launch flags
rustypad.exe file1.md file2.json
rustypad.exe /A legacy_ansi.txt
rustypad.exe /W unicode_utf16.txt
rustypad.exe --benchmark-exit
```

---

## Build & Verify

```bash
# Run full test suite, clippy (-D warnings), SDLC guardrails, and Windows x86_64 release build
make verify

# Or run individual checks:
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
cargo clippy --target x86_64-pc-windows-gnu -- -D warnings
python3 scripts/verify_guardrails.py
cargo build --release --target x86_64-pc-windows-gnu
```
