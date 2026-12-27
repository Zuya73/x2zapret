# Fixed script embedded in the binary. One target and its local gateway only.
$ips=@([Net.Dns]::GetHostAddresses($env:X2_HOST))
$ip=$ips | Where-Object AddressFamily -eq InterNetwork | Select-Object -First 1
if (!$ip) { $ip=$ips | Select-Object -First 1 }
if (!$ip) { throw 'Не удалось определить адрес сервера.' }
$gw=$null
try {
    $route=Find-NetRoute -RemoteIPAddress $ip.IPAddressToString | Where-Object { $_.NextHop -and $_.NextHop -notin @('0.0.0.0','::') } | Select-Object -First 1
    if ($route) { $gw=[Net.IPAddress]::Parse($route.NextHop) }
} catch {}
function EchoTime($task) {
    try {
        $reply=$task.GetAwaiter().GetResult()
        if ($reply.Status -eq 'Success') { return $reply.RoundtripTime }
    } catch {}
    return '—'
}
function Metric($value) {
    if ($null -eq $value) { return '—' }
    return [math]::Round([double]$value,1)
}
$outside=[Net.NetworkInformation.Ping]::new()
$inside=[Net.NetworkInformation.Ping]::new()
try {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $pc=@('—','—','—','—','—','—','—')
    $seconds=[int]$env:X2_SEC
    $nextRead=0
    while ($timer.Elapsed.TotalSeconds -lt $seconds) {
        $at=$timer.ElapsedMilliseconds
        $date=[DateTimeOffset]::Now.ToString('yyyy-MM-ddTHH:mm:sszzz')
        $a=$outside.SendPingAsync($ip,900)
        if ($gw) { $b=$inside.SendPingAsync($gw,900) }
        $rtt=EchoTime $a
        $local=if ($gw) { EchoTime $b } else { 'none' }
        if ($env:X2_PC -eq '1' -and $at -ge $nextRead) {
            $nextRead=$at+3000
            $cpu=$mem=$gpu=$cpuC=$gpuC=$rx=$tx=$null
            try {
                $cpu=(Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter 'Name=''_Total''' -OperationTimeoutSec 2).PercentProcessorTime
                $os=Get-CimInstance Win32_OperatingSystem -OperationTimeoutSec 2
                if ($os.TotalVisibleMemorySize -gt 0) { $mem=100*(1-$os.FreePhysicalMemory/$os.TotalVisibleMemorySize) }
            } catch {}
            try {
                $interfaces=@(Get-CimInstance Win32_PerfFormattedData_Tcpip_NetworkInterface -OperationTimeoutSec 2)
                if ($interfaces.Count) {
                    $rx=($interfaces | Measure-Object BytesReceivedPersec -Sum).Sum*0.000008
                    $tx=($interfaces | Measure-Object BytesSentPersec -Sum).Sum*0.000008
                }
            } catch {}
            try {
                $engines=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -OperationTimeoutSec 2 | Where-Object Name -like '*engtype_3D'
                $gpu=($engines | Group-Object { $_.Name -replace '^pid_\d+_', '' } | ForEach-Object { ($_.Group | Measure-Object UtilizationPercentage -Sum).Sum } | Measure-Object -Maximum).Maximum
                if ($gpu -gt 100) { $gpu=100 }
            } catch {}
            foreach ($ns in 'root/LibreHardwareMonitor','root/OpenHardwareMonitor') {
                try {
                    $temp=@(Get-CimInstance -Namespace $ns -ClassName Sensor -Filter 'SensorType=''Temperature''' -OperationTimeoutSec 2)
                    $cpuC=($temp | Where-Object { $_.Identifier -like '*cpu/*' -and $_.Name -match 'Package|Tctl|Tdie|Core Max' } | Select-Object -First 1).Value
                    $gpuC=($temp | Where-Object { $_.Identifier -like '*/gpu*' -and $_.Name -match 'Core|Hot Spot' } | Select-Object -First 1).Value
                    if ($null -ne $cpuC -or $null -ne $gpuC) { break }
                } catch {}
            }
            $pc=@(foreach ($n in @($cpu,$mem,$gpu,$cpuC,$gpuC,$rx,$tx)) { Metric $n })
        }
        [Console]::WriteLine(((@($date,$rtt,$local)+$pc) -join '|'))
        $wait=1000-($timer.ElapsedMilliseconds-$at)
        if ($wait -gt 0) { [Threading.Thread]::Sleep([int]$wait) }
    }
} finally { $outside.Dispose(); $inside.Dispose() }
