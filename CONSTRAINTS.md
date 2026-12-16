# NoteZero Engineering Constraints

Last reviewed: 2026-12-15

This file defines NoteZero's enforceable quality bar. Every rule below has a concrete command that produces a pass/fail verdict. **Do not weaken any threshold in this file to make a change pass.**

## Floor (Always Enforced)

- Zero `unsafe` blocks in `src/core/` (100% safe, OS-independent core).
- Zero `#[allow(...)]` or `#![allow(...)]` lint suppressions in `src/` or `tests/`.
- Zero `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, or `unimplemented!()` in `src/core/` production code.
- Zero skipped or deleted regression tests without an explicit rationale in the commit message.
- Zero hardcoded secrets, credentials, or stale prototype brand names.

## Enforced Quality Gates

| Dimension | Threshold / Rule | Checked By | Runs At |
| --- | --- | --- | --- |
| Formatting | 0 diffs | `cargo fmt --all -- --check` | Every edit, CI |
| Host Lint | 0 warnings | `cargo clippy --all-targets -- -D warnings` | Every edit, CI |
| Win64 Lint | 0 warnings | `cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings` | Task end, CI |
| Test Suite | 100% pass (`>= 109` tests) | `cargo test --all-targets` | Task end, CI |
| SDLC Guardrails | 15/15 rules pass (`< 650` lines/file, design tokens, version sync, CVE-2026-20841, Rule 14 temp safety, Rule 15 Go To dialog) | `python3 scripts/verify_guardrails.py` | Task end, CI |
| Binary Size Budget | `< 1,048,576` bytes (`< 1 MiB` stripped Win64 `.exe`) | `cargo build --release --target x86_64-pc-windows-gnu` + CI size check | Release, CI |
| Contrast (WCAG 2.1) | Primary text `>= 7.0:1`, accents/pills `>= 4.5:1`, strokes `>= 3.0:1` | `cargo test --test design_system_tests` | Task end, CI |

## Measured Ratchets (Must Not Regress)

| Metric | Verified Baseline (`v1.1.0`, Drive D) | Direction |
| --- | --- | --- |
| Stripped Win64 binary | `924,160` bytes (`902.5 KiB`) | Must stay `< 1 MiB` |
| Empty startup (`--benchmark-exit`) | `78.1 ms` avg (`64.7 ms` min) | Must not regress materially |
| 20 MB `.txt` open | `117.0 ms` avg (`113.0 ms` min) | Must not regress materially |
| Live Markdown RAM & GDI | `2.70 MB` Private, `44 -> 44` GDI handles | `0` GDI handle leaks |
