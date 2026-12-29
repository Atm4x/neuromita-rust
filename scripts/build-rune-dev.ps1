#requires -Version 7.0
<#
.SYNOPSIS
Build the Windows development executable with Cargo's development cache.
.DESCRIPTION
Run from any directory. Only the final Rune binary selects the optional linker.
.PARAMETER Jobs
Override automatic Cargo parallelism (6 without Unity, 3 idle, 2 active, 1 playing, compiling or unknown).
#>
[CmdletBinding()]
param(
    [ValidateSet('msvc', 'lld')]
    [string] $Linker = 'lld',
    [switch] $NoCache,
    [ValidateRange(1, 2147483647)]
    [int] $Jobs
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'This script targets Windows MSVC.' }
function Get-UnityBuildJobs {
    $editors = @(Get-Process -Name Unity -ErrorAction SilentlyContinue)
    if (!$editors.Count) { return 6 }

    try {
        $cpu = ($editors | Measure-Object CPU -Sum).Sum
        $sample = [Diagnostics.Stopwatch]::StartNew()
        $client = $env:CODEX_FILES_EXE
        if (!$client) {
            $config = Join-Path ($env:CODEX_HOME ?? "$HOME/.codex") 'config.toml'
            $section = ([IO.File]::ReadAllText($config) -split '(?m)^\[') -match '^mcp_servers\.codex_files\]'
            if ($section.Count -ne 1 -or $section[0] -notmatch '(?m)^command\s*=\s*"([^"]+codex-files\.exe)"') {
                throw 'Codex Files is unavailable.'
            }
            $client = $Matches[1]
        }

        $projects = @(Get-ChildItem "$HOME/.unity-mcp" -Filter 'unity-mcp-status-*.json' |
            Where-Object LastWriteTimeUtc -gt ([datetime]::UtcNow.AddSeconds(-15)) |
            ForEach-Object { ([IO.File]::ReadAllText($_.FullName) | ConvertFrom-Json).project_path } |
            Sort-Object -Unique)
        if ($projects.Count -ne $editors.Count) { throw 'Unity heartbeat missing or stale.' }

        $updating = $false
        foreach ($assets in $projects) {
            $request = @{ jsonrpc='2.0'; id=1; method='tools/call'; params=@{
                name='unity_snapshot'; arguments=@{ root=(Split-Path -Parent $assets); limit=1 }
            }} | ConvertTo-Json -Depth 5 -Compress
            $reply = $request | & $client --shared | ConvertFrom-Json
            if ($LASTEXITCODE -ne 0 -or $reply.result.isError) { throw 'Unity snapshot failed.' }
            $state = $reply.result.content[0].text | ConvertFrom-Json
            if ($null -eq $state.play.is_playing -or $null -eq $state.compilation.is_compiling) {
                throw 'Incomplete Unity snapshot.'
            }
            if ($state.play.is_playing -or $state.play.is_changing -or $state.compilation.is_compiling -or
                $state.compilation.is_domain_reload_pending -or $state.tests.is_running) { return 1 }
            if ($state.assets.is_updating -or $state.assets.refresh.is_refresh_in_progress) { $updating = $true }
        }

        # Treat sustained use of a quarter of one CPU core as active editing.
        $remaining = 500 - $sample.ElapsedMilliseconds
        if ($remaining -gt 0) { Start-Sleep -Milliseconds $remaining }
        $used = (Get-Process -Id $editors.Id | Measure-Object CPU -Sum).Sum - $cpu
        if ($updating -or $used -ge 0.25 * $sample.Elapsed.TotalSeconds) { return 2 }
        return 3
    }
    catch {
        Write-Warning "Cannot determine Unity activity, using -j 1. $_"
        return 1
    }
}

if (!$PSBoundParameters.ContainsKey('Jobs')) { $Jobs = Get-UnityBuildJobs }
Write-Host "Cargo -j $Jobs"
$previousIncremental = $env:CARGO_INCREMENTAL
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    if ($NoCache) { $env:CARGO_INCREMENTAL = '0' }
    $target = (& cargo +1.100.0 metadata --locked --offline --format-version 1 --no-deps |
        ConvertFrom-Json).target_directory
    if ($LASTEXITCODE -ne 0 -or -not $target) { throw 'Cannot locate Cargo target directory.' }
    $flags = @()
    $cache = Join-Path $target 'debug/incremental'
    if ($Linker -eq 'lld') { $flags += '-C', 'linker=rust-lld' }

    $timer = [Diagnostics.Stopwatch]::StartNew()
    & cargo +1.100.0 rustc --locked --offline -p neuromita -j $Jobs --bin neuromita --timings -- @flags
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed with exit code $LASTEXITCODE" }
    $timer.Stop()
    $bytes = 0
    if ($env:CARGO_INCREMENTAL -ne '0' -and (Test-Path -LiteralPath $cache)) {
        $bytes = (Get-ChildItem -LiteralPath $cache -File -Recurse |
            Measure-Object -Property Length -Sum).Sum
    }
    [pscustomobject]@{
        Target = $target
        Jobs = $Jobs
        Linker = $Linker
        Seconds = [Math]::Round($timer.Elapsed.TotalSeconds, 2)
        DebugCacheMiB = [Math]::Round($bytes / 1MB, 1)
    }
}
finally {
    if ($NoCache) {
        if ($null -eq $previousIncremental) {
            Remove-Item -LiteralPath Env:CARGO_INCREMENTAL -ErrorAction SilentlyContinue
        } else {
            $env:CARGO_INCREMENTAL = $previousIncremental
        }
    }
    Pop-Location
}
