# Parity Corpus Provenance

Every file in `fixtures/corpus/` is an **original clean-room test fixture** authored specifically for NoteZero under the repository's MIT license. No proprietary files, third-party assets, or real secrets are included.

| File | Purpose | License / Provenance |
| --- | --- | --- |
| `hostile_markdown.md` | CVE-2026-20841 link sanitization, XSS escaping, GFM alerts, currency-safe math, Mermaid cards | Original clean-room fixture (NoteZero, MIT) |
| `secrets_sample.env` | Synthetic placeholder secrets verifying `••••••••` masking across Reader, HTML5, and `CF_HTML` | Original clean-room fixture (NoteZero, MIT) |
| `malformed_structured.json` | Truncated / invalid JSON verifying non-panicking Reader fallback | Original clean-room fixture (NoteZero, MIT) |
| `mixed_line_endings.txt` | Mixed CRLF/LF/CR, Unicode (CJK, emoji, accented Latin), duplicate & blank lines for `encoding` and `text_ops` | Original clean-room fixture (NoteZero, MIT) |
| `rfc4180_tricky.csv` | Quoted commas, doubled quotes, ragged rows for RFC-4180 CSV parser | Original clean-room fixture (NoteZero, MIT) |
| `redos_adversarial.txt` | Catastrophic-backtracking stress input for `src/core/regex.rs` `MAX_STEPS` ReDoS budget | Original clean-room fixture (NoteZero, MIT) |
