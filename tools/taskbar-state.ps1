<# Development tool: prints the state of the Windows taskbar. #>
Add-Type -TypeDefinition @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class Tb {
  [StructLayout(LayoutKind.Sequential)] public struct ABD { public int cb; public IntPtr h; public uint m, e; public int l,t,r,b; public IntPtr p; }
  [DllImport("shell32.dll")] public static extern IntPtr SHAppBarMessage(uint m, ref ABD d);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e);
  public static string State() { var d=new ABD(); d.cb=Marshal.SizeOf(d); var t=FindWindowW("Shell_TrayWnd",null); return "autohide-flags="+SHAppBarMessage(4,ref d)+" visible="+IsWindowVisible(t); }
  public static string Front() { var s=new StringBuilder(200); GetClassNameW(GetForegroundWindow(),s,200); return s.ToString(); }
}
"@
"$([Tb]::State()) front=$([Tb]::Front())"
