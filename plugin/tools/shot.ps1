# Captures one window by process id, without bringing it to the front.
param([int]$ProcessId, [string]$Out)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W { [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
public delegate bool E(IntPtr h, IntPtr l);
[DllImport("user32.dll")] public static extern bool EnumWindows(E f, IntPtr l);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
public static IntPtr Largest(uint pid) { IntPtr best = IntPtr.Zero; long area = 0; EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); R r;
 if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r)) { long a = (long)(r.Rt - r.L) * (r.B - r.T); if (a > area) { area = a; best = h; } } return true; }, IntPtr.Zero); return best; }
public struct R { public int L, T, Rt, B; } }
"@
[void][W]::SetProcessDPIAware()
$h = [W]::Largest($ProcessId)
$r = New-Object W+R; [void][W]::GetWindowRect($h, [ref]$r)
$b = New-Object Drawing.Bitmap ($r.Rt - $r.L), ($r.B - $r.T)
$g = [Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc()
[void][W]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $b.Save($Out); "$($b.Width)x$($b.Height)"
