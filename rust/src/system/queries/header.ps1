$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$rows = [Collections.Generic.List[object]]::new()
function Row($name,$value,$detail='',$status='') {
  $rows.Add([pscustomobject]@{Name=[string]$name;Value=[string]$value;Detail=[string]$detail;Status=[string]$status})
}
function ReadSection($label,[scriptblock]$query) {
  try { & $query } catch { Row $label 'Недоступно' $_.Exception.Message 'Нет данных' }
}
