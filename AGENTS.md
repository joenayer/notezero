# AGENTS.md — NoteZero Engineering Contract

NoteZero is a sub-1 MiB standalone **Rust + native Win32** replacement for Windows 11 Notepad.
Keep every change minimal, deterministic, and verified before committing.
Read [`ENDSTATE.md`](ENDSTATE.md), [`CONSTRAINTS.md`](CONSTRAINTS.md), and [`docs/GLOSSARY.md`](docs/GLOSSARY.md) before picking any work or writing code. Pick the highest-priority unchecked item in `ENDSTATE.md` (core features first, micro-optimizations last), never weaken threshold ratchets, and never drift from canonical domain terms.

## Commands

```bash
# Format, lint (host + Windows x64), unit/integration tests, and SDLC guardrails
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings
cargo test --all-targets
python3 scripts/verify_guardrails.py

# Windows x64 release cross-compile (requires gcc-mingw-w64-x86-64 + rustup target x86_64-pc-windows-gnu)
cargo build --release --target x86_64-pc-windows-gnu

# Run the complete local verification gate
make verify
```

## Architecture Boundaries

- **`src/core/` (100% Safe Rust, ZERO `unsafe`, OS-independent)**:
  - `design_tokens.rs` — Pure-Rust single source of truth for `Rgb`, WCAG 2.1 `contrast_ratio`/`ensure_contrast`, 3 curated `SemanticPalette` presets (`light_mica`, `dark_mica`, `warm_paper`) + dynamic DWM accent clamping, `scale_dp`/`LayoutMetrics`, and optical-size `TypeScale`.
  - `encoding.rs` — UTF-8 / UTF-8 BOM / UTF-16 LE & BE / Windows-1252 ANSI decoding & encoding, CRLF/LF/CR conversion, `.LOG` detection, line/word/reading-time stats.
  - `security.rs` — CVE-2026-20841 link sanitizer (`is_safe_link`) and HTML entity escaper (`escape_html`).
  - `reader.rs`, `reader_formats.rs`, `reader_html.rs` — `pulldown-cmark` CommonMark + GFM parser, GFM Callout Alerts, YAML frontmatter, JSON/JSONL, RFC-4180 CSV/TSV, Log, Diff/Patch, YAML/TOML, Document Outline extraction, LLM paste cleaner, XSS-safe standalone HTML5 export, `CF_HTML` rich-text formatter, and mask-safe `document_plain_text` export.
  - `search.rs`, `undo.rs`, `settings.rs`, `syntax.rs`, `command_palette.rs`, `agent_tools.rs`, `reader_search.rs` — Unicode find/replace & Go To Line parser, 128-level undo/redo stack, `%APPDATA%\NoteZero\notezero.ini` persistence, 20-language syntax tokenizer, fuzzy Command Palette scoring, AI output cleaner/JSON formatter, and in-Reader Find.
- **`src/win32/` (`#[cfg(windows)]` thin Win32/GDI/DWM FFI boundary)**:
  - Native Windows 11 Fluent Light/Dark Mica UI, owner-drawn double-buffered tab bar, collapsible Document Outline sidebar, inline Find & Replace bar, ClearType GDI Reader View, Command Palette (`palette_dialog.rs`), Go To Line modal (`goto_dialog.rs`), Settings dialog (`settings_dialog.rs`), clipboard (`CF_HTML` + `CF_UNICODETEXT`), and crash-safe atomic save (`MoveFileExW`).
  - Keep business logic, parsing, and security validation in `src/core/` so it stays unit-testable on Linux CI without Windows.
- **`tests/`**:
  - Core unit & integration test suite (`tests/core_tests.rs`) plus real-world stress fixtures (`fixtures/demo.md`, `fixtures/worst_case.md`).

## Hard Invariants (`scripts/verify_guardrails.py`)

1. **Zero `unsafe` in `src/core/`** — all core modules must remain 100% safe Rust.
2. **Zero `#[allow(...)]` / `#![allow(...)]` lint suppressions** in `src/` and `tests/`.
3. **File-size ceiling `< 600` lines** for every `.rs` file in `src/` and `tests/`.
4. **Zero stale brand leaks** across tracked code and docs (historical notes allowed only in `CHANGELOG.md`).
5. **Package identity**: `Cargo.toml` `[package].name` must remain `"notezero"`.
6. **CVE-2026-20841 test coverage**: link-guard tests exercising `is_safe_link` must remain present and passing; every link surface (Reader clicks, HTML5 export, `CF_HTML` copy) must validate through `is_safe_link`.
7. **Design-token color purity**: zero hardcoded CSS hex colors in `src/core/reader_html.rs` (all colors must come from `src/core/design_tokens.rs`) AND zero hardcoded `COLORREF`/`rgb(...)` in `src/win32/*.rs` outside `src/win32/theme.rs`.
8. **Centralized Win32 font creation**: zero hardcoded font families (`"Segoe UI"`, `"Consolas"`, `"Cascadia"`) or `CreateFontW(` calls in `src/win32/*.rs` outside `src/win32/theme.rs` (all chrome and reader fonts must be cached per-DPI in `UiFonts` / `ReaderFonts`).
9. **DPI-scaled chrome layout**: zero raw unscaled chrome pixel constants (`TAB_BAR_HEIGHT`, `OUTLINE_WIDTH`, `STATUS_BAR_HEIGHT`, `ROW_HEIGHT`, `FIND_BAR_HEIGHT_`) defined in `src/win32/*.rs` (all chrome dimensions must come from `LayoutMetrics::for_dpi(dpi)` and `scale_dp`).
10. **Version sync**: `Cargo.toml` `[package].version` (`X.Y.Z`) must match `assets/notezero.rc` `FILEVERSION X,Y,Z,0`, `PRODUCTVERSION X,Y,Z,0`, `"FileVersion"`, and `"ProductVersion"`.
11. **PowerShell wildcard registry safety**: `New-Item`, `Set-ItemProperty`, `Remove-Item`, `Test-Path`, or `Get-Item` in `scripts/*.ps1` targeting any registry path containing `*` must pass `-LiteralPath`.
12. **Panic-free core production code**: zero `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, or `unimplemented!()` in `src/core/` production code (outside `#[cfg(test)]`).
13. **Win32 command ID wiring**: every `IDM_*` constant defined in `src/win32/mod.rs` must be dispatched in `src/win32/commands.rs`.
14. **Temp-file TOCTOU safety**: zero predictable static temp filenames (`.notezero.tmp`, `notezero_print.html`) in `src/`; use unique `create_new(true)` temp files.
15. **Go To Line dialog wiring**: `IDM_EDIT_GOTO` in `src/win32/commands.rs` must delegate to `show_goto_line_dialog(self)` (never a placeholder stub).
16. **Zero `.unwrap()`/`.expect()` across all `src/`**: zero `.unwrap()` or `.expect()` calls in any `src/` production code (outside `#[cfg(test)]`), including `src/win32/`.
17. **Win32 `GlobalAlloc` leak guard**: any `src/win32/` file calling `GlobalAlloc(` must also include `GlobalFree(` error-path cleanup.
18. **`ENDSTATE.md` verified completion guard**: every checked-off `- [x]` item in `ENDSTATE.md` must reference at least one existing test or script path (`tests/*.rs` or `scripts/*`).
19. **Zero warnings & clean cross-compile**: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings`, and `cargo build --release --target x86_64-pc-windows-gnu` must all pass.

## Workflow Hygiene

- Use isolated git worktrees for parallel feature/chore branches.
- Never commit unverified benchmark numbers or placeholder claims.
- AI-authored commits and PRs must include `Model:` and `Harness:` trailers.
