using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private void HeroLayout_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (!e.WidthChanged) return;
        bool compact = e.NewSize.Width < 584;
        if (compact == (Grid.GetRow(HeroActions) == 1)) return;

        Grid.SetRow(HeroActions, compact ? 1 : 0);
        Grid.SetColumn(HeroActions, compact ? 0 : 1);
        HeroEmblem.Margin = compact ? new Thickness(0, 12, 0, 12) : new Thickness(0, 12, 250, 12);
        HeroEmblem.HorizontalAlignment = compact ? HorizontalAlignment.Center : HorizontalAlignment.Right;
        HeroActions.Width = compact ? double.NaN : 224;
        HeroActions.Margin = compact ? new Thickness(0, 18, 0, 0) : new Thickness(24, 0, 0, 0);
        Grid.SetColumnSpan(AutoCard, compact ? 3 : 1);
        Grid.SetColumnSpan(ServiceCard, compact ? 3 : 1);
        Grid.SetColumn(ServiceCard, compact ? 0 : 2);
        Grid.SetRow(ServiceCard, compact ? 1 : 0);
    }

    private void Navigate_Click(object sender, RoutedEventArgs e)
    {
        SelectPage((sender as Button)?.Tag as string ?? "Home");
    }

    internal void SelectPage(string page)
    {
        if (!pages.TryGetValue(page, out var route)) throw new ArgumentOutOfRangeException(nameof(page));
        if (page == "Tools") _ = RefreshShutdownTimerAsync();
        pageTransitions.Select(route.Panel, route.Button, () =>
        {
            LibraryButton.Visibility = page == "Tools" ? Visibility.Visible : Visibility.Collapsed;
            HeaderStatus.Visibility = page == "Tools" ? Visibility.Collapsed : Visibility.Visible;
            (PageTitle.Text, PageSubtitle.Text) = page switch
            {
                "Tests" => ("Автоподбор", "Проверьте, какие профили подходят для вашей сети."),
                "Strategies" => ("Профили", "Выберите профиль для следующего запуска обхода."),
                "Diagnostics" => ("Диагностика", "Проверьте файлы обхода, службы Windows и доступ к сервисам."),
                "Settings" => ("Настройки", "Автозапуск, параметры обхода и обновления."),
                "Tools" => ("X2 Tools", "Система, сеть и игры. Поиск по Ctrl+K."),
                "Logs" => ("Журнал", "События и ошибки клиента."),
                _ => ("Обзор", "Управляйте обходом и проверяйте доступ к сервисам.")
            };
        });
    }
    private (string Text, bool Active) headerStatus = ("ПОДГОТОВКА", false);
    private void SetHeaderStatus(string text, bool active)
    {
        headerStatus = (text, active);
        HeaderStatusText.Text = text;
        HeaderStatusText.Foreground = (Brush)FindResource(active ? "AccentBrush" : "MutedBrush");
        HeaderStatusDot.Fill = (Brush)FindResource(active ? "AccentBrush" : "SubtleBrush");
        bypassActive = active;
        UpdateStatePulse();
    }

    private bool bypassActive;
    private Storyboard? statePulse;
    // A slow ring around the status dot while the bypass is running; it stops whenever it would not be seen.
    private void UpdateStatePulse()
    {
        bool animate = bypassActive && Motion.Enabled && StatePulse.IsVisible && WindowState != WindowState.Minimized;
        if (animate == (statePulse != null)) return;
        if (!animate)
        {
            statePulse!.Stop(StatePulse); statePulse.Remove(StatePulse); statePulse = null; StatePulse.Opacity = 0;
            return;
        }
        var pulse = new Storyboard { RepeatBehavior = RepeatBehavior.Forever, Duration = TimeSpan.FromSeconds(2.4) };
        Timeline.SetDesiredFrameRate(pulse, 30);
        var ease = new QuadraticEase { EasingMode = EasingMode.EaseOut };
        foreach (var (path, from, to) in new[] { ("Opacity", .45, 0.0),
            ("(UIElement.RenderTransform).(ScaleTransform.ScaleX)", 1.0, 2.6), ("(UIElement.RenderTransform).(ScaleTransform.ScaleY)", 1.0, 2.6) })
        {
            var animation = new DoubleAnimation(from, to, TimeSpan.FromSeconds(1.8)) { EasingFunction = ease };
            Storyboard.SetTarget(animation, StatePulse); Storyboard.SetTargetProperty(animation, new PropertyPath(path));
            pulse.Children.Add(animation);
        }
        pulse.Begin(StatePulse, true); statePulse = pulse;
    }

    // Brushes copied out of the palette in code are reapplied after a theme switch; XAML follows it on its own.
    private void ThemeChanged()
    {
        Motion.To(WindowFrame, OpacityProperty, 1, 170, .88);
        Motion.Refresh(this); pageTransitions.RefreshNavigation();
        if (engine == null) StateDot.Fill = (Brush)FindResource("SubtleBrush");
        SetHeaderStatus(headerStatus.Text, headerStatus.Active);
        RefreshState();
        foreach (var (name, verdict) in shownVerdicts.ToArray()) ShowVerdict(name, verdict);
        SensorPlot.InvalidateVisual();
    }

    private bool loadingTheme;
    private void ThemePicker_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (loadingTheme || ThemePicker.SelectedItem is not ComboBoxItem { Tag: string theme }) return;
        if (ready && !preview)
        {
            try { preferences.Commit(settings with { Theme = theme }); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                SelectThemePicker(settings.Theme);
                ShowError(UserMessages.Error(error));
                return;
            }
        }
        ThemeManager.Apply(theme);
    }
    private void SelectThemePicker(string theme)
    {
        loadingTheme = true;
        ThemePicker.SelectedItem = ThemePicker.Items.OfType<ComboBoxItem>().FirstOrDefault(i => (string)i.Tag == ThemeManager.Normalize(theme));
        loadingTheme = false;
    }

    private void UpdateWindowChrome()
    {
        bool maximized = WindowState == WindowState.Maximized;
        MaximizeButton.Content = maximized ? "\uE923" : "\uE922";
        MaximizeButton.ToolTip = maximized ? "Восстановить" : "Развернуть";
        WindowFrame.BorderThickness = new Thickness(maximized ? 0 : 1);
    }
    private void Minimize_Click(object sender, RoutedEventArgs e) => SystemCommands.MinimizeWindow(this);
    private void Maximize_Click(object sender, RoutedEventArgs e)
    { if (WindowState == WindowState.Maximized) SystemCommands.RestoreWindow(this); else SystemCommands.MaximizeWindow(this); }
    private void Close_Click(object sender, RoutedEventArgs e) => Close();
}
