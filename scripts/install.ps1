# Install Trio on Windows (x64 or ARM64), no administrator rights:
#   irm https://raw.githubusercontent.com/SanjithTammana/trio/main/scripts/install.ps1 | iex
# Downloads the release archive for this machine, checks it against the release's SHA256SUMS.txt,
# runs `trio setup` (to %USERPROFILE%\.trio\bin, added to your user PATH), then `trio doctor`.
#
# Optional environment: TRIO_VERSION (a tag such as v0.3.0; default the latest release),
# TRIO_DOWNLOAD_BASE (where the archives are; default that release on GitHub),
# TRIO_BIN_DIR (install folder), TRIO_NO_PATH=1 (leave PATH alone).
# Everything runs in its own scope: `irm | iex` leaves your session's variables and preferences as they were.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # Windows PowerShell 5.1 downloads far slower with a progress bar
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'SanjithTammana/trio'
    # The OS's architecture, not this PowerShell's: x64 PowerShell under emulation on ARM64 reports AMD64.
    $os = try { [string][System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture } catch { '' }
    $arm = $os -eq 'Arm64' -or $env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64'
    # Windows PowerShell 5.1 under x64 emulation can report X64 everywhere above; the CPU does not (12 = ARM64).
    if (-not $arm) { $arm = @(Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Where-Object { $_.Architecture -eq 12 }).Count -gt 0 }
    $target = if ($arm) { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
    $version = $env:TRIO_VERSION
    if (-not $version) {
        try { $version = (Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -UseBasicParsing).tag_name }
        catch { throw "could not ask GitHub for the latest release ($($_.Exception.Message)); set TRIO_VERSION to a tag from https://github.com/$repo/releases and run again" }
    }
    $base = if ($env:TRIO_DOWNLOAD_BASE) { $env:TRIO_DOWNLOAD_BASE.TrimEnd('/') } else { "https://github.com/$repo/releases/download/$version" }
    $name = "trio-$version-$target"

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("trio-install-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Write-Host "Downloading $name.zip from $base"
        try { Invoke-WebRequest "$base/$name.zip" -OutFile "$tmp\$name.zip" -UseBasicParsing }
        catch { throw "could not download $name.zip ($($_.Exception.Message)); check https://github.com/$repo/releases that $version has it" }
        Invoke-WebRequest "$base/SHA256SUMS.txt" -OutFile "$tmp\SHA256SUMS.txt" -UseBasicParsing
        $want = @(Get-Content "$tmp\SHA256SUMS.txt" | Where-Object { ($_ -split '\s+\*?')[1] -eq "$name.zip" } | ForEach-Object { ($_ -split '\s+')[0].ToLower() } | Select-Object -Unique)
        if ($want.Count -ne 1) { throw "SHA256SUMS.txt lists $name.zip $($want.Count) different ways" }
        $want = $want[0]
        $got = (Get-FileHash "$tmp\$name.zip" -Algorithm SHA256).Hash
        if ($got -ne $want) { throw "checksum mismatch for $name.zip: expected $want, got $got" }
        Write-Host "Checksum ok"
        Expand-Archive "$tmp\$name.zip" -DestinationPath $tmp
        $setup = @('setup')
        if ($env:TRIO_BIN_DIR) { $setup += @('--bin-dir', $env:TRIO_BIN_DIR) }
        if ($env:TRIO_NO_PATH) { $setup += '--no-path' }
        & "$tmp\$name\trio.exe" @setup
        if ($LASTEXITCODE) { throw "trio setup exited $LASTEXITCODE" }
        Write-Host ""
        & "$tmp\$name\trio.exe" doctor
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
}
