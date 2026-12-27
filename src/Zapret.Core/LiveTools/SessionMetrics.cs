using System.Text;

namespace Zapret.Core.LiveTools;

public sealed record LivePoint(DateTimeOffset At, double? Remote, double? Gateway, double? Cpu = null,
    double? Memory = null, double? Gpu = null, double? CpuC = null, double? GpuC = null,
    double? Download = null, double? Upload = null);

public sealed record Interruption(DateTimeOffset Start, DateTimeOffset? Recovered, int Misses)
{
    public override string ToString() => $"{Start.ToLocalTime():dd.MM HH:mm:ss}  →  " +
        (Recovered is { } time ? $"{time.ToLocalTime():HH:mm:ss}  ·  {(time - Start).TotalSeconds:0.#} с" : "ответ не получен") +
        $"  ·  пропущено {Misses}";
}

public static class SessionMetrics
{
    public static string Value(double? value, string unit = "") =>
        value is double n && double.IsFinite(n) ? $"{n:0.#}{unit}" : "—";

    public static LatencySummary Latency(IReadOnlyList<LivePoint> points, bool gateway = false) =>
        NetworkMeasurements.Summarize(points.Select((p, i) => new LatencySample(i, gateway ? p.Gateway : p.Remote)).ToArray());

    public static string Describe(LatencySummary summary) => summary.Sent == 0 ? "Пока нет измерений" :
        $"Ответы {summary.Received}/{summary.Sent}  ·  потери {summary.LossPercent:0.#}%  ·  среднее {Value(summary.AverageMs, " мс")}" +
        $"  ·  джиттер {Value(summary.JitterMs, " мс")}  ·  максимум {Value(summary.MaximumMs, " мс")}";

    // A missing echo by itself is not proof of an outage. Group consecutive missed probes only.
    public static IEnumerable<Interruption> Interruptions(IEnumerable<LivePoint> points)
    {
        int missed = 0;
        DateTimeOffset start = default;
        foreach (var p in points)
        {
            if (p.Remote == null)
            {
                if (missed++ == 0) start = p.At;
                continue;
            }
            if (missed >= 2) yield return new(start, p.At, missed);
            missed = 0;
        }
        if (missed >= 2) yield return new(start, null, missed);
    }

    public static string Advice(IReadOnlyList<LivePoint> data, bool hasGateway)
    {
        if (data.Count < 5) return "Для оценки нужно хотя бы пять замеров.";
        var outside = Latency(data);
        var local = hasGateway ? Latency(data, true) : null;
        var notes = new List<string>();
        if (outside.Received == 0)
            notes.Add("Сервер не отвечает на ICMP. Проверьте другой адрес. Такие запросы могут фильтроваться.");
        else if (outside.LossPercent > 2 || outside.JitterMs > 20 || outside.MaximumMs - outside.AverageMs > 80)
            notes.Add("До сервера есть потери или скачки задержки. Сравните с другим узлом и повторите без фоновых загрузок.");
        else if (outside.AverageMs > 100)
            notes.Add("Высокая средняя задержка. Сравните с сервером в более близком регионе.");
        else notes.Add("В этой серии заметных проблем с ответами сервера нет.");
        if (local == null || local.Received == 0)
            notes.Add("Без ответа шлюза нельзя оценить участок до роутера.");
        else if (local.LossPercent > 2 || local.AverageMs > 20 || local.JitterMs > 10)
            notes.Add("Задержки есть уже до шлюза. Сравните Wi-Fi с кабелем. Роутер может снижать приоритет ICMP.");
        else notes.Add("Шлюз отвечает стабильно.");
        if (data.Count(p => p.Cpu >= 90) >= 3) notes.Add("Высокая загрузка процессора. Проверьте фоновые процессы.");
        if (data.Count(p => p.Memory >= 90) >= 3) notes.Add("Память почти занята. Сравните результат после закрытия лишних приложений.");
        if (data.Count(p => p.Gpu >= 95) >= 3) notes.Add("Видеокарта под высокой нагрузкой. Сравните время кадра при более низком разрешении.");
        if (data.Any(p => p.CpuC >= 90 || p.GpuC >= 90)) notes.Add("Были показания от 90 °C. Сверьте их с пределами своей модели и проверьте охлаждение.");
        return string.Join(" ", notes);
    }

    public static string Report(IReadOnlyList<LivePoint> data, bool gateway, string title)
    {
        if (data.Count == 0) return "Нет измерений.";
        var text = new StringBuilder($"X2 Tools · {title}").AppendLine();
        text.AppendLine($"{data[0].At.ToLocalTime():dd.MM.yyyy HH:mm:ss zzz} — {data[^1].At.ToLocalTime():dd.MM.yyyy HH:mm:ss zzz}");
        text.AppendLine("Сервер · " + Describe(Latency(data)));
        if (gateway) text.AppendLine("Шлюз · " + Describe(Latency(data, true)));
        text.AppendLine("Джиттер — средняя разница соседних ответов без пропусков. Отсутствие ICMP-ответа не доказывает разрыв соединения.");
        void Range(string name, string unit, Func<LivePoint, double?> get)
        {
            var values = data.Select(get).OfType<double>().Where(double.IsFinite).ToArray();
            if (values.Length > 0) text.AppendLine($"{name} · среднее {Value(values.Average(), unit)} · максимум {Value(values.Max(), unit)}");
        }
        Range("Процессор", "%", p => p.Cpu); Range("Память", "%", p => p.Memory);
        Range("Видеокарта", "%", p => p.Gpu); Range("Температура CPU", " °C", p => p.CpuC);
        Range("Температура GPU", " °C", p => p.GpuC);
        Range("Приём", " Мбит/с", p => p.Download); Range("Отдача", " Мбит/с", p => p.Upload);
        text.AppendLine(Advice(data, gateway)).AppendLine();
        var gaps = Interruptions(data).ToArray();
        text.AppendLine($"Серии без ответа сервера (два и более подряд) · {gaps.Length}");
        foreach (var gap in gaps) text.AppendLine(gap.ToString());
        text.AppendLine().AppendLine("Время UTC | Сервер мс | Шлюз мс | CPU % | ОЗУ % | GPU % | CPU °C | GPU °C | Приём Мбит/с | Отдача Мбит/с");
        foreach (var p in data)
            text.AppendLine($"{p.At.UtcDateTime:O} | " + string.Join(" | ", new[] { p.Remote, p.Gateway, p.Cpu, p.Memory,
                p.Gpu, p.CpuC, p.GpuC, p.Download, p.Upload }.Select(v => Value(v))));
        return text.ToString();
    }
}

public sealed class TrafficCounter
{
    private (long In, long Out, TimeSpan At)? previous;
    public long Received { get; private set; }
    public long Sent { get; private set; }
    public (double In, double Out)? Sample(long received, long sent, TimeSpan elapsed)
    {
        var last = previous;
        previous = (received, sent, elapsed);
        if (last is not { } p || elapsed <= p.At || received < p.In || sent < p.Out) return null;
        Received += received - p.In; Sent += sent - p.Out;
        return (NetworkMeasurements.MegabitsPerSecond(received - p.In, elapsed - p.At),
            NetworkMeasurements.MegabitsPerSecond(sent - p.Out, elapsed - p.At));
    }
}
