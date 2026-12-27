$installed=@{}
foreach($driver in Get-CimInstance Win32_PnPSignedDriver) {
  if($driver.DeviceID){$installed[$driver.DeviceID]=$driver}
}
foreach($device in Get-CimInstance Win32_PnPEntity) {
  $driver=$installed[$device.DeviceID]
  $name=if($device.Name){$device.Name}else{'Неизвестное устройство'}
  $state=if ($device.ConfigManagerErrorCode -eq 28) {'Нет драйвера'} elseif ($device.ConfigManagerErrorCode) {"Код $($device.ConfigManagerErrorCode)"} elseif (!$driver) {'Нет сведений'} elseif ($driver.IsSigned) {'Подписан'} else {'Проверить подпись'}
  $date=if ($driver.DriverDate){$driver.DriverDate.ToString('dd.MM.yyyy')}else{'Дата неизвестна'}
  Row $name $driver.DriverVersion "$($driver.DriverProviderName) · $($device.Manufacturer) · $date · $($driver.InfName)" $state
}
