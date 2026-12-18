<#
.SYNOPSIS
    Zero-admin Windows 11 installer for NoteZero with full Default-App parity (defaults to Drive D: D:\notezero\).

.DESCRIPTION
    Installs and registers NoteZero strictly per-user (HKCU only, zero Administrator/UAC prompts):
      1. Creates the target install directory (default: D:\notezero\).
      2. Copies notezero.exe from -SourceExe (or downloads & SHA-256 verifies the latest GitHub Release).
      3. Installs File Explorer context menu & "Open with" entries via install_context_menu.ps1.
      4. Registers Windows 11 App Paths (HKCU\...\App Paths\notezero.exe) so Win+R -> "notezero" works.
      5. Registers ProgID (NoteZero.Document), Capabilities\FileAssociations (19 formats), and
         HKCU\Software\RegisteredApplications so NoteZero appears natively in Settings -> Default apps.
      6. Registers per-extension OpenWithProgids & OpenWithList MRU entries cleanly without clobbering UserChoice.
      7. Creates a per-user Start Menu shortcut (NoteZero.lnk) by default (opt-out with -SkipStartMenuShortcut).
      8. Optionally updates the per-user PATH environment variable (opt-out with -SkipPath).

.PARAMETER InstallDir
    Target installation directory. Defaults to D:\notezero.

.PARAMETER SourceExe
    Optional local path to notezero.exe. If omitted and target does not exist, downloads & SHA-256 verifies
    the latest GitHub Release.

.PARAMETER SkipContextMenu
    Skip registering the File Explorer right-click and "Open with" entries.

.PARAMETER SkipDefaultAppRegistration
    Skip registering App Paths, ProgID, RegisteredApplications, and OpenWithList MRU entries.

.PARAMETER SkipStartMenuShortcut
    Skip creating the per-user Start Menu shortcut.

.PARAMETER CreateStartMenuShortcut
    Backward-compatible switch (Start Menu shortcut is created by default unless -SkipStartMenuShortcut is passed).

.PARAMETER SkipPath
    Skip adding InstallDir to the per-user PATH environment variable.

.PARAMETER Portable
    Create portable.txt beside notezero.exe for self-contained portable config storage.

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_notezero.ps1 -SourceExe .\notezero.exe

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\install_notezero.ps1 -WhatIf
#>

[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [ValidateNotNullOrEmpty()]
    [string]$InstallDir = "D:\notezero",

    [string]$SourceExe = "",

    [switch]$SkipContextMenu,

    [switch]$SkipDefaultAppRegistration,

    [switch]$SkipStartMenuShortcut,

    [switch]$CreateStartMenuShortcut,

    [switch]$SkipPath,

    [switch]$Portable
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$targetExe = Join-Path $InstallDir "notezero.exe"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path

$supportedExtensions = @(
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

function Set-HkcuValues {
    param(
        [Parameter(Mandatory = $true)]
        [string]$SubKeyPath,
        [Parameter(Mandatory = $true)]
        [hashtable]$Properties
    )

    $displayPath = "HKCU:\$SubKeyPath"
    if ($PSCmdlet.ShouldProcess($displayPath, "Create or update HKCU registry key")) {
        $regKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($SubKeyPath)
        if ($null -eq $regKey) {
            throw "Failed to create or open HKCU registry key: $displayPath"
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

function Register-OpenWithMru {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Extension,
        [Parameter(Mandatory = $true)]
        [string]$ExeName,
        [Parameter(Mandatory = $true)]
        [string]$ProgId
    )

    $progIdsSubKey = "Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$Extension\OpenWithProgids"
    if ($PSCmdlet.ShouldProcess("HKCU:\$progIdsSubKey", "Register $ProgId in OpenWithProgids")) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($progIdsSubKey)
        if ($null -ne $key) {
            try {
                $key.SetValue($ProgId, [byte[]]@(), [Microsoft.Win32.RegistryValueKind]::None)
            } finally {
                $key.Dispose()
            }
        }
    }

    $mruSubKey = "Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$Extension\OpenWithList"
    if ($PSCmdlet.ShouldProcess("HKCU:\$mruSubKey", "Register $ExeName in OpenWithList MRU")) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($mruSubKey)
        if ($null -ne $key) {
            try {
                $existingSlot = $null
                $usedSlots = New-Object System.Collections.Generic.HashSet[string]
                foreach ($valName in $key.GetValueNames()) {
                    if ($valName -eq "MRUList") { continue }
                    [void]$usedSlots.Add($valName.ToLowerInvariant())
                    $val = [string]$key.GetValue($valName, "")
                    if ($val.Equals($ExeName, [System.StringComparison]::OrdinalIgnoreCase)) {
                        $existingSlot = $valName
                    }
                }
                if ($null -eq $existingSlot) {
                    foreach ($ch in [char[]]"abcdefghijklmnopqrstuvwxyz") {
                        $slot = [string]$ch
                        if (-not $usedSlots.Contains($slot)) {
                            $existingSlot = $slot
                            $key.SetValue($slot, $ExeName, [Microsoft.Win32.RegistryValueKind]::String)
                            break
                        }
                    }
                }
                if ($null -ne $existingSlot) {
                    $mru = [string]$key.GetValue("MRUList", "")
                    if ($mru -notlike "*$existingSlot*") {
                        $key.SetValue("MRUList", "$mru$existingSlot", [Microsoft.Win32.RegistryValueKind]::String)
                    }
                }
            } finally {
                $key.Dispose()
            }
        }
    }
}

# 1. Target install directory
if ($PSCmdlet.ShouldProcess($InstallDir, "Create installation directory")) {
    if (-not (Test-Path -LiteralPath $InstallDir)) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    }
}

# 2. Copy or SHA-256 verified download of notezero.exe
if (-not [string]::IsNullOrWhiteSpace($SourceExe)) {
    if (-not (Test-Path -LiteralPath $SourceExe)) {
        throw "Source executable not found: '$SourceExe'"
    }
    $resolvedSrc = (Resolve-Path -LiteralPath $SourceExe).Path
    if ($resolvedSrc -ne $targetExe -and $PSCmdlet.ShouldProcess($targetExe, "Copy notezero.exe")) {
        Copy-Item -LiteralPath $resolvedSrc -Destination $targetExe -Force
    }
} elseif (-not (Test-Path -LiteralPath $targetExe)) {
    $baseUrl = "https://github.com/joenayer/notezero/releases/latest/download"
    $releaseUrl = "$baseUrl/notezero.exe"
    $sumsUrl = "$baseUrl/SHA256SUMS.txt"
    if ($PSCmdlet.ShouldProcess($targetExe, "Download and SHA-256 verify latest NoteZero release")) {
        $tmpExe = Join-Path $InstallDir "notezero.download.tmp"
        $tmpSums = Join-Path $InstallDir "SHA256SUMS.download.tmp"
        try {
            Invoke-WebRequest -Uri $releaseUrl -OutFile $tmpExe -UseBasicParsing
            Invoke-WebRequest -Uri $sumsUrl -OutFile $tmpSums -UseBasicParsing
            $expectedLine = Get-Content -LiteralPath $tmpSums | Where-Object { $_ -match "notezero\.exe$" } | Select-Object -First 1
            if (-not $expectedLine) {
                throw "Could not find notezero.exe entry in SHA256SUMS.txt"
            }
            $expectedHash = ($expectedLine -split "\s+")[0].ToUpperInvariant()
            $actualHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $tmpExe).Hash.ToUpperInvariant()
            if ($expectedHash -ne $actualHash) {
                throw "SHA-256 mismatch! Expected $expectedHash, got $actualHash"
            }
            Move-Item -LiteralPath $tmpExe -Destination $targetExe -Force
        } finally {
            Remove-Item -LiteralPath $tmpExe, $tmpSums -Force -ErrorAction SilentlyContinue
        }
    }
}

if ($Portable) {
    $portableMarker = Join-Path $InstallDir "portable.txt"
    if ($PSCmdlet.ShouldProcess($portableMarker, "Enable portable mode (portable.txt)")) {
        New-Item -ItemType File -Path $portableMarker -Force | Out-Null
    }
}

# 3. Copy helper scripts and register Explorer context menu
foreach ($helper in @("install_context_menu.ps1", "uninstall_context_menu.ps1")) {
    $srcHelper = Join-Path $scriptDir $helper
    $dstHelper = Join-Path $InstallDir $helper
    if ((Test-Path -LiteralPath $srcHelper) -and ($srcHelper -ne $dstHelper)) {
        if ($PSCmdlet.ShouldProcess($dstHelper, "Copy helper script $helper")) {
            Copy-Item -LiteralPath $srcHelper -Destination $dstHelper -Force
        }
    }
}

if (-not $SkipContextMenu) {
    $ctxScript = Join-Path $InstallDir "install_context_menu.ps1"
    if (-not (Test-Path -LiteralPath $ctxScript)) {
        $ctxScript = Join-Path $scriptDir "install_context_menu.ps1"
    }
    if (Test-Path -LiteralPath $ctxScript) {
        if ($WhatIfPreference) {
            & $ctxScript -ExePath $targetExe -WhatIf
        } else {
            & $ctxScript -ExePath $targetExe
        }
    }
}

# 4. Zero-admin Windows 11 Default-App registration (App Paths, ProgID, Capabilities, RegisteredApplications, OpenWithList)
if (-not $SkipDefaultAppRegistration) {
    $iconValue = "$targetExe,0"
    $commandValue = "`"$targetExe`" `"%1`""

    # 4a. App Paths (enables Win+R -> notezero and shell launching)
    Set-HkcuValues -SubKeyPath "Software\Microsoft\Windows\CurrentVersion\App Paths\notezero.exe" -Properties @{
        "(Default)" = $targetExe
        "Path"      = $InstallDir
    }

    # 4b. ProgID (NoteZero.Document)
    Set-HkcuValues -SubKeyPath "Software\Classes\NoteZero.Document" -Properties @{
        "(Default)" = "NoteZero Document"
    }
    Set-HkcuValues -SubKeyPath "Software\Classes\NoteZero.Document\DefaultIcon" -Properties @{
        "(Default)" = $iconValue
    }
    Set-HkcuValues -SubKeyPath "Software\Classes\NoteZero.Document\shell\open\command" -Properties @{
        "(Default)" = $commandValue
    }

    # 4c. Capabilities & RegisteredApplications (Windows 11 Settings -> Default Apps)
    Set-HkcuValues -SubKeyPath "Software\NoteZero\Capabilities" -Properties @{
        "ApplicationName"        = "NoteZero"
        "ApplicationDescription" = "NoteZero - Sub-1 MiB Native Windows 11 Notepad & 19-Format Reader"
    }
    $assocProps = @{}
    foreach ($ext in $supportedExtensions) {
        $assocProps[$ext] = "NoteZero.Document"
    }
    Set-HkcuValues -SubKeyPath "Software\NoteZero\Capabilities\FileAssociations" -Properties $assocProps

    Set-HkcuValues -SubKeyPath "Software\RegisteredApplications" -Properties @{
        "NoteZero" = "Software\NoteZero\Capabilities"
    }

    # 4d. Per-extension OpenWithProgids & OpenWithList MRU (safe append, never touches UserChoice)
    foreach ($ext in $supportedExtensions) {
        Register-OpenWithMru -Extension $ext -ExeName "notezero.exe" -ProgId "NoteZero.Document"
    }
}

# 5. Per-user Start Menu shortcut (created by default unless -SkipStartMenuShortcut)
$shouldCreateShortcut = (-not $SkipStartMenuShortcut) -or $CreateStartMenuShortcut
if ($shouldCreateShortcut) {
    $programsDir = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
    $lnkPath = Join-Path $programsDir "NoteZero.lnk"
    if ($PSCmdlet.ShouldProcess($lnkPath, "Create per-user Start Menu shortcut")) {
        $wsh = New-Object -ComObject WScript.Shell
        $sc = $wsh.CreateShortcut($lnkPath)
        $sc.TargetPath = $targetExe
        $sc.WorkingDirectory = $InstallDir
        $sc.IconLocation = "$targetExe,0"
        $sc.Description = "NoteZero - Native Windows 11 Notepad & 19-Format Reader"
        $sc.Save()
    }
}

# 6. Per-user PATH update (opt-out with -SkipPath)
if (-not $SkipPath) {
    $currentUserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $segments = @()
    if (-not [string]::IsNullOrWhiteSpace($currentUserPath)) {
        $segments = @($currentUserPath -split ";" | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    }
    $alreadyInPath = $false
    foreach ($seg in $segments) {
        if ($seg.TrimEnd("\").Equals($InstallDir.TrimEnd("\"), [System.StringComparison]::OrdinalIgnoreCase)) {
            $alreadyInPath = $true
            break
        }
    }
    if (-not $alreadyInPath) {
        if ($PSCmdlet.ShouldProcess("HKCU Environment Path", "Append $InstallDir to user PATH")) {
            $newPath = if ($segments.Count -eq 0) { $InstallDir } else { ($segments + $InstallDir) -join ";" }
            [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        }
    }
}

# 7. Notify Windows Explorer of shell association updates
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

    Write-Host "NoteZero installed cleanly with full zero-admin Default-App parity at $targetExe" -ForegroundColor Green
}
