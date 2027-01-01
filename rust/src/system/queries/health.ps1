ReadSection 'Система' {
  $os = Get-CimInstance Win32_OperatingSystem
  Row 'Windows' $os.Caption "Сборка $($os.BuildNumber) · включён с $($os.LastBootUpTime.ToString('dd.MM HH:mm'))"
  if ($os.TotalVisibleMemorySize -gt 0 -and $null -ne $os.FreePhysicalMemory) {
    $used=100 - [math]::Round($os.FreePhysicalMemory*100/$os.TotalVisibleMemorySize)
    Row 'Память' "$used %" ('Свободно {0:0.0} из {1:0.0} ГиБ' -f ($os.FreePhysicalMemory/1MB),($os.TotalVisibleMemorySize/1MB)) $(if($used -gt 90){'Высокая загрузка'})
  } else { Row 'Память' 'Нет данных' }
}
ReadSection 'Процессор' {
  foreach ($cpu in Get-CimInstance Win32_Processor) { Row 'Процессор' $cpu.Name "$($cpu.NumberOfCores) ядер · потоков $($cpu.NumberOfLogicalProcessors)" $(if($null -ne $cpu.LoadPercentage){"$($cpu.LoadPercentage) %"}) }
}
ReadSection 'Температура ACPI' {
  $zones=@(Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature)
  if (!$zones.Count) { Row 'Температура ACPI' 'Нет данных' 'Проверьте раздел «Датчики»' }
  foreach ($z in $zones) { Row 'Термозона ACPI' ('{0:0} °C' -f ($z.CurrentTemperature/10-273.15)) 'Показания системной термозоны могут отличаться от температуры процессора' }
}
ReadSection 'Диски' {
  foreach ($disk in Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3') {
    if (!$disk.Size -or $null -eq $disk.FreeSpace) {
      Row "Диск $($disk.DeviceID)" 'Нет данных'
      continue
    }
    $free=[math]::Round(100*$disk.FreeSpace/$disk.Size)
    Row "Диск $($disk.DeviceID)" "$free % свободно" ('{0:0.0} из {1:0.0} ГиБ' -f ($disk.FreeSpace/1GB),($disk.Size/1GB)) $(if($free -lt 10){'Мало места'})
  }
}
ReadSection 'Сеть' {
  foreach ($nic in Get-NetAdapter -Physical) { Row $nic.Name $nic.Status $nic.InterfaceDescription $nic.LinkSpeed }
}
ReadSection 'Батарея' {
  $batteries=@(Get-CimInstance Win32_Battery)
  if (!$batteries.Count) {Row 'Батарея' 'Не обнаружена'}
  foreach ($battery in $batteries) { Row 'Батарея' "$($battery.EstimatedChargeRemaining) %" $battery.Name $battery.Status }
}
ReadSection 'Драйверы' {
  $bad=@(Get-CimInstance Win32_PnPEntity -Filter 'ConfigManagerErrorCode <> 0')
  Row 'Устройства с ошибками' $bad.Count 'Подробнее в разделе «Драйверы»'
}
ReadSection 'Журнал Windows' {
  try { $events=@(Get-WinEvent -FilterHashtable @{LogName='System';Level=1,2;StartTime=(Get-Date).AddDays(-1)} -ErrorAction Stop -MaxEvents 500) }
  catch { if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw }; $events=@() }
  Row 'Ошибки за сутки' $events.Count 'Последние 500 событий журнала System'
}
ReadSection 'Автозагрузка' {
  $entries=@(Get-CimInstance Win32_StartupCommand)
  Row 'Автозагрузка' $entries.Count 'Команды, зарегистрированные в Windows. Для подробностей откройте «Автозагрузка».'
}
