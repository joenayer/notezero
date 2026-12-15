# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Built-In Security Architecture

NoteZero is designed from first principles to handle untrusted Markdown, logs, diffs, JSON, CSV, and LLM output safely on Windows 11:

### 1. CVE-2026-20841 Safe-Link Mitigation
Windows 11 Notepad's Markdown link vulnerability (**CVE-2026-20841**) demonstrated the risk of forwarding unvalidated Markdown link targets directly to `ShellExecuteW`. NoteZero enforces a strict allowlist in `src/core/security.rs` (`is_safe_link`) across **all** link surfaces—native Reader View clicks, standalone HTML5 export (`Ctrl+E`), and `CF_HTML` rich-text clipboard copy (`Ctrl+Shift+C`):

- **Allowed**: `http://`, `https://`, `mailto:`, in-document `#anchor` references, and safe relative document paths (no `..` traversal, no drive letters, no control characters, no executable extensions).
- **Blocked**: `file://`, `smb://`, UNC paths (`\\server\share`, `//server/share`), `javascript:`, `data:`, `vbscript:`, `ms-msdt:`, `search-ms:`, local drive paths (`C:\...`, `C:/...`), parent traversal (`../`), header/control-character injection (`\n`, `\r`, `\0`), and executable extensions (`.exe`, `.bat`, `.cmd`, `.com`, `.msi`, `.ps1`, `.vbs`, `.js`, `.lnk`, `.scr`, `.hta`, `.pif`, `.reg`).
- **Regression-tested**: `tests/core_tests.rs` (`security_allows_safe_schemes_and_anchors` and `security_blocks_cve_2026_20841_payloads`) is enforced by CI and `scripts/verify_guardrails.py`.

### 2. Memory Safety & XSS Neutralization
- **Zero `unsafe` in `src/core/`**: All encoding, parsing, search, undo, settings, HTML5 export, `CF_HTML` formatting, and link validation code is 100% safe Rust, enforced automatically by `scripts/verify_guardrails.py`.
- **XSS-Safe HTML5 Export**: All user text and attributes are escaped via `escape_html`, raw HTML blocks in Markdown are neutralized, and untrusted `href` targets are stripped—verified against `fixtures/worst_case.md` on every CI run.
- **Zero Telemetry & Zero Network Calls**: NoteZero never phones home, checks for updates in the background, or loads remote images/scripts.

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues.

1. Use [GitHub Private Vulnerability Reporting](https://github.com/joenayer/notezero/security/advisories/new) on `joenayer/notezero`.
2. Include a minimal reproduction (sample document, target URL, or crash input), the NoteZero version/commit SHA, and your Windows version.
3. You can expect an acknowledgement within **72 hours** and coordinated disclosure once a fix and regression test are verified.
