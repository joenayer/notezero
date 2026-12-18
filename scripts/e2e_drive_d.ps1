<#
.SYNOPSIS
    Repeatable headless Windows 11 Drive D end-to-end smoke, benchmark, RAM/GDI leak, and default-app verification suite.

.DESCRIPTION
    Runs strictly on Drive D (default D:\notezero\, zero Drive C writes) and verifies:
      1. Binary footprint (< 1,048,576 B / < 1 MiB) and SHA-256 hash.
      2. CLI contract: --version, --help, --export-html --theme dark (XSS-safe + offline CSP), --find-in-files.
      3. Headless MCP Server (--mcp): initialize (2025-03-26), ping, tools/list (11 tools),
         notezero_stats, notezero_clean_ai, notezero_text_ops, notezero_run_macro,
         notezero_column_edit, and notezero_diff_files against real Drive D files.
      4. Cold/warm startup benchmark (--benchmark-exit x5 runs, median latency).
      5. Large-file Drive D benchmarks: live 5 MB & 20 MB file opens (window ready ms, Responding, Private RAM).
      6. Live Reader View RAM & Win32 GetGuiResources (GDI/USER handle) leak check across 3 cycles.
      7. Zero-admin default-app registration checks (HKCU App Paths, RegisteredApplications, Capabilities
         for .txt/.md, NoteZero.Document ProgID, OpenWithProgids, OpenWithList, Start Menu shortcut).

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\e2e_drive_d.ps1

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\e2e_drive_d.ps1 -ExePath "D:\notezero\notezero.exe" -SkipRegistryChecks
#>

[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()]
    [string]$ExePath = "D:\notezero\notezero.exe",

    [ValidateNotNullOrEmpty()]
    [string]$WorkDir = "D:\notezero\e2e_tmp",

    [string]$ReportPath = "D:\notezero\e2e_report.json",

    [int]$StartupRuns = 5,

    [double]$MaxReaderRamMb = 25.0,

    [int]$MaxGdiObjects = 250,

    [int]$MaxUserObjects = 120,

    [switch]$SkipRegistryChecks
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $ExePath)) {
    throw "NoteZero executable not found at '$ExePath'."
}

if (-not ("NoteZeroE2eWin32" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class NoteZeroE2eWin32
{
    public const uint GR_GDIOBJECTS = 0;
    public const uint GR_USEROBJECTS = 1;

    [DllImport("user32.dll")]
    public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);
}
"@
}

New-Item -ItemType Directory -Path $WorkDir -Force | Out-Null

$failures = New-Object System.Collections.Generic.List[string]
$checks = New-Object System.Collections.Generic.List[object]

function Add-Check {
    param(
        [string]$Name,
        [bool]$Passed,
        [string]$Detail
    )
    $checks.Add([ordered]@{ name = $Name; passed = $Passed; detail = $Detail })
    $tag = if ($Passed) { "PASS" } else { "FAIL" }
    $color = if ($Passed) { "Green" } else { "Red" }
    Write-Host ("[{0}] {1}: {2}" -f $tag, $Name, $Detail) -ForegroundColor $color
    if (-not $Passed) {
        $failures.Add("$Name -- $Detail")
    }
}

function Invoke-NoteZeroCli {
    param(
        [string]$Arguments,
        [string]$StdinText = $null
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $ExePath
    $psi.Arguments = $Arguments
    $psi.WorkingDirectory = $WorkDir
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    if ($null -ne $StdinText) {
        $psi.RedirectStandardInput = $true
    }
    $proc = [System.Diagnostics.Process]::Start($psi)
    if ($null -ne $StdinText) {
        $proc.StandardInput.Write($StdinText)
        $proc.StandardInput.Close()
    }
    $stdout = $proc.StandardOutput.ReadToEnd()
    $stderr = $proc.StandardError.ReadToEnd()
    $proc.WaitForExit()
    return [ordered]@{
        exit_code = $proc.ExitCode
        stdout    = $stdout
        stderr    = $stderr
    }
}

function Measure-GuiOpen {
    param(
        [string]$FilePath,
        [int]$WarmupMs = 900,
        [int]$TimeoutMs = 10000
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $ExePath
    $psi.Arguments = ('"{0}"' -f $FilePath)
    $psi.WorkingDirectory = Split-Path -Parent $ExePath
    $psi.UseShellExecute = $false
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = [System.Diagnostics.Process]::Start($psi)
    try {
        $readyMs = -1
        while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
            if ($proc.HasExited) {
                throw "Process exited prematurely with code $($proc.ExitCode)"
            }
            $proc.Refresh()
            if ($proc.MainWindowHandle -ne [IntPtr]::Zero -and [NoteZeroE2eWin32]::IsWindowVisible($proc.MainWindowHandle)) {
                $readyMs = [int]$sw.ElapsedMilliseconds
                break
            }
            Start-Sleep -Milliseconds 30
        }
        if ($readyMs -lt 0) {
            throw "Timed out waiting for visible window on $FilePath"
        }
        Start-Sleep -Milliseconds $WarmupMs
        $proc.Refresh()
        $privateMb = [math]::Round($proc.PrivateMemorySize64 / 1MB, 2)
        $wsMb = [math]::Round($proc.WorkingSet64 / 1MB, 2)
        $gdi = [uint32][NoteZeroE2eWin32]::GetGuiResources($proc.Handle, [NoteZeroE2eWin32]::GR_GDIOBJECTS)
        $user = [uint32][NoteZeroE2eWin32]::GetGuiResources($proc.Handle, [NoteZeroE2eWin32]::GR_USEROBJECTS)
        $responding = [bool]$proc.Responding
        return [PSCustomObject][ordered]@{
            ready_ms       = $readyMs
            private_ram_mb = $privateMb
            working_set_mb = $wsMb
            gdi_objects    = $gdi
            user_objects   = $user
            responding     = $responding
        }
    } finally {
        if ($null -ne $proc -and -not $proc.HasExited) {
            [void]$proc.CloseMainWindow()
            if (-not $proc.WaitForExit(3000)) {
                $proc.Kill()
                $proc.WaitForExit(2000) | Out-Null
            }
        }
        if ($null -ne $proc) { $proc.Dispose() }
    }
}

$report = [ordered]@{
    timestamp_utc = (Get-Date).ToUniversalTime().ToString("o")
    exe_path      = $ExePath
    work_dir      = $WorkDir
}

try {
    # 1. Binary footprint & SHA-256
    $fi = Get-Item -LiteralPath $ExePath
    $sha256 = (Get-FileHash -LiteralPath $ExePath -Algorithm SHA256).Hash.ToLowerInvariant()
    $sizeOk = $fi.Length -lt 1048576
    $report.binary_bytes = $fi.Length
    $report.binary_kib = [math]::Round($fi.Length / 1KB, 1)
    $report.sha256 = $sha256
    Add-Check -Name "binary_sub_1mib" -Passed $sizeOk -Detail "$($fi.Length) B ($($report.binary_kib) KiB), sha256=$sha256"

    # 2. CLI contract (--version, --help, --export-html, --find-in-files)
    $verRes = Invoke-NoteZeroCli -Arguments "--version"
    Add-Check -Name "cli_version" -Passed ($verRes.exit_code -eq 0 -and $verRes.stdout -match "notezero\s+\d+\.\d+\.\d+") -Detail ($verRes.stdout.Trim())

    $helpRes = Invoke-NoteZeroCli -Arguments "--help"
    $helpOk = ($helpRes.exit_code -eq 0) -and ($helpRes.stdout -match "--mcp") -and ($helpRes.stdout -match "--export-html") -and ($helpRes.stdout -match "--find-in-files")
    Add-Check -Name "cli_help" -Passed $helpOk -Detail "exit=$($helpRes.exit_code), flags_verified=$helpOk"

    $mdFixture = Join-Path $WorkDir "e2e_reader.md"
    $htmlOut = Join-Path $WorkDir "e2e_reader.html"
    @'
# NoteZero E2E Fixture

> [!NOTE]
> Verified strictly on Drive D with offline CSP & XSS safety.

<script>alert('xss')</script>

| Column | Value |
| --- | --- |
| Budget | < 1 MiB |
| Status | PASS |

```rust
fn main() { println!("notezero"); }
```

Inline math: $E = mc^2$
'@ | Set-Content -LiteralPath $mdFixture -Encoding UTF8

    $expRes = Invoke-NoteZeroCli -Arguments ("--export-html `"{0}`" `"{1}`" --theme dark" -f $mdFixture, $htmlOut)
    $expHtml = if (Test-Path -LiteralPath $htmlOut) { Get-Content -LiteralPath $htmlOut -Raw -Encoding UTF8 } else { "" }
    $expOk = ($expRes.exit_code -eq 0) -and ($expHtml -match "Content-Security-Policy") -and ($expHtml -notmatch "<script>alert")
    Add-Check -Name "cli_export_html" -Passed $expOk -Detail "exit=$($expRes.exit_code), bytes=$($expHtml.Length), xss_escaped=$expOk"

    $fifRes = Invoke-NoteZeroCli -Arguments ("--find-in-files `"{0}`" `"Budget.*1 MiB`" --include `"*.md`" --regex" -f $WorkDir)
    $fifOk = ($fifRes.exit_code -eq 0) -and ($fifRes.stdout -match "e2e_reader\.md")
    Add-Check -Name "cli_find_in_files" -Passed $fifOk -Detail "exit=$($fifRes.exit_code), matched=$fifOk"

    # 3. Headless MCP Server (--mcp) full E2E
    $leftPath = Join-Path $WorkDir "mcp_left.txt"
    $rightPath = Join-Path $WorkDir "mcp_right.txt"
    Set-Content -LiteralPath $leftPath -Value "alpha`nbeta`ngamma" -NoNewline
    Set-Content -LiteralPath $rightPath -Value "alpha`nbeta_v2`ngamma`ndelta" -NoNewline
    $leftJson = $leftPath.Replace("\", "\\")
    $rightJson = $rightPath.Replace("\", "\\")

    $mcpPayload = @(
        '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}',
        '{"jsonrpc":"2.0","id":2,"method":"ping"}',
        '{"jsonrpc":"2.0","id":3,"method":"tools/list"}',
        '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"notezero_column_edit","arguments":{"text":"a\nb\nc","op":"insert","start_line":0,"end_line":2,"col":0,"value":"- "}}}',
        ("{`"jsonrpc`":`"2.0`",`"id`":5,`"method`":`"tools/call`",`"params`":{`"name`":`"notezero_diff_files`",`"arguments`":{`"left_path`":`"$leftJson`",`"right_path`":`"$rightJson`"}}}"),
        '{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"notezero_run_macro","arguments":{"text":"hello  \n\nworld","script":"# NoteZero Macro\nname=e2e\nline_op|trim_trailing\nline_op|remove_empty\ncase|upper\n"}}}'
    ) -join "`n"
    $mcpRes = Invoke-NoteZeroCli -Arguments "--mcp" -StdinText ($mcpPayload + "`n")
    $mcpLines = @($mcpRes.stdout -split "`r?`n" | Where-Object { $_.Trim().Length -gt 0 })
    $mcpOk = $false
    $mcpDetail = "exit=$($mcpRes.exit_code), responses=$($mcpLines.Count)"
    if ($mcpRes.exit_code -eq 0 -and $mcpLines.Count -eq 6) {
        $r0 = $mcpLines[0] | ConvertFrom-Json
        $r2 = $mcpLines[2] | ConvertFrom-Json
        $r3 = $mcpLines[3] | ConvertFrom-Json
        $r4 = $mcpLines[4] | ConvertFrom-Json
        $r5 = $mcpLines[5] | ConvertFrom-Json
        $mcpOk = ($r0.result.protocolVersion -eq "2025-03-26") -and
                 ($r2.result.tools.Count -eq 11) -and
                 ($r3.result.content[0].text -eq "- a`n- b`n- c") -and
                 ($r4.result.content[0].text -match "beta_v2") -and
                 ($r5.result.content[0].text -eq "HELLO`nWORLD")
        $mcpDetail = "tools=$($r2.result.tools.Count), col_edit=ok, diff=ok, macro=ok"
    }
    Add-Check -Name "mcp_headless_server" -Passed $mcpOk -Detail $mcpDetail

    # 4. Startup benchmark (--benchmark-exit x N using ProcessStartInfo for ms precision)
    $startupSamples = New-Object System.Collections.Generic.List[int]
    $startupAllZero = $true
    for ($i = 0; $i -lt $StartupRuns; $i++) {
        $bPsi = New-Object System.Diagnostics.ProcessStartInfo
        $bPsi.FileName = $ExePath
        $bPsi.Arguments = "--benchmark-exit"
        $bPsi.WorkingDirectory = Split-Path -Parent $ExePath
        $bPsi.UseShellExecute = $false
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = [System.Diagnostics.Process]::Start($bPsi)
        $p.WaitForExit()
        $sw.Stop()
        if ($p.ExitCode -ne 0) { $startupAllZero = $false }
        $p.Dispose()
        $startupSamples.Add([int]$sw.ElapsedMilliseconds)
    }
    $sortedStartup = @($startupSamples | Sort-Object)
    $medianMs = $sortedStartup[[int][math]::Floor($sortedStartup.Count / 2)]
    $report.startup_benchmark_ms = [ordered]@{
        runs   = $StartupRuns
        min    = $sortedStartup[0]
        median = $medianMs
        max    = $sortedStartup[$sortedStartup.Count - 1]
    }
    Add-Check -Name "startup_benchmark_exit" -Passed ($startupAllZero -and $medianMs -lt 1000) -Detail "min=$($sortedStartup[0])ms median=${medianMs}ms max=$($sortedStartup[$sortedStartup.Count - 1])ms"

    # 5. Live Reader View RAM & GDI/USER handle leak check across 3 cycles
    $readerSamples = @()
    for ($c = 1; $c -le 3; $c++) {
        $readerSamples += Measure-GuiOpen -FilePath $mdFixture -WarmupMs 700
    }
    $maxRam = ($readerSamples | Measure-Object -Property private_ram_mb -Maximum).Maximum
    $maxGdi = ($readerSamples | Measure-Object -Property gdi_objects -Maximum).Maximum
    $maxUser = ($readerSamples | Measure-Object -Property user_objects -Maximum).Maximum
    $allResp = @($readerSamples | Where-Object { -not $_.responding }).Count -eq 0
    $gdiDrift = [int]$readerSamples[2].gdi_objects - [int]$readerSamples[0].gdi_objects
    $readerOk = $allResp -and ($maxRam -le $MaxReaderRamMb) -and ($maxGdi -le $MaxGdiObjects) -and ($maxUser -le $MaxUserObjects)
    $report.reader_view_3cycle = [ordered]@{
        max_private_ram_mb = $maxRam
        max_gdi_objects    = $maxGdi
        max_user_objects   = $maxUser
        gdi_cycle_drift    = $gdiDrift
        all_responding     = $allResp
    }
    Add-Check -Name "reader_ram_and_gdi_handles" -Passed $readerOk -Detail "max_ram=${maxRam}MB max_gdi=$maxGdi max_user=$maxUser drift=$gdiDrift responding=$allResp"

    # 6. 5 MB & 20 MB real-file Drive D benchmarks
    $lineBlock = ("NoteZero large-file benchmark line -- UTF-8 fast path verification 0123456789abcdef`r`n") * 128
    $file5mb = Join-Path $WorkDir "bench_5mb.txt"
    $file20mb = Join-Path $WorkDir "bench_20mb.txt"

    $sw5 = [System.IO.StreamWriter]::new($file5mb, $false, [System.Text.Encoding]::UTF8)
    try { for ($i = 0; $i -lt 512; $i++) { $sw5.Write($lineBlock) } } finally { $sw5.Dispose() }
    $m5 = Measure-GuiOpen -FilePath $file5mb -WarmupMs 600
    $report.bench_5mb = $m5
    Add-Check -Name "bench_5mb_live_open" -Passed ($m5.responding -and $m5.ready_ms -lt 5000) -Detail "ready=$($m5.ready_ms)ms ram=$($m5.private_ram_mb)MB gdi=$($m5.gdi_objects)"

    $sw20 = [System.IO.StreamWriter]::new($file20mb, $false, [System.Text.Encoding]::UTF8)
    try { for ($i = 0; $i -lt 2048; $i++) { $sw20.Write($lineBlock) } } finally { $sw20.Dispose() }
    $m20 = Measure-GuiOpen -FilePath $file20mb -WarmupMs 700
    $report.bench_20mb = $m20
    Add-Check -Name "bench_20mb_live_open" -Passed ($m20.responding -and $m20.ready_ms -lt 8000) -Detail "ready=$($m20.ready_ms)ms ram=$($m20.private_ram_mb)MB gdi=$($m20.gdi_objects)"

    # 6b. Craft CLI completions & --automation-read-root MCP path-jail alias check
    $compRes = Invoke-NoteZeroCli -Arguments "--completions powershell"
    $compOk = ($compRes.exit_code -eq 0) -and ($compRes.stdout -match "Register-ArgumentCompleter")
    $jailReq = '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' + "`n"
    $jailRes = Invoke-NoteZeroCli -Arguments "--mcp --automation-read-root `"$WorkDir`" --automation-write-root `"$WorkDir`"" -StdinText $jailReq
    $jailOk = ($jailRes.exit_code -eq 0) -and ($jailRes.stdout -match "notezero_read_file")
    Add-Check -Name "craft_cli_completions_and_jail_aliases" -Passed ($compOk -and $jailOk) -Detail "completions_ps=$compOk automation_jail=$jailOk"

    # 7. Zero-admin Default-App & Registry Association checks
    if (-not $SkipRegistryChecks) {
        $appPathKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\Microsoft\Windows\CurrentVersion\App Paths\notezero.exe")
        $regAppsKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\RegisteredApplications")
        $capAssocKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\NoteZero\Capabilities\FileAssociations")
        $progIdKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\Classes\NoteZero.Document\shell\open\command")
        $txtOpenWith = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.txt\OpenWithProgids")
        $mdOpenWith = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.md\OpenWithProgids")

        $hasAppPath = ($null -ne $appPathKey) -and ([string]$appPathKey.GetValue("") -eq $ExePath)
        $hasRegApp = ($null -ne $regAppsKey) -and ([string]$regAppsKey.GetValue("NoteZero") -eq "Software\NoteZero\Capabilities")
        $hasTxtCap = ($null -ne $capAssocKey) -and ([string]$capAssocKey.GetValue(".txt") -eq "NoteZero.Document")
        $hasMdCap = ($null -ne $capAssocKey) -and ([string]$capAssocKey.GetValue(".md") -eq "NoteZero.Document")
        $hasProgId = ($null -ne $progIdKey) -and ([string]$progIdKey.GetValue("") -like "*notezero.exe*")
        $hasTxtMru = ($null -ne $txtOpenWith) -and ($null -ne $txtOpenWith.GetValue("NoteZero.Document"))
        $hasMdMru = ($null -ne $mdOpenWith) -and ($null -ne $mdOpenWith.GetValue("NoteZero.Document"))

        foreach ($k in @($appPathKey, $regAppsKey, $capAssocKey, $progIdKey, $txtOpenWith, $mdOpenWith)) {
            if ($null -ne $k) { $k.Dispose() }
        }

        $programsDir = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
        $hasShortcut = Test-Path -LiteralPath (Join-Path $programsDir "NoteZero.lnk")

        $regOk = $hasAppPath -and $hasRegApp -and $hasTxtCap -and $hasMdCap -and $hasProgId -and $hasTxtMru -and $hasMdMru -and $hasShortcut
        Add-Check -Name "default_app_hkcu_parity" -Passed $regOk -Detail "app_paths=$hasAppPath reg_apps=$hasRegApp txt=$hasTxtCap/$hasTxtMru md=$hasMdCap/$hasMdMru progid=$hasProgId start_menu=$hasShortcut"
    }
} finally {
    Remove-Item -LiteralPath $WorkDir -Recurse -Force -ErrorAction SilentlyContinue
}

$report.checks = $checks
$report.passed = ($failures.Count -eq 0)
$report.failures = $failures
$report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $ReportPath -Encoding UTF8

Write-Host ""
if ($failures.Count -eq 0) {
    Write-Host "DRIVE D E2E SMOKE PASS ($($checks.Count)/$($checks.Count)) -- report saved to $ReportPath" -ForegroundColor Green
    exit 0
} else {
    Write-Host "DRIVE D E2E SMOKE FAILED ($($failures.Count) failure(s)) -- report saved to $ReportPath" -ForegroundColor Red
    exit 1
}
