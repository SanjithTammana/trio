# Stops only the sandbox started from this folder. Asks it to exit first, so its settings are saved.
$box = "$PSScriptRoot\..\build\sandbox"; $id = Get-Content "$box\pid.txt" -ErrorAction SilentlyContinue
if (-not $id) { return }
$q = Get-CimInstance Win32_Process -Filter "ProcessId=$id"
if (-not $q -or $q.CommandLine -notlike "*$((Resolve-Path $box).Path)*") { return }
$p = Get-Process -Id $id
if (Test-Path "$box\check\ready") { Set-Content -Encoding ascii "$box\check\0.in" 'exit' }
if (-not $p.WaitForExit(8000)) { $p.Kill(); 'sandbox had to be killed' }

# With -Air the sandbox starts its own JetBrains helper. Stop that one too, never the one your PyCharm uses.
$home2 = (Resolve-Path $box).Path + '\home\'
Get-CimInstance Win32_Process -Filter "Name='jetbrainsd.exe'" | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($home2) } | ForEach-Object { Stop-Process -Id $_.ProcessId }
