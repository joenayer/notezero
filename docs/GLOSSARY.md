# NoteZero Domain Glossary

Canonical vocabulary for NoteZero's pure-Rust core (`src/core/`) and Win32 presentation layer (`src/win32/`). Use these exact names in code, tests, docs, and PRs.

## Document & Reader Model

| Term | Rust Type / Symbol | Module | Meaning & Invariant |
| --- | --- | --- | --- |
| **Document** | `Document` | `src/core/reader.rs` | Parsed read-only AST (`format: DocFormat`, `blocks: Vec<DocBlock>`) rendered by Reader View and exported by HTML Export. |
| **DocFormat** | `DocFormat` | `src/core/reader.rs` | Detected file format across NoteZero's 19 supported formats (`Markdown`, `Json`, `Csv`, `Tsv`, `Log`, `Diff`, `Yaml`, `Toml`, `Ini`, `Env`, `Xml`, `Html`, `Code`, `PlainText`, etc.). |
| **DocBlock** | `DocBlock` | `src/core/reader.rs` | Top-level block node in a `Document` (`Heading`, `Paragraph`, `CodeBlock`, `Table`, `ListItem`, `Callout`, `BlockQuote`, `Badge`, `MathBlock`, `MermaidDiagram`, `Rule`, etc.). |
| **DocSpan** | `DocSpan` | `src/core/reader.rs` | Inline styled run inside a block (`Text`, `Bold`, `Italic`, `Code`, `Link`, `Strike`, `MathInline`, etc.). |
| **ReaderMode** | `ReaderMode` | `src/core/settings.rs` | Active pane layout (`Reader`, `Source`, `Split`). Large files (`> 256 KiB`) default to `Source` on open to preserve sub-150 ms startup. |
| **OutlineItem** | `OutlineItem` | `src/core/reader.rs` | Navigable heading or structured section entry displayed in the left Outline sidebar (`Ctrl+Shift+O`). |
| **Safe Link** | `is_safe_link` | `src/core/security.rs` | CVE-2026-20841 allowlist permitting only `http:`, `https:`, `mailto:`, and `#` fragment targets; rejects `file:`, `ms-msdt:`, `javascript:`, `cmd:`, and UNC paths. |

## Editor, Search & Persistence

| Term | Rust Type / Symbol | Module | Meaning & Invariant |
| --- | --- | --- | --- |
| **MatchSpan** | `MatchSpan` | `src/core/search.rs` | UTF-8 byte range (`start..end`) of a non-overlapping search hit in the original haystack. ASCII case-insensitive search runs zero-allocation; Unicode case-insensitive search uses flat buffers. |
| **SearchOptions** | `SearchOptions` | `src/core/search.rs` | Search flags (`case_sensitive`, `wrap_around`, `whole_word`). |
| **UndoStack** | `UndoStack` | `src/core/undo.rs` | Snapshot-based undo/redo history per tab (omitted for `> 256 KiB` large files to avoid duplicating multi-megabyte buffers). |
| **SessionSnapshot** | `SessionSnapshot` | `src/core/session.rs` | Atomic binary session journal (`%LOCALAPPDATA%\NoteZero\sessions\session.nzs`) persisting open tabs and unsaved drafts up to `MAX_DRAFT_BYTES`. |
| **FileStamp** | `FileStamp` | `src/core/file_watch.rs` | Lightweight `(len, mtime)` fingerprint used to detect external file modifications and deletion without holding OS file locks. |
| **Hydration** | `INITIAL_EDIT_CHUNK_BYTES` / `HYDRATE_CHUNK_BYTES` | `src/win32/large_file.rs` | Progressive loading of large files into the Win32 `EDIT` control (128 KiB initial chunk + 512 KiB timer chunks) so huge files open immediately without blocking the UI thread. |

## Design System, Themes & CLI

| Term | Rust Type / Symbol | Module | Meaning & Invariant |
| --- | --- | --- | --- |
| **ThemeMode** | `ThemeMode` | `src/core/settings.rs` | User theme selection (`System`, `Light`, `Dark`, `Paper`). |
| **DesignTokens** | `ThemePalette` / `design_tokens` | `src/core/design_tokens.rs` | Single source of truth for all Light, Dark, and Paper colors (WCAG 2.1 AAA primary text `>= 7.0:1`, AA accents `>= 4.5:1`). |
| **LayoutMetrics** | `LayoutMetrics::for_dpi` | `src/win32/theme.rs` | Per-monitor DPI-scaled chrome dimensions (tab bar, outline, status bar, find bar). Raw unscaled pixel constants are banned by Guardrail Rule 9. |
| **CliCommand** | `CliCommand` | `src/core/cli.rs` | Pure-Rust parsed CLI intent (`Version`, `Help`, `ExportHtml`, `OpenGui`, `Error`) shared between `main.rs` and contract tests. |
