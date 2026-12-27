using System.Collections.ObjectModel;
using System.Windows;
using System.Windows.Controls.Primitives;
using Microsoft.Win32;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private readonly ObservableCollection<ProbeRow> probeRows = [];
    private TestSession? lastSession;
    private async void StartTests_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || engine == null || maintenance == null) return;
        TestMode mode = TestModePicker.SelectedIndex switch { 1 => TestMode.Full, 2 => TestMode.Dpi, _ => TestMode.Quick };
        var chosen = OnlySelectedCheck.IsChecked == true ? new[] { Selected } : mode == TestMode.Quick
            ? new[] { Selected }.Concat(strategies.Where(x => new[] { "general", "general-alt", "general-alt2", "general-alt6", "general-fake-tls-auto" }.Contains(x.Id))).Concat(strategies).DistinctBy(x => x.Id).Take(5).ToArray()
            : strategies.ToArray();
        await Execute(async token =>
        {
            CancelTestsButton.IsEnabled = true;
            if (journal.Pending) throw new InvalidOperationException("Перезапустите x2zapret, чтобы восстановить подключение после прерванной проверки.");
            await EnsureEngineReadyAsync(token);
            var selectedTargets = mode == TestMode.Dpi ? await maintenance.LoadDpiTargetsAsync(token) : mode == TestMode.Quick
                ? targets.Where(x => new[] { "DiscordMain", "DiscordGateway", "DiscordCDN", "YouTubeWeb", "YouTubeImage", "GoogleMain" }.Contains(x.Id)).ToArray()
                : targets;
            string testDirectory = paths.PrepareLists(settings, dpi: mode == TestMode.Dpi, test: true);
            probeRows.Clear(); lastSession = null; ExportTestsButton.IsEnabled = false; AdviceBox.Visibility = Visibility.Collapsed;
            RecommendationTitle.Text = "Идёт проверка соединения";
            ConnectionTitle.Text = "Идёт автоподбор";
            ConnectionDetail.Text = "Временно переключаем профили обхода.";
            RecommendationDetail.Text = "По завершении прежнее подключение будет восстановлено.";
            OperationProgress.IsIndeterminate = false;
            var progress = new Progress<TestProgress>(p =>
            {
                StatusText.Text = p.Stage;
                OperationProgress.Maximum = Math.Max(1, p.Total);
                Motion.To(OperationProgress, RangeBase.ValueProperty, p.Completed);
                ProgressCounter.Text = p.Completed + " / " + p.Total;
                if (p.Result is { } result)
                {
                    probeRows.Add(new(p.Stage, result.TargetName, result.Protocol, StatusLabel(result.Status),
                        result.Milliseconds.ToString("F0"), result.Detail));
                }
            });
            try
            {
                var runner = new TestCoordinator(engine, new CurlProbe(paths.Root));
                lastSession = await runner.RunAsync(chosen, selectedTargets, mode, testDirectory, settings, progress,
                    snapshot => journal.Begin(snapshot, settings),
                    () => journal.Complete(), token);
                string saved = Path.Combine(paths.Results, "test-" + DateTime.Now.ToString("yyyyMMdd-HHmmss-ffff") + ".json");
                AtomicFile.WriteJson(saved, lastSession);
                ExportTestsButton.IsEnabled = true;
                string? recommended = strategies.FirstOrDefault(x => x.Id == lastSession.RecommendedStrategyId)?.Name;
                RecommendationTitle.Text = lastSession.Cancelled ? "Проверка отменена" : recommended != null ? "Рекомендуем: " + recommended : "Подходящий профиль не найден";
                RecommendationDetail.Text = lastSession.Cancelled ? "Прежнее подключение восстановлено. Результаты завершённых проверок сохранены." :
                    recommended != null ? "Профиль прошёл основную и повторную проверку. Чтобы применить его, нажмите «Включить рекомендованный профиль»." :
                    "Ни один профиль не подтвердил доступ к нужным сервисам. Возможные действия указаны ниже.";
                if (!lastSession.Cancelled && recommended == null)
                {
                    AdviceText.Text = string.Join("\n", AutoselectAdvice.For(lastSession).Select((tip, i) => $"{i + 1}. {tip}"));
                    AdviceBox.Visibility = Visibility.Visible;
                }
                Log("Отчёт сохранён: " + saved);
            }
            finally
            {
                if (!journal.Pending)
                    try { Directory.Delete(testDirectory, true); } catch (IOException) { }
            }
        }, "Подготовка автоподбора");
    }

    private static string StatusLabel(ProbeStatus status) => status switch
    { ProbeStatus.Passed => "Успешно", ProbeStatus.Failed => "Ошибка", ProbeStatus.Unsupported => "Недоступно", _ => "Не подтверждён" };

    private void CancelTests_Click(object sender, RoutedEventArgs e)
    { operationCancellation?.Cancel(); CancelTestsButton.IsEnabled = false; StatusText.Text = "Остановка и восстановление…"; }

    private async void ApplyRecommended_Click(object sender, RoutedEventArgs e)
    {
        if (lastSession?.RecommendedStrategyId is not string id || engine == null) return;
        var selected = strategies.Single(x => x.Id == id);
        await Execute(async token =>
        {
            await EnsureEngineReadyAsync(token);
            var snapshot = await engine.CaptureAsync(token);
            var updated = settings with { StrategyId = id };
            await ConnectionChange.ApplyAsync(engine, snapshot, selected, settings, updated, () => preferences.Commit(updated), token);
            HomeStrategyPicker.SelectedItem = selected; activeStrategy = id;
            connectionWanted = true;
        }, "Применение профиля", writesSettings: true);
    }

    private void ExportTests_Click(object sender, RoutedEventArgs e)
    {
        if (lastSession == null) return;
        var dialog = new SaveFileDialog { Filter = "Файл для технического разбора (JSON)|*.json|Текстовый отчёт (*.txt)|*.txt", FilterIndex = 2, FileName = "x2zapret-tests-" + DateTime.Now.ToString("yyyyMMdd-HHmm") };
        if (dialog.ShowDialog(this) != true) return;
        try
        {
            if (dialog.FilterIndex == 1) AtomicFile.WriteJson(dialog.FileName, lastSession);
            else
            {
                var lines = new List<string> { "x2zapret — результаты сетевых проверок", lastSession.Started.ToString("O"), "Рекомендация: " + (lastSession.RecommendedStrategyId ?? "нет"), "" };
                foreach (var report in new[] { lastSession.Baseline }.Concat(lastSession.Reports).Concat(lastSession.Confirmation))
                {
                    lines.Add(report.Name + " | " + report.StartError);
                    lines.AddRange(report.Results.Select(x => $"  {x.TargetName} | {x.Protocol} | {x.Status} | HTTP {x.HttpCode} | {x.Milliseconds:F0} ms | {x.Detail}"));
                }
                AtomicFile.Write(dialog.FileName, string.Join(Environment.NewLine, lines));
            }
            StatusText.Text = "Отчёт сохранён.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
}
