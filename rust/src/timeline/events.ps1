$from=(Get-Date).AddDays(-14)
$queries=if($env:X2_ACTION -eq 'whea'){
    @{LogName='System';ProviderName='Microsoft-Windows-WHEA-Logger';StartTime=$from}
}else{
    @{LogName='Application';Id=@(1000,1002);StartTime=$from}
    @{LogName='System';Id=@(41,4101,1001,6008);StartTime=$from}
}
$events=[Collections.Generic.List[object]]::new()
$unavailable=0
foreach($filter in $queries){
    try{
        $rows=Get-WinEvent -FilterHashtable $filter -MaxEvents 150 -ErrorAction Stop
    }catch{
        if($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*'){$unavailable++}
        continue
    }
    foreach($row in $rows){
        $app=$null
        if($row.ProviderName -in @('Application Error','Application Hang')){
            try{$app=[IO.Path]::GetFileName([string]$row.Properties[0].Value)}catch{}
            if(!$app -or $app.Length -gt 128 -or $app -notmatch '^[^\x00-\x1f\\/:]+\.exe$'){$app=$null}
        }
        if($null -eq $row.TimeCreated){continue}
        $events.Add(@{
            at=([DateTimeOffset]$row.TimeCreated).ToUnixTimeMilliseconds()
            source=$row.ProviderName
            id=[int]$row.Id
            level=[int]$row.Level
            app=$app
        })
    }
}
ConvertTo-Json -InputObject @{events=$events.ToArray();unavailable=$unavailable} -Depth 4 -Compress
