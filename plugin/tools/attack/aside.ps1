# Starts a program on a Windows desktop of its own, where it can neither be seen nor take the keyboard. Prints its process number.
param([string]$Exe, [string]$Folder, [string]$What = $Folder)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Aside {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct SI { public int cb; public string r; public string desktop; public string title; public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2; public IntPtr r3, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr p, t; public int pid, tid; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktop(string n, IntPtr d, IntPtr m, int f, uint a, IntPtr s);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcess(string a, StringBuilder c, IntPtr p, IntPtr t, bool h, int f, IntPtr e, string d, ref SI s, out PI o);
  public static int Start(string exe, string folder, string what) {
    // The desktop lives as long as a program on it does.
    if (CreateDesktop("trio-aside", IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero) == IntPtr.Zero) throw new System.ComponentModel.Win32Exception();
    var s = new SI(); s.cb = Marshal.SizeOf(typeof(SI)); s.desktop = "trio-aside"; PI o;
    if (!CreateProcess(exe, new StringBuilder("\"" + exe + "\" \"" + what + "\""), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, folder, ref s, out o)) throw new System.ComponentModel.Win32Exception();
    return o.pid;
  }
}
'@
[Aside]::Start($Exe, $Folder, $What)
