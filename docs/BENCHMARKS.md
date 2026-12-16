# NoteZero Benchmarks

All numbers in this document were measured live on Windows 11 x64 using stripped `x86_64-pc-windows-gnu` release builds of `notezero.exe`. No extrapolated, simulated, or synthetic estimates are reported.

## Test Environment

| Parameter | Value |
| --- | --- |
| Machine | Windows 11 x64 (`26H2`, local SSD) |
| Display Scaling | `144 DPI` (`150%` scale, Per-Monitor V2 DPI aware) |
| Deployment Path | `D:\notezero\notezero.exe` (Drive D) |
| `v0.3.0` Artifact | `864,768 bytes` (`844.5 KiB`), PE `FileVersion 0.3.0.0` |
| `v0.3.0` SHA-256 | `cadb21ac88a5cafd388e29f9930d9a52cb6e592b2452c25dbccdd1f857f5faa6` |

## Reproducible Methodology

### 1. Startup & Large-File Open Latency (`--benchmark-exit`)

NoteZero includes a built-in `--benchmark-exit` flag that executes the full Win32 window creation, DPI/theme initialization, file decode, initial buffer hydration, and first paint sequence, then exits cleanly after the initial frame settles.

```powershell
# Generate deterministic 5 MB and 20 MB UTF-8 CRLF test files
$line = ("The quick brown fox jumps over the lazy dog 0123456789 " * 2) + "`r`n"
[System.IO.File]::WriteAllText("D:\notezero\bench_5mb.txt",  $line * 52000)
[System.IO.File]::WriteAllText("D:\notezero\bench_20mb.txt", $line * 208000)

# Measure wall-clock ms across N runs using .NET Process.WaitForExit()
# (avoids PowerShell Start-Process -Wait's ~1,000 ms polling floor).
function Measure-NoteZero {
    param([string[]]$ArgsList = @(), [int]$Runs = 5)
    $times = 1..$Runs | ForEach-Object {
        $psi = [System.Diagnostics.ProcessStartInfo]::new("D:\notezero\notezero.exe")
        $psi.UseShellExecute = $false
        $psi.Arguments = (($ArgsList + "--benchmark-exit") | ForEach-Object {
            if ($_ -match '\s') { "`"$_`"" } else { $_ }
        }) -join " "
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = [System.Diagnostics.Process]::Start($psi)
        $p.WaitForExit()
        $sw.Stop()
        [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
    }
    $avg = [math]::Round(($times | Measure-Object -Average).Average, 2)
    $min = ($times | Measure-Object -Minimum).Minimum
    $max = ($times | Measure-Object -Maximum).Maximum
    [pscustomobject]@{ MinMs = $min; AvgMs = $avg; MaxMs = $max; Samples = ($times -join ", ") }
}

Measure-NoteZero
Measure-NoteZero -ArgsList @("D:\notezero\bench_5mb.txt")
Measure-NoteZero -ArgsList @("D:\notezero\bench_20mb.txt")
```

### 2. Live Interactive Memory & Responsiveness

```powershell
$proc = Start-Process -FilePath "D:\notezero\notezero.exe" `
    -ArgumentList "D:\notezero\sample_math_mermaid.md" -PassThru
Start-Sleep -Seconds 2
$live = Get-Process -Id $proc.Id
[pscustomobject]@{
    PrivateMemoryMB = [math]::Round($live.PrivateMemorySize64 / 1MB, 2)
    WorkingSetMB    = [math]::Round($live.WorkingSet64 / 1MB, 2)
    Responding      = $live.Responding
}
Stop-Process -Id $proc.Id
```

## Verified `v0.2.1` → `v0.3.0` Benchmark Results

Measured on Windows 11 x64 (`144 DPI / 150%`, local SSD):

| Workload | `v0.2.1` Baseline | `v0.3.0` Measured | Change |
| --- | --- | --- | --- |
| Empty startup (`--benchmark-exit`) | `102 ms` median | **`74.13 ms` avg** (`65.77` min / `78.89` max) | **1.38× faster** |
| 5 MB `.txt` open (`5.2 MB`, 52k lines) | `699 ms` median (`863, 670, 699`) | **`98.76 ms` avg** (`97.94` min / `99.71` max) | **7.08× faster** |
| 20 MB `.txt` open (`20.6 MB`, 208k lines) | `2,220 ms` median (`2220, 2202, 2299`) | **`177.18 ms` avg** (`165.19` min / `193.85` max) | **12.53× faster** |
| Live RAM (`sample_math_mermaid.md`) | — | **`2.73 MB` Private / `15.14 MB` WS** (`Responding=True`) | — |
| Standalone Windows x64 `.exe` | `813,568 B` (`794.5 KiB`) | **`864,768 B` (`844.5 KiB`)** | `+50.0 KiB` (diff, math, Mermaid, sync scroll, auto-save, print) |

### Release Binary Size History

Verified from GitHub Release artifacts (`notezero.exe`, stripped `x86_64-pc-windows-gnu` release builds):

| Release | Bytes | Size (KiB) | Major Additions |
| --- | ---: | ---: | --- |
| `v0.1.0` | `717,312` | `700.5 KiB` | Initial Rust + Win32 Fluent Mica Notepad, Reader View, Outline, `NZS1` journal, `CF_HTML`, CVE-2026-20841 guard |
| `v0.1.1` | `772,096` | `754.0 KiB` | Per-Monitor V2 DPI chrome, 3-layer design tokens, 4 theme presets, Fluent Command Bar, embedded multi-res icon |
| `v0.2.0` | `804,352` | `785.5 KiB` | Dynamic `gdiplus.dll` vector craft, native Settings dialog, draggable Split divider, `.env`/`XmlMarkup` readers |
| `v0.2.1` | `813,568` | `794.5 KiB` | Mask-safe `Copy Rich Text`, 150%-DPI polish, wrapped logs, wide tables, 19-format Explorer integration |
| `v0.3.0` | `864,768` | `844.5 KiB` | Instant large-file open (`> 256 KiB` progressive hydration + $O(\log B)$ culling), sync split scroll, 500 ms recovery, Auto-Save, diff engine, Unicode TeX math, Mermaid cards, `Ctrl+P` print |

## Why `v0.3.0` Large-File Open Is 7×–12.5× Faster

The `v0.2.1` → `v0.3.0` jump on 5–20 MB files eliminated four synchronous bottlenecks on the UI thread (see PR #13):

1. **Progressive Win32 `EDIT` hydration (`src/win32/large_file.rs`)**: Replaced synchronous full-buffer `SetWindowTextW` (which forced Win32 `MLBuildchLines` to measure 208,000 lines before first paint) with a `128 KiB` initial synchronous chunk inside `WM_SETREDRAW(0..1)` followed by timer-driven `512 KiB` incremental chunks.
2. **Zero-overhead Source auto-routing**: Files `> 256 KiB` open directly in Source View with word wrap disabled before control creation, skipping full-file `parse_document()` during `WM_PAINT` when the Outline pane is open.
3. **Single-pass ASCII compaction & $O(1)$ caret tracking**: `fast_decode_owned` compacts CRLF→LF and computes line/word stats in one pass, and `EM_LINEFROMCHAR`/`EM_LINEINDEX` replaced $O(N)$ caret scans on every paint and timer tick.
4. **$O(\log B)$ Reader viewport culling (`src/win32/reader_view.rs`)**: Cached block Y-bounds (`block_tops`/`block_bottoms`) binary-search the visible viewport range instead of iterating every block on paint.
