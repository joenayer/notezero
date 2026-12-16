# ADR-0003: Single-Engine GUI + CLI + Scoped MCP Server

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

AI coding agents and automation scripts benefit from calling the exact same parsing, search, regex replace, diff, encoding, and text-operation engine that drives the interactive desktop editor — without risking arbitrary filesystem access.

## Decision

1. All core document operations remain headless in `src/core/` so the Win32 GUI, typed CLI (`src/core/cli.rs`), and upcoming stdio MCP server (`notezero --mcp`) dispatch through the same engine.
2. Following the scoped-root principle, `notezero --mcp` **must** refuse to start unless explicit `--read-root` and `--write-root` directories are provided, and must reject any canonicalized path escaping those roots.
3. Unsupported or partial operations must return explicit errors rather than synthetic success.

## Consequences

- Zero drift between GUI behavior, CLI behavior, and agent MCP behavior.
- Safe by default when registered with external AI coding clients.
