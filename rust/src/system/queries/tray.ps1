$keyPath='Software\Microsoft\Windows\CurrentVersion\Run'
$name='x2zapret Rust'
$cmd=$env:X2_INPUT
$hkcu=[Microsoft.Win32.Registry]::CurrentUser
$read=$hkcu.OpenSubKey($keyPath,$false)
try {
    if($read -and $read.GetValueNames() -contains $name) {
        if ($read.GetValueKind($name) -ne 'String' -or $read.GetValue($name) -ne $cmd) {
            throw 'Имя автозапуска занято другой установкой. Существующая запись оставлена без изменений.'
        }
        $exists=$true
    } else { $exists=$false }
} finally { if ($read){$read.Close()} }
if ($env:X2_ACTION -eq 'tray-off') {
    if ($exists) {
        $key=$hkcu.OpenSubKey($keyPath,$true)
        try {
            if ($key.GetValue($name) -ne $cmd){throw 'Запись изменилась. Удаление отменено.'}
            $key.DeleteValue($name)
        } finally { $key.Close() }
    }
    'Автозапуск этой установки x2zapret отключён.'
    return
}
if (!$exists -and $env:X2_ACTION -eq 'tray-on') {
    $key=$hkcu.CreateSubKey($keyPath)
    try {
        if ($key.GetValueNames() -contains $name) {throw 'Запись изменилась. Повторите проверку.'}
        $key.SetValue($name,$cmd,[Microsoft.Win32.RegistryValueKind]::String)
    } finally { $key.Close() }
    $exists=$true
}
if (!$exists){'Автозапуск x2zapret не настроен.';return}
$approved=$hkcu.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run')
if($approved) {
    try {
        $state=$approved.GetValue($name)
        if($state -and ([int]$state[0] -band 1)){
            'Запись существует, но запуск заблокирован в параметрах автозагрузки Windows. Включите «x2zapret Rust» в списке программ.'
            return
        }
    } finally { $approved.Close() }
}
'Автозапуск включён для текущего пользователя. При входе x2zapret откроется в трее без подключения.'
