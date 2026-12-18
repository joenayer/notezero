<#
.SYNOPSIS
    Registers NoteZero in the Windows 11 File Explorer context menu and "Open with" list (zero admin / HKCU only).

.DESCRIPTION
    Adds per-user registry keys strictly under HKCU:\Software\Classes (no Administrator/UAC prompt required):
      1. HKCU:\Software\Classes\*\shell\NoteZero — adds "Open with NoteZero" with NoteZero's embedded icon.
      2. HKCU:\Software\Classes\Applications\notezero.exe — registers FriendlyAppName, DefaultIcon,
         shell\open\command, and SupportedTypes so NoteZero appears cleanly in Windows 11 "Open with" menus.

    Defaults to Drive D (D:\notezero\notezero.exe). Supports -WhatIf for dry-run inspection.

.PARAMETER ExePath
    Full path to notezero.exe. Defaults to D:\notezero\notezero.exe.

.PARAMETER Force
    Register keys even if the executable does not currently exist at -ExePath.

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_context_menu.ps1

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_context_menu.ps1 -WhatIf

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_context_menu.ps1 -ExePath "D:\tools\notezero\notezero.exe"
#>

[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [ValidateNotNullOrEmpty()]
    [string]$ExePath = "D:\notezero\notezero.exe",

    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$resolvedExe = $ExePath
if (Test-Path -LiteralPath $ExePath) {
    $resolvedExe = (Resolve-Path -LiteralPath $ExePath).Path
} elseif (-not $WhatIfPreference -and -not $Force) {
    throw "NoteZero executable not found at '$ExePath'. Copy notezero.exe to Drive D (e.g. D:\notezero\notezero.exe), pass -ExePath <path>, or pass -Force to register anyway."
} elseif (-not $WhatIfPreference) {
    Write-Warning "Executable not found at '$ExePath'; registering anyway because -Force was specified."
}

$supportedTypes = @(
    ".txt", ".md", ".markdown", ".mdown", ".mkd", ".mdx",
    ".html", ".htm", ".xhtml",
    ".json", ".jsonl", ".ndjson", ".jsonc", ".geojson", ".har", ".webmanifest",
    ".csv", ".tsv", ".log", ".diff", ".patch",
    ".yaml", ".yml", ".toml",
    ".env", ".ini", ".conf", ".properties", ".cfg",
    ".xml", ".svg", ".csproj", ".plist", ".xaml", ".axaml",
    ".props", ".targets", ".nuspec", ".resx", ".rss", ".atom",
    ".one", ".onepkg"
)

$shellKey = "HKCU:\Software\Classes\*\shell\NoteZero"
$shellCommandKey = "$shellKey\command"

$appKey = "HKCU:\Software\Classes\Applications\notezero.exe"
$appIconKey = "$appKey\DefaultIcon"
$appCommandKey = "$appKey\shell\open\command"
$appSupportedTypesKey = "$appKey\SupportedTypes"

$iconValue = "$resolvedExe,0"
$commandValue = "`"$resolvedExe`" `"%1`""

function Set-RegistryKeyValues {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,

        [Parameter(Mandatory = $true)]
        [hashtable]$Properties
    )

    if ($PSCmdlet.ShouldProcess($Path, "Create or update HKCU registry key")) {
        $subKeyPath = $Path -replace '^HKCU:\\', ''
        $regKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($subKeyPath)
        if ($null -eq $regKey) {
            throw "Failed to create or open HKCU registry key: $Path"
        }
        try {
            foreach ($name in $Properties.Keys) {
                $valueName = if ($name -eq "(Default)") { "" } else { $name }
                $regKey.SetValue($valueName, [string]$Properties[$name], [Microsoft.Win32.RegistryValueKind]::String)
            }
        } finally {
            $regKey.Dispose()
        }
    }
}

# 1. File Explorer right-click context menu ("Open with NoteZero")
Set-RegistryKeyValues -Path $shellKey -Properties @{
    "(Default)" = "Open with NoteZero"
    "Icon"      = $iconValue
}
Set-RegistryKeyValues -Path $shellCommandKey -Properties @{
    "(Default)" = $commandValue
}

# 2. Windows 11 "Open with" application registration
Set-RegistryKeyValues -Path $appKey -Properties @{
    "FriendlyAppName" = "NoteZero"
}
Set-RegistryKeyValues -Path $appIconKey -Properties @{
    "(Default)" = $iconValue
}
Set-RegistryKeyValues -Path $appCommandKey -Properties @{
    "(Default)" = $commandValue
}

$supportedTypeProps = @{}
foreach ($ext in $supportedTypes) {
    $supportedTypeProps[$ext] = ""
}
Set-RegistryKeyValues -Path $appSupportedTypesKey -Properties $supportedTypeProps

# 3. Notify Windows Explorer of shell association update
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

    Write-Host "Installed NoteZero Explorer integration (HKCU, zero admin):" -ForegroundColor Green
    Write-Host "  Executable : $resolvedExe"
    Write-Host "  Context    : $shellKey"
    Write-Host "  Open With  : $appKey ($($supportedTypes.Count) file types)"
}
