using System.Diagnostics;
using System.Globalization;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Microsoft.Win32;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private bool extendedRunning, extendedInitialized;

    private void InitializeExtendedTools()
    {
        extendedInitialized = true;
        graphClock.Tick += async (_, _) => await SampleGraphAsync();
        SensorToolPanel.IsVisibleChanged += (_, _) => RefreshGraphClock();
        Closed += (_, _) => { graphClock.Stop(); graphCancellation?.Cancel(); graphHardware.Dispose(); };
        UpdateExtendedControls();
    }
    private void HideExtendedTools()
    {
        SensorToolPanel.Visibility = NetworkToolPanel.Visibility = SpaceToolPanel.Visibility = StartupToolPanel.Visibility = Visibility.Collapsed;
    }
    private Button? lastComputerTool, lastDiskTool;
    private bool advancedTools;
    // Four groups at the top level; "Компьютер" and "Диски" show their own sub-tools in the same row.
    private void HighlightTool(Button active)
    {
        ShowToolsView(StandardTools);
        bool computer = active == PcToolButton || active == SensorToolButton || active == StartupToolButton, disks = active == DiskToolButton || active == SpaceToolButton;
        if (computer) lastComputerTool = active;
        if (disks) lastDiskTool = active;
        foreach (var (button, selected) in new[] { (ComputerGroupButton, computer), (DisksGroupButton, disks), (NetworkToolButton, active == NetworkToolButton), (TimerToolButton, active == TimerToolButton) })
            button.Style = (Style)FindResource(selected ? "ChipActive" : "Chip");
        foreach (var button in new[] { PcToolButton, SensorToolButton, StartupToolButton, DiskToolButton, SpaceToolButton })
            button.Style = (Style)FindResource(button == active ? "SubChipActive" : "SubChip");
        ComputerSubTools.Visibility = computer ? Visibility.Visible : Visibility.Collapsed;
        DiskSubTools.Visibility = disks ? Visibility.Visible : Visibility.Collapsed;
    }
    private void ComputerGroup_Click(object sender, RoutedEventArgs e)
    {
        if (lastComputerTool == SensorToolButton) ShowExtendedTool("Sensors");
        else if (lastComputerTool == StartupToolButton) ShowStartupTool();
        else ShowPcTool();
    }
    private void DisksGroup_Click(object sender, RoutedEventArgs e)
    { if (lastDiskTool == SpaceToolButton) ShowExtendedTool("Space"); else ShowDiskTool(); }

    private void AdvancedTools_Click(object sender, RoutedEventArgs e)
    {
        if (ready && !preview)
        {
            try { preferences.Commit(settings with { AdvancedTools = !advancedTools }); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                LogError("Не удалось сохранить режим для опытных: " + error.Message);
                ShowError(UserMessages.Error(error));
                return;
            }
        }
        advancedTools = !advancedTools;
        ApplyAdvancedTools();
    }
    // Rarely needed options stay out of the way until the user asks for them; hidden options fall back to their defaults.
    private void ApplyAdvancedTools()
    {
        var visibility = advancedTools ? Visibility.Visible : Visibility.Collapsed;
        DiskAdvancedOptions.Visibility = QualityRouteCheck.Visibility = SpeedModePicker.Visibility = SensorCsvButton.Visibility = PcPrivateCheck.Visibility = visibility;
        AdvancedToolsButton.Style = (Style)FindResource(advancedTools ? "ChipActive" : "Chip");
        AdvancedToolsButton.ToolTip = advancedTools ? "Скрыть дополнительные настройки и инструменты" : "Показать дополнительные настройки и инструменты";
        if (!advancedTools)
        { QualityRouteCheck.IsChecked = false; PcPrivateCheck.IsChecked = false; DiskSizePicker.SelectedIndex = 1; DiskModePicker.SelectedIndex = 0; SpeedModePicker.SelectedIndex = 0; }
        UpdatePawnState();
    }

    private readonly Dictionary<string, Verdict?> shownVerdicts = new();
    private void ShowVerdict(string name, Verdict? verdict)
    {
        shownVerdicts[name] = verdict;
        var box = (Border)FindName(name + "Verdict");
        if (verdict == null) { box.Visibility = Visibility.Collapsed; return; }
        var badge = (Border)FindName(name + "VerdictBadge"); var icon = (TextBlock)FindName(name + "VerdictIcon");
        ((TextBlock)FindName(name + "VerdictTitle")).Text = verdict.Title;
        ((TextBlock)FindName(name + "VerdictDetail")).Text = verdict.Detail;
        bool good = verdict.Level == 0;
        badge.Background = good ? (Brush)FindResource("AccentBrush") : Brushes.Transparent;
        badge.BorderBrush = (Brush)FindResource(good ? "AccentBrush" : verdict.Level == 1 ? "FocusBrush" : "TextBrush");
        icon.Text = verdict.Level switch { 0 => "\uE73E", 1 => "\uE7BA", _ => "\uE711" };
        icon.Foreground = (Brush)FindResource(good ? "AccentForegroundBrush" : "TextBrush");
        bool appearing = box.Visibility != Visibility.Visible;
        box.Visibility = Visibility.Visible;
        if (appearing) Motion.To(box, UIElement.OpacityProperty, 1, 220, 0);
    }
    internal void ShowExtendedTool(string tool)
    {
        if (busy || diskBenchmarkRunning || pcExporting) return;
        HideExtendedTools(); PcInfoPanel.Visibility = ShutdownToolPanel.Visibility = DiskToolPanel.Visibility = Visibility.Collapsed;
        var panel = tool == "Sensors" ? SensorToolPanel : tool == "Network" ? NetworkToolPanel : SpaceToolPanel;
        var button = tool == "Sensors" ? SensorToolButton : tool == "Network" ? NetworkToolButton : SpaceToolButton;
        panel.Visibility = Visibility.Visible; HighlightTool(button); PageScroll.ScrollToTop();
        if (tool == "Network" && QualityGatewayPicker.ItemsSource == null)
        {
            try { QualityGatewayPicker.ItemsSource = NetworkTools.Gateways(); QualityGatewayPicker.SelectedIndex = 0; }
            catch (System.Net.NetworkInformation.NetworkInformationException e) { NetworkStageText.Text = e.Message; }
        }
        if (tool == "Network") RefreshDns();
        if (tool == "Space")
        {
            if (string.IsNullOrWhiteSpace(SpacePathBox.Text)) SpacePathBox.Text = Path.GetPathRoot(Environment.SystemDirectory)!;
            RefreshSpaceDrives();
        }
    }
    private void SelectExtendedTool_Click(object sender, RoutedEventArgs e)
    { if (sender is Button { Tag: string tool }) ShowExtendedTool(tool); }
    private void UpdateExtendedControls()
    {
        if (!extendedInitialized) return;
        foreach (var button in new[] { ComputerGroupButton, DisksGroupButton, PcToolButton, TimerToolButton, DiskToolButton, SensorToolButton, StartupToolButton, NetworkToolButton, SpaceToolButton })
            button.IsEnabled = !diskBenchmarkRunning && !extendedRunning;
        foreach (var button in new[] { FlushDnsButton, ResetNetworkButton, DnsCloudflareButton, DnsGoogleButton, DnsAutoButton })
            button.IsEnabled = !busy && !pcExporting;
        QualityStartButton.IsEnabled = SpeedStartButton.IsEnabled = SpaceStartButton.IsEnabled = !busy && !pcExporting;
        NetworkCancelButton.IsEnabled = SpeedCancelButton.IsEnabled = SpaceCancelButton.IsEnabled = extendedRunning;
        SpacePathBox.IsEnabled = SpaceBrowseButton.IsEnabled = SpaceParentButton.IsEnabled = !busy;
        QualityTargetBox.IsEnabled = QualityGatewayPicker.IsEnabled = QualityRouteCheck.IsEnabled = SpeedModePicker.IsEnabled = !busy;
        SaveNetworkButton.IsEnabled = !busy && (qualityReport != null || speedReport != null);
        SpaceOpenButton.IsEnabled = !busy;
        CleanupScanButton.IsEnabled = !busy;
        CleanupButton.IsEnabled = !busy && cleanupEstimatedAt.HasValue;
        foreach (var drive in SpaceDrivesPanel.Children.OfType<Button>()) drive.IsEnabled = !busy;
    }
    internal void PopulateExtendedPreview()
    {
        var now = DateTimeOffset.UtcNow;
        for (int i = 0; i < 90; i++) sensorHistory.Add(now.AddSeconds((i - 89) * 2), [new("/preview-cpu/0/temperature/0", "CPU · пример", "CPU Package", "Temperature", 52 + Math.Sin(i * .16) * 7 + Math.Cos(i * .4) * 2),
            new("/gpu-preview/0/temperature/0", "GPU · пример", "GPU Core", "Temperature", 77 + Math.Sin(i * .1) * 4), new("x2.cpu.load", "Компьютер", "Загрузка процессора", "Load", 24 + Math.Sin(i * .3) * 10),
            new("x2.memory.load", "Компьютер", "Загрузка памяти", "Load", 61)]);
        RenderSensorHistory(); SensorStatusText.Text = "Пример интерфейса · демонстрационные показатели";
        RenderSpeedReport(new(now, 487.6, 94.8, 18.2, 34.7, 31_000_000, 31_000_000, "Completed", ""));
        RenderQualityReport(new("1.1.1.1 · пример", [new(1, 18), new(2, 20), new(3, 19)], [new(1, 1), new(2, 2)], []));
        NetworkStageText.Text = "Пример интерфейса · демонстрационные показатели";
        ShowVerdict("Services", ToolVerdicts.Services(new(now, [new("Discord · пример", "Discord", true, 48, ""), new("YouTube · пример", "YouTube", true, 36, ""), new("Контроль", "Internet", true, 20, "")])));
    }
}
