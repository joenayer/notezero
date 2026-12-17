<#
.SYNOPSIS
    Cleanly removes all NoteZero Windows 11 Explorer, Default-App, and Start Menu registrations (zero admin / HKCU only).

.DESCRIPTION
    Removes every registry key and value created by scripts\install_context_menu.ps1 and scripts\install_notezero.ps1
    strictly under HKCU:
      1. HKCU:\Software\Classes\*\shell\NoteZero
      2. HKCU:\Software\Classes\Applications\notezero.exe
      3. HKCU:\Software\Classes\NoteZero.Document
      4. HKCU:\Software\NoteZero
      5. HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\notezero.exe
      6. HKCU:\Software\RegisteredApplications -> NoteZero value
      7. Per-extension OpenWithProgids -> NoteZero.Document value

    Safe to run multiple times (idempotent). Supports -WhatIf for dry-run inspection.

.PARAMETER RemoveStartMenuShortcut
    Also remove the per-user Start Menu shortcut (NoteZero.lnk).

.PARAMETER RemoveFromPath
    Also remove -InstallDir from the per-user PATH environment variable.

.PARAMETER InstallDir
    Installation directory to remove from user PATH when -RemoveFromPath is specified. Defaults to D:\notezero.

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall_context_menu.ps1

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall_context_menu.ps1 -WhatIf
#>

[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [switch]$RemoveStartMenuShortcut,
    [switch]$RemoveFromPath,
    [string]$InstallDir = "D:\notezero"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$keysToRemove = @(
    "HKCU:\Software\Classes\*\shell\NoteZero",
    "HKCU:\Software\Classes\Applications\notezero.exe",
    "HKCU:\Software\Classes\NoteZero.Document",
    "HKCU:\Software\NoteZero",
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\notezero.exe"
)

$supportedExtensions = @(
    ".txt", ".md", ".markdown", ".csv", ".tsv",
    ".json", ".jsonl", ".yaml", ".yml", ".toml",
    ".xml", ".html", ".htm", ".env", ".ini",
    ".conf", ".diff", ".patch", ".log"
)

$removedCount = 0

foreach ($key in $keysToRemove) {
    if (Test-Path -LiteralPath $key) {
        if ($PSCmdlet.ShouldProcess($key, "Remove HKCU registry key recursively")) {
            Remove-Item -LiteralPath $key -Recurse -Force
            $removedCount++
        }
    } else {
        Write-Verbose "Registry key already absent: $key"
    }
}

# Remove RegisteredApplications\NoteZero value
$regAppsSubKey = "Software\RegisteredApplications"
$regAppsKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($regAppsSubKey, $true)
if ($null -ne $regAppsKey) {
    try {
        if ($null -ne $regAppsKey.GetValue("NoteZero")) {
            if ($PSCmdlet.ShouldProcess("HKCU:\$regAppsSubKey\NoteZero", "Remove RegisteredApplications entry")) {
                $regAppsKey.DeleteValue("NoteZero", $false)
                $removedCount++
            }
        }
    } finally {
        $regAppsKey.Dispose()
    }
}

# Remove NoteZero.Document from per-extension OpenWithProgids
foreach ($ext in $supportedExtensions) {
    $subKey = "Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$ext\OpenWithProgids"
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($subKey, $true)
    if ($null -ne $k) {
        try {
            if ($null -ne $k.GetValue("NoteZero.Document")) {
                if ($PSCmdlet.ShouldProcess("HKCU:\$subKey\NoteZero.Document", "Remove OpenWithProgids entry")) {
                    $k.DeleteValue("NoteZero.Document", $false)
                    $removedCount++
                }
            }
        } finally {
            $k.Dispose()
        }
    }
}

if ($RemoveStartMenuShortcut) {
    $programsDir = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
    $lnkPath = Join-Path $programsDir "NoteZero.lnk"
    if (Test-Path -LiteralPath $lnkPath) {
        if ($PSCmdlet.ShouldProcess($lnkPath, "Remove Start Menu shortcut")) {
            Remove-Item -LiteralPath $lnkPath -Force
            $removedCount++
        }
    }
}

if ($RemoveFromPath) {
    $currentUserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not [string]::IsNullOrWhiteSpace($currentUserPath)) {
        $filtered = @($currentUserPath -split ";" | Where-Object {
            (-not [string]::IsNullOrWhiteSpace($_)) -and
            (-not $_.TrimEnd("\").Equals($InstallDir.TrimEnd("\"), [System.StringComparison]::OrdinalIgnoreCase))
        })
        $newPath = $filtered -join ";"
        if ($newPath -ne $currentUserPath) {
            if ($PSCmdlet.ShouldProcess("HKCU Environment Path", "Remove $InstallDir from user PATH")) {
                [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
                $removedCount++
            }
        }
    }
}

if (-not $WhatIfPreference) {
    try {
        if (-not ("NoteZeroShellNotify" -as [type])) {
            Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class NoteZeroShellNotify
{
    [DllImport("shell32.dll", CharSet = CharSet.Auto, SetLastError = true)]
    public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@
        }
        [NoteZeroShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
    } catch {
        Write-Verbose "SHChangeNotify skipped: $($_.Exception.Message)"
    }

    if ($removedCount -gt 0) {
        Write-Host "Removed $removedCount NoteZero registration entry/entries cleanly (zero leftovers)." -ForegroundColor Green
    } else {
        Write-Host "No NoteZero registrations were present; nothing to remove." -ForegroundColor Yellow
    }
}
