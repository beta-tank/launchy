$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
# Rust writes UTF-8 to pipes. Decode before Tee-Object records the unpacked CLI path.
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$archives = @(Get-ChildItem dist -File -Filter '*.zip')
if ($archives.Count -ne 1 -or $archives[0].BaseName -cnotmatch '^Launchy-(.+)-windows-x64$') {
    throw 'Expected one Launchy x64 archive'
}
$name = $archives[0].BaseName
$expectedVersion = $Matches[1]
$revision = git rev-parse HEAD
if ($LASTEXITCODE -or $revision -ne $env:GITHUB_SHA) { throw "Checkout mismatch" }
$hash = (Get-FileHash "dist/$name.zip" -Algorithm SHA256).Hash
if ((Get-Content -Raw "dist/$name.zip.sha256").TrimEnd() -cne "$hash  $name.zip") {
    throw 'Checksum mismatch'
}
$destination = Join-Path $env:RUNNER_TEMP 'Launchy проба'
Expand-Archive "dist/$name.zip" $destination
$expected = @('launchy.exe','launchy-desktop.exe','README.md','LICENSE','THIRD-PARTY.txt')
if (Compare-Object $expected (Get-ChildItem -Force -Name $destination)) { throw 'Unexpected package contents' }
$os = Get-CimInstance Win32_OperatingSystem
@("Checked out and packaged: $revision", "Event: $env:GITHUB_EVENT_NAME, PR head: $env:PR_HEAD_SHA",
  "OS: $($os.Caption) $($os.Version)", "Run: $env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID",
  'Linux MSVC cross-build: x64 PE, GUI manifest, embedded icons and D3D11 shaders checked in ZIP.',
  'A2: enumeration and activation only. A3 SKIP: hardware.',
  'Unchecked: interactive focus, DPI, native dialogs, GUI startup and Windows 11 appearance.') | Set-Content dist/report.txt
Get-Content tests.log | Add-Content dist/report.txt
$dumpbin = Get-ChildItem "${env:ProgramFiles}/Microsoft Visual Studio/*/*/VC/Tools/MSVC/*/bin/Hostx64/x64/dumpbin.exe" |
    Sort-Object FullName -Descending | Select-Object -First 1
if (!$dumpbin) { throw 'MSVC dumpbin unavailable' }
foreach ($file in 'launchy.exe', 'launchy-desktop.exe') {
    # Keep the Unicode directory out of dumpbin's command line.
    Push-Location -LiteralPath $destination
    try {
        $imports = & $dumpbin.FullName /dependents $file
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
    } finally { Pop-Location }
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
$env:LAUNCHY_PACKAGED_CLI = Join-Path $destination 'launchy.exe'
$homeBefore = $env:LOCALAPPDATA
try {
    $env:LOCALAPPDATA = Join-Path $env:RUNNER_TEMP 'Launchy empty'
    $version = & $env:LAUNCHY_PACKAGED_CLI --version
    if ($LASTEXITCODE -or $version -cne "launchy $expectedVersion") { throw 'Incorrect CLI version' }
    $helpText = & $env:LAUNCHY_PACKAGED_CLI --help
    if ($LASTEXITCODE -or !($helpText -match 'shutdown')) { throw 'Missing Shutdown help' }
    $profiles = & $env:LAUNCHY_PACKAGED_CLI list
    if ($LASTEXITCODE -or $profiles) { throw 'Expected empty profile list' }
} finally { $env:LOCALAPPDATA = $homeBefore }
& ./target/windows-tests/windows_e2e.exe 2>&1 | Tee-Object -FilePath packaged.log
if ($LASTEXITCODE) { exit $LASTEXITCODE }
if ((Get-Content packaged.log) -cnotcontains "Packaged K2 passed: $env:LAUNCHY_PACKAGED_CLI") {
    throw 'Missing K2 result for unpacked CLI'
}
Get-Content packaged.log | Add-Content dist/report.txt
"Unpacked CLI smoke and K2 passed. SHA256 $hash" | Add-Content dist/report.txt
