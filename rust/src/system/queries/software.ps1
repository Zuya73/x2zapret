$keys=@('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*')
foreach ($app in Get-ItemProperty -Path $keys -ErrorAction SilentlyContinue | Where-Object {$_.DisplayName -and $_.SystemComponent -ne 1} | Sort-Object DisplayName) {
  $size=if ($app.EstimatedSize) {'{0:0.#} МиБ' -f ([double]$app.EstimatedSize/1024)}else{'Размер неизвестен'}
  $date=if ($app.InstallDate -match '^\d{8}$') {$app.InstallDate -replace '^(\d{4})(\d{2})(\d{2})$','$3.$2.$1'}else{'Нет даты'}
  Row $app.DisplayName $app.DisplayVersion "$size · $date" $app.Publisher
}
