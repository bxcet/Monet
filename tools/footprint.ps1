<#
Development tool: idle footprint of a running or freshly started Monet, as a table row.
  footprint.ps1 -Exe path [-Label text] [-Settle seconds] [-Sample seconds]
Working-set values are the private working set. GPU values come from the per-process counters. CPU is in millions of cycles
per second, because CPU time has steps of 15.6 ms; one core of the development machine has about 3700.
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Label = 'monet', [int]$Settle = 12, [int]$Sample = 15, [switch]$Attach)
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class Cy { [DllImport("kernel32.dll")] static extern bool QueryProcessCycleTime(IntPtr h, out ulong c); public static ulong Of(IntPtr h) { ulong c; QueryProcessCycleTime(h, out c); return c; } }'
if (-not $Attach) { Start-Process $Exe; Start-Sleep $Settle }
$p = Get-Process monet | Select-Object -First 1; $w = Get-Process monet-recovery -ErrorAction SilentlyContinue | Select-Object -First 1
$cycles = [Cy]::Of($p.Handle); Start-Sleep $Sample; $cycles = ([Cy]::Of($p.Handle) - $cycles) / 1e6 / $Sample; $p.Refresh()
function PrivateWS($id) { [math]::Round((Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$id").WorkingSetPrivate / 1MB, 1) }
function Gpu($kind) { $v = (Get-Counter "\GPU Process Memory(pid_$($p.Id)_*)\$kind" -ErrorAction SilentlyContinue).CounterSamples | Measure-Object CookedValue -Sum; [math]::Round($v.Sum / 1MB, 1) }
[pscustomobject]@{ Label = $Label; PrivateWS = PrivateWS $p.Id; WS = [math]::Round($p.WorkingSet64 / 1MB, 1); Commit = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
  GpuDedicated = Gpu 'Dedicated Usage'; GpuShared = Gpu 'Shared Usage'; Threads = $p.Threads.Count; Handles = $p.HandleCount
  MCyclesPerSecond = [math]::Round($cycles, 2); WatchdogPrivateWS = if ($w) { PrivateWS $w.Id } }
