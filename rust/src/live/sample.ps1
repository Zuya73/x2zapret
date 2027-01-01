# Fixed script embedded in the binary. One target and its local gateway only.
$ips=@([Net.Dns]::GetHostAddresses($env:X2_HOST))
$ip=$ips | Where-Object AddressFamily -eq InterNetwork | Select-Object -First 1
if (!$ip) { $ip=$ips | Select-Object -First 1 }
if (!$ip) { throw 'Не удалось определить адрес сервера.' }
$gw=$null
$select=$env:X2_GATEWAY
$family=if ($ip.AddressFamily -eq 'InterNetwork') { 'IPv4' } else { 'IPv6' }
if ($select -and $select -ne '0') {
    $adapter=Get-NetIPConfiguration -InterfaceIndex ([int]$select)
    $route=if ($family -eq 'IPv4') { $adapter.IPv4DefaultGateway } else { $adapter.IPv6DefaultGateway }
    $route=$route | Where-Object { $_.NextHop -and $_.NextHop -notin @('0.0.0.0','::') } | Sort-Object RouteMetric | Select-Object -First 1
    if (!$route -or $adapter.NetAdapter.Status -ne 'Up') { throw ('У выбранного адаптера нет активного шлюза '+$family+'. Обновите список.') }
    $gw=[Net.IPAddress]::Parse($route.NextHop)
} elseif ($select -ne '0') {
    try {
        $route=Find-NetRoute -RemoteIPAddress $ip.IPAddressToString | Where-Object { $_.NextHop -and $_.NextHop -notin @('0.0.0.0','::') } | Select-Object -First 1
        if ($route) { $gw=[Net.IPAddress]::Parse($route.NextHop) }
    } catch {}
}
if ($gw -and $gw.IsIPv6LinkLocal -and $gw.ScopeId -eq 0) { $gw.ScopeId=[long]$route.InterfaceIndex }
function EchoTime($task) {
    try {
        $reply=$task.GetAwaiter().GetResult()
        if ($reply.Status -eq 'Success') { return $reply.RoundtripTime }
    } catch {}
    return '—'
}
# WMI providers can stall for seconds. A single reusable in-process runspace collects
# readings without holding up either echo, and never queues overlapping samples.
$readHardware={
    $ErrorActionPreference='Stop'
    [Threading.Thread]::CurrentThread.CurrentCulture=[Globalization.CultureInfo]::InvariantCulture
    $cpu=$mem=$gpu=$cpuC=$gpuC=$rx=$tx=$null
    try {
        $cpu=(Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter 'Name=''_Total''' -OperationTimeoutSec 2).PercentProcessorTime
        $os=Get-CimInstance Win32_OperatingSystem -OperationTimeoutSec 2
        if ($os.TotalVisibleMemorySize -gt 0 -and $null -ne $os.FreePhysicalMemory) { $mem=100*(1-$os.FreePhysicalMemory/$os.TotalVisibleMemorySize) }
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
            if ($null -eq $cpuC) {
                $cpuC=($temp | Where-Object { $null -ne $_.Value -and $_.Identifier -like '*cpu/*' -and $_.Name -match 'Package|Tctl|Tdie|Core Max' } | Select-Object -First 1).Value
            }
            if ($null -eq $gpuC) {
                $gpuC=($temp | Where-Object { $null -ne $_.Value -and $_.Identifier -like '*/gpu*' -and $_.Name -match 'Core|Hot Spot' } | Select-Object -First 1).Value
            }
            if ($null -ne $cpuC -and $null -ne $gpuC) { break }
        } catch {}
    }
    $values=foreach ($n in @($cpu,$mem,$gpu,$cpuC,$gpuC,$rx,$tx)) {
        if ($null -eq $n) { '—' } else { [math]::Round([double]$n,1) }
    }
    $values -join '|'
}
$worker=$pending=$null
$outside=[Net.NetworkInformation.Ping]::new()
$inside=[Net.NetworkInformation.Ping]::new()
try {
    if ($env:X2_PC -eq '1') {
        try {
            $worker=[PowerShell]::Create()
            [void]$worker.AddScript($readHardware.ToString())
        } catch { if ($worker) { $worker.Dispose() }; $worker=$null }
    }
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $count=0
    $seconds=[int]$env:X2_SEC
    $nextRead=0
    while (($seconds -eq 30 -and $count -lt 30) -or ($seconds -ne 30 -and $timer.Elapsed.TotalSeconds -lt $seconds)) {
        $at=$timer.ElapsedMilliseconds
        $date=[DateTimeOffset]::Now.ToString('yyyy-MM-ddTHH:mm:sszzz')
        $a=$b=$null
        try { $a=$outside.SendPingAsync($ip,900) } catch {}
        if ($gw) { try { $b=$inside.SendPingAsync($gw,900) } catch {} }
        $rtt=EchoTime $a
        $local=if ($gw) { EchoTime $b } else { 'none' }
        $pc='—|—|—|—|—|—|—'
        if ($worker) {
            if ($pending -and $pending.IsCompleted) {
                try {
                    $rows=@($worker.EndInvoke($pending))
                    if ($rows.Count -eq 1) { $pc=$rows[0] }
                } catch {}
                $pending=$null
            }
            if (!$pending -and $at -ge $nextRead -and $at -lt ($seconds-1)*1000) {
                $nextRead=$at+3000
                try { $pending=$worker.BeginInvoke() } catch {}
            }
        }
        [Console]::WriteLine((@($date,$rtt,$local,$pc,$at) -join '|'))
        $count++
        if ($seconds -eq 30 -and $count -ge 30) { break }
        $wait=1000-($timer.ElapsedMilliseconds-$at)
        if ($wait -gt 0) { [Threading.Thread]::Sleep([int]$wait) }
    }
} finally {
    $outside.Dispose()
    $inside.Dispose()
    if ($worker) {
        try { if ($pending) { $worker.Stop() } } finally { $worker.Dispose() }
    }
}
