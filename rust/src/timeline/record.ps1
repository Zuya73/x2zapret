# The host supplies just the optional echo target and a bounded sample count.
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$ping=$null
if($env:X2_ECHO){
    $ip=[Net.Dns]::GetHostAddresses($env:X2_ECHO) | Select-Object -First 1
    if(!$ip -or $ip.IsIPv6Multicast -or $ip.Equals([Net.IPAddress]::Any) -or $ip.Equals([Net.IPAddress]::IPv6Any) -or $ip.Equals([Net.IPAddress]::Broadcast)){throw 'Invalid target'}
    if($ip.AddressFamily -eq 'InterNetwork' -and $ip.GetAddressBytes()[0] -ge 224){throw 'Invalid target'}
    $ping=[Net.NetworkInformation.Ping]::new()
}
function Reading($x,$max) {
    if($null -ne $x -and $x -ge 0 -and $x -le $max){return [Math]::Round([double]$x,2)}
    return $null
}
function Highest($items,$kind,$pattern,$name) {
    ($items | Where-Object { $_.SensorType -eq $kind -and $_.Identifier -like $pattern -and $_.Name -match $name -and $_.Value -gt 0 } | Measure-Object Value -Maximum).Maximum
}
$previous=$null
try {
    for($i=0;$i -lt [int]$env:X2_TICKS;$i++){
        $timer=[Diagnostics.Stopwatch]::StartNew()
        $at=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        $cpu=$gpu=$mem=$tc=$tg=$fc=$fg=$disk=$net=$reply=$task=$null
        if($ping){try{$task=$ping.SendPingAsync($ip,900)}catch{}}
        try{
            $cpu=(Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -OperationTimeoutSec 2).PercentProcessorTime
            $os=Get-CimInstance Win32_OperatingSystem -OperationTimeoutSec 2
            if($os.TotalVisibleMemorySize -gt 0 -and $null -ne $os.FreePhysicalMemory){$mem=100*(1-$os.FreePhysicalMemory/$os.TotalVisibleMemorySize)}
        }catch{}
        try{
            $d=Get-CimInstance Win32_PerfRawData_PerfDisk_PhysicalDisk -Filter "Name='_Total'" -OperationTimeoutSec 2
            if($previous -and $d.Frequency_PerfTime -gt 0 -and $d.AvgDisksecPerTransfer_Base -gt $previous.AvgDisksecPerTransfer_Base -and $d.AvgDisksecPerTransfer -ge $previous.AvgDisksecPerTransfer){
                $disk=1000.0*($d.AvgDisksecPerTransfer-$previous.AvgDisksecPerTransfer)/$d.Frequency_PerfTime/($d.AvgDisksecPerTransfer_Base-$previous.AvgDisksecPerTransfer_Base)
            }
            $previous=$d
        }catch{$previous=$null}
        try{
            $links=Get-CimInstance Win32_PerfFormattedData_Tcpip_NetworkInterface -OperationTimeoutSec 2
            if($links){$net=($links | Measure-Object BytesTotalPersec -Sum).Sum*0.000008}
        }catch{}
        try{
            $engines=@{}
            foreach($e in Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE '%engtype_3D'" -Property Name,UtilizationPercentage -OperationTimeoutSec 2){
                if($null -ne $e.UtilizationPercentage){$engines[($e.Name -replace '^pid_\d+_','')]+=[double]$e.UtilizationPercentage}
            }
            if($engines.Count){$gpu=[Math]::Min(100.0,[double](($engines.Values | Measure-Object -Maximum).Maximum))}
        }catch{}
        # Recheck missing providers every 15 samples, including after a WMI timeout.
        if ($i % 15 -eq 0) { $sources=@('LibreHardwareMonitor','OpenHardwareMonitor') }
        $available=@()
        foreach($source in $sources){
            try{
                $sensors=Get-CimInstance -Namespace "root/$source" -ClassName Sensor -OperationTimeoutSec 2
                if(!$sensors){continue}
                $available+=$source
                if(!$tc){$tc=Highest $sensors Temperature '*cpu/*' 'Package|Tctl|Tdie|Core'}
                if(!$tg){$tg=Highest $sensors Temperature '*/gpu*' 'Core|Hot Spot'}
                if(!$fc){$fc=Highest $sensors Clock '*cpu/*' 'Core'}
                if(!$fg){$fg=Highest $sensors Clock '*/gpu*' 'Core'}
            }catch{}
        }
        $sources=$available
        if($task){
            try{
                $echo=$task.GetAwaiter().GetResult()
                if($echo.Status -eq 'Success'){$reply=$echo.RoundtripTime}
            }catch{}
        }
        # Slow providers must not create spurious frame-to-sensor associations.
        $values=[object[]]::new(10)
        $values[0]=Reading $cpu 100
        $values[1]=Reading $gpu 100
        $values[2]=Reading $mem 100
        $values[3]=Reading $tc 150
        $values[4]=Reading $tg 150
        $values[5]=Reading $fc 20000
        $values[6]=Reading $fg 20000
        $values[7]=Reading $disk 60000
        $values[8]=Reading $net 1000000000
        $values[9]=Reading $reply 10000
        $sample=@{at=$at;values=$values;timeout=($null -ne $ping -and $null -eq $reply);elapsed=$timer.ElapsedMilliseconds}
        [Console]::WriteLine((ConvertTo-Json -InputObject $sample -Compress -Depth 3))
        $wait=2000-$timer.ElapsedMilliseconds
        if($i+1 -lt [int]$env:X2_TICKS -and $wait -gt 0){[Threading.Thread]::Sleep([int]$wait)}
    }
}finally{if($ping){$ping.Dispose()}}
