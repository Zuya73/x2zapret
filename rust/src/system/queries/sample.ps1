$frames=[Collections.Generic.List[object]]::new()
function Metric($name,$value,$unit) {
  if ($null -ne $value) {
    $frames.Add([pscustomobject]@{name=$name; value=[double]$value; unit=$unit; time=$at})
  }
}
$units = @{Temperature='°C';Load='%';Power='Вт';Fan='об/мин';Clock='МГц';Voltage='В';Current='А';Frequency='Гц';Control='%';Level='%';Flow='л/ч'}
for ($index=0; $index -lt [int]$env:X2_INPUT; $index++) {
  if($index){Start-Sleep -Seconds 2}
  # Retry unavailable providers periodically without slowing down every sample.
  if ($index % 3 -eq 0) {
    $sources=@('LibreHardwareMonitor','OpenHardwareMonitor')
    $gpuAvailable=$true
    $ioAvailable=$true
  }
  $at=(Get-Date).ToString('yyyy-MM-dd HH:mm:ss')
  $cpu=Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -OperationTimeoutSec 4 -ErrorAction SilentlyContinue
  Metric 'Загрузка CPU' $cpu.PercentProcessorTime '%'
  $os=Get-CimInstance Win32_OperatingSystem -OperationTimeoutSec 4 -ErrorAction SilentlyContinue
  if ($os.TotalVisibleMemorySize -gt 0 -and $null -ne $os.FreePhysicalMemory){ Metric 'Занято памяти' (100-100*$os.FreePhysicalMemory/$os.TotalVisibleMemorySize) '%' }
  foreach($b in Get-CimInstance Win32_Battery -OperationTimeoutSec 4 -ErrorAction SilentlyContinue){Metric "Батарея $($b.Name)" $b.EstimatedChargeRemaining '%'}
  foreach($z in Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature -OperationTimeoutSec 4 -ErrorAction SilentlyContinue) {
    $t=($z.CurrentTemperature/10)-273.15
    if($t -gt -30 -and $t -lt 150){Metric "ACPI · $($z.InstanceName)" $t '°C'}
  }
  if($ioAvailable) {
    $io=Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk -Filter "Name='_Total'" -OperationTimeoutSec 4 -ErrorAction SilentlyContinue
    if(!$io){$ioAvailable=$false}
    if($null -ne $io.DiskReadBytesPersec){Metric 'Диски · чтение' ($io.DiskReadBytesPersec/1MB) 'МиБ/с'}
    if($null -ne $io.DiskWriteBytesPersec){Metric 'Диски · запись' ($io.DiskWriteBytesPersec/1MB) 'МиБ/с'}
  }
  if($gpuAvailable) {
    # Sum per-process contributions to each engine. Combining all engines would overstate use.
    $engines=@{}
    $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Property Name,UtilizationPercentage -OperationTimeoutSec 4 -ErrorAction SilentlyContinue
    if(!$gpu){$gpuAvailable=$false}
    foreach($part in $gpu) {
      if($null -eq $part.UtilizationPercentage -or !$part.Name){continue}
      $key=$part.Name -replace '^pid_\d+_',''
      $engines[$key]+=[double]$part.UtilizationPercentage
    }
    if($engines.Count) {
      $peak=($engines.Values | Measure-Object -Maximum).Maximum
      Metric 'GPU · самый загруженный движок' ([math]::Min(100.0,[double]$peak)) '%'
    }
  }
  $available=@()
  foreach($source in $sources) {
    $sensors=Get-CimInstance -Namespace "root/$source" -ClassName Sensor -OperationTimeoutSec 4 -ErrorAction SilentlyContinue
    if ($sensors){$available+=$source}
    foreach ($s in $sensors) {
      if($s.SensorType -and $units.ContainsKey($s.SensorType)){Metric "$source · $($s.Parent) · $($s.Name)" $s.Value $units[$s.SensorType]}
    }
  }
  $sources=$available
}
ConvertTo-Json -InputObject ($frames.ToArray()) -Depth 3 -Compress
