# ADR-0001: Pure Win32 + Safe Rust Core Under 1 MiB

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Modern text editors and Markdown viewers typically bundle Electron, WebView2, or cross-platform GPU UI toolkits (`egui`, Tauri, WinUI 3), resulting in 15–150+ MB binaries, 50–150+ MB idle RAM, and >300 ms cold starts. Windows 11 Notepad itself ships as a ~151 MB WinUI 3 MSIX package.

## Decision

Keep NoteZero as a single standalone native **Rust + Win32** executable (`< 1,048,576` bytes / `< 1 MiB` stripped `x86_64-pc-windows-gnu` release binary):

1. All parsing, encoding, regex, diff, search, formatting, design tokens, and security sanitization live in `src/core/` with **zero `unsafe`** and zero OS dependencies, fully unit-tested on Linux CI.
2. `src/win32/` is strictly a thin `#[cfg(windows)]` GDI/GDI+/DWM/Fluent 2 boundary with centralized fonts (`theme.rs`), DPI-scaled metrics (`LayoutMetrics::for_dpi`), and zero `.unwrap()`/`.expect()`.

## Consequences

- Cold startup stays `< 100 ms` (`~79 ms` avg) and live Reader View memory stays `< 5 MB` private (`~2.86 MB`) with `0` GDI leaks.
- Cross-platform GUI toolkits (`egui`, Electron, WebView2, Tauri) are explicitly out of scope; every new feature must respect the `< 1 MiB` binary budget enforced in CI.
