use super::{Context, ResultOf, files};
use std::{
    ffi::OsString,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

// Arguments are carried as data in the child environment, never interpolated into script text.
// Keep a single non-shareable-for-write handle through digest verification and extraction.
const EXTRACT: &str = r#"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression
$stream=[IO.File]::Open($env:X2_ARCHIVE,'Open','Read','Read')
try {
  $sha=[Security.Cryptography.SHA256]::Create()
  try { $actual=[BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','') } finally { $sha.Dispose() }
  if($actual -ne $env:X2_DIGEST){throw 'Checksum'}
  $stream.Position=0
  $zip=[IO.Compression.ZipArchive]::new($stream,[IO.Compression.ZipArchiveMode]::Read)
  try {
    if($zip.Entries.Count -gt 10000){throw 'Entries'}
    $total=0L
    $root=[IO.Path]::GetFullPath($env:X2_DEST)+'\'
    $seen=@{}
    foreach ($entry in $zip.Entries){
      $name=$entry.FullName.Replace('\','/')
      if($name -notmatch '^(x2zapret-rust\.exe|[^/]+\.(txt|md)|(?:vendor|resources|licenses|docs)/.*)$'){throw 'Unexpected entry'}
      $parts=$name.TrimEnd('/').Split('/')
      foreach($p in $parts){
        if(!$p -or $p -match '[. ]$|[\x00-\x1f<>:\x22|?*]|^(CON|PRN|AUX|NUL|COM\d|LPT\d)(\.|$)'){throw 'Invalid entry'}
      }
      $path=[IO.Path]::GetFullPath([IO.Path]::Combine($root,$name))
      if(!$path.StartsWith($root,[StringComparison]::OrdinalIgnoreCase) -or $seen.ContainsKey($path)){throw 'Invalid path'}
      $seen[$path]=$true
      if($name.EndsWith('/')){continue}
      $total+=$entry.Length
      if($entry.Length -gt 536870912 -or $total -gt 1073741824){throw 'Size'}
      $parent=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
      while($parent -and $parent.FullName.Length -ge ($root.Length - 1)){
        if($parent.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Link'}
        $parent=$parent.Parent
      }
      $src=$entry.Open()
      try{
        $dst=[IO.File]::Open($path,'CreateNew','Write','None')
        try{
          $buffer=New-Object byte[] 65536
          while(($n=$src.Read($buffer,0,$buffer.Length)) -gt 0){
            if($dst.Length+$n -gt $entry.Length){throw 'Overflow'}
            $dst.Write($buffer,0,$n)
          }
          if($dst.Length -ne $entry.Length){throw 'Incomplete'}
        } finally {$dst.Dispose()}
      }finally{$src.Dispose()}
    }
  }finally{$zip.Dispose()}
}finally{$stream.Dispose()}
"#;

pub fn extract(ctx: &Context, archive: &Path, digest: &str, target: &Path) -> ResultOf<()> {
    let mut system = [0u16; 32768];
    // SAFETY: the length passed to GetSystemDirectoryW is measured in UTF-16 code units.
    let len = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if len == 0 || len >= system.len() {
        return Err("Не найдена системная папка Windows.".into());
    }
    let powershell = PathBuf::from(OsString::from_wide(&system[..len]))
        .join("WindowsPowerShell/v1.0/powershell.exe");
    files::check(archive)?;
    files::check(target)?;
    let mut child = Command::new(powershell)
        .creation_flags(0x08000000)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            EXTRACT,
        ])
        .env("X2_ARCHIVE", archive)
        .env("X2_DIGEST", digest)
        .env("X2_DEST", target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(files::error)?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(files::error)? {
            if status.success() {
                break;
            }
            return Err("Не удалось безопасно распаковать архив. Проверьте содержимое выпуска и доступ к PowerShell.".into());
        }
        if ctx.cancelled() || start.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Распаковка остановлена.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    for name in [
        "x2zapret-rust.exe",
        "resources/catalogs/strategies.json",
        "vendor/zapret/bin",
    ] {
        let path = target.join(name);
        files::check(&path)?;
        if !path.exists() {
            return Err(format!("В архиве отсутствует {name}."));
        }
    }
    Ok(())
}
