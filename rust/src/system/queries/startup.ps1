$base='SOFTWARE\Microsoft\Windows\CurrentVersion\'
$entries=[Collections.Generic.List[object]]::new()
function AddEntry($hive,$group,$name,$text) {
    if (!$name -or !$text){return}
    $approval=$base+'Explorer\StartupApproved\'+$group
    $key=$hive.OpenSubKey($approval)
    $state=$null
    try { if ($key){ $state=$key.GetValue($name) } } finally { if($key){$key.Close()} }
    $known=($null -eq $state -or ($state -is [byte[]] -and $state.Length -eq 12 -and $state[0] -in 2,3,6,7))
    $id=($hive.Name+'|'+$group+'|'+$name+'|'+$text)
    $hash=[Security.Cryptography.SHA256]::Create()
    try { $code=([BitConverter]::ToString($hash.ComputeHash([Text.Encoding]::UTF8.GetBytes($id)))).Replace('-','').Substring(0,12) } finally { $hash.Dispose() }
    $path=if($group -eq 'StartupFolder'){$text}elseif($text -match '^\s*"([^"]+)"'){$Matches[1]}elseif($text -match '^\s*(.+?\.exe)(?:\s|$)'){$Matches[1]}else{''}
    $entries.Add([pscustomobject]@{Code=$code;Name=$name;Path=$path;Hive=$hive;Approval=$approval;Known=$known;Original=$state;Enabled=($known -and (!$state -or !([int]$state[0] -band 1)))})
}
foreach ($scope in 'CurrentUser','LocalMachine') {
    $hive=[Microsoft.Win32.RegistryKey]::OpenBaseKey($scope,'Registry64')
    foreach($group in 'Run','Run32'){
        if ($scope -eq 'CurrentUser' -and $group -eq 'Run32'){continue}
        $path=if ($group -eq 'Run'){$base+'Run'}else{'SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run'}
        $run=$hive.OpenSubKey($path)
        if(!$run){continue}
        try { foreach($name in $run.GetValueNames()){$v=$run.GetValue($name); if($v -is [string]){ AddEntry $hive $group $name $v }} } finally { $run.Close() }
    }
    $folder=if ($scope -eq 'CurrentUser'){'Startup'}else{'CommonStartup'}
    $path=[Environment]::GetFolderPath($folder)
    if($path -and (Test-Path -LiteralPath $path)){
        foreach($file in Get-ChildItem -LiteralPath $path -File | Where-Object {$_.Name -ne 'desktop.ini'}){
            AddEntry $hive 'StartupFolder' $file.Name $file.FullName
        }
    }
}
if($env:X2_ACTION -eq 'entries'){
    if(!$entries.Count){'Программы в автозагрузке не найдены.'; return}
    $totals=@{}
    foreach($entry in $entries){if($entry.Path){$totals[$entry.Path]++}}
    foreach($item in $entries|Sort-Object Name) {
        $state=if(!$item.Known){'Неизвестный формат'}elseif($item.Enabled){'Включено'}else{'Отключено'}
        $check=if ($item.Path -notmatch '^[A-Za-z]:\\'){'Путь не проверен'}
            elseif (![IO.File]::Exists($item.Path)){'Файл недоступен'}
            elseif ($totals[$item.Path] -gt 1){'Повтор'}else{'Файл найден'}
        "$($item.Code) · $($item.Name) · $state · $check · $($item.Hive.Name)"
    }
    return
}
$matchesFound=@($entries|Where-Object {$_.Code -eq $env:X2_INPUT})
if ($matchesFound.Count -ne 1 -or $env:X2_ACTION -notin 'enable','disable'){throw 'Не найден однозначный код. Перечитайте список автозагрузки.'}
$entry=$matchesFound[0]
if(!$entry.Known){throw 'Незнакомый формат состояния. Измените его в параметрах Windows.'}
$enabled=$env:X2_ACTION -eq 'enable'
if($entry.Enabled -eq $enabled){'Программа уже в выбранном состоянии.'; return}
$data=New-Object byte[] 12
if ($enabled){$data[0]=2}else{$data[0]=3;[BitConverter]::GetBytes([DateTime]::UtcNow.ToFileTimeUtc()).CopyTo($data,4)}
$key=$entry.Hive.CreateSubKey($entry.Approval)
try {
    $current=$key.GetValue($entry.Name)
    if (($null -eq $current) -ne ($null -eq $entry.Original) -or
        ($null -ne $current -and ($current -isnot [byte[]] -or [BitConverter]::ToString($current) -ne [BitConverter]::ToString($entry.Original)))) {
        throw 'Состояние изменилось. Обновите список автозагрузки.'
    }
    $key.SetValue($entry.Name,$data,[Microsoft.Win32.RegistryValueKind]::Binary)}finally{$key.Close()}
"Состояние «$($entry.Name)» изменено. Для возврата выберите обратное действие с тем же кодом."
