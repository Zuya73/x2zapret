$events=Get-WinEvent -FilterHashtable @{LogName='Microsoft-Windows-Kernel-PnP/Configuration';Id=400,410,411,420} -MaxEvents 200
foreach($evt in $events) { Row $evt.ProviderName $evt.Id ($evt.Message -replace '\s+',' ') ($evt.TimeCreated.ToString('dd.MM HH:mm')) }
