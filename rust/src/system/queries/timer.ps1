$sid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$name='x2zapret Shutdown '+$sid
$owner='x2zapret.Tools.Shutdown'
$shutdown=Join-Path ([Environment]::SystemDirectory) 'shutdown.exe'
$powershell=Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
$choices=@{
    shutdown=@($shutdown,'/s /t 0 /d p:0:0 /c "x2zapret X2 Tools"','Выключение')
    restart=@($shutdown,'/r /t 0 /d p:0:0 /c "x2zapret X2 Tools"','Перезагрузка')
    sleep=@($powershell,'-NoProfile -NonInteractive -WindowStyle Hidden -Command "Add-Type -AssemblyName System.Windows.Forms; [void][System.Windows.Forms.Application]::SetSuspendState(''Suspend'', $false, $false)"','Сон')
}
$service=New-Object -ComObject Schedule.Service
$service.Connect()
$root=$service.GetFolder('\')
$old=$null
try { $old=$root.GetTask($name) } catch {
    $why=$_.Exception.GetBaseException()
    if($why.HResult -ne -2147024894){throw}
}
if($old) {
    $d=$old.Definition
    $known=$null
    if($d.RegistrationInfo.Source -eq $owner -and $d.Principal.UserId -eq $sid -and
       $d.Triggers.Count -eq 1 -and $d.Triggers.Item(1).Type -eq 1 -and $d.Actions.Count -eq 1 -and $d.Actions.Item(1).Type -eq 0){
        $run=$d.Actions.Item(1)
        foreach($candidate in $choices.Values){
            if($run.Path -eq $candidate[0] -and $run.Arguments -ceq $candidate[1]){ $known=$candidate[2] }
        }
    }
    if(!$known){throw 'Эта задача создана другой программой или изменена. Изменения отменены.'}
    $deadline=[DateTimeOffset]::Parse($d.Triggers.Item(1).StartBoundary)
}
switch($env:X2_ACTION){
    'status' {
        if(!$old) {'Таймер не установлен.'}
        elseif (!$old.Enabled -or $deadline -le [DateTimeOffset]::Now) {"Таймер неактивен. $known · $($deadline.LocalDateTime)"}
        else { "$known · $($deadline.LocalDateTime) · осталось $(($deadline-[DateTimeOffset]::Now).ToString('d\.hh\:mm\:ss'))" }
        return
    }
    'cancel' {
        if ($old) { $root.DeleteTask($name,0); 'Таймер отменён.' } else {'Активного таймера нет.'}
        return
    }
}
$choice=$choices[$env:X2_ACTION]
$minutes=[int]$env:X2_INPUT
if(!$choice -or $minutes -lt 1 -or $minutes -gt 10080){throw 'Некорректный таймер.'}
if($old -and $old.Enabled -and $deadline -gt [DateTimeOffset]::Now){throw 'Сначала отмените текущий таймер.'}
$task=$service.NewTask(0)
$task.RegistrationInfo.Source=$owner
$task.RegistrationInfo.Description='x2zapret · '+$choice[2]
$task.Principal.UserId=$sid
$task.Principal.LogonType=3
$task.Principal.RunLevel=0
$task.Settings.DisallowStartIfOnBatteries=$false
$task.Settings.StopIfGoingOnBatteries=$false
$task.Settings.AllowDemandStart=$false
$task.Settings.WakeToRun=$false
$task.Settings.StartWhenAvailable=$false
$task.Settings.ExecutionTimeLimit='PT1M'
$task.Settings.DeleteExpiredTaskAfter='PT1H'
$due=[DateTime]::UtcNow.AddMinutes($minutes)
$trigger=$task.Triggers.Create(1)
$trigger.StartBoundary=$due.ToString('yyyy-MM-ddTHH:mm:ssZ')
$trigger.EndBoundary=$due.AddMinutes(5).ToString('yyyy-MM-ddTHH:mm:ssZ')
$run=$task.Actions.Create(0)
$run.Path=$choice[0]
$run.Arguments=$choice[1]
$mode=if($old){4}else{2}
[void]$root.RegisterTaskDefinition($name,$task,$mode,$sid,$null,3,$null)
"$($choice[2]) · $($due.ToLocalTime()). Таймер сохранён в планировщике Windows. Сохраните документы."
