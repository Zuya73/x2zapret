using System.Diagnostics;
using System.Net;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32;
using Zapret.Core;
using Zapret.Core.LiveTools;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

internal sealed partial class LivePage
{
    private sealed class NoProgress : IProgress<string> { public void Report(string value) { } }

    private void Monitoring(string id)
    {
        bool session = id == "session", hardware = id != "stability";
        string title = session ? "Игровая сессия" : hardware ? "Почему лагает" : "Стабильность и джиттер";
        Note(session
            ? "Начните замер и переключитесь в игру. Оставьте этот раздел открытым. При уходе со страницы измерения остановятся. FPS можно добавить из CSV PresentMon ниже."
            : "Раз в секунду сравниваем ответы выбранного сервера и шлюза. Пропуски ICMP не всегда означают обрыв интернета.");
        Note("Один сервер для проверки · IP-адрес или домен без порта");
        var address = Add(new TextBox { Text = "1.1.1.1", MaxLength = 253, Margin = new Thickness(0, 0, 0, 12) });
        System.Windows.Automation.AutomationProperties.SetName(address, "Адрес сервера"); inputs.Add(address);
        var picker = Picker("Шлюз для сравнения");
        NetworkGateway[] gateways = [];
        void Refresh()
        {
            try { gateways = NetworkTools.Gateways().ToArray(); }
            catch (System.Net.NetworkInformation.NetworkInformationException) { gateways = []; }
            picker.ItemsSource = gateways.Select(g => g.Label).Append("Без проверки шлюза").ToArray();
            picker.SelectedIndex = 0;
        }
        picker.DropDownOpened += (_, _) =>
        {
            string? old = picker.SelectedItem as string;
            Refresh();
            if (old != null && picker.Items.Contains(old)) picker.SelectedItem = old;
        };
        Refresh();
        int[] durations = session ? [60, 120, 240, 5] : hardware ? [1, 5, 15] : [5, 15, 30, 60, 120, 240];
        var length = Picker("Продолжительность", durations.Select(t => t >= 60 ? $"{t / 60} ч" : $"{t} мин").ToArray());
        var export = Button("Сохранить отчёт"); export.IsEnabled = false;
        Controls("Начать замер", export);
        var ping = Metric("Последний пинг"); var jitter = Metric("Джиттер"); var loss = Metric("Без ответа");
        var plot = Add(new LivePlot());
        var chartText = Add(Label("", 12, "MutedBrush"));
        var overall = Add(Label(""));
        var resources = Add(Label(""));
        var advice = Add(Label(""));
        Heading("История пропусков");
        var incidents = Add(Label("Здесь появятся серии из двух и более пропущенных ответов подряд.", 13, "MutedBrush"));
        var points = new List<LivePoint>();
        bool hasGateway = false;
        Func<string> frames = session ? Frames() : () => "";
        export.Click += (_, _) => save($"X2-{id}-{DateTime.Now:yyyyMMdd-HHmmss}.txt",
            SessionMetrics.Report(points, hasGateway, title) + frames());
        run = async token =>
        {
            int selected = picker.SelectedIndex;
            IPAddress? gateway = selected >= 0 && selected < gateways.Length ? gateways[selected].Address : null;
            var target = await NetworkTools.ResolveAsync(address.Text, token);
            token.ThrowIfCancellationRequested();
            var limit = TimeSpan.FromMinutes(durations[length.SelectedIndex]);
            points.Clear(); export.IsEnabled = false; hasGateway = gateway != null;
            ping.Text = jitter.Text = loss.Text = "—"; plot.Set([]);
            chartText.Text = overall.Text = resources.Text = advice.Text = incidents.Text = "";
            var clock = Stopwatch.StartNew();
            var monitor = new PcLiveMonitor();
            using var worker = hardware ? new NativeHardwareClient(timeout: TimeSpan.FromSeconds(12)) : null;
            using var linked = CancellationTokenSource.CreateLinkedTokenSource(token);
            var hardwareTask = worker == null ? null : ReadHardware(worker, linked.Token);
            try
            {
                while (clock.Elapsed < limit && points.Count < 14400)
                {
                    token.ThrowIfCancellationRequested();
                    var begin = clock.Elapsed;
                    var network = NetworkTools.QualityAsync(target.ToString(), gateway, false, new NoProgress(), token, 1);
                    PcLiveSample? pc = null;
                    if (hardware)
                        try { pc = await Task.Run(monitor.Read, token); }
                        catch (Exception ex) when (ex is InvalidOperationException or System.Net.NetworkInformation.NetworkInformationException) { }
                    var sample = await network;
                    token.ThrowIfCancellationRequested();
                    var now = DateTimeOffset.UtcNow;
                    var sensor = lastHardware is { } frame && now - frame.CapturedAt <= TimeSpan.FromSeconds(10) ? frame : null;
                    var p = new LivePoint(now, sample.Internet[0].Milliseconds, sample.Gateway.FirstOrDefault()?.Milliseconds,
                        pc?.CpuPercent, pc?.MemoryPercent, sensor?.Gpu, sensor?.CpuC, sensor?.GpuC,
                        points.Count == 0 ? null : pc?.ReceiveBytesPerSecond * .000008,
                        points.Count == 0 ? null : pc?.SendBytesPerSecond * .000008);
                    points.Add(p);
                    var recent = points.TakeLast(60).ToArray();
                    var stats = SessionMetrics.Latency(recent);
                    ping.Text = V(p.Remote, " мс"); jitter.Text = V(stats.JitterMs, " мс"); loss.Text = V(stats.LossPercent, "%");
                    plot.Set(recent.Select(x => x.Remote));
                    chartText.Text = $"Последние {recent.Length} запросов  ·  пик {V(stats.MaximumMs, " мс")}  ·  штрих внизу — пропуск";
                    if (hardware) resources.Text = $"CPU {V(p.Cpu, "%")}  ·  {V(p.CpuC, " °C")}     GPU {V(p.Gpu, "%")}  ·  {V(p.GpuC, " °C")}     ОЗУ {V(p.Memory, "%")}\n" +
                        $"Приём {V(p.Download, " Мбит/с")}  ·  отдача {V(p.Upload, " Мбит/с")}  ·  прочерк означает, что показание недоступно.";
                    if (points.Count <= 5 || points.Count % 5 == 0) Summarize();
                    status.Text = $"Идёт замер  ·  {clock.Elapsed:hh\\:mm\\:ss} из {limit:hh\\:mm\\:ss}  ·  шлюз {V(p.Gateway, " мс")}";
                    await WaitTick(clock, begin, token);
                }
                status.Text = $"Измерение завершено. Получено замеров — {points.Count}.";
            }
            finally
            {
                linked.Cancel();
                if (hardwareTask != null) await hardwareTask;
                lastHardware = null;
                if (points.Count > 0) { Summarize(); export.IsEnabled = true; }
            }
        };
        void Summarize()
        {
            overall.Text = "Сервер  ·  " + SessionMetrics.Describe(SessionMetrics.Latency(points)) +
                (hasGateway ? "\nШлюз  ·  " + SessionMetrics.Describe(SessionMetrics.Latency(points, true)) : "");
            advice.Text = SessionMetrics.Advice(points, hasGateway);
            var gaps = SessionMetrics.Interruptions(points).ToArray();
            incidents.Text = gaps.Length == 0 ? "Серий без ответа пока нет." :
                $"Всего {gaps.Length}  ·  последние {Math.Min(8, gaps.Length)}\n" + string.Join("\n", gaps.TakeLast(8).Reverse());
        }
    }

    private sealed record Hardware(DateTimeOffset CapturedAt, double? CpuC, double? GpuC, double? Gpu);
    private Hardware? lastHardware;

    private async Task ReadHardware(NativeHardwareClient worker, CancellationToken token)
    {
        try
        {
            while (!token.IsCancellationRequested)
            {
                var frame = await worker.SampleAsync(token);
                var series = frame.Readings.Where(x => x.Value is double v && double.IsFinite(v))
                    .Select(r => new SensorSeries(r.Id, r.Device, r.Name, r.Kind, [])).ToArray();
                double? Read(SensorSeries? s) => frame.Readings.FirstOrDefault(r => r.Id == s?.Id)?.Value;
                var gpu = series.FirstOrDefault(r => r.Kind == "Load" && r.Id.Contains("/gpu", StringComparison.OrdinalIgnoreCase) &&
                    (r.Name.Contains("Core", StringComparison.OrdinalIgnoreCase) || r.Name.Contains("3D", StringComparison.OrdinalIgnoreCase)));
                lastHardware = new(frame.CapturedAt, Read(SensorTiles.CpuTemperature(series)), Read(SensorTiles.GpuTemperature(series)), Read(gpu));
                await Task.Delay(3000, token);
            }
        }
        catch (Exception e) when (e is OperationCanceledException or IOException or TimeoutException or InvalidOperationException or
            System.ComponentModel.Win32Exception or System.Text.Json.JsonException or UnauthorizedAccessException or InvalidDataException)
        { lastHardware = null; }
    }

    private Func<string> Frames()
    {
        Heading("FPS и время кадра");
        Note("Выберите локальный CSV PresentMon до 64 МиБ. Отчёт объединит результаты, но не синхронизирует время кадров с замером ПК. Файл не отправляется в сеть.");
        var import = Button("Открыть CSV"); var export = Button("Сохранить FPS"); export.IsEnabled = false;
        Bar(import, export);
        var stream = Picker("Игра и поток кадров"); inputs.Remove(stream);
        var metrics = Add(Label(""));
        var chart = Add(new LivePlot());
        Note("График показывает пики времени кадра в мс по порядку. 1% и 0,1% low рассчитаны по среднему времени самых медленных кадров. Прочерк означает, что выборка мала.");
        string report = "";
        CancellationTokenSource? loading = null;
        leave += () => loading?.Cancel();
        stream.SelectionChanged += (_, _) =>
        {
            if (stream.SelectedItem is not FrameSeries series) return;
            var stats = FrameAnalysis.Calculate(series.Milliseconds);
            metrics.Text = stats.Summary + "\n" + stats.Advice;
            chart.Set(stats.Peaks.Select(x => (double?)x));
            report = "\nPresentMon · отдельная запись CSV\n" + metrics.Text +
                "\n1% и 0,1% low — 1000, делённое на среднее время самых медленных кадров в миллисекундах.\n";
            export.IsEnabled = true;
        };
        export.Click += (_, _) => save("X2-FPS.txt", report);
        import.Click += async (_, _) =>
        {
            var dialog = new OpenFileDialog { Filter = "PresentMon (*.csv)|*.csv" };
            if (dialog.ShowDialog(Window.GetWindow(this)) != true || !IsVisible) return;
            string path = dialog.FileName;
            using var source = new CancellationTokenSource();
            loading = source; import.IsEnabled = false; export.IsEnabled = false; stream.ItemsSource = null;
            metrics.Text = "Читаем CSV…"; report = ""; chart.Set([]);
            try
            {
                var groups = await Task.Run(() =>
                {
                    using var file = File.OpenRead(path);
                    if (file.Length > FrameAnalysis.MaxBytes) throw new InvalidDataException("Файл больше 64 МиБ. Выберите более короткую запись.");
                    using var reader = new StreamReader(file);
                    return FrameAnalysis.Read(reader, source.Token);
                }, source.Token);
                source.Token.ThrowIfCancellationRequested();
                stream.ItemsSource = groups; stream.SelectedIndex = 0;
            }
            catch (OperationCanceledException) { metrics.Text = "Чтение остановлено."; }
            catch (Exception ex) { metrics.Text = UserMessages.Error(ex); }
            finally { loading = null; import.IsEnabled = true; }
        };
        return () => report;
    }
}
