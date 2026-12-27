using System.Diagnostics;
using System.Text;
using System.Text.Json;
using Zapret.Core;
using Zapret.Core.SystemTools;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

internal static class WindowsInventory
{
    private const string Header = """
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
        """;

    internal const string Health = """
        ReadSection 'Система' {
          $os = Get-CimInstance Win32_OperatingSystem
          Row 'Windows' $os.Caption "Сборка $($os.BuildNumber) · включён с $($os.LastBootUpTime.ToString('dd.MM HH:mm'))"
          $used=100 - [math]::Round($os.FreePhysicalMemory*100/$os.TotalVisibleMemorySize)
          Row 'Память' "$used %" ('Свободно {0:0.0} из {1:0.0} ГиБ' -f ($os.FreePhysicalMemory/1MB),($os.TotalVisibleMemorySize/1MB)) $(if($used -gt 90){'Высокая загрузка'})
        }
        ReadSection 'Процессор' {
          foreach ($cpu in Get-CimInstance Win32_Processor) { Row 'Процессор' $cpu.Name "$($cpu.NumberOfCores) ядер · потоков $($cpu.NumberOfLogicalProcessors)" $(if($null -ne $cpu.LoadPercentage){"$($cpu.LoadPercentage) %"}) }
        }
        ReadSection 'Температура ACPI' {
          $zones=@(Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature)
          if (!$zones.Count) { Row 'Температура ACPI' 'Нет данных' 'Проверьте раздел «Датчики»' }
          foreach ($z in $zones) { Row 'Термозона ACPI' ('{0:0} °C' -f ($z.CurrentTemperature/10-273.15)) 'Показания системной термозоны могут отличаться от температуры процессора' }
        }
        ReadSection 'Диски' {
          foreach ($disk in Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3') {
            if (!$disk.Size) {continue}
            $free=[math]::Round(100*$disk.FreeSpace/$disk.Size)
            Row "Диск $($disk.DeviceID)" "$free % свободно" ('{0:0.0} из {1:0.0} ГиБ' -f ($disk.FreeSpace/1GB),($disk.Size/1GB)) $(if($free -lt 10){'Мало места'})
          }
        }
        ReadSection 'Сеть' {
          foreach ($nic in Get-NetAdapter -Physical) { Row $nic.Name $nic.Status $nic.InterfaceDescription $nic.LinkSpeed }
        }
        ReadSection 'Батарея' {
          $batteries=@(Get-CimInstance Win32_Battery)
          if (!$batteries.Count) {Row 'Батарея' 'Не обнаружена'}
          foreach ($battery in $batteries) { Row 'Батарея' "$($battery.EstimatedChargeRemaining) %" $battery.Name $battery.Status }
        }
        ReadSection 'Драйверы' {
          $bad=@(Get-CimInstance Win32_PnPEntity -Filter 'ConfigManagerErrorCode <> 0')
          Row 'Устройства с ошибками' $bad.Count 'Подробнее в разделе «Драйверы»'
        }
        ReadSection 'Журнал Windows' {
          try { $events=@(Get-WinEvent -FilterHashtable @{LogName='System';Level=1,2;StartTime=(Get-Date).AddDays(-1)} -ErrorAction Stop -MaxEvents 500) }
          catch { if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw }; $events=@() }
          Row 'Ошибки за сутки' $events.Count 'Последние 500 событий журнала System'
        }
        """;

    internal const string Drives = """
        $nvme = @(Get-Disk -ErrorAction SilentlyContinue | Where-Object {$_.BusType -eq 'NVMe'})
        foreach ($drive in Get-PhysicalDisk) {
          $disk = 'Диск ' + $drive.DeviceId + ' · ' + $drive.FriendlyName
          Row $disk 'Состояние Windows' "$($drive.BusType) · $($drive.MediaType) · $([math]::Round($drive.Size/1GB,1)) ГиБ" $drive.HealthStatus
          if ($drive.BusType -eq 'NVMe') {
            $physical=@($nvme | Where-Object { $drive.UniqueId -and $_.UniqueId -eq $drive.UniqueId })
            if ($physical.Count -ne 1) {
              $physical=@($nvme | Where-Object { $drive.SerialNumber -and $_.SerialNumber -eq $drive.SerialNumber -and $_.Size -eq $drive.Size })
            }
            if ($physical.Count -eq 1 -and $null -ne $physical[0].Number) { Row $disk 'NVMe' $physical[0].Number 'NVME_LOG' }
            else { Row $disk 'Журнал NVMe' 'Нет однозначного соответствия диску Windows' 'Нет данных' }
          }
          ReadSection $disk {
            $stats = Get-StorageReliabilityCounter -PhysicalDisk $drive
            $fields=[ordered]@{Temperature='Температура, °C';TemperatureMax='Максимум, °C';Wear='Износ, %';PowerOnHours='Часы работы';StartStopCycleCount='Циклы пуска';LoadUnloadCycleCount='Циклы парковки';ReadErrorsTotal='Ошибки чтения';WriteErrorsTotal='Ошибки записи';ReadErrorsUncorrected='Неисправимые при чтении';WriteErrorsUncorrected='Неисправимые при записи'}
            $found=$false
            foreach ($key in $fields.Keys) { if ($null -ne $stats.$key) { Row $disk $fields[$key] $stats.$key 'Windows'; $found=$true } }
            if (!$found) { Row $disk 'Счётчики' 'Контроллер не передал показатели' 'Нет данных' }
          }
        }
        """;

    internal const string Drivers = """
        $installed=@{}
        foreach($driver in Get-CimInstance Win32_PnPSignedDriver) {
          if($driver.DeviceID){$installed[$driver.DeviceID]=$driver}
        }
        foreach($device in Get-CimInstance Win32_PnPEntity) {
          $driver=$installed[$device.DeviceID]
          $name=if($device.Name){$device.Name}else{'Неизвестное устройство'}
          $state=if ($device.ConfigManagerErrorCode -eq 28) {'Нет драйвера'} elseif ($device.ConfigManagerErrorCode) {"Код $($device.ConfigManagerErrorCode)"} elseif (!$driver) {'Нет сведений'} elseif ($driver.IsSigned) {'Подписан'} else {'Проверить подпись'}
          $date=if ($driver.DriverDate){$driver.DriverDate.ToString('dd.MM.yyyy')}else{'Дата неизвестна'}
          Row $name $driver.DriverVersion "$($driver.DriverProviderName) · $($device.Manufacturer) · $date · $($driver.InfName)" $state
        }
        """;

    internal const string Software = """
        $keys=@('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*')
        foreach ($app in Get-ItemProperty -Path $keys -ErrorAction SilentlyContinue | Where-Object {$_.DisplayName -and $_.SystemComponent -ne 1} | Sort-Object DisplayName) {
          $size=if ($app.EstimatedSize) {'{0:0.#} МиБ' -f ([double]$app.EstimatedSize/1024)}else{'Размер неизвестен'}
          $date=if ($app.InstallDate -match '^\d{8}$') {$app.InstallDate -replace '^(\d{4})(\d{2})(\d{2})$','$3.$2.$1'}else{'Нет даты'}
          Row $app.DisplayName $app.DisplayVersion "$size · $date" $app.Publisher
        }
        """;

    internal const string Tasks = """
        foreach($task in Get-ScheduledTask | Where-Object {$_.TaskPath -notlike '\Microsoft\Windows\*'}) {
          $triggers=@($task.Triggers | Where-Object {$_.CimClass.CimClassName -in 'MSFT_TaskLogonTrigger','MSFT_TaskBootTrigger'})
          if ($triggers.Count) {Row $task.TaskName $task.State $task.TaskPath ($triggers.Delay -join ', ')}
        }
        """;

    internal const string Errors = """
        try {
          $events=Get-WinEvent -FilterHashtable @{LogName='System';Level=1,2;StartTime=(Get-Date).AddDays(-14)} -MaxEvents 500
          foreach($evt in $events) {
            $label=if ($evt.Id -eq 41 -and $evt.ProviderName -eq 'Microsoft-Windows-Kernel-Power') {'Внезапная перезагрузка'}
              elseif ($evt.Id -eq 6008 -and $evt.ProviderName -eq 'EventLog') {'Неожиданное отключение'}
              elseif ($evt.Id -eq 1001 -and $evt.ProviderName -eq 'Microsoft-Windows-WER-SystemErrorReporting') {'Сбой Windows / BSOD'}
              else {$evt.ProviderName}
            Row $label $evt.Id (($evt.Message -replace '\s+',' ').Trim()) ($evt.TimeCreated.ToString('dd.MM HH:mm'))
          }
        } catch { if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') {throw} }
        """;

    internal const string DriverLog = """
        $events=Get-WinEvent -FilterHashtable @{LogName='Microsoft-Windows-Kernel-PnP/Configuration';Id=400,410,411,420} -MaxEvents 200
        foreach($evt in $events) { Row $evt.ProviderName $evt.Id ($evt.Message -replace '\s+',' ') ($evt.TimeCreated.ToString('dd.MM HH:mm')) }
        """;

    internal static async Task<SystemRow[]> ReadAsync(string script, CancellationToken token)
    {
        string code = Header + "\n" + script + "\nConvertTo-Json -InputObject ($rows.ToArray()) -Compress -Depth 3";
        string encoded = Convert.ToBase64String(Encoding.Unicode.GetBytes(code));
        var result = await ProcessRunner.RunAsync(ProcessRunner.SystemTool(@"WindowsPowerShell\v1.0\powershell.exe"),
            ["-NoLogo", "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded], TimeSpan.FromSeconds(75), token, outputEncoding: Encoding.UTF8);
        if (result.ExitCode != 0)
            throw new InvalidOperationException("Windows не вернула данные. Проверьте доступ к службам WMI, журналам и PowerShell.");
        var readings = JsonSerializer.Deserialize<SystemReading[]>(result.Output.TrimStart('\uFEFF')) ?? [];
        return readings.Select(r => new SystemRow(r.Name, r.Value, r.Detail, r.Status)).ToArray();
    }

    internal static async Task<int> LaunchAsync(string executable, IEnumerable<string> arguments, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        var start = new ProcessStartInfo(executable) { UseShellExecute = false, WorkingDirectory = Environment.SystemDirectory };
        foreach (string argument in arguments) start.ArgumentList.Add(argument);
        using var process = Process.Start(start) ?? throw new InvalidOperationException("Не удалось запустить приложение.");
        // A Windows repair, installer or driver update must not be killed halfway through.
        await process.WaitForExitAsync(token);
        return process.ExitCode;
    }
}
