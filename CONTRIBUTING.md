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

- Put all parsing, encoding, search, formatting, settings, and security logic in **`src/core/`** (100% safe Rust, zero `unsafe`, OS-independent, unit-tested on Linux and Windows).
- Keep **`src/win32/`** strictly a thin `#[cfg(windows)]` Win32/GDI/DWM UI layer.
- Preserve NoteZero's tiny standalone footprint (~690 KB stripped Windows `.exe`)—avoid heavy dependencies.
- Read [`AGENTS.md`](AGENTS.md) and [`DESIGN.md`](DESIGN.md) before making architectural or UI changes.

## Local Verification Gate

Before opening a pull request, run the full verification suite:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
python3 scripts/verify_guardrails.py
cargo build --release --target x86_64-pc-windows-gnu
```

Or run `make verify` (which executes tests, Clippy, guardrails, and the Windows x64 release cross-compile).

## Enforced Guardrails

`scripts/verify_guardrails.py` runs in CI on every push and PR and enforces:
1. Zero `unsafe` in `src/core/`.
2. Zero `#[allow(...)]` or `#![allow(...)]` lint suppressions in `src/` and `tests/`.
3. Every `.rs` file in `src/` and `tests/` is strictly under 900 lines.
4. Zero stale brand leaks in tracked code/docs (historical notes allowed in `CHANGELOG.md`).
5. `Cargo.toml` `[package].name` equals `"notezero"`.
6. CVE-2026-20841 link-guard tests remain present and passing.

## Pull Requests

1. Branch from `main` with a focused, atomic scope.
2. Add unit/integration tests in `tests/core_tests.rs` for any core behavior or security fix.
3. Fill out the PR template checklist and verify all CI checks pass.
