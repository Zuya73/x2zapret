$sid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$svc=New-Object -ComObject Schedule.Service
$svc.Connect()
$path=$env:X2_INPUT
$split=$path.LastIndexOf('\')
$folder=$svc.GetFolder($path.Substring(0,$split+1))
$name=$path.Substring($split+1)
$item=$folder.GetTask($name)
$definition=$item.Definition
$principal=$definition.Principal
if ($item.Path -ne $path -or $item.Path -like '\Microsoft\*' -or $principal.UserId -ne $sid -or
    $principal.LogonType -ne 3 -or $principal.RunLevel -ne 0 -or $definition.Triggers.Count -ne 1){
    throw 'Поддерживаются только личные задачи с одним триггером без повышенных прав.'
}
$trigger=$definition.Triggers.Item(1)
if($trigger.Type -ne 9 -or $trigger.UserId -ne $sid -or ($trigger.Delay -and $trigger.Delay -notin 'PT0S','PT1M')){
    throw 'Нужен триггер входа текущего пользователя без собственной задержки.'
}
$expected=if($env:X2_ACTION -eq 'delay'){'PT1M'}else{'PT0S'}
$trigger.Delay=$expected
[void]$folder.RegisterTaskDefinition($name,$definition,36,$sid,$null,3,$null)
"Настройка задержки изменена: $expected"
