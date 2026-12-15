<#
.SYNOPSIS
    Cold-start visual self-verification harness for NoteZero on Windows 11.

.DESCRIPTION
    Launches NoteZero on Drive D with a Markdown fixture, waits for its top-level
    Win32 window to render, captures DPI, window geometry, memory footprint, and a
    full-window PNG via Win32 PrintWindow (PW_RENDERFULLCONTENT), validates that
    the screenshot is non-blank, the process is responding, and private memory is
    under the configured ceiling (default 15 MB), then cleanly closes NoteZero and
    emits a structured JSON verification summary.

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\verify_visual_win11.ps1

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\verify_visual_win11.ps1 `
        -FixturePath "D:\notezero\Q4-Enterprise-Architecture-Migration-Plan-v12-final.md"
#>

[CmdletBinding()]
param(
    [string]$ExePath = "D:\notezero\notezero.exe",
    [string]$FixturePath = "D:\notezero\Q1-Plan.md",
    [string]$OutputDir = "D:\notezero\visual_verify",
    [int]$WarmupMs = 1500,
    [int]$TimeoutMs = 10000,
    [double]$MaxMemoryMb = 15.0
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing

$win32Source = @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class NoteZeroVisualProbe
{
    public const uint PW_RENDERFULLCONTENT = 0x00000002;
    public static readonly IntPtr DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = new IntPtr(-4);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    public static extern uint GetDpiForWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);

    public sealed class CaptureResult
    {
        public bool PrintWindowOk;
        public int Width;
        public int Height;
        public int SampledPixels;
        public int UniqueSampleColors;
        public bool NonBlank;
        public double MeanLuminance;
    }

    public static CaptureResult CaptureWindowPng(IntPtr hWnd, string outputPath)
    {
        RECT rect;
        if (!GetWindowRect(hWnd, out rect))
        {
            throw new InvalidOperationException("GetWindowRect failed with Win32 error " + Marshal.GetLastWin32Error());
        }

        int width = Math.Max(0, rect.Right - rect.Left);
        int height = Math.Max(0, rect.Bottom - rect.Top);
        if (width <= 0 || height <= 0)
        {
            throw new InvalidOperationException(string.Format("Invalid window dimensions: {0}x{1}", width, height));
        }

        var result = new CaptureResult
        {
            Width = width,
            Height = height
        };

        using (var bmp = new Bitmap(width, height, PixelFormat.Format32bppArgb))
        {
            using (var gfx = Graphics.FromImage(bmp))
            {
                gfx.Clear(Color.Transparent);
                IntPtr hdc = gfx.GetHdc();
                try
                {
                    result.PrintWindowOk = PrintWindow(hWnd, hdc, PW_RENDERFULLCONTENT);
                }
                finally
                {
                    gfx.ReleaseHdc(hdc);
                }
            }

            bmp.Save(outputPath, ImageFormat.Png);

            // Sample a deterministic grid across the captured image to confirm non-blank rendering.
            int stepX = Math.Max(1, width / 40);
            int stepY = Math.Max(1, height / 40);
            var uniqueColors = new HashSet<int>();
            double lumSum = 0.0;
            int sampled = 0;

            for (int y = 0; y < height; y += stepY)
            {
                for (int x = 0; x < width; x += stepX)
                {
                    Color c = bmp.GetPixel(x, y);
                    uniqueColors.Add(c.ToArgb());
                    lumSum += (0.2126 * c.R + 0.7152 * c.G + 0.0722 * c.B);
                    sampled++;
                }
            }

            result.SampledPixels = sampled;
            result.UniqueSampleColors = uniqueColors.Count;
            result.MeanLuminance = sampled > 0 ? Math.Round(lumSum / sampled, 2) : 0.0;
            // Non-blank requires at least 4 distinct sampled colors (rules out flat black/white/transparent frames).
            result.NonBlank = result.PrintWindowOk && uniqueColors.Count >= 4;
        }

        return result;
    }
}
"@

if (-not ("NoteZeroVisualProbe" -as [type])) {
    Add-Type -TypeDefinition $win32Source -ReferencedAssemblies System.Drawing
}

# Opt into Per-Monitor V2 DPI awareness before GetWindowRect/PrintWindow so captures at 150%+ DPI never crop.
[void][NoteZeroVisualProbe]::SetProcessDpiAwarenessContext([NoteZeroVisualProbe]::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)

if (-not (Test-Path -LiteralPath $ExePath)) {
    throw "NoteZero executable not found at: $ExePath"
}
if (-not (Test-Path -LiteralPath $FixturePath)) {
    throw "Fixture file not found at: $FixturePath"
}

New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

$fixtureStem = ([System.IO.Path]::GetFileNameWithoutExtension($FixturePath) -replace '[^A-Za-z0-9._-]', '_')
$timestamp = (Get-Date).ToString("yyyyMMdd-HHmmss")
$pngPath = Join-Path $OutputDir ("notezero_{0}_{1}.png" -f $fixtureStem, $timestamp)
$jsonPath = Join-Path $OutputDir ("verify_{0}_{1}.json" -f $fixtureStem, $timestamp)

$startInfo = New-Object System.Diagnostics.ProcessStartInfo
$startInfo.FileName = $ExePath
$startInfo.Arguments = ('"{0}"' -f $FixturePath)
$startInfo.WorkingDirectory = Split-Path -Parent $ExePath
$startInfo.UseShellExecute = $false

$proc = $null
$failures = New-Object System.Collections.Generic.List[string]

try {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = [System.Diagnostics.Process]::Start($startInfo)
    if ($null -eq $proc) {
        throw "Failed to start process: $ExePath"
    }

    $hwnd = [IntPtr]::Zero
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if ($proc.HasExited) {
            throw "NoteZero exited prematurely with code $($proc.ExitCode)"
        }
        $proc.Refresh()
        if ($proc.MainWindowHandle -ne [IntPtr]::Zero -and [NoteZeroVisualProbe]::IsWindowVisible($proc.MainWindowHandle)) {
            $hwnd = $proc.MainWindowHandle
            break
        }
        Start-Sleep -Milliseconds 100
    }

    if ($hwnd -eq [IntPtr]::Zero) {
        throw "Timed out after ${TimeoutMs}ms waiting for visible NoteZero window."
    }

    $windowReadyMs = $sw.ElapsedMilliseconds
    Start-Sleep -Milliseconds $WarmupMs

    $proc.Refresh()
    $responding = [bool]$proc.Responding
    $privateBytes = [int64]$proc.PrivateMemorySize64
    $workingSetBytes = [int64]$proc.WorkingSet64
    $privateMb = [math]::Round($privateBytes / 1MB, 2)
    $workingSetMb = [math]::Round($workingSetBytes / 1MB, 2)

    $winRect = New-Object NoteZeroVisualProbe+RECT
    [void][NoteZeroVisualProbe]::GetWindowRect($hwnd, [ref]$winRect)

    $clientRect = New-Object NoteZeroVisualProbe+RECT
    [void][NoteZeroVisualProbe]::GetClientRect($hwnd, [ref]$clientRect)

    $dpi = [uint32][NoteZeroVisualProbe]::GetDpiForWindow($hwnd)
    if ($dpi -eq 0) {
        $dpi = 96
    }
    $scalePercent = [int][math]::Round(($dpi / 96.0) * 100.0)

    $capture = [NoteZeroVisualProbe]::CaptureWindowPng($hwnd, $pngPath)
    $pngSizeBytes = (Get-Item -LiteralPath $pngPath).Length

    if (-not $responding) {
        $failures.Add("Process is not responding (Responding == false).")
    }
    if (-not $capture.NonBlank) {
        $failures.Add("Captured screenshot appears blank or PrintWindow failed (print_ok=$($capture.PrintWindowOk), unique_colors=$($capture.UniqueSampleColors)).")
    }
    if ($pngSizeBytes -lt 1024) {
        $failures.Add("Captured PNG is unexpectedly small (${pngSizeBytes} bytes).")
    }
    if ($privateMb -ge $MaxMemoryMb) {
        $failures.Add("Private memory ${privateMb} MB exceeded ceiling ${MaxMemoryMb} MB.")
    }
    if ($capture.Width -le 0 -or $capture.Height -le 0) {
        $failures.Add("Invalid captured window dimensions ($($capture.Width)x$($capture.Height)).")
    }

    $passed = ($failures.Count -eq 0)

    $report = [ordered]@{
        status            = if ($passed) { "PASS" } else { "FAIL" }
        timestamp_utc     = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
        exe_path          = $ExePath
        fixture_path      = $FixturePath
        pid               = $proc.Id
        window_ready_ms   = $windowReadyMs
        responding        = $responding
        dpi               = $dpi
        scale_percent     = $scalePercent
        window_rect       = [ordered]@{
            left   = $winRect.Left
            top    = $winRect.Top
            right  = $winRect.Right
            bottom = $winRect.Bottom
            width  = ($winRect.Right - $winRect.Left)
            height = ($winRect.Bottom - $winRect.Top)
        }
        client_rect       = [ordered]@{
            width  = ($clientRect.Right - $clientRect.Left)
            height = ($clientRect.Bottom - $clientRect.Top)
        }
        memory            = [ordered]@{
            private_bytes   = $privateBytes
            private_mb      = $privateMb
            working_set_bytes = $workingSetBytes
            working_set_mb  = $workingSetMb
            max_private_mb  = $MaxMemoryMb
            within_budget   = ($privateMb -lt $MaxMemoryMb)
        }
        screenshot        = [ordered]@{
            png_path             = $pngPath
            png_bytes            = $pngSizeBytes
            print_window_ok      = $capture.PrintWindowOk
            non_blank            = $capture.NonBlank
            sampled_pixels       = $capture.SampledPixels
            unique_sample_colors = $capture.UniqueSampleColors
            mean_luminance       = $capture.MeanLuminance
        }
        json_report_path  = $jsonPath
        failures          = @($failures)
    }

    $jsonText = $report | ConvertTo-Json -Depth 6
    Set-Content -LiteralPath $jsonPath -Value $jsonText -Encoding UTF8
    Write-Output $jsonText

    if (-not $passed) {
        exit 1
    }
}
finally {
    if ($null -ne $proc -and -not $proc.HasExited) {
        try {
            [void]$proc.CloseMainWindow()
            if (-not $proc.WaitForExit(3000)) {
                $proc.Kill()
                [void]$proc.WaitForExit(3000)
            }
        }
        catch {
            try {
                Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
            }
            catch {
                # Process already exited.
            }
        }
    }
    if ($null -ne $proc) {
        $proc.Dispose()
    }
}
