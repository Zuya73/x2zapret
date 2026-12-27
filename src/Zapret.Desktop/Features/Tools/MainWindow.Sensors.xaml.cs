using System.Globalization;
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
    private readonly SensorHistory sensorHistory = new();
    private readonly SensorAlertPolicy sensorAlerts = new();
    private readonly NativeHardwareClient graphHardware = new();
    private readonly PcLiveMonitor graphLive = new();
    private readonly DispatcherTimer graphClock = new() { Interval = TimeSpan.FromSeconds(2) };
    private CancellationTokenSource? graphCancellation;
    private bool graphSampling, graphRecording;
    private string graphDriverNote = "";
    private void RefreshGraphClock()
    {
        if (!extendedInitialized || preview) return;
        if (graphRecording || SensorToolPanel.IsVisible || DashboardVisible) { graphClock.Start(); _ = SampleGraphAsync(); }
        else { graphClock.Stop(); graphCancellation?.Cancel(); graphHardware.Stop(); }
    }
    private async Task SampleGraphAsync()
    {
        if (graphSampling || busy || pcExporting || lifetime.IsCancellationRequested || !graphRecording && !SensorToolPanel.IsVisible && !DashboardVisible) return;
        graphSampling = true;
        using var cancellation = CancellationTokenSource.CreateLinkedTokenSource(lifetime.Token); graphCancellation = cancellation;
        try
        {
            var live = await Task.Run(graphLive.Read, cancellation.Token);
            var readings = new List<HardwareReading> { new("x2.cpu.load", "Компьютер", "Загрузка процессора", "Load", live.CpuPercent),
                new("x2.memory.load", "Компьютер", "Загрузка памяти", "Load", live.MemoryPercent) };
            sensorHistory.Add(DateTimeOffset.UtcNow, readings); RenderSensorHistory();
            try
            {
                var frame = await graphHardware.SampleAsync(cancellation.Token); readings.AddRange(frame.Readings);
                sensorHistory.Add(frame.CapturedAt, frame.Readings);
                graphDriverNote = frame.DriverReady ? "" : " · для датчиков процессора и платы может потребоваться драйвер: раздел «О ПК»";
            }
            catch (Exception error) when (error is IOException or TimeoutException or InvalidOperationException or System.ComponentModel.Win32Exception or System.Text.Json.JsonException)
            { graphDriverNote = " · часть датчиков недоступна: " + error.Message; }
            cancellation.Token.ThrowIfCancellationRequested();
            var alerts = settings.SensorAlerts ?? [];
            foreach (var alert in alerts.Take(SensorAlertPolicy.MaximumAlerts))
            {
                var reading = readings.FirstOrDefault(r => r.Id == alert.SensorId);
                if (reading?.Value is double value && sensorAlerts.Observe(reading.Id, value, alert.Above, DateTimeOffset.UtcNow))
                {
                    string message = reading.Device + " · " + reading.Name + ": " + SensorStatistics.Format(value, reading.Kind);
                    Log("Датчики: превышен порог. " + message);
                    if (!Options.Muted.Contains("Датчики")) tray?.ShowBalloonTip(6000, "x2zapret · датчики", message, System.Windows.Forms.ToolTipIcon.Warning);
                }
            }
            if (settings.OverheatAlert) CheckOverheat(readings);
            RefreshDashboard(live);
            RenderSensorHistory();
        }
        catch (OperationCanceledException) { }
        catch (Exception error) { SensorStatusText.Text = "Не удалось получить показания: " + error.Message; }
        finally { if (ReferenceEquals(graphCancellation, cancellation)) graphCancellation = null; graphSampling = false; }
    }
    private bool changingSensor;
    internal void RenderSensorHistory()
    {
        string? id = (SensorPicker.SelectedItem as SensorSeries)?.Id;
        var series = sensorHistory.Catalog;
        // Preserve the open dropdown, keyboard selection and scroll offset on ordinary telemetry ticks.
        if (SensorPicker.ItemsSource is not IReadOnlyList<SensorSeries> previous || !previous.SequenceEqual(series))
        {
            changingSensor = true;
            try
            {
                SensorPicker.ItemsSource = series;
                SensorPicker.SelectedItem = series.FirstOrDefault(s => s.Id == id) ?? series.FirstOrDefault(s => s.Kind == "Temperature") ?? series.FirstOrDefault();
            }
            finally { changingSensor = false; }
        }
        if ((SensorPicker.SelectedItem as SensorSeries)?.Id != id) Sensor_Changed(this, new SelectionChangedEventArgs(Selector.SelectionChangedEvent, Array.Empty<object>(), Array.Empty<object>()));
        RenderSensorChart(); RenderSensorTiles(series);
        SensorStatusText.Text = $"Датчиков: {series.Count} · обновление раз в 2 с · история за час" + (graphRecording ? " · сбор продолжается при сворачивании" : " · сбор при открытом мониторинге") + graphDriverNote;
    }
    private void RenderSensorChart()
    {
        if (SensorPicker.SelectedItem is not SensorSeries sensor)
        {
            SensorPlot.Points = []; SensorPlot.Threshold = null; SensorPlot.InvalidateVisual();
            SensorValueText.Text = "—"; SensorRangeText.Text = "";
            return;
        }
        var points = sensorHistory.Find(sensor.Id)?.Points ?? [];
        SensorPlot.Points = points; SensorPlot.Kind = sensor.Kind;
        SensorPlot.Threshold = (settings.SensorAlerts ?? []).FirstOrDefault(a => a.SensorId == sensor.Id)?.Above;
        SensorPlot.InvalidateVisual();
        SensorValueText.Text = sensorHistory.CurrentValue(sensor.Id, DateTimeOffset.UtcNow) is double value
            ? SensorStatistics.Format(value, sensor.Kind) : "—";
        SensorRangeText.Text = points.Count == 0 ? "" : $"Мин. {SensorStatistics.Format(points.Min(p => p.Value), sensor.Kind)} · Сред. {SensorStatistics.Format(points.Average(p => p.Value), sensor.Kind)} · Макс. {SensorStatistics.Format(points.Max(p => p.Value), sensor.Kind)}";
    }
    private void RenderSensorTiles(IReadOnlyList<SensorSeries> series)
    {
        var now = DateTimeOffset.UtcNow;
        var catalog = series.Where(s => sensorHistory.CurrentValue(s.Id, now).HasValue).ToArray();
        RenderTile("Cpu", SensorTiles.CpuTemperature(catalog), v => SensorTiles.Temperature(v, gpu: false));
        RenderTile("Gpu", SensorTiles.GpuTemperature(catalog), v => SensorTiles.Temperature(v, gpu: true));
        RenderTile("Load", catalog.FirstOrDefault(s => s.Id == "x2.cpu.load"), SensorTiles.Load);
        RenderTile("Memory", catalog.FirstOrDefault(s => s.Id == "x2.memory.load"), SensorTiles.Load);
    }
    private void RenderTile(string name, SensorSeries? sensor, Func<double, (string Text, int Level)> rate)
    {
        double? value = sensor == null ? null : sensorHistory.CurrentValue(sensor.Id, DateTimeOffset.UtcNow);
        var tile = (Border)FindName(name + "Tile");
        tile.Tag = sensor?.Id; tile.Cursor = sensor == null ? null : Cursors.Hand;
        ((TextBlock)FindName(name + "TileValue")).Text = value is double v ? SensorStatistics.Format(Math.Round(v), sensor!.Kind) : "—";
        ((ProgressBar)FindName(name + "TileBar")).Value = value is double bar ? Math.Clamp(bar, 0, 100) : 0;
        var (text, level) = value is double reading ? rate(reading) : (sensor == null ? "Нет данных от датчика" : "Ожидание", 0);
        var rating = (TextBlock)FindName(name + "TileRating");
        rating.Text = text;
        rating.SetResourceReference(TextBlock.ForegroundProperty, level == 0 ? "MutedBrush" : "TextBrush"); // Follows theme switches.
        rating.FontWeight = level == 2 ? FontWeights.Bold : FontWeights.Normal;
    }
    private void SensorTile_Click(object sender, MouseButtonEventArgs e)
    {
        if (sender is Border { Tag: string id } && SensorPicker.Items.OfType<SensorSeries>().FirstOrDefault(s => s.Id == id) is { } series)
            SensorPicker.SelectedItem = series;
    }
    private void CheckOverheat(IReadOnlyList<HardwareReading> readings)
    {
        var present = readings.Where(r => r.Value is double v && double.IsFinite(v)).Select(r => r.Id).ToHashSet();
        var catalog = sensorHistory.Catalog.Where(s => present.Contains(s.Id)).ToArray();
        foreach (var (series, device) in new[] { (SensorTiles.CpuTemperature(catalog), "Процессор"), (SensorTiles.GpuTemperature(catalog), "Видеокарта") })
        {
            if (series == null || readings.FirstOrDefault(r => r.Id == series.Id)?.Value is not double celsius ||
                !sensorAlerts.Observe("x2.overheat." + series.Id, celsius, SensorTiles.OverheatCelsius, DateTimeOffset.UtcNow)) continue;
            string message = $"{device} нагрелся до {celsius:0} °C. Проверьте охлаждение и закройте тяжёлые программы.";
            Log("Датчики: перегрев. " + message);
            if (!Options.Muted.Contains("Датчики")) tray?.ShowBalloonTip(7000, "x2zapret · перегрев", message, System.Windows.Forms.ToolTipIcon.Warning);
        }
    }
    private void OverheatAlert_Changed(object sender, RoutedEventArgs e)
    {
        if (!ready || preview || settings.OverheatAlert == (OverheatCheck.IsChecked == true)) return;
        try { preferences.Commit(settings with { OverheatAlert = OverheatCheck.IsChecked == true }); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            OverheatCheck.IsChecked = settings.OverheatAlert;
            ShowError(UserMessages.Error(error));
        }
    }
    private void Sensor_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (!extendedInitialized || changingSensor) return;
        RenderSensorChart();
        var alert = (settings.SensorAlerts ?? []).FirstOrDefault(a => a.SensorId == (SensorPicker.SelectedItem as SensorSeries)?.Id);
        SensorAlertCheck.IsChecked = alert != null; SensorThresholdBox.Text = alert?.Above.ToString(CultureInfo.CurrentCulture) ?? "80";
    }
    private void RecordSensors_Changed(object sender, RoutedEventArgs e)
    {
        if (!extendedInitialized) return;
        graphRecording = SensorRecordCheck.IsChecked == true; RefreshGraphClock(); RenderSensorHistory();
    }
    private void SaveSensorAlert_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || SensorPicker.SelectedItem is not SensorSeries sensor) return;
        try
        {
            double? threshold = null;
            if (SensorAlertCheck.IsChecked == true)
            {
                if (!double.TryParse(SensorThresholdBox.Text, NumberStyles.Float, CultureInfo.CurrentCulture, out double value) || !double.IsFinite(value) || Math.Abs(value) > 1_000_000_000)
                    throw new ArgumentException("Введите число в единицах выбранного датчика, например 80 для температуры 80 °C.");
                threshold = value;
            }
            var alerts = settings.SensorAlerts ?? [];
            var updated = settings with { SensorAlerts = SensorAlertPolicy.Configure(alerts, sensor.Id, threshold) };
            preferences.Commit(updated);
            if (alerts.FirstOrDefault(a => a.SensorId == sensor.Id)?.Above != threshold) sensorAlerts.Reset(sensor.Id);
            RenderSensorChart();
            SensorStatusText.Text = threshold.HasValue ? "Предупреждение сохранено. Оно работает, пока собираются показания датчиков." : "Предупреждение отключено.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
    private void ExportSensors_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new SaveFileDialog { Filter = "CSV (*.csv)|*.csv", FileName = "x2zapret-sensors-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".csv" };
        if (dialog.ShowDialog(this) == true)
            try { AtomicFile.Write(dialog.FileName, sensorHistory.Csv()); } catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
    private void ClearSensors_Click(object sender, RoutedEventArgs e) { sensorHistory.Clear(); RenderSensorHistory(); }
}
