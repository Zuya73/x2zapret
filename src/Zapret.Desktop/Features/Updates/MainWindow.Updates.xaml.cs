using Forms = System.Windows.Forms;
using System.Diagnostics;
using System.Windows;
using System.Windows.Controls.Primitives;
using System.Windows.Threading;
using Zapret.Core;
using Zapret.Client.Backups;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private readonly DispatcherTimer updateTimer = new() { Interval = TimeSpan.FromHours(6) };
    private readonly UpdateManager updates = new();
    private AppUpdate? availableUpdate;
    private bool checkingUpdate, downloadingUpdate;
    private async void CheckUpdates_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy) return;
        if (checkingUpdate)
        {
            StatusText.Text = "Проверка обновлений уже выполняется.";
            return;
        }
        await Execute(token => CheckUpdatesCoreAsync(token, automatic: false), "Проверка обновлений");
    }

    private async Task CheckAutomaticUpdatesAsync()
    {
        if (!ready || busy || !settings.AutoUpdate || lifetime.IsCancellationRequested || UpdateOptions.IsDeferred(DateTimeOffset.UtcNow)) return;
        try { await CheckUpdatesCoreAsync(lifetime.Token, automatic: true); }
        catch (OperationCanceledException) { }
        catch (Exception error) { LogError("Не удалось автоматически проверить обновления: " + error.Message); }
    }

    private async Task CheckUpdatesCoreAsync(CancellationToken token, bool automatic)
    {
        if (checkingUpdate) return;
        checkingUpdate = true;
        RefreshMaintenanceControls();
        if (!automatic) UpdateStatusText.Text = "Проверяем обновления на GitHub…";
        try
        {
            var update = await UpdateClient.Shared.FindAsync(UpdateManifest.CurrentVersion, UpdateOptions.Channel, UpdateTarget.Upgrade, token);
            if (!CanShowResult()) return;
            bool newVersionFound = update != null && update.Tag != availableUpdate?.Tag;
            availableUpdate = update;
            UpdateStatusText.Text = update == null ? "У вас последняя доступная версия: " + UpdateManifest.CurrentVersion.ToString(3) + "." :
                $"Доступна версия {update.Version.ToString(3)}{(update.IsPrerelease ? " (бета)" : "")} · {update.Size / 1048576.0:F1} МиБ.";
            InstallUpdateButton.IsEnabled = !busy && update != null;
            Log(UpdateStatusText.Text);
            if (automatic && newVersionFound && update != null && !Options.Muted.Contains("Обновления"))
                tray?.ShowBalloonTip(7000, "Обновление x2zapret", "Доступна версия " + update.Version.ToString(3) + ". Откройте настройки, чтобы установить её.", Forms.ToolTipIcon.Info);
        }
        catch (Exception error) when (error is not OperationCanceledException && CanShowResult())
        {
            UpdateStatusText.Text = availableUpdate is { } known
                ? $"Не удалось проверить обновления. Ранее найдена версия {known.Version.ToString(3)}."
                : "Не удалось проверить обновления на GitHub. Попробуйте ещё раз.";
            throw;
        }
        finally { checkingUpdate = false; RefreshMaintenanceControls(); }

        bool CanShowResult() => !lifetime.IsCancellationRequested && !downloadingUpdate && (!automatic || settings.AutoUpdate);
    }

    private void SaveAutoUpdate_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy) return;
        try
        {
            var updated = settings with { AutoUpdate = AutoUpdateSwitch.IsChecked == true };
            preferences.Commit(updated);
            if (settings.AutoUpdate) { updateTimer.Start(); _ = CheckAutomaticUpdatesAsync(); }
            else updateTimer.Stop();
            RefreshMaintenanceControls();
            StatusText.Text = settings.AutoUpdate ? "Автоматическая проверка обновлений включена." : "Автоматическая проверка обновлений отключена.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }

    private void CancelUpdate_Click(object sender, RoutedEventArgs e)
    {
        CancelUpdateButton.IsEnabled = false;
        UpdateStatusText.Text = "Отменяем загрузку…";
        operationCancellation?.Cancel();
    }

    internal void RenderUpdateProgress(DownloadProgress progress, double bytesPerSecond)
    {
        Motion.To(UpdateDownloadBar, RangeBase.ValueProperty, progress.Percentage, 220);
        Motion.To(OperationProgress, RangeBase.ValueProperty, progress.Percentage, 220);
        ProgressCounter.Text = $"{progress.Percent}%";
        UpdateDownloadAmount.Text = $"{progress.Percent}% · {progress.Received / 1048576d:0.0} из {progress.Total / 1048576d:0.0} МиБ";
        UpdateDownloadSpeed.Text = bytesPerSecond >= 1048576 ? $"{bytesPerSecond / 1048576:0.0} МиБ/с" :
            bytesPerSecond >= 1024 ? $"{bytesPerSecond / 1024:0.0} КиБ/с" : $"{bytesPerSecond:0} Б/с";
    }

    private async void InstallUpdate_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || availableUpdate is not { } update) return;
        await InstallVersionAsync(update, UpdateTarget.Upgrade);
    }

    private async Task InstallVersionAsync(AppUpdate update, UpdateTarget target)
    {
        if (!ready || busy || checkingUpdate || preview) return;
        string action = target switch
        {
            UpdateTarget.PreviousStable => "Вернуться к версии",
            UpdateTarget.ReinstallStable => "Переустановить версию",
            _ => update.IsPrerelease ? "Установить тестовую версию" : "Установить версию"
        };
        if (MessageBox.Show(this, $"{action} {update.Version.ToString(3)} ({update.Size / 1048576d:F1} МиБ)?\n\n" +
            "Перед запуском мастера будет создана копия сохранённых настроек и списков. Несохранённые правки будут потеряны. " +
            "Программа закроется, обход временно остановится. Для замены версии выберите ту же папку.",
            "Обновление x2zapret", MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No) != MessageBoxResult.Yes) return;
        downloadingUpdate = true;
        try
        {
            await Execute(async token =>
            {
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
                timeout.CancelAfter(TimeSpan.FromMinutes(10));
                OperationProgress.IsIndeterminate = false; OperationProgress.Maximum = 100;
                Motion.To(UpdateDownloadBar, RangeBase.ValueProperty, 0, 0);
                UpdateDownloadPanel.Visibility = Visibility.Visible;
                UpdateStatusText.Text = "Подключаемся к GitHub…";
                var latest = new DownloadProgress(0, update.Size);
                RenderUpdateProgress(latest, 0);
                var transfer = Stopwatch.StartNew();
                var rate = new DownloadRate();
                var ticker = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
                ticker.Tick += (_, _) =>
                {
                    if (token.IsCancellationRequested) return;
                    RenderUpdateProgress(latest, rate.Sample(latest.Received, transfer.Elapsed));
                    if (latest.Received > 0) UpdateStatusText.Text = latest.Received == latest.Total ?
                        "Проверяем установщик…" : "Скачиваем установщик…";
                };
                var progress = new Progress<DownloadProgress>(p => latest = p);
                ticker.Start();
                try
                {
                    string installer = await Task.Run(() => updates.DownloadAsync(update, paths, progress, timeout.Token), timeout.Token);
                    token.ThrowIfCancellationRequested();
                    ticker.Stop();
                    RenderUpdateProgress(new(update.Size, update.Size), rate.Sample(update.Size, transfer.Elapsed));
                    CancelUpdateButton.IsEnabled = false;
                    UpdateStatusText.Text = "Сохраняем настройки и списки…";
                    var store = new BackupStore(paths.Root);
                    var current = settings;
                    string copy = await Task.Run(() => store.Save(store.Capture(current), BackupReason.BeforeUpdate), timeout.Token);
                    Log($"Создана резервная копия перед установкой версии {update.Version.ToString(3)}.");
                    RefreshBackupHistory(copy);
                    using var verified = await UpdateDownloader.OpenVerifiedAsync(installer, update, timeout.Token);
                    timeout.Token.ThrowIfCancellationRequested();
                    UpdateStatusText.Text = "Установщик проверен. Открываем мастер установки…";
                    // The installer waits for this process and records the service state before stopping it.
                    var launch = new ProcessStartInfo(installer) { UseShellExecute = true };
                    launch.ArgumentList.Add("/UPDATEPID=" + Environment.ProcessId);
                    using var child = Process.Start(launch) ?? throw new InvalidOperationException("Не удалось запустить установщик.");
                    exitRequested = true; forceExit = true;
                }
                catch (OperationCanceledException) when (token.IsCancellationRequested)
                {
                    UpdateStatusText.Text = "Загрузка отменена.";
                    throw;
                }
                catch (OperationCanceledException)
                {
                    UpdateStatusText.Text = "Истекло время загрузки. Попробуйте ещё раз.";
                    throw new TimeoutException(UpdateStatusText.Text);
                }
                catch
                {
                    UpdateStatusText.Text = "Не удалось подготовить обновление. Подробности в сообщении об ошибке.";
                    throw;
                }
                finally
                {
                    ticker.Stop();
                    if (!exitRequested || token.IsCancellationRequested) UpdateDownloadPanel.Visibility = Visibility.Collapsed;
                }
            }, "Загрузка обновления", writesSettings: true);
        }
        finally { downloadingUpdate = false; CancelUpdateButton.IsEnabled = false; }
    }
}
