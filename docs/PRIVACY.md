# Privacy Policy — NoteZero

NoteZero is a **100% local, offline-first** native Windows 11 desktop application.

## What NoteZero Does NOT Collect

- **Zero telemetry or analytics**: NoteZero makes no outbound network requests, sends no usage metrics, and includes no crash-reporting phone-home SDKs.
- **Zero cloud sync or AI upsells**: Your documents, scratchpads, search queries, and settings never leave your machine.
- **Zero CDN or remote assets**: HTML5 export, `Ctrl+P` print-to-PDF, Unicode TeX math, and Mermaid summary cards are rendered entirely offline with strict Content Security Policy (CSP) headers and zero external `<script>`/`<link>` fetches.

## Local Files Written by NoteZero

NoteZero writes only to paths you explicitly open/save plus its own per-user local state:

1. **Settings**: `%APPDATA%\NoteZero\notezero.ini` (theme, font size, recent preferences).
2. **Crash-Safe Session Recovery**: `%APPDATA%\NoteZero\session.nzs1` (atomic local scratchpad recovery with FNV-1a checksum).
3. **Temporary Print / Atomic Save Files**: Unique, non-predictable `create_new(true)` temporary files in the target directory or `%TEMP%` that are atomically renamed or cleaned up.

## Secret & Link Protection

- **Screenshare-safe `.env` & config masking**: Sensitive values in `.env`/config files are masked (`••••••••`) in Reader View, HTML5 export, `CF_HTML` copy, and print output.
- **CVE-2026-20841 link sanitization**: Every clickable or exported link is validated against a strict safe-scheme allowlist (`http://`, `https://`, `mailto:`, `#fragment`).
- **Scoped agent roots (future `--mcp` mode)**: Headless MCP automation requires explicit `--read-root` and `--write-root` flags and refuses access outside those directories.
