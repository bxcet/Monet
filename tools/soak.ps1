<# Development tool: opens and closes every panel many times and reports growth. #>
param([Parameter(Mandatory)][string]$Exe, [int]$Rounds = 25)
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class Gr { [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr p, uint f); }'
Start-Process $Exe; Start-Sleep 5
function Row($label) { $p = Get-Process monet | Select-Object -First 1
  [pscustomobject]@{ At = $label; PrivateWS = [math]::Round((Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)").WorkingSetPrivate/1MB,1); Commit = [math]::Round($p.PrivateMemorySize64/1MB,1); Handles = $p.HandleCount; Threads = $p.Threads.Count; GDI = [Gr]::GetGuiResources($p.Handle,0); USER = [Gr]::GetGuiResources($p.Handle,1) } }
function Round($n) { 1..$n | ForEach-Object { foreach ($c in '--start','--volume','--calendar','--tray','--weather','--prayer','--brightness','--quick','--timer','--clipboard','--shelf','--usage','--media') { & $Exe $c; Start-Sleep -Milliseconds 90 }; & $Exe --media; Start-Sleep -Milliseconds 90 } ; Start-Sleep 5 }
Round 3; Row 'warm'
Round $Rounds; Row "+$Rounds rounds"
Round $Rounds; Row "+$(2*$Rounds) rounds"
