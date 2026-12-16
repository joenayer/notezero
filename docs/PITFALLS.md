# Pitfalls

Mistakes made while building NoteZero, what they cost, and the rule that prevents each one.
Read this before your first change; append a short entry when you hit a new mistake worth codifying.
Format: **what happened**, then **the rule**.

## Git, CI & Releases

- **Merging a PR against a newer head than CI tested.** If a commit lands on a PR branch after a green run, merging blindly ships untested code. Always verify `headSha` matches the green CI run and pass `--match-head-commit` / `expectedHeadSha` when merging.
- **Unquoted or multi-line squash messages losing trailers.** Every AI-authored commit and PR merge must keep real newlines for `Model:` and `Harness:` trailers; inspect `git log -1 --format=%B` after automating a merge.
- **Dependency changes committed without `Cargo.lock`.** Selective `git add src/` misses root `Cargo.lock` and breaks `--locked` builds. Always stage `Cargo.lock` whenever `Cargo.toml` changes.
- **Version drift across manifests.** Bumping `Cargo.toml` without updating `assets/notezero.rc` or `CITATION.cff` causes PE metadata and release metadata to disagree. Always use `bash scripts/bump_version.sh <X.Y.Z>` and verify with `bash scripts/bump_version.sh --check`.
- **Private hostnames or personal paths leaking into public docs.** Benchmark logs copied verbatim from a local test machine leaked an internal hostname into `README.md` and `docs/BENCHMARKS.md`. Guardrail Rule 19 now blocks personal paths, private hostnames, and secret prefixes across all tracked files.

## Windows 11, Win32 & Parity

- **PowerShell registry commands with `*` without `-LiteralPath`.** `HKCU:\Software\Classes\*\shell\...` expands `*` as a wildcard unless `-LiteralPath` is passed, corrupting sibling keys. Enforced mechanically by Guardrail Rule 11.
- **`GlobalAlloc` without error-path `GlobalFree`.** Clipboard helper failures can leak Win32 global memory handles if `GlobalFree` is omitted on early returns. Enforced mechanically by Guardrail Rule 17.
- **Predictable temp filenames (TOCTOU).** Static temp names like `.notezero.tmp` or `notezero_print.html` create race conditions and collisions across tabs. Always use unique `create_new(true)` temp files (Guardrail Rule 14).
- **Inflated feature-surface parity claims.** Counting checkboxes without real tests creates false confidence. Guardrail Rule 18 requires every checked-off `- [x]` item in `ENDSTATE.md` to cite an existing test or verification script path.
