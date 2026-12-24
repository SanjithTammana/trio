# Builds the panel and opens it in a separate sandbox PyCharm.
# The sandbox has its own settings, caches, logs and plugins under build/sandbox. Your own PyCharm is not touched.
param([switch]$NoBuild, [switch]$Check, [switch]$Air, [switch]$Real, [switch]$Keep, [int]$HeapMb = 1024, [string]$Trio = 'trio', [string]$Other = '', [string]$From = '')
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$ide = ((Get-Content "$root\gradle.properties") -match '^ideHome=')[0].Substring(8)
# -Other: try the same build in another JetBrains IDE. -Trio: another folder for Trio's chats, e.g. an empty one.
if ($Other) { $ide = $Other }
# The IDE says itself which program starts it. Never guess: another launcher in bin ignores the sandbox and uses your own settings folder.
$about = Get-Content -Raw "$ide\product-info.json" | ConvertFrom-Json
$exe = Get-Item (Join-Path $ide $about.launch[0].launcherPath)
$name = $about.envVarBaseName
if (-not $name -or $exe.BaseName -notin 'pycharm64', 'idea64') { throw "Not started: $($exe.Name) is not a launcher this script knows to keep in the sandbox" }
if (-not $env:GRADLE_USER_HOME) { $env:GRADLE_USER_HOME = "$root\.gradle-home" }
if (-not $NoBuild) {
    $local = "$root\.downloads\gradle\gradle-9.9.4\bin\gradle.bat"
    $gradle = if (Test-Path $local) { $local } else { "$root\gradlew.bat" }
    $flags = @('-p', $root, 'buildPlugin', '--console=plain', '-q'); if ($Check) { $flags += '-Pcheck' }
    & $gradle @flags
    if ($LASTEXITCODE) { throw "Build failed" }
}
$box = "$root\build\sandbox"
$slash = $box.Replace('\', '/')
New-Item -ItemType Directory -Force "$box\config", "$box\system", "$box\log", "$box\plugins", "$box\demo\src" | Out-Null
# -Keep starts the same build again, to see what survives a restart.
if (-not $Keep) {
if (Test-Path "$box\plugins\trio-panel") { Remove-Item -Recurse -Force "$box\plugins\trio-panel" }
Expand-Archive -Force (Get-ChildItem "$root\build\distributions\*.zip" | Sort-Object LastWriteTime | Select-Object -Last 1).FullName "$box\plugins"
}
if (-not (Test-Path "$box\demo\src\args.py")) { Set-Content -Encoding ascii "$box\demo\src\args.py" "# Pretend project for the Trio panel`nquiet = False`n" }
# Off unless asked for: Air, remote access and tools the panel does not need.
$off = @(Get-Content "$root\sandbox-off.txt" -ErrorAction SilentlyContinue)
# With Air on, everything Air may need is on too, and the sandbox gets its own home folder so your Air settings and chats stay out of reach.
if ($Air) { $off = @() }
# The sandbox never looks for or downloads updates.
New-Item -ItemType Directory -Force "$box\config\options" | Out-Null
$no = 'CHECK_NEEDED', 'PLUGINS_CHECK_NEEDED', 'THIRD_PARTY_PLUGINS_ALLOWED', 'PLUGINS_AUTO_UPDATE_ENABLED_LOCALLY_IN_MONOLITH' | ForEach-Object { "<option name=`"$_`" value=`"false`" />" }
# -From: an address with updatePlugins.xml, to see the plugin update itself.
if ($From) { $no = "<option name=`"CHECK_NEEDED`" value=`"false`" /><option name=`"PLUGINS_CHECK_NEEDED`" value=`"true`" /><pluginHosts><item value=`"$From`" /></pluginHosts>" }
[IO.File]::WriteAllText("$box\config\options\updates.xml", "<application><component name=`"UpdatesConfigurable`">$no</component></application>")
[IO.File]::WriteAllLines("$box\config\disabled_plugins.txt", [string[]]$off)
[IO.File]::WriteAllLines("$box\idea.properties", [string[]]@(
    "idea.config.path=$slash/config", "idea.system.path=$slash/system", "idea.log.path=$slash/log", "idea.plugins.path=$slash/plugins"))
$vm = Get-Content "$($exe.FullName).vmoptions" | Where-Object { $_ -notmatch '^-Xm[sx]' }
$vm += "-Xmx${HeapMb}m", '-Didea.trust.all.projects=true', '-Djb.consents.confirmation.enabled=false', '-Djb.privacy.policy.text=<!--999.999-->',
    '-Dide.show.tips.on.startup.default.value=false', '-Dintellij.startup.wizard=false', '-Didea.initially.ask.config=never', '-Dide.no.platform.update=true'
# Pretend agents unless asked for. With -Real the chats are in the sandbox's own Trio folder, and the service starts here, outside the sandbox's home, so your agents find their sign-ins.
if ($Real) {
    $env:TRIO_HOME = "$box\$Trio"
    # Started from a copy, as the plugin does: Windows keeps a running program's file.
    $kind = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'windows-aarch64' } else { 'windows-x86_64' }
    $from = "$box\plugins\trio-panel\bin\$kind\trio.exe"; $to = "$box\$Trio\start\$((Get-FileHash $from).Hash.Substring(0, 12))"
    if (-not (Test-Path "$to\trio.exe")) { New-Item -ItemType Directory -Force $to | Out-Null; Copy-Item $from "$to\trio.exe" }
    & "$to\trio.exe" team ensure | Out-Null
    if ($LASTEXITCODE) { throw "Trio's service did not start" }
} else { $vm += '-Dtrio.pretend=true' }
if ($Check) { New-Item -ItemType Directory -Force "$box\check" | Out-Null; Get-ChildItem "$box\check" -File | Remove-Item; $vm += "-Dtrio.check=$slash/check" }
[IO.File]::WriteAllLines("$box\sandbox.vmoptions", [string[]]$vm)
if ($Air) {
    $mine = "$box\home"; New-Item -ItemType Directory -Force "$mine\AppData\Roaming", "$mine\AppData\Local\Temp" | Out-Null
    $env:USERPROFILE = $mine; $env:HOME = $mine; $env:APPDATA = "$mine\AppData\Roaming"; $env:LOCALAPPDATA = "$mine\AppData\Local"; $env:TEMP = "$mine\AppData\Local\Temp"; $env:TMP = $env:TEMP
    $vm += "-Duser.home=$($mine.Replace('\', '/'))"; [IO.File]::WriteAllLines("$box\sandbox.vmoptions", [string[]]$vm)
}
Set-Item "env:${name}_PROPERTIES" "$box\idea.properties"
Set-Item "env:${name}_VM_OPTIONS" "$box\sandbox.vmoptions"
if ((Get-Item "env:${name}_PROPERTIES").Value -ne "$box\idea.properties" -or -not (Select-String -Quiet -SimpleMatch "idea.system.path=$slash/system" "$box\idea.properties")) { throw 'Not started: the sandbox settings are not in place' }
$p = Start-Process -PassThru $exe.FullName -ArgumentList "`"$box\demo`""
Set-Content "$box\pid.txt" $p.Id
"Sandbox $($exe.BaseName) started, process $($p.Id)"
