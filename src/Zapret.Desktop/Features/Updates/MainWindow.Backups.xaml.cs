using System.Windows;
using Microsoft.Win32;
using Zapret.Client.Backups;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private sealed record BackupRow(string Path, string Title);
    private BackupSnapshot? selectedBackup;
    private BackupStore Backups => new(paths.Root);

    private UIElement CreateBackupCenter()
    {
        var panel = backupCenter = new BackupCenter();
        panel.Create.Click += (_, _) => SaveOrImportBackup(import: false);
        panel.Import.Click += (_, _) => SaveOrImportBackup(import: true);
        panel.Export.Click += (_, _) =>
        {
            if (selectedBackup == null || busy || preview || !ready) return;
            var dialog = new SaveFileDialog
            {
                FileName = $"x2zapret-{selectedBackup.Created.ToLocalTime():yyyy-MM-dd-HHmmss}.json",
                Filter = "Резервная копия x2zapret (*.json)|*.json", AddExtension = true, OverwritePrompt = true
            };
            try
            {
                if (dialog.ShowDialog(this) != true) return;
                Backups.Export(selectedBackup, dialog.FileName);
                Log("Резервная копия экспортирована в JSON.");
                panel.Result.Text = "Копия экспортирована.";
            }
            catch (Exception error) { ShowError(UserMessages.Error(error)); }
        };
        panel.Restore.Click += async (_, _) => await RestoreBackupAsync();
        panel.History.SelectionChanged += (_, _) => ShowBackupDiff();
        panel.Compare.Click += (_, _) => ShowBackupDiff();
        panel.Loaded += (_, _) => RefreshBackupHistory((panel.History.SelectedItem as BackupRow)?.Path);
        RefreshMaintenanceControls();
        return panel;
    }

    private void SaveOrImportBackup(bool import)
    {
        if (backupCenter is not { } panel || busy || preview || !ready) return;
        try
        {
            var store = Backups;
            BackupSnapshot snapshot;
            if (import)
            {
                var dialog = new OpenFileDialog { Filter = "Резервная копия x2zapret (*.json)|*.json", CheckFileExists = true };
                if (dialog.ShowDialog(this) != true) return;
                snapshot = BackupArchive.Read(dialog.FileName);
            }
            else snapshot = store.Capture(settings);
            string path = store.Save(snapshot, import ? BackupReason.Imported : BackupReason.Manual);
            Log(import ? "Резервная копия импортирована. Настройки пока не изменены." : "Создана резервная копия настроек и списков.");
            RefreshBackupHistory(path);
            panel.Result.Text = import ? "Копия импортирована. Действующие настройки пока не изменены." : "Резервная копия создана.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }

    private void RefreshBackupHistory(string? selected = null)
    {
        if (backupCenter is not { } panel || preview || !ready) return;
        try
        {
            var entries = Backups.History().Select(path =>
            {
                string reason = Path.GetFileNameWithoutExtension(path).Split('-').ElementAtOrDefault(4) switch
                {
                    "BeforeUpdate" => "перед установкой", "BeforeRestore" => "перед восстановлением",
                    "Imported" => "импорт", _ => "вручную"
                };
                return new BackupRow(path, $"{File.GetLastWriteTime(path):dd.MM.yyyy HH:mm:ss} · {reason}");
            }).ToArray();
            panel.History.ItemsSource = entries;
            panel.History.SelectedItem = entries.FirstOrDefault(e => e.Path == selected) ?? entries.FirstOrDefault();
            if (entries.Length == 0) ShowBackupDiff();
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }

    private void ShowBackupDiff()
    {
        if (backupCenter is not { } panel) return;
        selectedBackup = null;
        panel.Compare.IsEnabled = panel.Export.IsEnabled = panel.Restore.IsEnabled = false;
        panel.Details.Text = "Создайте или импортируйте первую копию.";
        panel.Diff.Text = panel.Result.Text = "";
        if (panel.History.SelectedItem is not BackupRow row) return;
        try
        {
            var original = BackupArchive.Read(row.Path);
            var restored = BackupStore.Prepare(original, strategies, paths.AvailableFakes());
            var changes = BackupComparison.Changes(Backups.Capture(settings), restored);
            panel.Details.Text = $"x2zapret {original.Version} · {original.Created.ToLocalTime():dd.MM.yyyy HH:mm} · SHA-256 проверена";
            panel.Diff.Text = (original.Settings != restored.Settings
                ? "Некоторые параметры заменены доступными в этой версии. Ниже показан результат восстановления.\n" : "") +
                (changes.Count == 0 ? "Копия совпадает с сохранёнными данными." : string.Join(Environment.NewLine, changes));
            selectedBackup = original;
            panel.Export.IsEnabled = panel.Compare.IsEnabled = true;
            panel.Restore.IsEnabled = changes.Count > 0;
        }
        catch (Exception error)
        {
            panel.Details.Text = "Проверка копии не пройдена.";
            panel.Diff.Text = UserMessages.Error(error);
            panel.Compare.IsEnabled = true;
        }
    }

    private async Task RestoreBackupAsync()
    {
        if (!ready || preview || busy || selectedBackup == null || backupCenter is not { } panel) return;
        if (engine?.IsRunning != false || journal.Pending)
        {
            ShowError("Отключите обход и завершите восстановление предыдущей проверки перед заменой данных.");
            return;
        }
        var snapshot = selectedBackup;
        string startup = snapshot.Settings.Startup != settings.Startup
            ? "\nБудет изменена задача автозапуска x2zapret в Windows." : "";
        if (MessageBox.Show(this, "Восстановить настройки и четыре списка? Перед заменой будет создана копия текущих данных. " +
            "Несохранённые правки будут потеряны." + startup + "\n\nИспользуйте только копии из доверенного источника.",
            "Восстановление данных", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;
        await Execute(async token =>
        {
            string path = await Backups.RestoreAsync(snapshot, preferences, strategies, paths.AvailableFakes(),
                new StartupTaskManager().ApplyAsync, token, () => Log("Создана резервная копия перед восстановлением данных."));
            lists = new(paths.Lists);
            LoadUserList();
            LoadSettings();
            ConfigureConnectionMonitor();
            if (settings.AutoUpdate) updateTimer.Start(); else updateTimer.Stop();
            RefreshBackupHistory(path);
            panel.Result.Text = "Данные восстановлены. Для отмены выбрана копия прежних настроек.";
            Log("Настройки и списки восстановлены из резервной копии.");
        }, "Восстановление настроек и списков", writesSettings: true);
    }
}
