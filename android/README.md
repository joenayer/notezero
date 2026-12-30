# NoteZero for Android (Slice 1 Scaffold)

Universal offline file opener & reader powered directly by NoteZero's shared zero-crate, zero-`unsafe` Rust `src/core/` via `crates/notezero-android-ffi/`.

## Privacy & Architecture Invariants
- **Zero `INTERNET` permission** — provably 100% offline.
- **Zero `MANAGE_EXTERNAL_STORAGE`** — strictly Android Storage Access Framework (`content://`).
- **Hardened offline `WebView`** — `javaScriptEnabled = false`, `allowFileAccess = false`, `allowContentAccess = false`, `blockNetworkLoads = true`.
- **Zero Desktop impact** — `crates/notezero-android-ffi/` is an isolated Cargo manifest root depending on `notezero = { path = "../.." }`, keeping root `Cargo.toml` and Desktop's `< 1 MiB` Win64 PE untouched.

## Verifying the Rust JNI Bridge
```bash
cargo test --manifest-path crates/notezero-android-ffi/Cargo.toml --all-targets
cargo clippy --manifest-path crates/notezero-android-ffi/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path crates/notezero-android-ffi/Cargo.toml --target aarch64-linux-android
```
