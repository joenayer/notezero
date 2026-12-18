# ENDSTATE.md — NoteZero Canonical Completion Roadmap

**North Star**: NoteZero is a sub-1 MiB (`< 1,048,576` B) native Rust + Win32 Windows 11 editor targeting **110% functional parity over Notepad++, Windows Notepad, and Typora**, full CLI/MCP agent capabilities, low RAM (`< 5 MB` private memory), sub-100 ms startup, and live verification strictly on **Drive D** (`D:\notezero\notezero.exe`).

**Ordering Rule**: Core editor, Markdown, and end-to-end parity features come **FIRST**. Minor cosmetic tweaks and micro-optimizations come **LAST**.

**Verification Rule (Guardrail Rule 18)**: Every checked-off `- [x]` item below **must** cite at least one existing test or verification script path (`tests/*.rs` or `scripts/*`). Do not check off a feature until its end-to-end implementation and test/smoke path are verified.

## P0 — Core Editor, Markdown & Universal Parity (Shipped)

- [x] Native Win32 Fluent 2 tabbed editor shell, dark/light/warm Mica themes, DPI-scaled layout, crash-safe atomic save, and session recovery (`tests/agentic_features_tests.rs`, `tests/design_system_tests.rs`)
- [x] Full encoding & line-ending engine: UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1252 ANSI, CRLF/LF/CR conversion, `.LOG` timestamps, and text statistics (`tests/core_tests.rs`, `tests/core_fixture_tests.rs`)
- [x] Universal 43-extension / 13-format safe Reader View (including OneNote `.one`/`.onepkg` & Semantic HTML) (Markdown + GFM alerts, YAML frontmatter, JSON/JSONL, CSV/TSV, Log, Diff/Patch, YAML/TOML, INI/Properties, XML/HTML escaped, `.env` secret masking), math, Mermaid cards, and XSS-safe HTML5/`CF_HTML` export (`tests/format_readers_tests.rs`, `tests/markpad_parity_tests.rs`)
- [x] Notepad++ & Typora editing parity (`v1.7.0`): Line Operations (`Ctrl+D`, `Ctrl+Shift+Up`/`Down`, Sort Asc/Desc, Dedupe, Remove Empty, Trim Trailing), Case Conversions (`UPPER`/`lower`/`Title`), smart-toggle Markdown formatting (`Ctrl+B`, `Ctrl+I`, `Ctrl+Shift+E`), Per-Tab Read-Only Mode (`EM_SETREADONLY` + `RO` badge), and Tab Right-Click Context Menu (`tests/text_ops_tests.rs`)
- [x] Inline Find & Replace, Go To Line modal (`Ctrl+G`), Command Palette (`Ctrl+K`), in-Reader Find, and fast zero-alloc ASCII / flat-buffer Unicode case-insensitive search (`tests/core_tests.rs`, `tests/large_file_perf_tests.rs`, `tests/wave2_core_tests.rs`)
- [x] 20-language syntax highlighting, side-by-side diff engine, synchronized scroll guard, print-to-HTML, and AI output cleanup (`tests/wave2_core_tests.rs`, `tests/markpad_parity_tests.rs`, `tests/parity_win32_tests.rs`)
- [x] CVE-2026-20841 link sanitization, panic-free `src/core/` & `src/`, clipboard `GlobalFree` safety, and temp-file TOCTOU protection (`tests/core_tests.rs`, `tests/stress_fuzz_tests.rs`, `scripts/verify_guardrails.py`)
- [x] Typed platform-independent CLI contract (`--version`, `--help`, `--export-html --theme`, `--`, `--benchmark-exit`) with parent console attachment (`tests/cli_contract_tests.rs`)
- [x] Pure-Rust Regex Find & Replace (`.*`) + Extended Escape Mode (`\n`, `\r`, `\t`, `\\`) with `$1`/`\1` capture backreferences and ReDoS step-budget protection wired end-to-end into `FindBar` & `commands.rs` (`tests/regex_search_tests.rs`)
- [x] Evidence-backed clean-room parity & hostile-input corpus (`fixtures/corpus/` + `PROVENANCE.md`), public OSS launch readiness (`CLAUDE.md`, `CODE_OF_CONDUCT.md`, `CITATION.cff`, `docs/PRIVACY.md`, `docs/PITFALLS.md`, `docs/adr/`, `llms.txt`), synchronized version checker, and **38/38** mechanical guardrails (`tests/parity_corpus_tests.rs`, `scripts/verify_guardrails.py`, `scripts/bump_version.sh`)
- [x] Off-UI-thread async file open (`std::thread` + `WM_APP_FILE_LOADED`) with delayed 2dp Fluent 2 accent loading & hydration progress bar (`SHOW_DELAY_MS = 40 ms` no-flash gate, 60 fps sweep, `160 ms` `ease-out` finish, `SPI_GETCLIENTAREAANIMATION` reduced-motion support) (`tests/load_progress_tests.rs`)

## P0 — Highest-Priority Remaining Core Parity Features

- [x] **Find in Files (`Ctrl+Shift+F`)**: Recursive workspace/folder search with glob include/exclude filters, case/regex/extended toggles, open-buffer priority, headless CLI (`--find-in-files`), and native Win32 modal results dialog with click/Enter-to-open `file:line:col` (`tests/find_in_files_tests.rs`, `tests/cli_contract_tests.rs`)
- [x] **Line Bookmarks (`Ctrl+F2` / `F2` / `Shift+F2`)**: Left gutter bookmark indicators, wrap-around next/prev navigation, clear/invert bookmarks, and cut/copy/delete bookmarked & unbookmarked lines (`tests/bookmarks_tests.rs`)
- [x] **Typora Focus Mode & Typewriter Mode (`F8` / `F9`)**: Active-paragraph click-through dim overlays (`WS_EX_LAYERED | WS_EX_TRANSPARENT`) and reentrancy-safe vertical cursor centering (`tests/focus_mode_tests.rs`)

## P1 — Power-User Editing & Agentic MCP Capabilities

- [x] **Multi-Cursor & Column Block Editing (`Alt+Shift+Arrows` / `Ctrl+Alt+Click`)**: Simultaneous multi-caret editing (`Alt+Shift+Down/Up`), rectangular column copy/paste (`Alt+Shift+C`/`Alt+Shift+V`), and headless MCP `notezero_column_edit` tool (`tests/multi_cursor_tests.rs`, `tests/mcp_server_tests.rs`)
- [x] **Macro Record & Playback (`Ctrl+Shift+R`)**: Record/replay sequences of text_ops, case conversions, Clean AI, JSON formatting, bookmark deletions, and normal/extended/regex Replace All; save/load portable `.nzmacro` files (`tests/macros_tests.rs`, `tests/mcp_server_tests.rs`)
- [x] **Split-View Two-Document Compare & Clone to Other View**: View two independent tabs side-by-side (`Ctrl+Alt+D`) with live inline diff highlights, synchronized scroll, hunk navigation (`Alt+F7` / `Shift+Alt+F7`), and Clone to Other View (`Ctrl+Alt+C`) (`tests/split_compare_tests.rs`)
- [x] **Headless MCP Server Mode (`notezero --mcp`)**: Zero-dependency stdio JSON-RPC 2.0 (`2025-03-26`) server exposing 11 safe tools (`notezero_read_file`, `notezero_search_files`, `notezero_replace_in_file` with `dry_run=true` default & atomic temp-file save, `notezero_diff_files`, `notezero_export_html`, `notezero_text_ops`, `notezero_document_outline`, `notezero_run_macro`, `notezero_stats`, `notezero_clean_ai`, `notezero_column_edit`) (`tests/mcp_server_tests.rs`, `tests/cli_contract_tests.rs`)

## P2 — CI, Installer & Live Windows 11 Verification Hardening

- [x] **Woodpecker CI Activation**: Registered `joenayer/notezero` on the local Woodpecker CI server (`v3.20.1`, repo `#6` at `https://ci.jmcbinc.com/repos/6`) with `push`, `pull_request`, and `manual` triggers running alongside GitHub Actions (`.woodpecker.yml`, `scripts/verify_guardrails.py`).
- [x] **Zero-Admin Installer Default-App Parity**: Fold Start Menu shortcut, `App Paths`, `OpenWithList` MRU default-app registration, `RegisteredApplications`, and optional user `PATH` update into `scripts/install_notezero.ps1` with idempotent cleanup in `scripts/uninstall_context_menu.ps1` (`scripts/install_notezero.ps1`, `scripts/uninstall_context_menu.ps1`).
- [x] **Automated Drive D E2E Smoke Script**: Repeatable headless Windows 11 verification script covering CLI flags, `--mcp`, startup/5 MB/20 MB benchmarks, live Reader View RAM & Win32 `GetGuiResources` GDI/USER handle leak checks, and default `.txt`/`.md` association checks (`scripts/e2e_drive_d.ps1`).

## P2.5 — Storytold 20-Repo Clean-Room Parity Teardown Gaps (G1–G4, Shipped)

- [x] **G1 — OS-Native Spellcheck & Autocorrect (`F7`)**: Raw Win32 COM `ISpellCheckerFactory` / `ISpellChecker` (`CLSID 7AB36653-1796-484B-BDFA-E74F1DB7C1DC`) with zero extra crates, prose-vs-code filetype eligibility, code/URL/identifier skip tokenizer, and interactive `F7` replace/ignore flow (`tests/spellcheck_tests.rs`, `scripts/verify_guardrails.py`).
- [x] **G2 — Folder-as-Workspace Tree (`Ctrl+Shift+B`) & Quick Open (`Ctrl+Alt+O`)**: Pure-Rust bounded directory indexer with VCS/build exclusions, Fluent 2 left sidebar tree with expand/collapse & click-to-open, native `SHBrowseForFolderW`, and fuzzy Quick Open modal (`tests/workspace_tests.rs`, `scripts/verify_guardrails.py`).
- [x] **G3 — Zero-Prompt Dirty-Tab Session Restore**: Promptless window close preserving unsaved drafts (`<= MAX_DRAFT_BYTES`) in `session.nzs` toggleable via `File -> Zero-Prompt Session Restore`, persisted in `settings.ini` (`tests/agentic_features_tests.rs`, `tests/markpad_parity_tests.rs`, `scripts/verify_guardrails.py`).
- [x] **G4 — Delta-Style Sub-Line Inline Diff Highlighting**: Homologous removed/added line pairing with bounded token LCS (`O(N)` fallback on long lines) and theme-token sub-line emphasis pills in Reader View & Split-View Compare (`tests/inline_diff_tests.rs`, `scripts/verify_guardrails.py`).

## P3 — Micro-Optimizations & Polish (Shipped)

- [x] **Binary Size & Cold-Start Tuning**: Replaced `pulldown-cmark` (`unicase`/`memchr`/`bitflags`) and `HashMap`/`HashSet` (`hashbrown`/`SipHasher`) with a zero-dependency pure-Rust CommonMark + GFM parser (`src/core/reader_markdown.rs`, `src/core/reader_md_inline.rs`, `src/core/reader_md_tables.rs`), shrinking the stripped Win64 PE by `-182.0 KiB` to `831.0 KiB` (`< 900 KiB` target, **zero** external runtime crates in `src/core/`) (`scripts/verify_guardrails.py`, `scripts/e2e_drive_d.ps1`).
- [x] **Incremental Reader Parse Caching**: Chunk-level FNV-1a AST cache (`src/core/reader_cache.rs`) with global frontmatter/link-def invalidation, CommonMark-safe split boundaries, exact `source_line` offset shifting, and `>= 95%` chunk reuse on single-line edits in 10,000-line Markdown documents wired into both Win32 and Linux GTK Reader views (`tests/reader_cache_tests.rs`, `tests/large_file_perf_tests.rs`, `scripts/verify_guardrails.py`).

## P4 — v0.8.4 Craft-Inspired, Secret Shield, OneNote & Honest Audit Parity (Shipped)

- [x] **Secret Shield & Selection Inspector**: Deterministic secret blurring in Reader View with click-to-unblur/copy, `Copy Redacted`, status-bar selection inspector, `notezero.ini` persistence across open/restore, and scroll-culling-safe pill IDs (`tests/wave_a_formats_secret_shield_tests.rs`, `scripts/verify_guardrails.py`).
- [x] **Craft-Inspired PKM & CLI/MCP Parity**: Single `CommandSpec` registry + `--completions powershell|bash|zsh`, canonicalized symlink-safe `McpPathJail` (`--read-root`/`--write-root` + `--automation-*` Craft aliases), folder-as-notebook ordering (`_order.txt`/`notebook.toml`), clickable `[[WikiLinks]]` (with `#heading` jump) + Command Palette Backlinks, Fluent 2 YAML frontmatter pills + `#tag`/`todo:` line-jumping Quick Open, and `MIT OR Apache-2.0` dual licensing (`tests/craft_wave_1_2_tests.rs`, `scripts/e2e_drive_d.ps1`, `scripts/verify_guardrails.py`).
- [x] **Clean-Room Zero-Dep OneNote (`.one` / `.onepkg`) Reader**: Pure-Rust `[MS-ONESTORE]` (`OsidStreamNotPresent` bit 31, `0x021`/`0x024`/`0x025`/`0x026` Global ID tables, `IsReadOnly` JCID masking, OLE2/password encryption diagnostics), `[MS-ONE]` tree-to-Markdown renderer, and `[MS-CAB]` + MSZIP RFC 1951 DEFLATE reader wired into Win32/Linux Reader View, Open Dialog, Session Restore, Save As `.md`, `--export-html`, and MCP read-only guard (`tests/onenote_reader_tests.rs`, `scripts/verify_guardrails.py`).
