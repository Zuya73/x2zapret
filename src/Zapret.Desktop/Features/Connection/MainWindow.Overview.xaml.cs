using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private Strategy Selected => HomeStrategyPicker.SelectedItem as Strategy
        ?? throw new InvalidOperationException("Выберите профиль.");
    private void RefreshState()
    {
        if (engine == null) return;
        bool running = engine.IsRunning;
        ConnectionTitle.Text = running ? "Обход включён" : "Обход отключён";
        StateDot.Fill = running ? (Brush)FindResource("AccentBrush") : (Brush)FindResource("SubtleBrush");
        ConnectionDetail.Text = running ? "Чтобы проверить доступ, нажмите «Проверить Discord и YouTube»." : "Выберите профиль вручную или воспользуйтесь автоподбором.";
        ConnectButton.Content = running ? "Отключить обход" : "Включить обход";
        ServiceButton.Content = engine.OwnsService ? "Отключить фоновое подключение" : "Включить фоновое подключение";
        ServiceText.Text = engine.OwnsService ? "Служба Windows настроена. Обход может работать после выхода из x2zapret." :
            engine.ServiceInstalled ? "Найдена служба другой версии zapret. Проверьте её в «Диагностике»." : "Включите фоновое подключение, чтобы обход работал после выхода из x2zapret.";
        ActiveStrategyText.Text = "Текущий профиль: " + (running ? strategies.FirstOrDefault(x => x.Id == activeStrategy)?.Name ?? "служба Windows" : "—");
        if (tray != null) tray.Text = running ? "x2zapret · обход включён" : "x2zapret · остановлен";
        RenderConnectionHealth(running);
        if (pendingComponents != null)
            ConnectionDetail.Text = "Файл движка занят. Проверим его снова перед запуском обхода.";
        SetHeaderStatus(running ? "ОБХОД ВКЛЮЧЁН" : "ОБХОД ОТКЛЮЧЁН", running);
    }
    private async void Connect_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || engine == null || busy) return;
        await Execute(async token =>
        {
            if (engine.IsRunning) { connectionWanted = false; await engine.StopAsync(token); Log("Обход отключён."); }
            else
            {
                await EnsureEngineReadyAsync(token);
                await engine.StartAsync(Selected, settings, token); activeStrategy = Selected.Id; connectionWanted = true;
            }
        }, "Переключение режима обхода…");
    }

    private async void Service_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || engine == null) return;
        await Execute(async token =>
        {
            if (engine.OwnsService) { connectionWanted = false; await engine.RemoveServiceAsync(token); }
            else
            {
                await EnsureEngineReadyAsync(token);
                await engine.InstallServiceAsync(Selected, settings, token); activeStrategy = Selected.Id; connectionWanted = true;
            }
        }, "Настройка фонового подключения…");
    }

    private void HomeStrategy_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (HomeStrategyPicker.SelectedItem is not Strategy selected) return;
        StrategyDescription.Text = selected.Description + " · " + selected.Source;
        if (!ready || busy || restoringStrategySelection || settings.StrategyId == selected.Id) return;
        try { preferences.Commit(settings with { StrategyId = selected.Id }); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            restoringStrategySelection = true;
            try { HomeStrategyPicker.SelectedItem = strategies.FirstOrDefault(x => x.Id == settings.StrategyId); }
            finally { restoringStrategySelection = false; }
            ShowError(UserMessages.Error(error));
        }
    }
    private void ChooseStrategy_Click(object sender, RoutedEventArgs e)
    {
        if (StrategiesGrid.SelectedItem is Strategy selected)
        {
            HomeStrategyPicker.SelectedItem = selected;
            if (HomeStrategyPicker.SelectedItem is Strategy current && current.Id == selected.Id)
                StatusText.Text = "Выбран профиль: " + selected.Name;
        }
    }
    private async void CheckHome_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || preview) return;
        HomeCheckButton.IsEnabled = false; HomeCheckText.Text = "Проверяем…";
        try { await CheckConnectionAsync(manual: true); }
        finally { HomeCheckButton.IsEnabled = !busy; HomeCheckText.Text = "Проверить Discord и YouTube"; }
    }
    private async void CheckServices_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || preview) return;
        NetServicesButton.IsEnabled = false; NetServicesButton.Content = "Проверяем…";
        try { await CheckConnectionAsync(manual: true); }
        finally { NetServicesButton.IsEnabled = !busy; NetServicesButton.Content = "Проверить сейчас"; }
    }
    private void OpenNetworkTools_Click(object sender, RoutedEventArgs e) { SelectPage("Tools"); ShowExtendedTool("Network"); }
}
