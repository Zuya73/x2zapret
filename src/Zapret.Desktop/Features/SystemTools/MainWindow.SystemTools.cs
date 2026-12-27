using System.Diagnostics;
using System.Windows;
using Zapret.Core;
using Zapret.Core.SystemTools;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    internal async Task RunSystemAction(SystemPane panel, string label, CancellationTokenSource source,
        Func<CancellationToken, Task> action)
    {
        if (!CanChangeTool()) { panel.Info = "Дождитесь завершения предыдущего действия."; return; }
        await Execute(async token =>
        {
            using var registration = token.Register(source.Cancel);
            string prefix = "X2 Tools · " + label;
            try
            {
                await action(source.Token);
                Log(prefix + " · действие завершено.");
            }
            catch (OperationCanceledException) { panel.Info = "Действие остановлено. Уже выполненные изменения сохраняются."; throw; }
            catch (Exception error)
            {
                panel.Info = UserMessages.Error(error);
                LogError(prefix + " · ошибка " + error.GetType().Name);
            }
        }, "X2 Tools · " + label);
    }

    private UIElement CreateSystemTools(string id) => id switch
    {
        "pc-health" => SystemHealth(),
        "smart" => StorageHealth(),
        "cleanup" => ReviewFiles(false),
        "duplicates" => ReviewFiles(true),
        "software" => SoftwareInventory(),
        "drivers" => DriverInventory(),
        "startup" => StartupInventory(),
        "recovery" => WindowsRecovery(),
        _ => throw new ArgumentOutOfRangeException(nameof(id))
    };

    private void SystemLink(SystemPane pane, string text, string target) =>
        pane.Add(text, _ =>
        {
            Process.Start(new ProcessStartInfo(target.StartsWith("ms-settings:", StringComparison.Ordinal)
                ? target : ProcessRunner.SystemTool(target)) { UseShellExecute = true })?.Dispose();
            pane.Info = "Открыто окно Windows.";
            return Task.CompletedTask;
        }, changes: true, cancellable: false);

    private static void SystemCommand(SystemPane pane, string label, string file, string[] args, string explanation)
    {
        pane.Add(label, async token =>
        {
            if (!pane.Confirm($"{explanation}\n\n{file} {string.Join(' ', args)}\n\nЗапустить эту команду в отдельном окне?")) return;
            pane.Info = "Дождитесь завершения работы в отдельном окне Windows.";
            int code = await WindowsInventory.LaunchAsync(ProcessRunner.SystemTool(file), args, token);
            pane.Info = CommandStatus(label, code);
        }, changes: true, cancellable: false);
    }

    private static string CommandStatus(string action, int code) => code switch
    {
        0 => $"{action} · команда завершена с кодом 0.",
        3010 => $"{action} · для завершения перезагрузите компьютер вручную.",
        _ => $"{action} · код завершения {code} (0x{code:X8}). Проверьте журнал Windows."
    };

    private SystemPane SystemHealth()
    {
        var pane = new SystemPane(this, preview, lifetime.Token, "Быстрая проверка",
            "Снимок системы без изменений. Температура ACPI относится к термозоне платы. Для отдельных датчиков CPU и GPU откройте «Датчики».");
        pane.Add("Проверить компьютер", async token =>
        {
            var data = (await WindowsInventory.ReadAsync(WindowsInventory.Health, token)).ToList();
            try
            {
                var startup = await Task.Run(StartupPrograms.List, token);
                data.Add(new("Автозагрузка", $"Включено {startup.Count(s => s.Enabled)} из {startup.Count}", "Программы из реестра и папок автозагрузки"));
            }
            catch (Exception error) when (error is UnauthorizedAccessException or IOException or System.Security.SecurityException)
            { data.Add(new("Автозагрузка", "Недоступно", UserMessages.Error(error))); }
            try
            {
                using var hardware = new NativeHardwareClient(timeout: TimeSpan.FromSeconds(15));
                var frame = await hardware.SampleAsync(token);
                foreach (var result in ThermalReport.Evaluate(frame.Readings))
                {
                    data.Add(new("Температура · " + result.Device, result.Celsius is double t ? $"{t:0.#} °C" : "Нет данных",
                        result.Hot ? "Снизьте нагрузку и проверьте охлаждение." : result.Source ?? "Датчик недоступен",
                        result.Hot ? "Высокая температура" : ""));
                    if (result.Hot) Notify("Датчики", $"{result.Device} · {result.Celsius:0.#} °C. Проверьте охлаждение.");
                }
                foreach (var flag in frame.Readings.Where(ThermalReport.IsThrottleFlag))
                    data.Add(new(flag.Device, "Троттлинг", flag.Name, "Проверьте охлаждение"));
            }
            catch (Exception ex) when (ex is IOException or TimeoutException or InvalidOperationException or
                UnauthorizedAccessException or System.ComponentModel.Win32Exception or InvalidDataException or System.Text.Json.JsonException)
            { data.Add(new("Датчики CPU и GPU", "Нет данных", UserMessages.Error(ex))); }
            pane.Show(data, "Моментальные показания Windows и датчиков");
        });
        foreach (var (title, id) in new[] { ("Датчики", "sensors"), ("Сведения о ПК", "pc"), ("Состояние дисков", "smart"), ("Журнал ошибок", "recovery") })
            pane.Add(title, _ => { Dispatcher.BeginInvoke(() => OpenEntry(id)); pane.Info = "Раздел открыт."; return Task.CompletedTask; });
        return pane;
    }

    private SystemPane StorageHealth()
    {
        string history = Path.Combine(paths.Root, "smart-history.json");
        var pane = new SystemPane(this, preview, lifetime.Token, "Показатели накопителей",
            "Контроллеры передают разные наборы показателей. Для NVMe дополнительно читается журнал SMART. До 30 последних снимков хранятся на этом ПК без серийных номеров.",
            "Накопитель", "Показатель", "Значение", "Источник");
        pane.Add("Проверить диски", async token =>
        {
            var raw = await WindowsInventory.ReadAsync(WindowsInventory.Drives, token);
            var data = new List<SystemRow>();
            foreach (var row in raw)
            {
                if (row.Status != "NVME_LOG") { data.Add(row); continue; }
                if (!int.TryParse(row.Detail, out int number)) continue;
                var log = await Task.Run(() => NvmeLog.Read(number), token);
                void Add(string name, string value) => data.Add(new(row.Name, name, value, "NVMe SMART"));
                if (log == null) { Add("Журнал NVMe", "Контроллер не предоставил данные"); continue; }
                if (log.Warning != 0 || log.Wear >= 100)
                    Notify("Накопители", row.Name + " · проверьте SMART и резервную копию данных.");
                Add("Критические флаги", log.Warning == 0 ? "Нет" : $"0x{log.Warning:X2} · проверьте резервную копию");
                if (log.Celsius.HasValue) Add("Температура", $"{log.Celsius} °C");
                Add("Износ", $"{log.Wear} %");
                Add("Записано", log.Written);
                Add("Включений", log.PowerCycles.ToString());
                Add("Часы работы", log.Hours.ToString());
                Add("Ошибки носителя", log.MediaErrors.ToString());
            }
            pane.Show(data, "Отсутствующие показатели не считаются нулевыми");
            if (preview || data.Count == 0) return;
            try
            {
                var snapshots = AtomicFile.ReadJson<DriveSnapshot[]>(history) ?? [];
                var next = new DriveSnapshot(DateTimeOffset.Now, data.Select(r => new SystemReading(r.Name, r.Value, r.Detail, r.Status)).ToArray());
                AtomicFile.WriteJson(history, snapshots.Prepend(next).Take(30).ToArray());
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or System.Text.Json.JsonException)
            { pane.Info = "Показатели получены, но историю сохранить не удалось. " + UserMessages.Error(error); }
        });
        pane.Add("История снимков", _ =>
        {
            var snapshots = AtomicFile.ReadJson<DriveSnapshot[]>(history) ?? [];
            pane.Show(snapshots.Where(s => s?.Values != null).SelectMany(s => s.Values.Select(x =>
                new SystemRow(x.Name, x.Value, x.Detail, $"{s.At:dd.MM.yy HH:mm} · {x.Status}"))), "История по модели и номеру диска в Windows");
            return Task.CompletedTask;
        });
        return pane;
    }

    private sealed record DriveSnapshot(DateTimeOffset At, SystemReading[] Values);

    private SystemPane WindowsRecovery()
    {
        var pane = new SystemPane(this, preview, lifetime.Token, "Проверка и восстановление",
            "События за последние 14 дней. В поиске укажите BSOD или номер события. Перед исправлением сохраните документы и создайте точку восстановления. Команды запускаются отдельно, автоматической перезагрузки нет.",
            "Событие", "Код", "Описание", "Время");
        pane.Add("Системные ошибки", async token => pane.Show(await WindowsInventory.ReadAsync(WindowsInventory.Errors, token), "До 500 критических событий и ошибок"));
        pane.Add("Сбои и BSOD", async token => pane.Show((await WindowsInventory.ReadAsync(WindowsInventory.Errors, token))
            .Where(x => x.Name is "Внезапная перезагрузка" or "Неожиданное отключение" or "Сбой Windows / BSOD"), "Среди последних 500 ошибок"));
        SystemCommand(pane, "Проверить системные файлы", "sfc.exe", ["/verifyonly"], "SFC проверит файлы Windows без ремонта.");
        SystemCommand(pane, "Проверить образ", "dism.exe", ["/Online", "/Cleanup-Image", "/ScanHealth"], "DISM проверит хранилище компонентов Windows.");
        SystemCommand(pane, "Исправить образ", "dism.exe", ["/Online", "/Cleanup-Image", "/RestoreHealth"], "DISM может загрузить компоненты и заменить повреждённые системные файлы.");
        SystemCommand(pane, "Исправить файлы", "sfc.exe", ["/scannow"], "SFC заменит повреждённые файлы Windows.");
        SystemLink(pane, "Создать точку восстановления", "SystemPropertiesProtection.exe");
        SystemLink(pane, "Восстановление системы", "rstrui.exe");
        SystemLink(pane, "Центр обновления Windows", "ms-settings:windowsupdate");
        SystemLink(pane, "Журнал событий", "eventvwr.msc");
        return pane;
    }
}
