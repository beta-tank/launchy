$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
# Rust writes UTF-8 to pipes. Decode before Tee-Object records the unpacked CLI path.
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$name = 'Launchy-0.1.0-preview.1-windows-x64'
$stage = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP $name)
New-Item -ItemType Directory dist
Copy-Item target/release/launchy.exe, target/release/launchy-desktop.exe, LICENSE, README.md $stage
python scripts/notices.py "$stage/THIRD-PARTY.txt"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$revision = git rev-parse HEAD
if ($LASTEXITCODE -or $revision -ne $env:GITHUB_SHA) { throw "Checkout mismatch" }
$os = Get-CimInstance Win32_OperatingSystem
@("Checked out and packaged: $revision", "Event: $env:GITHUB_EVENT_NAME, PR head: $env:PR_HEAD_SHA",
  "OS: $($os.Caption) $($os.Version)", "Run: $env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID",
  'Linux L/G/V passed (see frames artifact); Windows W workspace tests and release build passed.',
  'A2: enumeration and activation only. A3 SKIP: hardware.',
  'Unchecked: interactive focus, DPI, native dialogs, GUI startup and Windows 11 appearance.') | Set-Content dist/report.txt
Get-Content tests.log | Add-Content dist/report.txt
$dumpbin = Get-ChildItem "${env:ProgramFiles}/Microsoft Visual Studio/*/*/VC/Tools/MSVC/*/bin/Hostx64/x64/dumpbin.exe" |
    Sort-Object FullName -Descending | Select-Object -First 1
if (!$dumpbin) { throw 'MSVC dumpbin unavailable' }
foreach ($file in 'launchy.exe', 'launchy-desktop.exe') {
    $imports = & $dumpbin.FullName /dependents "$stage/$file"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $imports | Add-Content dist/report.txt
    $dlls = @()
    foreach ($line in $imports) {
        if ($line -match '^\s+([\w.-]+\.dll)\s*$') {
            $dll = $Matches[1]
            $dlls += $dll
            if ($dll -notmatch '^(api|ext)-ms-' -and !(Test-Path "$env:SystemRoot/System32/$dll")) {
                throw "Inspect missing runtime dependency: $dll"
            }
        }
    }
    if (!$dlls.Count) { throw "No DLL imports parsed for $file" }
    $vc = @($dlls | Where-Object { $_ -match '^(vcruntime|msvcp|concrt|vcomp)\d+' })
    if ($vc.Count) {
        "${file}: requires Microsoft VC++ x64 runtime ($($vc -join ', '))" | Add-Content dist/report.txt
    } else {
        "${file}: no direct VC++ Redistributable imports detected" | Add-Content dist/report.txt
    }
}
Compress-Archive "$stage/*" "dist/$name.zip"
$hash = (Get-FileHash "dist/$name.zip" -Algorithm SHA256).Hash
"$hash  $name.zip" | Set-Content "dist/$name.zip.sha256" -Encoding ascii
$destination = Join-Path $env:RUNNER_TEMP 'Launchy проба'
Expand-Archive "dist/$name.zip" $destination
if ((Get-FileHash "dist/$name.zip").Hash -ne (Get-Content "dist/$name.zip.sha256").Split(' ')[0]) {
    throw 'Checksum mismatch'
}
$expected = @('launchy.exe','launchy-desktop.exe','README.md','LICENSE','THIRD-PARTY.txt')
if (Compare-Object $expected (Get-ChildItem -Name $destination)) { throw 'Unexpected package contents' }
foreach ($file in $expected) {
    if ((Get-FileHash "$stage/$file").Hash -ne (Get-FileHash "$destination/$file").Hash) {
        throw "Damaged file: $file"
    }
}
foreach ($file in 'launchy.exe', 'launchy-desktop.exe') {
    $subsystem = if ($file -eq 'launchy.exe') { 3 } else { 2 }
    $binary = [IO.File]::ReadAllBytes("$destination/$file")
    $pe = [BitConverter]::ToInt32($binary, 60)
    if ([BitConverter]::ToUInt32($binary, $pe) -ne 0x4550 -or
        [BitConverter]::ToUInt16($binary, $pe+4) -ne 0x8664 -or
        [BitConverter]::ToUInt16($binary, $pe+92) -ne $subsystem) { throw "Incorrect x64 PE: $file" }
}
python -B scripts/check_assets.py "$destination/launchy-desktop.exe" | Add-Content dist/report.txt
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$env:LAUNCHY_PACKAGED_CLI = Join-Path $destination 'launchy.exe'
$homeBefore = $env:LOCALAPPDATA
try {
    $env:LOCALAPPDATA = Join-Path $env:RUNNER_TEMP 'Launchy empty'
    $version = & $env:LAUNCHY_PACKAGED_CLI --version
    if ($LASTEXITCODE -or $version -ne 'launchy 0.1.0-preview.1') { throw 'Incorrect CLI version' }
    $helpText = & $env:LAUNCHY_PACKAGED_CLI --help
    if ($LASTEXITCODE -or !($helpText -match 'shutdown')) { throw 'Missing Shutdown help' }
    $profiles = & $env:LAUNCHY_PACKAGED_CLI list
    if ($LASTEXITCODE -or $profiles) { throw 'Expected empty profile list' }
} finally { $env:LOCALAPPDATA = $homeBefore }
cargo test --locked -p launchy-cli --test windows_e2e 2>&1 | Tee-Object -FilePath packaged.log
if ($LASTEXITCODE) { exit $LASTEXITCODE }
if ((Get-Content packaged.log) -cnotcontains "Packaged K2 passed: $env:LAUNCHY_PACKAGED_CLI") {
    throw 'Missing K2 result for unpacked CLI'
}
Get-Content packaged.log | Add-Content dist/report.txt
"Unpacked CLI smoke and K2 passed. SHA256 $hash" | Add-Content dist/report.txt
