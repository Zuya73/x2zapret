using System.Windows;
using System.Windows.Controls;
using Zapret.Client.Workspace;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private readonly Queue<(DateTime At, string Category, string Message)> notices = new();
    private int unread;
    private TextBlock? noticeHistory;

    private TextBlock WorkspaceText(string text, string style) =>
        new() { Text = text, Style = (Style)FindResource(style), TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };

    private void CaptureNotice(string message, bool error)
    {
        if (preview || Dispatcher.HasShutdownStarted) return;
        string? category = error ? "Ошибки" :
            message.StartsWith("Датчики:", StringComparison.Ordinal) ? "Датчики" :
            message.StartsWith("Доступна версия", StringComparison.Ordinal) ? "Обновления" :
            message.Contains("резервн", StringComparison.OrdinalIgnoreCase) ? "Резервные копии" :
            message.StartsWith("X2 Tools", StringComparison.Ordinal) ? "Инструменты" : null;
        if (category != null) Dispatcher.InvokeAsync(() => Notify(category, message));
    }

    private void Notify(string category, string message)
    {
        if (Options.Muted.Contains(category) || lifetime.IsCancellationRequested) return;
        var now = DateTime.Now;
        if (notices.Any(x => x.Message == message && now - x.At < TimeSpan.FromMinutes(2))) return;
        if (notices.Count >= 100) notices.Dequeue();
        notices.Enqueue((now, category, message.Length > 800 ? message[..800] + "…" : message));
        if (noticeHistory?.IsVisible == true) RenderNotices();
        else
        {
            NoticesAction.Content = "\uEA8F";
            NoticesAction.SetResourceReference(ForegroundProperty, "AccentBrush");
            NoticesAction.ToolTip = $"Новые уведомления: {++unread}";
            NoticesAction.FontSize = 15;
        }
    }

    private void RenderNotices()
    {
        if (noticeHistory == null) return;
        noticeHistory.Text = notices.Count == 0 ? "За этот запуск уведомлений нет." :
            string.Join("\n\n", notices.Reverse().Select(n => $"{n.At:dd.MM HH:mm:ss}   ·   {n.Category}\n{n.Message}"));
        unread = 0;
        NoticesAction.ClearValue(ForegroundProperty);
        NoticesAction.ClearValue(FontSizeProperty);
        NoticesAction.ToolTip = "Уведомления";
    }

    private UIElement CreateNotices()
    {
        var list = new StackPanel();
        list.Children.Add(WorkspaceText("Показывать события", "Heading"));
        var toggles = new WrapPanel();
        foreach (var channel in WorkspaceOptions.Channels)
        {
            var box = new CheckBox { Content = channel, Margin = new Thickness(0, 0, 18, 12), IsChecked = !Options.Muted.Contains(channel) };
            box.Click += (_, _) =>
            {
                if (!SaveWorkspace(Options with { Muted = WorkspaceOptions.Toggle(Options.Muted, channel) }))
                    box.IsChecked = !Options.Muted.Contains(channel);
            };
            toggles.Children.Add(box);
        }
        list.Children.Add(toggles);
        var actions = new WrapPanel { Margin = new Thickness(0, 10, 0, 10) };
        actions.Children.Add(ActionChip("Открыть журнал", () => SelectPage("Logs")));
        actions.Children.Add(ActionChip("Очистить уведомления", () => { notices.Clear(); RenderNotices(); }));
        list.Children.Add(actions);
        noticeHistory = WorkspaceText("", "Muted");
        noticeHistory.IsVisibleChanged += (_, _) => { if (noticeHistory?.IsVisible == true) RenderNotices(); };
        list.Children.Add(noticeHistory);
        RenderNotices();
        return new Border { Style = (Style)FindResource("Card"), Child = list };
    }

    private void SkipWelcome_Click(object sender, RoutedEventArgs e) => DismissWelcome();
    private void DismissWelcome()
    {
        if (SaveWorkspace(Options with { Welcomed = true })) WelcomeHint.Visibility = Visibility.Collapsed;
    }

    private UIElement CreateWelcome()
    {
        var form = new StackPanel();
        form.Children.Add(WorkspaceText("С чего начать", "Heading"));
        form.Children.Add(WorkspaceText("На странице «Обзор» можно управлять подключением. По Ctrl+K откроется поиск. Нажмите звезду рядом с инструментом, чтобы добавить его в избранное.", "Muted"));
        var themes = new WrapPanel { Margin = new Thickness(0, 16, 0, 12) };
        foreach (var (label, theme) in new[] { ("Тёмная", "Dark"), ("Светлая", "Light"), ("Как в Windows", "System") })
            themes.Children.Add(ActionChip(label, () =>
            {
                if (ThemePicker.IsEnabled) ThemePicker.SelectedItem = ThemePicker.Items.OfType<ComboBoxItem>().First(x => (string)x.Tag == theme);
            }));
        form.Children.Add(themes);
        var startup = new CheckBox { Content = "Запускать вместе с Windows", IsChecked = settings.Startup != StartupMode.Disabled };
        var minimize = new CheckBox { Content = "При закрытии сворачивать в трей", IsChecked = settings.MinimizeToTray };
        form.Children.Add(startup); form.Children.Add(minimize);
        var actions = new WrapPanel { Margin = new Thickness(0, 16, 0, 0) };
        var apply = new Button { Content = "Сохранить и продолжить", Style = (Style)FindResource("ChipActive") };
        apply.IsEnabled = ready && !preview;
        apply.Click += async (_, _) =>
        {
            if (busy || !ready) return;
            var mode = startup.IsChecked == true ? settings.Startup == StartupMode.Disabled ? StartupMode.Tray : settings.Startup : StartupMode.Disabled;
            var next = settings with { Startup = mode, MinimizeToTray = minimize.IsChecked == true };
            bool applied = false;
            apply.IsEnabled = false;
            await Execute(async token =>
            {
                if (next.Startup == settings.Startup) preferences.Commit(next);
                else await CommitStartupAsync(next, token);
                applied = true;
            }, "Сохраняем настройки", writesSettings: true);
            apply.IsEnabled = true;
            if (!applied || lifetime.IsCancellationRequested) return;
            StartupSwitch.IsChecked = mode != StartupMode.Disabled;
            StartupConnectSwitch.IsChecked = mode == StartupMode.TrayAndConnect;
            TrayCheck.IsChecked = next.MinimizeToTray;
            DismissWelcome();
            OpenEntry("dashboard");
        };
        actions.Children.Add(apply);
        actions.Children.Add(ActionChip("Пропустить", () => { DismissWelcome(); SelectPage("Home"); }));
        form.Children.Add(actions);
        form.Children.Add(WorkspaceText("Тема применяется сразу. На следующем шаге можно выбрать карточки обзора.", "Muted"));
        return new Border { Style = (Style)FindResource("Card"), Child = form };
    }
}
