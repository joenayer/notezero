#!/usr/bin/env python3
"""NoteZero SDLC & agentic-era guardrails verifier.

Enforces:
1. Zero `unsafe` keyword usage anywhere inside `src/core/`.
2. Zero `#[allow(...)]` or `#![allow(...)]` lint suppressions in `src/` or `tests/`.
3. Every `.rs` file under `src/` and `tests/` is strictly under 900 lines.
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
"""

from __future__ import annotations

import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAX_LINES = 900
ALLOW_RE = re.compile(r"#!?\s*\[\s*allow\s*\(")
UNSAFE_RE = re.compile(r"\bunsafe\b")
PACKAGE_NAME_RE = re.compile(r'^\s*name\s*=\s*"([^"]+)"\s*$')
CSS_HEX_COLOR_RE = re.compile(r"(?<![&\w])#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{3})(?![0-9a-fA-F])")
WIN32_RAW_COLOR_RE = re.compile(r"\brgb\s*\(|\bCOLORREF\b|0x00[0-9a-fA-F]{6}\b")
WIN32_RAW_FONT_RE = re.compile(r'"Segoe UI"|"Consolas"|"Cascadia[^"]*"|\bCreateFontW\s*\(')
WIN32_UNSCALED_CONST_RE = re.compile(
    r"\b(?:pub(?:\([^)]*\))?\s+)?const\s+(?:TAB_BAR_HEIGHT|OUTLINE_WIDTH|STATUS_BAR_HEIGHT|ROW_HEIGHT|FIND_BAR_HEIGHT_\w*)\b"
)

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
                break
            i = end + 2
        elif code[i] == '"':
            i += 1
            while i < n:
                if code[i] == "\\":
                    i += 2
                elif code[i] == '"':
                    i += 1
                    break
                else:
                    i += 1
        else:
            out.append(code[i])
            i += 1
    return "".join(out)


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

    check_cargo_package_name(errors)
    check_cve_link_guard_tests(test_files, errors)
    check_design_token_purity(errors)
    check_win32_fonts_and_dpi(errors)
    scanned_files = check_stale_brands(errors)

    if errors:
        print("GUARDRAILS FAILED:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(
        f"GUARDRAILS PASS: {len(rs_files)} Rust files & {scanned_files} tracked files verified "
        f"(0 unsafe in src/core/, 0 #[allow(...)], all < {MAX_LINES} lines, "
        f'0 stale brand leaks, Cargo.toml name == "notezero", CVE-2026-20841 tests present, '
        f"0 hardcoded colors/fonts outside design_tokens/theme, 0 unscaled chrome constants)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
