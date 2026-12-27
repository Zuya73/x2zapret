using System.Diagnostics;
using System.Net.NetworkInformation;
using System.Windows;
using System.Windows.Controls;
using Zapret.Core;
using Zapret.Core.LiveTools;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

internal sealed partial class LivePage
{
    private void Speed()
    {
        var mode = Picker("Объём тестовых данных Cloudflare", "Быстрый · до 62 МБ", "Подробный · до 262 МБ");
        Note("Для замера будут скачаны и отправлены тестовые данные. На тарифах с лимитом учитывайте дополнительный служебный трафик.");
        var report = Button("Сохранить отчёт"); report.IsEnabled = false;
        Controls("Измерить скорость", report);
        var down = Metric("Загрузка · Мбит/с"); var up = Metric("Отдача · Мбит/с");
        Heading("Время ответа Cloudflare");
        var idle = Metric("Без нагрузки"); var loaded = Metric("Под нагрузкой"); var delta = Metric("Изменение");
        var detail = Add(Label(""));
        Note("Замер использует HTTP. Если передача закончилась быстрее первого контрольного запроса, данных о задержке под нагрузкой нет.");
        string last = "";
        report.Click += (_, _) => save("X2-speed.txt", last);
        run = async token =>
        {
            report.IsEnabled = false; detail.Text = "";
            down.Text = up.Text = idle.Text = loaded.Text = delta.Text = "—";
            bool running = true;
            var progress = new Progress<string>(message => { if (running && !token.IsCancellationRequested) status.Text = message; });
            var result = await NetworkTools.SpeedAsync(mode.SelectedIndex == 1, progress, token);
            running = false;
            down.Text = V(result.DownloadMbps > 0 ? result.DownloadMbps : null);
            up.Text = V(result.UploadMbps > 0 ? result.UploadMbps : null);
            idle.Text = V(result.IdleMs, " мс"); loaded.Text = V(result.LoadedMs, " мс");
            double? difference = result.LoadedMs - result.IdleMs;
            delta.Text = V(difference, " мс");
            string state = result.Outcome switch { "Completed" => "Замер завершён.", "Cancelled" => "Замер отменён.", _ => "Проверка не завершена. " + result.Note };
            if (result.Outcome == "Failed") completion = "ошибка измерения";
            status.Text = $"{state}  ·  {result.At.ToLocalTime():HH:mm:ss}  ·  получено {result.DownloadBytes / 1e6:0.##} МБ, отправлено полных блоков {result.UploadBytes / 1e6:0.##} МБ";
            if (result.Outcome == "Completed")
                detail.Text = difference switch
                {
                    > 50 => "Под нагрузкой время ответа сильно растёт. Приостановите загрузки и повторите замер. Если результат повторяется, проверьте управление очередями на роутере.",
                    > 20 => "При передаче данных задержка выросла. Сравните с подключением по кабелю.",
                    null => "Повторите в подробном режиме для более длительной передачи.",
                    _ => "Значительного роста времени ответа в этой серии нет."
                };
            last = $"Cloudflare · {result.At.ToLocalTime():dd.MM.yyyy}\n{status.Text}\nЗагрузка {down.Text} Мбит/с · отдача {up.Text} Мбит/с\n" +
                $"Без нагрузки {idle.Text} · под нагрузкой {loaded.Text} · изменение {delta.Text}\n{detail.Text}";
            report.IsEnabled = true;
        };
    }

    private void Traffic()
    {
        Note("Показания Windows по каждому активному адаптеру. Включён локальный обмен. VPN и физический адаптер могут учитывать одни и те же данные.");
        Controls("Начать наблюдение");
        var rows = Add(new StackPanel());
        Heading("Какие приложения используют сеть");
        Note("Чтобы увидеть приём и отправку по процессам, в «Мониторе ресурсов» откройте вкладку «Сеть» → «Процессы с сетевой активностью».");
        var monitor = Button("Открыть монитор ресурсов"); Bar(monitor);
        monitor.Click += (_, _) =>
        {
            try { Process.Start(new ProcessStartInfo(ProcessRunner.SystemTool("resmon.exe")) { UseShellExecute = false })?.Dispose(); }
            catch (Exception e) { status.Text = UserMessages.Error(e); }
        };
        run = async token =>
        {
            var counters = new Dictionary<string, TrafficCounter>();
            var views = new Dictionary<string, TextBlock>();
            rows.Children.Clear();
            var clock = Stopwatch.StartNew();
            while (true)
            {
                var begin = clock.Elapsed;
                var snapshot = await Task.Run(() =>
                {
                    var readings = new List<(string Id, string Name, long In, long Out, long Errors)>();
                    foreach (var nic in NetworkInterface.GetAllNetworkInterfaces())
                    {
                        if (nic.OperationalStatus != OperationalStatus.Up || nic.NetworkInterfaceType == NetworkInterfaceType.Loopback) continue;
                        try
                        {
                            var stats = nic.GetIPStatistics();
                            readings.Add((nic.Id, nic.Name, stats.BytesReceived, stats.BytesSent,
                                stats.IncomingPacketsWithErrors + stats.OutgoingPacketsWithErrors));
                        }
                        catch (NetworkInformationException) { }
                    }
                    return readings;
                }, token);
                token.ThrowIfCancellationRequested();
                foreach (var id in views.Keys.Except(snapshot.Select(r => r.Id)).ToArray())
                { rows.Children.Remove(views[id]); views.Remove(id); counters.Remove(id); }
                foreach (var r in snapshot)
                {
                    if (!views.TryGetValue(r.Id, out var view))
                    {
                        views[r.Id] = view = Label("");
                        rows.Children.Add(view); counters[r.Id] = new();
                    }
                    var counter = counters[r.Id];
                    var rate = counter.Sample(r.In, r.Out, clock.Elapsed);
                    view.Text = $"{r.Name}  ·  ↓ {V(rate?.In, " Мбит/с")}    ↑ {V(rate?.Out, " Мбит/с")}\n" +
                        $"С начала наблюдения  ·  принято {counter.Received / 1e6:0.##} МБ  ·  отправлено {counter.Sent / 1e6:0.##} МБ\nОшибки пакетов по счётчику Windows  ·  {r.Errors}";
                }
                status.Text = snapshot.Count == 0 ? "Нет активных адаптеров." : $"Активных адаптеров {snapshot.Count}  ·  {clock.Elapsed:hh\\:mm\\:ss}";
                await WaitTick(clock, begin, token);
            }
        };
    }

    private void Wifi()
    {
        Note("Показания текущего подключения без поиска соседних сетей. Windows может запросить разрешение на доступ к местоположению.");
        Controls("Проверить Wi-Fi");
        var details = Add(Label(""));
        Note("Скорость соединения с точкой доступа отличается от фактической скорости интернета. Канал и частота отображаются, если их сообщает драйвер.");
        run = async token =>
        {
            details.Text = "";
            while (true)
            {
                var result = await Task.Run(WifiReader.Current, token);
                token.ThrowIfCancellationRequested();
                details.Text = result;
                status.Text = $"Обновлено в {DateTime.Now:HH:mm:ss}  ·  интервал 5 с";
                await Task.Delay(5000, token);
            }
        };
    }
}
