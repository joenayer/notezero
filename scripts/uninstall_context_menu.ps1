<#
.SYNOPSIS
    Cleanly removes all NoteZero Windows 11 Explorer context menu and "Open with" registry keys (zero admin / HKCU only).

.DESCRIPTION
    Removes every registry key created by scripts\install_context_menu.ps1 strictly under HKCU:\Software\Classes:
      1. HKCU:\Software\Classes\*\shell\NoteZero
      2. HKCU:\Software\Classes\Applications\notezero.exe

    Safe to run multiple times (idempotent). Supports -WhatIf for dry-run inspection.

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall_context_menu.ps1

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall_context_menu.ps1 -WhatIf
#>

[CmdletBinding(SupportsShouldProcess = $true)]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$keysToRemove = @(
    "HKCU:\Software\Classes\*\shell\NoteZero",
    "HKCU:\Software\Classes\Applications\notezero.exe"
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
        Write-Host "Removed $removedCount NoteZero Explorer registry key(s) cleanly (zero leftovers)." -ForegroundColor Green
    } else {
        Write-Host "No NoteZero Explorer registry keys were present; nothing to remove." -ForegroundColor Yellow
    }
}
