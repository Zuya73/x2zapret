using System.Windows;
using System.Windows.Controls;
using Zapret.Core;
using Validation = Zapret.Core.Validation;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private void LoadSettings()
    {
        HomeStrategyPicker.SelectedItem = strategies.FirstOrDefault(x => x.Id == settings.StrategyId) ?? strategies[0];
        IpSetPicker.SelectedIndex = (int)settings.IpSet; GameFilterPicker.SelectedIndex = (int)settings.GameFilter;
        TcpPortsBox.Text = settings.TcpPorts; UdpPortsBox.Text = settings.UdpPorts; TrayCheck.IsChecked = settings.MinimizeToTray;
        StartupSwitch.IsChecked = settings.Startup != StartupMode.Disabled;
        StartupConnectSwitch.IsChecked = settings.Startup == StartupMode.TrayAndConnect;
        StartupConnectSwitch.IsEnabled = StartupSwitch.IsChecked == true;
        AutoUpdateSwitch.IsChecked = settings.AutoUpdate;
        advancedTools = settings.AdvancedTools; ApplyAdvancedTools();
        OverheatCheck.IsChecked = settings.OverheatAlert;
        SelectThemePicker(settings.Theme); ThemeManager.Apply(settings.Theme);
        var fakes = paths.AvailableFakes();
        DiscordFakePicker.ItemsSource = fakes; GameFakePicker.ItemsSource = fakes;
        DiscordFakePicker.SelectedItem = fakes.Contains(settings.DiscordFake) ? settings.DiscordFake : fakes.FirstOrDefault();
        GameFakePicker.SelectedItem = fakes.Contains(settings.GameFake) ? settings.GameFake : fakes.FirstOrDefault();
    }

    private void StartupSwitch_Changed(object sender, RoutedEventArgs e)
    {
        if (StartupConnectSwitch == null) return;
        if (StartupSwitch.IsChecked != true) StartupConnectSwitch.IsChecked = false;
        StartupConnectSwitch.IsEnabled = !busy && StartupSwitch.IsChecked == true;
    }

    private async void SaveStartup_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy) return;
        var mode = StartupSwitch.IsChecked != true ? StartupMode.Disabled :
            StartupConnectSwitch.IsChecked == true ? StartupMode.TrayAndConnect : StartupMode.Tray;
        await Execute(async token =>
        {
            await CommitStartupAsync(settings with { Startup = mode }, token);
            Log(mode switch
            {
                StartupMode.Tray => "При входе в Windows x2zapret будет запускаться рядом с часами.",
                StartupMode.TrayAndConnect => "При входе в Windows x2zapret будет запускаться и включать обход.",
                _ => "Автозапуск приложения отключён."
            });
        }, "Сохранение автозапуска", writesSettings: true);
    }

    private async Task CommitStartupAsync(AppSettings next, CancellationToken token)
    {
        var previous = settings;
        var manager = new StartupTaskManager();
        try
        {
            await manager.ApplyAsync(next.Startup, token);
            preferences.Commit(next);
        }
        catch
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(30));
            await manager.ApplyAsync(previous.Startup, timeout.Token);
            throw;
        }
    }

    private async void SaveSettings_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || engine == null) return;
        await Execute(async token =>
        {
            var updated = settings with
            {
                IpSet = (IpSetMode)IpSetPicker.SelectedIndex, GameFilter = (GameFilterMode)GameFilterPicker.SelectedIndex,
                TcpPorts = Validation.Ports(TcpPortsBox.Text), UdpPorts = Validation.Ports(UdpPortsBox.Text),
                DiscordFake = DiscordFakePicker.SelectedItem as string ?? throw new InvalidOperationException("Выберите служебный пакет для Discord в дополнительных настройках."),
                GameFake = GameFakePicker.SelectedItem as string ?? throw new InvalidOperationException("Выберите служебный пакет для игр в дополнительных настройках."),
                MinimizeToTray = TrayCheck.IsChecked == true
            };
            var snapshot = await engine.CaptureAsync(token);
            if (snapshot.WasRunning)
            {
                await EnsureEngineReadyAsync(token);
                await ConnectionChange.ApplyAsync(engine, snapshot, ConnectionChange.RunningStrategy(snapshot, strategies),
                    settings, updated, () => preferences.Commit(updated), token);
            }
            else preferences.Commit(updated);
            Log("Настройки сохранены.");
        }, "Применение настроек", writesSettings: true);
    }

    private void UserList_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (!ready) return;
        try { LoadUserList(); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            UserListPicker.SelectedIndex = lists.Selected;
            ShowError(UserMessages.Error(error));
        }
    }
    private void LoadUserList()
    {
        if (UserListPicker.SelectedIndex != lists.Selected)
            UserListBox.Text = lists.Select(UserListPicker.SelectedIndex, UserListBox.Text);
    }

    private void SaveList_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || lists.Selected < 0 || lists.Selected != UserListPicker.SelectedIndex) return;
        try
        {
            UserListBox.Text = lists.Save(UserListBox.Text);
            StatusText.Text = "Список сохранён. Отключите и снова включите обход, чтобы применить изменения.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
}
