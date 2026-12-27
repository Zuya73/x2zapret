using System.Net.Http;
using System.Windows;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private DiagnosticReport? diagnosticReport;
    private bool diagnosticsRunning, startupFailed;

    private async void Diagnose_Click(object sender, RoutedEventArgs e)
    {
        if (diagnosticsRunning || (!ready && !startupFailed) || (busy && !startupFailed)) return;
        if (!startupFailed)
        {
            await Execute(CollectDiagnosticsAsync, "Проверка системы и подключения…");
            return;
        }

        try { await CollectDiagnosticsAsync(lifetime.Token); }
        catch (OperationCanceledException) when (lifetime.IsCancellationRequested) { }
        catch (Exception error)
        {
            DiagnosticStatusText.Text = "Не удалось завершить диагностику. Повторите проверку.";
            LogError("Диагностика: " + error.Message);
        }
    }

    private async Task CollectDiagnosticsAsync(CancellationToken token)
    {
        diagnosticsRunning = true;
        DiagnosticStatusText.Text = "Проверяем службы Windows, файлы обхода и доступность сервисов…";
        UpdateDiagnosticControls();
        using var fallback = engine == null ? new EngineController(paths, strategies, Log) : null;
        var diagnosticEngine = engine ?? fallback!;
        string? profile = strategies.FirstOrDefault(strategy => strategy.Id == activeStrategy)?.Name;
        try
        {
            var system = Task.Run(() => SystemDiagnostics.Collect(paths, diagnosticEngine, profile, startupFailed, token), token);
            var network = ReadDiagnosticNetworkAsync(token);
            await Task.WhenAll(system, network);
            RenderDiagnosticReport(new(DateTimeOffset.Now, UpdateManifest.CurrentVersion.ToString(3),
                await system, DiagnosticReport.FromNetwork(await network)));
            Log("Диагностика системы и подключения завершена.");
        }
        catch (OperationCanceledException)
        {
            DiagnosticStatusText.Text = "Диагностика отменена.";
            throw;
        }
        catch
        {
            DiagnosticStatusText.Text = "Не удалось завершить диагностику. Повторите проверку.";
            throw;
        }
        finally
        {
            diagnosticsRunning = false;
            UpdateDiagnosticControls();
        }
    }

    private async Task<ConnectionHealth?> ReadDiagnosticNetworkAsync(CancellationToken token)
    {
        try { return await serviceHealth.CheckAsync(token); }
        catch (Exception error) when (error is InvalidOperationException or HttpRequestException)
        {
            LogError("Сетевая часть диагностики: " + error.Message);
            return null;
        }
    }

    private void RenderDiagnosticReport(DiagnosticReport report)
    {
        diagnosticReport = report;
        var issue = report.MainIssue;
        DiagnosticSummaryTitle.Text = issue == null ? "Проверка завершена без замечаний" : issue.Name;
        DiagnosticSummaryDetail.Text = issue == null ? "Файлы обхода прошли проверку. Контрольные сайты и сервисы ответили." :
            issue.Detail;
        DiagnosticSummaryAction.Text = issue?.Action;
        DiagnosticSummaryAction.Visibility = issue?.Action == null ? Visibility.Collapsed : Visibility.Visible;
        DiagnosticServiceSummary.Text = string.Join("   ·   ", report.NetworkChecks.Select(check => $"{check.Name} — {check.StatusText.ToLowerInvariant()}"));
        DiagnosticServiceSummary.Visibility = Visibility.Visible;
        DiagnosticStatusText.Text = $"Проверено в {report.CheckedAt.ToLocalTime():HH:mm:ss}";
        DiagnoseButton.Content = "Повторить проверку";
        DiagnosticResults.Visibility = Visibility.Visible;
        ShowDiagnosticRows();
        UpdateDiagnosticControls();
    }

    private void FilterDiagnosticRows(object sender, RoutedEventArgs e) => ShowDiagnosticRows();

    private void ShowDiagnosticRows()
    {
        if (diagnosticReport == null) return;
        bool onlyIssues = DiagnosticIssuesOnly.IsChecked == true;
        var system = diagnosticReport.SystemChecks.Where(check => !onlyIssues || check.NeedsAttention).ToArray();
        var network = diagnosticReport.NetworkChecks.Where(check => !onlyIssues || check.NeedsAttention).ToArray();
        DiagnosticSystemRows.ItemsSource = system;
        DiagnosticNetworkRows.ItemsSource = network;
        DiagnosticSystemCard.Visibility = system.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        DiagnosticNetworkCard.Visibility = network.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        DiagnosticEmptyFilter.Visibility = system.Length + network.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void UpdateDiagnosticControls()
    {
        bool available = !diagnosticsRunning && ((!busy && ready) || startupFailed || preview);
        DiagnoseButton.IsEnabled = available && !preview;
        CopyDiagnosticReportButton.IsEnabled = available && diagnosticReport != null;
    }

    private void CopyDiagnosticReport_Click(object sender, RoutedEventArgs e)
    {
        if (diagnosticReport == null || diagnosticsRunning) return;
        try
        {
            Clipboard.SetText(diagnosticReport.Format());
            DiagnosticStatusText.Text = $"Отчёт скопирован · проверено в {diagnosticReport.CheckedAt.ToLocalTime():HH:mm:ss}";
        }
        catch (System.Runtime.InteropServices.ExternalException error)
        {
            DiagnosticStatusText.Text = "Не удалось скопировать отчёт. Повторите попытку.";
            LogError("Копирование диагностики: " + error.Message);
        }
    }

    internal void ShowDiagnosticsPreview()
    {
        SelectPage("Diagnostics");
        RenderDiagnosticReport(new(DateTimeOffset.Now, UpdateManifest.CurrentVersion.ToString(3),
            [
                new("Файлы движка", DiagnosticStatus.Error, "Файл WinDivert занят другой программой.",
                    "Закройте программы, использующие WinDivert, или перезагрузите Windows."),
                new("Служба Windows BFE", DiagnosticStatus.Passed, "Базовая служба фильтрации работает."),
                new("Движок x2zapret", DiagnosticStatus.Information, "Движок сейчас остановлен.")
            ],
            [
                new("Контрольные сайты", DiagnosticStatus.Passed, "Google · 42 мс\nCloudflare · 31 мс"),
                new("Discord", DiagnosticStatus.Warning, "Сервер не ответил за 7 секунд."),
                new("YouTube", DiagnosticStatus.Passed, "YouTube · 39 мс\nYouTube изображения · 41 мс")
            ]));
        DiagnosticStatusText.Text = "Демонстрационные результаты";
    }
}
