<#
Idle footprint of one exe. Starts it, samples at t=15s, takes CPU delta to t=30s, waits for self-exit.
  .\measure.ps1 -Exe <path> [-Args a,b] [-Runs 3] [-Name label] [-Out results.json]
Only the process it starts is ever stopped. CPU/memory of child processes is NOT counted.
ttfwMs = process start to first visible top-level window (not necessarily first painted frame).
#>
param(
    [Parameter(Mandatory)][string]$Exe,
    [Alias('Args')][string[]]$ExeArgs,
    [int]$Runs = 3,
    [string]$Name,
    [string]$Out = (Join-Path $PSScriptRoot 'results.json')
)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (-not $Name) { $Name = [IO.Path]::GetFileNameWithoutExtension($Exe) }

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Bench {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("kernel32.dll")] public static extern bool QueryProcessCycleTime(IntPtr h, out ulong c);
    public static int[] Window(int pid) {
        int[] res = null;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            RECT r;
            if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.R > r.L && r.B > r.T) {
                res = new[] { r.L, r.T, r.R - r.L, r.B - r.T }; return false;
            }
            return true;
        }, IntPtr.Zero);
        return res;
    }
}
'@
[void][Bench]::SetProcessDPIAware()

function Get-Cycles($p) { [uint64]$c = 0; [void][Bench]::QueryProcessCycleTime($p.Handle, [ref]$c); $c }
function Wait-Until($sw, $sec) { $ms = $sec * 1000 - $sw.ElapsedMilliseconds; if ($ms -gt 0) { Start-Sleep -Milliseconds $ms } }

$env:MONET_BENCH_SECS = '40'
$samples = foreach ($run in 1..$Runs) {
    $start = @{ FilePath = $Exe; PassThru = $true; WorkingDirectory = (Split-Path $Exe) }
    if ($ExeArgs) { $start.ArgumentList = $ExeArgs }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process @start
    try {
        $null = $p.Handle  # keep a handle so ExitCode stays readable
        $ttfw = $null; $win = $null
        while (-not $p.HasExited -and $sw.ElapsedMilliseconds -lt 10000) {
            $win = [Bench]::Window($p.Id)
            if ($win) { $ttfw = $sw.ElapsedMilliseconds; break }
            Start-Sleep -Milliseconds 2
        }
        Wait-Until $sw 15
        if ($p.HasExited) { throw "$Name exited before t=15s (code $($p.ExitCode))" }
        $p.Refresh()
        $cpu0 = $p.TotalProcessorTime.TotalMilliseconds; $cyc0 = Get-Cycles $p
        $ws = $p.WorkingSet64; $commit = $p.PrivateMemorySize64; $threads = $p.Threads.Count; $handles = $p.HandleCount
        $win = [Bench]::Window($p.Id)
        $priv = (Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)").WorkingSetPrivate
        # one instance per adapter; class names are locale independent, unlike Get-Counter paths
        $gpu = @(Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name LIKE 'pid[_]$($p.Id)[_]%'")
        Wait-Until $sw 30
        if ($p.HasExited) { throw "$Name exited before t=30s (code $($p.ExitCode))" }
        $p.Refresh()
        $cpu1 = $p.TotalProcessorTime.TotalMilliseconds; $cyc1 = Get-Cycles $p
        $selfExit = $p.WaitForExit(20000)
        [ordered]@{
            privateWsBytes = [long]$priv
            workingSetBytes = $ws
            privateCommitBytes = $commit
            threads = $threads
            handles = $handles
            cpuMs15to30 = [math]::Round($cpu1 - $cpu0, 1)
            cpuMcycles15to30 = [math]::Round(($cyc1 - $cyc0) / 1e6, 2)
            gpuDedicatedBytes = [long]($gpu | Measure-Object DedicatedUsage -Sum).Sum
            gpuSharedBytes = [long]($gpu | Measure-Object SharedUsage -Sum).Sum
            gpuAdapters = @($gpu | Where-Object { $_.DedicatedUsage -or $_.SharedUsage } | ForEach-Object { "$($_.Name -replace '^pid_\d+_','') ded=$($_.DedicatedUsage) shr=$($_.SharedUsage)" })
            ttfwMs = $ttfw
            windowXYWH = $win
            selfExit = $selfExit
        }
        Write-Host "$Name run $run ok"
    }
    finally { if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() } }
}

$median = [ordered]@{}
foreach ($k in 'privateWsBytes', 'workingSetBytes', 'privateCommitBytes', 'threads', 'handles', 'cpuMs15to30', 'cpuMcycles15to30', 'gpuDedicatedBytes', 'gpuSharedBytes', 'ttfwMs') {
    $v = @($samples | ForEach-Object { $_[$k] } | Where-Object { $null -ne $_ } | Sort-Object)
    if ($v.Count) { $n = $v.Count; $median[$k] = ($v[[math]::Floor(($n - 1) / 2)] + $v[[math]::Floor($n / 2)]) / 2 }
}
$entry = [ordered]@{ exe = (Split-Path -Leaf $Exe); args = $ExeArgs; exeBytes = (Get-Item -LiteralPath $Exe).Length; measuredAt = (Get-Date -Format s); median = $median; runs = @($samples) }

$all = [ordered]@{}
if (Test-Path -LiteralPath $Out) { (Get-Content -LiteralPath $Out -Raw | ConvertFrom-Json).PSObject.Properties | ForEach-Object { $all[$_.Name] = $_.Value } }
$all[$Name] = $entry
$all | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Out
"$Name exe=$($entry.exeBytes) " + (($median.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ' ')
