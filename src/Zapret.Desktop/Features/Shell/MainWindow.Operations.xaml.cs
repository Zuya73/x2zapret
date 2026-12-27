using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private async Task Execute(Func<CancellationToken, Task> action, string stage, bool writesSettings = false)
    {
        if (busy) return;
        InvalidateConnectionHealth();
        SetBusy(true, writesSettings);
        ErrorBanner.Visibility = Visibility.Collapsed;
        StatusText.Text = stage;
        operationCancellation = new CancellationTokenSource();
        try { await action(operationCancellation.Token); StatusText.Text = "Готово."; }
        catch (OperationCanceledException) { StatusText.Text = "Операция отменена."; Log("Операция отменена."); }
        catch (Exception error) { ShowError(UserMessages.Error(error)); LogError("ОШИБКА: " + error.Message); StatusText.Text = "Действие завершилось с ошибкой. Подробности в сообщении выше."; }
        finally
        {
            operationCancellation.Dispose(); operationCancellation = null;
            SetBusy(false);
            RefreshState();
            if (exitRequested) { forceExit = true; Close(); }
        }
    }

    private void SetBusy(bool value, bool writesSettings = false)
    {
        busy = value;
        if (value) { graphCancellation?.Cancel(); graphHardware.Stop(); }
        foreach (Control control in new Control[] { ConnectButton, ServiceButton, HomeStrategyPicker, StartTestsButton, TestModePicker,
            OnlySelectedCheck, ChooseStrategyButton, StrategiesGrid, ClearCacheButton, SaveSettingsButton,
            SaveListButton, UserListPicker, UpdateIpSetButton, UpdateHostsButton, RemoveHostsButton, CheckUpdatesButton,
            TimestampsButton, IpSetPicker, GameFilterPicker, TcpPortsBox, UdpPortsBox, DiscordFakePicker, GameFakePicker, TrayCheck, StartupSwitch, SaveStartupButton, AutoUpdateSwitch, SaveAutoUpdateButton, HomeCheckButton, NetServicesButton })
            control.IsEnabled = !value;
        // An async settings transaction commits a snapshot. Prevent concurrent preference edits from being lost.
        ThemePicker.IsEnabled = AdvancedToolsButton.IsEnabled = OverheatCheck.IsEnabled = !writesSettings;
        SaveSensorAlertButton.IsEnabled = !value;
        StartupConnectSwitch.IsEnabled = !value && StartupSwitch.IsChecked == true;
        CancelTestsButton.IsEnabled = false;
        ApplyRecommendedButton.IsEnabled = !value && lastSession?.RecommendedStrategyId != null;
        InstallUpdateButton.IsEnabled = !value && availableUpdate != null;
        CancelUpdateButton.IsEnabled = value && downloadingUpdate;
        Motion.To(OperationProgress, RangeBase.ValueProperty, 0, 0);
        OperationProgress.Visibility = value ? Visibility.Visible : Visibility.Collapsed;
        OperationProgress.IsIndeterminate = value;
        if (!value) ProgressCounter.Text = "";
        UpdateDiskControls();
        UpdateExtendedControls();
        UpdateDiagnosticControls();
        RefreshMaintenanceControls();
        SaveConnectionMonitorButton.IsEnabled = MonitorConnectionSwitch.IsEnabled = AutoReconnectSwitch.IsEnabled = !value;
    }
    private void ShowError(string text)
    {
        ErrorText.Text = text; ErrorBanner.Visibility = Visibility.Visible;
        Motion.To(ErrorBanner, UIElement.OpacityProperty, 1, 180, 0);
        Motion.To(Motion.Translation(ErrorBanner), TranslateTransform.YProperty, 0, 200, -5);
    }
    private void DismissError_Click(object sender, RoutedEventArgs e) => ErrorBanner.Visibility = Visibility.Collapsed;
}
