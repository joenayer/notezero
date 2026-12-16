# ADR-0002: Zero-Dependency Pure-Rust Regex Engine with ReDoS Step Budget

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Adding the standard `regex` crate (+ `regex-automata` + `aho-corasick` + Unicode tables) adds ~500–800 KiB to a stripped Windows binary, which would blow NoteZero's `< 1 MiB` budget.

## Decision

Implement a clean-room, zero-dependency, 100% safe-Rust regex & extended-escape engine in `src/core/regex.rs` supporting character classes, `{m,n}` quantifiers, capture groups (`$0`–`$9` / `\1`–`\9`), anchors, case-insensitive matching, and `\n`/`\r`/`\t`/`\\` extended escapes, guarded by a hard `MAX_STEPS = 50_000` backtracking step budget to prevent ReDoS hangs on adversarial patterns.

## Consequences

- Binary size stayed at `954.5 KiB` (`< 1 MiB`), well inside budget.
- Hostile patterns terminate deterministically without freezing the Win32 UI thread.
- Verified by `tests/regex_search_tests.rs` and `tests/parity_corpus_tests.rs`.
