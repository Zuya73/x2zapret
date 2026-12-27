try {
  $filter=@{LogName='System';Level=1,2;StartTime=(Get-Date).AddDays(-14)}
  if($env:X2_ACTION -eq 'bsod'){$filter.Id=@(41,6008,1001)}
  $events=Get-WinEvent -FilterHashtable $filter -MaxEvents 500
  foreach($evt in $events) {
    $label=if ($evt.Id -eq 41 -and $evt.ProviderName -eq 'Microsoft-Windows-Kernel-Power') {'Внезапная перезагрузка'}
      elseif ($evt.Id -eq 6008 -and $evt.ProviderName -eq 'EventLog') {'Неожиданное отключение'}
      elseif ($evt.Id -eq 1001 -and $evt.ProviderName -eq 'Microsoft-Windows-WER-SystemErrorReporting') {'Сбой Windows / BSOD'}
      else {$evt.ProviderName}
    Row $label $evt.Id (($evt.Message -replace '\s+',' ').Trim()) ($evt.TimeCreated.ToString('dd.MM HH:mm'))
  }
} catch { if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') {throw} }
