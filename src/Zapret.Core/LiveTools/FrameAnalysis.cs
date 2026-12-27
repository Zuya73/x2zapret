using System.Globalization;
using Microsoft.VisualBasic.FileIO;

namespace Zapret.Core.LiveTools;

public sealed record FrameSeries(string Name, double[] Milliseconds)
{
    public override string ToString() => $"{Name} · {Milliseconds.Length:N0} кадров";
}

public sealed record FrameAnalysis(int Count, double Average, double? Low1, double? Low01,
    double MaximumMs, int Slow, double[] Peaks)
{
    public string Summary => $"Кадров {Count:N0}  ·  средний FPS {Average:0.#}  ·  1% low {SessionMetrics.Value(Low1)}  ·  0,1% low {SessionMetrics.Value(Low01)}\n" +
        $"Пик времени кадра {MaximumMs:0.##} мс  ·  дольше 33,3 мс — {Slow:N0}";
    public string Advice => Low1 == null ? "Для 1% low нужно 100 кадров, для 0,1% low — 1 000." :
        Low1 < Average * .65 ? "Есть выраженные просадки. Сравните пики времени кадра с нагрузкой на процессор и видеокарту. Повторите замер без фоновых загрузок." :
        "Разница между средним FPS и 1% low умеренная. Для оценки задержек сравните результаты с сетевыми измерениями.";

    public static FrameAnalysis Calculate(double[] times)
    {
        if (times.Length == 0 || times.Any(t => !double.IsFinite(t) || t is <= 0 or > 60_000))
            throw new InvalidDataException("Некорректное время кадра.");
        var sorted = times.OrderDescending().ToArray();
        double? Low(int scale) => times.Length < scale ? null :
            1000d / sorted.Take((times.Length + scale - 1) / scale).Average();
        // Peak-preserving buckets keep short stalls visible even for long captures.
        var peaks = times.Chunk((times.Length + 359) / 360).Select(c => c.Max()).ToArray();
        return new(times.Length, 1000d / times.Average(), Low(100), Low(1000), sorted[0],
            times.Count(t => t > 1000d / 30), peaks);
    }

    public const long MaxBytes = 64L * 1024 * 1024;
    public static FrameSeries[] Read(TextReader reader, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        string header = reader.ReadLine()?.TrimStart('\uFEFF') ?? "";
        string separator = header.Contains(';') ? ";" : ",";
        string[] columns = header.Split(separator).Select(c => c.Trim().Trim('"')).ToArray();
        int Index(string name) => Array.FindIndex(columns, n => string.Equals(n, name, StringComparison.OrdinalIgnoreCase));
        int duration = Index("FrameTime");
        if (duration < 0) duration = Index("MsBetweenPresents");
        if (duration < 0) throw new InvalidDataException("Нужен CSV PresentMon со столбцом FrameTime или MsBetweenPresents в мс.");
        int app = Index("Application"), pid = Index("ProcessID"), chain = Index("SwapChainAddress");
        var groups = new Dictionary<(string App, string Pid, string Chain), List<double>>();
        using var parser = new TextFieldParser(reader) { HasFieldsEnclosedInQuotes = true };
        parser.SetDelimiters(separator);
        int count = 0;
        while (!parser.EndOfData)
        {
            token.ThrowIfCancellationRequested();
            if (++count > 1_000_000) throw new InvalidDataException("Выберите файл до миллиона кадров.");
            string[]? cells;
            try { cells = parser.ReadFields(); }
            catch (MalformedLineException) { throw new InvalidDataException($"Не удалось прочитать строку {parser.ErrorLineNumber} CSV."); }
            if (cells == null || cells.Length != columns.Length) continue;
            var value = separator == ";" ? cells[duration].Replace(',', '.') : cells[duration];
            if (!double.TryParse(value, NumberStyles.Float, CultureInfo.InvariantCulture, out var ms) ||
                !double.IsFinite(ms) || ms is <= 0 or > 60_000) continue;
            string Field(int index) => index < 0 ? "" : new string(cells[index].Where(c => !char.IsControl(c)).Take(128).ToArray());
            var key = (Field(app), Field(pid), Field(chain));
            if (!groups.TryGetValue(key, out var frames))
            {
                if (groups.Count >= 512) throw new InvalidDataException("Слишком много потоков кадров. Выберите запись одной игры.");
                groups[key] = frames = [];
            }
            frames.Add(ms);
        }
        if (groups.Count == 0) throw new InvalidDataException("В таблице нет положительных значений времени кадра.");
        return groups.OrderByDescending(g => g.Value.Count).Select(g =>
        {
            var label = string.Join(" · ", new[] { Path.GetFileName(g.Key.App), g.Key.Pid, g.Key.Chain }.Where(s => s.Length > 0));
            return new FrameSeries(label.Length == 0 ? "Запись" : label, g.Value.ToArray());
        }).ToArray();
    }
}
