# Contributing to NoteZero

Thank you for helping keep NoteZero fast, safe, and free of bloat.

## Development Setup

### Prerequisites
- **Rust stable** (`rustup` with `rustfmt` and `clippy`)
- **Python 3.10+** (for `scripts/verify_guardrails.py`)
- **Windows x64 cross-compilation from Linux / WSL**:
  ```bash
  rustup target add x86_64-pc-windows-gnu
  sudo apt-get install -y gcc-mingw-w64-x86-64
  ```
- **Native Windows builds**: Rust `x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnu` toolchain.

## Architecture Principles

- Put all parsing, encoding, search, formatting, settings, and security logic in **`src/core/`** (100% safe Rust, zero `unsafe`, zero panics/unwraps in production code, OS-independent, unit-tested on Linux and Windows).
- Keep **`src/win32/`** strictly a thin `#[cfg(windows)]` Win32/GDI/GDI+/DWM UI layer.
- Preserve NoteZero's tiny standalone footprint (`844.5 KiB` stripped Windows `.exe` as of `v0.3.0`) — avoid heavy dependencies.
- Read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md), [`AGENTS.md`](AGENTS.md), and [`DESIGN.md`](DESIGN.md) before making architectural or UI changes.

## Local Verification Gate

Before opening a pull request, run the full verification suite:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings
cargo test --all-targets
python3 scripts/verify_guardrails.py
cargo build --release --target x86_64-pc-windows-gnu
```

Or run `make verify` (which executes tests, Clippy, guardrails, and the Windows x64 release cross-compile).

## Enforced Guardrails

`scripts/verify_guardrails.py` runs in CI on every push and PR and enforces all 12 rules:
1. Zero `unsafe` in `src/core/`.
2. Zero `#[allow(...)]` or `#![allow(...)]` lint suppressions in `src/` and `tests/`.
3. Every `.rs` file in `src/` and `tests/` is strictly under 900 lines.
4. Zero stale brand leaks in tracked code/docs (historical notes allowed in `CHANGELOG.md`).
5. `Cargo.toml` `[package].name` equals `"notezero"`.
6. CVE-2026-20841 link-guard tests (`is_safe_link`) remain present and passing.
7. Zero hardcoded CSS hex colors in `src/core/reader_html.rs` and zero raw `COLORREF`/`rgb(...)` in `src/win32/*.rs` outside `src/win32/theme.rs`.
8. Zero hardcoded font families or `CreateFontW` calls in `src/win32/*.rs` outside `src/win32/theme.rs`.
9. Zero raw unscaled chrome pixel constants in `src/win32/*.rs` (must use `LayoutMetrics::for_dpi`).
10. `Cargo.toml` `[package].version` matches `assets/notezero.rc` `VERSIONINFO` fields.
11. PowerShell registry cmdlets targeting wildcard (`*`) paths in `scripts/*.ps1` pass `-LiteralPath`.
12. Zero `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, or `unimplemented!()` in `src/core/` production code (outside `#[cfg(test)]`).

## Pull Requests

1. Branch from `main` with a focused, atomic scope.
2. Add unit/integration tests in `tests/` for any core behavior, performance path, or security fix.
3. Fill out the PR template checklist and verify all CI checks pass.
