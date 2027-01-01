# Fixed local queries only. No path, command line, event message or serial leaves this process.
$WarningPreference='SilentlyContinue'
$mode=$env:X2_ACTION
$snapshot=@{ when=(Get-Date).ToString('yyyy-MM-dd HH:mm:ss'); disks=@(); boots=@(); delays=@() }
if ($mode -ne 'boot') {
  try {
    $physical=@(Get-PhysicalDisk | Select-Object -First 64)
    foreach ($disk in $physical) {
      $row=@{ number=[string]$disk.DeviceId; state=[string]$disk.HealthStatus; media=[string]$disk.MediaType }
      # Disk number can be recycled. Never base long-term matching on it.
      $identity=([string]$disk.UniqueId).Trim()
      if ($identity -match '^(0+|F+|unknown|none|n/a|default|string|)$') {
        $identity=([string]$disk.SerialNumber).Trim()
      }
      if ($identity.Length -ge 5 -and $identity -notmatch '^(0+|F+|unknown|none|n/a|default|string|)$') {
        $hash=[Security.Cryptography.SHA256]::Create()
        try {
          $bytes=[Text.Encoding]::UTF8.GetBytes("$identity|$($disk.Size)")
          $row.key=[BitConverter]::ToString($hash.ComputeHash($bytes)).Replace('-','')
        } finally { $hash.Dispose() }
      }
      try {
        $m=Get-StorageReliabilityCounter -PhysicalDisk $disk
        $row.wear=$m.Wear
        $row.hours=$m.PowerOnHours
        $row.temp=$m.Temperature
        $row.read=$m.ReadErrorsUncorrected
        $row.write=$m.WriteErrorsUncorrected
      } catch {}
      $snapshot.disks+=$row
    }
  } catch {}
}
if ($mode -ne 'storage') {
  try { $snapshot.startup=@(Get-CimInstance Win32_StartupCommand -Property Name -OperationTimeoutSec 4).Count } catch {}
  $log='Microsoft-Windows-Diagnostics-Performance/Operational'
  foreach ($kind in 'boots','delays') {
    $ids=if ($kind -eq 'boots') {100} else {101,102,103}
    try {
      $events=Get-WinEvent -FilterHashtable @{LogName=$log; Id=$ids; StartTime=(Get-Date).AddDays(-30)} -MaxEvents 12
      foreach ($event in $events) {
        try {
          $fields=@{}
          foreach ($item in ([xml]$event.ToXml()).Event.EventData.Data) {
            $fields[$item.GetAttribute('Name')]=$item.InnerText
          }
          $at=$event.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss')
          if ($kind -eq 'boots' -and [long]$fields.BootTime -gt 0) {
            $snapshot.boots+=@{ when=$at; total=[long]$fields.BootTime; main=[long]$fields.MainPathBootTime; post=[long]$fields.BootPostBootTime }
          } elseif ($kind -eq 'delays' -and [long]$fields.DegradationTime -gt 0) {
            $name=[IO.Path]::GetFileName([string]$fields.Name)
            if ($name -notmatch '^[\p{L}\p{N}._() +\-]{1,72}$') {$name=''}
            $snapshot.delays+=@{ when=$at; kind=$event.Id; name=$name; ms=[long]$fields.DegradationTime }
          }
        } catch {}
      }
    } catch {}
  }
}
if ($mode -eq 'overview') {
  try {
    $os=Get-CimInstance Win32_OperatingSystem -Property TotalVisibleMemorySize,FreePhysicalMemory -OperationTimeoutSec 4
    if ($os.TotalVisibleMemorySize -and $null -ne $os.FreePhysicalMemory) {
      $snapshot.used=[int](100-100*$os.FreePhysicalMemory/$os.TotalVisibleMemorySize)
    }
  } catch {}
  try {
    $volumes=@(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' -Property Size,FreeSpace -OperationTimeoutSec 4)
    $known=@($volumes | Where-Object { $_.Size -gt 0 -and $null -ne $_.FreeSpace })
    $snapshot.unknown_volumes=$volumes.Count - $known.Count
    if ($known.Count) {
      $snapshot.low=@($known | Where-Object { $_.FreeSpace -lt 0.1*$_.Size }).Count
    }
  } catch {}
  try {
    $snapshot.devices=@(Get-CimInstance Win32_PnPEntity -Filter 'ConfigManagerErrorCode <> 0' -Property DeviceID -OperationTimeoutSec 4).Count
  } catch {}
}
[Console]::WriteLine((ConvertTo-Json -InputObject $snapshot -Depth 5 -Compress))
