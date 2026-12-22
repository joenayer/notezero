# Changelog

All notable changes to NoteZero are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed
- **Linux GTK 3 External-Change Guard (#100)**: a clean tab now reloads when another program changes its file, keeping the caret and scroll position. A tab with unsaved edits is never reloaded; it shows one notice per change and a `[Changed on disk]` or `[Deleted on disk]` marker. Saving over a version the tab has not seen, saving a recovered draft, or picking an existing file in Save As now asks first, with Cancel as the default.

## [0.8.3-beta] - 2026-12-17

### Added
- **Non-Blocking Win32 Find-in-Files Worker (PR #50)**:
  - Added `pub cancelled: bool` and `search_directory_cancellable` in `src/core/find_in_files.rs` checking `AtomicBool` at directory, file, and per-match boundaries.
  - Extracted `src/win32/find_in_files_worker.rs` (`WM_APP_FIF_DONE`, `spawn_fif_search`, `drain_stale_fif_messages`, `WM_SETREDRAW`-batched listbox updates) and wired `src/win32/find_in_files_dialog.rs` with a live `Search`/`Cancel` button toggle, stale-generation guard, `Arc<[(PathBuf, String)]>` shared open-buffer snapshots, and leak-free teardown.
- **Linux GTK 3 Find+Replace Bar & `NZS1` Session Restore (PR #50)**:
  - Added collapsible 2-row Find+Replace bar (`Ctrl+F` Find only, `Ctrl+H` Find+Replace, `Esc` dismiss + focus editor) with `Replace` / `Replace All` backed by `core::search` and UTF-8 `char_to_byte`/`byte_to_char` mapping via zero-crate `dlsym` FFI.
  - Added `src/linux/session_io.rs` persisting open tabs, unsaved drafts, and caret byte offsets atomically (`sync_all` + `rename`) to `$XDG_CONFIG_HOME/notezero/session.nzs1` with portable-mode support and strict `--benchmark-exit` isolation.
- **Guardrail #33**: Codified Win32 async Find-in-Files worker (banning synchronous `search_directory(` on the UI thread), Linux Find+Replace, and Linux `NZS1` session parity (`33/33` guardrails, `179/179` tests, `844.5 KiB` Win64 PE, `607.8 KiB` Linux ELF, `11/11` Drive D E2E @ `47 ms` median cold start).

## [0.8.2-beta] - 2026-12-17

### Added
- **Win32 Wrapped Rich Reader Tables (PR #49)**:
  - Upgraded `PaintCtx::render_table` with dynamic wrapped row height measurement (`measure_row_height`) and rich cell rendering (`draw_rich_cell`), supporting multi-line wrapping, **bold**, *italic*, `code`, clickable `[links](url)`, and Find highlights inside tables while preserving status pills and alignment.
- **Core GFM Footnotes & Semantic Nested HTML Lists (PR #49)**:
  - Added zero-crate GFM footnotes (`[^id]` inline references + multi-line `[^id]: body` definitions) with 100% `IncrementalReaderCache` equivalence.
  - Upgraded standalone HTML export and `CF_HTML` rich clipboard output from flat `<ul>` with manual `"1. "` prefixes to semantic nested `<ol>` / `<ul>` lists.
- **Linux GTK 3 Daily-Driver Parity (PR #49)**:
  - Added 3-theme cycle (`Dark → Light → Paper`), live zoom (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`), tab cycling (`Ctrl+Tab`, `Ctrl+Shift+Tab`, `Ctrl+PageUp`/`PageDown`), `Shift+Enter` Find Prev, `Alt+Z` Word Wrap toggle, and semantic `diff_add`, `diff_del`, `diff_hunk`, and `log_warn` text tags.
- **Guardrail #32**: Codified Win32 single-pass sync, wrapped rich tables, `WM_MBUTTONDOWN` tab safety, HTML `<ol>`, footnotes, and Linux GTK 3 parity invariants (`32/32` guardrails, `178/178` tests, `840.5 KiB` Win64 PE, `593.8 KiB` Linux ELF, `11/11` Drive D E2E @ `50 ms` cold start).

### Improved & Fixed
- **Win32 Large-File Edit Sync & Tab Safety (PR #49)**:
  - Replaced double-allocation `read_edit_text` + `convert_line_ending` + $O(N)$ `utf16_offset_to_utf8_lf` in `sync_from_editor()` with single-pass `read_edit_text_lf(hwnd)` and `resolve_caret_byte`.
  - Required matching `WM_MBUTTONDOWN`/`WM_MBUTTONUP` tab hit before middle-click close, and preserved `dirty` text, `cursor_byte`, and `reader_scroll_y` in `ClosedTab` (`Ctrl+Shift+T`).

## [0.8.1-beta] - 2026-12-17

### Fixed
- **Windows 11 Win32 Hardening (PR #48)**:
  - Fixed closing Find in Files (`Ctrl+Shift+F`) terminating NoteZero by removing `PostQuitMessage(0)` from dialog `WM_DESTROY`.
  - Preserved Delta-style inline diff word highlights on cached Reader repaints via precomputed `diff_spans`.
  - Wired full Find Bar keyboard navigation (`Esc`, `Enter`/`Shift+Enter`, `Tab`/`Shift+Tab`, `Ctrl+A`, edit-local `Ctrl+C/V/X/Z/Del`) directly in the message loop.
  - Eliminated post-modal focus trap via `WM_SETFOCUS` forwarding to the editor.
  - Restored saved caret byte offsets during session restore and added live UTF-8 caret tracking for files `> 256 KiB`.
  - Cached Windows COM spellcheck scan results across Ignore clicks and corrected the Follow File shortcut label to `Ctrl+Alt+F`.
- **Zero-Crate Markdown Parser, Cache & Security (PR #48)**:
  - **Security (CVE-2026-20841)**: Blocked HTML-entity-encoded colons (`&#` and `&colon;`) before path/query/fragment separators in `is_safe_link`.
  - Eliminated quadratic/cubic ReDoS in `reader_md_inline.rs` using linear scan budgets, a `no_closer` bitmask, and full backtick-run skipping.
  - Capped blockquote recursion (`MAX_QUOTE_DEPTH = 32`), added multi-line reference link definitions, and hardened GFM table code-span pipe / escaped `\|` / Setext `---` parsing.
  - Unified indented fence tracking in `reader_math.rs` and unclosed `$$` chunking in `reader_cache.rs`.
- **Linux GTK 3 Parity (PR #48)**:
  - Added rich `GtkTextTag` Markdown/universal Reader rendering (`src/linux/reader_tags.rs`).
  - Wired window keyboard shortcuts (`Ctrl+S/Shift+S/O/N/W/F/Q/1/2/3`, `Esc`, `F11`), Close Tab (`×`), Find select+scroll, unsaved-changes `delete-event` prompt (`src/linux/actions.rs`), `--encoding` override, and exact buffer-change matching.
- **Guardrail #31**: Codified Win32 modal `PostQuitMessage(0)`, focus, parser depth, and Linux GTK parity invariants (`31/31` guardrails, `177/177` tests, `836.0 KiB` Win64 PE, `587.0 KiB` Linux ELF).

## [0.8.0-beta] - 2026-12-17

### Changed
- **P3 Zero-Crate Core & Incremental Reader AST Cache (PR #47)**:
  - Replaced `pulldown-cmark` with a zero-crate, zero-`HashMap`/`HashSet` CommonMark + GFM + Math + Alerts parser and `IncrementalReaderCache` (`>95%` chunk reuse on single-line edits in 10k-line documents).
  - Shrank stripped Win64 PE binary from `1,013.0 KiB` to `831.0 KiB` (`< 900 KiB` P3 target).

## [0.7.0-beta] - 2026-12-17

### Added
- **Storytold Parity Gaps G1–G4 (PR #46)**:
  - **G1**: Native Windows COM ISpellChecker integration (`src/win32/spellcheck_com.rs`) + prose-aware tokenizer.
  - **G2**: Workspace Folder Tree sidebar + `Ctrl+P` fuzzy quick-open (`src/core/workspace.rs`, `src/win32/workspace_ui.rs`).
  - **G3**: Zero-prompt session restore (`zero_prompt_session`).
  - **G4**: Delta-style inline word-diff highlighting (`src/core/inline_diff.rs`).

## [0.6.0-beta] - 2026-12-17

### Added
- **P0 Parity Complete — Find in Files, Line Bookmarks & Typora Focus/Typewriter Mode (PR #42)**:
  - **Find in Files (`Ctrl+Shift+F`)**: Multi-file recursive folder search with glob filtering, case/regex toggles, binary-file skipping, and clickable match navigation (`src/core/find_in_files.rs`, `src/win32/find_files_dialog.rs`).
  - **Line Bookmarks (`Ctrl+F2` / `F2` / `Shift+F2`)**: Per-tab line bookmarks with gutter indicators, next/prev cycling, and clear-all support (`src/core/bookmarks.rs`).
  - **Typora Focus Mode (`F8`) & Typewriter Mode (`F9`)**: Distraction-free active-paragraph dimming and vertical-center caret locking across Source & Reader modes.
- **P1 Parity Complete — Headless MCP Server, Macros, Split-View Compare & Multi-Cursor (PRs #43 & #44)**:
  - **Headless MCP Server (`--mcp`)**: Zero-dependency stdio JSON-RPC 2.0 (`2025-03-26`) Model Context Protocol server exposing 11 tools (`notezero_read_file`, `notezero_search_files`, `notezero_convert_markdown`, `notezero_format_json`, `notezero_clean_ai_output`, `notezero_line_ops`, `notezero_outline`, `notezero_stats`, `notezero_diff_files`, `notezero_run_macro`, `notezero_column_edit`) with static zero-allocation `MCP_TOOLS_LIST_JSON`.
  - **Macro Record/Playback (`.nzmacro`)**: Record, replay, replay-N-times, save, and load repeatable editing macros (`src/core/macros.rs`, `src/win32/macro_ui.rs`).
  - **Split-View Two-Document Compare & Clone to Other View**: Side-by-side unified diff viewer and tab cloning (`src/core/split_compare.rs`, `src/win32/compare_ui.rs`).
  - **Multi-Cursor & Rectangular Column Block Editing**: Add next occurrence (`Ctrl+Shift+L` / `Alt+Click`), column block selection, and synchronized multi-caret insertion/deletion (`src/core/multi_cursor.rs`, `src/win32/multicursor_ui.rs`).
- **P2 Parity Complete — Zero-Admin Default-App Installer, Drive D E2E Suite & Woodpecker CI (PR #45 + `c529f1b`)**:
  - **Zero-Admin Default-App Installer (`scripts/install_notezero.ps1`, `scripts/uninstall_context_menu.ps1`)**: Full HKCU `App Paths`, `RegisteredApplications`, `Capabilities\FileAssociations`, `OpenWithProgids`, Start Menu shortcut, and clean uninstall without UAC elevation.
  - **Automated Windows 11 Drive D E2E Smoke & Benchmark Suite (`scripts/e2e_drive_d.ps1`)**: 11/11 live checks verifying sub-1 MiB PE size, 50 ms median cold startup, 2.88 MB Reader RAM, 0 GDI/USER handle drift, 5 MB & 20 MB live opens, 11-tool `--mcp` stdio round-trips, and HKCU default-app registration.
  - **Woodpecker CI (`https://ci.jmcbinc.com/repos/6`)**: Active self-hosted CI pipeline running fmt, clippy (Linux + Win64), tests, 28/28 guardrails, and sub-1 MiB Win64 cross-compilation.

### Hardened & Guardrails
- **SDLC Guardrails 23–28 (`scripts/verify_guardrails.py`)**: Enforced UI-surface reachability for every `IDM_*` command (Rule 23), zero `std::process::Command` in `src/win32/` in favor of `ShellExecuteW`, and strict ASCII-only PowerShell 5.1 safety across all `scripts/*.ps1` (Rule 28).
- **Sub-1 MiB Win64 Budget Maintained**: Optimized `assets/notezero.ico` (`5,891` B) and zero-allocation static MCP metadata to keep the stripped Win64 release binary under `1,048,576` B (`~1,018 KiB`) with all P0–P2 features enabled.

## [1.7.0] - 2026-12-16

### Added
- **Notepad++ & Typora Editing Parity (`src/core/text_ops.rs`, `src/win32/text_actions.rs`, `tests/text_ops_tests.rs`, PR #34)**:
  - **Line Operations**: Duplicate Line/Selection (`Ctrl+D`), Move Lines Up (`Ctrl+Shift+Up`), Move Lines Down (`Ctrl+Shift+Down`), Sort Lines Ascending/Descending, Remove Duplicate Lines, Remove Empty Lines, and Trim Trailing Whitespace.
  - **Case Conversions**: UPPERCASE (`Ctrl+Shift+U`), lowercase (`Ctrl+Shift+L`), and Unicode-safe Title Case.
  - **Markdown Inline Formatting**: Smart-toggle Bold (`Ctrl+B`), Italic (`Ctrl+I`), and Inline Code (`Ctrl+Shift+E`).
  - **Per-Tab Read-Only Mode**: Toggleable via Edit menu and Command Palette (`Ctrl+K`); enforces `EM_SETREADONLY`, guards text and Reader checkbox mutations, and displays an `RO` badge in the status bar.
  - **Tab Right-Click Context Menu**: `WM_RBUTTONUP` on tabs with Close Tab, Close Other Tabs, Close Tabs to the Right, Copy File Path, and Open Containing Folder.
  - All 19 new commands wired end-to-end across Edit submenus, keyboard accelerators, and Command Palette (`120/120` total tests).

### Refactored
- **Status Bar Extraction (`src/win32/status_bar.rs`, `src/win32/menu.rs`, PR #34)**: Extracted the DPI-scaled dark-mode owner-drawn status bar into `src/win32/status_bar.rs` to keep `src/win32/menu.rs` well under the 600-line ceiling.

## [1.6.0] - 2026-12-16

### Performance
- **Zero-Allocation Case-Insensitive Search (`src/core/search.rs`, `tests/large_file_perf_tests.rs`, PR #32)**:
  - Replaced `O(N)` per-character heap `String` allocations (`Vec<(usize, usize, String)>`) in `find_all` with a zero-allocation ASCII fast path (`find_all_ascii_ci`) and a 2-buffer flat Unicode path (`find_all_unicode_ci`), accelerating the 5 MB case-insensitive search suite by ~50x (`3,967 ms -> < 80 ms` in debug tests) while preserving exact UTF-8 byte spans and Unicode whole-word boundaries.
  - Added TDD performance and Unicode whole-word regression tests (`115/115` total tests).

### Refactored & Guardrails
- **600-Line File Ceiling Ratchet (`src/core/json_fmt.rs`, `src/core/reader_formats.rs`, `scripts/verify_guardrails.py`, `CONSTRAINTS.md`, `AGENTS.md`, PR #32)**: Extracted the RFC 8259 `JsonParser` from `reader_formats.rs` (`601L -> 357L`) into `src/core/json_fmt.rs` (`246L`) and permanently ratcheted `MAX_LINES` from `650` down to `600` across all 72 Rust files.
- **Canonical Domain Glossary (`docs/GLOSSARY.md`, PR #32)**: Documented NoteZero's ubiquitous core types, invariants, and module ownership.

## [1.5.0] - 2026-12-16

### Added
- **Typed Platform-Independent CLI Contract (`src/core/cli.rs`, `src/main.rs`, `tests/cli_contract_tests.rs`, PR #30)**:
  - Added `--version` / `-V` (`notezero 1.5.0`), `--help` / `-h` / `/?`, `--` literal filename separator, and structured error reporting.
  - Extended `--export-html <input> <output>` to accept `--theme <light|dark|paper>` in addition to `--dark` via `export_html_with_palette`.
  - Attached parent Windows console (`AttachConsole(ATTACH_PARENT_PROCESS)`) exclusively on CLI commands so `--version`, `--help`, and `--export-html` print cleanly in PowerShell/CMD with zero console flash on GUI launches.
  - Added 3 CLI contract test suites (`113/113` total tests).

### Hardened
- **Release Workflow Parity (`.github/workflows/release.yml`, PR #30)**: Added Win64 Clippy (`-D warnings`), `vX.Y.Z` tag-vs-`Cargo.toml` version parity check, and the hard `< 1 MiB` (`< 1,048,576` B) binary size budget gate prior to publishing any GitHub Release.

## [1.4.0] - 2026-12-16

### Fixed & Hardened
- **Win32 Clipboard `HGLOBAL` Leak Prevention (`src/win32/commands_file.rs`, PR #28)**: Extracted `set_clipboard_bytes` so `GlobalAlloc(GMEM_MOVEABLE, ...)` handles are always freed via `GlobalFree` if `GlobalLock` or `SetClipboardData` fails (MSDN ownership semantics), eliminating duplicated unsafe allocation code across `copy_rich_to_clipboard` and `copy_text_to_clipboard`.
- **Honest Clipboard-Busy Status Feedback (`src/win32/app_pointer.rs`, `src/win32/commands.rs`, PR #28)**: Changed `copy_text_to_clipboard` to return `bool` and surfaced `"Clipboard busy — try again"` warnings on `ReaderHit::CopyCode` and Reader View `Ctrl+C` instead of falsely confirming a copy when the Win32 clipboard is locked by another process.

### Guardrails & Documentation
- **Guardrail Rule 17 (`scripts/verify_guardrails.py`, PR #28)**: Codified static verification that any `src/win32/` module calling `GlobalAlloc(` also includes `GlobalFree(` error-path cleanup.
- **Documentation Sync (`docs/ARCHITECTURE.md`, `CONSTRAINTS.md`, `AGENTS.md`, PR #28)**: Synchronized architecture, quality bar ratchets, and guardrail rules with `app_pointer.rs`, Rules 16–17, 110+ tests, and the verified `v1.3.0` Drive D baseline.

## [1.3.0] - 2026-12-15

### Added
- **Accessible Reader View Hover Tooltips (`src/core/agent_tools.rs`, `src/win32/app_pointer.rs`, PR #26)**: Hovering over Reader View links displays UTF-8-clamped URL previews (or `"Blocked untrusted link (CVE-2026-20841)"` before click), hovering over code block `Copy` pills displays `"Copy <lang> code block"`, and hovering over task checkboxes shows `"Toggle task checkbox"`. Clicking a blocked link now surfaces a status-bar warning.
- **Guardrail Rule 16 (`scripts/verify_guardrails.py`, `src/win32/commands.rs`, PR #26)**: Eliminated the last `.expect()` in `src/win32/commands.rs` via `get_or_insert_with()` and codified Rule 16 enforcing zero `.unwrap()`/`.expect()` across all production Rust files in `src/`.

### Performance
- **Zero-Clone Outline Painting (`src/win32/app_paint.rs`, PR #26)**: Eliminated per-frame `tab.outline.clone()` heap allocations during `WM_PAINT` via disjoint field borrows.
- **Dry-Run Copy Pill Skip (`src/win32/reader_blocks.rs`, PR #26)**: Gated `CodeBlock` `Copy` pill text measurement and layout behind `!self.dry_run` to skip wasted GDI `GetTextExtentPoint32W` calls on layout passes.

### Fixed & Refactored
- **Code Block Language Tag Clipping (`src/win32/reader_blocks.rs`, PR #26)**: Clipped long fenced code block language tags against the `Copy` pill left edge so narrow split panes or long fence tags never overlap the button.
- **`app_paint.rs` Decomposition (`src/win32/app_paint.rs`, `src/win32/app_pointer.rs`, PR #26)**: Split the 642-line `app_paint.rs` into focused painting (`197` lines) and pointer interaction (`475` lines) modules, dropping the largest `.rs` file in the repository to `601` lines.

## [1.2.0] - 2026-12-15

### Added
- **1-Click Code Block `Copy` Pill in Reader View (`src/win32/reader_blocks.rs`, `src/win32/reader_state.rs`, `src/win32/app_paint.rs`, `src/core/agent_tools.rs`, PR #24)**: Every fenced code block card now renders a Fluent 2 `Copy` pill in its top-right header with hand-cursor hover, 1-click clipboard copy, and line-count status feedback (`format_copy_code_notice`).
- **`Ctrl + Mouse Wheel` Zoom (`src/core/settings.rs`, `src/win32/app_events.rs`, PR #24)**: Added pure core `step_zoom()` (10% increments, precision touchpad sub-notch support, clamped `25%–500%`) wired to `WM_MOUSEWHEEL` + `MK_CONTROL` with live font/brush rebuild and status feedback.
- **Middle-Click Tab Close (`src/win32/app_paint.rs`, `src/win32/app_events.rs`, PR #24)**: Wired `WM_MBUTTONUP` on the Fluent tab bar to close any middle-clicked tab with dirty-tab save prompts preserved (Windows 11 Notepad parity).
- **CI Sub-1 MiB Binary Budget Gate & Quality Bar Contract (`.github/workflows/ci.yml`, `CONSTRAINTS.md`, `AGENTS.md`, PR #24)**: Enforced a hard `< 1,048,576` byte (`1 MiB`) Win64 release binary budget gate in GitHub Actions CI and codified all engineering thresholds in `CONSTRAINTS.md`.

## [1.1.0] - 2026-12-15

### Added
- **Native Fluent 2 Go To Line Modal (`Ctrl+G`, `src/win32/goto_dialog.rs`, `src/core/search.rs`, PR #22)**: Replaced the placeholder `MessageBox` stub with a DPI-aware, dark-mode modal dialog supporting `line` and `line:col` input, range clamping (`1..=total_lines`), inline validation, `Enter`/`Escape`/`Tab` navigation, and synchronized Source + Reader View jumping.
- **Full Reader Mode Keyboard Navigation (`src/win32/app_events.rs`, PR #22)**: Added `Up`, `Down`, `Home`, `End`, `PageUp`, and `PageDown` scrolling in Reader Mode synced to the editor position, plus `PageUp`/`PageDown` jump navigation and a non-actionable empty-state row in the Command Palette (`Ctrl+K`).
- **SDLC Guardrails Rules 14 & 15 (`scripts/verify_guardrails.py`, PRs #21 & #22)**:
  - **Rule 14**: Bans predictable static temp filenames (`.notezero.tmp`, `notezero_print.html`) in `src/`, enforcing unique `create_new(true)` temp files.
  - **Rule 15**: Ensures `IDM_EDIT_GOTO` delegates to `show_goto_line_dialog(self)` and never regresses to a placeholder stub.

### Security
- **Hardened CVE-2026-20841 Link Guard (`src/core/security.rs`, PR #21)**: Blocked Windows `ShellExecuteW` trailing-dot/space extension bypasses (`payload.exe.`, `payload.bat `), NTFS Alternate Data Streams (`:`), and `.chm`/`.appref-ms`/`.diagcab`/`.mht`/`.mhtml`.
- **Offline Content-Security-Policy on Exported HTML (`src/core/reader_html.rs`, PR #21)**: Emitted strict offline CSP (`default-src 'none'; style-src 'unsafe-inline';`) on standalone HTML5 exports and print-scoped CSP on `Ctrl+P` print exports.
- **TOCTOU-Safe Exclusive Temp Files (`src/win32/dialogs.rs`, `src/win32/parity_features.rs`, PR #21)**: Replaced predictable temp paths with exclusive `create_new(true)` PID+sequence temp files, atomic `save_settings`, private `%LOCALAPPDATA%\NoteZero\print_tmp` with automatic stale-file cleanup, and `GetLastError()` failure diagnostics.

### Performance
- **$O(\log L)$ Markdown Line Lookup (`src/core/reader_markdown.rs`, PR #21)**: Precomputed newline byte offsets with `partition_point` binary search, eliminating $O(N^2)$ line-number rescans on large Markdown documents.
- **Viewport-Culled Fenced Code Blocks (`src/win32/reader_blocks.rs`, PR #21)**: Skipped off-screen code lines before clipping, syntax tokenizing, and text measurement during `WM_PAINT`.

### Fixed
- **Keyboard Focus Integrity (`src/win32/app_events.rs`, `src/win32/commands.rs`, PR #22)**: Stopped `F6` and closing the Find bar (`IDC_FIND_CLOSE`) from moving keyboard focus to the hidden `Edit` control in pure Reader Mode.
- **Reader View Find Cycling (`src/win32/agent_ui.rs`, `src/win32/reader_state.rs`, `src/win32/reader_view.rs`, PR #22)**: Tracked `last_find_query` and `last_find_idx` so `F3` / `Shift+F3` cycles cleanly through every match (including multiple matches in one block) and honors pre-first-paint `pending_scroll_block`.
- **Reopen Closed Tab & File Open Filter (`src/win32/commands_file.rs`, `src/win32/dialogs.rs`, PR #21)**: Preserved encoding and only restored `follow_tail` when `open_file` succeeds; expanded `Ctrl+O` "All Supported" filter to all 19+ supported formats.

## [1.0.0] - 2026-12-15

### Added
- **Native Win32 Command Palette (`Ctrl+K` / `Ctrl+Shift+P`, `src/win32/palette_dialog.rs`, PR #20)**: Fluent 2 themed modal with live `fuzzy_score` filtering over all commands, open tabs, and MRU recent files, full `Up`/`Down`/`Enter`/`Escape` keyboard navigation, and post-close dispatch.
- **Syntax-Highlighted Fenced Code Blocks (`src/core/syntax.rs`, `src/win32/reader_blocks.rs`, PRs #18 & #19)**: Pure-Rust zero-dependency syntax tokenizer covering Rust, Python, JS/TS, JSON, SQL, Bash/PowerShell, C/C++, Go, TOML, and YAML with WCAG-compliant Light & Dark token palettes.
- **AI-Agent & Power-User Workflows (`src/core/agent_tools.rs`, `src/win32/agent_ui.rs`, PRs #18 & #19)**:
  - **Live File Tail / Follow Mode (`Ctrl+Shift+F`)** with auto-scroll on disk reload and `"Tail"` status bar badge.
  - **Reopen Closed Tab (`Ctrl+Shift+T`)** with 16-tab history stack and in-memory fallback.
  - **Clean AI Output (`Ctrl+Shift+K`)** stripping zero-width characters, trailing whitespace, excessive blank lines, escaped newlines, and chat preambles.
  - **Pretty-Print JSON (`Ctrl+Shift+J`)** pure-Rust zero-dependency 2-space JSON formatter with undo integration.
  - **In-Reader Find (`src/core/reader_search.rs`)** jumping directly to matching blocks in Reader View.
- **Keyboard Navigation & One-Click Installer**: `F6` pane focus cycling (`src/win32/app_events.rs`) and zero-admin Drive D installer (`scripts/install_notezero.ps1`).
- **Exhaustive Stress & Fuzz Test Suite (`tests/stress_fuzz_tests.rs`, 103 total tests)**: Covers 50k-line pipelines, pathological Markdown/Unicode/RTL/emoji, CVE-2026-20841 URL fuzzing, 20-language syntax highlighting, binary `NZS1` corruption resilience, and INI clamping.

### Changed
- **Modular Architecture & Strict Agentic-Era SDLC Guardrails (PRs #15–#20)**:
  - Decomposed all core and Win32 monoliths cleanly under a ratcheted **650-line** ceiling across all 67 Rust files (`docs/ARCHITECTURE.md`, `docs/BENCHMARKS.md`).
  - Codified **Guardrail Rule 12** (0 `.unwrap()`/`.expect()`/`panic!`/`todo!`/`unimplemented!` in `src/core/` production code) and **Guardrail Rule 13** (every `IDM_*` command in `src/win32/mod.rs` must be dispatched in `src/win32/commands.rs`).

## [0.3.0] - 2026-12-15

### Added
- **Instant Large-File Open & Reader Viewport Culling (`src/win32/large_file.rs`, PR #13)**:
  - Single-pass in-place ASCII CRLF→LF compaction & stats, zero-overhead Source-mode auto-routing (`> 256 KiB`), progressive 128 KiB initial / 512 KiB incremental `EDIT` hydration with tail-preserving `merge_hydrated_prefix`, capped 256 KiB Reader preview banner, and $O(\log B)$ Reader viewport culling.
- **Full Markpad-Parity Core Engines (`src/core/diff_engine.rs`, `src/core/math.rs`, `src/core/mermaid.rs`, `src/core/session.rs`, PR #12)**:
  - Pure safe-Rust unified diff engine (`compute_unified_diff`, `diff_document`), native Unicode TeX math renderer (`$...$` / `$$...$$`, literal currency `$19.99` safe), pure-Rust Mermaid diagram summary cards (zero Chromium/WebView2/CDN), and 500 ms `RecoveryScheduler`.
- **Markpad-Parity Win32 UI (`src/win32/parity_features.rs`, `src/core/sync_scroll.rs`, PR #14)**:
  - **Bidirectional Synchronized Split Scrolling** (`View → Sync Split Scroll` + Settings toggle) with `SyncScrollGuard` anti-jitter/anti-feedback lock.
  - **500 ms Continuous Unsaved Scratchpad Recovery** via `TIMER_RECOVERY` + atomic `NZS1` journal writes (zero disk writes when idle, preserves unhydrated tails).
  - **Idle-Debounced Automatic Saving** (`File → Auto-Save`, Settings toggle, status bar indicator) with conflict/modal guards and atomic writes.
  - **Compare External Changes** (`File → Compare with Disk` + upgraded `Yes: Reload | No: Compare in Diff Tab | Cancel: Keep Local` external-conflict prompt).
  - **Print / Save as PDF (`Ctrl+P`)** generating zero-CDN `@media print` HTML (`export_print_html`) with XSS-safe escaping, `.env` secret masking, and `PlainText` fallback.

## [0.2.1] - 2026-12-15

### Security
- **End-to-End `.env` Secret Masking on `Copy Rich Text` (`Ctrl+Shift+C`)**: wired `copy_rich_text()` in `src/win32/commands.rs` to `crate::core::reader::document_plain_text(&doc)` so `CF_UNICODETEXT` preserves `••••••••` secret masking alongside `CF_HTML` and standalone HTML5 export (never leaking raw `.env` secrets to the clipboard).

### Fixed
- **150%-DPI Visual Polish (`src/win32/*`)**:
  - Added `DT_NOPREFIX` to user-text `DrawTextW` calls across tables, Reader View, Document Outline, tab bar, status bar, and Settings controls so literal `&` characters never get swallowed as mnemonics.
  - Expanded wide multi-column tables (`>= 5` columns) across the Reader viewport (`view_w - 2 * reader_side_pad`) instead of cramping into the 740dp prose column.
  - Soft-wrapped `DocBlock::LogLine` in Reader View while preserving severity coloring (eliminating `...` truncation on long error lines).
  - Polished Fluent 2 Settings dialog: switched elevated cards to neutral `pane_bg` + subtle `border`, enforced `>= 4.5:1` WCAG contrast on the primary `Done` button via `Palette::primary_button_fg()`, added `VK_RETURN` confirm/close, switched to `AdjustWindowRectExForDpi`, handled `WM_DPICHANGED`, and re-posted `PostQuitMessage` on `WM_QUIT`.
  - Clamped horizontal tab-bar wheel scroll strictly to overflowing tabs and restored `Alt+F/E/V/N/H` Command Bar mnemonics.
  - Replaced hardcoded `"NoteZero 0.1.0"` in `Help → About` with dynamic `env!("CARGO_PKG_VERSION")`.
- **Log & CSV Document Outline & `CF_HTML` Visual Parity (`src/core/*`)**:
  - Stripped leading ISO timestamps and redundant severity prefixes from Log Outline entries so actual error messages are readable at a glance.
  - Anchored CSV/TSV Outline items (`Columns (N)` for small tables, `Rows 1–40` for large tables) at `source_line: 1` so the first outline item highlights on load.
  - Upgraded `CF_HTML` rich-text export with Badge ok/err pill colors, LogLine severity colors, DiffLine add/del tints, nested/ordered list indentation, and styled inline `<code>` pills.
- **Explorer Integration & Visual Harness (`scripts/*`)**:
  - Added `.html` and `.htm` to `scripts/install_context_menu.ps1` (19 supported file types total).
  - Enabled Per-Monitor V2 DPI awareness (`SetProcessDpiAwarenessContext`) in `scripts/verify_visual_win11.ps1`.

### Changed
- **SDLC Guardrails & CI**: added Rule 10 (`Cargo.toml` / `assets/notezero.rc` version sync), Rule 11 (PowerShell wildcard registry `-LiteralPath` safety), and Windows x64 `cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings` in CI and `Makefile`.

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
