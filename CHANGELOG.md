# Changelog

All notable changes to NoteZero are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Upgraded `scripts/verify_guardrails.py` to enforce package identity (`notezero`), stale-brand checks, and CVE-2026-20841 link-guard test presence alongside `src/core/` zero-`unsafe`, zero `#[allow(...)]`, and `< 900` line limits.
- Added automated GitHub Release workflow (`.github/workflows/release.yml`) publishing stripped `notezero.exe` and `SHA256SUMS.txt` on `v*` tags, plus CI artifact upload and `cargo fmt --check` in `.github/workflows/ci.yml`.
- Added `LICENSE` (MIT), `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, PR template, and structured GitHub Issue templates.
- Expanded `AGENTS.md` and `README.md` with verified Windows 11 benchmarks, keyboard shortcuts, security details, and contributor/agent workflows.

### Fixed
- Removed leftover `*.rustypad.tmp` entry from `.gitignore` (replaced with `*.notezero.tmp`).

## [0.1.0] - 2026-12-15

### Added
- **Pure Windows 11 Fluent (Light Mica) & Dark Mica UI**: native DWM Mica backdrop, rounded corners, owner-drawn double-buffered Fluent tab strip, ClearType GDI Reader View, automatic status pills in tables, and dark-mode-aware status bar.
- **Collapsible Document Outline Sidebar (`Ctrl+Shift+O`)**: 210px native Win32 sidebar extracting Markdown `#`–`######` headings plus JSON, YAML, TOML, Diff/Patch, and CSV/TSV anchors with live active-item tracking across Reader, Split, and Source views.
- **1-Click Copy Rich Text (`Ctrl+Shift+C`)**: inline-styled Windows `CF_HTML` (Version:0.9) clipboard export with `CF_UNICODETEXT` fallback for Word, Outlook, Teams, Notion, and Google Docs.
- **Multi-Format Reader View**: CommonMark + GFM (`pulldown-cmark`), GFM Callout Alerts, YAML frontmatter tables, JSON/JSONL validation & pretty-printing, RFC-4180 CSV/TSV tables with proportional column widths, `.log` level coloring, `.diff`/`.patch` hunks, YAML/TOML, clickable task checkboxes, LLM paste unescaper (`Ctrl+Shift+V`), and XSS-safe standalone HTML5 export (`Ctrl+E`).
- **CVE-2026-20841 Link Guard**: strict allowlist (`http://`, `https://`, `mailto:`, `#anchor`, safe relative paths) blocking `file://`, `smb://`, UNC, `javascript:`, `data:`, `vbscript:`, and executable targets across Reader clicks, HTML5 export, and `CF_HTML` copy.
- **Full Windows 11 Notepad Parity**: UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI, CRLF/LF/CR conversion, `.LOG` auto-timestamp, crash-safe atomic save (`MoveFileExW`), external file reload, inline Find & Replace, drag-and-drop, and `%APPDATA%\NoteZero\notezero.ini` persistence.
- **Large-File Optimization**: eliminated UI freezes and RAM spikes on 14.5 MB documents (~44.4 MB private memory).

### Changed
- Finalized project identity as **NoteZero** (evolved from early internal prototypes previously named FerritePad and RustyPad).
