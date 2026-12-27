using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using Zapret.Client.Workspace;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private readonly Dictionary<string, (FrameworkElement Element, string Name)> widgets = new();
    private Window? miniWindow;
    private TextBlock? miniSummary;
    private bool DashboardVisible => MonitorWidget.IsVisible && WindowState != WindowState.Minimized || miniWindow?.IsVisible == true;
    private void InitializeDashboard()
    {
        widgets.Add("live", (MonitorWidget, "Температуры, загрузка и сеть"));
        widgets.Add("drives", (DrivesWidget, "Свободное место на дисках"));
        widgets.Add("favorites", (FavoritesWidget, "Избранные инструменты"));
        widgets.Add("quick", (QuickCards, "Быстрые действия"));
        widgets.Add("profile", (ProfileWidget, "Профиль подключения"));
        widgets.Add("telegram", (TelegramWidget, "Telegram Desktop"));
        MonitorWidget.IsVisibleChanged += (_, _) => RefreshGraphClock();
        StateChanged += (_, _) => { if (Options.VisibleCards.Contains("live")) RefreshGraphClock(); };
        DrivesWidget.IsVisibleChanged += async (_, _) => { if (DrivesWidget.IsVisible) await RefreshDrivesAsync(); };
        ApplyWidgets();
    }

    private void ApplyWidgets()
    {
        WidgetStack.Children.Clear();
        foreach (var key in Options.VisibleCards)
        {
            var item = widgets[key].Element;
            item.Visibility = Visibility.Visible;
            WidgetStack.Children.Add(item);
        }
        UpdateFavoriteActions();
    }

    private void UpdateFavoriteActions()
    {
        FavoriteActions.Children.Clear();
        foreach (var id in Options.Favorites)
            FavoriteActions.Children.Add(ActionChip(ToolCatalog.Get(id).Title, () => OpenEntry(id)));
        FavoriteActions.Children.Add(ActionChip("Все инструменты", () => OpenCatalog(true)));
    }

    private async Task RefreshDrivesAsync()
    {
        DriveSummary.Text = "Проверяем свободное место…";
        try
        {
            var result = await Task.Run(() =>
            {
                var lines = new List<string>();
                var warnings = new List<string>();
                foreach (var d in DriveInfo.GetDrives())
                {
                    try
                    {
                        if (d.DriveType != DriveType.Fixed || !d.IsReady) continue;
                        long free = d.AvailableFreeSpace, size = d.TotalSize;
                        if (size <= 0) continue;
                        lines.Add($"{d.Name}   {free / 1073741824d:N1} из {size / 1073741824d:N1} ГиБ");
                        if (free < size * .05 && free < 10L * 1073741824) warnings.Add(d.Name);
                    }
                    catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { }
                }
                return (lines, warnings);
            });
            if (lifetime.IsCancellationRequested) return;
            DriveSummary.Text = result.lines.Count > 0 ? string.Join(Environment.NewLine, result.lines) : "Нет доступных локальных дисков.";
            foreach (string drive in result.warnings) Notify("Накопители", "На диске " + drive + " осталось меньше 5% свободного места.");
        }
        catch (Exception ex) { DriveSummary.Text = UserMessages.Error(ex); }
    }

    private UIElement CreateWidgetEditor()
    {
        var list = new StackPanel();
        var rows = new StackPanel();
        list.Children.Add(WorkspaceText("Перетащите название или используйте стрелки. Статус подключения всегда остаётся первым.", "Muted"));
        list.Children.Add(rows);
        void Change(WorkspaceOptions next)
        {
            if (!SaveWorkspace(next)) return;
            ApplyWidgets();
            Draw();
        }
        void Draw()
        {
            rows.Children.Clear();
            foreach (string id in Options.VisibleCards.Concat(WorkspaceOptions.Cards.Except(Options.VisibleCards)))
            {
                int index = Array.IndexOf(Options.VisibleCards, id);
                var row = new DockPanel { Margin = new Thickness(0, 12, 0, 0), AllowDrop = index >= 0 };
                var toggle = new CheckBox { IsChecked = index >= 0, Style = (Style)FindResource("Switch"), ToolTip = widgets[id].Name };
                toggle.Click += (_, _) => Change(Options with { VisibleCards = WorkspaceOptions.Toggle(Options.VisibleCards, id) });
                DockPanel.SetDock(toggle, Dock.Right);
                row.Children.Add(toggle);
                if (index >= 0)
                {
                    foreach (int dir in new[] { 1, -1 })
                    {
                        int target = index + dir;
                        var b = ActionChip(dir > 0 ? "↓" : "↑", () => Change(Options.Move(id, Options.VisibleCards[target])));
                        b.IsEnabled = target >= 0 && target < Options.VisibleCards.Length;
                        DockPanel.SetDock(b, Dock.Right); row.Children.Add(b);
                    }
                    row.Drop += (_, e) =>
                    {
                        if (e.Data is DataObject data && data.GetData("X2.Widget", false) is string source && widgets.ContainsKey(source))
                            Change(Options.Move(source, id));
                    };
                }
                var title = WorkspaceText(widgets[id].Name, "Muted");
                if (index >= 0)
                {
                    title.Cursor = Cursors.SizeAll;
                    Point? start = null;
                    title.MouseLeftButtonDown += (_, e) => start = e.GetPosition(title);
                    title.MouseMove += (_, e) =>
                    {
                        if (e.LeftButton != MouseButtonState.Pressed) start = null;
                        if (start is not Point origin || (e.GetPosition(title) - origin).Length < SystemParameters.MinimumVerticalDragDistance) return;
                        start = null;
                        DragDrop.DoDragDrop(title, new DataObject("X2.Widget", id), DragDropEffects.Move);
                    };
                }
                row.Children.Add(title);
                rows.Children.Add(row);
            }
        }
        Draw();
        var actions = new WrapPanel { Margin = new Thickness(0, 18, 0, 0) };
        actions.Children.Add(ActionChip("К обзору", () => SelectPage("Home"), true));
        actions.Children.Add(ActionChip("Исходный порядок", () => Change(Options with { VisibleCards = new WorkspaceOptions().VisibleCards })));
        list.Children.Add(actions);
        return new Border { Style = (Style)FindResource("Card"), Child = list };
    }

    private void RefreshDashboard(PcLiveSample live)
    {
        if (!DashboardVisible) return;
        var now = DateTimeOffset.UtcNow;
        var current = sensorHistory.Catalog.Where(s => sensorHistory.CurrentValue(s.Id, now).HasValue).ToArray();
        string Temp(SensorSeries? sensor) => sensor != null && sensorHistory.CurrentValue(sensor.Id, now) is double c ? $"{c:0} °C" : "—";
        string text = $"ЦП   {(live.CpuPercent is double p ? $"{p:0}%" : "—")}    ·    Память   {live.MemoryPercent:0}%\n" +
            $"CPU   {Temp(SensorTiles.CpuTemperature(current))}    ·    GPU   {Temp(SensorTiles.GpuTemperature(current))}\n" +
            $"↓ {live.ReceiveBytesPerSecond / 1048576:N2}    ↑ {live.SendBytesPerSecond / 1048576:N2} МиБ/с";
        LiveSummary.Text = text;
        if (miniSummary != null) miniSummary.Text = text;
    }

    private void Compact_Click(object sender, RoutedEventArgs e) => ShowCompactWindow();
    internal void ShowCompactWindow()
    {
        if (miniWindow != null) { miniWindow.Activate(); return; }
        var panel = new StackPanel { Margin = new Thickness(18) };
        var mini = new Window
        {
            Owner = this, Title = "x2zapret", Width = 328, SizeToContent = SizeToContent.Height,
            WindowStartupLocation = WindowStartupLocation.CenterOwner, ResizeMode = ResizeMode.NoResize,
            Content = panel, Topmost = Options.Pinned, Opacity = Options.Opacity
        };
        mini.SetResourceReference(BackgroundProperty, "BackgroundBrush");
        var status = WorkspaceText("", "Heading");
        status.SetBinding(TextBlock.TextProperty, new System.Windows.Data.Binding("Text") { Source = ConnectionTitle });
        panel.Children.Add(status);
        miniSummary = WorkspaceText("Ожидание показаний…", "Muted");
        panel.Children.Add(miniSummary);
        var connect = new Button { Style = (Style)FindResource("Primary"), Margin = new Thickness(0, 14, 0, 12) };
        connect.SetBinding(ContentControl.ContentProperty, new System.Windows.Data.Binding("Content") { Source = ConnectButton });
        connect.SetBinding(IsEnabledProperty, new System.Windows.Data.Binding("IsEnabled") { Source = ConnectButton });
        connect.Click += Connect_Click;
        panel.Children.Add(connect);
        var pin = new CheckBox { Content = "Поверх окон", IsChecked = mini.Topmost };
        pin.Click += (_, _) => mini.Topmost = pin.IsChecked == true;
        panel.Children.Add(pin);
        panel.Children.Add(WorkspaceText("Непрозрачность", "Muted"));
        var opacity = new Slider { Minimum = .5, Maximum = 1, Value = mini.Opacity, Margin = new Thickness(0, 6, 0, 14) };
        opacity.ValueChanged += (_, _) => mini.Opacity = opacity.Value;
        panel.Children.Add(opacity);
        panel.Children.Add(ActionChip("Развернуть клиент", mini.Close));
        miniWindow = mini;
        mini.IsVisibleChanged += (_, _) => { if (!lifetime.IsCancellationRequested) RefreshGraphClock(); };
        mini.Closed += (_, _) =>
        {
            miniWindow = null;
            miniSummary = null;
            if (forceExit || lifetime.IsCancellationRequested || !IsLoaded) return;
            SaveWorkspace(Options with { Pinned = mini.Topmost, Opacity = mini.Opacity });
            ShowFromTray();
            RefreshGraphClock();
        };
        mini.Show();
        if (!preview) Hide();
    }
}
