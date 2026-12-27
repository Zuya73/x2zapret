Row "Снимок" (Get-Date -Format "dd.MM.yyyy HH:mm:ss")
$nvme = @(Get-Disk -ErrorAction SilentlyContinue | Where-Object {$_.BusType -eq 'NVMe'})
foreach ($drive in Get-PhysicalDisk) {
  $disk = 'Диск ' + $drive.DeviceId + ' · ' + $drive.FriendlyName
  Row $disk 'Состояние Windows' "$($drive.BusType) · $($drive.MediaType) · $([math]::Round($drive.Size/1GB,1)) ГиБ" $drive.HealthStatus
  if ($drive.BusType -eq 'NVMe') {
    $physical=@($nvme | Where-Object { $drive.UniqueId -and $_.UniqueId -eq $drive.UniqueId })
    if ($physical.Count -ne 1) {
      $physical=@($nvme | Where-Object { $drive.SerialNumber -and $_.SerialNumber -eq $drive.SerialNumber -and $_.Size -eq $drive.Size })
    }
    if ($physical.Count -eq 1 -and $null -ne $physical[0].Number) { Row $disk 'NVMe' $physical[0].Number 'NVME_LOG' }
    else { Row $disk 'Журнал NVMe' 'Нет однозначного соответствия диску Windows' 'Нет данных' }
  }
  ReadSection $disk {
    $stats = Get-StorageReliabilityCounter -PhysicalDisk $drive
    $fields=[ordered]@{Temperature='Температура, °C';TemperatureMax='Максимум, °C';Wear='Износ, %';PowerOnHours='Часы работы';StartStopCycleCount='Циклы пуска';LoadUnloadCycleCount='Циклы парковки';ReadErrorsTotal='Ошибки чтения';WriteErrorsTotal='Ошибки записи';ReadErrorsUncorrected='Неисправимые при чтении';WriteErrorsUncorrected='Неисправимые при записи'}
    $found=$false
    foreach ($key in $fields.Keys) { if ($null -ne $stats.$key) { Row $disk $fields[$key] $stats.$key 'Windows'; $found=$true } }
    if (!$found) { Row $disk 'Счётчики' 'Контроллер не передал показатели' 'Нет данных' }
  }
}
