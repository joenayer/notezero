# Changelog

All notable changes to NoteZero are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
