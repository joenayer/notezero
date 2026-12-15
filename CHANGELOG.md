# Changelog

All notable changes to NoteZero are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0] - 2026-12-15

### Added
- **Anti-Aliased Fluent 2 GDI+ Vector Craft (`src/win32/fluent_draw.rs`)**: dynamically loaded `gdiplus.dll` with automatic GDI fallback powering anti-aliased rounded tabs, segmented view-mode pills, 6dp dirty indicators, callout cards with rounded-corner-clipped left accent bars, status pills, checkboxes, and outline selection pills.
- **Native Fluent 2 Settings Dialog (`src/win32/settings_dialog.rs`)**: DWM-themed, DPI-scaled modal Settings window (`Ctrl+,` or `⚙`) with live-apply and `notezero.ini` persistence for Theme (`System` / `Light Mica` / `Dark Mica` / `Warm Paper`), Accent (`Windows Accent` / `NoteZero Blue`), Default View Mode (`Reader` / `Split` / `Source`), Word Wrap, Document Outline, and Editor Font Size (`9pt`–`24pt` stepper + `Choose Font...`).
- **Draggable Split View Divider & Drag-Scrollable Overlay Scrollbars**: interactive `4dp` Split divider (`split_ratio` clamped `0.25..=0.75`, `IDC_SIZEWE`, double-click reset to `0.5`) and Windows 11 `3dp -> 6dp` hover/drag-scrollable overlay scrollbars for Reader View and Document Outline.
- **Native Windows 11 Keyboard Shortcuts**: `Ctrl+,` (Settings), `Ctrl+1/2/3` (Reader / Split / Source), `Ctrl+Shift+O` (Document Outline), `Ctrl+Shift+C` (Copy Rich Text `CF_HTML`), `Ctrl+Tab` / `Ctrl+Shift+Tab` (Next/Previous Tab), and `Ctrl+0` (Reset Zoom).
- **Universal `.env`/`.ini`/`.xml`/`.html`/`.csv`/`.log` Auto-Readers (`src/core/reader_structured.rs`, `src/core/reader_formats.rs`)**:
  - `EnvConfig` (`.env`, `.env.*`, `.ini`, `.conf`, `.properties`, `.cfg`) with `[Section]` H2 outline headings, `Key | Value` tables, summary badge, and screenshare-safe secret masking (`••••••••`).
  - `XmlMarkup` (`.xml`, `.svg`, `.csproj`, `.plist`, `.html`, `.htm`) with literal indented text (zero HTML/script execution), element count badge, outline anchors, and attribute tables.
  - Upgraded `.csv`/`.tsv` (delimiter-aware `rows × cols` badge + 40-row outline sections for large tables) and `.log` (live severity-count badge + capped first-30 Error/Fatal outline jump entries).
- **Zero-Admin Windows 11 Explorer Integration & File Formats Guide**: per-user `HKCU` context menu & "Open with" installer/uninstaller (`scripts/install_context_menu.ps1`, `scripts/uninstall_context_menu.ps1`) and `docs/FILE_FORMATS.md`.

### Fixed
- Avoided PowerShell wildcard expansion on `HKCU:\Software\Classes\*` in `scripts/install_context_menu.ps1` by creating registry keys via `[Microsoft.Win32.Registry]::CurrentUser.CreateSubKey()`.

## [0.1.1] - 2026-12-15

### Added
- **Fluent 2 Per-Monitor DPI Chrome Rewrite**: full `LayoutMetrics::for_dpi(dpi)` scaling across tab bar, command bar, outline sidebar, find bar, status bar, and Reader View (`>= 32dp` ergonomic hit targets, `WM_DPICHANGED`, `WM_GETMINMAXINFO` 480×320dp floor, `EM_SETMARGINS` 16dp, cached per-DPI `UiFonts` & `ReaderFonts` with `Segoe UI Variable`, `Cascadia Mono`, and `Segoe Fluent Icons`).
- **3-Layer Pure-Rust Design Tokens & Themes**: `System`, `Light Mica`, `Dark Mica`, and `Warm Paper` presets (`src/core/design_tokens.rs`) with WCAG-clamped Windows DWM system accent (`HKCU\...\DWM\AccentColor` `0xAABBGGRR`), live `WM_SETTINGCHANGE`/`WM_THEMECHANGED` listeners, and `--theme light|dark|paper|system` CLI flag.
- **Dark-Mode-Aware Fluent 2 Command Bar**: replaced the classic white Win32 `HMENU` bar with an owner-drawn `36dp` Command Bar (`File`, `Edit`, `View`, `Encoding`, `Help` + Settings gear) opening dark-mode-aware native `TrackPopupMenuEx` popups (`uxtheme.dll` ordinals 135/136 & `DarkMode_Explorer` child controls).
- **Native Multi-Resolution Fluent App Icon & PE Resources**: embedded `IDI_APP_ICON` (`assets/notezero.ico`) and `VERSIONINFO` (`assets/notezero.rc`) into `notezero.exe`, plus Windows 11 cold-start visual verification harness (`scripts/verify_visual_win11.ps1`).
- **Guardrails Rules 7–9**: enforced design-token color purity, centralized Win32 font creation in `src/win32/theme.rs`, and zero raw unscaled chrome pixel constants (`scripts/verify_guardrails.py`).

### Fixed
- **Break-UI Hardening**: strict tab clipping with horizontal tab scroll & middle-truncated filenames, hiding `[MD]` badge on narrow tabs `< 120dp`, responsive compact FindBar labels, Status Bar `DT_END_ELLIPSIS` + singular/plural + thousands separators, auto-collapsing Outline (`720dp`/`880dp`), distinct H1–H6 outline indents, hard-clamped 10+ column tables, `…` overflow clipping on code/diff/badge lines, $O(\log L)$ binary-search `fit_prefix_chars`, muted centered empty-document state, unmodified caret `Ln, Col` tracking, and safe GDI `HFONT` detachment via `WM_SETFONT` before deleting previous fonts on DPI/theme rebuilds.

## [0.1.0] - 2026-12-15

### Added
- **Pure Windows 11 Fluent (Light Mica) & Dark Mica UI**: native DWM Mica backdrop, rounded corners, owner-drawn double-buffered Fluent tab strip, ClearType GDI Reader View, automatic status pills in tables, Per-Monitor V2 High-DPI font scaling (`GetDpiForWindow`), and dark-mode-aware status bar with non-overlapping notice styling.
- **Collapsible Document Outline Sidebar (`Ctrl+Shift+O`)**: 210px native Win32 sidebar extracting Markdown `#`–`######` headings plus JSON, YAML, TOML, Diff/Patch, and CSV/TSV anchors with live active-item tracking across Reader, Split, and Source views.
- **Interactive Markdown Task Checkboxes**: pure-Rust strict GFM task-list prefix parser (`src/core/checkbox.rs`) supporting unordered, ordered, nested, and blockquoted tasks without mutating inline `[ ]`/`[x]` text, with scroll-preserving Reader View toggling and muted completed-task styling.
- **Crash-Proof Session Journal & Unsaved Draft Recovery**: length-prefixed `NZS1` binary/UTF-8 serializer with 64-bit FNV-1a integrity checksum (`src/core/session.rs`) and atomic `MoveFileExW` persistence under `%LOCALAPPDATA%\NoteZero\sessions\session.nzs` restoring open tabs, scroll offsets, cursor positions, and unsaved drafts.
- **Live External-Change Detection & Safe Auto-Reload**: tracks `(mtime_secs, mtime_nanos, size)` on focus (`WM_ACTIVATEAPP`) and a 2-second Win32 timer (`src/core/file_watch.rs`, `src/win32/file_watch.rs`) to auto-reload unmodified tabs while preserving scroll/outline and surfacing deduplicated non-blocking conflict/missing notices in the status bar.
- **1-Click Copy Rich Text (`Ctrl+Shift+C`)**: inline-styled Windows `CF_HTML` (Version:0.9) clipboard export with `CF_UNICODETEXT` fallback for Word, Outlook, Teams, Notion, and Google Docs.
- **Multi-Format Reader View**: CommonMark + GFM (`pulldown-cmark`), GFM Callout Alerts with exact dry-run wrapped height measurement, YAML frontmatter tables, JSON/JSONL validation & pretty-printing, RFC-4180 CSV/TSV tables with proportional column widths, `.log` level coloring, `.diff`/`.patch` hunks, YAML/TOML, LLM paste unescaper (`Ctrl+Shift+V`), and XSS-safe standalone HTML5 export (`Ctrl+E`).
- **CVE-2026-20841 Link Guard**: strict allowlist (`http://`, `https://`, `mailto:`, `#anchor`, safe relative paths) blocking `file://`, `smb://`, UNC, `javascript:`, `data:`, `vbscript:`, and executable targets across Reader clicks, HTML5 export, and `CF_HTML` copy.
- **Full Windows 11 Notepad Parity**: UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI, CRLF/LF/CR conversion, `.LOG` auto-timestamp, crash-safe atomic save (`MoveFileExW`), inline Find & Replace, drag-and-drop, and `%APPDATA%\NoteZero\notezero.ini` persistence.
- **Large-File Optimization**: eliminated UI freezes and RAM spikes on 14.5 MB documents (~44.4 MB private memory).
- **Agentic-Era Open-Source Engineering & CI/Release Automation**: 47/47 unit & integration tests, `scripts/verify_guardrails.py` (0 `unsafe` in `src/core/`, 0 `#[allow(...)]`, `< 900` lines/file, 0 stale brand leaks, CVE-2026-20841 test coverage), `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `LICENSE` (MIT), `SECURITY.md`, `CONTRIBUTING.md`, `AGENTS.md`, PR template, and YAML Issue templates.

### Fixed
- Fixed Markdown Outline anchor pollution from fenced `CodeBlock` lines by scoping code-block anchors to structured config formats (`JSON`, `YAML`, `TOML`).
- Fixed wrapped multi-line GFM Alert callout card clipping in Reader View via a `dry_run` layout measurement pass.
- Fixed status bar left/right text overlap on narrow windows using measured `GetTextExtentPoint32W` bounds + `DT_END_ELLIPSIS`.
- Fixed Per-Monitor V2 High-DPI font scaling in both the Win32 `EDIT` control and Reader View.
- Removed leftover `*.rustypad.tmp` entry from `.gitignore` (replaced with `*.notezero.tmp`).

### Changed
- Finalized project identity as **NoteZero** (evolved from early internal prototypes previously named FerritePad and RustyPad).
