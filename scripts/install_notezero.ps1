<#
.SYNOPSIS
    One-click zero-admin installer for NoteZero on Windows 11 (defaults to Drive D: D:\notezero\).

.DESCRIPTION
    Installs NoteZero without Administrator privileges (HKCU only):
      1. Creates the target install directory (default: D:\notezero\).
      2. Copies notezero.exe from -SourceExe (or downloads the latest GitHub Release if omitted).
      3. Copies Explorer context-menu helper scripts and invokes install_context_menu.ps1.
      4. Optionally creates a per-user Start Menu shortcut (-CreateStartMenuShortcut).

.PARAMETER InstallDir
    Target installation directory. Defaults to D:\notezero.

.PARAMETER SourceExe
    Optional local path to notezero.exe. If omitted, downloads the latest release from GitHub.

.PARAMETER SkipContextMenu
    Skip registering the File Explorer right-click and "Open with" entries.

.PARAMETER CreateStartMenuShortcut
    Create a per-user Start Menu shortcut for NoteZero.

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

    [switch]$CreateStartMenuShortcut
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$targetExe = Join-Path $InstallDir "notezero.exe"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path

if ($PSCmdlet.ShouldProcess($InstallDir, "Create installation directory")) {
    if (-not (Test-Path -LiteralPath $InstallDir)) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    }
}

if (-not [string]::IsNullOrWhiteSpace($SourceExe)) {
    if (-not (Test-Path -LiteralPath $SourceExe)) {
        throw "Source executable not found: '$SourceExe'"
    }
    $resolvedSrc = (Resolve-Path -LiteralPath $SourceExe).Path
    if ($resolvedSrc -ne $targetExe -and $PSCmdlet.ShouldProcess($targetExe, "Copy notezero.exe")) {
        Copy-Item -LiteralPath $resolvedSrc -Destination $targetExe -Force
    }
} elseif (-not (Test-Path -LiteralPath $targetExe)) {
    $releaseUrl = "https://github.com/joenayer/notezero/releases/latest/download/notezero-windows-x64.exe"
    if ($PSCmdlet.ShouldProcess($targetExe, "Download latest NoteZero release from $releaseUrl")) {
        Invoke-WebRequest -Uri $releaseUrl -OutFile $targetExe -UseBasicParsing
    }
}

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

if ($CreateStartMenuShortcut) {
    $programsDir = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
    $lnkPath = Join-Path $programsDir "NoteZero.lnk"
    if ($PSCmdlet.ShouldProcess($lnkPath, "Create Start Menu shortcut")) {
        $wsh = New-Object -ComObject WScript.Shell
        $sc = $wsh.CreateShortcut($lnkPath)
        $sc.TargetPath = $targetExe
        $sc.WorkingDirectory = $InstallDir
        $sc.IconLocation = "$targetExe,0"
        $sc.Description = "NoteZero - Native Windows 11 Notepad & Multi-Format Reader"
        $sc.Save()
    }
}

if (-not $WhatIfPreference) {
    Write-Host "NoteZero installed cleanly to $targetExe" -ForegroundColor Green
}
