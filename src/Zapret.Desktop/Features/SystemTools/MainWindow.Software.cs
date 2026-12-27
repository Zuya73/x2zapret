using System.Text;
using Microsoft.Win32;
using Zapret.Core.SystemTools;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private static async Task<string> WinGetExecutable(CancellationToken token)
    {
        const string query = """
            $pkg=Get-AppxPackage -Name Microsoft.DesktopAppInstaller | Where-Object {$_.PublisherId -eq '8wekyb3d8bbwe'} | Select-Object -First 1
            if ($pkg) {Row 'WinGet' $pkg.InstallLocation}
            """;
        var package = (await WindowsInventory.ReadAsync(query, token)).FirstOrDefault();
        if (!string.IsNullOrWhiteSpace(package?.Value))
        {
            var directory = new DirectoryInfo(package.Value);
            string root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "WindowsApps");
            string program = Path.Combine(directory.FullName, "winget.exe");
            if (string.Equals(directory.Parent?.FullName, root, StringComparison.OrdinalIgnoreCase) &&
                directory.Name.StartsWith("Microsoft.DesktopAppInstaller_", StringComparison.OrdinalIgnoreCase) &&
                directory.Name.EndsWith("__8wekyb3d8bbwe", StringComparison.OrdinalIgnoreCase) && File.Exists(program))
                return program;
        }
        throw new InvalidOperationException("Не найден WinGet в составе «Установщика приложений» Microsoft. Установите или обновите его через Microsoft Store.");
    }

    private SystemPane SoftwareInventory()
    {
        var pane = new SystemPane(this, preview, lifetime.Token, "Установленные приложения",
            "Версии, размеры и даты берутся из реестра. Для обновления и удаления сначала получите список WinGet. Ctrl позволяет выбрать несколько пакетов. Изменения требуют подтверждения.",
            "Название", "Версия", "Размер и дата / ID", "Издатель / доступно");
        pane.Add("Программы", async token => pane.Show(await WindowsInventory.ReadAsync(WindowsInventory.Software, token), "Сведения зарегистрированных программ"));
        async Task ListAsync(bool upgrades, CancellationToken token)
        {
            string exe = await WinGetExecutable(token);
            var result = await ProcessRunner.RunAsync(exe, [upgrades ? "upgrade" : "list", "--source", "winget", "--disable-interactivity"],
                TimeSpan.FromMinutes(2), token, outputEncoding: Encoding.UTF8);
            if (result.ExitCode != 0)
                throw new InvalidOperationException($"WinGet вернул код 0x{result.ExitCode:X8}. Проверьте доступ к источнику winget и его условия в терминале.");
            var packages = SystemReport.Packages(result.Output, upgrades);
            pane.Show(packages.Select(p => new SystemRow(p.Name, p.Installed, p.Id, p.Available, p)),
                packages.Length == 0 ? "Нет распознанных пакетов. Проверьте результат в WinGet" : "Только пакеты с полным идентификатором WinGet");
        }
        pane.Add("Список WinGet", token => ListAsync(false, token));
        pane.Add("Доступные обновления", token => ListAsync(true, token));
        pane.Add("Экспорт WinGet", async token =>
        {
            var dialog = new SaveFileDialog { Filter = "Список WinGet|*.json", FileName = $"winget-{DateTime.Now:yyyyMMdd-HHmmss}.json" };
            if (dialog.ShowDialog(this) != true) { pane.Info = "Сохранение отменено."; return; }
            string exe = await WinGetExecutable(token);
            string temporary = Path.Combine(Path.GetDirectoryName(dialog.FileName)!, Guid.NewGuid().ToString("N") + ".json");
            try
            {
                int code = await WindowsInventory.LaunchAsync(exe, ["export", "--output", temporary, "--source", "winget"], token);
                if (code != 0 || !File.Exists(temporary))
                    throw new InvalidOperationException($"WinGet не создал список. Код завершения 0x{code:X8}.");
                using var json = System.Text.Json.JsonDocument.Parse(await File.ReadAllTextAsync(temporary, token));
                if (!json.RootElement.TryGetProperty("Sources", out _)) throw new InvalidDataException("Список WinGet повреждён.");
                File.Move(temporary, dialog.FileName, overwrite: true);
                pane.Info = "Сохранён список для winget import. Он содержит распознанные пакеты без личных настроек программ.";
            }
            finally { if (File.Exists(temporary)) File.Delete(temporary); }
        }, changes: true, cancellable: false);
        async Task Apply(bool remove, CancellationToken token)
        {
            var selected = pane.Selected.Select(x => x.Item).OfType<PackageEntry>().ToArray();
            if (selected.Length == 0 || !remove && selected.Any(p => p.Available.Length == 0))
            { pane.Info = remove ? "Выберите пакеты из списка WinGet." : "Выберите пакеты в доступных обновлениях."; return; }
            if (selected.Length > 25) { pane.Info = "Выберите до 25 пакетов за один раз."; return; }
            var commands = selected.Select(p => (Package: p, Args: SystemReport.PackageArguments(p.Id, remove))).ToArray();
            string action = remove ? "Удалить" : "Обновить";
            if (!pane.Confirm($"{action} выбранные программы через WinGet?\n\n{string.Join("\n", selected.Select(p => p.Id))}\n\n" +
                (remove ? "Могут быть удалены настройки и данные программ. " : "") + "Дождитесь завершения каждого установщика.")) return;
            string exe = await WinGetExecutable(token);
            var results = new List<SystemRow>();
            foreach (var (p, args) in commands)
            {
                if (results.Count > 0 && !pane.Confirm($"Продолжить? Следующий пакет — {p.Id}.")) break;
                pane.Info = $"{action} · {p.Id} · {results.Count + 1} из {commands.Length}";
                int exit = await WindowsInventory.LaunchAsync(exe, args, token);
                results.Add(new(p.Name, p.Installed, p.Id, exit == 0 ? "Выполнено" : $"Код 0x{exit:X8}"));
            }
            pane.Show(results, $"Завершено {results.Count} из {commands.Length}. Для проверки обновите список");
        }
        pane.Add("Обновить выбранные", token => Apply(false, token), changes: true, cancellable: false);
        pane.Add("Удалить выбранные", token => Apply(true, token), changes: true, cancellable: false);
        pane.Add("Найти остатки", async token =>
        {
            string name = pane.One.Name;
            if (name.Length < 3) { pane.Info = "Для поиска выберите программу с полным названием."; return; }
            var folders = await Task.Run(() =>
            {
                var result = new List<SystemRow>();
                foreach (var special in new[] { Environment.SpecialFolder.LocalApplicationData, Environment.SpecialFolder.ApplicationData,
                    Environment.SpecialFolder.CommonApplicationData, Environment.SpecialFolder.ProgramFiles, Environment.SpecialFolder.ProgramFilesX86 })
                {
                    token.ThrowIfCancellationRequested();
                    string folder = Environment.GetFolderPath(special);
                    if (folder.Length == 0) continue;
                    try
                    {
                        foreach (var candidate in new DirectoryInfo(folder).EnumerateDirectories())
                            if ((candidate.Attributes & FileAttributes.ReparsePoint) == 0 &&
                                candidate.Name.Contains(name, StringComparison.OrdinalIgnoreCase))
                                result.Add(new(candidate.Name, "Папка", candidate.FullName, "Проверить"));
                    }
                    catch (Exception error) when (error is IOException or UnauthorizedAccessException)
                    { result.Add(new(folder, "Пропущено", "Нет доступа", "Нет данных")); }
                }
                return result;
            }, token);
            pane.Show(folders, "Совпадение имени не подтверждает, что папку можно удалить. Файлы не изменялись");
        });
        SystemLink(pane, "Приложения Windows", "ms-settings:appsfeatures");
        return pane;
    }
}
