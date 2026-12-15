## Summary

- What changed and why?

## Verification

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --all-targets -- -D warnings` passes
- [ ] `cargo test --all-targets` passes
- [ ] `python3 scripts/verify_guardrails.py` passes
- [ ] `cargo build --release --target x86_64-pc-windows-gnu` succeeds (if Rust code changed)

## Architecture & Security

- [ ] Core logic remains in `src/core/` with **0 `unsafe`** blocks
- [ ] No `#[allow(...)]` suppressions added and all `.rs` files remain `< 900` lines
- [ ] Any link-handling changes preserve CVE-2026-20841 `is_safe_link` validation
