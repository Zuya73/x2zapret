using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Data;
using Zapret.Client.Updates;
using Zapret.Core;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private UpdateCenter? updateCenter;
    private BackupCenter? backupCenter;
    private UpdatePreferences? updateOptions;
    private UpdatePreferences UpdateOptions => updateOptions ??= preview ? new() : UpdatePreferences.Load(paths.Root, LogError);

    private UIElement CreateMaintenanceTools(string id)
    {
        if (id == "backups") return CreateBackupCenter();
        if (id != "updates") throw new ArgumentOutOfRangeException(nameof(id));
        var panel = updateCenter = new UpdateCenter();
        panel.Installed.Text = $"Установлена версия {UpdateManifest.CurrentVersion.ToString(3)}";
        panel.Channel.SelectedIndex = (int)UpdateOptions.Channel;
        panel.Channel.SelectionChanged += (_, _) =>
        {
            if (panel.Channel.SelectedIndex < 0 || panel.Channel.SelectedIndex == (int)UpdateOptions.Channel) return;
            if (!SaveUpdateOptions(UpdateOptions with { Channel = (UpdateChannel)panel.Channel.SelectedIndex }))
            {
                panel.Channel.SelectedIndex = (int)UpdateOptions.Channel;
                return;
            }
            availableUpdate = null;
            InstallUpdateButton.IsEnabled = false;
            UpdateStatusText.Text = "Канал изменён. Нажмите «Проверить сейчас».";
            RefreshMaintenanceControls();
        };
        panel.Later.Click += (_, _) =>
        {
            var now = DateTimeOffset.UtcNow;
            SaveUpdateOptions(UpdateOptions with { DeferredUntil = UpdateOptions.IsDeferred(now) ? null : now.AddDays(1) });
            RefreshMaintenanceControls();
        };
        panel.Check.Click += CheckUpdates_Click;
        panel.Automatic.Click += (_, e) =>
        {
            AutoUpdateSwitch.IsChecked = panel.Automatic.IsChecked;
            SaveAutoUpdate_Click(panel.Automatic, e);
            AutoUpdateSwitch.IsChecked = settings.AutoUpdate;
            RefreshMaintenanceControls();
        };
        panel.ShowBackups.Click += (_, _) => OpenEntry("backups");
        panel.Install.Click += InstallUpdate_Click;
        panel.CancelDownload.Click += CancelUpdate_Click;
        panel.Releases.Click += Releases_Click;
        panel.Rollback.Click += async (_, _) => await FindRecoveryAsync(UpdateTarget.PreviousStable);
        panel.Repair.Click += async (_, _) => await FindRecoveryAsync(UpdateTarget.ReinstallStable);
        panel.Status.SetBinding(TextBlock.TextProperty, new Binding("Text") { Source = UpdateStatusText });
        panel.Amount.SetBinding(TextBlock.TextProperty, new Binding("Text") { Source = UpdateDownloadAmount });
        panel.Speed.SetBinding(TextBlock.TextProperty, new Binding("Text") { Source = UpdateDownloadSpeed });
        panel.Bar.SetBinding(RangeBase.ValueProperty, new Binding("Value") { Source = UpdateDownloadBar, Mode = BindingMode.OneWay });
        panel.Transfer.SetBinding(VisibilityProperty, new Binding("Visibility") { Source = UpdateDownloadPanel });
        panel.CancelDownload.SetBinding(IsEnabledProperty, new Binding("IsEnabled") { Source = CancelUpdateButton });
        panel.CancelDownload.SetBinding(VisibilityProperty, new Binding("Visibility") { Source = UpdateDownloadPanel });
        RefreshMaintenanceControls();
        return panel;
    }

    private bool SaveUpdateOptions(UpdatePreferences options)
    {
        if (!ready || preview || busy || checkingUpdate) return false;
        try { options.Save(paths.Root); updateOptions = options; return true; }
        catch (Exception error) { ShowError(error.Message); return false; }
    }

    private void RefreshMaintenanceControls()
    {
        if (backupCenter is { } backups) backups.IsEnabled = ready && !busy && !preview;
        if (updateCenter is not { } panel) return;
        bool enabled = ready && !preview && !busy && !checkingUpdate;
        panel.Automatic.IsChecked = settings.AutoUpdate;
        panel.Automatic.IsEnabled = panel.Channel.IsEnabled = panel.Check.IsEnabled =
            panel.Repair.IsEnabled = panel.Rollback.IsEnabled = enabled;
        panel.Install.IsEnabled = enabled && availableUpdate != null;
        bool deferred = UpdateOptions.IsDeferred(DateTimeOffset.UtcNow);
        panel.Later.IsEnabled = enabled && (settings.AutoUpdate || deferred);
        panel.Later.Content = deferred ? "Возобновить проверки" : "Отложить на сутки";
        string channel = UpdateOptions.Channel == UpdateChannel.Beta
            ? "Включены тестовые версии. В них возможны ошибки. " : "";
        panel.Schedule.Text = channel + (deferred
            ? $"Автопроверка отложена до {UpdateOptions.DeferredUntil!.Value.ToLocalTime():dd.MM HH:mm}. Вручную можно проверить сейчас."
            : settings.AutoUpdate ? "Автопроверка каждые 6 часов." : "Автопроверка отключена.");
        panel.Notes.Text = availableUpdate is { } update
            ? (update.IsPrerelease ? "Бета · " : "") + update.Tag + Environment.NewLine +
              (string.IsNullOrWhiteSpace(update.Notes) ? "Описание выпуска отсутствует." : update.Notes)
            : "";
    }

    private async Task FindRecoveryAsync(UpdateTarget target)
    {
        if (!ready || busy || preview || checkingUpdate) return;
        availableUpdate = null;
        AppUpdate? recovery = null;
        await Execute(async token =>
        {
            UpdateStatusText.Text = "Проверяем доступные установщики…";
            try
            {
                recovery = await UpdateClient.Shared.FindAsync(UpdateManifest.CurrentVersion, UpdateChannel.Stable, target, token);
                UpdateStatusText.Text = recovery == null
                    ? "Подходящего стабильного выпуска среди последних публикаций нет."
                    : $"Для восстановления доступна версия {recovery.Version.ToString(3)}.";
            }
            catch { UpdateStatusText.Text = "Не удалось проверить установщик для восстановления."; throw; }
        }, "Проверка выпусков");
        if (recovery != null && !lifetime.IsCancellationRequested)
            await InstallVersionAsync(recovery, target);
    }
}
