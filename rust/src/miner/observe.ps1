# Fixed local queries. Send only the selected metrics to the parent via stdout.
$ErrorActionPreference='Stop'
$WarningPreference='SilentlyContinue'
$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$seconds=[int]$env:X2_OBSERVE_SECONDS
$anonymous=$env:X2_OBSERVE_REDACT -eq '1'
$result=@{
  antivirus=$null; realtime=$null; age=$null
  history=$null; active=0; related=0; related_active=0
  startup=$false; services=$false; tasks=$false; cores=[Environment]::ProcessorCount
  gpu_samples=0; unavailable=0; samples=@()
}
$matched=@{}
$defender='root/Microsoft/Windows/Defender'
try {
  $status=Get-CimInstance -Namespace $defender -ClassName MSFT_MpComputerStatus -Property AntivirusEnabled,RealTimeProtectionEnabled,AntivirusSignatureAge -OperationTimeoutSec 4
  if ($status) {
    $result.antivirus=$status.AntivirusEnabled
    $result.realtime=$status.RealTimeProtectionEnabled
    $result.age=$status.AntivirusSignatureAge
  }
} catch {}
try {
  $items=@(Get-CimInstance -Namespace $defender -ClassName MSFT_MpThreat -Property IsActive,ThreatName,Resources -OperationTimeoutSec 4)
  foreach ($item in $items) {
    if ($item.IsActive) { $result.active++ }
    if ($item.ThreatName -notmatch 'CoinMiner|CryptoMiner|XMRig|MoneroMiner|BitcoinMiner') { continue }
    $result.related++
    if (!$item.IsActive) { continue }
    $result.related_active++
    foreach ($resource in $item.Resources) {
      if ($resource -match '^file:_(?<exe>[a-z]:\\[^"\r\n]+\.exe)$') {
        $matched[$Matches.exe]=$true
      }
    }
  }
  $result.history=$items.Count
} catch {
  $matched=@{}
  $result.history=$null
  $result.active=$result.related=$result.related_active=0
}
if ($seconds -eq 0) {
  [Console]::WriteLine((ConvertTo-Json -InputObject $result -Depth 6 -Compress))
  exit 0
}

# Match only unambiguous absolute local executable targets. Do not execute, resolve
# or open anything from startup entries; never emit arguments, paths or values.
$targets=@{}
try {
  foreach ($entry in @(Get-CimInstance Win32_StartupCommand -Property Command -OperationTimeoutSec 4)) {
    $line=[Environment]::ExpandEnvironmentVariables([string]$entry.Command)
    if ($line -match '^\s*(?:"(?<exe>[a-z]:\\[^"\r\n]+\.exe)"|(?<exe>[a-z]:\\[^"\s]+\.exe))(?:\s|$)') {
      $targets[$Matches.exe]=$true
    }
  }
  $result.startup=$true
} catch { $targets=@{} }
$services=@{}
try {
  foreach ($service in @(Get-CimInstance Win32_Service -Filter "StartMode='Auto'" -Property PathName -OperationTimeoutSec 4)) {
    $line=[Environment]::ExpandEnvironmentVariables([string]$service.PathName)
    if ($line -match '^\s*(?:"(?<exe>[a-z]:\\[^"\r\n]+\.exe)"|(?<exe>[a-z]:\\[^"\s]+\.exe))(?:\s|$)') {
      $services[$Matches.exe]=$true
    }
  }
  $result.services=$true
} catch { $services=@{} }
$tasks=@{}
try {
  foreach ($task in @(Get-CimInstance -Namespace root/Microsoft/Windows/TaskScheduler -ClassName MSFT_ScheduledTask -Property Actions,Triggers,Settings -OperationTimeoutSec 5)) {
    if (!$task.Settings.Enabled) {continue}
    foreach ($trigger in $task.Triggers) {
      if (!$trigger.Enabled -or $trigger.CimClass.CimClassName -notin 'MSFT_TaskLogonTrigger','MSFT_TaskBootTrigger') {continue}
      foreach ($action in $task.Actions) {
        $exe=[Environment]::ExpandEnvironmentVariables([string]$action.Execute).Trim('"')
        if ($exe -match '^[a-z]:\\[^"\r\n]+\.exe$') { $tasks[$exe]=$true }
      }
    }
  }
  $result.tasks=$true
} catch { $tasks=@{} }
try {
  $count=(Get-CimInstance Win32_ComputerSystem -Property NumberOfLogicalProcessors -OperationTimeoutSec 3).NumberOfLogicalProcessors
  if ($count -gt 0) { $result.cores=[int]$count }
} catch {}

$gpuAvailable=$true
$clock=[Diagnostics.Stopwatch]::StartNew()
$next=0
for ($index=0; $index -le 36; $index++) {
  $wait=$next-$clock.ElapsedMilliseconds
  if ($wait -gt 0) { [Threading.Thread]::Sleep([int]$wait) }
  $list=@(Get-CimInstance Win32_Process -Property ProcessId,Name,CreationDate,ExecutablePath,WorkingSetSize,KernelModeTime,UserModeTime -OperationTimeoutSec 5)
  $at=$clock.ElapsedMilliseconds
  if ($index -eq 0) {
    $end=$at+$seconds*1000
    [Console]::WriteLine('BEGIN')
  }
  $last=$index -eq 36 -or ($index -gt 0 -and $at -ge ($end-50))
  $gpu=@{}
  if ($index -gt 0 -and $gpuAvailable) {
    try {
      $engines=@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Property Name,UtilizationPercentage -OperationTimeoutSec 3)
      foreach ($engine in $engines) {
        if ($null -eq $engine.UtilizationPercentage -or $engine.Name -notmatch '^pid_(\d+)_') { continue }
        $key=[int]$Matches[1]
        $value=[double]$engine.UtilizationPercentage
        if ($value -ge 0 -and $value -le 100) {
          $gpu[$key]=[math]::Max([double]$gpu[$key],$value)
        }
      }
      if ($gpu.Count) { $result.gpu_samples++ }
    } catch { $gpuAvailable=$false; $gpu=@{} }
  }
  $visible=@{}
  if ($last) {
    try {
      foreach ($proc in [Diagnostics.Process]::GetProcesses()) {
        try { $visible[$proc.Id]=($proc.MainWindowHandle -ne [IntPtr]::Zero) } catch {} finally { $proc.Dispose() }
      }
    } catch {}
  }
  $rows=[Collections.Generic.List[object]]::new()
  foreach ($proc in $list) {
    $key=[int]$proc.ProcessId
    if ($key -eq 0 -or $key -eq $PID) { continue }
    if (!$proc.CreationDate -or $null -eq $proc.KernelModeTime -or $null -eq $proc.UserModeTime) {
      if ($last) { $result.unavailable++ }
      continue
    }
    $row=@{
      pid=$key; born=$proc.CreationDate.ToUniversalTime().ToFileTimeUtc()
      ticks=([uint64]$proc.KernelModeTime+[uint64]$proc.UserModeTime)
      gpu=$gpu[$key]
    }
    if ($last) {
      $path=[string]$proc.ExecutablePath
      $row.name=if ($anonymous) { 'sample.exe' } else { [string]$proc.Name }
      $row.ram=$proc.WorkingSetSize
      $row.service=$services.ContainsKey($path)
      $row.task=$tasks.ContainsKey($path)
      $row.visible=$visible[$key]
      $row.path_known=[bool]$path
      $row.autorun=$targets.ContainsKey($path)
      $row.flagged=$matched.ContainsKey($path)
      $row.temporary=$path -match '\\(?:Temp|Temporary Internet Files)\\'
      $row.games=$path -match '\\(?:steamapps\\common|Epic Games|XboxGames|GOG Games)\\'
    }
    $rows.Add($row)
  }
  $result.samples+=@{ ms=$at; rows=$rows.ToArray() }
  if ($last) { break }
  $next=[math]::Min([long]$end,[long]($at+5000))
}
[Console]::WriteLine((ConvertTo-Json -InputObject $result -Depth 6 -Compress))
