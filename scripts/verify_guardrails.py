#!/usr/bin/env python3
"""FerritePad SDLC guardrails verifier.

Enforces:
1. Zero `#[allow(...)]` suppressions in any `.rs` file under `src/` or `tests/`.
2. Every `.rs` file under `src/` and `tests/` is strictly under 900 lines.
3. Zero `unsafe` keyword usage anywhere inside `src/core/`.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAX_LINES = 900
ALLOW_RE = re.compile(r"#!?\s*\[\s*allow\s*\(")
UNSAFE_RE = re.compile(r"\bunsafe\b")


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


def main() -> int:
    errors: list[str] = []
    rs_files = sorted(
        list((ROOT / "src").rglob("*.rs")) + list((ROOT / "tests").rglob("*.rs"))
    )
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

    if errors:
        print("GUARDRAILS FAILED:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(
        f"GUARDRAILS PASS: {len(rs_files)} Rust files verified "
        f"(0 #[allow(...)], all < {MAX_LINES} lines, 0 unsafe in src/core/)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
