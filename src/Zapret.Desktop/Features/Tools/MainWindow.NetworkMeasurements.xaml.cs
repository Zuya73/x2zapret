using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using Microsoft.Win32;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private QualityResult? qualityReport;
    private SpeedResult? speedReport;
    internal async Task RunQualityAsync()
    {
        if (busy || pcExporting) return;
        string target = QualityTargetBox.Text; var gateway = (QualityGatewayPicker.SelectedItem as NetworkGateway)?.Address;
        bool route = advancedTools && QualityRouteCheck.IsChecked == true;
        ShowVerdict("Quality", null);
        extendedRunning = true;
        await Execute(async token =>
        {
            try
            {
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token); timeout.CancelAfter(TimeSpan.FromSeconds(90));
                qualityReport = null; QualityRowsGrid.ItemsSource = null; QualityRouteText.Text = "";
                qualityReport = await NetworkTools.QualityAsync(target, gateway, route, new Progress<string>(s => NetworkStageText.Text = s), timeout.Token);
                RenderQualityReport(qualityReport);
                NetworkStageText.Text = "Проверка завершена. Некоторые серверы пропускают тестовые запросы даже при работающем интернете.";
            }
            catch (OperationCanceledException) { NetworkStageText.Text = token.IsCancellationRequested ? "Проверка отменена." : "Истекло время проверки. Повторите попытку."; throw; }
            finally { extendedRunning = false; }
        }, "Проверка качества интернета…");
    }
    internal void RenderQualityReport(QualityResult report)
    {
        string Metric(double? value) => value?.ToString("0.0") ?? "—";
        var rows = new List<object>();
        foreach (var item in new[] { ("Сервер · " + report.Target, report.Internet), ("Роутер / выбранный шлюз", report.Gateway) })
        {
            if (item.Item2.Count == 0) continue;
            var stats = NetworkMeasurements.Summarize(item.Item2);
            rows.Add(new { Target = item.Item1, Ping = Metric(stats.AverageMs), Jitter = Metric(stats.JitterMs), Loss = $"{stats.LossPercent:0.0}%", Range = Metric(stats.MinimumMs) + "–" + Metric(stats.MaximumMs) });
        }
        QualityRowsGrid.ItemsSource = rows; QualityRouteText.Text = string.Join("\n", report.Route);
        ShowVerdict("Quality", report.Internet.Count == 0 ? null : ToolVerdicts.Connection(NetworkMeasurements.Summarize(report.Internet),
            report.Gateway.Count == 0 ? null : NetworkMeasurements.Summarize(report.Gateway)));
    }
    internal async Task RunSpeedAsync()
    {
        if (busy || pcExporting) return;
        bool detailed = advancedTools && SpeedModePicker.SelectedIndex == 1;
        ShowVerdict("Speed", null);
        extendedRunning = true;
        await Execute(async token =>
        {
            try
            {
                speedReport = null; SpeedDownText.Text = SpeedUpText.Text = "…"; SpeedLatencyText.Text = "Идёт замер…";
                speedReport = await NetworkTools.SpeedAsync(detailed, new Progress<string>(s => NetworkStageText.Text = s), token);
                RenderSpeedReport(speedReport);
                if (speedReport.Outcome == "Cancelled") throw new OperationCanceledException(token);
                if (speedReport.Outcome == "Failed") throw new IOException(speedReport.Note);
            }
            finally { extendedRunning = false; }
        }, "Измерение скорости интернета…");
    }
    internal void RenderSpeedReport(SpeedResult report)
    {
        SpeedDownText.Text = report.DownloadMbps > 0 ? report.DownloadMbps.ToString("0.0") : "—";
        SpeedUpText.Text = report.UploadMbps > 0 ? report.UploadMbps.ToString("0.0") : "—";
        ShowVerdict("Speed", report.Outcome == "Completed" ? ToolVerdicts.Speed(report.DownloadMbps, report.UploadMbps) : null);
        SpeedLatencyText.Text = $"Время ответа: {report.IdleMs?.ToString("0.0") ?? "—"} мс · под нагрузкой: {report.LoadedMs?.ToString("0.0") ?? "—"} мс";
        NetworkStageText.Text = (report.Outcome == "Completed" ? "Замер завершён." : report.Note) + $" Получено {report.DownloadBytes / 1_000_000d:0.#} МБ · отправлено {report.UploadBytes / 1_000_000d:0.#} МБ.";
    }
    private async void StartQuality_Click(object sender, RoutedEventArgs e) => await RunQualityAsync();
    private async void StartSpeed_Click(object sender, RoutedEventArgs e) => await RunSpeedAsync();
    private void CancelExtended_Click(object sender, RoutedEventArgs e) { if (extendedRunning) operationCancellation?.Cancel(); }
    private void SaveNetwork_Click(object sender, RoutedEventArgs e)
    {
        var text = new StringBuilder("x2zapret · сетевые измерения\n");
        if (qualityReport != null)
        {
            text.AppendLine("Проверяемый сервер: " + qualityReport.Target);
            foreach (var item in new[] { ("Сервер в интернете", qualityReport.Internet), ("Роутер / выбранный шлюз", qualityReport.Gateway) })
            {
                var summary = NetworkMeasurements.Summarize(item.Item2);
                text.AppendLine().AppendLine(item.Item1);
                text.AppendLine($"Отправлено запросов: {summary.Sent}. Получено ответов: {summary.Received}.");
                text.AppendLine($"Без ответа: {summary.LossPercent:0.0}%. Среднее время ответа: {ReportNumber(summary.AverageMs)} мс.");
                text.AppendLine($"Минимум: {ReportNumber(summary.MinimumMs)} мс. Максимум: {ReportNumber(summary.MaximumMs)} мс.");
                text.AppendLine($"Изменение задержки между ответами (джиттер): {ReportNumber(summary.JitterMs)} мс.");
            }
            text.AppendLine("Пинг и джиттер: меньше — лучше. Отсутствие тестового ответа не всегда означает сбой интернета.");
            if (qualityReport.Route.Count > 0) text.AppendLine("Путь до сервера:").AppendLine(string.Join("\n", qualityReport.Route));
        }
        if (speedReport != null)
        {
            string result = speedReport.Outcome switch { "Completed" => "Замер завершён", "Cancelled" => "Замер отменён", _ => "Ошибка измерения" };
            text.AppendLine().AppendLine("Скорость до сервера Cloudflare");
            text.AppendLine($"Время: {speedReport.At.ToLocalTime():dd.MM.yyyy HH:mm:ss}. {result}.");
            text.AppendLine($"Скачивание: {(speedReport.DownloadMbps > 0 ? speedReport.DownloadMbps.ToString("0.0") : "—")} Мбит/с.");
            text.AppendLine($"Отправка: {(speedReport.UploadMbps > 0 ? speedReport.UploadMbps.ToString("0.0") : "—")} Мбит/с.");
            text.AppendLine($"Время ответа без нагрузки: {ReportNumber(speedReport.IdleMs)} мс; во время передачи: {ReportNumber(speedReport.LoadedMs)} мс.");
            text.AppendLine($"Получено: {speedReport.DownloadBytes / 1_000_000d:0.##} МБ. Отправлено полных блоков: {speedReport.UploadBytes / 1_000_000d:0.##} МБ.");
            text.AppendLine("Частично отправленный блок может не попасть в счётчик. Скорость зависит от сервера, маршрута и других загрузок.");
            if (speedReport.Note.Length > 0) text.AppendLine("Примечание: " + speedReport.Note);
        }
        SaveText("x2zapret-network.txt", text.ToString());
    }
    private static string ReportNumber(double? value) => value?.ToString("0.0") ?? "—";
    private void SaveText(string name, string text)
    {
        var dialog = new SaveFileDialog { Filter = "Текстовый отчёт (*.txt)|*.txt", FileName = name };
        if (dialog.ShowDialog(this) == true) try { AtomicFile.Write(dialog.FileName, text); } catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
}
