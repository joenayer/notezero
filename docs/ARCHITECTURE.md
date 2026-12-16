# NoteZero Architecture

NoteZero is structured around a strict boundary between a **platform-independent pure-Rust core** (`src/core/`) and a **thin native Win32 presentation shell** (`src/win32/`). This separation keeps parsing, formatting, security, and layout math 100% unit-testable on Linux CI while producing a single sub-1 MiB Windows x64 executable with zero Electron or WebView2 dependencies.

## 1. Core vs. Platform Boundary

### `src/core/` — Pure Safe Rust (Zero `unsafe`, Zero Panics, OS-Independent)

All business logic, document parsing, encoding, security validation, and design math live in `src/core/`. CI enforces both **0 `unsafe`** (Rule 1) and **0 panics/unwraps** in production code (Rule 12).

| Module | Responsibility |
| --- | --- |
| `design_tokens.rs` | Single source of truth for `Rgb`, WCAG 2.1 `contrast_ratio` / `ensure_contrast`, `SemanticPalette` presets (`light_mica`, `dark_mica`, `warm_paper`) + dynamic DWM accent clamping, `scale_dp`, `LayoutMetrics`, and `TypeScale`. |
| `encoding.rs` | UTF-8, UTF-8 BOM, UTF-16 LE/BE, and Windows-1252 ANSI decoding/encoding, CRLF/LF/CR conversion, `.LOG` auto-timestamp detection, and line/word/reading-time statistics. |
| `security.rs` | CVE-2026-20841 link sanitizer (`is_safe_link`) and XSS-safe HTML entity escaper (`escape_html`). |
| `reader.rs`, `reader_formats.rs`, `reader_structured.rs` | Format detection and parsing across 19 file types: CommonMark + GFM (`pulldown-cmark`), GFM callouts, YAML frontmatter, RFC-4180 CSV/TSV, JSON/JSONL, YAML/TOML, literal non-executing XML/HTML, secret-masked `.env`/INI/Conf, unified diffs, logs, and Document Outline extraction. |
| `reader_math.rs` | Native Unicode TeX math renderer (`$...$` / `$$...$$`, currency-safe) and pure-Rust Mermaid diagram summary cards (zero browser engine or CDN). |
| `reader_html.rs` | Token-sourced standalone HTML5 export (`Ctrl+E`), `CF_HTML` (Version:0.9) rich-text clipboard formatting (`Ctrl+Shift+C`), mask-safe `document_plain_text`, and zero-CDN `@media print` HTML (`Ctrl+P`). |
| `diff_engine.rs` | Pure-Rust unified diff generator (`compute_unified_diff`, `diff_document`) powering `Compare with Disk` and external-conflict diff tabs. |
| `sync_scroll.rs` | Bidirectional proportional scroll mapping and `SyncScrollGuard` anti-jitter / anti-feedback lock for Split View. |
| `checkbox.rs` | Strict GFM task-list prefix toggle (`[ ]` ↔ `[x]`) without mutating inline prose. |
| `search.rs`, `undo.rs` | Unicode find/replace engine, `parse_goto_line` (`line` and `line:col`), and bounded 128-level undo/redo stack. |
| `syntax.rs`, `command_palette.rs`, `agent_tools.rs`, `reader_search.rs` | 20-language syntax highlighter, fuzzy Command Palette scorer, AI output cleaner & JSON formatter, and in-Reader match finder. |
| `session.rs`, `settings.rs`, `file_watch.rs` | `NZS1` session journal serializer with 64-bit FNV-1a checksum, 500 ms `RecoveryScheduler`, `notezero.ini` settings parser/writer, and external file-change state machine. |

### `src/win32/` — Native Win32 + Dynamic `gdiplus.dll` Shell (`#[cfg(windows)]`)

`src/win32/` owns window lifecycle, message dispatch, GDI/GDI+ rendering, clipboard/file I/O, and Windows 11 Fluent 2 integration:

- **Native Painting & Pointer Interaction (`app_paint.rs`, `app_pointer.rs`, `reader_view.rs`)**:
  - `app_paint.rs` handles pure double-buffered `WM_PAINT` rendering (tab bar, outline sidebar, split divider, Reader View, status bar) with zero per-frame outline cloning.
  - `app_pointer.rs` handles mouse hover, drag, wheel (`Ctrl + Wheel` zoom, smooth scroll), middle-click tab close, interactive Reader View links/checkboxes, 1-click code-block `Copy` pill, and UTF-8-safe hover tooltips (URL preview or `CVE-2026-20841` blocked-link warning).
- **Dynamic `gdiplus.dll` Fluent 2 Vector Craft (`fluent_draw.rs`, `fluent_controls.rs`, `theme.rs`)**:
  - Dynamically loads `gdiplus.dll` at runtime (`LoadLibraryW` + `GetProcAddress`) with graceful fallback to classic GDI if unavailable.
  - Renders anti-aliased rounded tabs, segmented `Reader | Split | Source` pills, callout cards with corner-clipped accent bars, status pills, checkboxes, and `3dp → 6dp` hover/drag-scrollable overlay scrollbars.
  - Applies DWM Mica backdrop, dark-mode-aware native popup menus (`uxtheme.dll` ordinals 135/136 + `DarkMode_Explorer`), and caches all `HFONT` handles centrally in `theme.rs` (`UiFonts` / `ReaderFonts`, enforced by Rule 8).
- **Progressive Large-File Hydration & $O(\log B)$ Reader Culling (`large_file.rs`, `reader_state.rs`, `reader_view.rs`)**:
  - Files `> 256 KiB` bypass synchronous full-document Reader parsing and open directly in Source View with word wrap disabled before `CreateWindowExW`/`SetWindowTextW`.
  - **Single-pass decode**: `fast_decode_owned` performs in-place ASCII CRLF→LF compaction and computes line/word stats in one scan.
  - **Two-stage `EDIT` hydration**: Loads the initial `128 KiB` synchronously inside `WM_SETREDRAW(0..1)` so first paint completes in ~100–180 ms, then appends remaining `512 KiB` chunks asynchronously on a timer while preserving selection, scroll position, and dirty state. `merge_hydrated_prefix` guarantees saves and recovery snapshots never truncate an unhydrated tail.
  - **Viewport-culled Reader View**: `reader_view.rs` caches per-block Y-offsets (`LayoutCacheKey` + `block_tops`/`block_bottoms`) and binary-searches `visible_block_range` in $O(\log B)$ with a `±200dp` overscan margin. Switching a large file to Reader View caps parsing to the first `256 KiB` with a non-blocking banner.
- **Crash-Proof `NZS1` Atomic Journal & Parity Features (`session_io.rs`, `parity_features.rs`, `file_watch.rs`)**:
  - Every `500 ms` after edits, `TIMER_RECOVERY` checks `RecoveryScheduler` and writes a length-prefixed `NZS1` payload with a 64-bit FNV-1a checksum to a temporary file, then atomically swaps it into `%LOCALAPPDATA%\NoteZero\sessions\session.nzs` via `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`. Zero disk writes occur while idle.
  - Idle-debounced Auto-Save (`parity_features.rs`) saves dirty backed tabs atomically while respecting conflict and modal dialog guards.
  - External change detection polls `(mtime_secs, mtime_nanos, size)` on focus (`WM_ACTIVATEAPP`) and timer ticks; clean tabs auto-reload in place, while dirty tabs offer a 3-way prompt (`Reload` / `Compare in Diff Tab` / `Keep Local`).

## 2. Three-Layer Design Token Hierarchy

All visual constants flow strictly top-down from `src/core/design_tokens.rs` into both native Win32 (`src/win32/theme.rs`) and HTML export (`src/core/reader_html.rs`), enforced statically by Rules 7–9 and verified mathematically by `tests/design_system_tests.rs`:

1. **Layer 1 — Optical-Size Typography (`TypeScale`)**: `Segoe UI Variable Display/Text/Small` (fallback `Segoe UI`), `Cascadia Mono` (fallback `Consolas`), and `Segoe Fluent Icons` (fallback `Segoe MDL2 Assets`), with explicit size/leading ratios (`15 / 24dp` body, `13.5 / 21dp` code).
2. **Layer 2 — Semantic Color Architecture (`SemanticPalette`)**: `light_mica()`, `dark_mica()`, and `warm_paper()` presets plus `with_system_accent()` which routes the live Windows DWM accent through `ensure_contrast()`. Automated tests assert `>= 7.0:1` (AAA) for primary text, `>= 4.5:1` (AA) for secondary text, accents, callouts, and pills, and `>= 3.0:1` (SC 1.4.11) for interactive borders.
3. **Layer 3 — DPI-Scaled Layout & Ergonomics (`LayoutMetrics`)**: Every chrome dimension scales through `scale_dp(dp, dpi) = ((dp * dpi) + 48) / 96`, monotonically tested across `96–288 DPI` (`100%–300%`), enforcing `>= 32dp` minimum interactive hit targets and responsive Document Outline auto-collapse (`720dp` single pane / `880dp` split pane).

See [`DESIGN.md`](../DESIGN.md) for the complete token table.

## 3. SDLC Guardrail Philosophy

NoteZero applies an **Inverted Pyramid of Constraints**: instead of relying on prose guidelines or manual PR review to prevent regressions, architectural invariants are codified in [`scripts/verify_guardrails.py`](../scripts/verify_guardrails.py) and executed in CI on every push and PR:

1. **Memory safety (`Rule 1`)**: `0 unsafe` keywords inside `src/core/`.
2. **No silent lint suppression (`Rule 2`)**: `0 #[allow(...)]` or `#![allow(...)]` attributes in `src/` or `tests/`.
3. **Module size ceiling (`Rule 3`)**: Every `.rs` file in `src/` and `tests/` must remain strictly below `MAX_LINES` (ratcheted to `< 650` lines across every Rust module).
4. **Brand hygiene (`Rule 4`)**: Zero stale prototype brand names in tracked files (excluding historical `CHANGELOG.md` entries).
5. **Package identity (`Rule 5`)**: `Cargo.toml` `[package].name == "notezero"`.
6. **Security regression lock (`Rule 6`)**: CVE-2026-20841 `is_safe_link` tests must exist in `tests/`.
7. **Design-token color purity (`Rule 7`)**: Zero hardcoded CSS hex colors in `src/core/reader_html.rs` and zero raw `COLORREF`/`rgb(...)` in `src/win32/*.rs` outside `src/win32/theme.rs`.
8. **Centralized font creation (`Rule 8`)**: Zero hardcoded font families or `CreateFontW` calls in `src/win32/*.rs` outside `src/win32/theme.rs`.
9. **DPI-scaled layout purity (`Rule 9`)**: Zero raw unscaled chrome pixel constants in `src/win32/*.rs`.
10. **PE version sync (`Rule 10`)**: `Cargo.toml` `[package].version` must match `assets/notezero.rc` `FILEVERSION`, `PRODUCTVERSION`, `FileVersion`, and `ProductVersion`.
11. **PowerShell registry safety (`Rule 11`)**: Registry cmdlets targeting `*` wildcard paths in `scripts/*.ps1` must use `-LiteralPath`.
12. **Panic-free core production code (`Rule 12`)**: Zero `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, or `unimplemented!()` in `src/core/` production code (outside `#[cfg(test)]`).
13. **Win32 command ID wiring (`Rule 13`)**: Every `IDM_*` constant defined in `src/win32/mod.rs` must be dispatched in `src/win32/commands.rs`.
14. **Temp-file TOCTOU safety (`Rule 14`)**: Zero predictable static temp filenames (`.notezero.tmp`, `notezero_print.html`) in `src/`; all temp files must use unique `create_new(true)` paths.
15. **Go To Line dialog wiring (`Rule 15`)**: `IDM_EDIT_GOTO` must delegate to `show_goto_line_dialog(self)` rather than a placeholder `show_info` stub.
16. **Zero `.unwrap()`/`.expect()` across all `src/` (`Rule 16`)**: Zero `.unwrap()` or `.expect()` calls in any `src/` production code (including `src/win32/`).
17. **Win32 `GlobalAlloc` leak guard (`Rule 17`)**: Any `src/win32/` module calling `GlobalAlloc(` must also include `GlobalFree(` error-path cleanup.
