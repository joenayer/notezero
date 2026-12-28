#!/usr/bin/env python3
"""NoteZero SDLC & agentic-era guardrails verifier.

Enforces:
1. Zero `unsafe` keyword usage anywhere inside `src/core/`.
2. Zero `#[allow(...)]` or `#![allow(...)]` lint suppressions in `src/` or `tests/`.
3. Every `.rs` file under `src/` and `tests/` is strictly under 600 lines.
4. Zero stale brand leaks in tracked code/docs (excluding `CHANGELOG.md` historical notes).
5. `Cargo.toml` `[package]` name equals `notezero`.
6. Presence of CVE-2026-20841 link-guard tests in `tests/`.
7. Zero hardcoded CSS hex colors in `src/core/reader_html.rs` (all colors must come from
   `src/core/design_tokens.rs`) AND zero hardcoded `COLORREF`/`rgb(...)` in `src/win32/*.rs`
   outside `src/win32/theme.rs`.
8. Zero hardcoded font families (`"Segoe UI"`, `"Consolas"`, `"Cascadia"`) or `CreateFontW(`
   calls in `src/win32/*.rs` outside `src/win32/theme.rs`.
9. Zero raw unscaled chrome pixel constants (`TAB_BAR_HEIGHT`, `OUTLINE_WIDTH`,
   `STATUS_BAR_HEIGHT`, `ROW_HEIGHT`, `FIND_BAR_HEIGHT_`) defined in `src/win32/*.rs`.
10. Version sync: `Cargo.toml` `[package].version` (`X.Y.Z`) matches `assets/notezero.rc`
    `FILEVERSION X,Y,Z,0`, `PRODUCTVERSION X,Y,Z,0`, `"FileVersion"`, and `"ProductVersion"`.
11. PowerShell wildcard registry safety: `New-Item`, `Set-ItemProperty`, `Remove-Item`,
    `Test-Path`, or `Get-Item` in `scripts/*.ps1` targeting any registry path containing `*`
    must pass `-LiteralPath`.
12. Panic-free core production code: zero `.unwrap()`, `.expect()`, `panic!()`, `todo!()`,
    or `unimplemented!()` in `src/core/` non-test production code (outside `#[cfg(test)]`).
13. Win32 command ID wiring: every `pub const IDM_*` declared in `src/win32/mod.rs` must be
    referenced in `src/win32/commands.rs` (zero dead/unwired menu commands).
14. Temp-file TOCTOU safety: zero predictable static temp filenames (`notezero_print.html` or
    `{path}.notezero.tmp`) in `src/` — temporary files must be uniquely named and created with
    `create_new(true)`.
"""

from __future__ import annotations

import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAX_LINES = 600
ALLOW_RE = re.compile(r"#!?\s*\[\s*allow\s*\(")
UNSAFE_RE = re.compile(r"\bunsafe\b")
PACKAGE_NAME_RE = re.compile(r'^\s*name\s*=\s*"([^"]+)"\s*$')
PACKAGE_VERSION_RE = re.compile(r'^\s*version\s*=\s*"(\d+)\.(\d+)\.(\d+)(?:-[0-9A-Za-z.\-]+)?"\s*$')
PS_REG_CMDLET_RE = re.compile(
    r"\b(?:New-Item|Set-ItemProperty|Remove-Item|Test-Path|Get-Item)\b",
    re.IGNORECASE,
)
PS_LITERAL_PATH_RE = re.compile(r"(?:^|\s)-LiteralPath\b", re.IGNORECASE)
PS_INLINE_WILDCARD_REG_RE = re.compile(
    r"(?:HK(?:CU|LM|CR|U|CC):|Registry::)[^\"'`\r\n]*\*",
    re.IGNORECASE,
)
PS_VAR_ASSIGN_RE = re.compile(r"^\s*(\$[A-Za-z_]\w*)\s*=")
PS_FOREACH_RE = re.compile(
    r"\bforeach\s*\(\s*(\$[A-Za-z_]\w*)\s+in\s+(\$[A-Za-z_]\w*)\s*\)",
    re.IGNORECASE,
)
CSS_HEX_COLOR_RE = re.compile(r"(?<![&\w])#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{3})(?![0-9a-fA-F])")
WIN32_RAW_COLOR_RE = re.compile(r"\brgb\s*\(|\bCOLORREF\b|0x00[0-9a-fA-F]{6}\b")
WIN32_RAW_FONT_RE = re.compile(r'"Segoe UI"|"Consolas"|"Cascadia[^"]*"|\bCreateFontW\s*\(')
WIN32_UNSCALED_CONST_RE = re.compile(
    r"\b(?:pub(?:\([^)]*\))?\s+)?const\s+(?:TAB_BAR_HEIGHT|OUTLINE_WIDTH|STATUS_BAR_HEIGHT|ROW_HEIGHT|FIND_BAR_HEIGHT_\w*)\b"
)
CORE_PANIC_RE = re.compile(
    r"\.unwrap\s*\(|\.expect\s*\(|\b(?:panic|todo|unimplemented)!\s*[\(\[\{]"
)
CFG_TEST_RE = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
WIN32_IDM_DECL_RE = re.compile(r"\bpub\s+const\s+(IDM_[A-Z0-9_]+)\s*:\s*usize\b")

# Constructed via concatenation so this script never triggers its own scan if inspected.
STALE_BRANDS = (
    "rusty" + "pad",
    "ferrite" + "pad",
    "read" + "pad",
)
STALE_BRAND_RE = re.compile("|".join(STALE_BRANDS), re.IGNORECASE)
BRAND_SCAN_EXCLUDED = {
    "CHANGELOG.md",
    "scripts/verify_guardrails.py",
}
BINARY_EXTENSIONS = {
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".ico",
    ".webp",
    ".pdf",
    ".exe",
    ".dll",
    ".zip",
    ".woff",
    ".woff2",
}


def strip_comments_and_strings(code: str) -> str:
    """Removes line/block comments and string literals for accurate keyword checks."""
    out: list[str] = []
    i = 0
    n = len(code)
    while i < n:
        if code[i : i + 2] == "//":
            nl = code.find("\n", i)
            if nl == -1:
                break
            out.append("\n")
            i = nl + 1
        elif code[i : i + 2] == "/*":
            end = code.find("*/", i + 2)
            if end == -1:
                out.append("\n" * code[i:].count("\n"))
                break
            out.append("\n" * code[i : end + 2].count("\n"))
            i = end + 2
        elif code[i] == '"':
            i += 1
            while i < n:
                if code[i] == "\\":
                    if i + 1 < n and code[i + 1] == "\n":
                        out.append("\n")
                    i += 2
                elif code[i] == '"':
                    i += 1
                    break
                else:
                    if code[i] == "\n":
                        out.append("\n")
                    i += 1
        else:
            out.append(code[i])
            i += 1
    return "".join(out)


def strip_cfg_test_items(cleaned: str) -> str:
    """Blanks out #[cfg(test)] items while preserving line numbers for production-only scans."""
    chars = list(cleaned)
    n = len(chars)
    pos = 0
    while True:
        m = CFG_TEST_RE.search(cleaned, pos)
        if not m:
            break
        i = m.end()
        # Advance to the opening brace of the annotated item, or a semicolon for `mod tests;`.
        while i < n and chars[i] not in "{;":
            i += 1
        if i >= n:
            break
        if chars[i] == ";":
            pos = i + 1
            continue
        depth = 0
        while i < n:
            ch = chars[i]
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    chars[i] = " "
                    i += 1
                    break
            if ch != "\n":
                chars[i] = " "
            i += 1
        pos = i
    return "".join(chars)


def list_tracked_files() -> list[pathlib.Path]:
    """Returns all git-tracked files, falling back to a workspace walk if git is unavailable."""
    try:
        proc = subprocess.run(
            ["git", "ls-files", "-z"],
            cwd=ROOT,
            check=True,
            capture_output=True,
        )
        raw = proc.stdout.decode("utf-8", errors="replace")
        paths = [ROOT / p for p in raw.split("\0") if p]
        return [p for p in paths if p.is_file()]
    except (OSError, subprocess.CalledProcessError):
        return sorted(
            p
            for p in ROOT.rglob("*")
            if p.is_file() and ".git" not in p.parts and "target" not in p.parts
        )


def check_cargo_package_name(errors: list[str]) -> None:
    cargo_toml = ROOT / "Cargo.toml"
    if not cargo_toml.is_file():
        errors.append("Cargo.toml: file missing")
        return

    in_package = False
    found_name: str | None = None
    for line in cargo_toml.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            in_package = stripped == "[package]"
            continue
        if in_package:
            m = PACKAGE_NAME_RE.match(line)
            if m:
                found_name = m.group(1)
                break

    if found_name != "notezero":
        errors.append(
            f'Cargo.toml: [package].name is {found_name!r} (must be "notezero")'
        )


def check_cve_link_guard_tests(test_files: list[pathlib.Path], errors: list[str]) -> None:
    has_cve_test = False
    has_is_safe_link = False
    for path in test_files:
        text = path.read_text(encoding="utf-8")
        if re.search(r"fn\s+\w*cve_2026_20841\w*\s*\(", text, re.IGNORECASE):
            has_cve_test = True
        if "is_safe_link" in text:
            has_is_safe_link = True

    if not (has_cve_test and has_is_safe_link):
        errors.append(
            "tests/: missing CVE-2026-20841 link-guard test covering `is_safe_link`"
        )


def check_design_token_purity(errors: list[str]) -> None:
    """Rule 7: Enforce single source of truth for colors across reader_html.rs and src/win32/."""
    reader_html = ROOT / "src" / "core" / "reader_html.rs"
    if reader_html.is_file():
        for idx, line in enumerate(reader_html.read_text(encoding="utf-8").splitlines(), start=1):
            stripped = line.lstrip()
            if stripped.startswith("//"):
                continue
            m = CSS_HEX_COLOR_RE.search(line)
            if m:
                errors.append(
                    f"src/core/reader_html.rs:{idx}: hardcoded CSS hex color {m.group(0)!r} "
                    "(must come from src/core/design_tokens.rs)"
                )

    win32_dir = ROOT / "src" / "win32"
    if win32_dir.is_dir():
        for path in sorted(win32_dir.rglob("*.rs")):
            rel = path.relative_to(ROOT)
            if rel.as_posix() == "src/win32/theme.rs":
                continue
            text = path.read_text(encoding="utf-8")
            cleaned = strip_comments_and_strings(text)
            for idx, line in enumerate(cleaned.splitlines(), start=1):
                m = WIN32_RAW_COLOR_RE.search(line)
                if m:
                    errors.append(
                        f"{rel.as_posix()}:{idx}: hardcoded Win32 color {m.group(0)!r} outside src/win32/theme.rs"
                    )


def check_win32_fonts_and_dpi(errors: list[str]) -> None:
    """Rules 8 & 9: Enforce centralized Win32 fonts in theme.rs and zero unscaled chrome constants."""
    win32_dir = ROOT / "src" / "win32"
    if not win32_dir.is_dir():
        return
    for path in sorted(win32_dir.rglob("*.rs")):
        rel = path.relative_to(ROOT).as_posix()
        text = path.read_text(encoding="utf-8")
        for idx, line in enumerate(text.splitlines(), start=1):
            stripped = line.lstrip()
            if stripped.startswith("//"):
                continue
            if rel != "src/win32/theme.rs":
                mf = WIN32_RAW_FONT_RE.search(line)
                if mf:
                    errors.append(
                        f"{rel}:{idx}: hardcoded font/CreateFontW {mf.group(0)!r} outside src/win32/theme.rs (Rule 8)"
                    )
            mc = WIN32_UNSCALED_CONST_RE.search(line)
            if mc:
                errors.append(
                    f"{rel}:{idx}: raw unscaled chrome pixel constant {mc.group(0)!r} (Rule 9: use LayoutMetrics::for_dpi)"
                )


def check_version_sync(errors: list[str]) -> None:
    """Rule 10: Assert Cargo.toml [package].version matches assets/notezero.rc VERSIONINFO."""
    cargo_toml = ROOT / "Cargo.toml"
    rc_file = ROOT / "assets" / "notezero.rc"
    if not cargo_toml.is_file() or not rc_file.is_file():
        errors.append("Rule 10: Cargo.toml or assets/notezero.rc missing")
        return

    in_package = False
    version_parts: tuple[str, str, str] | None = None
    for line in cargo_toml.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            in_package = stripped == "[package]"
            continue
        if in_package:
            m = PACKAGE_VERSION_RE.match(line)
            if m:
                version_parts = (m.group(1), m.group(2), m.group(3))
                break

    if version_parts is None:
        errors.append("Rule 10: could not parse [package].version (X.Y.Z) in Cargo.toml")
        return

    major, minor, patch = version_parts
    ver_dot = f"{major}.{minor}.{patch}"
    ver_comma = f"{major},{minor},{patch},0"
    rc_text = rc_file.read_text(encoding="utf-8")

    expected_exact = (
        f"FILEVERSION {ver_comma}",
        f"PRODUCTVERSION {ver_comma}",
        f'"FileVersion", "{ver_dot}.0\\0"',
    )
    for token in expected_exact:
        if token not in rc_text:
            errors.append(
                f"assets/notezero.rc: missing {token!r} matching Cargo.toml version {ver_dot} (Rule 10)"
            )

    prod_ver_ok = (
        f'"ProductVersion", "{ver_dot}.0\\0"' in rc_text
        or f'"ProductVersion", "{ver_dot}\\0"' in rc_text
    )
    if not prod_ver_ok:
        errors.append(
            f'assets/notezero.rc: missing "ProductVersion", "{ver_dot}.0\\0" '
            f'(or "{ver_dot}\\0") matching Cargo.toml version {ver_dot} (Rule 10)'
        )


def check_powershell_wildcard_registry_safety(errors: list[str]) -> None:
    """Rule 11: Reject PS registry cmdlets targeting wildcard (*) registry paths without -LiteralPath."""
    scripts_dir = ROOT / "scripts"
    if not scripts_dir.is_dir():
        return

    for path in sorted(scripts_dir.glob("*.ps1")):
        rel = path.relative_to(ROOT).as_posix()
        lines = path.read_text(encoding="utf-8").splitlines()
        in_block_comment = False
        wildcard_vars: set[str] = set()
        pending_array_var: str | None = None

        for idx, raw_line in enumerate(lines, start=1):
            stripped = raw_line.strip()
            if in_block_comment:
                if "#>" in stripped:
                    in_block_comment = False
                continue
            if stripped.startswith("<#"):
                if "#>" not in stripped[2:]:
                    in_block_comment = True
                continue
            if stripped.startswith("#"):
                continue

            # Track variables holding wildcard registry paths (including multi-line @(...) arrays).
            if pending_array_var is not None:
                if PS_INLINE_WILDCARD_REG_RE.search(raw_line) or any(
                    v in raw_line for v in wildcard_vars
                ):
                    wildcard_vars.add(pending_array_var)
                if ")" in raw_line:
                    pending_array_var = None

            m_assign = PS_VAR_ASSIGN_RE.match(raw_line)
            if m_assign:
                var_name = m_assign.group(1)
                rhs = raw_line[m_assign.end() :]
                if PS_INLINE_WILDCARD_REG_RE.search(rhs) or any(
                    re.search(rf"{re.escape(v)}\b", rhs) for v in wildcard_vars
                ):
                    wildcard_vars.add(var_name)
                elif "@(" in rhs and ")" not in rhs:
                    pending_array_var = var_name

            m_foreach = PS_FOREACH_RE.search(raw_line)
            if m_foreach:
                loop_var, iter_var = m_foreach.group(1), m_foreach.group(2)
                if iter_var in wildcard_vars:
                    wildcard_vars.add(loop_var)

            if not PS_REG_CMDLET_RE.search(raw_line):
                continue

            targets_wildcard_reg = bool(PS_INLINE_WILDCARD_REG_RE.search(raw_line)) or any(
                re.search(rf"{re.escape(v)}\b", raw_line) for v in wildcard_vars
            )
            if targets_wildcard_reg and not PS_LITERAL_PATH_RE.search(raw_line):
                errors.append(
                    f"{rel}:{idx}: PowerShell registry cmdlet targets wildcard (*) registry path without -LiteralPath (Rule 11)"
                )


def check_win32_command_id_wiring(errors: list[str]) -> None:
    """Rule 13: Every `pub const IDM_*` in src/win32/mod.rs must be wired in src/win32/commands.rs."""
    mod_rs = ROOT / "src" / "win32" / "mod.rs"
    cmds_rs = ROOT / "src" / "win32" / "commands.rs"
    if not mod_rs.is_file() or not cmds_rs.is_file():
        return
    cmds_text = strip_comments_and_strings(cmds_rs.read_text(encoding="utf-8"))
    for idx, line in enumerate(mod_rs.read_text(encoding="utf-8").splitlines(), start=1):
        m = WIN32_IDM_DECL_RE.search(line)
        if not m:
            continue
        idm = m.group(1)
        if not re.search(rf"\b{re.escape(idm)}\b", cmds_text):
            errors.append(
                f"src/win32/mod.rs:{idx}: `{idm}` is declared but never dispatched in src/win32/commands.rs (Rule 13)"
            )


def check_temp_file_safety(src_files: list[pathlib.Path], errors: list[str]) -> None:
    """Rule 14: Ban predictable static temp filenames in src/ to prevent TOCTOU/symlink races."""
    banned_literals = ('"notezero_print.html"', '".notezero.tmp"', '{path}.notezero.tmp')
    for path in src_files:
        rel = path.relative_to(ROOT).as_posix()
        for idx, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
            stripped = line.lstrip()
            if stripped.startswith("//"):
                continue
            for lit in banned_literals:
                if lit in line:
                    errors.append(
                        f"{rel}:{idx}: predictable static temp filename {lit!r} (Rule 14: use unique create_new(true) temp files)"
                    )


def check_goto_dialog_wired(errors: list[str]) -> None:
    """Rule 15: IDM_EDIT_GOTO must open the real modal Go To Line dialog, never a show_info stub."""
    cmd_path = ROOT / "src" / "win32" / "commands.rs"
    if not cmd_path.exists():
        return
    text = cmd_path.read_text(encoding="utf-8")
    if "IDM_EDIT_GOTO => show_goto_line_dialog(self)" not in text:
        errors.append(
            "src/win32/commands.rs: IDM_EDIT_GOTO must delegate to show_goto_line_dialog(self) (Rule 15)"
        )


def check_endstate_verified_paths(errors: list[str]) -> None:
    """Rule 18: Every checked-off `- [x]` item in ENDSTATE.md must cite an existing test/script path."""
    endstate = ROOT / "ENDSTATE.md"
    if not endstate.is_file():
        errors.append("ENDSTATE.md: missing canonical roadmap file (Rule 18)")
        return
    path_re = re.compile(r"`((?:tests|scripts)/[A-Za-z0-9_./-]+)`")
    for idx, line in enumerate(endstate.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.lstrip().startswith("- [x]"):
            continue
        cited = path_re.findall(line)
        if not cited:
            errors.append(
                f"ENDSTATE.md:{idx}: checked-off item must cite at least one verified `tests/...` or `scripts/...` path (Rule 18)"
            )
            continue
        for rel in cited:
            if not (ROOT / rel).is_file():
                errors.append(
                    f"ENDSTATE.md:{idx}: cited verification path `{rel}` does not exist (Rule 18)"
                )


def check_zero_secrets_and_private_data(errors: list[str]) -> None:
    """Rule 19: Zero personal home paths, private hostnames, or leaked secret tokens in tracked files."""
    private_patterns = (
        re.compile(r"/home/" + "joel" + r"[a-z0-9_-]*", re.IGNORECASE),
        re.compile(r"C:\\Users\\" + "joel" + r"[a-z0-9_-]*", re.IGNORECASE),
        re.compile(r"\bDESKTOP-" + "59PPD4C" + r"\b", re.IGNORECASE),
        re.compile(r"\b(?:ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{20,}|AKIA(?!IOSFODNN7EXAMPLE\b)[0-9A-Z]{16})\b"),
    )
    for path in list_tracked_files():
        rel_posix = path.relative_to(ROOT).as_posix()
        if rel_posix == "scripts/verify_guardrails.py" or path.suffix.lower() in BINARY_EXTENSIONS:
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        for idx, line in enumerate(text.splitlines(), start=1):
            for pat in private_patterns:
                m = pat.search(line)
                if m:
                    errors.append(
                        f"{rel_posix}:{idx}: forbidden private path/hostname/secret {m.group(0)!r} (Rule 19)"
                    )


def check_public_oss_readiness(errors: list[str]) -> None:
    """Rule 20: Required public OSS community, privacy, architecture, and agent-contract files must exist."""
    required = (
        "README.md",
        "LICENSE",
        "CONTRIBUTING.md",
        "SECURITY.md",
        "CODE_OF_CONDUCT.md",
        "AGENTS.md",
        "CLAUDE.md",
        "CONSTRAINTS.md",
        "ENDSTATE.md",
        "CHANGELOG.md",
        "CITATION.cff",
        "llms.txt",
        ".gitattributes",
        "docs/ARCHITECTURE.md",
        "docs/PRIVACY.md",
        "docs/PITFALLS.md",
        "docs/GLOSSARY.md",
        ".github/ISSUE_TEMPLATE/config.yml",
        ".github/PULL_REQUEST_TEMPLATE.md",
    )
    for rel in required:
        if not (ROOT / rel).is_file():
            errors.append(f"{rel}: missing required public OSS file (Rule 20)")
    claude_md = ROOT / "CLAUDE.md"
    if claude_md.is_file() and "@AGENTS.md" not in claude_md.read_text(encoding="utf-8"):
        errors.append("CLAUDE.md: must delegate to @AGENTS.md (Rule 20)")


def check_zero_tracked_clutter(errors: list[str]) -> None:
    """Rule 21: Zero tracked build outputs, archives, executables, or logs."""
    banned_prefixes = ("target/", "dist/", "logs/")
    banned_suffixes = (".exe", ".zip", ".tar.gz", ".pyc")
    for path in list_tracked_files():
        rel_posix = path.relative_to(ROOT).as_posix()
        if rel_posix.startswith(banned_prefixes) or rel_posix.lower().endswith(banned_suffixes):
            errors.append(f"{rel_posix}: forbidden tracked build/binary artifact (Rule 21)")


def check_citation_and_corpus_provenance(errors: list[str]) -> None:
    """Rule 22: CITATION.cff version must match Cargo.toml and every corpus fixture must have provenance."""
    cargo_text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^version\s*=\s*"(\d+\.\d+\.\d+(?:-[0-9A-Za-z.\-]+)?)"', cargo_text, re.M)
    if m:
        ver = m.group(1)
        cff = ROOT / "CITATION.cff"
        if cff.is_file() and f'version: "{ver}"' not in cff.read_text(encoding="utf-8"):
            errors.append(
                f'CITATION.cff: version out of sync with Cargo.toml ({ver}) (Rule 22)'
            )
    corpus_dir = ROOT / "fixtures" / "corpus"
    prov = corpus_dir / "PROVENANCE.md"
    if not prov.is_file():
        errors.append("fixtures/corpus/PROVENANCE.md: missing parity corpus provenance (Rule 22)")
        return
    prov_text = prov.read_text(encoding="utf-8")
    for item in sorted(corpus_dir.iterdir()):
        if item.is_file() and item.name != "PROVENANCE.md" and item.name not in prov_text:
            errors.append(
                f"fixtures/corpus/{item.name}: missing provenance entry in fixtures/corpus/PROVENANCE.md (Rule 22)"
            )


def check_win32_menu_reachability(errors: list[str]) -> None:
    """Rule 23: Every `pub const IDM_*` in src/win32/mod.rs must be reachable from a Win32 UI surface."""
    mod_rs = ROOT / "src" / "win32" / "mod.rs"
    if not mod_rs.is_file():
        return
    ui_surfaces = [
        p
        for p in sorted((ROOT / "src" / "win32").glob("*.rs"))
        if p.name not in {"mod.rs", "commands.rs"}
    ]
    ui_corpus = "\n".join(
        strip_comments_and_strings(p.read_text(encoding="utf-8")) for p in ui_surfaces
    )
    for idx, line in enumerate(mod_rs.read_text(encoding="utf-8").splitlines(), start=1):
        m = WIN32_IDM_DECL_RE.search(line)
        if not m:
            continue
        idm = m.group(1)
        if not re.search(rf"\b{re.escape(idm)}\b", ui_corpus):
            errors.append(
                f"src/win32/mod.rs:{idx}: `{idm}` is never referenced in any Win32 UI surface (Rule 23)"
            )


def check_core_isolation_and_p0_tests(errors: list[str]) -> None:
    """Rule 24: src/core/ must not import UI/OS layers, and P0 core parity modules must have dedicated tests."""
    forbidden_re = re.compile(r"\b(?:crate::win32|crate::linux_ui|windows_sys)\b")
    for path in sorted((ROOT / "src" / "core").glob("*.rs")):
        cleaned = strip_comments_and_strings(path.read_text(encoding="utf-8"))
        m = forbidden_re.search(cleaned)
        if m:
            rel = path.relative_to(ROOT).as_posix()
            errors.append(
                f"{rel}: forbidden UI/OS import {m.group(0)!r} inside platform-independent src/core/ (Rule 24)"
            )
    required_p0_tests = [
        ("src/core/find_in_files.rs", "tests/find_in_files_tests.rs"),
        ("src/core/bookmarks.rs", "tests/bookmarks_tests.rs"),
        ("src/core/focus_mode.rs", "tests/focus_mode_tests.rs"),
    ]
    for src_rel, test_rel in required_p0_tests:
        if (ROOT / src_rel).is_file() and not (ROOT / test_rel).is_file():
            errors.append(f"{src_rel}: missing dedicated P0 integration test {test_rel} (Rule 24)")


def check_ci_woodpecker_parity(errors: list[str]) -> None:
    """Rule 25: .github/workflows/ci.yml and .woodpecker.yml must both enforce core CI gates."""
    ci_files = [
        ROOT / ".github" / "workflows" / "ci.yml",
        ROOT / ".woodpecker.yml",
    ]
    required_tokens = (
        "verify_guardrails.py",
        "cargo test",
        "x86_64-pc-windows-gnu",
        "1048576",
    )
    for path in ci_files:
        rel = path.relative_to(ROOT).as_posix()
        if not path.is_file():
            errors.append(f"{rel}: missing CI pipeline file (Rule 25)")
            continue
        text = path.read_text(encoding="utf-8")
        for token in required_tokens:
            if token not in text:
                errors.append(f"{rel}: missing required CI gate token {token!r} (Rule 25)")


def check_stale_brands(errors: list[str]) -> int:
    tracked = list_tracked_files()
    scanned = 0
    for path in tracked:
        rel_posix = path.relative_to(ROOT).as_posix()
        if rel_posix in BRAND_SCAN_EXCLUDED:
            continue
        if path.suffix.lower() in BINARY_EXTENSIONS:
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        scanned += 1
        for idx, line in enumerate(text.splitlines(), start=1):
            m = STALE_BRAND_RE.search(line)
            if m:
                errors.append(
                    f"{rel_posix}:{idx}: stale brand reference {m.group(0)!r}"
                )
    return scanned


def main() -> int:
    errors: list[str] = []
    src_files = sorted((ROOT / "src").rglob("*.rs"))
    test_files = sorted((ROOT / "tests").rglob("*.rs"))
    rs_files = src_files + test_files
    if not rs_files:
        print("FAIL: no .rs files found", file=sys.stderr)
        return 1

    for path in rs_files:
        rel = path.relative_to(ROOT)
        text = path.read_text(encoding="utf-8")
        lines = text.splitlines()

        if len(lines) >= MAX_LINES:
            errors.append(f"{rel}: {len(lines)} lines (must be < {MAX_LINES})")

        for idx, line in enumerate(lines, start=1):
            if ALLOW_RE.search(line):
                errors.append(f"{rel}:{idx}: forbidden #[allow(...)] suppression")

        if rel.parts[:2] == ("src", "core"):
            cleaned = strip_comments_and_strings(text)
            if UNSAFE_RE.search(cleaned):
                errors.append(f"{rel}: forbidden `unsafe` in src/core/")
            prod_only = strip_cfg_test_items(cleaned)
            for idx, line in enumerate(prod_only.splitlines(), start=1):
                mp = CORE_PANIC_RE.search(line)
                if mp:
                    errors.append(
                        f"{rel.as_posix()}:{idx}: forbidden panic/unwrap/todo {mp.group(0)!r} "
                        "in src/core/ production code (Rule 12)"
                    )
        elif rel.parts[:1] == ("src",):
            cleaned = strip_comments_and_strings(text)
            prod_only = strip_cfg_test_items(cleaned)
            for idx, line in enumerate(prod_only.splitlines(), start=1):
                mu = re.search(r"\.(?:unwrap|expect)\s*\(", line)
                if mu:
                    errors.append(
                        f"{rel.as_posix()}:{idx}: forbidden {mu.group(0)!r} "
                        "in src/ production code (Rule 16)"
                    )
            if "GlobalAlloc(" in prod_only and "GlobalFree(" not in prod_only:
                errors.append(
                    f"{rel.as_posix()}: GlobalAlloc( without GlobalFree( error-path cleanup (Rule 17)"
                )

    check_cargo_package_name(errors)
    check_cve_link_guard_tests(test_files, errors)
    check_design_token_purity(errors)
    check_win32_fonts_and_dpi(errors)
    check_version_sync(errors)
    check_powershell_wildcard_registry_safety(errors)
    check_win32_command_id_wiring(errors)
    check_temp_file_safety(src_files, errors)
    check_goto_dialog_wired(errors)
    check_endstate_verified_paths(errors)
    check_zero_secrets_and_private_data(errors)
    check_public_oss_readiness(errors)
    check_zero_tracked_clutter(errors)
    check_citation_and_corpus_provenance(errors)
    check_win32_menu_reachability(errors)
    check_core_isolation_and_p0_tests(errors)
    check_ci_woodpecker_parity(errors)
    check_p1_mcp_macro_and_win32_size_hygiene(errors)
    check_p2_installer_and_e2e_harness(errors)
    check_storytold_g1_g4_and_sort_hygiene(errors)
    check_p3_zero_crate_core_and_incremental_reader(errors)
    check_v080_audit_hardening_invariants(errors)
    check_v082_perf_reader_linux_craft(errors)
    check_v083_async_fif_linux_replace_session(errors)
    check_v084_linux_fif_and_win32_match_badge(errors)
    check_wave_a_html_secret_shield_and_installer_sync(errors)
    check_craft_waves_1_2_invariants(errors)
    check_onenote_reader_invariants(errors)
    check_v084_honest_audit_invariants(errors)
    check_v084_hardening_and_linux_parity(errors)
    check_v084_linux_qa_dogfood_fixes(errors)
    check_v084_readonly_mutation_guards(errors)
    check_v084_linux_undo_and_portable_fixes(errors)
    check_v084_large_file_undo_budget(errors)
    check_v084_round6_qa_fixes(errors)
    check_v084_round7_qa_fixes(errors)
    check_v084_utf8_safe_slicing(errors)
    check_v084_cli_root_validation(errors)
    check_v084_regex_large_file_scaling(errors)
    check_v084_readonly_atomic_write_guard(errors)
    check_v084_inline_footnote_colon_guard(errors)
    check_v084_clean_ai_zwj_preservation_guard(errors)
    check_v084_macro_output_budget_guard(errors)
    check_v084_linux_recovery_timer_guard(errors)
    check_v084_regex_dollar_escape_guard(errors)
    check_v084_regex_lazy_boundary_flags_guard(errors)
    check_v084_find_bar_parity_guard(errors)
    check_v084_line_numbers_and_live_syntax_guard(errors)
    check_v084_code_assist_and_win32_syntax_guard(errors)
    check_v084_typora_live_markdown_guard(errors)
    check_v084_reader_bitmap_and_paste_guard(errors)
    check_v084_md_table_editing_guard(errors)
    check_v084_md_syntax_hiding_guard(errors)
    check_v084_mermaid_visual_guard(errors)
    check_v084_math_visual_guard(errors)
    check_v084_pdf_export_guard(errors)
    check_v084_pdf_visual_embed_guard(errors)
    check_v084_linux_pdf_html_export_guard(errors)
    check_v084_pdf_symbol_font_guard(errors)
    check_v084_code_folding_guard(errors)
    check_v084_cli_atomic_export_guard(errors)
    check_v084_interactive_fold_edit_guard(errors)
    check_v084_multicursor_and_linux_fold_gutter_guard(errors)
    check_v084_replace_in_files_and_p2_cleanups_guard(errors)
    check_v084_pe_trim_code_outline_and_md_list_guard(errors)
    check_v084_block_indent_and_ordered_renumber_guard(errors)
    check_v084_issue_134_and_pe_trim_guard(errors)
    check_v084_linux_outline_bookmarks_palette_guard(errors)
    check_v084_win32_closed_tab_ram_and_idle_cpu_guard(errors)
    check_v084_linux_watch_and_split_compare_guard(errors)
    check_v084_linux_macros_guard(errors)
    check_v084_linux_spellcheck_guard(errors)
    check_v084_linux_print_guard(errors)
    check_v084_linux_workspace_tree_guard(errors)
    check_v084_issue_144_suppress_change_guard(errors)
    check_v084_issue_149_xdg_open_guard(errors)
    check_v084_issue_150_151_large_file_memory_guard(errors)
    check_v084_issue_153_startup_editor_focus_guard(errors)
    check_v084_issue_155_session_restore_dirty_tab_label_guard(errors)
    check_v084_linux_focus_typewriter_goto_guard(errors)
    check_v084_issue_159_unsaved_dialog_escape_guard(errors)
    check_v084_linux_text_ops_and_md_format_guard(errors)
    check_v084_linux_tab_productivity_suite_guard(errors)
    check_v084_issue_162_linux_cycle_tab_focus_guard(errors)
    check_v084_linux_selection_status_inspector_guard(errors)
    check_v084_issue_165_linux_tab_click_close_focus_guard(errors)
    check_v084_issue_167_linux_transient_status_notice_guard(errors)
    check_v084_issue_169_linux_mode_switch_focus_guard(errors)
    check_v084_linux_secret_shield_parity_guard(errors)
    check_v084_linux_settings_persistence_guard(errors)
    check_v084_linux_sync_scroll_parity_guard(errors)
    check_v084_linux_recent_files_parity_guard(errors)
    check_v084_linux_reader_search_parity_guard(errors)
    check_v084_linux_search_badge_parity_guard(errors)
    check_v084_linux_inline_diff_parity_guard(errors)
    check_v084_linux_json_fmt_parity_guard(errors)
    check_v084_linux_agent_tools_parity_guard(errors)
    check_v084_linux_workflow_ops_parity_guard(errors)
    check_v084_linux_bookmark_ops_parity_guard(errors)
    check_v084_linux_table_text_parity_guard(errors)
    check_v084_linux_zoom_format_palette_parity_guard(errors)
    check_v084_linux_core_palette_parity_guard(errors)
    check_v084_linux_bracket_task_ops_parity_guard(errors)
    check_v084_linux_disk_diff_html_theme_parity_guard(errors)
    check_v084_linux_zero_prompt_session_exit_guard(errors)
    check_v084_linux_view_chrome_nav_parity_guard(errors)
    check_v084_linux_autosave_tail_window_parity_guard(errors)
    check_v084_linux_encoding_eol_about_parity_guard(errors)
    check_v084_linux_find_mc_compare_palette_parity_guard(errors)
    check_v084_linux_column_theme_exit_palette_parity_guard(errors)
    check_v084_linux_edit_clipboard_settings_palette_parity_guard(errors)
    check_v084_linux_mc_palette_shortcut_preserve_guard(errors)
    check_v084_linux_font_accent_parity_guard(errors)
    check_v084_linux_fold_auto_unfold_reproject_guard(errors)
    check_v084_linux_font_chooser_pango_gtypes_guard(errors)
    check_v084_lossy_ansi_save_guard(errors)
    check_v084_linux_macro_record_case_bookmarks_guard(errors)
    check_v084_find_in_files_invalid_regex_guard(errors)
    check_v084_linux_large_file_undo_redo_guard(errors)
    check_v084_cli_positional_flag_guard(errors)
    check_v084_linux_export_secret_shield_guard(errors)
    check_v084_linux_replace_in_files_watch_sync_guard(errors)
    check_v084_linux_dirty_preserves_meta_dirty_guard(errors)
    check_v084_win32_dirty_preserves_meta_dirty_guard(errors)
    check_v084_win32_rif_meta_dirty_and_reopen_secret_shield_guard(errors)
    check_v084_win32_diff_secret_shield_and_watcher_dirty_guard(errors)
    check_v084_linux_watcher_and_exit_meta_dirty_guard(errors)
    check_v084_linux_remaining_meta_dirty_parity_guard(errors)
    check_v084_win32_remaining_meta_dirty_parity_guard(errors)
    check_v084_linux_is_unsaved_parity_guard(errors)
    check_v084_linux_sync_dirty_parity_guard(errors)
    check_v084_win32_sync_and_clear_dirty_parity_guard(errors)
    check_v084_linux_clear_dirty_parity_guard(errors)
    check_v084_cross_platform_mark_meta_dirty_parity_guard(errors)
    check_v084_core_save_reload_parity_guard(errors)
    check_v084_linux_watch_reload_helper_extraction_guard(errors)
    check_v084_core_reload_decode_parity_guard(errors)
    check_v084_win32_rif_reload_and_cursor_boundary_parity_guard(errors)
    check_v084_win32_print_extract_and_reload_polish_guard(errors)
    check_v084_win32_commands_extract_and_focus_tokens_guard(errors)
    check_v084_linux_print_cups_extract_and_r149_polish_guard(errors)
    check_v084_linux_mod_tab_open_extract_and_r150_polish_guard(errors)
    check_v084_linux_gtk_ffi_loader_extract_and_r151_polish_guard(errors)
    check_v084_linux_spellcheck_cli_extract_and_r152_polish_guard(errors)
    check_v084_linux_find_bar_helpers_extract_and_r153_polish_guard(errors)
    check_v084_linux_large_file_decode_extract_and_r154_polish_guard(errors)
    check_v084_linux_outline_line_helpers_extract_guard(errors)
    check_v084_linux_tab_ops_helpers_extract_and_r156_polish_guard(errors)
    check_v084_win32_app_editor_ops_extract_and_r157_polish_guard(errors)
    check_v084_win32_fluent_gdi_primitives_extract_guard(errors)
    check_v084_linux_font_accent_css_extract_guard(errors)
    check_v084_core_md_table_parse_extract_and_r160_polish_guard(errors)
    scanned_files = check_stale_brands(errors)

    if errors:
        print("GUARDRAILS FAILED:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(
        f"GUARDRAILS PASS (161/161): {len(rs_files)} Rust files & {scanned_files} tracked files verified "
        f"(0 unsafe in src/core/, 0 #[allow(...)], all < {MAX_LINES} lines, "
        f'0 stale brand leaks, Cargo.toml name == "notezero", CVE-2026-20841 tests present, '
        f"0 hardcoded colors/fonts outside design_tokens/theme, 0 unscaled chrome constants, "
        f"Cargo.toml/notezero.rc/CITATION.cff version synced, PowerShell wildcard registry safety verified, "
        f"0 panic/unwrap/todo in src/core/ production code, all IDM_* commands wired & reachable, "
        f"Rule 14 temp safety, Rule 15 Go To dialog, Rule 16 zero unwrap/expect in src/, "
        f"Rule 17 GlobalFree cleanup, Rule 18 ENDSTATE.md verified paths, "
        f"Rule 19 zero private data/secrets, Rule 20 public OSS readiness, "
        f"Rule 21 zero tracked clutter, Rule 22 corpus provenance, "
        f"Rule 23 UI command reachability, Rule 24 core isolation & P0 tests, "
        f"Rule 25 CI/Woodpecker parity, Rule 26-27 100% P1 tests & zero std::process::Command in src/win32, "
        f"Rule 28 P2 zero-admin Default-App installer & Drive D E2E harness, "
        f"Rule 29 Storytold G1-G4 parity & zero driftsort/BTreeSet size bloat, "
        f"Rule 30 P3 zero-crate core, zero HashMap/HashSet PE bloat & incremental Reader AST cache, "
        f"Rule 31 v0.8.0 audit hardening invariants, Rule 32-34 v0.8.2-v0.8.4 Linux/Win32 parity & live badge)."
    )
    return 0


def check_p1_mcp_macro_and_win32_size_hygiene(errors: list[str]) -> None:
    """Rules 26-27: All 4 P1 modules (MCP, Macros, Split Compare, Multi-Cursor) must have
    dedicated integration tests, and src/win32/ must not pull in std::process::Command."""
    required_pairs = [
        ("src/core/mcp_server.rs", "tests/mcp_server_tests.rs"),
        ("src/core/macros.rs", "tests/macros_tests.rs"),
        ("src/core/split_compare.rs", "tests/split_compare_tests.rs"),
        ("src/core/multi_cursor.rs", "tests/multi_cursor_tests.rs"),
    ]
    for src_rel, test_rel in required_pairs:
        if not (ROOT / src_rel).is_file():
            errors.append(f"Rule 26: missing {src_rel}")
        if not (ROOT / test_rel).is_file():
            errors.append(f"Rule 26: missing dedicated integration test {test_rel} for {src_rel}")
    for path in sorted((ROOT / "src" / "win32").rglob("*.rs")):
        cleaned = strip_cfg_test_items(strip_comments_and_strings(path.read_text(encoding="utf-8")))
        if "std::process::Command" in cleaned or "process::Command::" in cleaned:
            rel = path.relative_to(ROOT).as_posix()
            errors.append(
                f"{rel}: forbidden std::process::Command in src/win32/ — use ShellExecuteW "
                f"via text_actions::spawn_self_window to protect the <1 MiB Win64 budget (Rule 26)"
            )


def check_p2_installer_and_e2e_harness(errors: list[str]) -> None:
    """Rule 28: Verify zero-admin Default-App installer parity and Drive D E2E smoke harness."""
    installer = ROOT / "scripts" / "install_notezero.ps1"
    if not installer.is_file():
        errors.append("Rule 28: missing scripts/install_notezero.ps1")
    else:
        text = installer.read_text(encoding="utf-8")
        for token in (
            "SupportsShouldProcess",
            "App Paths\\notezero.exe",
            "RegisteredApplications",
            "NoteZero.Document",
            "OpenWithProgids",
            "OpenWithList",
            "NoteZero.lnk",
            "SetEnvironmentVariable(\"Path\"",
        ):
            if token not in text:
                errors.append(
                    f"Rule 28: scripts/install_notezero.ps1 missing required Default-App token {token!r}"
                )

    e2e = ROOT / "scripts" / "e2e_drive_d.ps1"
    if not e2e.is_file():
        errors.append("Rule 28: missing scripts/e2e_drive_d.ps1")
    else:
        text = e2e.read_text(encoding="utf-8")
        for token in (
            "D:\\notezero",
            "--mcp",
            "--benchmark-exit",
            "GetGuiResources",
            "bench_5mb",
            "bench_20mb",
            "RegisteredApplications",
        ):
            if token not in text:
                errors.append(
                    f"Rule 28: scripts/e2e_drive_d.ps1 missing required verification token {token!r}"
                )

    for ps_rel in (
        "scripts/install_notezero.ps1",
        "scripts/uninstall_context_menu.ps1",
        "scripts/e2e_drive_d.ps1",
    ):
        ps_path = ROOT / ps_rel
        if ps_path.is_file():
            raw = ps_path.read_text(encoding="utf-8")
            if any(ord(ch) > 127 for ch in raw):
                errors.append(
                    f"Rule 28: {ps_rel} contains non-ASCII characters (breaks BOM-less Windows PowerShell 5.1 parsing)"
                )


def check_storytold_g1_g4_and_sort_hygiene(errors: list[str]) -> None:
    """Rule 29: Verify G1-G4 Storytold teardown parity modules & tests are present and
    guard against driftsort/BTreeSet monomorphization bloat in src/."""
    required_pairs = [
        ("src/core/spellcheck.rs", "tests/spellcheck_tests.rs"),
        ("src/core/workspace.rs", "tests/workspace_tests.rs"),
        ("src/core/inline_diff.rs", "tests/inline_diff_tests.rs"),
    ]
    for src_rel, test_rel in required_pairs:
        if not (ROOT / src_rel).is_file():
            errors.append(f"Rule 29: missing {src_rel}")
        if not (ROOT / test_rel).is_file():
            errors.append(f"Rule 29: missing dedicated integration test {test_rel}")
    for win_rel in ("src/win32/spellcheck_com.rs", "src/win32/workspace_ui.rs"):
        if not (ROOT / win_rel).is_file():
            errors.append(f"Rule 29: missing Win32 module {win_rel}")
    app_events = ROOT / "src" / "win32" / "app_events.rs"
    if app_events.is_file() and "zero_prompt_session" not in app_events.read_text(encoding="utf-8"):
        errors.append("Rule 29: src/win32/app_events.rs missing G3 zero_prompt_session close guard")
    for path in sorted((ROOT / "src").rglob("*.rs")):
        cleaned = strip_cfg_test_items(strip_comments_and_strings(path.read_text(encoding="utf-8")))
        rel = path.relative_to(ROOT).as_posix()
        if "BTreeSet" in cleaned or "BTreeMap" in cleaned:
            errors.append(
                f"{rel}: avoid BTreeSet/BTreeMap in src/ (use sorted Vec + binary_search to save ~10 KiB PE size; Rule 29)"
            )
        if re.search(r"\.sort(_by|_by_key|_unstable|_unstable_by|_unstable_by_key)?\s*\(", cleaned):
            errors.append(
                f"{rel}: use notezero::core::compact_sort_by instead of slice::sort* to avoid ~42 KiB driftsort/ipnsort bloat (Rule 29)"
            )


def check_p3_zero_crate_core_and_incremental_reader(errors: list[str]) -> None:
    """Rule 30: Lock in P3 sub-900 KiB zero-crate core (no pulldown-cmark, no HashMap/HashSet in
    src/) and verify IncrementalReaderCache is wired in both Win32 and Linux with dedicated tests."""
    cargo_text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    if "pulldown-cmark" in cargo_text:
        errors.append("Rule 30: Cargo.toml must not re-add pulldown-cmark (zero-crate core invariant)")
    for req in (
        "src/core/reader_cache.rs",
        "src/core/reader_md_inline.rs",
        "src/core/reader_md_tables.rs",
        "tests/reader_cache_tests.rs",
    ):
        if not (ROOT / req).is_file():
            errors.append(f"Rule 30: missing required P3 file {req}")
    for rel, token in (
        ("src/win32/reader_state.rs", "IncrementalReaderCache"),
        ("src/win32/commands.rs", "parse_reader_document_cached"),
        ("src/linux/mod.rs", "IncrementalReaderCache"),
    ):
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 30: {rel} must wire {token}")
    for path in sorted((ROOT / "src").rglob("*.rs")):
        cleaned = strip_cfg_test_items(strip_comments_and_strings(path.read_text(encoding="utf-8")))
        rel = path.relative_to(ROOT).as_posix()
        if re.search(r"\b(?:HashMap|HashSet)\b", cleaned):
            errors.append(
                f"{rel}: avoid HashMap/HashSet in src/ (pulls hashbrown/SipHasher PE bloat; use sorted Vec or linear scan; Rule 30)"
            )


def check_v080_audit_hardening_invariants(errors: list[str]) -> None:
    """Rule 31: Codify v0.8.0 audit hardening invariants across Win32, core parser, and Linux GTK."""
    for path in sorted((ROOT / "src" / "win32").rglob("*.rs")):
        rel = path.relative_to(ROOT).as_posix()
        if rel in ("src/win32/app.rs", "src/win32/app_events.rs"):
            continue
        cleaned = strip_cfg_test_items(strip_comments_and_strings(path.read_text(encoding="utf-8")))
        if "PostQuitMessage(0)" in cleaned:
            errors.append(
                f"{rel}: PostQuitMessage(0) is only allowed in main window teardown (app.rs / app_events.rs), never modal dialogs (Rule 31)"
            )

    required_tokens = [
        ("src/win32/app_events.rs", "WM_SETFOCUS"),
        ("src/win32/app.rs", "find_bar::handle_message"),
        ("src/core/reader_markdown.rs", "MAX_QUOTE_DEPTH"),
        ("src/linux/mod.rs", "delete-event"),
        ("src/linux/mod.rs", "key-press-event"),
        ("src/linux/reader_tags.rs", "render_document_rich"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 31: {rel} must contain {token!r}")


def check_v082_perf_reader_linux_craft(errors: list[str]) -> None:
    """Rule 32: Lock in v0.8.2 perf, wrapped rich tables, safe tab close, HTML <ol>, footnotes,
    and Linux 3-theme/zoom/semantic diff & log tags."""
    required_tokens = [
        ("src/win32/commands_file.rs", "read_edit_text_lf"),
        ("src/win32/reader_tables.rs", "draw_rich_cell"),
        ("src/win32/app_events.rs", "WM_MBUTTONDOWN"),
        ("src/win32/tab_bar.rs", "middle_pressed"),
        ("src/win32/agent_ui.rs", "reader_scroll_y"),
        ("src/core/reader_html_rich.rs", "<ol"),
        ("src/core/reader_md_tables.rs", "extract_footnotes"),
        ("src/linux/actions.rs", "cycle_theme"),
        ("src/linux/reader_tags.rs", "diff_add"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 32: {rel} must contain {token!r}")


def check_v083_async_fif_linux_replace_session(errors: list[str]) -> None:
    """Rule 33: Lock in v0.8.3 non-blocking Win32 Find-in-Files worker, Linux GTK 3
    Find+Replace bar (Ctrl+H), and NZS1 binary session persistence & restore parity."""
    required_tokens = [
        ("src/core/find_in_files.rs", "search_directory_cancellable"),
        ("src/core/find_in_files.rs", "pub cancelled: bool"),
        ("src/win32/find_in_files_worker.rs", "WM_APP_FIF_DONE"),
        ("src/win32/find_in_files_worker.rs", "spawn_fif_search"),
        ("src/win32/find_in_files_worker.rs", "drain_stale_fif_messages"),
        ("src/win32/find_in_files_dialog.rs", "WM_APP_FIF_DONE"),
        ("src/win32/find_in_files_dialog.rs", "drain_stale_fif_messages"),
        ("src/linux/session_io.rs", "serialize_session"),
        ("src/linux/session_io.rs", "deserialize_session"),
        ("src/linux/session_io.rs", "save_session_journal"),
        ("src/linux/session_io.rs", "restore_session_tabs"),
        ("src/linux/find_bar.rs", "build_find_bar"),
        ("src/linux/find_bar.rs", "replace_next_in_active"),
        ("src/linux/find_bar.rs", "replace_all_in_active"),
        ("src/linux/actions.rs", "save_session_journal"),
        ("src/linux/mod.rs", "mod session_io;"),
        ("src/linux/mod.rs", "restore_session_tabs"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 33: {rel} must contain {token!r}")

    fif_dlg = ROOT / "src" / "win32" / "find_in_files_dialog.rs"
    if fif_dlg.is_file():
        cleaned = strip_cfg_test_items(strip_comments_and_strings(fif_dlg.read_text(encoding="utf-8")))
        if "search_directory(" in cleaned:
            errors.append(
                "Rule 33: src/win32/find_in_files_dialog.rs must not call synchronous search_directory() on the UI thread"
            )


def check_v084_linux_fif_and_win32_match_badge(errors: list[str]) -> None:
    """Rule 34: Lock in v0.8.4 non-blocking Linux GTK 3 Find-in-Files (Ctrl+Shift+F) and
    Win32 live Fluent 2 match-count badge (capped streaming scan + BadgeCache + palette tokens)."""
    required_tokens = [
        ("src/linux/find_in_files_dialog.rs", "search_directory_cancellable"),
        ("src/linux/find_in_files_dialog.rs", "g_source_remove"),
        ("src/linux/find_in_files_dialog.rs", "jump_to_result"),
        ("src/linux/actions.rs", "find_in_files_dialog::open_dialog"),
        ("src/linux/mod.rs", "mod find_in_files_dialog;"),
        ("src/linux/mod.rs", "find_files_state"),
        ("src/core/search_badge.rs", "match_summary_capped"),
        ("src/core/search_badge.rs", "format_match_badge"),
        ("src/core/search_badge.rs", "MAX_LIVE_MATCH_BADGE"),
        ("src/core/search_badge.rs", "LIVE_REGEX_MAX_BYTES"),
        ("src/win32/find_bar.rs", "paint_badge"),
        ("src/win32/find_bar.rs", "refresh_badge"),
        ("src/win32/find_bar.rs", "BadgeCache"),
        ("src/win32/app_paint.rs", "paint_badge"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 34: {rel} must contain {token!r}")

    linux_fif = ROOT / "src" / "linux" / "find_in_files_dialog.rs"
    if linux_fif.is_file():
        cleaned = strip_cfg_test_items(strip_comments_and_strings(linux_fif.read_text(encoding="utf-8")))
        if "search_directory(" in cleaned:
            errors.append(
                "Rule 34: src/linux/find_in_files_dialog.rs must not call synchronous search_directory() on the GTK UI thread"
            )


def check_wave_a_html_secret_shield_and_installer_sync(errors: list[str]) -> None:
    """Rule 35: Lock in Semantic HTML Reader (DocFormat::Html), deterministic Secret Shield
    (auto-mask + click pill + Copy Redacted + View toggle), Status-Bar Selection Inspector,
    and mechanical sync between detect_format() extensions and Windows installer scripts."""
    required_tokens = [
        ("src/core/reader_html_doc.rs", "pub fn parse_html_doc"),
        ("src/core/reader.rs", "DocFormat::Html"),
        ("src/core/reader.rs", "pub fn parse_document_with_options"),
        ("src/core/secret_shield.rs", "pub fn apply_secret_shield"),
        ("src/core/secret_shield.rs", "pub fn redact_text"),
        ("src/core/status_inspector.rs", "pub fn inspect_selection"),
        ("src/core/settings.rs", "pub mask_secrets: bool"),
        ("src/win32/secret_ui.rs", "handle_secret_pill_click"),
        ("src/win32/secret_ui.rs", "copy_redacted_active_tab"),
        ("src/win32/secret_ui.rs", "toggle_mask_secrets"),
        ("src/win32/secret_ui.rs", "update_selection_inspector"),
        ("src/win32/mod.rs", "IDM_EDIT_COPY_REDACTED"),
        ("src/win32/mod.rs", "IDM_VIEW_MASK_SECRETS"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 35: {rel} must contain {token!r}")

    reader_rs = (ROOT / "src" / "core" / "reader.rs").read_text(encoding="utf-8")
    m = re.search(r"const EXT_FMTS:.*?=\s*&\[(.*?)\];", reader_rs, re.S)
    if not m:
        errors.append("Rule 35: could not locate `const EXT_FMTS` table in src/core/reader.rs")
        return
    exts = sorted(
        {
            tok
            for grp in re.findall(r'"([a-z0-9 ]+)"', m.group(1))
            for tok in grp.split()
        }
    )
    if len(exts) < 35:
        errors.append(f"Rule 35: expected >= 35 extensions in EXT_FMTS, found {len(exts)}")
        return
    for script_rel in ("scripts/install_notezero.ps1", "scripts/install_context_menu.ps1"):
        txt = (ROOT / script_rel).read_text(encoding="utf-8")
        missing = [f".{e}" for e in exts if f'".{e}"' not in txt]
        if missing:
            errors.append(
                f"Rule 35: {script_rel} is missing extensions from detect_format(): {missing}"
            )


def check_craft_waves_1_2_invariants(errors: list[str]) -> None:
    """Rule 36: Lock in Craft-inspired Waves 1 & 2 (CommandSpec registry + shell completions,
    Craft-compatible MCP path-jail aliases, folder-as-notebook ordering, WikiLinks + backlinks,
    frontmatter pills + PKM #tag/todo rollup, and MIT OR Apache-2.0 dual licensing)."""
    required_tokens = [
        ("src/core/command_spec.rs", "pub const CLI_FLAG_SPECS"),
        ("src/core/command_spec.rs", "pub const MCP_TOOL_SPECS"),
        ("src/core/command_spec.rs", "pub fn generate_completions"),
        ("src/core/mcp_jail.rs", "pub struct McpPathJail"),
        ("src/core/cli.rs", "--automation-read-root"),
        ("src/core/cli.rs", "--automation-write-root"),
        ("src/core/workspace.rs", "read_folder_order"),
        ("src/core/wikilinks.rs", "pub fn parse_wikilink_at"),
        ("src/core/wikilinks.rs", "pub fn find_backlinks"),
        ("src/core/wikilinks.rs", "pub fn scan_workspace_pkm_index"),
        ("src/core/wikilinks.rs", "pub fn split_frontmatter_pills"),
        ("src/win32/secret_ui.rs", "handle_reader_link_click"),
        ("Cargo.toml", 'license = "MIT OR Apache-2.0"'),
        ("CITATION.cff", 'license: "MIT OR Apache-2.0"'),
        ("LICENSE-APACHE", "Apache License"),
        ("tests/craft_wave_1_2_tests.rs", "mcp_path_jail_supports_craft_aliases_and_blocks_escapes"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 36: {rel} must contain {token!r}")


def check_onenote_reader_invariants(errors: list[str]) -> None:
    """Rule 37: Lock in clean-room, zero-dep, read-only OneNote (.one/.onepkg) reader:
    MS-CAB + MSZIP DEFLATE, MS-ONESTORE/MS-ONE parser, Reader View/CLI/MCP integration,
    read-only save protection, and binary fixture tests."""
    required_tokens = [
        ("src/core/cab_inflate.rs", "pub fn extract_cab_files"),
        ("src/core/cab_inflate.rs", "pub fn inflate_raw_into"),
        ("src/core/onenote_store.rs", "pub fn parse_onestore"),
        ("src/core/onenote_store.rs", "GUID_FILE_TYPE_ONE"),
        ("src/core/onenote.rs", "pub fn extract_onenote_markdown"),
        ("src/core/onenote.rs", "pub fn try_extract_onenote"),
        ("src/core/reader.rs", "DocFormat::OneNote"),
        ("src/core/mcp_server.rs", "try_extract_onenote"),
        ("src/main.rs", "try_extract_onenote"),
        ("src/win32/async_load.rs", "decode_file_for_tab"),
        ("src/linux/mod.rs", "try_extract_onenote"),
        ("tests/onenote_reader_tests.rs", "extracts_one_section_pages_outlines_tables_and_links"),
        ("tests/onenote_reader_tests.rs", "extracts_mszip_compressed_onepkg_with_sliding_window"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 37: {rel} must contain {token!r}")



def check_v084_honest_audit_invariants(errors: list[str]) -> None:
    """Rule 38: Lock in honest-audit fixes across OneNote MS-ONESTORE spec bits,
    Win32 [[WikiLink]] hit-testing, Secret Shield persistence & scroll-safe IDs,
    Backlinks + Quick Open line jumps, and OneNote Open Dialog / Session Restore."""
    required_tokens = [
        ("src/core/onenote_store.rs", "(oids_hdr >> 31) & 1"),
        ("src/core/onenote_store.rs", "0x025 =>"),
        ("src/core/onenote_store.rs", "0x026 =>"),
        ("src/core/onenote.rs", "OLE2_MAGIC"),
        ("src/core/onenote.rs", "prop_set_errors"),
        ("src/win32/reader_view.rs", "WIKILINK_SCHEME"),
        ("src/win32/reader_view.rs", "idx.saturating_mul(64)"),
        ("src/win32/dialogs.rs", "*.one;*.onepkg"),
        ("src/win32/commands_file.rs", "tab.read_only = false;"),
        ("src/win32/session_io.rs", "try_extract_onenote"),
        ("src/win32/secret_ui.rs", "collect_backlink_items"),
        ("src/win32/palette_dialog.rs", "PaletteAction::OpenAtLine"),
        ("tests/onenote_reader_tests.rs", "onenote_encrypted_and_readonly_jcid_diagnostics"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 38: {rel} must contain {token!r}")



def check_v084_hardening_and_linux_parity(errors: list[str]) -> None:
    """Rule 39: Lock in v0.8.4 hardening & Linux GTK Reader interactive parity:
    MCP pre-read byte cap & magic-byte OneNote write guard, O_CREAT|O_EXCL atomic session writes,
    Zsh short flags + --find-in-files sub-flag completions, and Linux GTK interactive WikiLinks/checkboxes/Secret Shield."""
    required_tokens = [
        ("src/core/mcp_server.rs", "pub const MAX_MCP_READ_BYTES: u64"),
        ("src/core/mcp_server.rs", "is_onestore_bytes"),
        ("src/linux/session_io.rs", ".create_new(true)"),
        ("src/core/command_spec.rs", '"--include"'),
        ("src/core/command_spec.rs", '"--whole-word"'),
        ("src/core/command_spec.rs", "if let Some(short) = spec.short"),
        ("src/linux/reader_interactive.rs", "on_reader_button_press"),
        ("src/linux/reader_interactive.rs", "toggle_task_line"),
        ("src/linux/reader_interactive.rs", "resolve_wikilink"),
        ("src/linux/reader_interactive.rs", "gtk_clipboard_set_text"),
        ("src/linux/reader_tags.rs", "LinuxHitKind::SecretPill"),
        ("tests/mcp_server_tests.rs", "mcp_enforces_read_size_cap_and_extensionless_onenote_write_guard"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 39: {rel} must contain {token!r}")
    sio = (ROOT / "src/linux/session_io.rs").read_text(encoding="utf-8")
    if "File::create(" in sio:
        errors.append("Rule 39: src/linux/session_io.rs must use OpenOptions::create_new(true), not File::create")



def check_v084_linux_qa_dogfood_fixes(errors: list[str]) -> None:
    """Rule 40: Lock in QA dogfood fixes (#58-#61):
    #58 embedded NUL byte UTF-8 sanitization for GTK buffers,
    #59 #heading / [[#Heading]] / [[note#Heading]] anchor matching & Reader+Source scroll,
    #60 tab deduplication on open_path / WikiLink click,
    #61 visible error feedback for read-only/failed saves and corrupt OneNote files."""
    required_tokens = [
        ("src/linux/gtk_ffi.rs", "pub fn sanitize_for_gtk_utf8"),
        ("src/linux/reader_image_gtk.rs", "sanitize_for_gtk_utf8"),
        ("src/linux/reader_tags.rs", "pub(crate) struct LinuxHeadingAnchor"),
        ("src/core/wikilinks.rs", "pub fn heading_matches_anchor"),
        ("src/core/wikilinks.rs", "pub fn slugify_heading"),
        ("src/linux/reader_interactive.rs", "find_open_tab_index"),
        ("src/linux/reader_interactive.rs", "scroll_tab_to_heading"),
        ("src/linux/reader_interactive.rs", "on_deferred_scroll"),
        ("src/linux/mod.rs", "find_open_tab_index"),
        ("src/linux/reader_interactive.rs", "Save failed ("),
        ("src/linux/mod.rs", "Failed to open OneNote ("),
        ("src/win32/secret_ui.rs", "heading_matches_anchor"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 40: {rel} must contain {token!r}")


def check_v084_readonly_mutation_guards(errors: list[str]) -> None:
    """Rule 41: Prevent read-only buffer mutations across Linux GTK 3 and Win32 (#63)."""
    required_tokens = [
        ("src/linux/reader_interactive.rs", "pub(crate) unsafe fn reject_if_read_only"),
        ("src/linux/reader_interactive.rs", "pub(crate) fn guarded_replace_first"),
        ("src/linux/reader_interactive.rs", "pub(crate) fn guarded_replace_all"),
        ("src/linux/find_bar.rs", "if reject_if_read_only(app, idx)"),
        ("src/linux/find_bar.rs", "guarded_replace_first("),
        ("src/linux/find_bar.rs", "guarded_replace_all("),
        ("src/win32/text_actions.rs", "pub(crate) fn reject_if_read_only"),
        ("src/win32/text_actions.rs", "pub(crate) fn run_replace_next_guarded"),
        ("src/win32/text_actions.rs", "pub(crate) fn run_replace_all_guarded"),
        ("src/win32/commands.rs", "run_replace_next_guarded(self)"),
        ("src/win32/commands.rs", "run_replace_all_guarded(self)"),
        ("src/win32/agent_ui.rs", "reject_if_read_only(state)"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 41: {rel} must contain {token!r}")

    linux_find_bar = (ROOT / "src/linux/find_bar.rs").read_text(encoding="utf-8")
    if linux_find_bar.count("reject_if_read_only(app, idx)") < 2:
        errors.append(
            "Rule 41: src/linux/find_bar.rs must guard both replace_next_in_active and replace_all_in_active with reject_if_read_only"
        )
    win32_cmds = (ROOT / "src/win32/commands.rs").read_text(encoding="utf-8")
    if win32_cmds.count("reject_if_read_only(self)") < 4:
        errors.append(
            "Rule 41: src/win32/commands.rs must guard UNDO, REDO, PASTE_CLEAN, and TIME_DATE with reject_if_read_only"
        )


def check_v084_linux_undo_and_portable_fixes(errors: list[str]) -> None:
    """Rule 42: Lock in Linux GTK 3 Ctrl+Z/Ctrl+Y Undo/Redo (#65) and --portable session path (#66)."""
    required_tokens = [
        ("src/linux/mod.rs", "pub(crate) undo: UndoStack"),
        ("src/linux/mod.rs", "session_io::set_portable_mode(args.portable)"),
        ("src/linux/mod.rs", "record_undo_snapshot"),
        ("src/linux/reader_interactive.rs", "pub(crate) unsafe fn undo_active_tab"),
        ("src/linux/reader_interactive.rs", "pub(crate) unsafe fn redo_active_tab"),
        ("src/linux/actions.rs", "undo_active_tab(app)"),
        ("src/linux/actions.rs", "redo_active_tab(app)"),
        ("src/linux/session_io.rs", "pub(crate) fn set_portable_mode"),
        ("src/linux/session_io.rs", "pub(crate) fn resolve_session_file_path"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 42: {rel} must contain {token!r}")


def check_v084_large_file_undo_budget(errors: list[str]) -> None:
    """Rule 43: Lock in 32 MiB byte-budgeted UndoStack + 16 MB honest notice (#68)."""
    required_tokens = [
        ("src/core/undo.rs", "pub const MAX_UNDO_BUDGET_BYTES: usize = 32 * 1024 * 1024;"),
        ("src/core/undo.rs", "pub fn record_transition"),
        ("src/core/undo.rs", "pub fn is_budget_exceeded"),
        ("src/linux/reader_interactive.rs", "Undo unavailable for files over 16 MB"),
        ("src/linux/find_bar.rs", "record_undo_transition"),
        ("src/win32/text_actions.rs", "tab.undo.record_transition"),
        ("src/win32/commands.rs", "Undo unavailable for files over 16 MB"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 43: {rel} must contain {token!r}")


def check_v084_round6_qa_fixes(errors: list[str]) -> None:
    """Rule 44: Lock in fenced code block Secret Shield (#70), regex whole-word (#71), and undo-to-saved dirty state (#72)."""
    required_tokens = [
        ("src/core/secret_shield.rs", "DocBlock::CodeBlock { code: text, .. }"),
        ("src/core/secret_shield.rs", "fn mask_plain_text_in_place"),
        ("src/core/search.rs", "!opts.whole_word || satisfies_whole_word(haystack, m.start, m.end)"),
        ("src/core/search_badge.rs", "opts.whole_word && !satisfies_whole_word(haystack, m.start, m.end)"),
        ("src/core/undo.rs", "pub fn mark_saved"),
        ("src/core/undo.rs", "pub fn is_at_saved"),
        (
            "src/linux/reader_interactive.rs",
            "app.tabs[idx].sync_dirty();",
        ),
        ("src/linux/reader_interactive.rs", "app.tabs[idx].undo.mark_saved();"),
        (
            "src/win32/commands.rs",
            "tab.sync_dirty();",
        ),
        ("src/win32/commands_file.rs", "tab.undo.mark_saved();"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 44: {rel} must contain {token!r}")


def check_v084_round7_qa_fixes(errors: list[str]) -> None:
    """Rule 45: Lock in HTML heading/footnote IDs + GTK Reader footnote anchors (#74) and GTK AT-SPI names (#75)."""
    required_tokens = [
        ("src/core/reader.rs", "pub fn footnote_anchor_id"),
        ("src/core/reader_html.rs", "fn unique_anchor_id"),
        ("src/core/reader_html.rs", 'out.push_str(" id=\\\"");'),
        ("src/core/reader_html_rich.rs", 'out.push_str("<li id=\\\"");'),
        ("src/linux/reader_tags.rs", "footnote_anchor_id(item)"),
        ("src/linux/reader_interactive.rs", "h.title.eq_ignore_ascii_case(heading)"),
        ("src/linux/gtk_ffi.rs", "pub unsafe fn set_accessible_name"),
        ("src/linux/mod.rs", 'set_accessible_name(src_view, "Editor")'),
        ("src/linux/mod.rs", 'set_accessible_name(rdr_view, "Reader View")'),
        ("src/linux/mod.rs", 'set_accessible_name(btn_new, "New Tab")'),
        ("src/linux/mod.rs", 'set_accessible_name(btn_close, "Close Tab")'),
        ("src/linux/find_bar.rs", 'set_accessible_name(find_entry, "Find")'),
        ("src/linux/find_bar.rs", 'set_accessible_name(replace_entry, "Replace")'),
        ("src/linux/find_in_files_dialog.rs", 'set_accessible_name(query_entry, "Search Query")'),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 45: {rel} must contain {token!r}")


def check_v084_utf8_safe_slicing(errors: list[str]) -> None:
    """Rule 46: Ban unsafe capped/fixed-index &str slicing in src/core/ (#78) and lock UTF-8 tests."""
    unsafe_slice_re = re.compile(r"\[\s*\.\.\s*(?:cap|limit|max|end_cap|\d+)\s*\]")
    safe_byte_receivers = (
        "as_bytes()",
        "bytes[",
        "buf[",
        "data[",
        "raw[",
        "out[",
        "slice[",
        "utf16[",
        "items[",
        "lines[",
        "vec[",
        "payload[",
        "b[",
    )
    for path in sorted((ROOT / "src/core").glob("*.rs")):
        text = path.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), 1):
            stripped = line.strip()
            if stripped.startswith("//"):
                continue
            if unsafe_slice_re.search(line) and not any(
                tok in line for tok in safe_byte_receivers
            ):
                rel = path.relative_to(ROOT).as_posix()
                errors.append(
                    f"Rule 46: {rel}:{lineno} uses unsafe capped/fixed-index &str slice "
                    f"(use .as_bytes() or .get(..)): {stripped}"
                )
    required_tokens = [
        ("src/core/reader_md_tables.rs", "rest.as_bytes()[..cap].iter().position(|&b| b == b'>')?"),
        ("src/core/reader_md_tables.rs", "rest.as_bytes()[..cap].iter().position(|&b| b == b';')?"),
        ("src/core/reader_md_tables.rs", "rest.as_bytes()[..cap].iter().position(|&b| b == b']')?"),
        ("src/core/reader_md_inline.rs", "let rest_b = rest.as_bytes();"),
        ("tests/stress_fuzz_tests.rs", "fn issue_78_multibyte_utf8_markdown_and_export_html_never_panic"),
        ("tests/stress_fuzz_tests.rs", "fn adversarial_multibyte_utf8_sweep_across_core_parsers"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 46: {rel} must contain {token!r}")


def check_v084_cli_root_validation(errors: list[str]) -> None:
    """Rule 47: Lock fail-loud root validation for --find-in-files, MCP find_in_files, and MCP path jail (#80)."""
    required_tokens = [
        ("src/core/find_in_files.rs", "pub fn validate_search_root(root: &Path) -> Result<(), String>"),
        ("src/main.rs", "validate_search_root(&opts.root)"),
        ("src/core/mcp_server.rs", "validate_search_root(&checked_root)"),
        ("src/core/mcp_jail.rs", "fs::read_dir(&canon)"),
        ("tests/cli_contract_tests.rs", "fn issue_80_cli_find_in_files_and_sibling_path_flags_fail_loudly_on_invalid_roots"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 47: {rel} must contain {token!r}")


def check_v084_regex_large_file_scaling(errors: list[str]) -> None:
    """Rule 48: Ban global step caps on regex find_all (#82) and lock per-position ReDoS + depth guards."""
    regex_path = ROOT / "src/core/regex.rs"
    regex_src = regex_path.read_text(encoding="utf-8") if regex_path.is_file() else ""
    if "while ci <= chars.len() && ctx.steps <" in regex_src:
        errors.append(
            "Rule 48: src/core/regex.rs must not apply a global ctx.steps cap across the whole file"
        )
    required_tokens = [
        ("src/core/regex.rs", "const MAX_STEPS_PER_POS: usize"),
        ("src/core/regex.rs", "const MAX_BACKTRACK_ABORTS: usize"),
        ("src/core/regex.rs", "const MAX_RECURSION_DEPTH: usize"),
        ("src/core/regex.rs", "ctx.steps = 0;"),
        ("src/core/regex.rs", "fn leading_hint"),
        ("tests/regex_search_tests.rs", "fn issue_82_regex_search_and_replace_scales_past_100kib_and_10k_lines"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 48: {rel} must contain {token!r}")


def check_v084_readonly_atomic_write_guard(errors: list[str]) -> None:
    """Rule 49: Lock pre-write read-only checks on every atomic-rename file write path (#84)."""
    required_tokens = [
        ("src/core/mcp_jail.rs", "pub fn ensure_writable_target(path: &Path)"),
        ("src/core/mcp_jail.rs", "if perms.readonly()"),
        ("src/core/mcp_jail.rs", "fs::OpenOptions::new().write(true).open(path)?"),
        ("src/core/mcp_jail.rs", "probe_regular_writable(path)?"),
        ("src/core/mcp_server.rs", "atomic_write_export_file("),
        ("src/linux/session_io.rs", "ensure_writable_target(path)?"),
        ("src/win32/dialogs.rs", "atomic_write_export_file(std::path::Path::new(path), data)"),
        (
            "tests/mcp_server_tests.rs",
            "fn mcp_replace_in_file_refuses_readonly_target_without_atomic_rename_bypass",
        ),
        (
            "tests/mcp_server_tests.rs",
            "fn ensure_writable_target_allows_new_and_writable_rejects_readonly",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 49: {rel} must contain {token!r}")


def check_v084_inline_footnote_colon_guard(errors: list[str]) -> None:
    """Rule 50: Ban unconditional b':' rejection in try_footnote_ref (#86) and lock regression test."""
    tables_path = ROOT / "src/core/reader_md_tables.rs"
    tables_src = tables_path.read_text(encoding="utf-8") if tables_path.is_file() else ""
    if "Some(b'(' | b':')" in tables_src or "Some(b':' | b'(')" in tables_src:
        errors.append(
            "Rule 50: src/core/reader_md_tables.rs must not reject inline footnote refs followed by ':'"
        )
    required_tokens = [
        ("src/core/reader_md_tables.rs", "if trailing == Some(b'(')"),
        (
            "tests/wave_a_formats_secret_shield_tests.rs",
            "fn issue_86_inline_footnote_before_colon_and_punctuation_renders_as_link",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 50: {rel} must contain {token!r}")


def check_v084_clean_ai_zwj_preservation_guard(errors: list[str]) -> None:
    """Rule 51: Ban unconditional U+200D/U+200C stripping in clean_ai_output (#88) and lock ZWJ tests."""
    agent_path = ROOT / "src/core/agent_tools.rs"
    agent_src = agent_path.read_text(encoding="utf-8") if agent_path.is_file() else ""
    if "fn is_zero_width(ch: char)" in agent_src:
        errors.append(
            "Rule 51: src/core/agent_tools.rs must not use unconditional is_zero_width() stripping"
        )
    required_tokens = [
        ("src/core/agent_tools.rs", "fn should_strip_zero_width(ch: char, prev: Option<char>, next: Option<char>)"),
        ("src/core/agent_tools.rs", "fn is_emoji_joinable(ch: char)"),
        ("src/core/agent_tools.rs", "fn is_joining_script_char(ch: char)"),
        (
            "tests/wave2_core_tests.rs",
            "fn issue_88_clean_ai_preserves_zwj_emoji_and_scripts_while_stripping_stray_zw",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 51: {rel} must contain {token!r}")


def check_v084_macro_output_budget_guard(errors: list[str]) -> None:
    """Rule 52: Lock bounded macro/replace/column-edit output & span caps (#90)."""
    mcp_path = ROOT / "src/core/mcp_server.rs"
    mcp_src = mcp_path.read_text(encoding="utf-8") if mcp_path.is_file() else ""
    if "replay_macro(" in mcp_src or "replace_all_mode(" in mcp_src:
        errors.append(
            "Rule 52: src/core/mcp_server.rs must use bounded replay_macro_checked / replace_all_mode_bounded"
        )
    required_tokens = [
        ("src/core/macros.rs", "pub const MAX_MACRO_OUTPUT_BYTES: usize"),
        ("src/core/macros.rs", "pub fn replay_macro_checked("),
        ("src/core/macros.rs", "replace_all_mode_bounded("),
        ("src/core/search.rs", "pub fn replace_all_bounded("),
        ("src/core/search.rs", "pub fn replace_all_mode_bounded("),
        ("src/core/search.rs", "pub fn expand_replacement_bounded("),
        ("src/core/multi_cursor.rs", "pub const MAX_COLUMN_RECT_LINES: usize"),
        ("src/core/multi_cursor.rs", "pub fn run_column_edit_checked("),
        ("src/core/mcp_server.rs", "replay_macro_checked("),
        ("src/core/mcp_server.rs", "replace_all_mode_bounded("),
        ("src/core/mcp_server.rs", "run_column_edit_checked("),
        ("src/win32/macro_ui.rs", "replay_macro_checked("),
        (
            "tests/macros_tests.rs",
            "fn issue_90_replay_macro_checked_enforces_output_budget_and_preserves_bookmarks",
        ),
        (
            "tests/mcp_server_tests.rs",
            "fn issue_90_mcp_run_macro_rejects_exponential_output_expansion",
        ),
        (
            "tests/mcp_server_tests.rs",
            "fn issue_90_mcp_column_edit_rejects_unbounded_line_span",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 52: {rel} must contain {token!r}")


def check_v084_linux_recovery_timer_guard(errors: list[str]) -> None:
    """Rule 53: Lock debounced Linux GTK 3 crash-recovery timer & teardown (#92)."""
    required_tokens = [
        ("src/linux/session_io.rs", "pub(crate) const RECOVERY_POLL_MS: u32 = 250;"),
        ("src/linux/session_io.rs", "pub(crate) struct LinuxRecoveryState"),
        ("src/linux/session_io.rs", "pub(crate) unsafe fn mark_session_dirty("),
        ("src/linux/session_io.rs", "pub(crate) unsafe extern \"C\" fn on_recovery_timer("),
        ("src/linux/session_io.rs", "pub(crate) unsafe fn cancel_recovery_timer("),
        ("src/linux/session_io.rs", "g_timeout_add"),
        ("src/linux/session_io.rs", "g_source_remove"),
        (
            "src/linux/session_io.rs",
            "fn issue_92_linux_recovery_state_debounces_flushes_and_disarms_cleanly",
        ),
        ("src/linux/mod.rs", "session_io::mark_session_dirty("),
        ("src/linux/mod.rs", "session_io::cancel_recovery_timer("),
        ("src/linux/actions.rs", "session_io::save_session_journal(app);"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 53: {rel} must contain {token!r}")


def check_v084_regex_dollar_escape_guard(errors: list[str]) -> None:
    """Rule 54: Lock $$ and \\$ literal-dollar escaping in expand_replacement_bounded (#94)."""
    required_tokens = [
        ("src/core/search.rs", "if chars.peek() == Some(&'$')"),
        ("src/core/search.rs", "Some('$') => push_ch(&mut out, '$')?,"),
        (
            "tests/regex_search_tests.rs",
            "fn issue_94_regex_replacement_escapes_literal_dollar_cleanly",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 54: {rel} must contain {token!r}")


def check_v084_regex_lazy_boundary_flags_guard(errors: list[str]) -> None:
    """Rule 55: Lock lazy quantifiers, \\b/\\B word boundaries, (?:...) & (?i)/(?s)/(?m) (#96)."""
    required_tokens = [
        ("src/core/regex_parse.rs", "const MAX_PARSE_DEPTH: usize"),
        ("src/core/regex_parse.rs", "WordBoundary {"),
        ("src/core/regex_parse.rs", "ScopedFlags {"),
        ("src/core/regex_parse.rs", "lazy: bool,"),
        ("src/core/regex_parse.rs", "fn try_parse_standalone_flags("),
        ("src/core/regex.rs", "Node::WordBoundary { negated }"),
        ("src/core/regex.rs", "Node::ScopedFlags { flags, inner }"),
        ("src/core/regex.rs", "fn eval_repeat_atomic("),
        (
            "tests/regex_search_tests.rs",
            "fn issue_96_regex_lazy_quantifiers_word_boundaries_noncap_and_inline_flags",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 55: {rel} must contain {token!r}")


def check_v084_find_bar_parity_guard(errors: list[str]) -> None:
    """Rule 56: Lock Win32 Whole-Word & Linux GTK 3 Find Bar mode toggles (#99)."""
    win_fb = (ROOT / "src/win32/find_bar.rs").read_text(encoding="utf-8")
    if "whole_word: false," in win_fb:
        errors.append(
            "Rule 56: src/win32/find_bar.rs must not hardcode whole_word: false"
        )
    required_tokens = [
        ("src/win32/mod.rs", "pub const IDC_WHOLE_WORD: usize"),
        ("src/win32/commands.rs", "IDC_WHOLE_WORD"),
        ("src/win32/find_bar.rs", "pub chk_whole_word: HWND,"),
        ("src/win32/find_bar.rs", "fn compute_row1_widths("),
        ("src/linux/find_bar.rs", "pub(crate) chk_case: GtkWidget,"),
        ("src/linux/find_bar.rs", "pub(crate) chk_whole_word: GtkWidget,"),
        ("src/linux/find_bar.rs", "pub(crate) chk_regex: GtkWidget,"),
        ("src/linux/find_bar.rs", "pub(crate) chk_extended: GtkWidget,"),
        ("src/linux/find_bar.rs", "find_all_mode("),
        ("src/linux/find_bar.rs", "on_find_criteria_changed"),
        (
            "src/linux/find_bar.rs",
            "fn issue_99_linux_find_bar_mode_resolution_and_match_navigation",
        ),
        ("src/linux/reader_interactive.rs", "mode: SearchMode,"),
        ("src/linux/reader_interactive.rs", "replace_all_mode_bounded("),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 56: {rel} must contain {token!r}")


def check_v084_line_numbers_and_live_syntax_guard(errors: list[str]) -> None:
    """Rule 57: Lock always-on line numbers (Win32) & live source syntax highlighting (Linux GTK 3) (#97)."""
    required_tokens = [
        ("src/core/settings.rs", "pub show_line_numbers: bool,"),
        ("src/core/settings.rs", "show_line_numbers: true,"),
        ("src/core/syntax.rs", "pub fn detect_lang_from_path("),
        ("src/win32/mod.rs", "pub const IDM_VIEW_LINE_NUMBERS: usize"),
        ("src/win32/menu.rs", "IDM_VIEW_LINE_NUMBERS"),
        ("src/win32/commands.rs", "IDM_VIEW_LINE_NUMBERS =>"),
        ("src/win32/bookmarks_ui.rs", "pub(crate) fn compute_gutter_width("),
        ("src/linux/source_highlight.rs", "pub(crate) unsafe fn apply_live_syntax("),
        ("src/linux/source_highlight.rs", "MAX_LIVE_SYNTAX_BYTES"),
        ("src/linux/mod.rs", "source_highlight::apply_live_syntax("),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 57: {rel} must contain {token!r}")


def check_v084_code_assist_and_win32_syntax_guard(errors: list[str]) -> None:
    """Rule 58: Lock auto-indent, bracket matching, and Win32 RICHEDIT50W live syntax (#97 Slice 2)."""
    required_tokens = [
        ("src/core/code_assist.rs", "pub const MAX_BRACKET_SCAN_BYTES: usize"),
        ("src/core/code_assist.rs", "pub fn compute_auto_indent("),
        ("src/core/code_assist.rs", "pub fn find_matching_bracket("),
        ("src/win32/source_highlight.rs", "RICHEDIT50W"),
        ("src/win32/source_highlight.rs", "EM_PASTESPECIAL"),
        ("src/win32/source_highlight.rs", "pub(crate) fn apply_win32_live_syntax("),
        ("src/win32/source_highlight.rs", "pub(crate) fn update_win32_bracket_highlight("),
        ("src/win32/source_highlight.rs", "pub(crate) fn handle_auto_indent("),
        ("src/linux/source_highlight.rs", "pub(crate) unsafe fn connect_editor_assist("),
        ("src/linux/source_highlight.rs", "pub(crate) unsafe fn update_bracket_match("),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 58: {rel} must contain {token!r}")


def check_v084_typora_live_markdown_guard(errors: list[str]) -> None:
    """Rule 59: Lock Typora-style live inline Markdown styling & smart Enter (#98 Slice 1)."""
    required_tokens = [
        ("src/core/md_live.rs", "pub const MAX_LIVE_MD_BYTES: usize"),
        ("src/core/md_live.rs", "pub const MAX_INLINE_SPAN_BYTES: usize"),
        ("src/core/md_live.rs", "pub fn collect_markdown_live_spans("),
        ("src/core/md_live.rs", "pub fn compute_markdown_enter("),
        ("src/win32/md_live_win32.rs", "pub(crate) fn utf16_single_nl_len("),
        ("src/win32/md_live_win32.rs", "pub(crate) fn base_twips_for_font("),
        ("src/win32/md_live_win32.rs", "pub(crate) fn collect_win32_md_spans("),
        ("src/win32/md_live_win32.rs", "pub(crate) unsafe fn apply_win32_md_spans("),
        ("src/win32/md_live_win32.rs", "pub(crate) fn try_handle_win32_markdown_enter("),
        ("src/win32/md_live_win32.rs", "is_char_boundary("),
        ("src/linux/md_live_gtk.rs", "pub(crate) unsafe fn apply_gtk_live_markdown("),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 59: {rel} must contain {token!r}")



def check_v084_reader_bitmap_and_paste_guard(errors: list[str]) -> None:
    """Rule 60: Lock Reader View local bitmap decoding/rendering and CF_DIB paste (#98 Slice 2)."""
    required_tokens = [
        ("src/core/image_codec.rs", "pub const MAX_IMAGE_FILE_BYTES: usize"),
        ("src/core/image_codec.rs", "pub const MAX_PASTE_PIXELS: usize"),
        ("src/core/image_codec.rs", "Corrupt PNG chunk CRC-32"),
        ("src/core/image_codec.rs", "Corrupt PNG zlib Adler-32 checksum"),
        ("src/core/image_codec.rs", "fn extract_mask_channel("),
        ("src/core/image_codec.rs", "pub fn decode_image_bytes("),
        ("src/core/image_codec.rs", "pub fn dib_to_rgba("),
        ("src/core/image_codec.rs", "pub fn encode_png_rgba("),
        ("src/core/reader_image.rs", "pub fn resolve_local_image_path("),
        ("src/core/reader_image.rs", "create_new(true)"),
        ("src/core/reader_image.rs", "pub fn extract_standalone_image("),
        ("src/core/reader_image.rs", "pub fn save_pasted_png("),
        ("src/win32/reader_image.rs", "SetBrushOrgEx("),
        ("src/win32/reader_image.rs", "pub(crate) fn render_standalone_image("),
        ("src/win32/reader_image.rs", "pub(crate) fn try_paste_win32_clipboard_image("),
        ("src/win32/source_highlight.rs", "super::IDM_EDIT_PASTE"),
        ("src/linux/reader_image_gtk.rs", "static PIXBUF_FNS: OnceLock<"),
        ("src/linux/reader_image_gtk.rs", "pub(crate) unsafe fn insert_styled_segments_with_images("),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 60: {rel} must contain {token!r}")


def check_v084_md_table_editing_guard(errors: list[str]) -> None:
    """Rule 61: Lock Typora-style interactive Markdown table editing on Win32 & Linux (#98 Slice 3)."""
    required_tokens = [
        ("src/core/md_table_edit.rs", "pub const MAX_TABLE_EDIT_BYTES: usize"),
        ("src/core/md_table_edit.rs", "pub fn insert_markdown_table("),
        ("src/core/md_table_edit.rs", "pub fn table_tab_navigate("),
        ("src/core/md_table_edit.rs", "pub fn table_smart_enter("),
        ("src/core/md_table_edit.rs", "pub fn format_markdown_table("),
        ("src/core/md_table_edit.rs", "pub fn table_cycle_col_align("),
        ("src/win32/md_live_win32.rs", "pub(crate) fn try_handle_win32_markdown_table_tab("),
        ("src/win32/md_live_win32.rs", "pub(crate) fn run_win32_table_command("),
        ("src/win32/mod.rs", "IDM_EDIT_MD_INSERT_TABLE"),
        ("src/win32/mod.rs", "IDM_EDIT_MD_FORMAT_TABLE"),
        ("src/win32/mod.rs", "IDM_EDIT_MD_TABLE_ALIGN"),
        ("src/linux/md_live_gtk.rs", "pub(crate) unsafe fn try_handle_gtk_table_key("),
        ("src/linux/source_highlight.rs", "md_live_gtk::try_handle_gtk_table_key("),
        ("tests/md_table_edit_tests.rs", "tab_navigates_cells_skips_separator_and_appends_row_at_end"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 61: {rel} must contain {token!r}")


def check_v084_md_syntax_hiding_guard(errors: list[str]) -> None:
    """Rule 62: Lock Typora-style focus-aware live Markdown syntax hiding (#98 Slice 4)."""
    required_tokens = [
        ("src/core/md_live.rs", "HiddenMarker,"),
        ("src/core/md_live.rs", "pub fn active_lines_byte_range("),
        ("src/core/md_live.rs", "pub fn collect_markdown_live_spans_focused("),
        ("src/win32/md_live_win32.rs", "const CFM_HIDDEN: u32 = 0x0100;"),
        ("src/win32/md_live_win32.rs", "const CFE_HIDDEN: u32 = 0x0100;"),
        ("src/win32/md_live_win32.rs", "pub(crate) fn should_refresh_win32_md_focus("),
        ("src/win32/source_highlight.rs", "md_live::should_refresh_win32_md_focus("),
        ("src/linux/md_live_gtk.rs", '"md_mark_hidden"'),
        ("src/linux/md_live_gtk.rs", 'cstr("invisible")'),
        ("src/linux/md_live_gtk.rs", "pub(crate) unsafe fn refresh_gtk_md_focus("),
        ("src/linux/source_highlight.rs", "md_live_gtk::refresh_gtk_md_focus("),
        ("tests/md_live_conceal_tests.rs", "focused_live_spans_conceal_inactive_heading_and_inline_markers_only"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 62: {rel} must contain {token!r}")
    # Prevent GTK hidden-char data loss: every gtk_text_buffer_get_text call must pass literal 1 (TRUE).
    for path in sorted((ROOT / "src" / "linux").rglob("*.rs")):
        cleaned = strip_comments_and_strings(path.read_text(encoding="utf-8"))
        for m in re.finditer(r"gtk_text_buffer_get_text\)\s*\(([^;)]*)\)", cleaned):
            args = [a.strip() for a in m.group(1).split(",")]
            if len(args) != 4 or args[3] != "1":
                errors.append(
                    f"Rule 62: {path.relative_to(ROOT).as_posix()} calls gtk_text_buffer_get_text "
                    "without literal 1 (include_hidden_chars=TRUE)"
                )


def check_v084_mermaid_visual_guard(errors: list[str]) -> None:
    """Rule 63: Lock pure-Rust visual Mermaid rendering across HTML SVG, Win32, and Linux GTK 3 (#98 Slice 5)."""
    required_tokens = [
        ("src/core/mermaid_svg.rs", "pub fn parse_mermaid_alert_scene("),
        ("src/core/mermaid_svg.rs", "pub fn render_mermaid_svg("),
        ("src/core/mermaid_raster.rs", "pub fn render_mermaid_rgba("),
        ("src/core/reader_html.rs", "render_mermaid_svg(&scene, palette)"),
        ("src/win32/reader_image.rs", "pub(crate) fn try_render_mermaid_block("),
        ("src/win32/reader_blocks.rs", "try_render_mermaid_block("),
        ("src/linux/reader_tags.rs", "parse_mermaid_alert_scene(inner)"),
        ("src/linux/reader_image_gtk.rs", "try_insert_mermaid_pixbuf("),
        ("tests/mermaid_visual_tests.rs", "mermaid_rgba_rasterizes_bounded_visual_diagram"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 63: {rel} must contain {token!r}")


def check_v084_math_visual_guard(errors: list[str]) -> None:
    """Rule 64: Lock pure-Rust visual LaTeX display math (2D layout + MathML + Win32/GTK, #98 Slice 6)."""
    required_tokens = [
        ("src/core/reader_math_ast.rs", "pub fn render_mathml("),
        ("src/core/reader_math_visual.rs", "pub fn layout_math_scene("),
        ("src/core/mermaid_raster.rs", "pub fn render_math_rgba("),
        ("src/core/reader_html.rs", "render_mathml(latex)"),
        ("src/win32/reader_image.rs", "pub(crate) fn render_math_block("),
        ("src/win32/reader_blocks.rs", "render_math_block("),
        ("src/linux/reader_tags.rs", "layout_math_scene(latex)"),
        ("src/linux/reader_image_gtk.rs", "try_insert_math_pixbuf("),
        ("tests/math_visual_tests.rs", "math_visual_stacked_fraction_layout_and_mathml"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 64: {rel} must contain {token!r}")


def check_v084_pdf_export_guard(errors: list[str]) -> None:
    """Rule 65: Lock native pure-Rust standalone PDF 1.4 export (CLI + Win32 File menu/palette)."""
    required_tokens = [
        ("src/core/reader_pdf.rs", "pub fn export_pdf("),
        ("src/core/reader_pdf_ser.rs", "pub(crate) fn serialize_pdf("),
        ("src/core/reader_pdf_ser.rs", "pub(crate) fn push_pdf_escaped("),
        ("src/core/cli.rs", "ExportPdf {"),
        ("src/core/cli.rs", '"--export-pdf"'),
        ("src/main.rs", "fn run_export_pdf("),
        ("src/win32/mod.rs", "pub const IDM_FILE_EXPORT_PDF: usize"),
        ("src/win32/commands.rs", "IDM_FILE_EXPORT_PDF =>"),
        ("src/win32/dialogs.rs", "pub fn save_pdf_dialog("),
        ("src/win32/menu.rs", "IDM_FILE_EXPORT_PDF"),
        ("src/win32/palette_dialog.rs", "IDM_FILE_EXPORT_PDF"),
        ("tests/pdf_export_tests.rs", "pdf_export_produces_valid_structure_and_blocks"),
        ("tests/pdf_export_tests.rs", "cli_export_pdf_writes_valid_pdf_file_end_to_end"),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 65: {rel} must contain {token!r}")



def check_v084_pdf_visual_embed_guard(errors: list[str]) -> None:
    """Rule 66: Lock visual PDF 1.4 export (embedded PNG/BMP /XObject /Image + native vector Mermaid & LaTeX math)."""
    required_tokens = [
        ("src/core/reader_pdf.rs", "pub fn export_pdf_with_base("),
        ("src/core/reader_pdf.rs", "fn embed_rgba("),
        ("src/core/reader_pdf_ser.rs", "pub(crate) fn encode_pdf_image("),
        ("src/core/reader_pdf_ser.rs", "/RunLengthDecode"),
        ("src/core/reader_pdf_ser.rs", "/Subtype /Image"),
        ("src/core/reader_pdf_ser.rs", "pub(crate) fn push_mermaid_vector_ops("),
        ("src/core/reader_pdf_ser.rs", "pub(crate) fn push_math_vector_ops("),
        ("src/main.rs", "export_pdf_with_base("),
        ("src/win32/commands.rs", "export_pdf_with_base("),
        ("tests/pdf_export_tests.rs", "pdf_export_embeds_local_png_and_bmp_as_xobject_images"),
        ("tests/pdf_export_tests.rs", "pdf_export_blocks_path_traversal_and_remote_image_urls"),
        ("tests/pdf_export_tests.rs", "pdf_export_renders_visual_mermaid_and_display_math_as_vectors"),
        ("tests/pdf_export_tests.rs", "pdf_export_run_length_decode_roundtrip_and_alpha_composite"),
        ("tests/pdf_export_tests.rs", "cli_export_pdf_embeds_relative_png_from_input_dir"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 66: {rel} must contain {token!r}")


def check_v084_linux_pdf_html_export_guard(errors: list[str]) -> None:
    """Rule 67: Lock Linux GTK 3 Export PDF (Ctrl+Alt+E) & Export HTML (Ctrl+E) dialog wiring."""
    required_tokens = [
        ("src/linux/export_ui.rs", "export_pdf_with_base("),
        ("src/linux/export_ui.rs", "export_html_with_palette("),
        ("src/linux/export_ui.rs", "atomic_write_export_file("),
        ("src/linux/export_ui.rs", "gtk_file_chooser_set_do_overwrite_confirmation"),
        ("src/linux/export_ui.rs", "build_export_pdf_button("),
        ("src/linux/export_ui.rs", "export_document_to_path_writes_atomically_and_rejects_symlinks"),
        ("src/linux/actions.rs", "ExportKind::Pdf"),
        ("src/linux/actions.rs", "ExportKind::Html"),
        ("src/linux/mod.rs", "export_ui::build_export_pdf_button("),
        ("src/linux/mod.rs", "export_ui::on_export_pdf"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 67: {rel} must contain {token!r}")


def check_v084_pdf_symbol_font_guard(errors: list[str]) -> None:
    """Rule 68: Lock PDF 1.4 Standard 14 /Symbol Type1 font (/F5) for LaTeX Greek & math operators (#116)."""
    required_tokens = [
        ("src/core/reader_pdf_ser.rs", "/BaseFont /Symbol >>"),
        ("src/core/reader_pdf_ser.rs", "/F5 8 0 R"),
        ("src/core/reader_pdf_symbol.rs", "pub(crate) fn symbol_font_byte("),
        ("src/core/reader_pdf_symbol.rs", "pub(crate) fn push_vec_text("),
        ("src/core/reader_pdf_symbol.rs", "symbol_and_script_tables_have_matching_lengths"),
        ("tests/pdf_symbol_tests.rs", "pdf_export_renders_latex_greek_and_math_operators_via_symbol_font_issue_116"),
        ("tests/pdf_symbol_tests.rs", "pdf_export_handles_non_symbol_math_fallbacks_without_question_marks"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 68: {rel} must contain {token!r}")


def check_v084_code_folding_guard(errors: list[str]) -> None:
    """Rule 69: Lock pure-Rust Code Folding engine + Win32 View menu, accelerators, palette & gutter."""
    required_tokens = [
        ("src/core/code_fold.rs", "pub enum FoldKind"),
        ("src/core/code_fold.rs", "const MAX_FOLD_DEPTH: usize"),
        ("src/core/code_fold.rs", "pub fn detect_fold_regions("),
        ("src/core/code_fold.rs", "pub struct FoldState"),
        ("src/core/code_fold.rs", "pub fn toggle_at("),
        ("src/core/code_fold.rs", "pub fn fold_all("),
        ("src/core/code_fold.rs", "pub fn unfold_all("),
        ("src/core/code_fold.rs", "pub fn reconcile_on_edit("),
        ("src/core/code_fold.rs", "pub fn project_visible("),
        ("src/win32/fold_ui.rs", "pub(crate) const MAX_GUTTER_FOLD_BYTES: usize"),
        ("src/win32/fold_ui.rs", "pub(crate) fn reconcile_active_tab_folds("),
        ("src/win32/fold_ui.rs", "pub(crate) fn toggle_fold_at_caret("),
        ("src/win32/fold_ui.rs", "pub(crate) fn fold_all_regions("),
        ("src/win32/fold_ui.rs", "pub(crate) fn unfold_all_regions("),
        ("src/win32/parity_features.rs", "reconcile_active_tab_folds("),
        ("src/win32/mod.rs", "pub const IDM_VIEW_FOLD_TOGGLE: usize"),
        ("src/win32/mod.rs", "pub const IDM_VIEW_FOLD_ALL: usize"),
        ("src/win32/mod.rs", "pub const IDM_VIEW_UNFOLD_ALL: usize"),
        ("src/win32/commands.rs", "IDM_VIEW_FOLD_TOGGLE =>"),
        ("src/win32/commands.rs", "IDM_VIEW_FOLD_ALL =>"),
        ("src/win32/commands.rs", "IDM_VIEW_UNFOLD_ALL =>"),
        ("src/win32/menu.rs", "IDM_VIEW_FOLD_TOGGLE"),
        ("src/win32/menu.rs", "IDM_VIEW_FOLD_ALL"),
        ("src/win32/menu.rs", "IDM_VIEW_UNFOLD_ALL"),
        ("src/win32/palette_dialog.rs", "IDM_VIEW_FOLD_TOGGLE"),
        ("src/win32/palette_dialog.rs", "IDM_VIEW_FOLD_ALL"),
        ("src/win32/palette_dialog.rs", "IDM_VIEW_UNFOLD_ALL"),
        ("src/win32/bookmarks_ui.rs", "fold_marker_for_line("),
        ("tests/code_folding_tests.rs", "brace_folding_detects_nested_regions_and_ignores_strings_and_comments"),
        ("tests/code_folding_tests.rs", "fold_state_toggle_enclosing_fold_all_level_projection_and_reconcile"),
        ("tests/code_folding_tests.rs", "fold_regression_depth_multiline_string_same_line_crlf_and_reconcile"),
        ("tests/code_folding_tests.rs", "brace_folding_ignores_js_single_quoted_and_backtick_strings_and_preserves_rust_lifetimes"),
        ("tests/code_folding_tests.rs", "brace_folding_handles_nested_js_template_literals_issue_124"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 69: {rel} must contain {token!r}")


def check_v084_cli_atomic_export_guard(errors: list[str]) -> None:
    """Rule 70: Lock shared symlink-refusing atomic export across CLI, Linux & Win32 (#119)."""
    required_tokens = [
        ("src/core/mcp_jail.rs", "pub fn atomic_write_export_file("),
        ("src/core/mcp_jail.rs", "file_type().is_symlink()"),
        ("src/main.rs", "atomic_write_export_file("),
        ("src/linux/export_ui.rs", "atomic_write_export_file("),
        ("src/win32/commands.rs", "atomic_write_export_file("),
        ("tests/cli_export_safety_tests.rs", "cli_export_pdf_and_html_refuse_live_and_dangling_symlinks"),
        ("tests/cli_export_safety_tests.rs", "cli_export_pdf_and_html_write_regular_files_atomically_and_reject_directory"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 70: {rel} must contain {token!r}")
    main_fp = ROOT / "src/main.rs"
    if main_fp.is_file() and "std::fs::write(" in main_fp.read_text(encoding="utf-8"):
        errors.append("Rule 70: src/main.rs must not call raw std::fs::write() for CLI exports")


def check_v084_interactive_fold_edit_guard(errors: list[str]) -> None:
    """Rule 71: Lock interactive Win32 click-to-fold gutter + live collapsed-region editing."""
    required_tokens = [
        ("src/core/code_fold_edit.rs", "pub struct FoldProjection"),
        ("src/core/code_fold_edit.rs", "pub fn hidden_line_mask("),
        ("src/core/code_fold_edit.rs", "pub fn project_editable_view("),
        ("src/core/code_fold_edit.rs", "pub fn reconcile_projected_edit("),
        ("src/core/code_fold.rs", "pub use crate::core::code_fold_edit::{"),
        ("src/win32/fold_ui.rs", "pub(crate) struct FoldUiCache"),
        ("src/win32/fold_ui.rs", "pub(crate) fn sync_fold_cache("),
        ("src/win32/fold_ui.rs", "pub(crate) fn fold_column_width("),
        ("src/win32/fold_ui.rs", "pub(crate) fn editor_load_payload("),
        ("src/win32/fold_ui.rs", "pub(crate) fn reconcile_editor_text("),
        ("src/win32/fold_ui.rs", "pub(crate) fn merge_or_reconcile_editor_text("),
        ("src/win32/fold_ui.rs", "pub(crate) fn is_in_fold_chevron_zone("),
        ("src/win32/fold_ui.rs", "pub(crate) fn handle_gutter_click("),
        ("src/win32/app.rs", "editor_load_payload("),
        ("src/win32/app.rs", "merge_or_reconcile_editor_text("),
        ("src/win32/commands.rs", "reconcile_active_tab_folds(self);"),
        ("src/win32/app_pointer.rs", "handle_gutter_click("),
        ("src/win32/bookmarks_ui.rs", "fold_column_width("),
        ("src/win32/bookmarks_ui.rs", "sync_fold_cache("),
        ("tests/code_folding_tests.rs", "interactive_fold_projection_maps_visible_and_source_lines_without_placeholder_pollution"),
        ("tests/code_folding_tests.rs", "live_collapsed_region_editing_preserves_hidden_lines_and_shifts_folds"),
        ("tests/code_folding_tests.rs", "live_collapsed_region_editing_handles_header_deletion_and_no_trailing_newline"),
        ("tests/code_fold_edit_tests.rs", "multiline_edit_touching_collapsed_header_keeps_edited_header_above_hidden_body"),
        ("tests/code_fold_edit_tests.rs", "nested_collapsed_regions_preserve_inner_fold_state_across_unrelated_edits"),
        ("tests/code_fold_edit_tests.rs", "adversarial_two_thousand_collapsed_blocks_reconcile_in_linear_time"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 71: {rel} must contain {token!r}")


def check_v084_multicursor_and_linux_fold_gutter_guard(errors: list[str]) -> None:
    """Rule 72: Lock interactive Win32/GTK multi-cursor + column selection & Linux GTK 3 fold gutter."""
    required_tokens = [
        ("src/core/multi_cursor.rs", "pub fn apply_delete("),
        ("src/core/multi_cursor.rs", "pub fn extend_column_horizontal("),
        ("src/core/multi_cursor.rs", "pub fn apply_replace_or_insert("),
        ("src/core/multi_cursor.rs", "pub fn apply_backspace_or_rect("),
        ("src/core/multi_cursor.rs", "pub fn apply_delete_or_rect("),
        ("src/core/multi_cursor.rs", "pub fn move_carets_horizontal("),
        ("src/core/multi_cursor.rs", "pub fn add_next_occurrence("),
        ("src/core/multi_cursor.rs", "pub fn select_all_occurrences("),
        ("src/core/multi_cursor.rs", "pub fn spans("),
        ("src/core/multi_cursor.rs", "pub fn begin_undo_step("),
        ("src/core/multi_cursor_ops.rs", "pub struct CaretSpan"),
        ("src/core/multi_cursor_ops.rs", "pub(crate) fn replace_caret_spans("),
        ("src/core/multi_cursor_ops.rs", "pub fn word_at_caret("),
        ("src/core/undo.rs", "pub fn push_coalesced("),
        ("src/core/multi_cursor.rs", "pub fn status_summary("),
        ("src/win32/mod.rs", "pub const IDM_MC_COL_RIGHT: usize"),
        ("src/win32/mod.rs", "pub const IDM_MC_COL_LEFT: usize"),
        ("src/win32/mod.rs", "pub const IDM_MC_SELECT_ALL_OCCURRENCES: usize"),
        ("src/win32/menu.rs", "mk_acc(FALT, VK_F3, IDM_MC_SELECT_ALL_OCCURRENCES)"),
        ("src/win32/commands.rs", "IDM_MC_SELECT_ALL_OCCURRENCES =>"),
        ("src/win32/multicursor_ui.rs", "pub(crate) const WM_APP_MULTI_CURSOR: u32"),
        ("src/win32/multicursor_ui.rs", "pub(crate) unsafe fn handle_subclass_mc_msg("),
        ("src/win32/multicursor_ui.rs", "pub(crate) fn handle_multicursor_app_msg("),
        ("src/win32/multicursor_ui.rs", "pub(crate) fn extend_column_ui("),
        ("src/win32/multicursor_ui.rs", "pub(crate) fn select_all_occurrences_ui("),
        ("src/win32/source_highlight.rs", "handle_subclass_mc_msg("),
        ("src/win32/app_events.rs", "WM_APP_MULTI_CURSOR =>"),
        ("src/win32/bookmarks_ui.rs", "app.parity.multi_cursor.is_multi()"),
        ("src/win32/app_paint.rs", "multi_cursor.status_summary()"),
        ("src/linux/fold_gutter_gtk.rs", "pub(crate) unsafe fn build_gutter_widget("),
        ("src/linux/fold_gutter_gtk.rs", "pub(crate) fn reconcile_linux_edit("),
        ("src/linux/fold_gutter_gtk.rs", "pub(crate) unsafe fn toggle_fold_at_cursor("),
        ("src/linux/fold_gutter_gtk.rs", "pub(crate) unsafe fn unfold_all_active("),
        ("src/linux/fold_gutter_gtk.rs", "SemanticPalette::for_theme("),
        ("src/linux/multicursor_gtk.rs", "pub(crate) unsafe fn handle_key_press("),
        ("src/linux/multicursor_gtk.rs", "GDK_KEY_F3"),
        ("tests/multi_cursor_tests.rs", "multi_cursor_forward_delete_and_horizontal_movement"),
        (
            "tests/multi_cursor_spans_tests.rs",
            "select_all_occurrences_spans_replace_on_type_and_delete_simultaneously",
        ),
        ("tests/multi_cursor_tests.rs", "column_rect_horizontal_extension_replace_backspace_delete"),
        ("tests/multi_cursor_tests.rs", "multi_cursor_add_next_occurrence_wraps_and_dedupes"),
        ("tests/multi_cursor_tests.rs", "caret_byte_offset_roundtrip_and_status_summary"),
        ("tests/multi_cursor_tests.rs", "word_at_caret_extracts_identifier_under_or_adjacent_to_caret"),
        ("tests/multi_cursor_tests.rs", "select_all_occurrences_places_carets_on_every_match_and_edits_simultaneously"),
        ("tests/multi_cursor_tests.rs", "grouped_multi_caret_undo_coalesces_bursts_and_protects_saved_snapshot"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 72: {rel} must contain {token!r}")


def check_v084_replace_in_files_and_p2_cleanups_guard(errors: list[str]) -> None:
    """Rule 73: Lock Replace in Files (Core/Win32/GTK), Issue #131 multi-line carets, and Makefile build-win."""
    required_tokens = [
        ("src/core/find_in_files.rs", "pub fn canonical_key("),
        ("src/core/find_in_files.rs", "pub(crate) fn walk_filtered_files("),
        ("src/core/replace_in_files.rs", "pub fn replace_in_directory("),
        ("src/core/replace_in_files.rs", "walk_filtered_files("),
        ("src/core/replace_in_files.rs", "atomic_write_export_file("),
        ("src/core/replace_in_files.rs", "skip_dirty_open_paths"),
        ("src/core/replace_in_files.rs", "decoded.lossy_ansi"),
        ("src/core/find_in_files.rs", "is_symlink()"),
        ("src/win32/find_in_files_worker.rs", "WM_APP_RIF_DONE"),
        ("src/win32/find_in_files_worker.rs", "pub(crate) fn spawn_rif_worker("),
        ("src/win32/find_in_files_worker.rs", "pub(crate) unsafe fn confirm_rif_preview("),
        ("src/win32/find_in_files_worker.rs", "pub(crate) fn reload_clean_tabs_after_replace("),
        ("src/win32/find_in_files_dialog.rs", "IDC_FIF_REPLACE_BTN"),
        ("src/win32/modal_util.rs", "IsDialogMessageW("),
        ("src/win32/find_in_files_dialog.rs", "use_dialog_msg: true"),
        ("src/win32/find_in_files_dialog.rs", "app.parity.modal_open = true;"),
        ("src/linux/replace_in_files_gtk.rs", "pub(crate) unsafe extern \"C\" fn on_replace_in_files("),
        ("src/linux/replace_in_files_gtk.rs", "armed_replace_sig"),
        ("src/linux/multicursor_gtk.rs", "GDK_KEY_RETURN"),
        ("Makefile", "cargo build-win64-release"),
        (".github/PULL_REQUEST_TEMPLATE.md", "cargo build-win64-release"),
        ("tests/replace_in_files_tests.rs", "replace_in_directory_dry_run_then_writes_and_preserves_crlf_and_bom"),
        ("tests/replace_in_files_tests.rs", "replace_in_directory_preserves_utf16_and_refuses_lossy_ansi"),
        ("tests/replace_in_files_tests.rs", "replace_in_directory_rejects_invalid_regex_and_honors_output_cap"),
        ("tests/multi_cursor_spans_tests.rs", "replace_caret_spans_tracks_multiline_replacement_lines_and_cols"),
        ("tests/multi_cursor_spans_tests.rs", "issue_131_multiline_caret_replacements_and_enter_insert"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 73: {rel} must contain {token!r}")



def check_v084_pe_trim_code_outline_and_md_list_guard(errors: list[str]) -> None:
    """Rule 74: Lock Win64 PE modal_util trim, PlainText code outline, and Markdown list Tab/Shift+Tab."""
    required_tokens = [
        ("src/win32/modal_util.rs", "pub(crate) unsafe fn run_modal_loop("),
        ("src/win32/modal_util.rs", "pub(crate) unsafe fn modal_color_msg("),
        ("src/core/code_outline.rs", "pub(crate) fn extract_code_outline("),
        ("src/core/reader_outline.rs", "crate::core::code_outline::extract_code_outline(doc, out)"),
        ("src/core/md_list_edit.rs", "pub fn markdown_list_tab_indent("),
        ("src/win32/md_live_win32.rs", "markdown_list_tab_indent("),
        ("src/linux/md_live_gtk.rs", "markdown_list_tab_indent("),
        ("tests/code_outline_and_md_list_tests.rs", "code_outline_extracts_rust_python_js_go_and_c_symbols"),
        ("tests/code_outline_and_md_list_tests.rs", "code_outline_caps_entries_at_120_and_ignores_plain_prose"),
        ("tests/code_outline_and_md_list_tests.rs", "md_list_tab_indent_and_outdent_bullets_checkboxes_and_ordered_lists"),
        ("tests/code_outline_and_md_list_tests.rs", "md_list_tab_handles_blockquotes_max_indent_and_large_file_guard"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 74: {rel} must contain {token!r}")


def check_v084_block_indent_and_ordered_renumber_guard(errors: list[str]) -> None:
    """Rule 75: Lock Notepad++ multi-line block Tab/Shift+Tab indent and Typora ordered-list auto-renumbering."""
    required_tokens = [
        ("src/core/md_list_edit.rs", "pub fn block_tab_indent("),
        ("src/core/md_list_edit.rs", "pub fn markdown_ordered_enter_edit("),
        ("src/win32/md_live_win32.rs", "text.get(sel_s..sel_e).is_some_and("),
        ("src/win32/md_live_win32.rs", "block_tab_indent("),
        ("src/win32/md_live_win32.rs", "markdown_ordered_enter_edit("),
        ("src/linux/md_live_gtk.rs", "(!is_ctrl_alt && !is_tab && !is_md)"),
        ("src/linux/md_live_gtk.rs", "text.get(sel_s_b..sel_e_b).is_some_and("),
        ("src/linux/md_live_gtk.rs", "block_tab_indent("),
        ("src/linux/md_live_gtk.rs", "markdown_ordered_enter_edit("),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "block_tab_indent_and_outdent_code_preserves_selection_and_skips_blank_lines",
        ),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "block_tab_indent_respects_tabs_trailing_newline_and_ignores_single_line",
        ),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "md_single_and_multiline_list_indent_outdent_auto_renumbers_ordered_siblings",
        ),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "md_ordered_enter_inserts_next_item_and_renumbers_following_siblings",
        ),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "md_renumber_respects_nested_sublists_delimiters_and_unordered_breaks",
        ),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "block_tab_indent_preserves_crlf_and_normalizes_reversed_selection",
        ),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "md_multiline_selection_across_blank_line_and_code_fence_stays_isolated",
        ),
        (
            "tests/block_indent_and_renumber_tests.rs",
            "md_blockquoted_ordered_list_and_col0_outdent_and_oversized_enter",
        ),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 75: {rel} must contain {token!r}")


def check_v084_issue_134_and_pe_trim_guard(errors: list[str]) -> None:
    """Rule 76: Lock Issue #134 source-code PlainText detection, JS/TS function* outline, and Win64 PE trims."""
    required_tokens = [
        ("src/core/reader.rs", '"makefile" | "dockerfile" | "justfile" | "rakefile" | "gemfile" | "vagrantfile"'),
        ("src/core/reader.rs", 'const SOURCE_CODE_EXTS: &str = "py pyw pyi sh bash zsh rb'),
        ("src/core/code_outline.rs", 'has_word("fn function function* def func", kw)'),
        ("src/win32/modal_util.rs", "pub(crate) fn spawn_bg("),
        ("src/win32/modal_util.rs", "pub(crate) unsafe fn ctl_color("),
        ("src/win32/fluent_draw.rs", "AtomicPtr<GdiPlusApi>"),
        ("src/core/mcp_server.rs", "fn rpc_ok_raw("),
        (
            "tests/code_outline_and_md_list_tests.rs",
            "issue_134_hash_comment_code_files_detect_as_plaintext_and_extract_outline",
        ),
        (
            "tests/code_outline_and_md_list_tests.rs",
            "issue_134_code_outline_extracts_js_ts_generator_functions",
        ),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 76: {rel} must contain {token!r}")


def check_v084_linux_outline_bookmarks_palette_guard(errors: list[str]) -> None:
    """Rule 77: Lock Linux GTK 3 Outline Sidebar, Notepad++ Bookmarks, Command Palette, and Encoding/EOL cycling."""
    required_tokens = [
        ("src/linux/outline_and_bookmarks_gtk.rs", "pub(crate) fn format_outline_row("),
        ("src/linux/outline_and_bookmarks_gtk.rs", "pub(crate) fn toggle_bookmark_status("),
        ("src/linux/outline_and_bookmarks_gtk.rs", "pub(crate) fn navigate_bookmark_target("),
        ("src/linux/outline_and_bookmarks_gtk.rs", "pub(crate) fn next_encoding("),
        ("src/linux/outline_and_bookmarks_gtk.rs", "pub(crate) fn next_line_ending("),
        ("src/linux/outline_and_bookmarks_gtk.rs", "extract_outline(&doc)"),
        ("src/linux/palette_gtk.rs", "pub(crate) fn filter_linux_palette_commands("),
        ("src/linux/palette_gtk.rs", "pub(crate) unsafe fn open_command_palette("),
        ("src/linux/palette_gtk.rs", "fuzzy_score("),
        ("src/linux/actions.rs", "const GDK_KEY_F2: c_uint = 0xffbf;"),
        ("src/linux/actions.rs", "outline_and_bookmarks_gtk::toggle_bookmark_active(app)"),
        ("src/linux/actions.rs", "outline_and_bookmarks_gtk::navigate_bookmark_active(app, !shift)"),
        ("src/linux/actions.rs", "outline_and_bookmarks_gtk::toggle_outline(app)"),
        ("src/linux/actions.rs", "palette_gtk::open_command_palette(app)"),
        ("src/linux/mod.rs", "mod outline_and_bookmarks_gtk;"),
        ("src/linux/mod.rs", "mod palette_gtk;"),
        ("src/linux/mod.rs", "outline_and_bookmarks_gtk::refresh_outline(self, idx);"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 77: {rel} must contain {token!r}")


def check_v084_win32_closed_tab_ram_and_idle_cpu_guard(errors: list[str]) -> None:
    """Rule 78: Lock Win32 closed-tab RAM cap, Determinate load-bar timer disarm, and WM_PAINT dirty-rect gating."""
    required_tokens = [
        ("src/core/load_progress.rs", "pub const MAX_CLOSED_TAB_TEXT_BYTES: usize = 4 * 1024 * 1024;"),
        ("src/core/load_progress.rs", "pub const MAX_CLOSED_TABS_TOTAL_BYTES: usize = 16 * 1024 * 1024;"),
        ("src/core/load_progress.rs", "pub fn needs_timer(&self) -> bool"),
        ("src/core/load_progress.rs", "pub fn retain_closed_tab_snapshot("),
        ("src/core/load_progress.rs", "pub fn evict_closed_tab_budget<T>("),
        ("src/win32/commands_file.rs", "retain_closed_tab_snapshot("),
        ("src/win32/commands_file.rs", "evict_closed_tab_budget("),
        ("src/win32/commands_file.rs", "self.loader.cancel_bar(self.hwnd);"),
        ("src/win32/async_load.rs", "pub(crate) fn cancel_bar(&mut self, hwnd: HWND)"),
        ("src/win32/async_load.rs", "pub(crate) fn retarget_in_flight(&mut self, hwnd: HWND)"),
        ("src/win32/app.rs", "EM_EMPTYUNDOBUFFER"),
        ("src/win32/app.rs", "self.loader.complete_bar(self.hwnd);"),
        ("src/win32/app_events.rs", "EM_EMPTYUNDOBUFFER"),
        ("src/win32/app_paint.rs", "fn rects_intersect(a: &RECT, b: &RECT) -> bool"),
        ("src/win32/app_paint.rs", "let dirty = ps.rcPaint;"),
        ("src/win32/agent_ui.rs", '"File no longer exists on disk"'),
        ("tests/load_progress_tests.rs", "determinate_hydration_does_not_spin_animation_timer"),
        ("tests/load_progress_tests.rs", "closed_tab_retention_pins_zero_bytes_for_clean_files_and_caps_dirty_budget"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 78: {rel} must contain {token!r}")


def check_v084_linux_watch_and_split_compare_guard(errors: list[str]) -> None:
    """Rule 79: Lock Linux GTK 3 External File-Change Watcher and Split-View Two-Document Compare / Clone View."""
    required_tokens = [
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) struct TabWatchState"),
        ("src/linux/watch_and_compare_gtk.rs", "evaluate_external_change("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) fn choose_compare_partner("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) fn reconcile_compare_after_tab_close("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) fn compute_hunk_jump_target_0based("),
        ("src/linux/watch_and_compare_gtk.rs", "build_two_doc_compare_document("),
        ("src/linux/watch_and_compare_gtk.rs", "build_clone_document("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) unsafe fn reload_active_tab_from_disk("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) unsafe fn toggle_split_compare("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) unsafe fn toggle_clone_view("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) unsafe fn navigate_diff_hunk("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) unsafe fn check_tab_external_change("),
        ("src/linux/watch_and_compare_gtk.rs", "pub(crate) unsafe fn cancel_watch_timer("),
        ("src/linux/watch_and_compare_gtk.rs", "tab.revealed_secrets.clear();"),
        ("src/linux/watch_and_compare_gtk.rs", "tab_watch_state_handles_clean_reload_dirty_conflict_and_missing_cycle"),
        ("src/linux/watch_and_compare_gtk.rs", "choose_compare_partner_wraps_and_rejects_single_tab"),
        ("src/linux/watch_and_compare_gtk.rs", "reconcile_compare_after_tab_close_adjusts_or_exits_safely"),
        ("src/linux/watch_and_compare_gtk.rs", "compute_hunk_jump_target_bridges_0based_cursor_and_1based_hunks"),
        ("src/linux/mod.rs", "mod watch_and_compare_gtk;"),
        ("src/linux/mod.rs", "watch_and_compare_gtk::start_watch_timer(&mut app, app_ptr);"),
        ("src/linux/mod.rs", "watch_and_compare_gtk::cancel_watch_timer(app);"),
        ("src/linux/mod.rs", "watch_and_compare_gtk::sync_active_watch_stamp(self);"),
        ("src/linux/mod.rs", "watch_and_compare_gtk::check_tab_external_change(app, idx);"),
        ("src/linux/mod.rs", "watch_and_compare_gtk::render_compare_or_clone_if_active(self, idx);"),
        ("src/linux/outline_and_bookmarks_gtk.rs", "pub(crate) unsafe fn current_cursor_line_0based("),
        ("src/linux/actions.rs", "const GDK_KEY_F7: c_uint = 0xffc4;"),
        ("src/linux/actions.rs", "watch_and_compare_gtk::on_tab_closed(app, idx);"),
        ("src/linux/actions.rs", "watch_and_compare_gtk::exit_split_compare(app);"),
        ("src/linux/actions.rs", "watch_and_compare_gtk::toggle_split_compare(app);"),
        ("src/linux/actions.rs", "watch_and_compare_gtk::toggle_clone_view(app);"),
        ("src/linux/actions.rs", "watch_and_compare_gtk::navigate_diff_hunk(app, !shift);"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::ReloadFromDisk"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::ToggleSplitCompare"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::ToggleCloneView"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::NextDiffHunk"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::PrevDiffHunk"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 79: {rel} must contain {token!r}")


def check_v084_linux_macros_guard(errors: list[str]) -> None:
    """Rule 80: Lock Linux GTK 3 Macro Recording, Playback, and .nzmacro Save/Load."""
    required_tokens = [
        ("src/linux/macros_gtk.rs", "pub(crate) enum MacroToggleOutcome"),
        ("src/linux/macros_gtk.rs", "pub(crate) fn toggle_macro_recording("),
        ("src/linux/macros_gtk.rs", "pub(crate) fn apply_macro_replay("),
        ("src/linux/macros_gtk.rs", "pub(crate) fn ensure_nzmacro_extension("),
        ("src/linux/macros_gtk.rs", "pub(crate) fn save_macro_to_path("),
        ("src/linux/macros_gtk.rs", "pub(crate) fn load_macro_from_path("),
        ("src/linux/macros_gtk.rs", "pub(crate) fn record_macro_step("),
        ("src/linux/macros_gtk.rs", "pub(crate) unsafe fn toggle_macro_recording_active("),
        ("src/linux/macros_gtk.rs", "pub(crate) unsafe fn playback_macro_active("),
        ("src/linux/macros_gtk.rs", "pub(crate) unsafe fn run_macro_step_active("),
        ("src/linux/macros_gtk.rs", "pub(crate) unsafe fn save_macro_dialog("),
        ("src/linux/macros_gtk.rs", "pub(crate) unsafe fn load_macro_dialog("),
        ("src/linux/macros_gtk.rs", "fn toggle_macro_recording_transitions_start_empty_and_non_empty("),
        ("src/linux/macros_gtk.rs", "fn apply_macro_replay_transforms_text_and_errors_when_empty_or_recording("),
        ("src/linux/macros_gtk.rs", "fn ensure_nzmacro_extension_appends_only_when_missing("),
        ("src/linux/macros_gtk.rs", "fn save_and_load_macro_roundtrips_and_rejects_invalid_or_symlink("),
        ("src/linux/mod.rs", "mod macros_gtk;"),
        ("src/linux/mod.rs", "pub(crate) macro_recorder:"),
        ("src/linux/mod.rs", "MacroRecorder"),
        ("src/linux/actions.rs", "macros_gtk::playback_macro_active(app);"),
        ("src/linux/actions.rs", "macros_gtk::toggle_macro_recording_active(app);"),
        ("src/linux/find_bar.rs", "macros_gtk::record_macro_step("),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::MacroToggleRecord"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::MacroPlayback"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::MacroSave"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::MacroLoad"),
        ("src/linux/palette_gtk.rs", "macros_gtk::save_macro_dialog(app)"),
        ("src/linux/palette_gtk.rs", "macros_gtk::load_macro_dialog(app)"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 80: {rel} must contain {token!r}")


def check_v084_linux_spellcheck_guard(errors: list[str]) -> None:
    """Rule 81: Lock Linux GTK 3 OS Spellcheck (F7) & Command Palette wiring."""
    required_tokens = [
        ("src/linux/spellcheck_gtk.rs", "pub(crate) struct SpellDictionary"),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) fn load_system_dictionary("),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) fn suggest_corrections("),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) fn parse_ispell_line("),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) fn check_text_with_dict("),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) fn format_spell_dialog_body("),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) unsafe fn toggle_spellcheck_active("),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) unsafe fn run_spellcheck_active_tab("),
        ("src/linux/spellcheck_gtk.rs", "fn spell_dictionary_checks_words_case_insensitively_and_skips_code("),
        ("src/linux/spellcheck_gtk.rs", "fn suggest_corrections_ranks_edit_distance_and_preserves_case("),
        ("src/linux/spellcheck_gtk.rs", "fn parse_ispell_line_extracts_misspelled_suggestions_and_ignores_ok("),
        ("src/linux/spellcheck_gtk.rs", "fn check_text_with_dict_applies_corrections_and_respects_ignored_words("),
        ("src/linux/spellcheck_gtk.rs", "fn format_spell_dialog_body_includes_location_word_and_suggestions("),
        ("src/linux/mod.rs", "mod spellcheck_gtk;"),
        ("src/linux/mod.rs", "pub(crate) spellcheck_enabled: bool,"),
        ("src/linux/actions.rs", "spellcheck_gtk::run_spellcheck_active_tab(app);"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::SpellcheckDocument"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::ToggleSpellcheck"),
        ("src/linux/palette_gtk.rs", "spellcheck_gtk::run_spellcheck_active_tab(app)"),
        ("src/linux/palette_gtk.rs", "spellcheck_gtk::toggle_spellcheck_active(app)"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 81 (Spellcheck): {rel} must contain {token!r}")


def check_v084_linux_print_guard(errors: list[str]) -> None:
    """Rule 82: Lock Linux GTK 3 Print (Ctrl+P) & Print Preview wiring."""
    required_tokens = [
        ("src/linux/print_gtk.rs", "pub(crate) struct PrintJobSpec"),
        ("src/linux/print_gtk.rs", "pub(crate) fn parse_lpstat_printers("),
        ("src/linux/print_gtk.rs", "pub(crate) fn validate_page_ranges("),
        ("src/linux/print_gtk.rs", "pub(crate) fn sanitize_print_job_title("),
        ("src/linux/print_gtk.rs", "pub(crate) fn build_lp_args("),
        ("src/linux/print_gtk.rs", "pub(crate) fn write_secure_print_pdf("),
        ("src/linux/print_gtk.rs", "pub(crate) fn format_print_dialog_summary("),
        ("src/linux/print_gtk.rs", "pub(crate) unsafe fn print_active_tab("),
        ("src/linux/print_gtk.rs", "pub(crate) unsafe fn print_preview_active_tab("),
        ("src/linux/print_gtk.rs", "fn parse_lpstat_printers_sorts_dedups_and_extracts_default("),
        ("src/linux/print_gtk.rs", "fn validate_page_ranges_accepts_valid_and_rejects_malformed("),
        ("src/linux/print_gtk.rs", "fn sanitize_print_job_title_strips_controls_and_leading_dashes("),
        ("src/linux/print_gtk.rs", "fn build_lp_args_constructs_safe_argv_and_rejects_flag_injection("),
        ("src/linux/print_gtk.rs", "fn write_secure_print_pdf_and_summary_create_0600_temp_file("),
        ("src/linux/mod.rs", "mod print_gtk;"),
        ("src/linux/actions.rs", "crate::linux::print_gtk::print_active_tab(app);"),
        ("src/linux/palette_gtk.rs", "PrintDocument"),
        ("src/linux/palette_gtk.rs", "PrintPreview"),
        ("src/linux/palette_gtk.rs", "crate::linux::print_gtk::print_active_tab(app)"),
        ("src/linux/palette_gtk.rs", "crate::linux::print_gtk::print_preview_active_tab(app)"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 82 (Print): {rel} must contain {token!r}")


def check_v084_linux_workspace_tree_guard(errors: list[str]) -> None:
    """Rule 83 (Workspace Tree): Lock Linux GTK 3 Workspace Tree Sidebar & Quick Open."""
    required_tokens = [
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) enum RowAction"),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) struct WorkspaceSidebar"),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) fn format_workspace_header("),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) fn format_workspace_row("),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) fn format_workspace_status("),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) fn rescan_preserving_expanded("),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) fn resolve_row_activation("),
        ("src/linux/workspace_tree_gtk.rs", "MAX_VISIBLE_TREE_ROWS"),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) unsafe fn build_workspace_sidebar("),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) unsafe fn toggle_workspace_tree("),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) unsafe fn open_workspace_folder_dialog("),
        ("src/linux/workspace_tree_gtk.rs", "pub(crate) unsafe fn refresh_workspace("),
        ("src/linux/quick_open_gtk.rs", "pub(crate) fn format_quick_open_row("),
        ("src/linux/quick_open_gtk.rs", "pub(crate) fn step_selection_index("),
        ("src/linux/quick_open_gtk.rs", "pub(crate) unsafe fn close_quick_open_if_open("),
        ("src/linux/quick_open_gtk.rs", "pub(crate) unsafe fn open_quick_open_dialog("),
        ("src/linux/quick_open_gtk.rs", "MAX_QUICK_OPEN_RESULTS"),
        ("src/linux/quick_open_gtk.rs", "on_quick_open_destroy"),
        ("src/linux/quick_open_gtk.rs", "gtk_window_set_destroy_with_parent"),
        ("src/linux/quick_open_gtk.rs", "GDK_KEY_ESCAPE"),
        ("src/linux/quick_open_gtk.rs", "GDK_KEY_UP"),
        ("src/linux/quick_open_gtk.rs", "GDK_KEY_DOWN"),
        ("src/linux/quick_open_gtk.rs", "non-UTF-8"),
        ("src/linux/mod.rs", "mod quick_open_gtk;"),
        ("src/linux/mod.rs", "mod workspace_tree_gtk;"),
        ("src/linux/mod.rs", "pub(crate) workspace: workspace_tree_gtk::WorkspaceSidebar,"),
        ("src/linux/mod.rs", "workspace_tree_gtk::build_workspace_sidebar("),
        ("src/linux/mod.rs", "workspace_tree_gtk::connect_signals("),
        ("src/linux/mod.rs", "gtk_widget_set_visible)(app.workspace.container, 0)"),
        ("src/linux/mod.rs", "workspace_tree_gtk::close_quick_open_if_open("),
        ("src/linux/actions.rs", "workspace_tree_gtk::toggle_workspace_tree(app);"),
        ("src/linux/actions.rs", "workspace_tree_gtk::open_quick_open_dialog(app);"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::WorkspaceToggle"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::WorkspaceOpenFolder"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::WorkspaceRefresh"),
        ("src/linux/palette_gtk.rs", "LinuxCommandId::WorkspaceQuickOpen"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 83 (Workspace Tree): {rel} must contain {token!r}")


def check_v084_issue_144_suppress_change_guard(errors: list[str]) -> None:
    """Rule 84 (Issue #144): Lock atomic RAII SuppressChangeGuard against LLVM DSE & FFI aliasing."""
    required_tokens = [
        ("src/linux/gtk_ffi.rs", "static SUPPRESS_CHANGE_DEPTH"),
        ("src/linux/gtk_ffi.rs", "pub(crate) struct SuppressChangeGuard"),
        ("src/linux/gtk_ffi.rs", "pub(crate) fn is_change_suppressed("),
        ("src/linux/mod.rs", "if gtk_ffi::is_change_suppressed()"),
        ("src/linux/source_highlight.rs", "if crate::linux::gtk_ffi::is_change_suppressed()"),
        ("src/linux/macros_gtk.rs", "SuppressChangeGuard::enter()"),
        ("src/linux/macros_gtk.rs", "fn issue_144_suppress_change_guard_survives_opaque_ffi_and_prevents_phantom_empty_undo("),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 84 (Issue #144): {rel} must contain {token!r}")
    linux_dir = ROOT / "src" / "linux"
    if linux_dir.is_dir():
        for rs in sorted(linux_dir.glob("*.rs")):
            txt = rs.read_text(encoding="utf-8")
            if "suppress_change: bool" in txt or ".suppress_change" in txt:
                errors.append(
                    f"Rule 84 (Issue #144): {rs.relative_to(ROOT)} must use SuppressChangeGuard, not struct-field suppress_change"
                )


def check_v084_issue_149_xdg_open_guard(errors: list[str]) -> None:
    """Rule 85 (Issue #149): Print Preview must not pass '--' to xdg-open."""
    fp = ROOT / "src" / "linux" / "print_gtk.rs"
    if not fp.is_file():
        errors.append("Rule 85 (Issue #149): src/linux/print_gtk.rs missing")
        return
    txt = fp.read_text(encoding="utf-8")
    for token in (
        "pub(crate) fn build_xdg_open_args(",
        "fn issue_149_xdg_open_args_omits_double_dash_and_requires_absolute_path(",
    ):
        if token not in txt:
            errors.append(f"Rule 85 (Issue #149): src/linux/print_gtk.rs must contain {token!r}")
    if '.arg("--")' in txt:
        errors.append("Rule 85 (Issue #149): src/linux/print_gtk.rs must not pass '--' to xdg-open")


def check_v084_issue_150_151_large_file_memory_guard(errors: list[str]) -> None:
    """Rule 86 (Issues #150/#151): Lock Linux GTK 3 large-file fast path & tab-close heap trim."""
    required_tokens = [
        ("src/linux/large_file_gtk.rs", "pub(crate) const LARGE_FILE_THRESHOLD: usize = 256 * 1024;"),
        ("src/linux/large_file_gtk.rs", "pub(crate) const READER_PREVIEW_MAX_BYTES: usize = 256 * 1024;"),
        ("src/linux/large_file_gtk.rs", "pub(crate) fn fast_decode_owned("),
        ("src/linux/large_file_gtk.rs", "pub(crate) fn parse_reader_document_capped("),
        ("src/linux/large_file_gtk.rs", "pub(crate) fn release_heap_to_os("),
        ("src/linux/large_file_gtk.rs", "malloc_trim"),
        ("src/linux/large_file_gtk.rs", "pub(crate) unsafe fn release_and_remove_tab("),
        ("src/linux/large_file_gtk.rs", "fn issue_150_large_file_thresholds_force_source_mode_no_wrap_and_lazy_undo("),
        ("src/linux/large_file_gtk.rs", "fn issue_150_parse_reader_document_capped_truncates_large_json_with_badge("),
        ("src/linux/large_file_gtk.rs", "fn issue_151_release_heap_to_os_is_safe_to_call_repeatedly("),
        ("src/linux/mod.rs", "mod large_file_gtk;"),
        ("src/linux/mod.rs", "large_file_gtk::fast_decode_owned("),
        ("src/linux/actions.rs", "crate::linux::large_file_gtk::release_and_remove_tab(app, idx);"),
        ("src/linux/reader_interactive.rs", "crate::linux::large_file_gtk::sync_reader_pane(app, idx);"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 86 (Issues #150/#151): {rel} must contain {token!r}")


def check_v084_issue_153_startup_editor_focus_guard(errors: list[str]) -> None:
    """Rule 87 (Issue #153): Lock Linux GTK 3 startup editor focus & initial panel visibility."""
    required_tokens = [
        ("src/linux/actions.rs", "pub(crate) fn startup_focus_uses_source("),
        ("src/linux/actions.rs", "pub(crate) unsafe fn finalize_startup_window("),
        ("src/linux/actions.rs", "fn issue_153_startup_focus_prefers_source_unless_reader_only("),
        ("src/linux/mod.rs", "actions::finalize_startup_window(&mut app);"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 87 (Issue #153): {rel} must contain {token!r}")


def check_v084_issue_155_session_restore_dirty_tab_label_guard(errors: list[str]) -> None:
    """Rule 88 (Issue #155): Lock Linux GTK 3 '*' dirty tab label on all restored unsaved tabs."""
    required_tokens = [
        ("src/linux/session_io.rs", "pub(crate) fn format_tab_label("),
        ("src/linux/session_io.rs", "gtk_notebook_set_tab_label_text"),
        (
            "src/linux/session_io.rs",
            "fn issue_155_format_tab_label_prefixes_dirty_tabs_and_preserves_clean(",
        ),
        ("src/linux/reader_interactive.rs", "crate::linux::session_io::format_tab_label("),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 88 (Issue #155): {rel} must contain {token!r}")


def check_v084_linux_focus_typewriter_goto_guard(errors: list[str]) -> None:
    """Rule 89: Lock Linux GTK 3 Go To Line (Ctrl+G), Focus Mode (F8), and Typewriter Mode (F9)."""
    required_tokens = [
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) struct FocusModeState"),
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) fn compute_focus_dim_char_ranges("),
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) fn resolve_goto_input("),
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) unsafe fn open_goto_line_dialog("),
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) unsafe fn toggle_focus_mode("),
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) unsafe fn toggle_typewriter_mode("),
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) unsafe fn sync_focus_and_typewriter("),
        ("src/linux/focus_and_goto_gtk.rs", "pub(crate) unsafe fn on_cursor_moved("),
        (
            "src/linux/focus_and_goto_gtk.rs",
            "fn focus_dim_char_ranges_handles_paragraphs_fences_headings_and_utf8(",
        ),
        (
            "src/linux/focus_and_goto_gtk.rs",
            "fn goto_input_resolution_validates_bounds_and_formats_prompt(",
        ),
        ("src/linux/mod.rs", "mod focus_and_goto_gtk;"),
        ("src/linux/mod.rs", "focus_and_goto_gtk::sync_focus_and_typewriter(self, idx);"),
        ("src/linux/actions.rs", "focus_and_goto_gtk::open_goto_line_dialog(app);"),
        ("src/linux/actions.rs", "focus_and_goto_gtk::toggle_focus_mode(app);"),
        ("src/linux/actions.rs", "focus_and_goto_gtk::toggle_typewriter_mode(app);"),
        ("src/linux/source_highlight.rs", "focus_and_goto_gtk::on_cursor_moved(app, buf);"),
        ("src/linux/palette_gtk.rs", "GoToLine,"),
        ("src/linux/palette_gtk.rs", "ToggleFocusMode,"),
        ("src/linux/palette_gtk.rs", "ToggleTypewriterMode,"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 89 (Linux Focus/Typewriter/GoTo): {rel} must contain {token!r}")


def check_v084_issue_159_unsaved_dialog_escape_guard(errors: list[str]) -> None:
    """Rule 90 (Issue #159): Lock allow-listed Unsaved Changes dialog handling so Escape/X never discards edits."""
    actions_fp = ROOT / "src/linux/actions.rs"
    if not actions_fp.is_file():
        errors.append("Rule 90 (Issue #159): src/linux/actions.rs missing")
        return
    actions_text = actions_fp.read_text(encoding="utf-8")
    if re.search(r"resp\s*==\s*GTK_RESPONSE_CANCEL\s*\|\|\s*resp\s*<\s*-\d+", actions_text):
        errors.append(
            "Rule 90 (Issue #159): src/linux/actions.rs must not use broken deny-list `resp == GTK_RESPONSE_CANCEL || resp < -N`"
        )
    required_tokens = [
        ("src/linux/gtk_ffi.rs", "pub const GTK_RESPONSE_DELETE_EVENT: c_int = -4;"),
        ("src/linux/actions.rs", "pub(crate) enum UnsavedCloseDecision"),
        ("src/linux/actions.rs", "pub(crate) fn decide_unsaved_close("),
        (
            "src/linux/actions.rs",
            "fn issue_159_unsaved_dialog_escape_and_delete_event_cancel(",
        ),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(f"Rule 90 (Issue #159): {rel} must contain {token!r}")
    for fn_name, next_fn in [
        ("fn close_active_tab(", "fn on_delete_event("),
        ("fn on_delete_event(", "fn on_key_press("),
    ]:
        start = actions_text.find(fn_name)
        end = actions_text.find(next_fn, start) if start != -1 else -1
        body = actions_text[start:end] if start != -1 and end != -1 else ""
        if "decide_unsaved_close(resp)" not in body:
            errors.append(
                f"Rule 90 (Issue #159): {fn_name} in src/linux/actions.rs must route through decide_unsaved_close(resp)"
            )


def check_v084_linux_text_ops_and_md_format_guard(errors: list[str]) -> None:
    """Rule 91: Lock Linux GTK 3 Notepad++ line/text ops & Typora Markdown formatting shortcuts."""
    required_tokens = [
        ("src/linux/text_ops_gtk.rs", "pub(crate) enum LinuxTextOp"),
        ("src/linux/text_ops_gtk.rs", "pub(crate) fn char_offset_to_byte("),
        ("src/linux/text_ops_gtk.rs", "pub(crate) fn byte_offset_to_char("),
        ("src/linux/text_ops_gtk.rs", "pub(crate) fn apply_linux_text_op("),
        ("src/linux/text_ops_gtk.rs", "pub(crate) fn resolve_text_op_shortcut("),
        ("src/linux/text_ops_gtk.rs", "pub(crate) unsafe fn handle_key_press("),
        ("src/linux/text_ops_gtk.rs", "pub(crate) unsafe fn run_text_op_active("),
        (
            "src/linux/text_ops_gtk.rs",
            "fn linux_text_ops_move_duplicate_wrap_case_and_utf8_roundtrip(",
        ),
        (
            "src/linux/text_ops_gtk.rs",
            "fn linux_text_ops_shortcuts_map_without_conflicts(",
        ),
        ("src/linux/mod.rs", "mod text_ops_gtk;"),
        (
            "src/linux/actions.rs",
            "crate::linux::text_ops_gtk::handle_key_press(app, keyval, ctrl, shift, alt)",
        ),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(
                f"Rule 91 (Linux TextOps/MD Format): {rel} must contain {token!r}"
            )


def check_v084_linux_tab_productivity_suite_guard(errors: list[str]) -> None:
    """Rule 92: Lock Linux GTK 3 Tab Productivity Suite (Reopen Closed Tab, Read-Only, Copy Path, Close Other/Right)."""
    required_tokens = [
        ("src/linux/tab_ops_gtk.rs", "pub(crate) struct ClosedTabHistory"),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn record_closed_tab("),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn reopen_closed_tab("),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn toggle_read_only_active("),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn copy_active_tab_path("),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn close_other_tabs("),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn close_tabs_to_right("),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn handle_key_press("),
        ("src/linux/tab_ops_gtk.rs", "fn closed_tab_history_enforces_budget_and_lifo_order("),
        ("src/linux/tab_ops_gtk.rs", "fn bulk_close_indices_and_shortcut_routing_are_safe("),
        ("src/linux/mod.rs", "mod tab_ops_gtk;"),
        ("src/linux/actions.rs", "tab_ops_gtk::record_closed_tab(app, idx)"),
        ("src/linux/actions.rs", "tab_ops_gtk::handle_key_press("),
        ("src/linux/palette_gtk.rs", "ReopenClosedTab"),
        ("src/linux/palette_gtk.rs", "ToggleReadOnly"),
        ("src/linux/palette_gtk.rs", "CopyFilePath"),
        ("src/linux/palette_gtk.rs", "CloseOtherTabs"),
        ("src/linux/palette_gtk.rs", "CloseTabsToRight"),
    ]
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file() or token not in fp.read_text(encoding="utf-8"):
            errors.append(
                f"Rule 92 (Linux Tab Productivity): {rel} must contain {token!r}"
            )


def _strip_rust_comments(text: str) -> str:
    """Strip // line comments and /* ... */ block comments for guardrail matching."""
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        if text[i : i + 2] == "//":
            nl = text.find("\n", i)
            if nl == -1:
                break
            out.append("\n")
            i = nl + 1
        elif text[i : i + 2] == "/*":
            end = text.find("*/", i + 2)
            if end == -1:
                break
            i = end + 2
        else:
            out.append(text[i])
            i += 1
    return "".join(out)


def _extract_rust_fn_body(clean_src: str, marker: str) -> str | None:
    """Return balanced `{ ... }` body for `marker` in comment-stripped Rust source, or None."""
    idx = clean_src.find(marker)
    if idx == -1:
        return None
    brace = clean_src.find("{", idx)
    if brace == -1:
        return None
    depth = 0
    for pos in range(brace, len(clean_src)):
        ch = clean_src[pos]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return clean_src[brace : pos + 1]
    return None


def check_v084_issue_162_linux_cycle_tab_focus_guard(errors: list[str]) -> None:
    """Rule 93 (Issue #162): Lock Linux GTK 3 tab cycling editor focus restoration."""
    required_tokens = [
        ("src/linux/tab_ops_gtk.rs", "pub(crate) fn next_tab_index("),
        ("src/linux/tab_ops_gtk.rs", "pub(crate) unsafe fn focus_tab_pane("),
        ("src/linux/tab_ops_gtk.rs", "fn issue_162_cycle_tab_focuses_editor_and_wraps_indices("),
        ("src/linux/actions.rs", "tab_ops_gtk::focus_tab_pane(app, next);"),
    ]
    clean_cache: dict[str, str] = {}
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file():
            errors.append(f"Rule 93 (Issue #162): {rel} is missing")
            continue
        if rel not in clean_cache:
            clean_cache[rel] = _strip_rust_comments(fp.read_text(encoding="utf-8"))
        if token not in clean_cache[rel]:
            errors.append(f"Rule 93 (Issue #162): {rel} must contain {token!r}")

    actions_clean = clean_cache.get("src/linux/actions.rs", "")
    cycle_body = _extract_rust_fn_body(actions_clean, "pub(crate) unsafe fn cycle_tab(")
    if cycle_body is None:
        errors.append("Rule 93 (Issue #162): cycle_tab() missing in src/linux/actions.rs")
    elif "focus_tab_pane(" not in cycle_body:
        errors.append(
            "Rule 93 (Issue #162): cycle_tab() in src/linux/actions.rs must call focus_tab_pane()"
        )

    tab_ops_clean = clean_cache.get("src/linux/tab_ops_gtk.rs", "")
    focus_body = _extract_rust_fn_body(tab_ops_clean, "pub(crate) unsafe fn focus_tab_pane(")
    if focus_body is None:
        errors.append("Rule 93 (Issue #162): focus_tab_pane() missing in src/linux/tab_ops_gtk.rs")
    else:
        for must in (
            "startup_focus_uses_source",
            "tab.src_view",
            "tab.rdr_view",
            "gtk_widget_grab_focus",
        ):
            if must not in focus_body:
                errors.append(
                    f"Rule 93 (Issue #162): focus_tab_pane() must reference {must!r}"
                )


def check_v084_linux_selection_status_inspector_guard(errors: list[str]) -> None:
    """Rule 94: Lock Linux GTK 3 live cursor Ln/Col, selection metrics, and status_inspector wiring."""
    required_tokens = [
        ("src/linux/mod.rs", "mod status_inspector_gtk;"),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) const MAX_CURSOR_SCAN_CHARS:"),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) const MAX_INSPECT_SELECTION_CHARS:"),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) fn line_col_at_char_offset("),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) fn compute_selection_metrics("),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) fn format_status_bar_text("),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) unsafe fn read_status_metrics("),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) unsafe fn refresh_active_status_bar("),
        ("src/linux/status_inspector_gtk.rs", "pub(crate) unsafe fn on_mark_set("),
        ("src/linux/status_inspector_gtk.rs", "fn linux_status_inspector_formats_cursor_selection_and_hints("),
    ]
    clean_cache: dict[str, str] = {}
    missing_files: set[str] = set()
    for rel, token in required_tokens:
        fp = ROOT / rel
        if not fp.is_file():
            if rel not in missing_files:
                missing_files.add(rel)
                errors.append(f"Rule 94 (Linux Status Inspector): {rel} is missing")
            continue
        if rel not in clean_cache:
            clean_cache[rel] = _strip_rust_comments(fp.read_text(encoding="utf-8"))
        if token not in clean_cache[rel]:
            errors.append(f"Rule 94 (Linux Status Inspector): {rel} must contain {token!r}")

    for rel in ("src/linux/reader_interactive.rs", "src/linux/source_highlight.rs"):
        fp = ROOT / rel
        if fp.is_file():
            clean_cache[rel] = _strip_rust_comments(fp.read_text(encoding="utf-8"))
        elif rel not in missing_files:
            missing_files.add(rel)
            errors.append(f"Rule 94 (Linux Status Inspector): {rel} is missing")

    if "src/linux/reader_interactive.rs" in clean_cache:
        rdr_body = _extract_rust_fn_body(
            clean_cache["src/linux/reader_interactive.rs"],
            "pub(crate) unsafe fn refresh_reader_and_status(",
        )
        if rdr_body is None or "status_inspector_gtk::refresh_active_status_bar(" not in rdr_body:
            errors.append(
                "Rule 94 (Linux Status Inspector): refresh_reader_and_status() must call status_inspector_gtk::refresh_active_status_bar()"
            )

    if "src/linux/source_highlight.rs" in clean_cache:
        mark_body = _extract_rust_fn_body(
            clean_cache["src/linux/source_highlight.rs"],
            "unsafe extern \"C\" fn on_src_mark_set(",
        )
        if mark_body is None or "status_inspector_gtk::on_mark_set(" not in mark_body:
            errors.append(
                "Rule 94 (Linux Status Inspector): on_src_mark_set() must call status_inspector_gtk::on_mark_set()"
            )

    if "src/linux/status_inspector_gtk.rs" in clean_cache:
        st_clean = clean_cache["src/linux/status_inspector_gtk.rs"]
        fn_checks = [
            (
                "pub(crate) fn compute_selection_metrics(",
                ("strip_suffix", "notezero::core::status_inspector::inspect_selection("),
            ),
            (
                "pub(crate) unsafe fn read_status_metrics(",
                (
                    "MAX_CURSOR_SCAN_CHARS",
                    "MAX_INSPECT_SELECTION_CHARS",
                    "gtk_text_buffer_get_selection_bounds",
                    "g_free",
                    "LAST_HAD_SELECTION",
                ),
            ),
            (
                "pub(crate) unsafe fn refresh_active_status_bar(",
                ("read_status_metrics(", "format_status_bar_text(", "gtk_label_set_text"),
            ),
            (
                "pub(crate) unsafe fn on_mark_set(",
                ("LAST_HAD_SELECTION", "refresh_active_status_bar("),
            ),
        ]
        for sig, must_list in fn_checks:
            body = _extract_rust_fn_body(st_clean, sig)
            if body is None:
                errors.append(
                    f"Rule 94 (Linux Status Inspector): {sig!r} missing in src/linux/status_inspector_gtk.rs"
                )
            else:
                for must in must_list:
                    if must not in body:
                        errors.append(
                            f"Rule 94 (Linux Status Inspector): {sig!r} must reference {must!r}"
                        )


def check_v084_issue_165_linux_tab_click_close_focus_guard(errors: list[str]) -> None:
    """Rule 95 (Issue #165): Linux GTK 3 tab click (switch-page) and tab close (Ctrl+W) must
    restore keyboard focus to the active tab's target pane via coalesced, teardown-safe deferred focus."""
    rel_paths = (
        "src/linux/mod.rs",
        "src/linux/actions.rs",
        "src/linux/tab_ops_gtk.rs",
    )
    clean_cache: dict[str, str] = {}
    for rel in rel_paths:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 95 (Issue #165): missing {rel}")
            continue
        clean_cache[rel] = strip_cfg_test_items(
            strip_comments_and_strings(path.read_text(encoding="utf-8"))
        )

    if "src/linux/mod.rs" in clean_cache:
        mod_clean = clean_cache["src/linux/mod.rs"]
        sw_body = _extract_rust_fn_body(mod_clean, "fn on_switch_page(")
        if sw_body is None or "tab_ops_gtk::schedule_focus_active_tab(" not in sw_body:
            errors.append(
                "Rule 95 (Issue #165): on_switch_page() in src/linux/mod.rs must call tab_ops_gtk::schedule_focus_active_tab()"
            )
        if "tab_ops_gtk::cancel_pending_tab_focus(" not in mod_clean:
            errors.append(
                "Rule 95 (Issue #165): src/linux/mod.rs must cancel pending deferred tab focus via tab_ops_gtk::cancel_pending_tab_focus() on teardown"
            )

    if "src/linux/actions.rs" in clean_cache:
        close_body = _extract_rust_fn_body(
            clean_cache["src/linux/actions.rs"],
            "pub(crate) unsafe fn close_active_tab(",
        )
        if (
            close_body is None
            or "tab_ops_gtk::focus_tab_pane(" not in close_body
            or "tab_ops_gtk::schedule_focus_active_tab(" not in close_body
        ):
            errors.append(
                "Rule 95 (Issue #165): close_active_tab() in src/linux/actions.rs must call tab_ops_gtk::focus_tab_pane() and tab_ops_gtk::schedule_focus_active_tab()"
            )

    if "src/linux/tab_ops_gtk.rs" in clean_cache:
        tab_no_comments = strip_comments_and_strings(
            (ROOT / "src/linux/tab_ops_gtk.rs").read_text(encoding="utf-8")
        )
        test_body = _extract_rust_fn_body(
            tab_no_comments, "fn issue_165_deferred_focus_scheduling_guards("
        )
        if (
            test_body is None
            or "should_schedule_deferred_focus(" not in test_body
            or "should_apply_deferred_focus(" not in test_body
        ):
            errors.append(
                "Rule 95 (Issue #165): unit test issue_165_deferred_focus_scheduling_guards in src/linux/tab_ops_gtk.rs must test should_schedule_deferred_focus and should_apply_deferred_focus"
            )
        tab_clean = clean_cache["src/linux/tab_ops_gtk.rs"]
        fn_checks = [
            (
                "pub(crate) fn should_schedule_deferred_focus(",
                ("pending_source_id == 0 && tab_count > 0 && !overlay_open",),
            ),
            (
                "pub(crate) fn should_apply_deferred_focus(",
                ("!overlay_open && active_tab.is_some()",),
            ),
            (
                "fn on_deferred_tab_focus(",
                (
                    "pending_focus_source_id = 0",
                    "palette_state.is_null()",
                    "quick_open_state.is_null()",
                    "should_apply_deferred_focus(",
                    "focus_tab_pane(",
                ),
            ),
            (
                "pub(crate) unsafe fn schedule_focus_active_tab(",
                (
                    "palette_state.is_null()",
                    "quick_open_state.is_null()",
                    "should_schedule_deferred_focus(",
                    "g_timeout_add",
                    "on_deferred_tab_focus",
                    "pending_focus_source_id",
                ),
            ),
            (
                "pub(crate) unsafe fn cancel_pending_tab_focus(",
                ("pending_focus_source_id", "g_source_remove"),
            ),
        ]
        for sig, must_list in fn_checks:
            body = _extract_rust_fn_body(tab_clean, sig)
            if body is None:
                errors.append(
                    f"Rule 95 (Issue #165): {sig!r} missing in src/linux/tab_ops_gtk.rs"
                )
            else:
                for must in must_list:
                    if must not in body:
                        errors.append(
                            f"Rule 95 (Issue #165): {sig!r} must reference {must!r}"
                        )


def check_v084_issue_167_linux_transient_status_notice_guard(errors: list[str]) -> None:
    """Rule 96 (Issue #167): Linux GTK 3 tab switch, tab close, and cursor/selection movement
    must clear stale transient app.status_notice while preserving persistent mode notices
    (active Multi-Cursor and active Split-View Compare/Clone) without &mut aliasing in on_src_mark_set."""
    required = [
        "src/linux/status_inspector_gtk.rs",
        "src/linux/source_highlight.rs",
        "src/linux/mod.rs",
        "src/linux/actions.rs",
    ]
    clean_cache: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 96 (Issue #167): missing {rel}")
            continue
        clean_cache[rel] = strip_comments_and_strings(
            path.read_text(encoding="utf-8", errors="ignore")
        )

    if "src/linux/mod.rs" in clean_cache:
        mod_clean = clean_cache["src/linux/mod.rs"]
        sw_body = _extract_rust_fn_body(mod_clean, "fn on_switch_page(")
        if sw_body is None or "status_inspector_gtk::clear_transient_status_notice(" not in sw_body:
            errors.append(
                "Rule 96 (Issue #167): on_switch_page() in src/linux/mod.rs must call status_inspector_gtk::clear_transient_status_notice()"
            )
        elif (
            "check_tab_external_change(" in sw_body
            and sw_body.index("status_inspector_gtk::clear_transient_status_notice(")
            > sw_body.index("check_tab_external_change(")
        ):
            errors.append(
                "Rule 96 (Issue #167): on_switch_page() must clear transient status_notice BEFORE check_tab_external_change() so new external-change notices are preserved"
            )
        if "status_inspector_gtk::cancel_pending_notice_clear(" not in mod_clean:
            errors.append(
                "Rule 96 (Issue #167): src/linux/mod.rs must cancel pending deferred notice clear via status_inspector_gtk::cancel_pending_notice_clear() on teardown"
            )

    if "src/linux/actions.rs" in clean_cache:
        close_body = _extract_rust_fn_body(
            clean_cache["src/linux/actions.rs"], "pub(crate) unsafe fn close_active_tab("
        )
        if (
            close_body is None
            or "status_inspector_gtk::clear_transient_status_notice(" not in close_body
        ):
            errors.append(
                "Rule 96 (Issue #167): close_active_tab() in src/linux/actions.rs must call status_inspector_gtk::clear_transient_status_notice()"
            )

    if "src/linux/source_highlight.rs" in clean_cache:
        ms_body = _extract_rust_fn_body(
            clean_cache["src/linux/source_highlight.rs"], "fn on_src_mark_set("
        )
        if (
            ms_body is None
            or "status_inspector_gtk::on_mark_set(app, buf, mark)" not in ms_body
            or "*mut crate::linux::LinuxApp" in ms_body
        ):
            errors.append(
                "Rule 96 (Issue #167): on_src_mark_set() in src/linux/source_highlight.rs must pass shared &LinuxApp (no *mut aliasing) to status_inspector_gtk::on_mark_set()"
            )

    if "src/linux/status_inspector_gtk.rs" in clean_cache:
        st_clean = clean_cache["src/linux/status_inspector_gtk.rs"]
        fn_checks = [
            (
                "pub(crate) fn is_persistent_status_notice(",
                ("multi_cursor_active", "split_compare_active"),
            ),
            (
                "pub(crate) fn should_clear_transient_status_notice(",
                ("is_persistent_status_notice(",),
            ),
            (
                "pub(crate) fn clear_transient_status_notice(",
                (
                    "multi_cursor.is_multi()",
                    "split_compare.is_active()",
                    "should_clear_transient_status_notice(",
                    "app.status_notice = None",
                ),
            ),
            (
                "fn on_deferred_notice_clear(",
                (
                    "pending_notice_clear",
                    "clear_transient_status_notice(",
                    "refresh_active_status_bar(",
                ),
            ),
            (
                "pub(crate) unsafe fn cancel_pending_notice_clear(",
                ("pending_notice_clear", "g_source_remove"),
            ),
            (
                "pub(crate) unsafe fn on_mark_set(",
                (
                    "should_clear_transient_status_notice(",
                    "schedule_deferred_notice_clear(app, notice)",
                    "render_live_status_bar(app, active_idx)",
                    "refresh_active_status_bar(app, active_idx)",
                ),
            ),
        ]
        for sig, must_list in fn_checks:
            body = _extract_rust_fn_body(st_clean, sig)
            if body is None:
                errors.append(
                    f"Rule 96 (Issue #167): {sig!r} missing in src/linux/status_inspector_gtk.rs"
                )
            else:
                for must in must_list:
                    if must not in body:
                        errors.append(
                            f"Rule 96 (Issue #167): {sig!r} must reference {must!r}"
                        )
        on_mark_body = _extract_rust_fn_body(
            st_clean, "pub(crate) unsafe fn on_mark_set("
        )
        if (
            on_mark_body is not None
            and "should_clear_transient_status_notice(" in on_mark_body
            and "schedule_deferred_notice_clear(app, notice)" in on_mark_body
            and "render_live_status_bar(app, active_idx)" in on_mark_body
            and not (
                on_mark_body.index("should_clear_transient_status_notice(")
                < on_mark_body.index("schedule_deferred_notice_clear(app, notice)")
                < on_mark_body.index("render_live_status_bar(app, active_idx)")
            )
        ):
            errors.append(
                "Rule 96 (Issue #167): on_mark_set() must check should_clear_transient_status_notice() before scheduling deferred clear and painting live status"
            )

        test_body = _extract_rust_fn_body(
            st_clean, "fn issue_167_transient_status_notice_clearing_guards("
        )
        if (
            test_body is None
            or "should_clear_transient_status_notice(" not in test_body
            or "is_persistent_status_notice(" not in test_body
            or "assert!(" not in test_body
        ):
            errors.append(
                "Rule 96 (Issue #167): unit test issue_167_transient_status_notice_clearing_guards in src/linux/status_inspector_gtk.rs must assert both should_clear_transient_status_notice and is_persistent_status_notice"
            )


def check_v084_issue_169_linux_mode_switch_focus_guard(errors: list[str]) -> None:
    """Rule 97 (Issue #169): Linux GTK 3 view-mode switching (Ctrl+1/2/3, F11, View button)
    via apply_mode_all_tabs() must restore keyboard focus (immediate + deferred) to the active
    tab's target pane (src_view for Split/Source, rdr_view for Reader) while respecting overlays."""
    required = [
        "src/linux/large_file_gtk.rs",
        "src/linux/focus_and_goto_gtk.rs",
    ]
    clean_cache: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 97 (Issue #169): missing {rel}")
            continue
        clean_cache[rel] = strip_comments_and_strings(
            path.read_text(encoding="utf-8", errors="ignore")
        )

    if "src/linux/large_file_gtk.rs" in clean_cache:
        lf_clean = clean_cache["src/linux/large_file_gtk.rs"]
        apply_body = _extract_rust_fn_body(
            lf_clean, "pub(crate) unsafe fn apply_mode_all_tabs("
        )
        if (
            apply_body is None
            or "focus_and_goto_gtk::restore_active_pane_focus_for_mode(app)"
            not in apply_body
        ):
            errors.append(
                "Rule 97 (Issue #169): apply_mode_all_tabs() in src/linux/large_file_gtk.rs must call focus_and_goto_gtk::restore_active_pane_focus_for_mode(app)"
            )
        elif (
            "gtk_widget_set_visible" in apply_body
            and apply_body.rindex("gtk_widget_set_visible")
            > apply_body.index(
                "focus_and_goto_gtk::restore_active_pane_focus_for_mode(app)"
            )
        ):
            errors.append(
                "Rule 97 (Issue #169): apply_mode_all_tabs() must restore active pane focus AFTER toggling pane visibility"
            )

    if "src/linux/focus_and_goto_gtk.rs" in clean_cache:
        fg_clean = clean_cache["src/linux/focus_and_goto_gtk.rs"]
        fn_checks = [
            (
                "pub(crate) fn should_restore_focus_on_mode_change(",
                ("!overlay_open", "&&", "active_tab.is_some()"),
            ),
            (
                "pub(crate) unsafe fn restore_active_pane_focus_for_mode(",
                (
                    "palette_state.is_null()",
                    "quick_open_state.is_null()",
                    "app.find_visible",
                    "should_restore_focus_on_mode_change(",
                    "tab_ops_gtk::focus_tab_pane(",
                    "tab_ops_gtk::schedule_focus_active_tab(",
                ),
            ),
        ]
        extracted: dict[str, str | None] = {}
        for sig, must_list in fn_checks:
            body = _extract_rust_fn_body(fg_clean, sig)
            extracted[sig] = body
            if body is None:
                errors.append(
                    f"Rule 97 (Issue #169): {sig!r} missing in src/linux/focus_and_goto_gtk.rs"
                )
            else:
                for must in must_list:
                    if must not in body:
                        errors.append(
                            f"Rule 97 (Issue #169): {sig!r} must reference {must!r}"
                        )

        restore_body = extracted.get(
            "pub(crate) unsafe fn restore_active_pane_focus_for_mode("
        )
        if (
            restore_body is not None
            and "should_restore_focus_on_mode_change(" in restore_body
            and "tab_ops_gtk::focus_tab_pane(" in restore_body
            and "tab_ops_gtk::schedule_focus_active_tab(" in restore_body
            and not (
                restore_body.index("should_restore_focus_on_mode_change(")
                < restore_body.index("tab_ops_gtk::focus_tab_pane(")
                < restore_body.index("tab_ops_gtk::schedule_focus_active_tab(")
            )
        ):
            errors.append(
                "Rule 97 (Issue #169): restore_active_pane_focus_for_mode() must check should_restore_focus_on_mode_change() before focus_tab_pane() and schedule_focus_active_tab()"
            )

        test_body = _extract_rust_fn_body(
            fg_clean, "fn issue_169_mode_switch_focus_restoration_guards("
        )
        if (
            test_body is None
            or "should_restore_focus_on_mode_change(" not in test_body
            or "startup_focus_uses_source(" not in test_body
            or "assert!(" not in test_body
        ):
            errors.append(
                "Rule 97 (Issue #169): unit test issue_169_mode_switch_focus_restoration_guards in src/linux/focus_and_goto_gtk.rs must assert both should_restore_focus_on_mode_change and startup_focus_uses_source"
            )


def check_v084_linux_secret_shield_parity_guard(errors: list[str]) -> None:
    """Rule 98: Linux GTK 3 Secret Shield toggle, Copy Redacted, and Reader mask_secrets plumbing."""
    required_files = [
        "src/linux/mod.rs",
        "src/linux/large_file_gtk.rs",
        "src/linux/outline_and_bookmarks_gtk.rs",
        "src/linux/secret_shield_gtk.rs",
        "src/linux/palette_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 98: missing {rel}")
            return
        sources[rel] = _strip_rust_comments(p.read_text(encoding="utf-8"))

    mod_src = sources["src/linux/mod.rs"]
    app_struct = _extract_rust_fn_body(mod_src, "struct LinuxApp")
    run_body = _extract_rust_fn_body(mod_src, "pub fn run(")
    if (
        app_struct is None
        or "mask_secrets: bool" not in app_struct
        or run_body is None
        or (
            "mask_secrets: true" not in run_body
            and "mask_secrets: prefs.mask_secrets" not in run_body
        )
    ):
        errors.append(
            "Rule 98: LinuxApp in src/linux/mod.rs must declare mask_secrets: bool and initialize mask_secrets in run()"
        )

    lf_src = sources["src/linux/large_file_gtk.rs"]
    capped_body = _extract_rust_fn_body(
        lf_src, "pub(crate) fn parse_reader_document_capped("
    )
    if (
        capped_body is None
        or "parse_document_with_options(text, path, mask_secrets)" not in capped_body
        or "parse_document_with_options(prefix, path, mask_secrets)" not in capped_body
    ):
        errors.append(
            "Rule 98: parse_reader_document_capped() in src/linux/large_file_gtk.rs must forward mask_secrets to parse_document_with_options() on both normal and capped paths"
        )
    refresh_body = _extract_rust_fn_body(
        lf_src, "pub(crate) unsafe fn sync_reader_pane("
    )
    if refresh_body is None or "app.mask_secrets" not in refresh_body:
        errors.append(
            "Rule 98: sync_reader_pane() in src/linux/large_file_gtk.rs must pass app.mask_secrets"
        )

    ob_src = sources["src/linux/outline_and_bookmarks_gtk.rs"]
    outline_body = _extract_rust_fn_body(
        ob_src, "pub(crate) unsafe fn refresh_outline("
    )
    if (
        outline_body is None
        or "parse_reader_document_capped(" not in outline_body
        or "app.mask_secrets" not in outline_body
    ):
        errors.append(
            "Rule 98: refresh_outline() in src/linux/outline_and_bookmarks_gtk.rs must pass app.mask_secrets to parse_reader_document_capped()"
        )

    si_src = sources["src/linux/secret_shield_gtk.rs"]
    extracted: dict[str, str] = {}
    for sig, must_list in [
        (
            "pub(crate) fn format_copy_redacted_notice(",
            [
                "Copied text (no secrets detected)",
                "Copied redacted text (1 secret masked)",
                "secrets masked)",
            ],
        ),
        (
            "pub(crate) fn format_secret_shield_notice(",
            [
                "Secret Shield: ON (detected secrets masked)",
                "Secret Shield: OFF (showing raw secrets)",
            ],
        ),
        (
            "pub(crate) fn prepare_redacted_clipboard(",
            [
                "redact_text(",
                "sanitize_for_gtk_utf8(",
                "format_copy_redacted_notice(",
            ],
        ),
        (
            "pub(crate) unsafe fn copy_redacted_active_tab(",
            [
                "prepare_redacted_clipboard(",
                "c_int::try_from(",
                "gtk_clipboard_set_text",
                "payload.as_ptr()",
                "set_status_notice(",
            ],
        ),
        (
            "pub(crate) unsafe fn toggle_secret_shield(",
            [
                "app.mask_secrets = !app.mask_secrets",
                "revealed_secrets.clear()",
                "ast_cache.invalidate()",
                "reader_rendered = false",
                "refresh_reader_and_status(",
                "set_status_notice(",
                "format_secret_shield_notice(",
            ],
        ),
    ]:
        body = _extract_rust_fn_body(si_src, sig)
        if body is None:
            errors.append(f"Rule 98: {sig!r} missing in src/linux/secret_shield_gtk.rs")
        else:
            extracted[sig] = body
            for must in must_list:
                if must not in body:
                    errors.append(
                        f"Rule 98: {sig!r} in src/linux/secret_shield_gtk.rs must reference {must!r}"
                    )

    toggle_body = extracted.get("pub(crate) unsafe fn toggle_secret_shield(")
    if toggle_body is not None and all(
        k in toggle_body
        for k in [
            "app.mask_secrets = !app.mask_secrets",
            "revealed_secrets.clear()",
            "ast_cache.invalidate()",
            "reader_rendered = false",
            "refresh_reader_and_status(",
            "set_status_notice(",
        ]
    ):
        refresh_pos = toggle_body.index("refresh_reader_and_status(")
        notice_pos = toggle_body.index("set_status_notice(")
        if not (
            toggle_body.index("app.mask_secrets = !app.mask_secrets") < refresh_pos
            and toggle_body.index("revealed_secrets.clear()") < refresh_pos
            and toggle_body.index("ast_cache.invalidate()") < refresh_pos
            and toggle_body.index("reader_rendered = false") < refresh_pos
            and refresh_pos < notice_pos
        ):
            errors.append(
                "Rule 98: toggle_secret_shield() must flip mask_secrets and invalidate all tabs before refresh_reader_and_status(), and call set_status_notice() after"
            )

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_body = _extract_rust_fn_body(pal_src, "unsafe fn execute_linux_command(")
    if (
        exec_body is None
        or "C::ToggleSecretShield => crate::linux::secret_shield_gtk::toggle_secret_shield(app)"
        not in exec_body
        or "C::CopyRedacted => crate::linux::secret_shield_gtk::copy_redacted_active_tab(app)"
        not in exec_body
    ):
        errors.append(
            "Rule 98: execute_linux_command() in src/linux/palette_gtk.rs must dispatch C::ToggleSecretShield and C::CopyRedacted to secret_shield_gtk"
        )


def check_v084_linux_settings_persistence_guard(errors: list[str]) -> None:
    """Rule 99: Linux GTK 3 settings.ini persistence (XDG/portable load, idempotent atomic save)."""
    required_files = [
        "src/linux/settings_io_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/session_io.rs",
        "src/linux/actions.rs",
        "src/linux/large_file_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/secret_shield_gtk.rs",
        "src/linux/spellcheck_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 99: missing {rel}")
            return
        sources[rel] = _strip_rust_comments(p.read_text(encoding="utf-8"))

    sess_body = _extract_rust_fn_body(
        sources["src/linux/session_io.rs"], "pub(crate) fn is_portable_mode("
    )
    if sess_body is None or "PORTABLE_MODE" not in sess_body:
        errors.append(
            "Rule 99: src/linux/session_io.rs must expose is_portable_mode() reading PORTABLE_MODE"
        )

    set_src = sources["src/linux/settings_io_gtk.rs"]
    for sig, must_list in [
        (
            "pub(crate) fn resolve_settings_file_path(",
            ["notezero.portable", "portable.txt", "settings.ini"],
        ),
        (
            "pub(crate) fn load_startup_settings(",
            ["benchmark_exit", "linux_default_settings()"],
        ),
        (
            "pub(crate) fn load_settings_from_path(",
            ["Settings::parse_ini(", "linux_default_settings()"],
        ),
        (
            "pub(crate) fn resolve_launch_prefs(",
            ["ThemeMode::System", "theme_overridden"],
        ),
        (
            "pub(crate) fn save_settings_to_path(",
            ["settings.to_ini()", "atomic_write_file("],
        ),
        (
            "pub(crate) fn build_updated_settings(",
            [
                "!snap.theme_overridden",
                "reader_mode",
                "zoom_percent",
                "word_wrap",
                "spellcheck_enabled",
                "mask_secrets",
            ],
        ),
        (
            "pub(crate) unsafe fn apply_user_mode(",
            ["app.mode = mode", "app.user_mode = mode", "app.apply_mode_to_all_tabs()", "persist_settings(app)"],
        ),
        (
            "pub(crate) unsafe fn apply_user_zoom(",
            ["app.zoom_pct = zoom_pct", "app.apply_theme()", "persist_settings(app)"],
        ),
    ]:
        body = _extract_rust_fn_body(set_src, sig)
        if body is None:
            errors.append(f"Rule 99: {sig!r} missing in src/linux/settings_io_gtk.rs")
        else:
            for must in must_list:
                if must not in body:
                    errors.append(
                        f"Rule 99: {sig!r} in src/linux/settings_io_gtk.rs must reference {must!r}"
                    )

    ps_body = _extract_rust_fn_body(set_src, "pub(crate) fn persist_settings(")
    ps_tokens = [
        "app.benchmark_exit",
        "app.user_mode",
        "build_updated_settings(",
        "next == app.settings",
        "save_settings_to_path(",
        "app.settings = next",
    ]
    if ps_body is None or any(tok not in ps_body for tok in ps_tokens):
        errors.append(
            "Rule 99: persist_settings() in src/linux/settings_io_gtk.rs must guard benchmark_exit, use app.user_mode, check idempotence, save atomically, and update app.settings"
        )
    elif not (
        ps_body.index("app.benchmark_exit")
        < ps_body.index("build_updated_settings(")
        < ps_body.index("next == app.settings")
        < ps_body.index("save_settings_to_path(")
        < ps_body.index("app.settings = next")
    ):
        errors.append(
            "Rule 99: persist_settings() must execute benchmark_exit -> build_updated_settings -> next == app.settings -> save_settings_to_path -> app.settings = next in order"
        )

    test_body = _extract_rust_fn_body(
        set_src, "fn linux_settings_persistence_roundtrip_and_guards("
    )
    if test_body is None or any(
        tok not in test_body
        for tok in [
            "resolve_settings_file_path(",
            "portable.txt",
            "load_settings_from_path(",
            "resolve_launch_prefs(",
            "ThemeMode::System",
            "build_updated_settings(",
            "save_settings_to_path(",
            "load_startup_settings(true)",
        ]
    ):
        errors.append(
            "Rule 99: unit test linux_settings_persistence_roundtrip_and_guards must cover path resolution, portable.txt, System theme preservation, roundtrip save/load, and benchmark guard"
        )

    mod_src = sources["src/linux/mod.rs"]
    app_struct = _extract_rust_fn_body(mod_src, "struct LinuxApp")
    run_body = _extract_rust_fn_body(mod_src, "pub fn run(")
    if (
        app_struct is None
        or "settings: notezero::core::settings::Settings" not in app_struct
        or "theme_overridden: bool" not in app_struct
        or "user_mode: ReaderMode" not in app_struct
    ):
        errors.append(
            "Rule 99: LinuxApp in src/linux/mod.rs must store settings, theme_overridden, and user_mode"
        )
    run_tokens = [
        "session_io::set_portable_mode(",
        "settings_io_gtk::load_startup_settings(",
        "settings_io_gtk::resolve_launch_prefs(",
        "settings_io_gtk::persist_settings(",
    ]
    if run_body is None or any(tok not in run_body for tok in run_tokens):
        errors.append(
            "Rule 99: run() in src/linux/mod.rs must set portable mode, load startup settings, resolve launch prefs, and persist settings on exit"
        )
    elif not (
        run_body.index("session_io::set_portable_mode(")
        < run_body.index("settings_io_gtk::load_startup_settings(")
        < run_body.index("settings_io_gtk::resolve_launch_prefs(")
        < run_body.index("settings_io_gtk::persist_settings(")
    ):
        errors.append(
            "Rule 99: run() must execute set_portable_mode -> load_startup_settings -> resolve_launch_prefs -> persist_settings in order"
        )

    act_src = sources["src/linux/actions.rs"]
    ct_body = _extract_rust_fn_body(act_src, "pub(crate) unsafe fn cycle_theme(")
    ww_body = _extract_rust_fn_body(act_src, "pub(crate) unsafe fn toggle_word_wrap(")
    kp_body = _extract_rust_fn_body(act_src, "pub(crate) unsafe extern \"C\" fn on_key_press(")
    tm_body = _extract_rust_fn_body(act_src, "pub(crate) unsafe extern \"C\" fn on_toggle_mode(")
    if (
        ct_body is None
        or "app.theme_overridden = false" not in ct_body
        or "app.apply_theme()" not in ct_body
        or "settings_io_gtk::persist_settings(" not in ct_body
        or not (
            ct_body.index("app.theme_overridden = false")
            < ct_body.index("app.apply_theme()")
            < ct_body.index("settings_io_gtk::persist_settings(")
        )
    ):
        errors.append(
            "Rule 99: cycle_theme() in src/linux/actions.rs must clear app.theme_overridden BEFORE app.apply_theme() and persist_settings()"
        )
    if ww_body is None or "settings_io_gtk::persist_settings(" not in ww_body:
        errors.append(
            "Rule 99: toggle_word_wrap() in src/linux/actions.rs must call settings_io_gtk::persist_settings()"
        )
    if (
        kp_body is None
        or "settings_io_gtk::apply_user_mode(" not in kp_body
        or "settings_io_gtk::apply_user_zoom(" not in kp_body
    ):
        errors.append(
            "Rule 99: on_key_press() in src/linux/actions.rs must route user mode and zoom shortcuts through apply_user_mode/apply_user_zoom"
        )
    if tm_body is None or "settings_io_gtk::apply_user_mode(" not in tm_body:
        errors.append(
            "Rule 99: on_toggle_mode() in src/linux/actions.rs must call settings_io_gtk::apply_user_mode()"
        )

    pal_body = _extract_rust_fn_body(
        sources["src/linux/palette_gtk.rs"], "unsafe fn execute_linux_command("
    )
    if pal_body is None or "settings_io_gtk::apply_user_mode(" not in pal_body:
        errors.append(
            "Rule 99: execute_linux_command() in src/linux/palette_gtk.rs must route CycleViewMode through settings_io_gtk::apply_user_mode()"
        )

    lf_src = sources["src/linux/large_file_gtk.rs"]
    for sig in [
        "pub(crate) unsafe fn apply_theme_all_tabs(",
        "pub(crate) unsafe fn apply_mode_all_tabs(",
    ]:
        body = _extract_rust_fn_body(lf_src, sig)
        if body is None or "persist_settings(" in body:
            errors.append(
                f"Rule 99: low-level {sig!r} in src/linux/large_file_gtk.rs must NOT call persist_settings() directly (prevents programmatic clobber)"
            )

    for rel, sig in [
        ("src/linux/secret_shield_gtk.rs", "pub(crate) unsafe fn toggle_secret_shield("),
        ("src/linux/spellcheck_gtk.rs", "pub(crate) unsafe fn toggle_spellcheck_active("),
    ]:
        body = _extract_rust_fn_body(sources[rel], sig)
        if body is None or "settings_io_gtk::persist_settings(" not in body:
            errors.append(
                f"Rule 99: {sig!r} in {rel} must call settings_io_gtk::persist_settings()"
            )


def check_v084_linux_sync_scroll_parity_guard(errors: list[str]) -> None:
    """Rule 100: Linux GTK 3 bidirectional split-view sync scroll parity + settings.ini persistence."""
    required_files = [
        "src/linux/sync_scroll_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/settings_io_gtk.rs",
        "src/linux/palette_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 100: missing {rel}")
            return
        sources[rel] = _strip_rust_comments(p.read_text(encoding="utf-8"))

    ss_src = sources["src/linux/sync_scroll_gtk.rs"]
    for sig, must_list in [
        (
            "pub(crate) fn compute_synced_scroll_value(",
            ["sync_from_editor(", "sync_from_reader("],
        ),
        (
            "pub(crate) unsafe fn connect_tab_sync_scroll(",
            ["gtk_scrolled_window_get_vadjustment", '"value-changed"', "on_src_vadj_changed", "on_rdr_vadj_changed"],
        ),
        (
            "unsafe fn handle_vadj_changed(",
            [
                "is_sync_scroll_suppressed()",
                "is_change_suppressed()",
                "sync_scroll_enabled",
                "compute_synced_scroll_value(",
                "SyncScrollReentrancyGuard::enter()",
                "gtk_adjustment_set_value",
            ],
        ),
        (
            "pub(crate) unsafe fn toggle_sync_scroll(",
            [
                "sync_scroll_enabled",
                "sync_scroll_guard.reset()",
                "align_active_tab_now(",
                "settings_io_gtk::persist_settings(",
            ],
        ),
        (
            "fn linux_sync_scroll_math_reentrancy_and_guards(",
            [
                "compute_synced_scroll_value(",
                "SyncScrollGuard::new()",
                "SyncScrollReentrancyGuard::enter()",
                "is_sync_scroll_suppressed()",
                "catch_unwind",
            ],
        ),
    ]:
        body = _extract_rust_fn_body(ss_src, sig)
        if body is None:
            errors.append(f"Rule 100: {sig!r} missing in src/linux/sync_scroll_gtk.rs")
        else:
            for must in must_list:
                if must not in body:
                    errors.append(
                        f"Rule 100: {sig!r} in src/linux/sync_scroll_gtk.rs must reference {must!r}"
                    )
    if "struct SyncScrollReentrancyGuard" not in ss_src or "pub(crate) fn is_sync_scroll_suppressed(" not in ss_src:
        errors.append(
            "Rule 100: src/linux/sync_scroll_gtk.rs must define RAII SyncScrollReentrancyGuard and is_sync_scroll_suppressed()"
        )

    mod_src = sources["src/linux/mod.rs"]
    if "mod sync_scroll_gtk;" not in mod_src:
        errors.append("Rule 100: src/linux/mod.rs must declare `mod sync_scroll_gtk;`")
    tab_struct = _extract_rust_fn_body(mod_src, "struct LinuxTab")
    if (
        tab_struct is None
        or "src_scroll: GtkWidget" not in tab_struct
        or "SyncScrollGuard" not in tab_struct
    ):
        errors.append(
            "Rule 100: LinuxTab in src/linux/mod.rs must store src_scroll and SyncScrollGuard"
        )
    app_struct = _extract_rust_fn_body(mod_src, "struct LinuxApp")
    if app_struct is None or "sync_scroll_enabled: bool" not in app_struct:
        errors.append("Rule 100: LinuxApp in src/linux/mod.rs must store sync_scroll_enabled: bool")
    add_tab_body = _extract_rust_fn_body(mod_src, "unsafe fn add_tab_with_stats(")
    if add_tab_body is None or "sync_scroll_gtk::connect_tab_sync_scroll(" not in add_tab_body:
        errors.append(
            "Rule 100: add_tab_with_stats() in src/linux/mod.rs must call sync_scroll_gtk::connect_tab_sync_scroll()"
        )
    for fn_sig in [
        "unsafe extern \"C\" fn on_buffer_changed(",
        "unsafe extern \"C\" fn on_switch_page(",
    ]:
        fn_body = _extract_rust_fn_body(mod_src, fn_sig)
        if fn_body is None or "sync_scroll_guard.reset()" not in fn_body:
            errors.append(
                f"Rule 100: {fn_sig!r} in src/linux/mod.rs must reset sync_scroll_guard"
            )
    run_body = _extract_rust_fn_body(mod_src, "pub fn run(")
    if run_body is None or "sync_scroll_enabled: prefs.sync_scroll" not in run_body:
        errors.append(
            "Rule 100: run() in src/linux/mod.rs must initialize sync_scroll_enabled from prefs.sync_scroll"
        )

    set_src = sources["src/linux/settings_io_gtk.rs"]
    for sig in [
        "pub(crate) fn resolve_launch_prefs(",
        "pub(crate) fn build_updated_settings(",
        "pub(crate) fn persist_settings(",
    ]:
        body = _extract_rust_fn_body(set_src, sig)
        if body is None or "sync_scroll" not in body:
            errors.append(
                f"Rule 100: {sig!r} in src/linux/settings_io_gtk.rs must wire sync_scroll"
            )

    pal_src = sources["src/linux/palette_gtk.rs"]
    pal_body = _extract_rust_fn_body(pal_src, "unsafe fn execute_linux_command(")
    if (
        "ToggleSyncScroll" not in pal_src
        or pal_body is None
        or "sync_scroll_gtk::toggle_sync_scroll(" not in pal_body
    ):
        errors.append(
            "Rule 100: src/linux/palette_gtk.rs must expose and dispatch ToggleSyncScroll to sync_scroll_gtk::toggle_sync_scroll()"
        )


def check_v084_linux_recent_files_parity_guard(errors: list[str]) -> None:
    """Rule 101: Linux GTK 3 Recent Files MRU tracking, settings.ini persistence & Command Palette parity."""
    required_files = [
        "src/linux/recent_files_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/settings_io_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 101: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    rf_src = sources["src/linux/recent_files_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn format_recent_label(",
            ["sanitize_recent_path(", "Recent:"],
        ),
        (
            "pub(crate) fn filter_palette_actions(",
            [
                "score_linux_palette_command(",
                "LinuxPaletteAction::Command",
                "LinuxPaletteAction::OpenRecent",
                "compact_sort_by",
            ],
        ),
        (
            "fn persist_recent_files(",
            ["app.benchmark_exit", "settings_io_gtk::save_settings_to_path("],
        ),
        (
            "pub(crate) fn record_recent_file(",
            ["resolve_recent_path(", "add_recent", "persist_recent_files"],
        ),
        (
            "pub(crate) unsafe fn record_active_tab_recent(",
            ["record_recent_file"],
        ),
        (
            "fn remove_recent_from_settings(",
            ["sanitize_recent_path(", "retain("],
        ),
        (
            "pub(crate) fn remove_recent_file(",
            ["remove_recent_from_settings", "persist_recent_files"],
        ),
        (
            "pub(crate) unsafe fn clear_recent_files(",
            ["recent_files.clear()", "persist_recent_files"],
        ),
        (
            "pub(crate) unsafe fn open_recent_file(",
            [
                "std::fs::metadata(",
                "ErrorKind::NotFound",
                "remove_recent_file(",
                "app.open_path(",
            ],
        ),
    ]:
        body = _extract_rust_fn_body(rf_src, sig)
        if body is None:
            errors.append(f"Rule 101: {sig!r} missing in src/linux/recent_files_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 101: {sig!r} in src/linux/recent_files_gtk.rs must reference {must!r}"
                    )

    if "eq_ignore_ascii_case" in (_extract_rust_fn_body(rf_src, "fn remove_recent_from_settings(") or ""):
        errors.append(
            "Rule 101: remove_recent_from_settings() must compare Linux paths case-sensitively (no eq_ignore_ascii_case)"
        )
    if "#[test]\n    fn linux_recent_files_mru_and_palette_filter(" not in rf_src:
        errors.append(
            "Rule 101: src/linux/recent_files_gtk.rs must include #[test] fn linux_recent_files_mru_and_palette_filter()"
        )

    set_src = sources["src/linux/settings_io_gtk.rs"]
    if "pub(crate) fn save_settings_to_path(" not in set_src:
        errors.append("Rule 101: src/linux/settings_io_gtk.rs must expose save_settings_to_path()")

    mod_src = sources["src/linux/mod.rs"]
    if "mod recent_files_gtk;" not in mod_src:
        errors.append("Rule 101: src/linux/mod.rs must declare `mod recent_files_gtk;`")
    open_body = _extract_rust_fn_body(mod_src, "pub(crate) unsafe fn open_path(")
    if open_body is None or "recent_files_gtk::record_recent_file(" not in open_body:
        errors.append(
            "Rule 101: open_path() in src/linux/mod.rs must call recent_files_gtk::record_recent_file()"
        )
    save_body = _extract_rust_fn_body(mod_src, "unsafe fn save_active(")
    if save_body is None or "recent_files_gtk::record_active_tab_recent(" not in save_body:
        errors.append(
            "Rule 101: save_active() in src/linux/mod.rs must call recent_files_gtk::record_active_tab_recent()"
        )

    pal_src = sources["src/linux/palette_gtk.rs"]
    pal_exec = _extract_rust_fn_body(pal_src, "unsafe fn execute_linux_command(")
    if (
        "C::ClearRecentFiles =>" not in pal_src
        or pal_exec is None
        or "C::ClearRecentFiles => crate::linux::recent_files_gtk::clear_recent_files(app)" not in pal_exec
    ):
        errors.append(
            "Rule 101: src/linux/palette_gtk.rs must register ClearRecentFiles in LINUX_PALETTE_COMMANDS and dispatch it to recent_files_gtk::clear_recent_files(app)"
        )
    pal_pop = _extract_rust_fn_body(pal_src, "unsafe fn populate_palette(")
    if pal_pop is None or "recent_files_gtk::filter_palette_actions(" not in pal_pop:
        errors.append(
            "Rule 101: populate_palette() in src/linux/palette_gtk.rs must use recent_files_gtk::filter_palette_actions()"
        )
    pal_run = _extract_rust_fn_body(pal_src, "unsafe fn run_action_and_close(")
    if (
        pal_run is None
        or "LinuxPaletteAction::OpenRecent(" not in pal_run
        or "recent_files_gtk::open_recent_file(" not in pal_run
    ):
        errors.append(
            "Rule 101: run_action_and_close() in src/linux/palette_gtk.rs must match LinuxPaletteAction::OpenRecent and call recent_files_gtk::open_recent_file()"
        )


def check_v084_linux_reader_search_parity_guard(errors: list[str]) -> None:
    """Rule 102: Linux GTK 3 In-Reader Find & Highlight parity via core::reader_search + design tokens."""
    required_files = [
        "src/linux/reader_search_gtk.rs",
        "src/linux/find_bar.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 102: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    rs_src = sources["src/linux/reader_search_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn compute_reader_match_char_spans(",
            ["find_all_mode(", "MAX_READER_HIGHLIGHTS", "byte_to_char("],
        ),
        (
            "pub(crate) fn count_structured_reader_matches(",
            ["notezero::core::reader_search::find_in_document("],
        ),
        (
            "pub(crate) fn reader_find_tag_names(",
            ["ThemeMode::Dark", "ThemeMode::Light", "ThemeMode::Paper"],
        ),
        (
            "pub(crate) unsafe fn clear_reader_find_highlights(",
            ["gtk_text_tag_table_lookup", "gtk_text_buffer_remove_tag_by_name"],
        ),
        (
            "pub(crate) unsafe fn find_in_reader_active(",
            [
                "compute_reader_match_char_spans(",
                "select_match_index(",
                "apply_reader_find_highlights(",
                "gtk_text_view_scroll_to_iter",
            ],
        ),
        (
            "pub(crate) unsafe fn sync_reader_highlights_for_split(",
            ["compute_reader_match_char_spans(", "apply_reader_find_highlights("],
        ),
    ]:
        body = _extract_rust_fn_body(rs_src, sig)
        if body is None:
            errors.append(f"Rule 102: {sig!r} missing in src/linux/reader_search_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 102: {sig!r} in src/linux/reader_search_gtk.rs must reference {must!r}"
                    )

    if "find_highlight_bg.to_css_hex()" not in rs_src or "accent.to_css_hex()" not in rs_src:
        errors.append(
            "Rule 102: src/linux/reader_search_gtk.rs must style Reader find tags from design_tokens (find_highlight_bg + accent)"
        )
    if "#[test]\n    fn linux_reader_search_spans_tags_and_doc_parity(" not in rs_src:
        errors.append(
            "Rule 102: src/linux/reader_search_gtk.rs must include #[test] fn linux_reader_search_spans_tags_and_doc_parity()"
        )

    fb_src = sources["src/linux/find_bar.rs"]
    find_body = _extract_rust_fn_body(fb_src, "pub(crate) unsafe fn find_in_active(")
    if (
        find_body is None
        or "ReaderMode::Reader" not in find_body
        or "reader_search_gtk::find_in_reader_active(" not in find_body
        or "reader_search_gtk::sync_reader_highlights_for_split(" not in find_body
    ):
        errors.append(
            "Rule 102: find_in_active() in src/linux/find_bar.rs must dispatch ReaderMode::Reader to find_in_reader_active() and sync Split highlights"
        )
    toggle_body = _extract_rust_fn_body(fb_src, 'pub(crate) unsafe extern "C" fn on_toggle_find(')
    if toggle_body is None or "reader_search_gtk::clear_reader_find_highlights(" not in toggle_body:
        errors.append(
            "Rule 102: on_toggle_find() in src/linux/find_bar.rs must clear Reader find highlights on hide"
        )
    crit_body = _extract_rust_fn_body(
        fb_src, 'pub(crate) unsafe extern "C" fn on_find_criteria_changed('
    )
    if crit_body is None or "reader_search_gtk::clear_reader_find_highlights(" not in crit_body:
        errors.append(
            "Rule 102: on_find_criteria_changed() in src/linux/find_bar.rs must clear stale Reader find highlights"
        )

    mod_src = sources["src/linux/mod.rs"]
    if "mod reader_search_gtk;" not in mod_src:
        errors.append("Rule 102: src/linux/mod.rs must declare `mod reader_search_gtk;`")
    switch_body = _extract_rust_fn_body(mod_src, 'unsafe extern "C" fn on_switch_page(')
    if switch_body is None or "reader_search_gtk::clear_reader_find_highlights(" not in switch_body:
        errors.append(
            "Rule 102: on_switch_page() in src/linux/mod.rs must clear stale Reader find highlights"
        )


def check_v084_linux_search_badge_parity_guard(errors: list[str]) -> None:
    """Rule 103: Linux GTK 3 Find bar must expose a live Match Count badge backed by core::search_badge."""
    required = [
        "src/linux/search_badge_gtk.rs",
        "src/linux/find_bar.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 103: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    sb_src = sources["src/linux/search_badge_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn compute_live_find_badge(",
            [
                "match_summary_capped(",
                "format_match_badge(",
                "MAX_LIVE_MATCH_BADGE",
                "Invalid regex",
            ],
        ),
        (
            "pub(crate) unsafe fn clear_find_badge(",
            ["match_badge", "gtk_label_set_text"],
        ),
        (
            "pub(crate) unsafe fn refresh_find_badge_for_tab(",
            [
                "compute_live_find_badge(",
                "ReaderMode::Reader",
                "gtk_label_set_text",
            ],
        ),
    ]:
        body = _extract_rust_fn_body(sb_src, sig)
        if body is None:
            errors.append(f"Rule 103: {sig!r} missing in src/linux/search_badge_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 103: {sig!r} in src/linux/search_badge_gtk.rs must reference {must!r}"
                    )

    if "#[test]\n    fn linux_search_badge_live_counts_caps_and_regex(" not in sb_src:
        errors.append(
            "Rule 103: src/linux/search_badge_gtk.rs must include #[test] fn linux_search_badge_live_counts_caps_and_regex()"
        )

    fb_src = sources["src/linux/find_bar.rs"]
    if "pub(crate) match_badge: GtkWidget" not in fb_src:
        errors.append("Rule 103: FindBarWidgets in src/linux/find_bar.rs must include match_badge")
    build_body = _extract_rust_fn_body(fb_src, "pub(crate) unsafe fn build_find_bar(")
    if build_body is None or 'set_accessible_name(match_badge, "Match Count")' not in build_body:
        errors.append(
            'Rule 103: build_find_bar() in src/linux/find_bar.rs must set accessible name "Match Count" on match_badge'
        )
    for fn_sig in [
        "pub(crate) unsafe fn find_in_active(",
        'pub(crate) unsafe extern "C" fn on_toggle_find(',
        'pub(crate) unsafe extern "C" fn on_find_criteria_changed(',
    ]:
        body = _extract_rust_fn_body(fb_src, fn_sig)
        if body is None or "search_badge_gtk::refresh_find_badge(" not in body:
            errors.append(
                f"Rule 103: {fn_sig!r} in src/linux/find_bar.rs must refresh the live Find match badge"
            )

    mod_src = sources["src/linux/mod.rs"]
    if "mod search_badge_gtk;" not in mod_src:
        errors.append("Rule 103: src/linux/mod.rs must declare `mod search_badge_gtk;`")
    switch_body = _extract_rust_fn_body(mod_src, 'unsafe extern "C" fn on_switch_page(')
    if switch_body is None or "search_badge_gtk::refresh_find_badge_for_tab(" not in switch_body:
        errors.append(
            "Rule 103: on_switch_page() in src/linux/mod.rs must refresh the live Find match badge"
        )


def check_v084_linux_inline_diff_parity_guard(errors: list[str]) -> None:
    """Rule 104: Linux GTK 3 Reader must render Delta-style sub-line inline diff spans backed by core::inline_diff."""
    required = [
        "src/linux/inline_diff_gtk.rs",
        "src/linux/reader_tags.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 104: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    id_src = sources["src/linux/inline_diff_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn compute_diff_inline_spans(",
            ["pair_hunk_lines(", "DiffLineKind::Removed", "DiffLineKind::Added"],
        ),
        (
            "pub(crate) fn build_diff_line_segments(",
            ["diff_add_em", "diff_del_em", "diff_add", "diff_del"],
        ),
        (
            "pub(crate) unsafe fn ensure_inline_diff_tags(",
            ["diff_add_em", "diff_del_em", "pill_ok_bg", "pill_err_bg"],
        ),
    ]:
        body = _extract_rust_fn_body(id_src, sig)
        if body is None:
            errors.append(f"Rule 104: {sig!r} missing in src/linux/inline_diff_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 104: {sig!r} in src/linux/inline_diff_gtk.rs must reference {must!r}"
                    )

    if "#[test]\n    fn linux_inline_diff_hunk_pairing_and_styled_segments(" not in id_src:
        errors.append(
            "Rule 104: src/linux/inline_diff_gtk.rs must include #[test] fn linux_inline_diff_hunk_pairing_and_styled_segments()"
        )

    rt_src = sources["src/linux/reader_tags.rs"]
    ensure_body = _extract_rust_fn_body(rt_src, "pub(crate) unsafe fn ensure_reader_tags(")
    if ensure_body is None or "inline_diff_gtk::ensure_inline_diff_tags(" not in ensure_body:
        errors.append(
            "Rule 104: ensure_reader_tags() in src/linux/reader_tags.rs must register inline diff emphasis tags"
        )
    push_body = _extract_rust_fn_body(rt_src, "fn push_blocks(")
    if push_body is None or "inline_diff_gtk::compute_diff_inline_spans(" not in push_body:
        errors.append(
            "Rule 104: push_blocks() in src/linux/reader_tags.rs must compute inline diff spans via inline_diff_gtk"
        )
    if push_body is None or "inline_diff_gtk::build_diff_line_segments(" not in push_body:
        errors.append(
            "Rule 104: push_blocks() in src/linux/reader_tags.rs must render DiffLine via inline_diff_gtk::build_diff_line_segments"
        )

    mod_src = sources["src/linux/mod.rs"]
    if "mod inline_diff_gtk;" not in mod_src:
        errors.append("Rule 104: src/linux/mod.rs must declare `mod inline_diff_gtk;`")


def check_v084_linux_json_fmt_parity_guard(errors: list[str]) -> None:
    """Rule 105: Linux GTK 3 must expose JSON Pretty-Print, Minify, and Validate backed by core::json_fmt."""
    required = [
        "src/linux/json_fmt_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/actions.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 105: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    jf_src = sources["src/linux/json_fmt_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn format_or_validate_json(",
            ["parse_and_format_json(", "strip_jsonc(", "minify_validated_json("],
        ),
        (
            "pub(crate) fn minify_validated_json(",
            ["in_str", "b'\\\\'"],
        ),
        (
            "pub(crate) unsafe fn run_json_action_active(",
            ["reject_if_read_only(", "format_or_validate_json(", "record_undo_transition("],
        ),
    ]:
        body = _extract_rust_fn_body(jf_src, sig)
        if body is None:
            errors.append(f"Rule 105: {sig!r} missing in src/linux/json_fmt_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 105: {sig!r} in src/linux/json_fmt_gtk.rs must reference {must!r}"
                    )

    if "#[test]\n    fn linux_json_fmt_pretty_minify_validate_and_diagnostics(" not in jf_src:
        errors.append(
            "Rule 105: src/linux/json_fmt_gtk.rs must include #[test] fn linux_json_fmt_pretty_minify_validate_and_diagnostics()"
        )

    pal_src = sources["src/linux/palette_gtk.rs"]
    for token in ["MinifyJson", "ValidateJson", "json_fmt_gtk::run_json_action_active("]:
        if token not in pal_src:
            errors.append(f"Rule 105: src/linux/palette_gtk.rs must reference {token!r}")

    act_src = sources["src/linux/actions.rs"]
    if "json_fmt_gtk::run_json_action_active(" not in act_src:
        errors.append(
            "Rule 105: src/linux/actions.rs must bind Ctrl+Shift+J to json_fmt_gtk::run_json_action_active"
        )

    mod_src = sources["src/linux/mod.rs"]
    if "mod json_fmt_gtk;" not in mod_src:
        errors.append("Rule 105: src/linux/mod.rs must declare `mod json_fmt_gtk;`")


def check_v084_linux_agent_tools_parity_guard(errors: list[str]) -> None:
    """Rule 106: Linux GTK 3 must expose Clean AI Output (Ctrl+Shift+K) and Paste Clean (Ctrl+Shift+V) backed by core::agent_tools."""
    required = [
        "src/linux/agent_tools_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/actions.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 106: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    at_src = sources["src/linux/agent_tools_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn clean_text_for_agent(",
            ["clean_llm_paste(", "clean_ai_output("],
        ),
        (
            "pub(crate) fn format_clean_ai_notice(",
            ["removed_zero_width", "stripped_trailing_ws", "removed_preamble"],
        ),
        (
            "pub(crate) unsafe fn clean_ai_output_active(",
            ["reject_if_read_only(", "clean_text_for_agent(", "record_undo_transition(", "MacroStep::CleanAi"],
        ),
        (
            "pub(crate) unsafe fn paste_clean_active(",
            ["reject_if_read_only(", "clean_text_for_agent(", "record_undo_transition("],
        ),
    ]:
        body = _extract_rust_fn_body(at_src, sig)
        if body is None:
            errors.append(f"Rule 106: {sig!r} missing in src/linux/agent_tools_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 106: {sig!r} in src/linux/agent_tools_gtk.rs must reference {must!r}"
                    )

    if "#[test]\n    fn linux_agent_tools_clean_ai_and_paste_clean_parity(" not in at_src:
        errors.append(
            "Rule 106: src/linux/agent_tools_gtk.rs must include #[test] fn linux_agent_tools_clean_ai_and_paste_clean_parity()"
        )

    pal_src = sources["src/linux/palette_gtk.rs"]
    for token in [
        "CleanAiOutput",
        "PasteClean",
        "agent_tools_gtk::clean_ai_output_active(",
        "agent_tools_gtk::paste_clean_active(",
    ]:
        if token not in pal_src:
            errors.append(f"Rule 106: src/linux/palette_gtk.rs must reference {token!r}")

    act_src = sources["src/linux/actions.rs"]
    for token in [
        "agent_tools_gtk::clean_ai_output_active(",
        "agent_tools_gtk::paste_clean_active(",
    ]:
        if token not in act_src:
            errors.append(f"Rule 106: src/linux/actions.rs must reference {token!r}")

    mod_src = sources["src/linux/mod.rs"]
    if "mod agent_tools_gtk;" not in mod_src:
        errors.append("Rule 106: src/linux/mod.rs must declare `mod agent_tools_gtk;`")


def check_v084_linux_workflow_ops_parity_guard(errors: list[str]) -> None:
    """Rule 107: Linux GTK 3 must expose Insert Time/Date (F5), Save All Tabs (Ctrl+Alt+S), and Fold All Regions (Ctrl+Alt+0)."""
    required = [
        "src/linux/workflow_ops_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/actions.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 107: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    wf_src = sources["src/linux/workflow_ops_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn format_timestamp_parts(",
            ["{hour:02}:{min:02} {month:02}/{day:02}/{year:04}"],
        ),
        (
            "pub(crate) fn format_save_all_notice(",
            ["All tabs already saved", "untitled skipped"],
        ),
        (
            "pub(crate) unsafe fn insert_time_date_active(",
            ["reject_if_read_only(", "reconcile_linux_edit(", "record_undo_transition("],
        ),
        (
            "pub(crate) unsafe fn save_all_tabs(",
            [
                "encode_bytes(",
                "is_onenote_extension(",
                "atomic_write_file(",
                "FileStamp::read_from_path(",
                "format_save_all_notice(",
            ],
        ),
        (
            "pub(crate) unsafe fn fold_all_active(",
            ["tab_fold_regions(", "fold.fold_all(", "reload_projected_buffer("],
        ),
    ]:
        body = _extract_rust_fn_body(wf_src, sig)
        if body is None:
            errors.append(f"Rule 107: {sig!r} missing in src/linux/workflow_ops_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 107: {sig!r} in src/linux/workflow_ops_gtk.rs must reference {must!r}"
                    )

    if "#[test]\n    fn linux_workflow_ops_timestamp_save_all_and_fold_all_parity(" not in wf_src:
        errors.append(
            "Rule 107: src/linux/workflow_ops_gtk.rs must include #[test] fn linux_workflow_ops_timestamp_save_all_and_fold_all_parity()"
        )

    pal_src = sources["src/linux/palette_gtk.rs"]
    for token in [
        "InsertTimeDate",
        "SaveAll",
        "FoldAll",
        "workflow_ops_gtk::insert_time_date_active(",
        "workflow_ops_gtk::save_all_tabs(",
        "workflow_ops_gtk::fold_all_active(",
    ]:
        if token not in pal_src:
            errors.append(f"Rule 107: src/linux/palette_gtk.rs must reference {token!r}")

    act_src = sources["src/linux/actions.rs"]
    for token in [
        "GDK_KEY_F5",
        "workflow_ops_gtk::insert_time_date_active(",
        "workflow_ops_gtk::save_all_tabs(",
        "workflow_ops_gtk::fold_all_active(",
    ]:
        if token not in act_src:
            errors.append(f"Rule 107: src/linux/actions.rs must reference {token!r}")

    mod_src = sources["src/linux/mod.rs"]
    if "mod workflow_ops_gtk;" not in mod_src:
        errors.append("Rule 107: src/linux/mod.rs must declare `mod workflow_ops_gtk;`")


def check_v084_linux_bookmark_ops_parity_guard(errors: list[str]) -> None:
    """Rule 108: Linux GTK 3 must expose Notepad++ Bookmark Bulk Operations (Invert, Copy, Cut, Delete Bookmarked, Delete Unbookmarked) via core::bookmarks."""
    required = [
        "src/linux/bookmark_ops_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 108: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    bm_src = sources["src/linux/bookmark_ops_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn apply_bookmark_bulk_op(",
            [
                "bookmarks.invert(",
                "copy_bookmarked_lines(",
                "cut_bookmarked_lines(",
                "delete_bookmarked_lines(",
                "delete_unbookmarked_lines(",
            ],
        ),
        (
            "pub(crate) unsafe fn run_bookmark_op_active(",
            [
                "reject_if_read_only(",
                "tab_full_text(",
                "apply_bookmark_bulk_op(",
                "copy_to_gtk_clipboard(",
                "record_undo_transition(",
                "reload_projected_buffer(",
            ],
        ),
    ]:
        body = _extract_rust_fn_body(bm_src, sig)
        if body is None:
            errors.append(f"Rule 108: {sig!r} missing in src/linux/bookmark_ops_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 108: {sig!r} in src/linux/bookmark_ops_gtk.rs must reference {must!r}"
                    )

    if "#[test]\n    fn linux_bookmark_bulk_ops_invert_copy_cut_and_delete_parity(" not in bm_src:
        errors.append(
            "Rule 108: src/linux/bookmark_ops_gtk.rs must include #[test] fn linux_bookmark_bulk_ops_invert_copy_cut_and_delete_parity()"
        )

    pal_src = sources["src/linux/palette_gtk.rs"]
    for token in [
        "InvertBookmarks",
        "CopyBookmarkedLines",
        "CutBookmarkedLines",
        "DeleteBookmarkedLines",
        "DeleteUnbookmarkedLines",
        "bookmark_ops_gtk::run_bookmark_op_active(",
    ]:
        if token not in pal_src:
            errors.append(f"Rule 108: src/linux/palette_gtk.rs must reference {token!r}")

    mod_src = sources["src/linux/mod.rs"]
    if "mod bookmark_ops_gtk;" not in mod_src:
        errors.append("Rule 108: src/linux/mod.rs must declare `mod bookmark_ops_gtk;`")


def check_v084_linux_table_text_parity_guard(errors: list[str]) -> None:
    """Rule 109: Linux GTK 3 must expose Typora Markdown Table ops (Insert, Format, Cycle Align, Add Row, Add Col), Sort Descending, and Case Transforms in Command Palette."""
    required = [
        "src/linux/table_ops_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 109: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    tbl_src = sources["src/linux/table_ops_gtk.rs"]
    for sig, must_contain in [
        (
            "pub(crate) fn plan_markdown_table_op(",
            [
                "insert_markdown_table(",
                "format_markdown_table(",
                "table_cycle_col_align(",
                "table_add_row_below(",
                "table_add_col_right(",
            ],
        ),
        (
            "pub(crate) unsafe fn run_table_op_active(",
            [
                "reject_if_read_only(",
                "plan_markdown_table_op(",
                "record_undo_transition(",
                "refresh_find_badge_for_tab(",
            ],
        ),
    ]:
        body = _extract_rust_fn_body(tbl_src, sig)
        if body is None:
            errors.append(f"Rule 109: {sig!r} missing in src/linux/table_ops_gtk.rs")
        else:
            for must in must_contain:
                if must not in body:
                    errors.append(
                        f"Rule 109: {sig!r} in src/linux/table_ops_gtk.rs must reference {must!r}"
                    )

    if "#[test]\n    fn linux_table_ops_insert_format_align_add_row_and_col_parity(" not in tbl_src:
        errors.append(
            "Rule 109: src/linux/table_ops_gtk.rs must include #[test] fn linux_table_ops_insert_format_align_add_row_and_col_parity()"
        )

    pal_src = sources["src/linux/palette_gtk.rs"]
    for token in [
        "SortLinesDesc",
        "MacroLineOp::SortDesc",
        "ConvertUppercase",
        "ConvertLowercase",
        "ConvertTitleCase",
        "text_ops_gtk::run_text_op_active(",
        "MdInsertTable",
        "MdFormatTable",
        "MdCycleTableAlign",
        "MdAddTableRow",
        "MdAddTableCol",
        "table_ops_gtk::run_table_op_active(",
    ]:
        if token not in pal_src:
            errors.append(f"Rule 109: src/linux/palette_gtk.rs must reference {token!r}")

    mod_src = sources["src/linux/mod.rs"]
    if "mod table_ops_gtk;" not in mod_src:
        errors.append("Rule 109: src/linux/mod.rs must declare `mod table_ops_gtk;`")


def check_v084_linux_zoom_format_palette_parity_guard(errors: list[str]) -> None:
    """Rule 110: Linux GTK 3 Command Palette must expose Zoom (In/Out/Reset), Line Ops (Duplicate/Move Up/Move Down), and Inline Markdown Formatting (Bold/Italic/Strikethrough/Inline Code) parity."""
    required = [
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_callbacks.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 110: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    pal_src = sources["src/linux/palette_gtk.rs"]
    for token in [
        "ZoomIn",
        "ZoomOut",
        "ZoomReset",
        "DuplicateLine",
        "MoveLinesUp",
        "MoveLinesDown",
        "MdBold",
        "MdItalic",
        "MdStrikethrough",
        "MdInlineCode",
        "settings_io_gtk::apply_user_zoom(",
        "step_zoom(",
        "LinuxTextOp::DuplicateLineOrSelection",
        "LinuxTextOp::MoveLinesUp",
        "LinuxTextOp::MoveLinesDown",
        "LinuxTextOp::MarkdownBold",
        "LinuxTextOp::MarkdownItalic",
        "LinuxTextOp::MarkdownStrikethrough",
        "LinuxTextOp::MarkdownInlineCode",
    ]:
        if token not in pal_src:
            errors.append(f"Rule 110: src/linux/palette_gtk.rs must reference {token!r}")

    tests_src = sources["src/linux/palette_gtk_tests.rs"]
    if "fn palette_rule_110_zoom_line_and_markdown_format_parity(" not in tests_src:
        errors.append(
            "Rule 110: src/linux/palette_gtk_tests.rs must include fn palette_rule_110_zoom_line_and_markdown_format_parity()"
        )


def check_v084_linux_core_palette_parity_guard(errors: list[str]) -> None:
    """Rule 111: Linux GTK 3 Command Palette must expose core File/Edit/Find/View/Multi-Cursor commands and extract execution dispatch into palette_gtk_exec.rs."""
    required = [
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
        "src/linux/multicursor_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 111: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = sources["src/linux/palette_gtk_exec.rs"]
    for token in [
        "OpenFile",
        "SaveFile",
        "CloseTab",
        "Undo",
        "Redo",
        "FindInTab",
        "ReplaceInTab",
        "SelectAllOccurrences",
        "ViewReaderMode",
        "ViewSplitMode",
        "ViewSourceMode",
    ]:
        if token not in pal_src:
            errors.append(f"Rule 111: src/linux/palette_gtk.rs must define {token!r}")
        if token not in exec_src:
            errors.append(f"Rule 111: src/linux/palette_gtk_exec.rs must dispatch {token!r}")

    for token in [
        "actions::open_find_bar(",
        "reader_interactive::undo_active_tab(",
        "reader_interactive::redo_active_tab(",
        "multicursor_gtk::select_all_occurrences_active(",
    ]:
        if token not in exec_src:
            errors.append(f"Rule 111: src/linux/palette_gtk_exec.rs must reference {token!r}")

    if "pub(crate) unsafe fn select_all_occurrences_active(" not in sources["src/linux/multicursor_gtk.rs"]:
        errors.append(
            "Rule 111: src/linux/multicursor_gtk.rs must expose pub(crate) unsafe fn select_all_occurrences_active()"
        )

    tests_src = sources["src/linux/palette_gtk_tests.rs"]
    if "fn palette_rule_111_core_file_edit_find_view_multicursor_parity(" not in tests_src:
        errors.append(
            "Rule 111: src/linux/palette_gtk_tests.rs must include fn palette_rule_111_core_file_edit_find_view_multicursor_parity()"
        )


def check_v084_linux_bracket_task_ops_parity_guard(errors: list[str]) -> None:
    """Rule 112: Linux GTK 3 must expose Notepad++ Jump/Select Matching Bracket (Ctrl+Shift+M / Ctrl+Shift+Alt+M) and Typora Toggle Markdown Task Checkbox (Ctrl+Shift+Enter) via shortcuts and Command Palette."""
    required = [
        "src/linux/bracket_task_gtk.rs",
        "src/linux/actions.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
        "src/linux/mod.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 112: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    bt_src = sources["src/linux/bracket_task_gtk.rs"]
    for token in [
        "find_matching_bracket",
        "toggle_task_line",
        "pub(crate) fn plan_bracket_jump(",
        "pub(crate) fn plan_task_checkbox_toggle(",
        "pub(crate) fn resolve_bracket_task_shortcut(",
        "pub(crate) unsafe fn jump_to_matching_bracket_active(",
        "pub(crate) unsafe fn select_to_matching_bracket_active(",
        "pub(crate) unsafe fn toggle_task_checkbox_active(",
        "pub(crate) unsafe fn handle_key_press(",
        "reject_if_read_only",
        "record_undo_transition",
        "fn linux_bracket_jump_select_and_task_checkbox_parity(",
    ]:
        if token not in bt_src:
            errors.append(f"Rule 112: src/linux/bracket_task_gtk.rs must define/use {token!r}")

    if "bracket_task_gtk::handle_key_press(" not in sources["src/linux/actions.rs"]:
        errors.append("Rule 112: src/linux/actions.rs must route shortcuts to bracket_task_gtk::handle_key_press()")
    if "mod bracket_task_gtk;" not in sources["src/linux/mod.rs"]:
        errors.append("Rule 112: src/linux/mod.rs must declare `mod bracket_task_gtk;`")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = sources["src/linux/palette_gtk_exec.rs"]
    for token in ["JumpToMatchingBracket", "SelectToMatchingBracket", "ToggleTaskCheckbox"]:
        if token not in pal_src:
            errors.append(f"Rule 112: src/linux/palette_gtk.rs must define {token!r}")
        if token not in exec_src:
            errors.append(f"Rule 112: src/linux/palette_gtk_exec.rs must dispatch {token!r}")

    if "fn palette_rule_112_bracket_and_task_checkbox_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 112: src/linux/palette_gtk_tests.rs must include fn palette_rule_112_bracket_and_task_checkbox_parity()"
        )


def check_v084_linux_disk_diff_html_theme_parity_guard(errors: list[str]) -> None:
    """Rule 113: Linux GTK 3 must expose Compare Active Tab Against Disk, Copy Rendered HTML (with Secret Shield), and direct Dark/Light/Paper theme commands in the Command Palette."""
    required = [
        "src/linux/disk_diff_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 113: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    dd_src = sources["src/linux/disk_diff_gtk.rs"]
    for token in [
        "diff_document",
        "compute_unified_diff",
        "export_html_with_palette",
        "parse_document_with_options",
        "pub(crate) fn build_disk_compare_result(",
        "pub(crate) fn build_rendered_html_clipboard(",
        "pub(crate) unsafe fn compare_active_tab_against_disk(",
        "pub(crate) unsafe fn copy_rendered_html_active_tab(",
        "pub(crate) unsafe fn set_theme_active(",
        "fn linux_disk_diff_and_rendered_html_parity(",
    ]:
        if token not in dd_src:
            errors.append(f"Rule 113: src/linux/disk_diff_gtk.rs must define/use {token!r}")

    if "mod disk_diff_gtk;" not in sources["src/linux/mod.rs"]:
        errors.append("Rule 113: src/linux/mod.rs must declare `mod disk_diff_gtk;`")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = sources["src/linux/palette_gtk_exec.rs"]
    for token in [
        "CompareAgainstDisk",
        "CopyRenderedHtml",
        "ThemeDark",
        "ThemeLight",
        "ThemePaper",
    ]:
        if token not in pal_src:
            errors.append(f"Rule 113: src/linux/palette_gtk.rs must define {token!r}")
        if token not in exec_src:
            errors.append(f"Rule 113: src/linux/palette_gtk_exec.rs must dispatch {token!r}")

    if "fn palette_rule_113_disk_diff_html_and_theme_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 113: src/linux/palette_gtk_tests.rs must include fn palette_rule_113_disk_diff_html_and_theme_parity()"
        )


def check_v084_linux_zero_prompt_session_exit_guard(errors: list[str]) -> None:
    """Rule 114 (Issue #187): Linux GTK 3 exit must honor zero_prompt_session=true for dirty tabs <= MAX_DRAFT_BYTES (Win32 parity) and expose a Command Palette toggle."""
    required = [
        "src/linux/settings_io_gtk.rs",
        "src/linux/actions.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 114: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    s_src = sources["src/linux/settings_io_gtk.rs"]
    for token in [
        "MAX_DRAFT_BYTES",
        "pub(crate) fn requires_unsaved_exit_prompt(",
        "pub(crate) fn tabs_requiring_exit_prompt(",
        "pub(crate) unsafe fn collect_exit_prompt_indices(",
        "pub(crate) unsafe fn toggle_zero_prompt_session(",
        "fn linux_zero_prompt_session_exit_parity(",
    ]:
        if token not in s_src:
            errors.append(f"Rule 114: src/linux/settings_io_gtk.rs must define/use {token!r}")

    a_src = sources["src/linux/actions.rs"]
    if "settings_io_gtk::collect_exit_prompt_indices(" not in a_src:
        errors.append(
            "Rule 114: src/linux/actions.rs on_delete_event must use settings_io_gtk::collect_exit_prompt_indices()"
        )

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = sources["src/linux/palette_gtk_exec.rs"]
    if "ToggleZeroPromptSession" not in pal_src:
        errors.append("Rule 114: src/linux/palette_gtk.rs must define 'ToggleZeroPromptSession'")
    if "ToggleZeroPromptSession" not in exec_src:
        errors.append("Rule 114: src/linux/palette_gtk_exec.rs must dispatch 'ToggleZeroPromptSession'")

    if "fn palette_rule_114_zero_prompt_session_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 114: src/linux/palette_gtk_tests.rs must include fn palette_rule_114_zero_prompt_session_parity()"
        )


def check_v084_linux_view_chrome_nav_parity_guard(errors: list[str]) -> None:
    """Rule 115: Linux GTK 3 must expose Toggle Line Numbers Gutter, Toggle Status Bar, Select All, Next/Previous Tab, and Open Containing Folder in the Command Palette with settings.ini persistence."""
    required = [
        "src/linux/view_chrome_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 115: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    vc_src = sources["src/linux/view_chrome_gtk.rs"]
    for token in [
        "pub(crate) fn resolve_containing_folder(",
        "pub(crate) unsafe fn apply_tab_gutter_visibility(",
        "pub(crate) unsafe fn apply_chrome_visibility(",
        "pub(crate) unsafe fn toggle_line_numbers_active(",
        "pub(crate) unsafe fn toggle_status_bar_active(",
        "pub(crate) unsafe fn select_all_active_tab(",
        "pub(crate) unsafe fn cycle_tab_palette(",
        "pub(crate) unsafe fn open_containing_folder_active(",
        "fn linux_view_chrome_and_containing_folder_parity(",
    ]:
        if token not in vc_src:
            errors.append(f"Rule 115: src/linux/view_chrome_gtk.rs must define/use {token!r}")

    mod_src = sources["src/linux/mod.rs"]
    for token in [
        "mod view_chrome_gtk;",
        "view_chrome_gtk::apply_tab_gutter_visibility(",
        "view_chrome_gtk::apply_chrome_visibility(",
    ]:
        if token not in mod_src:
            errors.append(f"Rule 115: src/linux/mod.rs must include {token!r}")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = sources["src/linux/palette_gtk_exec.rs"]
    for token in [
        "ToggleLineNumbers",
        "ToggleStatusBar",
        "SelectAll",
        "NextTab",
        "PrevTab",
        "OpenContainingFolder",
    ]:
        if f"{token}," not in pal_src or f"C::{token} =>" not in pal_src:
            errors.append(
                f"Rule 115: src/linux/palette_gtk.rs must define enum variant and command entry for {token!r}"
            )
        if f"C::{token} =>" not in exec_src:
            errors.append(
                f"Rule 115: src/linux/palette_gtk_exec.rs must dispatch `C::{token} =>`"
            )

    if "fn palette_rule_115_view_chrome_and_nav_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 115: src/linux/palette_gtk_tests.rs must include fn palette_rule_115_view_chrome_and_nav_parity()"
        )


def check_v084_linux_autosave_tail_window_parity_guard(errors: list[str]) -> None:
    """Rule 116: Linux GTK 3 must expose Toggle Auto-Save, Toggle Follow Tail, New Window, and Move Tab to New Window in the Command Palette with periodic auto-save and reload-driven Follow Tail."""
    required = [
        "src/linux/window_and_tail_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/watch_and_compare_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 116: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    wt_src = sources["src/linux/window_and_tail_gtk.rs"]
    for token in [
        "pub(crate) fn should_autosave_tab(",
        "pub(crate) fn build_new_window_args(",
        "pub(crate) unsafe fn toggle_auto_save_active(",
        "pub(crate) unsafe fn toggle_follow_tail_active(",
        "pub(crate) unsafe fn scroll_tab_to_bottom(",
        "pub(crate) unsafe fn on_tab_reloaded(",
        "pub(crate) unsafe fn on_periodic_tick(",
        "pub(crate) unsafe fn open_new_window(",
        "pub(crate) unsafe fn move_tab_to_new_window(",
        "fn linux_autosave_tail_window_parity(",
    ]:
        if token not in wt_src:
            errors.append(f"Rule 116: src/linux/window_and_tail_gtk.rs must define/use {token!r}")

    mod_src = sources["src/linux/mod.rs"]
    for token in ["mod window_and_tail_gtk;", "pub(crate) follow_tail: bool,"]:
        if token not in mod_src:
            errors.append(f"Rule 116: src/linux/mod.rs must include {token!r}")

    watch_src = sources["src/linux/watch_and_compare_gtk.rs"]
    for token in [
        "window_and_tail_gtk::on_tab_reloaded(",
        "window_and_tail_gtk::on_periodic_tick(",
    ]:
        if token not in watch_src:
            errors.append(
                f"Rule 116: src/linux/watch_and_compare_gtk.rs must invoke {token!r}"
            )

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = sources["src/linux/palette_gtk_exec.rs"]
    for token in [
        "ToggleAutoSave",
        "ToggleFollowTail",
        "NewWindow",
        "MoveTabNewWindow",
    ]:
        if f"    {token}," not in pal_src or f"C::{token} =>" not in pal_src:
            errors.append(
                f"Rule 116: src/linux/palette_gtk.rs must define enum variant and command entry for {token!r}"
            )
        if f"C::{token} =>" not in exec_src:
            errors.append(
                f"Rule 116: src/linux/palette_gtk_exec.rs must dispatch `C::{token} =>`"
            )

    if "fn palette_rule_116_autosave_tail_window_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 116: src/linux/palette_gtk_tests.rs must include fn palette_rule_116_autosave_tail_window_parity()"
        )


def check_v084_linux_encoding_eol_about_parity_guard(errors: list[str]) -> None:
    """Rule 117: Linux GTK 3 must expose direct Encoding setters (5), direct Line Ending setters (3), and Help: About NoteZero in the Command Palette."""
    required = [
        "src/linux/encoding_eol_about_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 117: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    eea_src = sources["src/linux/encoding_eol_about_gtk.rs"]
    for token in [
        "static ABOUT_ACTIVE: AtomicBool",
        "pub(crate) fn apply_encoding_change(",
        "pub(crate) fn apply_line_ending_change(",
        "pub(crate) fn format_about_body(",
        "pub(crate) unsafe fn set_encoding_active(",
        "pub(crate) unsafe fn set_line_ending_active(",
        "pub(crate) unsafe fn show_about_dialog(",
        "tab_ops_gtk::focus_tab_pane(",
        "fn linux_encoding_eol_about_parity(",
    ]:
        if token not in eea_src:
            errors.append(f"Rule 117: src/linux/encoding_eol_about_gtk.rs must define/use {token!r}")

    if "mod encoding_eol_about_gtk;" not in sources["src/linux/mod.rs"]:
        errors.append("Rule 117: src/linux/mod.rs must include 'mod encoding_eol_about_gtk;'")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = " ".join(sources["src/linux/palette_gtk_exec.rs"].split())
    dispatch_pairs = [
        ("SetEncodingUtf8", "encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf8)"),
        ("SetEncodingUtf8Bom", "encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf8Bom)"),
        ("SetEncodingUtf16Le", "encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf16Le)"),
        ("SetEncodingUtf16Be", "encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf16Be)"),
        ("SetEncodingAnsi", "encoding_eol_about_gtk::set_encoding_active(app, Encoding::Ansi)"),
        ("SetLineEndingLf", "encoding_eol_about_gtk::set_line_ending_active(app, LineEnding::Lf)"),
        ("SetLineEndingCrlf", "encoding_eol_about_gtk::set_line_ending_active(app, LineEnding::Crlf)"),
        ("SetLineEndingCr", "encoding_eol_about_gtk::set_line_ending_active(app, LineEnding::Cr)"),
        ("HelpAbout", "encoding_eol_about_gtk::show_about_dialog(app)"),
    ]
    for token, handler in dispatch_pairs:
        if f"    {token}," not in pal_src or f"C::{token} =>" not in pal_src:
            errors.append(
                f"Rule 117: src/linux/palette_gtk.rs must define enum variant and command entry for {token!r}"
            )
        if f"C::{token} => {handler}" not in exec_src and f"C::{token} => {{ {handler} }}" not in exec_src:
            errors.append(
                f"Rule 117: src/linux/palette_gtk_exec.rs must dispatch `C::{token} => {handler}`"
            )

    if "fn palette_rule_117_encoding_eol_about_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 117: src/linux/palette_gtk_tests.rs must include fn palette_rule_117_encoding_eol_about_parity()"
        )


def check_v084_linux_find_mc_compare_palette_parity_guard(errors: list[str]) -> None:
    """Rule 118: Linux GTK 3 Command Palette must expose Find Next/Prev, Multi-Cursor Add Below/Above/Clear, and Exit Split Compare."""
    required = [
        "src/linux/actions.rs",
        "src/linux/find_bar.rs",
        "src/linux/multicursor_gtk.rs",
        "src/linux/watch_and_compare_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 118: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    if "find_bar::find_next_or_open(app, !shift)" not in sources["src/linux/actions.rs"]:
        errors.append(
            "Rule 118: src/linux/actions.rs must bind F3/Shift+F3 to find_bar::find_next_or_open(app, !shift)"
        )
    if "pub(crate) unsafe fn find_next_or_open(" not in sources["src/linux/find_bar.rs"]:
        errors.append("Rule 118: src/linux/find_bar.rs must define pub(crate) unsafe fn find_next_or_open(")
    if "Exited Split Compare / Clone view" not in sources["src/linux/watch_and_compare_gtk.rs"]:
        errors.append(
            "Rule 118: src/linux/watch_and_compare_gtk.rs exit_split_compare must emit 'Exited Split Compare / Clone view'"
        )

    mc_src = sources["src/linux/multicursor_gtk.rs"]
    for token in [
        "pub(crate) unsafe fn add_caret_below_active(",
        "pub(crate) unsafe fn add_caret_above_active(",
        "pub(crate) unsafe fn clear_multi_cursor_active(",
        "if !check_mc_eligible(app, idx)",
        "fn multicursor_palette_helpers_guard_and_format(",
    ]:
        if token not in mc_src:
            errors.append(f"Rule 118: src/linux/multicursor_gtk.rs must define {token!r}")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = " ".join(sources["src/linux/palette_gtk_exec.rs"].split())
    dispatch_pairs = [
        ("FindNext", "find_bar::find_next_or_open(app, true)"),
        ("FindPrev", "find_bar::find_next_or_open(app, false)"),
        ("MultiCursorAddBelow", "multicursor_gtk::add_caret_below_active(app)"),
        ("MultiCursorAddAbove", "multicursor_gtk::add_caret_above_active(app)"),
        ("MultiCursorClear", "multicursor_gtk::clear_multi_cursor_active(app)"),
        ("ExitSplitCompare", "watch_and_compare_gtk::exit_split_compare(app)"),
    ]
    for token, handler in dispatch_pairs:
        if f"    {token}," not in pal_src or f"C::{token} =>" not in pal_src:
            errors.append(
                f"Rule 118: src/linux/palette_gtk.rs must define enum variant and command entry for {token!r}"
            )
        if f"C::{token} => {handler}" not in exec_src and f"C::{token} => {{ {handler} }}" not in exec_src:
            errors.append(
                f"Rule 118: src/linux/palette_gtk_exec.rs must dispatch `C::{token} => {handler}`"
            )

    if "fn palette_rule_118_find_mc_compare_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 118: src/linux/palette_gtk_tests.rs must include fn palette_rule_118_find_mc_compare_parity()"
        )


def check_v084_linux_column_theme_exit_palette_parity_guard(errors: list[str]) -> None:
    """Rule 119: Linux GTK 3 Command Palette must expose Multi-Cursor Column ops (Right/Left/Copy/Paste), System Theme, and graceful File: Exit."""
    required = [
        "src/linux/disk_diff_gtk.rs",
        "src/linux/multicursor_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 119: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    if 'ThemeMode::System => "System"' not in sources["src/linux/disk_diff_gtk.rs"]:
        errors.append('Rule 119: src/linux/disk_diff_gtk.rs must handle ThemeMode::System => "System"')

    mc_src = sources["src/linux/multicursor_gtk.rs"]
    for token in [
        "pub(crate) unsafe fn extend_column_active(",
        "pub(crate) unsafe fn copy_column_block_active(",
        "pub(crate) unsafe fn paste_column_block_active(",
        "fn multicursor_column_block_parity(",
    ]:
        if token not in mc_src:
            errors.append(f"Rule 119: src/linux/multicursor_gtk.rs must define {token!r}")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_raw = sources["src/linux/palette_gtk_exec.rs"]
    exec_src = " ".join(exec_raw.split())
    for token in [
        "unsafe extern \"C\" fn on_deferred_exit(",
        "unsafe fn exit_app_graceful(",
        "g_timeout_add",
        "actions::on_delete_event(",
        "gtk_main_quit",
    ]:
        if token not in exec_raw:
            errors.append(f"Rule 119: src/linux/palette_gtk_exec.rs must include {token!r}")
    dispatch_pairs = [
        ("MultiCursorColRight", "multicursor_gtk::extend_column_active(app, 1)"),
        ("MultiCursorColLeft", "multicursor_gtk::extend_column_active(app, -1)"),
        ("MultiCursorCopyColumn", "multicursor_gtk::copy_column_block_active(app)"),
        ("MultiCursorPasteColumn", "multicursor_gtk::paste_column_block_active(app)"),
        ("ThemeSystem", "disk_diff_gtk::set_theme_active(app, ThemeMode::System)"),
        ("ExitApp", "exit_app_graceful(app)"),
    ]
    for token, handler in dispatch_pairs:
        if f"    {token}," not in pal_src or f"C::{token} =>" not in pal_src:
            errors.append(
                f"Rule 119: src/linux/palette_gtk.rs must define enum variant and command entry for {token!r}"
            )
        if f"C::{token} => {handler}" not in exec_src and f"C::{token} => {{ {handler} }}" not in exec_src:
            errors.append(
                f"Rule 119: src/linux/palette_gtk_exec.rs must dispatch `C::{token} => {handler}`"
            )

    if "fn palette_rule_119_column_theme_exit_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 119: src/linux/palette_gtk_tests.rs must include fn palette_rule_119_column_theme_exit_parity()"
        )


def check_v084_linux_edit_clipboard_settings_palette_parity_guard(errors: list[str]) -> None:
    """Rule 120: Linux GTK 3 Command Palette must expose Edit Cut/Copy/Paste/Delete Selection and Open Settings File."""
    required = [
        "src/linux/mod.rs",
        "src/linux/edit_ops_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 120: missing {rel}")
            return
        sources[rel] = path.read_text(encoding="utf-8")

    if "mod edit_ops_gtk;" not in sources["src/linux/mod.rs"]:
        errors.append("Rule 120: src/linux/mod.rs must declare `mod edit_ops_gtk;`")

    edit_src = sources["src/linux/edit_ops_gtk.rs"]
    for token in [
        "pub(crate) unsafe fn cut_active_tab(",
        "pub(crate) unsafe fn copy_active_tab(",
        "pub(crate) unsafe fn paste_active_tab(",
        "pub(crate) unsafe fn delete_selection_active_tab(",
        "pub(crate) unsafe fn open_settings_file_active(",
        "reject_if_read_only(",
        "SuppressChangeGuard::enter(",
        "ensure_settings_file_for_open(",
        "format_edit_op_notice(",
        "compute_stats(",
        "fn linux_edit_ops_clipboard_and_settings_parity(",
    ]:
        if token not in edit_src:
            errors.append(f"Rule 120: src/linux/edit_ops_gtk.rs must define {token!r}")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = " ".join(sources["src/linux/palette_gtk_exec.rs"].split())
    dispatch_pairs = [
        ("EditCut", "edit_ops_gtk::cut_active_tab(app)"),
        ("EditCopy", "edit_ops_gtk::copy_active_tab(app)"),
        ("EditPaste", "edit_ops_gtk::paste_active_tab(app)"),
        ("EditDelete", "edit_ops_gtk::delete_selection_active_tab(app)"),
        ("OpenSettings", "edit_ops_gtk::open_settings_file_active(app)"),
    ]
    for token, handler in dispatch_pairs:
        if f"    {token}," not in pal_src or f"C::{token} =>" not in pal_src:
            errors.append(
                f"Rule 120: src/linux/palette_gtk.rs must define enum variant and command entry for {token!r}"
            )
        if f"C::{token} => {handler}" not in exec_src and f"C::{token} => {{ {handler} }}" not in exec_src:
            errors.append(
                f"Rule 120: src/linux/palette_gtk_exec.rs must dispatch `C::{token} => {handler}`"
            )

    if "fn palette_rule_120_edit_clipboard_settings_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 120: src/linux/palette_gtk_tests.rs must include fn palette_rule_120_edit_clipboard_settings_parity()"
        )


def check_v084_linux_mc_palette_shortcut_preserve_guard(errors: list[str]) -> None:
    """Rule 121 (#194): Linux GTK 3 multi-cursor must preserve carets on Command Palette shortcuts (Ctrl+Shift+P / Ctrl+K) and bare modifier keys."""
    mc_path = ROOT / "src/linux/multicursor_gtk.rs"
    if not mc_path.exists():
        errors.append("Rule 121: missing src/linux/multicursor_gtk.rs")
        return
    mc_src = _strip_rust_comments(mc_path.read_text(encoding="utf-8"))
    for token in [
        "pub(crate) fn is_modifier_keyval(",
        "pub(crate) fn should_clear_multi_cursor_on_key(",
        "fn issue_194_palette_shortcuts_preserve_multicursor(",
    ]:
        if token not in mc_src:
            errors.append(f"Rule 121: src/linux/multicursor_gtk.rs must define {token!r}")

    hkp_body = _extract_rust_fn_body(mc_src, "pub(crate) unsafe fn handle_key_press(")
    if hkp_body is None or "should_clear_multi_cursor_on_key(keyval, ctrl, shift, alt)" not in hkp_body:
        errors.append(
            "Rule 121: handle_key_press() in src/linux/multicursor_gtk.rs must gate multi_cursor.clear() via should_clear_multi_cursor_on_key(keyval, ctrl, shift, alt)"
        )

    pred_body = _extract_rust_fn_body(mc_src, "pub(crate) fn should_clear_multi_cursor_on_key(")
    if pred_body is None:
        errors.append("Rule 121: missing should_clear_multi_cursor_on_key() body")
    else:
        for must in ["is_modifier_keyval(keyval)", "Some('p')", "Some('k')", "GDK_KEY_UP"]:
            if must not in pred_body:
                errors.append(
                    f"Rule 121: should_clear_multi_cursor_on_key() must reference {must!r}"
                )


def check_v084_linux_font_accent_parity_guard(errors: list[str]) -> None:
    """Rule 122: Linux GTK 3 Font Picker & Accent Mode (EditFont, AccentSystem, AccentPreset) 100% Win32 IDM parity."""
    required_files = [
        "src/linux/mod.rs",
        "src/linux/font_accent_gtk.rs",
        "src/linux/large_file_gtk.rs",
        "src/linux/palette_gtk.rs",
        "src/linux/palette_gtk_exec.rs",
        "src/linux/palette_gtk_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 122: missing required file {rel}")
            return
        sources[rel] = _strip_rust_comments(path.read_text(encoding="utf-8"))

    if "mod font_accent_gtk;" not in sources["src/linux/mod.rs"]:
        errors.append("Rule 122: src/linux/mod.rs must declare `mod font_accent_gtk;`")

    if "font_accent_gtk::build_css_for_app(app)" not in sources["src/linux/large_file_gtk.rs"]:
        errors.append(
            "Rule 122: src/linux/large_file_gtk.rs apply_theme_all_tabs() must call font_accent_gtk::build_css_for_app(app)"
        )

    fa_src = sources["src/linux/font_accent_gtk.rs"]
    for token in [
        "pub(crate) fn sanitize_css_font_family(",
        "pub(crate) fn parse_pango_font_description(",
        "pub(crate) fn format_pango_font_description(",
        "pub(crate) fn effective_font_px(",
        "pub(crate) fn resolve_linux_palette(",
        "pub(crate) fn build_css_for_settings(",
        "pub(crate) unsafe fn build_css_for_app(",
        "pub(crate) unsafe fn set_accent_mode_active(",
        "pub(crate) unsafe fn choose_font_active(",
        "with_system_accent(",
        "FONT_DIALOG_OPEN",
        "GtkDialogDestroyGuard",
        "build_updated_settings(",
        "gtk_font_chooser_dialog_new",
        "gtk_style_context_lookup_color",
        "fn linux_font_and_accent_parity(",
    ]:
        if token not in fa_src:
            errors.append(f"Rule 122: src/linux/font_accent_gtk.rs must define/use {token!r}")

    pal_src = sources["src/linux/palette_gtk.rs"]
    exec_src = " ".join(sources["src/linux/palette_gtk_exec.rs"].split())
    dispatch_pairs = [
        ("EditFont", "font_accent_gtk::choose_font_active(app)"),
        ("AccentSystem", "font_accent_gtk::set_accent_mode_active(app, AccentMode::System)"),
        ("AccentPreset", "font_accent_gtk::set_accent_mode_active(app, AccentMode::Preset)"),
    ]
    for token, handler in dispatch_pairs:
        if f"    {token}," not in pal_src or f"C::{token} =>" not in pal_src:
            errors.append(
                f"Rule 122: src/linux/palette_gtk.rs must define enum variant and command entry for {token!r}"
            )
        if f"C::{token} => {handler}" not in exec_src and f"C::{token} => {{ {handler} }}" not in exec_src:
            errors.append(
                f"Rule 122: src/linux/palette_gtk_exec.rs must dispatch `C::{token} => {handler}`"
            )

    if "fn palette_rule_122_font_and_accent_parity(" not in sources["src/linux/palette_gtk_tests.rs"]:
        errors.append(
            "Rule 122: src/linux/palette_gtk_tests.rs must include fn palette_rule_122_font_and_accent_parity()"
        )


def check_v084_linux_fold_auto_unfold_reproject_guard(errors: list[str]) -> None:
    """Rule 123: Linux GTK 3 auto-unfold during fold edit must re-project GtkTextBuffer & preserve caret (#198)."""
    required_files = [
        "src/linux/fold_gutter_gtk.rs",
        "src/linux/fold_gutter_gtk_tests.rs",
        "src/linux/mod.rs",
        "src/linux/edit_ops_gtk.rs",
        "src/linux/workflow_ops_gtk.rs",
        "src/linux/agent_tools_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 123: missing required file {rel}")
            return
        sources[rel] = _strip_rust_comments(path.read_text(encoding="utf-8"))

    fg_src = sources["src/linux/fold_gutter_gtk.rs"]
    for token in [
        "pub(crate) struct ReconciledLinuxEdit",
        "pub(crate) fn reconcile_fold_projection(",
        "pub(crate) fn map_caret_offset_after_reproject(",
        "pub(crate) unsafe fn sync_reprojected_if_needed(",
        "gtk_text_buffer_select_range",
        "SuppressChangeGuard::enter()",
        '#[path = "fold_gutter_gtk_tests.rs"]',
    ]:
        if token not in fg_src:
            errors.append(f"Rule 123: src/linux/fold_gutter_gtk.rs must define/use {token!r}")

    if (
        "fn linux_fold_auto_unfold_reprojects_without_data_loss("
        not in sources["src/linux/fold_gutter_gtk_tests.rs"]
    ):
        errors.append(
            "Rule 123: src/linux/fold_gutter_gtk_tests.rs must include fn linux_fold_auto_unfold_reprojects_without_data_loss()"
        )

    for rel in [
        "src/linux/mod.rs",
        "src/linux/edit_ops_gtk.rs",
        "src/linux/workflow_ops_gtk.rs",
        "src/linux/agent_tools_gtk.rs",
    ]:
        if "fold_gutter_gtk::sync_reprojected_if_needed(" not in sources[rel]:
            errors.append(
                f"Rule 123: {rel} must call fold_gutter_gtk::sync_reprojected_if_needed() after reconcile_linux_edit()"
            )


def check_v084_linux_font_chooser_pango_gtypes_guard(errors: list[str]) -> None:
    """Rule 124: Linux GTK 3 GtkFontChooserDialog must register PangoFontFamily & PangoFontFace GTypes under RTLD_LOCAL (#207)."""
    rel = "src/linux/font_accent_gtk.rs"
    path = ROOT / rel
    if not path.exists():
        errors.append(f"Rule 124: missing required file {rel}")
        return
    src = _strip_rust_comments(path.read_text(encoding="utf-8"))
    for token in [
        'c"libpango-1.0.so.0"',
        'Option<unsafe extern "C" fn() -> usize>',
        "pango_font_family_get_type",
        "pango_font_face_get_type",
        "pub(crate) fn ensure_pango_font_chooser_gtypes(",
        "family_ty != 0 && face_ty != 0",
        "g_type_from_name",
        "#[test]\n    fn issue_207_pango_font_chooser_gtypes_register_under_rtld_local(",
    ]:
        if token not in src:
            errors.append(f"Rule 124: {rel} must define/use {token!r}")

    fn_start = src.find("pub(crate) unsafe fn choose_font_active(")
    if fn_start == -1:
        errors.append(f"Rule 124: {rel} missing choose_font_active()")
        return
    fn_body = src[fn_start:]
    ensure_pos = fn_body.find("if !ensure_pango_font_chooser_gtypes()")
    dlg_pos = fn_body.find("(ffi.gtk_font_chooser_dialog_new)(")
    if ensure_pos == -1 or dlg_pos == -1 or ensure_pos > dlg_pos:
        errors.append(
            f"Rule 124: {rel} choose_font_active() must call ensure_pango_font_chooser_gtypes() before gtk_font_chooser_dialog_new()"
        )


def check_v084_lossy_ansi_save_guard(errors: list[str]) -> None:
    """Rule 125: Explicit save, Win32 autosave, and MCP replace must guard lossy ANSI writes (#205)."""
    required_files = [
        "src/core/encoding.rs",
        "src/core/encoding_tests.rs",
        "src/core/mcp_server.rs",
        "src/linux/encoding_eol_about_gtk.rs",
        "src/linux/reader_interactive.rs",
        "src/win32/dialogs.rs",
        "src/win32/commands_file.rs",
        "src/win32/parity_features.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 125: missing required file {rel}")
            return
        sources[rel] = _strip_rust_comments(path.read_text(encoding="utf-8"))

    for token in [
        "pub enum LossySaveChoice",
        "pub struct LossySavePlan",
        "pub fn count_lossy_ansi_chars(",
        "pub fn format_lossy_save_warning(",
        "pub fn resolve_lossy_save(",
    ]:
        if token not in sources["src/core/encoding.rs"]:
            errors.append(f"Rule 125: src/core/encoding.rs must define {token!r}")

    if "fn issue_205_core_lossy_ansi_save_guard(" not in sources["src/core/encoding_tests.rs"]:
        errors.append("Rule 125: src/core/encoding_tests.rs must define 'fn issue_205_core_lossy_ansi_save_guard('")

    for token in [
        "pub(crate) fn decide_lossy_save_response(",
        "pub(crate) unsafe fn prompt_lossy_ansi_save(",
        "pub(crate) unsafe fn resolve_linux_lossy_save(",
        "gtk_window_set_transient_for",
        "fn issue_205_lossy_ansi_save_guard_prevents_silent_data_loss(",
    ]:
        if token not in sources["src/linux/encoding_eol_about_gtk.rs"]:
            errors.append(f"Rule 125: src/linux/encoding_eol_about_gtk.rs must define {token!r}")

    discard_re = re.compile(r"let\s*\([^,]+,\s*_[a-zA-Z0-9_]*\)\s*=\s*encode_bytes\(")
    for rel in [
        "src/linux/reader_interactive.rs",
        "src/win32/commands_file.rs",
        "src/win32/parity_features.rs",
        "src/core/mcp_server.rs",
    ]:
        if discard_re.search(sources[rel]):
            errors.append(f"Rule 125: {rel} must not discard lossy bool from encode_bytes()")

    if "resolve_linux_lossy_save(" not in sources["src/linux/reader_interactive.rs"]:
        errors.append("Rule 125: src/linux/reader_interactive.rs save_active_tab() must call 'resolve_linux_lossy_save('")

    if "pub fn prompt_lossy_ansi_save(" not in sources["src/win32/dialogs.rs"]:
        errors.append("Rule 125: src/win32/dialogs.rs must define pub fn prompt_lossy_ansi_save()")

    cf_src = sources["src/win32/commands_file.rs"]
    for token in ["prompt_lossy_ansi_save(", "resolve_lossy_save("]:
        if token not in cf_src:
            errors.append(f"Rule 125: src/win32/commands_file.rs save_tab() must call {token!r}")


def check_v084_linux_macro_record_case_bookmarks_guard(errors: list[str]) -> None:
    """Rule 126: Linux GTK 3 macro recorder must capture Case Conversion and Bookmark Delete steps (#210)."""
    required_files = [
        "src/linux/text_ops_gtk.rs",
        "src/linux/bookmark_ops_gtk.rs",
        "src/linux/macros_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 126: missing required file {rel}")
            return
        sources[rel] = _strip_rust_comments(path.read_text(encoding="utf-8"))

    for token in [
        "pub(crate) fn macro_step_for_text_op(",
        "MacroStep::CaseConvert(TextCase::Upper)",
        "MacroStep::CaseConvert(TextCase::Lower)",
        "MacroStep::CaseConvert(TextCase::Title)",
        "record_macro_step(",
    ]:
        if token not in sources["src/linux/text_ops_gtk.rs"]:
            errors.append(f"Rule 126: src/linux/text_ops_gtk.rs must contain {token!r}")

    for token in [
        "pub(crate) fn macro_step_for_bookmark_op(",
        "MacroStep::DeleteBookmarkedLines",
        "MacroStep::DeleteUnbookmarkedLines",
        "record_macro_step(",
    ]:
        if token not in sources["src/linux/bookmark_ops_gtk.rs"]:
            errors.append(f"Rule 126: src/linux/bookmark_ops_gtk.rs must contain {token!r}")

    if (
        "fn issue_210_linux_macro_recorder_captures_case_and_bookmark_delete_steps("
        not in sources["src/linux/macros_gtk.rs"]
    ):
        errors.append(
            "Rule 126: src/linux/macros_gtk.rs must define "
            "'fn issue_210_linux_macro_recorder_captures_case_and_bookmark_delete_steps('"
        )


def check_v084_find_in_files_invalid_regex_guard(errors: list[str]) -> None:
    """Rule 127: Find in Files must reject invalid regular expressions loudly across core, CLI, MCP, Linux, and Win32 (#199)."""
    required_files = [
        "src/core/find_in_files.rs",
        "src/main.rs",
        "src/core/mcp_server.rs",
        "src/linux/find_in_files_dialog.rs",
        "src/win32/find_in_files_dialog.rs",
        "tests/find_in_files_tests.rs",
        "tests/cli_contract_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 127: missing required file {rel}")
            return
        lines = [
            ln for ln in path.read_text(encoding="utf-8").splitlines()
            if not ln.lstrip().startswith("//")
        ]
        sources[rel] = "\n".join(lines)

    for token in [
        "pub fn validate_search_query(",
        "CompiledRegex::compile(",
        '"Invalid regular expression"',
    ]:
        if token not in sources["src/core/find_in_files.rs"]:
            errors.append(f"Rule 127: src/core/find_in_files.rs must contain {token!r}")

    for rel in [
        "src/main.rs",
        "src/core/mcp_server.rs",
        "src/linux/find_in_files_dialog.rs",
        "src/win32/find_in_files_dialog.rs",
    ]:
        if "validate_search_query(" not in sources[rel]:
            errors.append(f"Rule 127: {rel} must call 'validate_search_query('")

    if "fn issue_199_validate_search_query_rejects_invalid_regex(" not in sources["tests/find_in_files_tests.rs"]:
        errors.append(
            "Rule 127: tests/find_in_files_tests.rs must define "
            "'fn issue_199_validate_search_query_rejects_invalid_regex('"
        )
    if "fn issue_199_cli_and_mcp_find_in_files_reject_invalid_regex(" not in sources["tests/cli_contract_tests.rs"]:
        errors.append(
            "Rule 127: tests/cli_contract_tests.rs must define "
            "'fn issue_199_cli_and_mcp_find_in_files_reject_invalid_regex('"
        )


def check_v084_linux_large_file_undo_redo_guard(errors: list[str]) -> None:
    """Rule 128: Linux GTK 3 large files (> 256 KiB, <= 16 MiB) must support lazy Undo/Redo and mark > 16 MiB budget exceeded (#200)."""
    required_files = [
        "src/core/undo.rs",
        "src/linux/large_file_gtk.rs",
        "src/linux/large_file_undo_gtk.rs",
        "src/linux/source_highlight.rs",
        "src/linux/reader_interactive.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 128: missing required file {rel}")
            return
        lines = [
            ln for ln in path.read_text(encoding="utf-8").splitlines()
            if not ln.lstrip().startswith("//")
        ]
        sources[rel] = "\n".join(lines)

    if "pub fn mark_budget_exceeded(" not in sources["src/core/undo.rs"]:
        errors.append("Rule 128: src/core/undo.rs must define 'pub fn mark_budget_exceeded('")

    for token in [
        "pub(crate) fn needs_lazy_undo_seed(",
        "pub(crate) fn seed_lazy_undo_baseline(",
        "pub(crate) fn record_large_typing_edit(",
        "pub(crate) unsafe fn connect_large_undo_signals(",
        '"insert-text"',
        '"delete-range"',
        "pub(crate) unsafe fn finish_undo_redo_reload(",
    ]:
        if token not in sources["src/linux/large_file_undo_gtk.rs"]:
            errors.append(f"Rule 128: src/linux/large_file_undo_gtk.rs must contain {token!r}")

    for token in ["record_large_typing_edit(", "mark_budget_exceeded()"]:
        if token not in sources["src/linux/large_file_gtk.rs"]:
            errors.append(f"Rule 128: src/linux/large_file_gtk.rs must contain {token!r}")

    if "connect_large_undo_signals(" not in sources["src/linux/source_highlight.rs"]:
        errors.append(
            "Rule 128: src/linux/source_highlight.rs connect_editor_assist() must call 'connect_large_undo_signals('"
        )
    if "finish_undo_redo_reload(" not in sources["src/linux/reader_interactive.rs"]:
        errors.append(
            "Rule 128: src/linux/reader_interactive.rs undo/redo must call 'finish_undo_redo_reload('"
        )
    if (
        "fn issue_200_large_file_typing_supports_undo_redo_and_budget_notice("
        not in sources["src/linux/large_file_undo_gtk.rs"]
    ):
        errors.append(
            "Rule 128: src/linux/large_file_undo_gtk.rs must define "
            "'fn issue_200_large_file_typing_supports_undo_redo_and_budget_notice('"
        )


def check_v084_cli_positional_flag_guard(errors: list[str]) -> None:
    """Rule 129: CLI --export-html/--export-pdf/--find-in-files/--mcp must reject `--*` flags as positional/option values unless escaped via `--` (#201)."""
    required_files = [
        "src/core/cli.rs",
        "tests/cli_contract_tests.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 129: missing required file {rel}")
            return
        raw = re.sub(r"/\*.*?\*/", "", path.read_text(encoding="utf-8"), flags=re.DOTALL)
        lines = [ln for ln in raw.splitlines() if not ln.lstrip().startswith("//")]
        sources[rel] = "\n".join(lines)

    cli_src = sources["src/core/cli.rs"]
    for token in [
        "fn is_valid_option_value(",
        "fn take_positional_arg<",
        'starts_with("--")',
    ]:
        if token not in cli_src:
            errors.append(f"Rule 129: src/core/cli.rs must contain {token!r}")

    pos_calls = cli_src.count("take_positional_arg(args, &mut idx, &mut literal_only)")
    if pos_calls < 6:
        errors.append(
            f"Rule 129: src/core/cli.rs must call take_positional_arg at all 6 positional sites "
            f"(--export-pdf, --export-html, --find-in-files), found {pos_calls}"
        )
    opt_calls = cli_src.count("is_valid_option_value(")
    if opt_calls < 9:
        errors.append(
            f"Rule 129: src/core/cli.rs must validate option values via is_valid_option_value "
            f"across --theme/--theme=/--include/--exclude/--read-root/--write-root (found {opt_calls} occurrences, need >= 9)"
        )

    test_src = sources["tests/cli_contract_tests.rs"]
    for token in [
        "#[test]\nfn issue_201_cli_rejects_option_flags_as_positional_args(",
        '"Missing <output> path for --export-html"',
        '!base.join("--dark").exists()',
    ]:
        if token not in test_src:
            errors.append(f"Rule 129: tests/cli_contract_tests.rs must contain {token!r}")


def check_v084_linux_export_secret_shield_guard(errors: list[str]) -> None:
    """Rule 130: Linux GTK 3 Export PDF/HTML and Print/Preview must honor app.mask_secrets via parse_document_with_options (#202)."""
    required_files = [
        "src/linux/export_ui.rs",
        "src/linux/print_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 130: missing required file {rel}")
            return
        raw = re.sub(r"/\*.*?\*/", "", path.read_text(encoding="utf-8"), flags=re.DOTALL)
        lines = [ln for ln in raw.splitlines() if not ln.lstrip().startswith("//")]
        sources[rel] = "\n".join(lines)

    export_src = sources["src/linux/export_ui.rs"]
    if "parse_document(" in export_src:
        errors.append(
            "Rule 130: src/linux/export_ui.rs must not call hardcoded parse_document(; use parse_document_with_options("
        )
    for token in [
        "parse_document_with_options(text, doc_path, mask_secrets)",
        "app.mask_secrets",
        "#[test]\n    fn issue_202_linux_export_respects_secret_shield_toggle(",
    ]:
        if token not in export_src:
            errors.append(f"Rule 130: src/linux/export_ui.rs must contain {token!r}")

    print_src = sources["src/linux/print_gtk.rs"]
    if print_src.count("app.mask_secrets") < 2:
        errors.append(
            "Rule 130: src/linux/print_gtk.rs must pass app.mask_secrets to both print_preview_active_tab and print_active_tab"
        )


def check_v084_linux_replace_in_files_watch_sync_guard(errors: list[str]) -> None:
    """Rule 131: Linux GTK 3 Replace in Files must reload clean open tabs via reload_tab_from_disk_inner so TabWatchState, stats, and meta_dirty stay synced (#203)."""
    required_files = [
        "src/linux/replace_in_files_gtk.rs",
        "src/linux/watch_and_compare_gtk.rs",
    ]
    sources: dict[str, str] = {}
    for rel in required_files:
        path = ROOT / rel
        if not path.exists():
            errors.append(f"Rule 131: missing required file {rel}")
            return
        raw = re.sub(r"/\*.*?\*/", "", path.read_text(encoding="utf-8"), flags=re.DOTALL)
        lines = [ln for ln in raw.splitlines() if not ln.lstrip().startswith("//")]
        sources[rel] = "\n".join(lines)

    rif_src = sources["src/linux/replace_in_files_gtk.rs"]
    if "reload_projected_buffer(" in rif_src:
        errors.append(
            "Rule 131: src/linux/replace_in_files_gtk.rs must not bypass TabWatchState via reload_projected_buffer(; delegate to reload_tab_from_disk_inner("
        )
    for token in [
        "fn should_reload_tab_after_replace(",
        "reload_tab_from_disk_inner(app, i, &path, pre_read_stamp)",
        "t.is_unsaved()",
        "fn issue_203_replace_in_files_syncs_watch_stamp_and_avoids_false_conflict(",
    ]:
        if token not in rif_src:
            errors.append(f"Rule 131: src/linux/replace_in_files_gtk.rs must contain {token!r}")

    watch_src = sources["src/linux/watch_and_compare_gtk.rs"]
    for token in [
        "pub(crate) unsafe fn reload_tab_from_disk_inner(",
        "tab.watch.mark_synced(st);",
    ]:
        if token not in watch_src:
            errors.append(f"Rule 131: src/linux/watch_and_compare_gtk.rs must contain {token!r}")


def check_v084_linux_dirty_preserves_meta_dirty_guard(errors: list[str]) -> None:
    """Rule 132: Every Linux GTK 3 tab.dirty = !...undo.is_at_saved() assignment must preserve meta_dirty (#204)."""
    linux_dir = ROOT / "src/linux"
    if not linux_dir.is_dir():
        errors.append("Rule 132: missing src/linux directory")
        return

    for rs_path in sorted(linux_dir.glob("*.rs")):
        raw = rs_path.read_text(encoding="utf-8")
        prod = raw.split("#[cfg(test)]", 1)[0]
        prod = re.sub(r"/\*.*?\*/", "", prod, flags=re.DOTALL)
        lines = prod.splitlines()
        rel = rs_path.relative_to(ROOT).as_posix()
        for idx, line in enumerate(lines):
            stripped = line.lstrip()
            if stripped.startswith("//"):
                continue
            if ".undo.is_at_saved()" not in line:
                continue
            # Inspect only this statement (optionally 1 preceding wrapped `.dirty =` line up to `;`).
            stmt_parts: list[str] = []
            if idx > 0 and ";" not in lines[idx - 1] and ".dirty" in lines[idx - 1]:
                stmt_parts.append(lines[idx - 1])
            for tail_line in lines[idx : min(idx + 3, len(lines))]:
                stmt_parts.append(tail_line)
                if ";" in tail_line:
                    break
            stmt = " ".join(stmt_parts).split(";", 1)[0]
            if ".dirty" in stmt and "meta_dirty" not in stmt:
                errors.append(
                    f"Rule 132: {rel}:{idx + 1} assigns tab.dirty from undo.is_at_saved() without preserving meta_dirty"
                )

    test_file = ROOT / "src/linux/large_file_undo_gtk.rs"
    if not test_file.exists():
        errors.append("Rule 132: missing src/linux/large_file_undo_gtk.rs")
        return
    test_src = test_file.read_text(encoding="utf-8")
    for token in [
        "fn compute_tab_dirty(",
        "fn issue_204_edit_undo_redo_and_replace_preserve_meta_dirty(",
    ]:
        if token not in test_src:
            errors.append(f"Rule 132: src/linux/large_file_undo_gtk.rs must contain {token!r}")


def check_v084_win32_dirty_preserves_meta_dirty_guard(errors: list[str]) -> None:
    """Rule 133: Win32 TabState tracks meta_dirty across Undo/Redo, Save, Auto-Save, and Reload (Rule 132 parity)."""
    win32_dir = ROOT / "src/win32"
    if not win32_dir.is_dir():
        errors.append("Rule 133: missing src/win32 directory")
        return

    for rs_path in sorted(win32_dir.glob("*.rs")):
        raw = rs_path.read_text(encoding="utf-8")
        prod = raw.split("#[cfg(test)]", 1)[0]
        prod = re.sub(r"/\*.*?\*/", "", prod, flags=re.DOTALL)
        lines = prod.splitlines()
        rel = rs_path.relative_to(ROOT).as_posix()
        for idx, line in enumerate(lines):
            stripped = line.lstrip()
            if stripped.startswith("//"):
                continue
            if ".undo.is_at_saved()" not in line:
                continue
            stmt_parts: list[str] = []
            if idx > 0 and ";" not in lines[idx - 1] and ".dirty" in lines[idx - 1]:
                stmt_parts.append(lines[idx - 1])
            for tail_line in lines[idx : min(idx + 3, len(lines))]:
                stmt_parts.append(tail_line)
                if ";" in tail_line:
                    break
            stmt = " ".join(stmt_parts).split(";", 1)[0]
            if ".dirty" in stmt and "meta_dirty" not in stmt:
                errors.append(
                    f"Rule 133: {rel}:{idx + 1} assigns tab.dirty from undo.is_at_saved() without preserving meta_dirty"
                )

    required_tokens = [
        ("src/win32/app.rs", "pub(crate) meta_dirty: bool,"),
        ("src/win32/commands.rs", "self.tab_mut().mark_meta_dirty();"),
        ("src/win32/commands.rs", "tab.sync_dirty();"),
        ("src/win32/commands_file.rs", "tab.clear_dirty();"),
        ("src/win32/parity_features.rs", "tab.clear_dirty();"),
        ("src/win32/parity_features.rs", "tab.undo.mark_saved();"),
        ("src/win32/find_in_files_worker.rs", "tab.clear_dirty();"),
        ("src/win32/app_events.rs", "state.tabs[i].clear_dirty();"),
        ("src/core/undo.rs", "pub fn is_dirty_with_meta(&self, meta_dirty: bool) -> bool"),
        (
            "src/core/undo.rs",
            "fn rule_133_meta_dirty_preserved_across_undo_redo_and_cleared_on_save_or_autosave(",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file() or token not in p.read_text(encoding="utf-8"):
            errors.append(f"Rule 133: {rel} must contain {token!r}")


def check_v084_win32_rif_meta_dirty_and_reopen_secret_shield_guard(errors: list[str]) -> None:
    """Rule 134: Win32 Replace-in-Files & Auto-Save check meta_dirty via shared core is_tab_unsaved, and reopen_closed_tab honors settings.mask_secrets."""
    required_tokens = [
        (
            "src/core/find_in_files.rs",
            "pub fn is_tab_unsaved(dirty: bool, meta_dirty: bool, editor_dirty: bool) -> bool",
        ),
        (
            "src/core/find_in_files.rs",
            "fn rule_134_is_tab_unsaved_covers_dirty_meta_dirty_and_editor_dirty(",
        ),
        (
            "src/win32/find_in_files_worker.rs",
            "is_tab_unsaved(tab.dirty, tab.meta_dirty, tab.editor_dirty)",
        ),
        (
            "src/win32/find_in_files_worker.rs",
            "is_tab_unsaved(t.dirty, t.meta_dirty, t.editor_dirty)",
        ),
        (
            "src/win32/parity_features.rs",
            "is_tab_unsaved(tab.dirty, tab.meta_dirty, tab.editor_dirty)",
        ),
        (
            "src/linux/replace_in_files_gtk.rs",
            "notezero::core::find_in_files::is_tab_unsaved(dirty, meta_dirty, false)",
        ),
        (
            "src/win32/agent_ui.rs",
            "parse_reader_document_with_options(&snap.text, snap.path.as_deref(), state.settings.mask_secrets)",
        ),
        (
            "src/win32/agent_ui.rs",
            "unmask_secrets: !state.settings.mask_secrets,",
        ),
        (
            "tests/large_file_perf_tests.rs",
            "fn rule_134_parse_reader_document_with_options_honors_mask_secrets_flag(",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 134: missing {rel}")
            continue
        collapsed = re.sub(r"\s+", " ", p.read_text(encoding="utf-8")).replace("( ", "(").replace(", )", ")")
        if token not in collapsed:
            errors.append(f"Rule 134: {rel} must contain {token!r}")


def check_v084_win32_diff_secret_shield_and_watcher_dirty_guard(errors: list[str]) -> None:
    """Rule 135: Secret Shield masks DocBlock::DiffLine (both platforms), Win32 Compare-with-Disk applies it & honors mask_secrets, and Win32 auto-save/file-watcher check is_tab_unsaved."""
    required_tokens = [
        (
            "src/core/secret_shield.rs",
            "| DocBlock::DiffLine { text, .. } => { mask_plain_text_in_place(text);",
        ),
        (
            "src/core/diff_engine.rs",
            "fn rule_135_diff_document_applies_secret_shield_when_enabled(",
        ),
        (
            "src/win32/parity_features.rs",
            "apply_secret_shield(&mut diff_doc, state.settings.mask_secrets);",
        ),
        (
            "src/win32/parity_features.rs",
            "unmask_secrets: !state.settings.mask_secrets,",
        ),
        (
            "src/win32/file_watch.rs",
            "is_tab_unsaved(tab.dirty, tab.meta_dirty, tab.editor_dirty)",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 135: missing {rel}")
            continue
        collapsed = re.sub(r"\s+", " ", p.read_text(encoding="utf-8")).replace("( ", "(").replace(", )", ")")
        if token not in collapsed:
            errors.append(f"Rule 135: {rel} must contain {token!r}")

    pf = ROOT / "src/win32/parity_features.rs"
    if pf.is_file():
        collapsed_pf = re.sub(r"\s+", " ", pf.read_text(encoding="utf-8")).replace("( ", "(").replace(", )", ")")
        if collapsed_pf.count("is_tab_unsaved(") < 3:
            errors.append(
                "Rule 135: src/win32/parity_features.rs must call is_tab_unsaved(...) in on_auto_save_timer (pre- and post-sync) and toggle_auto_save"
            )


def check_v084_linux_watcher_and_exit_meta_dirty_guard(errors: list[str]) -> None:
    """Rule 136: Linux file watcher, close/exit prompts, and DiscardAndClose honor meta_dirty via shared is_tab_unsaved (Win32 parity), and DiffLine tests cover Removed/Added/Context."""
    required_tokens = [
        (
            "src/linux/watch_and_compare_gtk.rs",
            "is_tab_unsaved(t.dirty, t.meta_dirty, false)",
        ),
        (
            "src/linux/settings_io_gtk.rs",
            "!is_tab_unsaved(t.dirty, t.meta_dirty, false)",
        ),
        (
            "src/linux/actions.rs",
            "is_tab_unsaved(app.tabs[idx].dirty, app.tabs[idx].meta_dirty, false)",
        ),
        (
            "src/linux/actions.rs",
            "is_tab_unsaved(app.tabs[post_idx].dirty, app.tabs[post_idx].meta_dirty, false)",
        ),
        (
            "src/linux/actions.rs",
            "tab.clear_dirty();",
        ),
        (
            "src/core/file_watch.rs",
            "fn rule_136_external_change_treats_meta_dirty_as_conflict_not_autoreload(",
        ),
        (
            "src/core/diff_engine.rs",
            "l.starts_with(\"+DISK_KEY=\")",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 136: missing {rel}")
            continue
        collapsed = re.sub(r"\s+", " ", p.read_text(encoding="utf-8")).replace("( ", "(").replace(", )", ")")
        if token not in collapsed:
            errors.append(f"Rule 136: {rel} must contain {token!r}")

    actions = ROOT / "src/linux/actions.rs"
    if actions.is_file():
        collapsed_actions = re.sub(r"\s+", " ", actions.read_text(encoding="utf-8")).replace("( ", "(").replace(", )", ")")
        if collapsed_actions.count("is_tab_unsaved(t.dirty, t.meta_dirty, false)") < 2:
            errors.append(
                "Rule 136: src/linux/actions.rs SaveAndClose must check is_tab_unsaved(t.dirty, t.meta_dirty, false) in both position and post-save checks"
            )


def check_v084_linux_remaining_meta_dirty_parity_guard(errors: list[str]) -> None:
    """Rule 137: Remaining Linux tab_ops_gtk, session_io, open_path, and reader_interactive tab-label paths honor meta_dirty via shared is_tab_unsaved."""
    required_tokens = [
        (
            "src/linux/tab_ops_gtk.rs",
            "is_tab_unsaved(tab.dirty, tab.meta_dirty, false)",
        ),
        (
            "src/linux/tab_ops_gtk.rs",
            "is_tab_unsaved(app.tabs[i].dirty, app.tabs[i].meta_dirty, false)",
        ),
        (
            "src/linux/session_io.rs",
            "is_tab_unsaved(t.dirty, t.meta_dirty, false)",
        ),
        (
            "src/linux/session_io.rs",
            "fn rule_137_meta_dirty_formats_dirty_tab_label_and_marks_unsaved(",
        ),
        (
            "src/linux/mod.rs",
            "!is_tab_unsaved(self.tabs[0].dirty, self.tabs[0].meta_dirty, false)",
        ),
        (
            "src/linux/reader_interactive.rs",
            "is_tab_unsaved(tab.dirty, tab.meta_dirty, false)",
        ),
    ]
    for rel, token in required_tokens:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 137: missing {rel}")
            continue
        collapsed = re.sub(r"\s+", " ", p.read_text(encoding="utf-8")).replace("( ", "(").replace(", )", ")")
        if token not in collapsed:
            errors.append(f"Rule 137: {rel} must contain {token!r}")


def check_v084_win32_remaining_meta_dirty_parity_guard(errors: list[str]) -> None:
    """Rule 138: Remaining Win32 title, tab-bar, Save All, file open/close, exit prompt, session journal, and detach paths honor meta_dirty & editor_dirty via TabState::is_unsaved -> is_tab_unsaved, and save/reload/discard clear editor_dirty."""
    files = [
        "src/win32/app.rs",
        "src/win32/app_paint.rs",
        "src/win32/commands.rs",
        "src/win32/commands_file.rs",
        "src/win32/app_events.rs",
        "src/win32/session_io.rs",
        "src/win32/text_actions.rs",
        "src/win32/parity_features.rs",
        "src/core/find_in_files.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 138: missing {rel}")
            return
        stripped = _strip_rust_comments(p.read_text(encoding="utf-8"))
        clean[rel] = stripped
        collapsed[rel] = (
            re.sub(r"\s+", " ", stripped)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
        )

    required_tokens = [
        ("src/win32/app.rs", "is_tab_unsaved(self.dirty, self.meta_dirty, self.editor_dirty)"),
        ("src/win32/app.rs", "is_unsaved()"),
        ("src/win32/app_paint.rs", "dirty: t.is_unsaved(),"),
        ("src/win32/commands.rs", "self.tabs[i].is_unsaved()"),
        ("src/win32/commands_file.rs", "!self.tabs[0].is_unsaved()"),
        ("src/win32/app_events.rs", "state.tabs[i].is_unsaved()"),
        ("src/win32/app_events.rs", "state.tabs[i].clear_dirty();"),
        ("src/win32/session_io.rs", "t.is_unsaved()"),
        ("src/win32/text_actions.rs", "!tab.is_unsaved()"),
        (
            "src/core/find_in_files.rs",
            "fn rule_138_is_tab_unsaved_guards_win32_detach_reuse_and_session_decisions(",
        ),
    ]
    for rel, token in required_tokens:
        if token not in collapsed[rel]:
            errors.append(f"Rule 138: {rel} must contain {token!r}")

    fn_checks = [
        ("src/win32/app.rs", "pub(crate) fn update_window_title(", ("is_unsaved()",), ("t.dirty",)),
        ("src/win32/app_paint.rs", "pub(crate) fn tab_summaries(", ("is_unsaved()",), ("t.dirty",)),
        (
            "src/win32/commands_file.rs",
            "fn install_loaded_file(",
            ("is_unsaved()",),
            ("self.tabs[0].dirty",),
        ),
        (
            "src/win32/commands_file.rs",
            "pub(crate) fn save_tab(",
            ("tab.clear_dirty();",),
            (),
        ),
        (
            "src/win32/commands_file.rs",
            "pub(crate) fn close_tab(",
            ("self.tabs[idx].is_unsaved()",),
            ("self.tabs[idx].dirty",),
        ),
        (
            "src/win32/app_events.rs",
            "fn handle_close(",
            ("state.tabs[i].is_unsaved()", "state.tabs[i].clear_dirty();"),
            ("if state.tabs[i].dirty",),
        ),
        (
            "src/win32/session_io.rs",
            "pub(crate) fn save_session_journal(",
            ("t.is_unsaved()",),
            ("t.dirty",),
        ),
        (
            "src/win32/text_actions.rs",
            "pub(crate) fn open_tab_in_new_window(",
            ("!tab.is_unsaved()",),
            ("tab.dirty",),
        ),
        (
            "src/win32/parity_features.rs",
            "pub(crate) fn on_auto_save_timer(",
            ("tab.clear_dirty();",),
            (),
        ),
        (
            "src/win32/parity_features.rs",
            "pub(crate) fn reload_active_tab_from_disk(",
            ("tab.clear_dirty();",),
            (),
        ),
    ]
    for rel, sig, must_have, must_not in fn_checks:
        body = _extract_rust_fn_body(clean[rel], sig)
        if body is None:
            errors.append(f"Rule 138: missing {sig!r} in {rel}")
            continue
        body_c = re.sub(r"\s+", " ", body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in must_have:
            if tok not in body_c:
                errors.append(f"Rule 138: {rel} {sig!r} must contain {tok!r}")
        for bad in must_not:
            if bad in body_c:
                errors.append(f"Rule 138: {rel} {sig!r} must not use raw {bad!r} (use is_unsaved())")
        if sig == "pub(crate) fn close_tab(" and body_c.count("self.tabs[idx].is_unsaved()") < 2:
            errors.append(
                "Rule 138: src/win32/commands_file.rs close_tab must call self.tabs[idx].is_unsaved() in both save prompt and retain_closed_tab_snapshot"
            )
    if "if self.tabs[i].dirty" in collapsed["src/win32/commands.rs"]:
        errors.append("Rule 138: src/win32/commands.rs IDM_FILE_SAVE_ALL must not use raw self.tabs[i].dirty")


def check_v084_linux_is_unsaved_parity_guard(errors: list[str]) -> None:
    """Rule 139: Remaining Linux hand-rolled dirty/meta_dirty checks must use LinuxTab::is_unsaved()/is_tab_unsaved, while large_file_undo_gtk preserves text-only undo baseline + meta_dirty on reload."""
    files = [
        "src/linux/window_and_tail_gtk.rs",
        "src/linux/replace_in_files_gtk.rs",
        "src/linux/workflow_ops_gtk.rs",
        "src/linux/large_file_undo_gtk.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 139: missing {rel}")
            return
        src = _strip_rust_comments(path.read_text(encoding="utf-8"))
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    required_tokens = [
        (
            "src/linux/window_and_tail_gtk.rs",
            "pub(crate) fn is_unsaved(&self) -> bool { is_tab_unsaved(self.dirty, self.meta_dirty, false) }",
        ),
        (
            "src/linux/large_file_undo_gtk.rs",
            "fn rule_139_large_file_undo_baseline_preserves_meta_dirty_on_undo(",
        ),
    ]
    for rel, token in required_tokens:
        if token not in collapsed[rel]:
            errors.append(f"Rule 139: {rel} must contain {token!r}")

    fn_checks = [
        (
            "src/linux/window_and_tail_gtk.rs",
            "pub(crate) fn should_autosave_tab(",
            ("is_tab_unsaved(dirty, meta_dirty, false)",),
            ("!dirty && !meta_dirty",),
        ),
        (
            "src/linux/window_and_tail_gtk.rs",
            "pub(crate) unsafe fn move_tab_to_new_window(",
            ("app.tabs[idx].is_unsaved()",),
            ("app.tabs[idx].dirty || app.tabs[idx].meta_dirty",),
        ),
        (
            "src/linux/replace_in_files_gtk.rs",
            'pub(crate) unsafe extern "C" fn on_replace_in_files(',
            ("t.is_unsaved()", "should_reload_tab_after_replace("),
            ("t.dirty || t.meta_dirty",),
        ),
        (
            "src/linux/workflow_ops_gtk.rs",
            "pub(crate) unsafe fn save_all_tabs(",
            ("!app.tabs[i].is_unsaved()",),
            ("!app.tabs[i].dirty && !app.tabs[i].meta_dirty",),
        ),
        (
            "src/linux/large_file_undo_gtk.rs",
            "unsafe fn seed_large_undo_before_edit(",
            ("let was_dirty = app.tabs[idx].dirty;",),
            (),
        ),
        (
            "src/linux/large_file_undo_gtk.rs",
            "pub(crate) unsafe fn finish_undo_redo_reload(",
            ("app.tabs[idx].sync_dirty();",),
            (),
        ),
    ]
    for rel, sig, must_have, must_not in fn_checks:
        body = _extract_rust_fn_body(clean[rel], sig)
        if body is None:
            errors.append(f"Rule 139: missing {sig!r} in {rel}")
            continue
        body_c = re.sub(r"\s+", " ", body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in must_have:
            if tok not in body_c:
                errors.append(f"Rule 139: {rel} {sig!r} must contain {tok!r}")
        for bad in must_not:
            if bad in body_c:
                errors.append(f"Rule 139: {rel} {sig!r} must not use hand-rolled {bad!r}")


def check_v084_linux_sync_dirty_parity_guard(errors: list[str]) -> None:
    """Rule 140: All Linux tab.dirty write sites from undo state must delegate to LinuxTab::sync_dirty(&mut self) via compute_tab_dirty."""
    linux_dir = ROOT / "src/linux"
    if not linux_dir.is_dir():
        errors.append("Rule 140: missing src/linux directory")
        return

    wt_path = linux_dir / "window_and_tail_gtk.rs"
    lfu_path = linux_dir / "large_file_undo_gtk.rs"
    if not wt_path.is_file() or not lfu_path.is_file():
        errors.append("Rule 140: missing window_and_tail_gtk.rs or large_file_undo_gtk.rs")
        return
    wt_collapsed = re.sub(
        r"\s+", " ", _strip_rust_comments(wt_path.read_text(encoding="utf-8"))
    ).replace("( ", "(").replace(", )", ")").replace(" )", ")")
    lfu_collapsed = re.sub(
        r"\s+", " ", _strip_rust_comments(lfu_path.read_text(encoding="utf-8"))
    ).replace("( ", "(").replace(", )", ")").replace(" )", ")")
    if (
        "pub(crate) fn sync_dirty(&mut self) { self.dirty = compute_tab_dirty(&self.undo, self.meta_dirty); }"
        not in lfu_collapsed
    ):
        errors.append(
            "Rule 140: src/linux/large_file_undo_gtk.rs must define LinuxTab::sync_dirty(&mut self) delegating to compute_tab_dirty(&self.undo, self.meta_dirty)"
        )
    if "fn rule_140_sync_dirty_and_is_unsaved_cover_full_truth_table(" not in wt_collapsed:
        errors.append(
            "Rule 140: src/linux/window_and_tail_gtk.rs must contain fn rule_140_sync_dirty_and_is_unsaved_cover_full_truth_table("
        )

    expected_sync_counts = {
        "src/linux/agent_tools_gtk.rs": 2,
        "src/linux/bookmark_ops_gtk.rs": 1,
        "src/linux/bracket_task_gtk.rs": 1,
        "src/linux/edit_ops_gtk.rs": 1,
        "src/linux/find_bar.rs": 2,
        "src/linux/json_fmt_gtk.rs": 1,
        "src/linux/large_file_gtk.rs": 1,
        "src/linux/large_file_undo_gtk.rs": 1,
        "src/linux/macros_gtk.rs": 1,
        "src/linux/mod.rs": 1,
        "src/linux/multicursor_gtk.rs": 1,
        "src/linux/reader_interactive.rs": 2,
        "src/linux/spellcheck_gtk.rs": 1,
        "src/linux/table_ops_gtk.rs": 1,
        "src/linux/text_ops_gtk.rs": 1,
        "src/linux/workflow_ops_gtk.rs": 1,
    }
    for rs_path in sorted(linux_dir.glob("*.rs")):
        rel = rs_path.relative_to(ROOT).as_posix()
        prod = _strip_rust_comments(rs_path.read_text(encoding="utf-8").split("#[cfg(test)]", 1)[0])
        if ".undo.is_at_saved()" in prod:
            errors.append(
                f"Rule 140: {rel} must not manually compute tab.dirty from .undo.is_at_saved() (use LinuxTab::sync_dirty())"
            )
        if rel in expected_sync_counts:
            actual = prod.count(".sync_dirty()")
            expected = expected_sync_counts[rel]
            if actual < expected:
                errors.append(
                    f"Rule 140: {rel} expected at least {expected} .sync_dirty() call(s), found {actual}"
                )


def check_v084_win32_sync_and_clear_dirty_parity_guard(errors: list[str]) -> None:
    """Rule 141: Win32 TabState must unify undo-derived dirty writes via sync_dirty() and 3-flag resets via clear_dirty() (closing the 2x2 Linux/Win32 parity matrix)."""
    win32_dir = ROOT / "src/win32"
    undo_path = ROOT / "src/core/undo.rs"
    if not win32_dir.is_dir() or not undo_path.is_file():
        errors.append("Rule 141: missing src/win32 or src/core/undo.rs")
        return

    files = [
        "src/win32/commands.rs",
        "src/win32/commands_file.rs",
        "src/win32/parity_features.rs",
        "src/win32/find_in_files_worker.rs",
        "src/win32/app_events.rs",
        "src/core/undo.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 141: missing {rel}")
            return
        src = _strip_rust_comments(path.read_text(encoding="utf-8"))
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    required_tokens = [
        (
            "src/win32/commands.rs",
            "pub(crate) fn sync_dirty(&mut self) { self.dirty = self.undo.is_dirty_with_meta(self.meta_dirty); }",
        ),
        (
            "src/win32/commands.rs",
            "pub(crate) fn clear_dirty(&mut self) { self.dirty = false; self.meta_dirty = false; self.editor_dirty = false; }",
        ),
        (
            "src/core/undo.rs",
            "fn rule_141_win32_sync_and_clear_dirty_parity_transitions(",
        ),
    ]
    for rel, token in required_tokens:
        if token not in collapsed[rel]:
            errors.append(f"Rule 141: {rel} must contain {token!r}")

    fn_checks = [
        (
            "src/win32/commands.rs",
            "fn apply_undo_snapshot(",
            ("tab.sync_dirty();",),
            ("is_dirty_with_meta(",),
        ),
        (
            "src/win32/commands_file.rs",
            "pub(crate) fn save_tab(",
            ("tab.clear_dirty();",),
            ("tab.dirty = false;",),
        ),
        (
            "src/win32/parity_features.rs",
            "pub(crate) fn on_auto_save_timer(",
            ("tab.clear_dirty();",),
            ("tab.dirty = false;",),
        ),
        (
            "src/win32/parity_features.rs",
            "pub(crate) fn reload_active_tab_from_disk(",
            ("tab.clear_dirty();",),
            ("tab.dirty = false;",),
        ),
        (
            "src/win32/find_in_files_worker.rs",
            "pub(crate) fn reload_clean_tabs_after_replace(",
            ("tab.clear_dirty();",),
            ("tab.dirty = false;",),
        ),
        (
            "src/win32/app_events.rs",
            "fn handle_close(",
            ("state.tabs[i].clear_dirty();",),
            ("state.tabs[i].dirty = false;",),
        ),
    ]
    for rel, sig, must_have, must_not in fn_checks:
        body = _extract_rust_fn_body(clean[rel], sig)
        if body is None:
            errors.append(f"Rule 141: missing {sig!r} in {rel}")
            continue
        body_c = re.sub(r"\s+", " ", body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in must_have:
            if tok not in body_c:
                errors.append(f"Rule 141: {rel} {sig!r} must contain {tok!r}")
        for bad in must_not:
            if bad in body_c:
                errors.append(f"Rule 141: {rel} {sig!r} must not use raw {bad!r} (use sync_dirty/clear_dirty)")

    for rs_path in sorted(win32_dir.glob("*.rs")):
        rel = rs_path.relative_to(ROOT).as_posix()
        prod = _strip_rust_comments(rs_path.read_text(encoding="utf-8").split("#[cfg(test)]", 1)[0])
        if ".undo.is_at_saved()" in prod:
            errors.append(
                f"Rule 141: {rel} must not manually compute tab.dirty from .undo.is_at_saved() (use TabState::sync_dirty())"
            )


def check_v084_linux_clear_dirty_parity_guard(errors: list[str]) -> None:
    """Rule 142: LinuxTab must unify all 2-flag dirty resets via clear_dirty(&mut self) (mirroring Win32 TabState::clear_dirty)."""
    linux_dir = ROOT / "src/linux"
    if not linux_dir.is_dir():
        errors.append("Rule 142: missing src/linux")
        return

    files = [
        "src/linux/large_file_undo_gtk.rs",
        "src/linux/actions.rs",
        "src/linux/reader_interactive.rs",
        "src/linux/watch_and_compare_gtk.rs",
        "src/linux/window_and_tail_gtk.rs",
        "src/linux/workflow_ops_gtk.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 142: missing {rel}")
            return
        src = _strip_rust_comments(path.read_text(encoding="utf-8"))
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    clear_body = _extract_rust_fn_body(clean["src/linux/large_file_undo_gtk.rs"], "pub(crate) fn clear_dirty(&mut self)")
    if clear_body is None:
        errors.append("Rule 142: src/linux/large_file_undo_gtk.rs must define pub(crate) fn clear_dirty(&mut self)")
    else:
        clear_c = re.sub(r"\s+", " ", clear_body)
        for req in ("self.dirty = false;", "self.meta_dirty = false;"):
            if req not in clear_c:
                errors.append(f"Rule 142: LinuxTab::clear_dirty() must contain {req!r}")

    if "fn rule_142_linux_clear_dirty_symmetry_and_transitions(" not in collapsed["src/linux/large_file_undo_gtk.rs"]:
        errors.append(
            "Rule 142: src/linux/large_file_undo_gtk.rs must contain fn rule_142_linux_clear_dirty_symmetry_and_transitions("
        )

    fn_checks = [
        (
            "src/linux/actions.rs",
            "pub(crate) unsafe extern \"C\" fn on_delete_event(",
            ("tab.clear_dirty();",),
            ("tab.dirty = false;", "tab.meta_dirty = false;"),
        ),
        (
            "src/linux/reader_interactive.rs",
            "pub(crate) unsafe fn save_active_tab(",
            ("app.tabs[idx].clear_dirty();",),
            ("app.tabs[idx].dirty = false;", "app.tabs[idx].meta_dirty = false;"),
        ),
        (
            "src/linux/watch_and_compare_gtk.rs",
            "pub(crate) unsafe fn reload_tab_from_disk_inner(",
            ("tab.clear_dirty();",),
            ("tab.dirty = false;", "tab.meta_dirty = false;"),
        ),
        (
            "src/linux/window_and_tail_gtk.rs",
            "unsafe fn autosave_dirty_tabs(",
            ("app.tabs[i].clear_dirty();",),
            ("app.tabs[i].dirty = false;", "app.tabs[i].meta_dirty = false;"),
        ),
        (
            "src/linux/workflow_ops_gtk.rs",
            "pub(crate) unsafe fn save_all_tabs(",
            ("app.tabs[i].clear_dirty();",),
            ("app.tabs[i].dirty = false;", "app.tabs[i].meta_dirty = false;"),
        ),
    ]
    for rel, sig, must_have, must_not in fn_checks:
        body = _extract_rust_fn_body(clean[rel], sig)
        if body is None:
            errors.append(f"Rule 142: missing {sig!r} in {rel}")
            continue
        body_c = re.sub(r"\s+", " ", body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in must_have:
            if tok not in body_c:
                errors.append(f"Rule 142: {rel} {sig!r} must contain {tok!r}")
        for bad in must_not:
            if bad in body_c:
                errors.append(f"Rule 142: {rel} {sig!r} must not use raw {bad!r} (use clear_dirty())")

    for rs_path in sorted(linux_dir.rglob("*.rs")):
        rel = rs_path.relative_to(ROOT).as_posix()
        if rel == "src/linux/large_file_undo_gtk.rs":
            continue
        prod = _strip_rust_comments(rs_path.read_text(encoding="utf-8").split("#[cfg(test)]", 1)[0])
        if re.search(r"\.(?:dirty|meta_dirty)\s*=\s*false\b", prod):
            errors.append(
                f"Rule 142: {rel} must not manually reset .dirty or .meta_dirty to false (use LinuxTab::clear_dirty())"
            )


def check_v084_cross_platform_mark_meta_dirty_parity_guard(errors: list[str]) -> None:
    """Rule 143: LinuxTab and Win32 TabState must unify Encoding/EOL metadata dirty writes via mark_meta_dirty(&mut self) (closing the full 4x2 dirty-state lifecycle)."""
    linux_dir = ROOT / "src/linux"
    win32_dir = ROOT / "src/win32"
    if not linux_dir.is_dir() or not win32_dir.is_dir():
        errors.append("Rule 143: missing src/linux or src/win32")
        return

    files = [
        "src/linux/large_file_undo_gtk.rs",
        "src/linux/encoding_eol_about_gtk.rs",
        "src/linux/outline_and_bookmarks_gtk.rs",
        "src/win32/commands.rs",
        "src/core/undo.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 143: missing {rel}")
            return
        src = _strip_rust_comments(path.read_text(encoding="utf-8"))
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    for rel, struct_name in (
        ("src/linux/large_file_undo_gtk.rs", "LinuxTab"),
        ("src/win32/commands.rs", "TabState"),
    ):
        body = _extract_rust_fn_body(clean[rel], "pub(crate) fn mark_meta_dirty(&mut self)")
        if body is None:
            errors.append(f"Rule 143: {rel} must define pub(crate) fn mark_meta_dirty(&mut self) on {struct_name}")
        else:
            body_c = re.sub(r"\s+", " ", body)
            for req in ("self.meta_dirty = true;", "self.dirty = true;"):
                if req not in body_c:
                    errors.append(f"Rule 143: {struct_name}::mark_meta_dirty() in {rel} must contain {req!r}")

    if "fn rule_143_mark_meta_dirty_4x2_lifecycle_parity(" not in collapsed["src/core/undo.rs"]:
        errors.append("Rule 143: src/core/undo.rs must contain fn rule_143_mark_meta_dirty_4x2_lifecycle_parity(")

    fn_checks = [
        (
            "src/linux/encoding_eol_about_gtk.rs",
            "pub(crate) unsafe fn set_encoding_active(",
            ("app.tabs[idx].mark_meta_dirty();",),
            ("app.tabs[idx].meta_dirty = true;",),
        ),
        (
            "src/linux/encoding_eol_about_gtk.rs",
            "pub(crate) unsafe fn set_line_ending_active(",
            ("app.tabs[idx].mark_meta_dirty();",),
            ("app.tabs[idx].meta_dirty = true;",),
        ),
        (
            "src/linux/outline_and_bookmarks_gtk.rs",
            "pub(crate) unsafe fn cycle_encoding_active(",
            ("app.tabs[idx].mark_meta_dirty();",),
            ("app.tabs[idx].meta_dirty = true;",),
        ),
        (
            "src/linux/outline_and_bookmarks_gtk.rs",
            "pub(crate) unsafe fn cycle_line_ending_active(",
            ("app.tabs[idx].mark_meta_dirty();",),
            ("app.tabs[idx].meta_dirty = true;",),
        ),
        (
            "src/win32/commands.rs",
            "fn mark_tab_meta_dirty(",
            ("self.tab_mut().mark_meta_dirty();",),
            ("tab.meta_dirty = true;",),
        ),
    ]
    for rel, sig, must_have, must_not in fn_checks:
        body = _extract_rust_fn_body(clean[rel], sig)
        if body is None:
            errors.append(f"Rule 143: missing {sig!r} in {rel}")
            continue
        body_c = re.sub(r"\s+", " ", body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in must_have:
            if tok not in body_c:
                errors.append(f"Rule 143: {rel} {sig!r} must contain {tok!r}")
        for bad in must_not:
            if bad in body_c:
                errors.append(f"Rule 143: {rel} {sig!r} must not use raw {bad!r} (use mark_meta_dirty())")

    for scan_dir in (linux_dir, win32_dir):
        for rs_path in sorted(scan_dir.rglob("*.rs")):
            rel = rs_path.relative_to(ROOT).as_posix()
            prod = _strip_rust_comments(rs_path.read_text(encoding="utf-8").split("#[cfg(test)]", 1)[0])
            if rel in ("src/linux/large_file_undo_gtk.rs", "src/win32/commands.rs"):
                helper_body = _extract_rust_fn_body(prod, "pub(crate) fn mark_meta_dirty(&mut self)")
                if helper_body:
                    prod = prod.replace(helper_body, "", 1)
            if re.search(r"\.meta_dirty\s*=\s*true\b", prod):
                errors.append(
                    f"Rule 143: {rel} must not manually set .meta_dirty = true outside mark_meta_dirty(&mut self)"
                )


def check_v084_core_save_reload_parity_guard(errors: list[str]) -> None:
    """Rule 144: Shared src/core/file_watch.rs helpers must unify Linux/Win32 save title derivation, lossless auto-save encoding, and reload undo reset."""
    files = [
        "src/core/file_watch.rs",
        "src/linux/reader_interactive.rs",
        "src/linux/window_and_tail_gtk.rs",
        "src/linux/watch_and_compare_gtk.rs",
        "src/win32/commands_file.rs",
        "src/win32/parity_features.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 144: missing {rel}")
            return
        src = _strip_rust_comments(path.read_text(encoding="utf-8"))
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    core_src = collapsed["src/core/file_watch.rs"]
    for tok in (
        "pub fn saved_tab_title(path: &str) -> String",
        "pub fn encode_lossless_save_bytes(",
        "pub fn reset_undo_for_reload(",
        "#[test] fn rule_144_core_save_reload_helpers_parity(",
    ):
        if tok not in core_src:
            errors.append(f"Rule 144: src/core/file_watch.rs must define {tok!r}")

    fn_checks = [
        (
            "src/linux/reader_interactive.rs",
            "pub(crate) unsafe fn save_active_tab(",
            ("saved_tab_title(&path)",),
            (".file_name()",),
        ),
        (
            "src/win32/commands_file.rs",
            "pub(crate) fn save_tab(",
            ("saved_tab_title(&path)",),
            (".file_name()",),
        ),
        (
            "src/linux/window_and_tail_gtk.rs",
            "unsafe fn autosave_dirty_tabs(",
            ("encode_lossless_save_bytes(",),
            ("encode_bytes(",),
        ),
        (
            "src/win32/parity_features.rs",
            "pub(crate) fn on_auto_save_timer(",
            ("encode_lossless_save_bytes(",),
            ("encode_bytes(",),
        ),
        (
            "src/linux/watch_and_compare_gtk.rs",
            "pub(crate) unsafe fn reload_tab_from_disk_inner(",
            ("reset_undo_for_reload(",),
            ("new_undo_stack(",),
        ),
        (
            "src/win32/parity_features.rs",
            "pub(crate) fn reload_active_tab_from_disk(",
            ("reset_undo_for_reload(",),
            (".undo.reset(",),
        ),
    ]
    for rel, sig, must_have, must_not in fn_checks:
        body = _extract_rust_fn_body(clean[rel], sig)
        if body is None:
            errors.append(f"Rule 144: missing {sig!r} in {rel}")
            continue
        body_c = re.sub(r"\s+", " ", body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in must_have:
            if tok not in body_c:
                errors.append(f"Rule 144: {rel} {sig!r} must call {tok!r}")
        for bad in must_not:
            if bad in body_c:
                errors.append(f"Rule 144: {rel} {sig!r} must not duplicate {bad!r} (use shared src/core/file_watch.rs helper)")


def check_v084_linux_watch_reload_helper_extraction_guard(errors: list[str]) -> None:
    """Rule 145: Extract Linux disk-reload decode helper into disk_diff_gtk.rs for watch_and_compare_gtk.rs LOC headroom (<= 580L) and tighten Rule 144 core save/reload test assertions."""
    disk_diff_path = ROOT / "src/linux/disk_diff_gtk.rs"
    watch_path = ROOT / "src/linux/watch_and_compare_gtk.rs"
    core_path = ROOT / "src/core/file_watch.rs"
    for rel, p in (
        ("src/linux/disk_diff_gtk.rs", disk_diff_path),
        ("src/linux/watch_and_compare_gtk.rs", watch_path),
        ("src/core/file_watch.rs", core_path),
    ):
        if not p.is_file():
            errors.append(f"Rule 145: missing {rel}")
            return

    disk_raw = disk_diff_path.read_text(encoding="utf-8")
    watch_raw = watch_path.read_text(encoding="utf-8")
    core_raw = core_path.read_text(encoding="utf-8")

    watch_lines = len(watch_raw.splitlines())
    if watch_lines > 580:
        errors.append(
            f"Rule 145: src/linux/watch_and_compare_gtk.rs has {watch_lines} lines (must be <= 580 for healthy LOC headroom)"
        )

    disk_c = re.sub(r"\s+", " ", _strip_rust_comments(disk_raw)).replace("( ", "(").replace(", )", ")").replace(" )", ")")
    for tok in (
        "pub(crate) fn read_and_decode_for_reload(",
        "#[test] fn rule_145_read_and_decode_for_reload_parity(",
    ):
        if tok not in disk_c:
            errors.append(f"Rule 145: src/linux/disk_diff_gtk.rs must define {tok!r}")

    watch_clean = _strip_rust_comments(watch_raw)
    reload_body = _extract_rust_fn_body(watch_clean, "pub(crate) unsafe fn reload_tab_from_disk_inner(")
    if reload_body is None:
        errors.append("Rule 145: missing reload_tab_from_disk_inner in src/linux/watch_and_compare_gtk.rs")
    else:
        reload_c = re.sub(r"\s+", " ", reload_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "read_and_decode_for_reload(" not in reload_c:
            errors.append("Rule 145: reload_tab_from_disk_inner must delegate decoding to read_and_decode_for_reload(")
        for bad in ("fs::read(", "try_extract_onenote("):
            if bad in reload_c:
                errors.append(f"Rule 145: reload_tab_from_disk_inner must not inline {bad!r} (moved to disk_diff_gtk::read_and_decode_for_reload)")

    core_clean = _strip_rust_comments(core_raw)
    r144_body = _extract_rust_fn_body(core_clean, "fn rule_144_core_save_reload_helpers_parity(")
    if r144_body is None:
        errors.append("Rule 145: missing fn rule_144_core_save_reload_helpers_parity in src/core/file_watch.rs")
    else:
        r144_c = re.sub(r"\s+", " ", r144_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in (
            'saved_tab_title("")',
            'Some("日本語 🚀".as_bytes().to_vec())',
            'assert_eq!(undo.undo(), Some("reloaded"))',
        ):
            if tok not in r144_c:
                errors.append(f"Rule 145: rule_144_core_save_reload_helpers_parity must assert {tok!r}")


def check_v084_core_reload_decode_parity_guard(errors: list[str]) -> None:
    """Rule 146: Shared ReloadDecoded + read_and_decode_for_reload in src/core/file_watch.rs must unify Linux and Win32 disk-reload decoding (OneNote, forced encoding, fs read-only, embedded NUL)."""
    files = [
        "src/core/file_watch.rs",
        "src/linux/disk_diff_gtk.rs",
        "src/linux/watch_and_compare_gtk.rs",
        "src/win32/parity_features.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 146: missing {rel}")
            return
        src = _strip_rust_comments(path.read_text(encoding="utf-8"))
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    core_c = collapsed["src/core/file_watch.rs"]
    for tok in (
        "pub struct ReloadDecoded",
        "pub fn read_and_decode_for_reload(",
        "-> Result<ReloadDecoded, String>",
        "#[test] fn rule_146_core_reload_decode_parity(",
    ):
        if tok not in core_c:
            errors.append(f"Rule 146: src/core/file_watch.rs must define {tok!r}")

    r146_body = _extract_rust_fn_body(clean["src/core/file_watch.rs"], "fn rule_146_core_reload_decode_parity(")
    if r146_body is None:
        errors.append("Rule 146: missing fn rule_146_core_reload_decode_parity in src/core/file_watch.rs")
    else:
        r146_c = re.sub(r"\s+", " ", r146_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in (
            "Some(Encoding::Ansi)",
            r"\0",
            "set_readonly(true)",
            "broken.one",
            'starts_with("Reload failed (")',
            '.contains("does_not_exist.txt")',
        ):
            if tok not in r146_c:
                errors.append(f"Rule 146: rule_146_core_reload_decode_parity must cover {tok!r}")

    disk_body = _extract_rust_fn_body(clean["src/linux/disk_diff_gtk.rs"], "pub(crate) fn read_and_decode_for_reload(")
    if disk_body is None:
        errors.append("Rule 146: missing read_and_decode_for_reload in src/linux/disk_diff_gtk.rs")
    else:
        disk_c = re.sub(r"\s+", " ", disk_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "notezero::core::file_watch::read_and_decode_for_reload(" not in disk_c:
            errors.append("Rule 146: src/linux/disk_diff_gtk.rs read_and_decode_for_reload must delegate to notezero::core::file_watch::read_and_decode_for_reload(")
        for bad in ("fs::read(", "try_extract_onenote("):
            if bad in disk_c:
                errors.append(f"Rule 146: src/linux/disk_diff_gtk.rs read_and_decode_for_reload must not inline {bad!r}")

    watch_body = _extract_rust_fn_body(clean["src/linux/watch_and_compare_gtk.rs"], "pub(crate) unsafe fn reload_tab_from_disk_inner(")
    if watch_body is None:
        errors.append("Rule 146: missing reload_tab_from_disk_inner in src/linux/watch_and_compare_gtk.rs")
    else:
        watch_c = re.sub(r"\s+", " ", watch_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "ReloadDecoded {" not in watch_c and "decoded.read_only" not in watch_c:
            errors.append("Rule 146: reload_tab_from_disk_inner must consume named ReloadDecoded struct fields")

    win_body = _extract_rust_fn_body(clean["src/win32/parity_features.rs"], "pub(crate) fn reload_active_tab_from_disk(")
    if win_body is None:
        errors.append("Rule 146: missing reload_active_tab_from_disk in src/win32/parity_features.rs")
    else:
        win_c = re.sub(r"\s+", " ", win_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in (
            "read_and_decode_for_reload(",
            "preserve_read_only_on_reload(tab.read_only, decoded.read_only)",
        ):
            if tok not in win_c:
                errors.append(f"Rule 146: src/win32/parity_features.rs reload_active_tab_from_disk must include {tok!r}")
        for bad in ("fs::read(", "fast_decode_owned("):
            if bad in win_c:
                errors.append(f"Rule 146: src/win32/parity_features.rs reload_active_tab_from_disk must not inline {bad!r} (use shared core::file_watch::read_and_decode_for_reload)")


def check_v084_win32_rif_reload_and_cursor_boundary_parity_guard(errors: list[str]) -> None:
    """Rule 147: Win32 Replace-in-Files reload must match Linux pre-read FileStamp + shared read_and_decode_for_reload + large-file undo reset + read_only parity, and both Win32 reload paths must clamp cursors via shared clamp_cursor_to_char_boundary."""
    files = [
        "src/core/file_watch.rs",
        "src/win32/find_in_files_worker.rs",
        "src/win32/parity_features.rs",
    ]
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 147: missing {rel}")
            return
        src = _strip_rust_comments(path.read_text(encoding="utf-8"))
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    core_c = collapsed["src/core/file_watch.rs"]
    for tok in (
        "pub fn clamp_cursor_to_char_boundary(text: &str, cursor_byte: usize) -> usize",
        "#[test] fn rule_147_clamp_cursor_to_char_boundary_parity(",
    ):
        if tok not in core_c:
            errors.append(f"Rule 147: src/core/file_watch.rs must define {tok!r}")

    r147_body = _extract_rust_fn_body(clean["src/core/file_watch.rs"], "fn rule_147_clamp_cursor_to_char_boundary_parity(")
    if r147_body is None:
        errors.append("Rule 147: missing fn rule_147_clamp_cursor_to_char_boundary_parity in src/core/file_watch.rs")
    else:
        r147_c = re.sub(r"\s+", " ", r147_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in ('clamp_cursor_to_char_boundary("",', '"café"', '"日本語"', '"a🚀b"'):
            if tok not in r147_c:
                errors.append(f"Rule 147: rule_147_clamp_cursor_to_char_boundary_parity must cover {tok!r}")

    rif_body = _extract_rust_fn_body(clean["src/win32/find_in_files_worker.rs"], "pub(crate) fn reload_clean_tabs_after_replace(")
    if rif_body is None:
        errors.append("Rule 147: missing reload_clean_tabs_after_replace in src/win32/find_in_files_worker.rs")
    else:
        rif_c = re.sub(r"\s+", " ", rif_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in (
            "FileStamp::read_from_path(p)",
            "read_and_decode_for_reload(p, None)",
            "tab.read_only = decoded.read_only",
            "is_large_file(decoded.text.len())",
            "reset_undo_for_reload(&mut tab.undo, &decoded.text,",
            "clamp_cursor_to_char_boundary(&tab.text, tab.cursor_byte)",
        ):
            if tok not in rif_c:
                errors.append(f"Rule 147: reload_clean_tabs_after_replace must include {tok!r}")
        stamp_idx = rif_c.find("FileStamp::read_from_path(p)")
        decode_idx = rif_c.find("read_and_decode_for_reload(p, None)")
        if stamp_idx != -1 and decode_idx != -1 and stamp_idx > decode_idx:
            errors.append("Rule 147: reload_clean_tabs_after_replace must capture FileStamp::read_from_path(p) BEFORE read_and_decode_for_reload(p, None) to avoid TOCTOU races")
        for bad in ("fs::read(", "decode_bytes(", ".undo.reset("):
            if bad in rif_c:
                errors.append(f"Rule 147: reload_clean_tabs_after_replace must not inline {bad!r}")

    win_body = _extract_rust_fn_body(clean["src/win32/parity_features.rs"], "pub(crate) fn reload_active_tab_from_disk(")
    if win_body is None:
        errors.append("Rule 147: missing reload_active_tab_from_disk in src/win32/parity_features.rs")
    else:
        win_c = re.sub(r"\s+", " ", win_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "clamp_cursor_to_char_boundary(&tab.text, tab.cursor_byte)" not in win_c:
            errors.append("Rule 147: reload_active_tab_from_disk must clamp cursor via clamp_cursor_to_char_boundary(&tab.text, tab.cursor_byte)")
        if "tab.cursor_byte.min(tab.text.len())" in win_c:
            errors.append("Rule 147: reload_active_tab_from_disk must not use raw byte-only tab.cursor_byte.min(tab.text.len())")


def check_v084_win32_print_extract_and_reload_polish_guard(errors: list[str]) -> None:
    """Rule 148: Extract Win32 print export into print_win32.rs (parity_features.rs <= 500L), deduplicate clamp_cursor_to_char_boundary via code_assist::clamp_char_boundary, guard pre_read_stamp on tab.file_stamp, and add fold.unfold_all() parity in reload_active_tab_from_disk."""
    files = [
        "src/core/file_watch.rs",
        "src/win32/mod.rs",
        "src/win32/parity_features.rs",
        "src/win32/print_win32.rs",
        "src/win32/find_in_files_worker.rs",
    ]
    raw: dict[str, str] = {}
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 148: missing {rel}")
            return
        src_raw = path.read_text(encoding="utf-8")
        raw[rel] = src_raw
        src = _strip_rust_comments(src_raw)
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    pf_lines = len(raw["src/win32/parity_features.rs"].splitlines())
    if pf_lines > 500:
        errors.append(
            f"Rule 148: src/win32/parity_features.rs has {pf_lines} lines (must be <= 500 for healthy LOC headroom)"
        )

    if "pub mod print_win32;" not in collapsed["src/win32/mod.rs"]:
        errors.append("Rule 148: src/win32/mod.rs must declare 'pub mod print_win32;'")

    print_c = collapsed["src/win32/print_win32.rs"]
    for tok in (
        "pub(crate) fn print_active_tab(",
        "fn cleanup_stale_print_files(dir: &Path)",
        ".create_new(true)",
    ):
        if tok not in print_c:
            errors.append(f"Rule 148: src/win32/print_win32.rs must contain {tok!r}")

    pf_c = collapsed["src/win32/parity_features.rs"]
    for bad in ("fn print_active_tab(", "fn private_print_dir(", "fn cleanup_stale_print_files("):
        if bad in pf_c:
            errors.append(f"Rule 148: src/win32/parity_features.rs must not define {bad!r} (extracted to print_win32.rs)")

    reload_body = _extract_rust_fn_body(clean["src/win32/parity_features.rs"], "pub(crate) fn reload_active_tab_from_disk(")
    if reload_body is None:
        errors.append("Rule 148: missing reload_active_tab_from_disk in src/win32/parity_features.rs")
    else:
        reload_c = re.sub(r"\s+", " ", reload_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "tab.fold.unfold_all();" not in reload_c:
            errors.append("Rule 148: reload_active_tab_from_disk must call tab.fold.unfold_all(); for Linux/RIF fold parity")

    clamp_body = _extract_rust_fn_body(clean["src/core/file_watch.rs"], "pub fn clamp_cursor_to_char_boundary(")
    if clamp_body is None:
        errors.append("Rule 148: missing clamp_cursor_to_char_boundary in src/core/file_watch.rs")
    else:
        clamp_c = re.sub(r"\s+", " ", clamp_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "crate::core::code_assist::clamp_char_boundary(text, cursor_byte)" not in clamp_c:
            errors.append("Rule 148: clamp_cursor_to_char_boundary must delegate to crate::core::code_assist::clamp_char_boundary(text, cursor_byte)")
        if "is_char_boundary(" in clamp_c:
            errors.append("Rule 148: clamp_cursor_to_char_boundary must not duplicate the is_char_boundary loop")

    r147_body = _extract_rust_fn_body(clean["src/core/file_watch.rs"], "fn rule_147_clamp_cursor_to_char_boundary_parity(")
    if r147_body is None:
        errors.append("Rule 148: missing rule_147_clamp_cursor_to_char_boundary_parity in src/core/file_watch.rs")
    else:
        r147_c = re.sub(r"\s+", " ", r147_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in ("usize::MAX", "is_char_boundary("):
            if tok not in r147_c:
                errors.append(f"Rule 148: rule_147_clamp_cursor_to_char_boundary_parity must assert {tok!r}")

    rif_body = _extract_rust_fn_body(clean["src/win32/find_in_files_worker.rs"], "pub(crate) fn reload_clean_tabs_after_replace(")
    if rif_body is None:
        errors.append("Rule 148: missing reload_clean_tabs_after_replace in src/win32/find_in_files_worker.rs")
    else:
        rif_c = re.sub(r"\s+", " ", rif_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "if let Some(st) = pre_read_stamp { tab.file_stamp = Some(st); }" not in rif_c:
            errors.append("Rule 148: reload_clean_tabs_after_replace must guard pre_read_stamp with 'if let Some(st) = pre_read_stamp { tab.file_stamp = Some(st); }'")
        if "tab.file_stamp = pre_read_stamp;" in rif_c:
            errors.append("Rule 148: reload_clean_tabs_after_replace must not unconditionally overwrite tab.file_stamp = pre_read_stamp;")


def check_v084_win32_commands_extract_and_focus_tokens_guard(errors: list[str]) -> None:
    """Rule 149: Extract Win32 editor notifications & find/selection helpers into commands_editor.rs (commands.rs <= 500L) and move GTK Focus Mode dim colors into core::design_tokens::focus_dim_hex."""
    files = [
        "src/win32/mod.rs",
        "src/win32/commands.rs",
        "src/win32/commands_editor.rs",
        "src/core/design_tokens.rs",
        "src/linux/focus_and_goto_gtk.rs",
    ]
    raw: dict[str, str] = {}
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 149: missing {rel}")
            return
        src_raw = path.read_text(encoding="utf-8")
        raw[rel] = src_raw
        src = _strip_rust_comments(src_raw)
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    cmd_lines = len(raw["src/win32/commands.rs"].splitlines())
    if cmd_lines > 500:
        errors.append(
            f"Rule 149: src/win32/commands.rs has {cmd_lines} lines (must be <= 500 for healthy LOC headroom)"
        )

    if "pub mod commands_editor;" not in collapsed["src/win32/mod.rs"]:
        errors.append("Rule 149: src/win32/mod.rs must declare 'pub mod commands_editor;'")

    ce_c = collapsed["src/win32/commands_editor.rs"]
    for tok in (
        "pub(crate) fn set_editor_selection(",
        "pub(crate) fn run_find(",
        "pub(crate) fn handle_editor_notification(",
    ):
        if tok not in ce_c:
            errors.append(f"Rule 149: src/win32/commands_editor.rs must define {tok!r}")

    cmd_c = collapsed["src/win32/commands.rs"]
    hc_body = _extract_rust_fn_body(
        clean["src/win32/commands.rs"],
        "pub(crate) fn handle_command(",
    )
    if hc_body is None:
        errors.append("Rule 149: missing pub(crate) fn handle_command in src/win32/commands.rs")
    else:
        hc_c = re.sub(r"\s+", " ", hc_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "if self.handle_editor_notification(cmd_id, notify) { return; }" not in hc_c:
            errors.append(
                "Rule 149: src/win32/commands.rs::handle_command must delegate editor notifications via 'if self.handle_editor_notification(cmd_id, notify) { return; }'"
            )
    for bad in (
        "fn set_editor_selection(",
        "fn run_find(",
        "fn handle_editor_notification(",
    ):
        if bad in cmd_c:
            errors.append(f"Rule 149: src/win32/commands.rs must not define {bad!r} (extracted to commands_editor.rs)")

    dt_c = collapsed["src/core/design_tokens.rs"]
    for tok in (
        "pub const fn focus_dim_hex(",
        "#[test] fn rule_149_focus_dim_hex_tokens(",
    ):
        if tok not in dt_c:
            errors.append(f"Rule 149: src/core/design_tokens.rs must define {tok!r}")

    focus_body = _extract_rust_fn_body(
        clean["src/linux/focus_and_goto_gtk.rs"],
        "pub(crate) fn focus_dim_tag_and_color(",
    )
    if focus_body is None:
        errors.append("Rule 149: missing focus_dim_tag_and_color in src/linux/focus_and_goto_gtk.rs")
    else:
        focus_c = re.sub(r"\s+", " ", focus_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "focus_dim_hex(theme)" not in focus_c:
            errors.append("Rule 149: focus_dim_tag_and_color must delegate dim color lookup to focus_dim_hex(theme)")
    if re.search(r"#[0-9a-fA-F]{3,8}\b", clean["src/linux/focus_and_goto_gtk.rs"]):
        errors.append("Rule 149: src/linux/focus_and_goto_gtk.rs must not contain hardcoded hex color literals")


def check_v084_linux_print_cups_extract_and_r149_polish_guard(errors: list[str]) -> None:
    """Rule 150: Extract Linux CUPS/xdg-open runner into print_cups_gtk.rs (print_gtk.rs <= 500L, Rule 85 '--' guard preserved) and fold in Rule 149 focus-mode test polish."""
    files = [
        "src/linux/mod.rs",
        "src/linux/print_gtk.rs",
        "src/linux/print_cups_gtk.rs",
        "src/linux/focus_and_goto_gtk.rs",
    ]
    raw: dict[str, str] = {}
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 150: missing {rel}")
            return
        src_raw = path.read_text(encoding="utf-8")
        raw[rel] = src_raw
        src = _strip_rust_comments(src_raw)
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    pg_lines = len(raw["src/linux/print_gtk.rs"].splitlines())
    if pg_lines > 500:
        errors.append(
            f"Rule 150: src/linux/print_gtk.rs has {pg_lines} lines (must be <= 500 for healthy LOC headroom)"
        )

    if "mod print_cups_gtk;" not in collapsed["src/linux/mod.rs"]:
        errors.append("Rule 150: src/linux/mod.rs must declare 'mod print_cups_gtk;'")

    cups_c = collapsed["src/linux/print_cups_gtk.rs"]
    for tok in (
        "pub(crate) fn discover_cups_printers(",
        "pub(crate) fn submit_pdf_to_cups(",
        "pub(crate) unsafe fn preview_pdf_bytes(",
        "#[test] fn rule_150_run_command_with_timeout_handles_success_and_missing_binary(",
    ):
        if tok not in cups_c:
            errors.append(f"Rule 150: src/linux/print_cups_gtk.rs must define {tok!r}")
    preview_body = _extract_rust_fn_body(
        clean["src/linux/print_cups_gtk.rs"],
        "pub(crate) unsafe fn preview_pdf_bytes(",
    )
    if preview_body is None:
        errors.append("Rule 150: missing preview_pdf_bytes in src/linux/print_cups_gtk.rs")
    else:
        preview_c = re.sub(r"\s+", " ", preview_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if '.arg("--")' in preview_c:
            errors.append("Rule 150: preview_pdf_bytes in src/linux/print_cups_gtk.rs must not pass '--' to xdg-open (Rule 85)")

    pg_c = collapsed["src/linux/print_gtk.rs"]
    for tok in (
        "print_cups_gtk::discover_cups_printers()",
        "print_cups_gtk::submit_pdf_to_cups(",
        "print_cups_gtk::preview_pdf_bytes(",
    ):
        if tok not in pg_c:
            errors.append(f"Rule 150: src/linux/print_gtk.rs must delegate to {tok!r}")
    for bad in (
        "fn run_command_with_timeout(",
        "fn discover_cups_printers(",
        "fn submit_pdf_to_cups(",
        "fn preview_pdf_bytes(",
    ):
        if bad in pg_c:
            errors.append(
                f"Rule 150: src/linux/print_gtk.rs must not define {bad!r} (extracted to print_cups_gtk.rs)"
            )

    focus_test = _extract_rust_fn_body(
        clean["src/linux/focus_and_goto_gtk.rs"],
        "fn focus_mode_state_toggles_and_theme_colors_are_distinct(",
    )
    if focus_test is None:
        errors.append("Rule 150: missing focus_mode_state_toggles_and_theme_colors_are_distinct in src/linux/focus_and_goto_gtk.rs")
    else:
        ft_c = re.sub(r"\s+", " ", focus_test).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in (
            "focus_dim_tag_and_color(ThemeMode::System)",
            "assert_eq!((tl, cl), (ts, cs));",
            "assert_ne!(cd, cp);",
        ):
            if tok not in ft_c:
                errors.append(f"Rule 150: focus_mode_state_toggles_and_theme_colors_are_distinct must assert {tok!r}")


def check_v084_linux_mod_tab_open_extract_and_r150_polish_guard(errors: list[str]) -> None:
    """Rule 151: Extract Linux tab-construction, read-only/NUL open classification, and IPC/benchmark callbacks into tab_open_gtk.rs (mod.rs <= 500L) and fold in Rule 150 Axis 2 guard polish."""
    files = [
        "src/linux/mod.rs",
        "src/linux/tab_open_gtk.rs",
    ]
    raw: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 151: missing {rel}")
            return
        src_raw = path.read_text(encoding="utf-8")
        raw[rel] = src_raw
        src = _strip_rust_comments(src_raw)
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    mod_lines = len(raw["src/linux/mod.rs"].splitlines())
    if mod_lines > 500:
        errors.append(
            f"Rule 151: src/linux/mod.rs has {mod_lines} lines (must be <= 500 for healthy LOC headroom)"
        )

    mod_c = collapsed["src/linux/mod.rs"]
    if "mod tab_open_gtk;" not in mod_c:
        errors.append("Rule 151: src/linux/mod.rs must declare 'mod tab_open_gtk;'")

    to_c = collapsed["src/linux/tab_open_gtk.rs"]
    for tok in (
        "pub(crate) fn tab_title_from_path(",
        "pub(crate) fn classify_open_read_only(",
        "pub(crate) unsafe fn create_tab_views(",
        "pub(crate) fn build_linux_tab(",
        "pub(crate) unsafe fn read_file_bytes_or_notice(",
        "pub(crate) unsafe fn pack_and_append_tab_page(",
        "pub(crate) unsafe fn finalize_opened_tab(",
        "pub(crate) unsafe fn build_window_and_header(",
        "pub(crate) unsafe fn connect_header_and_panel_signals(",
        'pub(crate) unsafe extern "C" fn on_ipc_tick(',
        'pub(crate) unsafe extern "C" fn on_benchmark_quit(',
        "#[test] fn rule_151_tab_title_from_path_handles_normal_and_missing_names(",
        "#[test] fn rule_151_classify_open_read_only_covers_nul_fs_ro_onenote_and_clean(",
    ):
        if tok not in to_c:
            errors.append(f"Rule 151: src/linux/tab_open_gtk.rs must define {tok!r}")

    for tok in (
        "tab_open_gtk::tab_title_from_path(",
        "tab_open_gtk::classify_open_read_only(",
        "tab_open_gtk::create_tab_views(",
        "tab_open_gtk::build_linux_tab(",
        "tab_open_gtk::read_file_bytes_or_notice(",
        "tab_open_gtk::pack_and_append_tab_page(",
        "tab_open_gtk::finalize_opened_tab(",
        "tab_open_gtk::build_window_and_header(",
        "tab_open_gtk::connect_header_and_panel_signals(",
        "tab_open_gtk::on_ipc_tick",
        "tab_open_gtk::on_benchmark_quit",
    ):
        if tok not in mod_c:
            errors.append(f"Rule 151: src/linux/mod.rs must delegate to {tok!r}")

    for bad in (
        "fn tab_title_from_path(",
        "fn classify_open_read_only(",
        "fn on_ipc_tick(",
        "fn on_benchmark_quit(",
    ):
        if bad in mod_c:
            errors.append(
                f"Rule 151: src/linux/mod.rs must not define {bad!r} (extracted to tab_open_gtk.rs)"
            )


def check_v084_linux_gtk_ffi_loader_extract_and_r151_polish_guard(errors: list[str]) -> None:
    """Rule 152: Extract Linux GTK3 dlopen/dlsym symbol loader into gtk_ffi_loader.rs (gtk_ffi.rs <= 350L) and fold in Rule 151 Axis 1/2/3 polish."""
    files = [
        "src/linux/mod.rs",
        "src/linux/gtk_ffi.rs",
        "src/linux/gtk_ffi_loader.rs",
        "src/linux/tab_open_gtk.rs",
    ]
    raw: dict[str, str] = {}
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"Rule 152: missing {rel}")
            return
        src_raw = path.read_text(encoding="utf-8")
        raw[rel] = src_raw
        src = _strip_rust_comments(src_raw)
        clean[rel] = src
        collapsed[rel] = re.sub(r"\s+", " ", src).replace("( ", "(").replace(", )", ")").replace(" )", ")")

    ffi_lines = len(raw["src/linux/gtk_ffi.rs"].splitlines())
    if ffi_lines > 350:
        errors.append(
            f"Rule 152: src/linux/gtk_ffi.rs has {ffi_lines} lines (must be <= 350 for healthy LOC headroom)"
        )

    if "mod gtk_ffi_loader;" not in collapsed["src/linux/mod.rs"]:
        errors.append("Rule 152: src/linux/mod.rs must declare 'mod gtk_ffi_loader;'")

    loader_c = collapsed["src/linux/gtk_ffi_loader.rs"]
    for tok in (
        "pub(crate) fn load_gtk_lib(",
        "fn load_sym<T>(",
        "#[test] fn rule_152_load_sym_rejects_missing_symbol_and_load_resolves_or_reports_libgtk(",
    ):
        if tok not in loader_c:
            errors.append(f"Rule 152: src/linux/gtk_ffi_loader.rs must define {tok!r}")

    ffi_c = collapsed["src/linux/gtk_ffi.rs"]
    if "gtk_ffi_loader::load_gtk_lib()" not in ffi_c:
        errors.append("Rule 152: src/linux/gtk_ffi.rs must delegate GtkLib::load() to gtk_ffi_loader::load_gtk_lib()")
    for bad in ("fn dlopen(", "fn dlsym(", "fn load_sym<T>("):
        if bad in ffi_c:
            errors.append(
                f"Rule 152: src/linux/gtk_ffi.rs must not define {bad!r} (extracted to gtk_ffi_loader.rs)"
            )

    fin_body = _extract_rust_fn_body(
        clean["src/linux/tab_open_gtk.rs"],
        "pub(crate) unsafe fn finalize_opened_tab(",
    )
    if fin_body is None:
        errors.append("Rule 152: missing finalize_opened_tab in src/linux/tab_open_gtk.rs")
    else:
        fin_c = (
            re.sub(r"\s+", " ", fin_body)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace(" .", ".")
        )
        if "app.tabs.get(page_idx as usize).is_some_and(" not in fin_c:
            errors.append("Rule 152: finalize_opened_tab must use checked app.tabs.get(page_idx as usize).is_some_and(...)")

    cls_test = _extract_rust_fn_body(
        clean["src/linux/tab_open_gtk.rs"],
        "fn rule_151_classify_open_read_only_covers_nul_fs_ro_onenote_and_clean(",
    )
    if cls_test is None:
        errors.append("Rule 152: missing rule_151_classify_open_read_only_covers_nul_fs_ro_onenote_and_clean in src/linux/tab_open_gtk.rs")
    else:
        ct_c = re.sub(r"\s+", " ", cls_test).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        for tok in (
            'classify_open_read_only("plain", false, true, false)',
            'classify_open_read_only("a\\0b", true, false, true)',
            'classify_open_read_only("ro", true, false, false)',
        ):
            if tok not in ct_c:
                errors.append(f"Rule 152: rule_151_classify_open_read_only test must cover {tok!r}")


def check_v084_linux_spellcheck_cli_extract_and_r152_polish_guard(errors: list[str]) -> None:
    """Rule 153: Extract Linux spellcheck CLI fallback, edit-distance/case helpers, and summary formatter into spellcheck_cli_gtk.rs (spellcheck_gtk.rs <= 480L) and fold in Rule 152 req_sym! missing-symbol error polish."""
    files = [
        "src/linux/spellcheck_cli_gtk.rs",
        "src/linux/spellcheck_gtk.rs",
        "src/linux/mod.rs",
        "src/linux/gtk_ffi_loader.rs",
    ]
    raw: dict[str, str] = {}
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 153: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        clean[rel] = cl
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    sc_lines = len(raw["src/linux/spellcheck_gtk.rs"].splitlines())
    if sc_lines > 480:
        errors.append(
            f"Rule 153: src/linux/spellcheck_gtk.rs has {sc_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    if "mod spellcheck_cli_gtk;" not in collapsed["src/linux/mod.rs"]:
        errors.append("Rule 153: src/linux/mod.rs must declare mod spellcheck_cli_gtk;")

    cli_c = collapsed["src/linux/spellcheck_cli_gtk.rs"]
    for tok in (
        "pub(crate) fn damerau_levenshtein(",
        "pub(crate) fn match_case(",
        "pub(crate) fn check_text_via_cli(",
        "pub(crate) fn format_spellcheck_summary(",
        "#[test] fn rule_153_spellcheck_cli_helpers_distance_case_and_summary(",
    ):
        if tok not in cli_c:
            errors.append(f"Rule 153: src/linux/spellcheck_cli_gtk.rs must define {tok!r}")

    sc_c = collapsed["src/linux/spellcheck_gtk.rs"]
    for tok in (
        "damerau_levenshtein(",
        "match_case(",
        "check_text_via_cli(",
        "format_spellcheck_summary(",
    ):
        if tok not in sc_c:
            errors.append(f"Rule 153: src/linux/spellcheck_gtk.rs must delegate to {tok!r}")
    for bad in (
        "fn damerau_levenshtein(",
        "fn match_case(",
        "fn check_text_via_cli(",
        "fn format_spellcheck_summary(",
    ):
        if bad in sc_c:
            errors.append(
                f"Rule 153: src/linux/spellcheck_gtk.rs must not define {bad!r} (extracted to spellcheck_cli_gtk.rs)"
            )

    loader_c = collapsed["src/linux/gtk_ffi_loader.rs"]
    if 'concat!("libgtk-3.so.0: missing symbol ", stringify!($sym))' not in loader_c:
        errors.append(
            'Rule 153: src/linux/gtk_ffi_loader.rs req_sym! must format missing symbol errors with "libgtk-3.so.0: missing symbol "'
        )
    if '"libgtk-3.so.0: missing symbol notezero_nonexistent_sym_rule_152"' not in loader_c:
        errors.append(
            "Rule 153: src/linux/gtk_ffi_loader.rs test must assert exact req_sym! missing-symbol error string"
        )


def check_v084_linux_find_bar_helpers_extract_and_r153_polish_guard(errors: list[str]) -> None:
    """Rule 154: Extract Linux Find Bar pure helpers and signal wiring into find_bar_helpers_gtk.rs (find_bar.rs <= 480L) and fold in Rule 153 spellcheck_cli_gtk polish."""
    files = [
        "src/linux/find_bar_helpers_gtk.rs",
        "src/linux/find_bar.rs",
        "src/linux/mod.rs",
        "src/linux/spellcheck_cli_gtk.rs",
    ]
    raw: dict[str, str] = {}
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 154: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        clean[rel] = cl
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    fb_lines = len(raw["src/linux/find_bar.rs"].splitlines())
    if fb_lines > 480:
        errors.append(
            f"Rule 154: src/linux/find_bar.rs has {fb_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    if "mod find_bar_helpers_gtk;" not in collapsed["src/linux/mod.rs"]:
        errors.append("Rule 154: src/linux/mod.rs must declare mod find_bar_helpers_gtk;")

    helpers_c = collapsed["src/linux/find_bar_helpers_gtk.rs"]
    for tok in (
        "pub(crate) fn resolve_search_mode(",
        "pub(crate) fn select_match_index(",
        "pub(crate) fn advance_after_replace(",
        "pub(crate) unsafe fn connect_signals(",
        "pub(crate) unsafe fn read_entry_text(",
        "#[test] fn rule_154_find_bar_helpers_mode_navigation_and_zero_width_advance(",
    ):
        if tok not in helpers_c:
            errors.append(f"Rule 154: src/linux/find_bar_helpers_gtk.rs must define {tok!r}")

    fb_c = collapsed["src/linux/find_bar.rs"]
    if (
        "pub(crate) use crate::linux::find_bar_helpers_gtk::{connect_signals, read_entry_text, select_match_index};"
        not in fb_c
    ):
        errors.append(
            "Rule 154: src/linux/find_bar.rs must explicitly pub(crate) re-export {connect_signals, read_entry_text, select_match_index} from find_bar_helpers_gtk"
        )
    for bad in (
        "fn resolve_search_mode(",
        "fn select_match_index(",
        "fn advance_after_replace(",
        "fn connect_signals(",
        "fn read_entry_text(",
    ):
        if bad in fb_c:
            errors.append(
                f"Rule 154: src/linux/find_bar.rs must not define {bad!r} (extracted to find_bar_helpers_gtk.rs)"
            )

    cli_body = _extract_rust_fn_body(
        clean["src/linux/spellcheck_cli_gtk.rs"],
        "pub(crate) fn check_text_via_cli(",
    )
    if cli_body is None:
        errors.append("Rule 154: missing check_text_via_cli in src/linux/spellcheck_cli_gtk.rs")
    else:
        cli_body_c = re.sub(r"\s+", " ", cli_body).replace("( ", "(").replace(", )", ")").replace(" )", ")")
        if "if max_issues == 0 { return Ok(Vec::new()); }" not in cli_body_c:
            errors.append(
                "Rule 154: check_text_via_cli must early-return Ok(Vec::new()) when max_issues == 0"
            )

    sc_test_c = collapsed["src/linux/spellcheck_cli_gtk.rs"]
    for tok in (
        'check_text_via_cli("", &[], 5)',
        'check_text_via_cli("teh", &[], 0)',
        "format_spellcheck_summary(32, 0, false, true)",
        "format_spellcheck_summary(32, 2, false, true)",
    ):
        if tok not in sc_test_c:
            errors.append(
                f"Rule 154: src/linux/spellcheck_cli_gtk.rs test must assert {tok!r}"
            )


def check_v084_linux_large_file_decode_extract_and_r154_polish_guard(errors: list[str]) -> None:
    """Rule 155: Extract Linux large-file ASCII fast-decode, prefix slicing, size formatting, and buffer prefix helpers into large_file_decode_gtk.rs (large_file_gtk.rs <= 480L) and fold in Rule 154 find_bar polish."""
    files = [
        "src/linux/large_file_decode_gtk.rs",
        "src/linux/large_file_gtk.rs",
        "src/linux/find_bar.rs",
        "src/linux/find_bar_helpers_gtk.rs",
    ]
    raw: dict[str, str] = {}
    clean: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 155: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        clean[rel] = cl
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    lf_lines = len(raw["src/linux/large_file_gtk.rs"].splitlines())
    if lf_lines > 480:
        errors.append(
            f"Rule 155: src/linux/large_file_gtk.rs has {lf_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    lf_c = collapsed["src/linux/large_file_gtk.rs"]
    for tok in (
        '#[path = "large_file_decode_gtk.rs"] mod decode_bridge;',
        "pub(crate) use decode_bridge::{read_buffer_prefix, slice_reader_prefix};",
        "fast_decode_owned_impl(bytes, force_enc)",
    ):
        if tok not in lf_c:
            errors.append(f"Rule 155: src/linux/large_file_gtk.rs must contain {tok!r}")

    for bad in (
        "fn compact_ascii_to_lf_and_stats(",
        "fn slice_reader_prefix(",
        "fn format_file_size(",
        "fn read_buffer_prefix(",
    ):
        if bad in lf_c:
            errors.append(
                f"Rule 155: src/linux/large_file_gtk.rs must not define {bad!r} (extracted to large_file_decode_gtk.rs)"
            )

    dec_c = collapsed["src/linux/large_file_decode_gtk.rs"]
    for tok in (
        "pub(crate) fn fast_decode_owned_impl(",
        "fn compact_ascii_to_lf_and_stats(",
        "pub(crate) fn slice_reader_prefix(",
        "pub(crate) fn format_file_size(",
        "pub(crate) unsafe fn read_buffer_prefix(",
        "#[test] fn rule_155_large_file_decode_ascii_utf8_prefix_and_size_formatting(",
    ):
        if tok not in dec_c:
            errors.append(f"Rule 155: src/linux/large_file_decode_gtk.rs must define {tok!r}")

    fb_c = collapsed["src/linux/find_bar.rs"]
    if (
        "use crate::linux::find_bar_helpers_gtk::{advance_after_replace, resolve_search_mode};"
        not in fb_c
    ):
        errors.append(
            "Rule 155: src/linux/find_bar.rs must keep internal-only find_bar_helpers_gtk imports private"
        )

    fbh_c = collapsed["src/linux/find_bar_helpers_gtk.rs"]
    for tok in (
        "select_match_index(&[], None, false)",
        "select_match_index(&[], Some(0), false)",
    ):
        if tok not in fbh_c:
            errors.append(
                f"Rule 155: src/linux/find_bar_helpers_gtk.rs test must assert {tok!r}"
            )


def check_v084_linux_outline_line_helpers_extract_guard(errors: list[str]) -> None:
    """Rule 156: Extract Linux outline line/offset conversion helpers into outline_line_helpers_gtk.rs (outline_and_bookmarks_gtk.rs <= 480L)."""
    files = [
        "src/linux/outline_line_helpers_gtk.rs",
        "src/linux/outline_and_bookmarks_gtk.rs",
    ]
    raw: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 156: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    ob_lines = len(raw["src/linux/outline_and_bookmarks_gtk.rs"].splitlines())
    if ob_lines > 480:
        errors.append(
            f"Rule 156: src/linux/outline_and_bookmarks_gtk.rs has {ob_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    ob_c = collapsed["src/linux/outline_and_bookmarks_gtk.rs"]
    for tok in (
        '#[path = "outline_line_helpers_gtk.rs"] mod line_helpers;',
        "use line_helpers::char_offset_for_line;",
        "pub(crate) use line_helpers::{line_at_char_offset, outline_entry_target_line_0based};",
    ):
        if tok not in ob_c:
            errors.append(
                f"Rule 156: src/linux/outline_and_bookmarks_gtk.rs must contain {tok!r}"
            )

    for bad in (
        "fn outline_entry_target_line_0based(",
        "fn line_at_char_offset(",
        "fn char_offset_for_line(",
    ):
        if bad in ob_c:
            errors.append(
                f"Rule 156: src/linux/outline_and_bookmarks_gtk.rs must not define {bad!r} (extracted to outline_line_helpers_gtk.rs)"
            )

    hlp_c = collapsed["src/linux/outline_line_helpers_gtk.rs"]
    for tok in (
        "pub(crate) fn outline_entry_target_line_0based(",
        "pub(crate) fn line_at_char_offset(",
        "pub(super) fn char_offset_for_line(",
        "#[test] fn rule_156_outline_line_offset_crlf_cr_and_utf8_boundaries(",
    ):
        if tok not in hlp_c:
            errors.append(
                f"Rule 156: src/linux/outline_line_helpers_gtk.rs must define {tok!r}"
            )


def check_v084_linux_tab_ops_helpers_extract_and_r156_polish_guard(errors: list[str]) -> None:
    """Rule 157: Extract Linux tab_ops helpers/actions into tab_ops_helpers_gtk.rs (tab_ops_gtk.rs <= 480L) + Rule 156 pub(super) polish."""
    files = [
        "src/linux/tab_ops_helpers_gtk.rs",
        "src/linux/tab_ops_gtk.rs",
        "src/linux/outline_line_helpers_gtk.rs",
    ]
    raw: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 157: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    to_lines = len(raw["src/linux/tab_ops_gtk.rs"].splitlines())
    if to_lines > 480:
        errors.append(
            f"Rule 157: src/linux/tab_ops_gtk.rs has {to_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    to_c = collapsed["src/linux/tab_ops_gtk.rs"]
    for tok in (
        '#[path = "tab_ops_helpers_gtk.rs"] mod ops_helpers;',
        "ops_helpers::reopen_closed_tab_impl(app)",
        "ops_helpers::toggle_read_only_active_impl(app)",
        "ops_helpers::copy_active_tab_path_impl(app)",
        "ops_helpers::format_bulk_close_notice(closed, skipped_dirty)",
    ):
        if tok not in to_c:
            errors.append(f"Rule 157: src/linux/tab_ops_gtk.rs must contain {tok!r}")

    for bad in (
        "struct ClosedTabSnapshot",
        "enum LinuxTabShortcut",
        "fn resolve_tab_op_shortcut(",
        "fn indices_other_tabs(",
        "fn indices_tabs_to_right(",
        "fn format_bulk_close_notice(",
        "fn format_reopen_restored_notice(",
        "fn reopen_closed_tab_impl(",
        "fn toggle_read_only_active_impl(",
        "fn copy_active_tab_path_impl(",
    ):
        if bad in to_c:
            errors.append(
                f"Rule 157: src/linux/tab_ops_gtk.rs must not define {bad!r} (extracted to tab_ops_helpers_gtk.rs)"
            )

    hlp_c = collapsed["src/linux/tab_ops_helpers_gtk.rs"]
    for tok in (
        "pub(crate) struct ClosedTabSnapshot",
        "pub(super) enum LinuxTabShortcut",
        "pub(super) fn resolve_tab_op_shortcut(",
        "pub(super) fn indices_other_tabs(",
        "pub(super) fn indices_tabs_to_right(",
        "pub(super) fn format_bulk_close_notice(",
        "pub(super) fn format_reopen_restored_notice(",
        "pub(super) unsafe fn reopen_closed_tab_impl(",
        "pub(super) unsafe fn toggle_read_only_active_impl(",
        "pub(super) unsafe fn copy_active_tab_path_impl(",
        "#[test] fn rule_157_tab_ops_helpers_bulk_indices_shortcuts_and_notices(",
    ):
        if tok not in hlp_c:
            errors.append(f"Rule 157: src/linux/tab_ops_helpers_gtk.rs must define {tok!r}")

    olh_c = collapsed["src/linux/outline_line_helpers_gtk.rs"]
    if "pub(super) fn char_offset_for_line(" not in olh_c:
        errors.append(
            "Rule 157: src/linux/outline_line_helpers_gtk.rs must narrow char_offset_for_line to pub(super)"
        )


def check_v084_win32_app_editor_ops_extract_and_r157_polish_guard(errors: list[str]) -> None:
    """Rule 158: Extract Win32 AppState editor/caret/menu ops into app_editor_ops.rs (app.rs <= 480L) + Rule 157 saturating_add polish."""
    files = [
        "src/win32/app_editor_ops.rs",
        "src/win32/app.rs",
        "src/linux/tab_ops_helpers_gtk.rs",
    ]
    raw: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 158: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    app_lines = len(raw["src/win32/app.rs"].splitlines())
    if app_lines > 480:
        errors.append(
            f"Rule 158: src/win32/app.rs has {app_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    app_c = collapsed["src/win32/app.rs"]
    if '#[path = "app_editor_ops.rs"] mod editor_ops;' not in app_c:
        errors.append(
            'Rule 158: src/win32/app.rs must wire #[path = "app_editor_ops.rs"] mod editor_ops;'
        )

    for bad in (
        "fn create_editor(",
        "fn update_tooltip(",
        "fn toggle_word_wrap(",
        "fn editor_line_col(",
        "fn poll_editor_caret(",
        "fn refresh_menus(",
    ):
        if bad in app_c:
            errors.append(
                f"Rule 158: src/win32/app.rs must not define {bad!r} (extracted to app_editor_ops.rs)"
            )

    ops_c = collapsed["src/win32/app_editor_ops.rs"]
    for tok in (
        "pub(super) fn create_editor(",
        "pub(crate) fn update_tooltip(",
        "pub(crate) fn toggle_word_wrap(",
        "pub(crate) fn editor_line_col(",
        "pub(crate) fn poll_editor_caret(",
        "pub(crate) fn refresh_menus(",
        "pub(super) fn compute_editor_line_col_1based(",
        "#[test] fn rule_158_win32_editor_line_col_1based_clamps_negative_and_utf16_offsets(",
    ):
        if tok not in ops_c:
            errors.append(f"Rule 158: src/win32/app_editor_ops.rs must define {tok!r}")

    toh_c = collapsed["src/linux/tab_ops_helpers_gtk.rs"]
    for tok in (
        "keep_idx.saturating_add(1) >= len",
        "indices_tabs_to_right(5, usize::MAX)",
    ):
        if tok not in toh_c:
            errors.append(
                f"Rule 158: src/linux/tab_ops_helpers_gtk.rs must contain {tok!r}"
            )


def check_v084_win32_fluent_gdi_primitives_extract_guard(errors: list[str]) -> None:
    """Rule 159: Extract Win32 GDI primitives, BackBuffer, child-control factory, and BGR->ARGB helper into fluent_gdi_primitives.rs (fluent_draw.rs <= 480L)."""
    files = [
        "src/win32/fluent_gdi_primitives.rs",
        "src/win32/fluent_draw.rs",
    ]
    raw: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 159: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    fd_lines = len(raw["src/win32/fluent_draw.rs"].splitlines())
    if fd_lines > 480:
        errors.append(
            f"Rule 159: src/win32/fluent_draw.rs has {fd_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    fd_c = collapsed["src/win32/fluent_draw.rs"]
    for tok in (
        '#[path = "fluent_gdi_primitives.rs"] mod gdi_primitives;',
        "use gdi_primitives::bgr_to_argb;",
        "pub use gdi_primitives::{create_child_control, draw_line_color, draw_text_in, fill_solid_rect, BackBuffer};",
    ):
        if tok not in fd_c:
            errors.append(f"Rule 159: src/win32/fluent_draw.rs must contain {tok!r}")

    for bad in (
        "fn bgr_to_argb(",
        "fn fill_solid_rect(",
        "fn draw_line_color(",
        "fn draw_text_in(",
        "struct BackBuffer",
        "fn create_child_control(",
    ):
        if bad in fd_c:
            errors.append(
                f"Rule 159: src/win32/fluent_draw.rs must not define {bad!r} (extracted to fluent_gdi_primitives.rs)"
            )

    prim_c = collapsed["src/win32/fluent_gdi_primitives.rs"]
    for tok in (
        "pub(super) fn bgr_to_argb(",
        "pub unsafe fn fill_solid_rect(",
        "pub unsafe fn draw_line_color(",
        "pub unsafe fn draw_text_in(",
        "pub struct BackBuffer",
        "pub unsafe fn create_child_control(",
        "#[test] fn rule_159_win32_bgr_to_argb_channel_swap_and_alpha(",
    ):
        if tok not in prim_c:
            errors.append(
                f"Rule 159: src/win32/fluent_gdi_primitives.rs must define {tok!r}"
            )


def check_v084_linux_font_accent_css_extract_guard(errors: list[str]) -> None:
    """Rule 160: Extract pure-Rust Linux font/Pango parsing and GTK CSS stylesheet rendering into font_accent_css_gtk.rs (font_accent_gtk.rs <= 480L)."""
    files = [
        "src/linux/font_accent_css_gtk.rs",
        "src/linux/font_accent_gtk.rs",
    ]
    raw: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 160: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    fa_lines = len(raw["src/linux/font_accent_gtk.rs"].splitlines())
    if fa_lines > 480:
        errors.append(
            f"Rule 160: src/linux/font_accent_gtk.rs has {fa_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    fa_c = collapsed["src/linux/font_accent_gtk.rs"]
    for tok in (
        '#[path = "font_accent_css_gtk.rs"] mod css_helpers;',
        "css_helpers::sanitize_css_font_family_impl(",
        "css_helpers::parse_pango_font_description_impl(",
        "css_helpers::format_pango_font_description_impl(",
        "css_helpers::effective_font_px_impl(",
        "css_helpers::render_gtk_css_stylesheet(",
    ):
        if tok not in fa_c:
            errors.append(f"Rule 160: src/linux/font_accent_gtk.rs must contain {tok!r}")

    if "fn is_pango_style_token(" in fa_c:
        errors.append(
            "Rule 160: src/linux/font_accent_gtk.rs must not define 'fn is_pango_style_token(' (extracted to font_accent_css_gtk.rs)"
        )

    css_c = collapsed["src/linux/font_accent_css_gtk.rs"]
    if re.search(r"\bunsafe\b", css_c):
        errors.append(
            "Rule 160: src/linux/font_accent_css_gtk.rs must remain pure safe Rust (zero unsafe)"
        )

    for tok in (
        "pub(super) const MIN_FONT_PT: i32 = 8;",
        "pub(super) const MAX_FONT_PT: i32 = 72;",
        "pub(super) const MAX_FONT_NAME_CHARS: usize = 64;",
        "pub(super) fn sanitize_css_font_family_impl(",
        "pub(super) fn is_pango_style_token(",
        "pub(super) fn parse_pango_font_description_impl(",
        "pub(super) fn format_pango_font_description_impl(",
        "pub(super) fn effective_font_px_impl(",
        "pub(super) fn render_gtk_css_stylesheet(",
        "#[test] fn rule_160_font_accent_css_pango_parsing_and_stylesheet(",
    ):
        if tok not in css_c:
            errors.append(
                f"Rule 160: src/linux/font_accent_css_gtk.rs must define {tok!r}"
            )


def check_v084_core_md_table_parse_extract_and_r160_polish_guard(
    errors: list[str],
) -> None:
    """Rule 161: Extract GFM Markdown table scanner/parser into src/core/md_table_parse.rs (md_table_edit.rs <= 480L) + Rule 160 P2 polish."""
    files = [
        "src/core/md_table_parse.rs",
        "src/core/md_table_edit.rs",
        "src/linux/font_accent_css_gtk.rs",
    ]
    raw: dict[str, str] = {}
    collapsed: dict[str, str] = {}
    for rel in files:
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"Rule 161: missing {rel}")
            return
        txt = p.read_text(encoding="utf-8")
        raw[rel] = txt
        cl = _strip_rust_comments(txt)
        collapsed[rel] = (
            re.sub(r"\s+", " ", cl)
            .replace("( ", "(")
            .replace(", )", ")")
            .replace(" )", ")")
            .replace("{ ", "{")
            .replace(", }", "}")
            .replace(" }", "}")
        )

    edit_lines = len(raw["src/core/md_table_edit.rs"].splitlines())
    if edit_lines > 480:
        errors.append(
            f"Rule 161: src/core/md_table_edit.rs has {edit_lines} lines (must be <= 480 for healthy LOC headroom)"
        )

    edit_c = collapsed["src/core/md_table_edit.rs"]
    if '#[path = "md_table_parse.rs"] mod parse;' not in edit_c:
        errors.append(
            'Rule 161: src/core/md_table_edit.rs must wire #[path = "md_table_parse.rs"] mod parse;'
        )

    for bad in (
        "struct LineSpan",
        "struct ParsedTable",
        "fn find_closing_backticks(",
        "fn split_row_cell_ranges(",
        "fn parse_separator_row(",
        "fn looks_like_table_row(",
        "fn collect_line_spans(",
        "fn is_line_inside_fence(",
        "fn parse_table_at(",
    ):
        if bad in edit_c:
            errors.append(
                f"Rule 161: src/core/md_table_edit.rs must not define {bad!r} (extracted to md_table_parse.rs)"
            )

    parse_c = collapsed["src/core/md_table_parse.rs"]
    if re.search(r"\bunsafe\b", parse_c):
        errors.append(
            "Rule 161: src/core/md_table_parse.rs must remain pure safe Rust (zero unsafe)"
        )

    for tok in (
        "pub(super) const MAX_TABLE_ROWS: usize = 512;",
        "pub(super) const MAX_TABLE_COLS: usize = 32;",
        "pub(super) struct LineSpan",
        "pub(super) struct ParsedTable",
        "pub(super) fn split_row_cell_ranges(",
        "pub(super) fn parse_separator_row(",
        "pub(super) fn looks_like_table_row(",
        "pub(super) fn collect_line_spans(",
        "pub(super) fn is_line_inside_fence(",
        "pub(super) fn parse_table_at(",
        "#[test] fn rule_161_md_table_parse_escaped_pipes_fences_and_aligns(",
    ):
        if tok not in parse_c:
            errors.append(
                f"Rule 161: src/core/md_table_parse.rs must define {tok!r}"
            )

    css_c = collapsed["src/linux/font_accent_css_gtk.rs"]
    if "let font_px = font_px.max(8);" not in css_c:
        errors.append(
            "Rule 161: src/linux/font_accent_css_gtk.rs render_gtk_css_stylesheet must clamp `let font_px = font_px.max(8);`"
        )
    if "if family.is_empty()" in css_c:
        errors.append(
            "Rule 161: src/linux/font_accent_css_gtk.rs must drop unreachable `if family.is_empty()` branch"
        )


if __name__ == "__main__":
    raise SystemExit(main())
