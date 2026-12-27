foreach($task in Get-ScheduledTask | Where-Object {$_.TaskPath -notlike '\Microsoft\Windows\*'}) {
  $triggers=@($task.Triggers | Where-Object {$_.CimClass.CimClassName -in 'MSFT_TaskLogonTrigger','MSFT_TaskBootTrigger'})
  if ($triggers.Count) {Row $task.TaskName $task.State $task.TaskPath ($triggers.Delay -join ', ')}
}
