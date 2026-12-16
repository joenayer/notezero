<#
.SYNOPSIS
    Installs NoteZero for Windows 10/11 (single < 1 MiB native executable, SHA-256 verified).
.EXAMPLE
    irm https://raw.githubusercontent.com/joenayer/notezero/main/scripts/install.ps1 | iex
.EXAMPLE
    .\install.ps1 -InstallDir "D:\notezero" -Portable
#>
[CmdletBinding()]
param(
    [string]$InstallDir = "$env:LOCALAPPDATA\NoteZero",
    [string]$Version = "latest",
    [switch]$Portable,
    [switch]$NoPath
)

$ErrorActionPreference = "Stop"
$Repo = "joenayer/notezero"

if ($Version -eq "latest") {
    $BaseUrl = "https://github.com/$Repo/releases/latest/download"
} else {
    $BaseUrl = "https://github.com/$Repo/releases/download/$Version"
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$ExePath = Join-Path $InstallDir "notezero.exe"
$SumsPath = Join-Path $env:TEMP "notezero-SHA256SUMS.txt"
$TmpExe = Join-Path $env:TEMP "notezero-download.exe"

Write-Host "Downloading NoteZero ($Version) to $InstallDir ..." -ForegroundColor Cyan
Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/notezero.exe" -OutFile $TmpExe
Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath

$ExpectedLine = Get-Content $SumsPath | Where-Object { $_ -match "notezero\.exe$" } | Select-Object -First 1
if (-not $ExpectedLine) {
    throw "Could not find notezero.exe entry in SHA256SUMS.txt"
}
$ExpectedHash = ($ExpectedLine -split "\s+")[0].ToUpperInvariant()
$ActualHash = (Get-FileHash -Algorithm SHA256 -Path $TmpExe).Hash.ToUpperInvariant()

if ($ExpectedHash -ne $ActualHash) {
    Remove-Item -Force $TmpExe, $SumsPath -ErrorAction SilentlyContinue
    throw "SHA-256 mismatch! Expected $ExpectedHash, got $ActualHash"
}

Move-Item -Force $TmpExe $ExePath
Remove-Item -Force $SumsPath -ErrorAction SilentlyContinue

if ($Portable) {
    New-Item -ItemType File -Force -Path (Join-Path $InstallDir "portable.txt") | Out-Null
    Write-Host "Portable mode enabled (portable.txt created beside notezero.exe)." -ForegroundColor Green
}

if (-not $NoPath) {
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if ($UserPath -notlike "*$InstallDir*") {
        $NewPath = if ([string]::IsNullOrWhiteSpace($UserPath)) { $InstallDir } else { "$UserPath;$InstallDir" }
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        Write-Host "Added $InstallDir to your user PATH (restart terminal to take effect)." -ForegroundColor Green
    }
}

$SizeKB = [math]::Round((Get-Item $ExePath).Length / 1KB, 1)
Write-Host "Installed NoteZero ($SizeKB KiB, SHA-256 verified) at $ExePath" -ForegroundColor Green
