# Read-only WMI. ACPI zones cannot be reliably assigned to the CPU/GPU.
$ErrorActionPreference='SilentlyContinue'
$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$types=@(Get-CimInstance Win32_PhysicalMemory -OperationTimeoutSec 2 | ForEach-Object {[int]$_.SMBIOSMemoryType})
$sources=@('LibreHardwareMonitor','OpenHardwareMonitor')
for($i=0; $i -lt 2000; $i++) {
    $rows=[Collections.Generic.List[object]]::new()
    foreach($ns in $sources) {
        $items=Get-CimInstance -Namespace "root/$ns" -ClassName Sensor -OperationTimeoutSec 2
        foreach($s in $items) {
            $id=[string]$s.Identifier
            if(!$id -or $id.Length -gt 140 -or $null -eq $s.Value){continue}
            $group=switch -Regex ([string]$s.Parent) {
                '^/(intelcpu|amdcpu|cpu)/' {'CPU';break}
                '^/(gpu-[^/]+|[a-z]+gpu|gpu)/' {'GPU';break}
                '^/(ram|memory|dimm|dram|spd[^/]*)/' {'RAM';break}
                default {''}
            }
            if(!$group){continue}
            $kind=switch ([string]$s.SensorType) {
                'Temperature' {'temp'}
                'Clock' {if($s.Name -match 'Core|Graphics'){ 'clock' }}
                'Load' {if($s.Name -match 'CPU Total|GPU Core|GPU D3D 3D'){ 'load' }}
            }
            if($kind){
                $rows.Add(@{group=$group; parent=[string]$s.Parent; id="$ns/$id"; kind=$kind; name=[string]$s.Name; value=[double]$s.Value})
            }
        }
        if($rows.Count){$sources=@($ns);break}
    }
    $json=ConvertTo-Json -InputObject @{types=$types;rows=$rows.ToArray()} -Depth 4 -Compress
    [Console]::WriteLine($json)
    [Console]::Out.Flush()
    if(!$rows.Count){break}
    Start-Sleep -Milliseconds 500
}
