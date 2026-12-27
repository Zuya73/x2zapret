$frames=[Collections.Generic.List[object]]::new()
function Metric($name,$value,$unit) {
  if ($null -ne $value) {
    $frames.Add([pscustomobject]@{name=$name; value=[double]$value; unit=$unit; time=(Get-Date).ToString('yyyy-MM-dd HH:mm:ss')})
  }
}
for ($index=0; $index -lt [int]$env:X2_INPUT; $index++) {
  if($index){Start-Sleep -Seconds 2}
  $cpu=Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -ErrorAction SilentlyContinue
  Metric 'Загрузка CPU' $cpu.PercentProcessorTime '%'
  $os=Get-CimInstance Win32_OperatingSystem -ErrorAction SilentlyContinue
  if ($os.TotalVisibleMemorySize -gt 0){ Metric 'Занято памяти' (100-100*$os.FreePhysicalMemory/$os.TotalVisibleMemorySize) '%' }
  foreach($b in Get-CimInstance Win32_Battery -ErrorAction SilentlyContinue){Metric "Батарея $($b.Name)" $b.EstimatedChargeRemaining '%'}
  foreach($z in Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction SilentlyContinue) {
    $t=($z.CurrentTemperature/10)-273.15
    if($t -gt -30 -and $t -lt 150){Metric "ACPI · $($z.InstanceName)" $t '°C'}
  }
  $units = @{Temperature='°C';Load='%';Power='Вт';Fan='об/мин';Clock='МГц';Voltage='В'}
  foreach($source in 'LibreHardwareMonitor','OpenHardwareMonitor') {
    foreach ($s in Get-CimInstance -Namespace "root/$source" -ClassName Sensor -ErrorAction SilentlyContinue) {
      if($units.ContainsKey($s.SensorType)){Metric "$source · $($s.Parent) · $($s.Name)" $s.Value $units[$s.SensorType]}
    }
  }
}
ConvertTo-Json -InputObject ($frames.ToArray()) -Depth 3 -Compress
