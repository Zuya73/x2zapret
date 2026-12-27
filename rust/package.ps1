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
Copy-Item rust/target/release/x2zapret-rust.exe,LICENSE.txt,rust/README.md,docs/THIRD-PARTY-NOTICES.txt $dir
Copy-Item resources,vendor $dir -Recurse
Copy-Item src/Zapret.Desktop/Assets/x2air*.png "$dir/resources"
$zip = "$out/x2zapret-rust-$v-win-x64.zip"
[System.IO.Compression.ZipFile]::CreateFromDirectory($dir, $zip)
Expand-Archive $zip $stage
$exe = Join-Path $stage 'x2zapret-rust.exe'
$p = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList @('--smoke', "`"$check`"", "`"$zip`"") -PassThru
if (!$p.WaitForExit(180000)) { $p.Kill(); throw 'Desktop smoke timeout' }
if (Test-Path "$stage/smoke-error.txt") { Get-Content "$stage/smoke-error.txt" }
if ($p.ExitCode -ne 0) { throw "Desktop error $($p.ExitCode)" }
$report = Get-Content "$check/smoke.json" -Raw | ConvertFrom-Json
if ($report.frames -ne 82 -or $report.version -ne $v) { throw 'Incomplete smoke run' }
Get-Content "$check/smoke.json"
Copy-Item "$check/smoke.json" $out
Add-Type -AssemblyName System.Drawing
foreach ($image in Get-ChildItem "$check/*.bmp") {
    $bmp = [System.Drawing.Bitmap]::new($image.FullName)
    try { $bmp.Save("$out/$($image.BaseName).png", [System.Drawing.Imaging.ImageFormat]::Png) }
    finally { $bmp.Dispose() }
}
Get-FileHash $zip
