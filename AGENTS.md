# AGENTS.md — FerritePad Engineering Contract

## Architecture
- **`src/core/` (100% Safe Rust, ZERO `unsafe`)**: Encoding, CVE-2026-20841 link security, Unicode search/replace, 128-level undo/redo, INI settings, and the standardized `pulldown-cmark` + multi-format (JSON/CSV/TSV/Log/Diff/YAML/TOML) Reader View + XSS-safe HTML5 exporter.
- **`src/win32/` (`#[cfg(windows)]` thin Win32 FFI)**: Native Windows 11 Notepad UI (owner-drawn double-buffered tab bar, inline Find & Replace bar, ClearType GDI Reader View, dark-mode owner-drawn status bar, DWM dark titlebar, crash-safe atomic save via `MoveFileExW`).

## Enforced Guardrails (`python3 scripts/verify_guardrails.py`)
1. **Zero `unsafe` in `src/core/`** — every core module must remain 100% safe Rust.
2. **Zero `#[allow(...)]` clippy/lint suppressions** across all `.rs` files.
3. **File size ceiling < 900 lines** for every `.rs` file.
4. **Zero compiler or Clippy warnings** (`cargo clippy --all-targets -- -D warnings`).
5. **Cross-compilation gate**: `cargo build --release --target x86_64-pc-windows-gnu` must succeed with 0 warnings.

## Verification
Run `make verify` before committing.
