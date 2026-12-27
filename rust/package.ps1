$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$v = (Get-Content rust/Cargo.toml | Select-String '^version = "([0-9.]+)"$').Matches.Groups[1].Value
if (!$v) { throw 'Missing version' }
$dir = Join-Path (Get-Location) 'artifacts/rust'
$out = Join-Path (Get-Location) 'artifacts/publish'
$stage = Join-Path (Get-Location) 'artifacts/extracted'
$check = Join-Path (Get-Location) 'artifacts/smoke'
foreach ($path in @($dir, $out, $stage, $check)) {
    if (Test-Path $path) { throw "Use a clean output directory: $path" }
    New-Item -ItemType Directory -Path $path | Out-Null
}
Set-Content artifacts/version.txt $v -NoNewline
Copy-Item rust/target/x86_64-pc-windows-msvc/release/x2zapret-rust.exe,LICENSE.txt,rust/README.md,docs/THIRD-PARTY-NOTICES.txt $dir
Copy-Item rust/parity-*.md $dir
Copy-Item resources,vendor $dir -Recurse
$zip = "$out/x2zapret-rust-$v-win-x64.zip"
[System.IO.Compression.ZipFile]::CreateFromDirectory($dir, $zip)
Expand-Archive $zip $stage
python tools/verify_package.py $stage
if ($LASTEXITCODE -ne 0) { throw 'Invalid Rust runtime package' }
foreach ($asset in 'app.ico', 'x2air.png', 'x2air-ink.png') {
    $relative = "resources/branding/$asset"
    $expected = (Get-FileHash -LiteralPath $relative -Algorithm SHA256).Hash
    $actual = (Get-FileHash -LiteralPath (Join-Path $stage $relative) -Algorithm SHA256).Hash
    if ($expected -ne $actual) { throw "Packaged branding mismatch: $relative" }
}
$exe = Join-Path $stage 'x2zapret-rust.exe'
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$tools = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe'
$dumpbin = $tools | Select-Object -First 1
if (!$dumpbin) { throw 'MSVC dumpbin not found' }
$deps = & $dumpbin /nologo /dependents $exe
if ($LASTEXITCODE) { throw 'Cannot inspect packaged Windows client' }
$deps | Write-Output
if ($deps -match '^\s*(vcruntime.*|msvcp[0-9].*|mscoree|hostfxr|coreclr)\.dll\s*$') {
    throw 'Unexpected runtime dependency in Windows executable'
}
$p = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList @('--smoke', "`"$check`"", "`"$zip`"") -PassThru
if (!$p.WaitForExit(300000)) { $p.Kill(); throw 'Desktop smoke timeout' }
if (Test-Path "$stage/smoke-error.txt") { Get-Content "$stage/smoke-error.txt" }
if ($p.ExitCode -ne 0) { throw "Desktop error $($p.ExitCode)" }
$report = Get-Content "$check/smoke.json" -Raw | ConvertFrom-Json
if ($report.navigation.menuItems -ne 45 -or $report.navigation.quickReturns -ne 45 -or !$report.navigation.retained -or $report.navigation.gridPages -lt 8) { throw 'Incomplete quick-access and grid checks' }
if ($report.navigation.tools -ne 45 -or $report.navigation.categoryReturns -ne 45 -or !$report.navigation.history -or !$report.navigation.recent -or !$report.navigation.adjacent -or !$report.navigation.emptySearch -or !$report.navigation.keyboard -or !$report.navigation.reset) { throw 'Incomplete tool navigation checks' }
if ($report.offlineProfiles -ne 48 -or $report.frames -ne 96 -or $report.stress.layouts -ne 384 -or $report.stress.busyLayouts -ne 448 -or $report.diagnostics.combinations.Count -ne 12 -or $report.diagnostics.cpuPlans.Count -ne 5 -or $report.diagnostics.ramPlans.Count -ne 4 -or !$report.diagnostics.config -or $report.diagnostics.memoryProfiles.Count -ne 3 -or !$report.diagnostics.health -or !$report.diagnostics.timeline -or !$report.diagnostics.gpu -or !$report.diagnostics.observation -or $report.stress.reportLayouts -lt 250 -or $report.stress.morePages -lt 45 -or $report.stress.frames -lt 400 -or $report.commands.routed -lt 100 -or $report.version -ne $v) { throw 'Incomplete smoke run' }
Get-Content "$check/smoke.json"
Copy-Item "$check/smoke.json" $out
Add-Type -AssemblyName System.Drawing
foreach ($image in Get-ChildItem "$check/*.bmp") {
    $bmp = [System.Drawing.Bitmap]::new($image.FullName)
    try { $bmp.Save("$out/$($image.BaseName).png", [System.Drawing.Imaging.ImageFormat]::Png) }
    finally { $bmp.Dispose() }
}
Get-FileHash $zip
