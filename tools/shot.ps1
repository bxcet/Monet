<#
Development tool: saves a picture of Monet's own windows, or sends them input, without touching the
mouse or any other window.
  shot.ps1 -Class MonetTaskbar -Out bar.png [-Click x,y] [-Right] [-Wheel n] [-Type text] [-Wait ms]
Click positions are client pixels.
#>
param([string]$Class, [string]$Out, [int[]]$Click, [switch]$Right, [int]$Wheel = 0, [string]$Type, [int[]]$Keys, [int[]]$DragTo, [int]$Wait = 700)
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class Shot {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
}
"@
[void][Shot]::SetProcessDpiAwarenessContext([IntPtr]-4)
$h = [Shot]::FindWindowW($Class, [NullString]::Value)
if ($h -eq [IntPtr]::Zero) { Write-Output "no window of class $Class"; exit 1 }
function P($x, $y) { [IntPtr](($y -shl 16) -bor ($x -band 0xffff)) }
$r = New-Object Shot+R; [void][Shot]::GetWindowRect($h, [ref]$r)
if ($Click) {
  $l = P $Click[0] $Click[1]
  $down, $up = if ($Right) { 0x204, 0x205 } else { 0x201, 0x202 }
  if ($Wheel) { [void][Shot]::PostMessageW($h, 0x20A, [IntPtr]($Wheel * 120 -shl 16), (P ($r.L + $Click[0]) ($r.T + $Click[1]))) }
  else {
    [void][Shot]::PostMessageW($h, $down, [IntPtr]1, $l)
    if ($DragTo) {
      1..12 | ForEach-Object { Start-Sleep -Milliseconds 25; [void][Shot]::PostMessageW($h, 0x200, [IntPtr]1, (P ($Click[0] + ($DragTo[0]-$Click[0])*$_/12) ($Click[1] + ($DragTo[1]-$Click[1])*$_/12))) }
      Start-Sleep -Milliseconds 50; $l = P $DragTo[0] $DragTo[1]
    } else { Start-Sleep -Milliseconds 40 }
    [void][Shot]::PostMessageW($h, $up, [IntPtr]::Zero, $l)
  }
}
if ($Type) { foreach ($c in $Type.ToCharArray()) { [void][Shot]::PostMessageW($h, 0x102, [IntPtr][int]$c, [IntPtr]::Zero); Start-Sleep -Milliseconds 15 } }
foreach ($k in $Keys) { [void][Shot]::PostMessageW($h, 0x100, [IntPtr]$k, [IntPtr]::Zero); Start-Sleep -Milliseconds 40 }
if ($Out) { Start-Sleep -Milliseconds $Wait; $b = [Drawing.Bitmap]::new($r.Rt - $r.L, $r.B - $r.T); $g = [Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc(); $ok = [Shot]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $b.Save($Out); $g.Dispose(); $b.Dispose(); Write-Output "$Class $($r.Rt-$r.L)x$($r.B-$r.T) at $($r.L),$($r.T) saved=$ok" }
