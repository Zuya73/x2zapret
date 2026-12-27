using Zapret.Core.LiveTools;

internal static class LiveToolsTests
{
    internal static void Run(Action<string, Action> check)
    {
        var start = DateTimeOffset.Parse("2026-01-01T12:00:00Z");
        LivePoint Sample(int i, double? remote, double? local = 1) => new(start.AddSeconds(i), remote, local);
        check("Live latency preserves missing replies and compares adjacent samples only", () =>
        {
            var points = new[] { Sample(0, 10), Sample(1, 30), Sample(2, null), Sample(3, 100) };
            var summary = SessionMetrics.Latency(points);
            Assert(summary.Received == 3 && summary.JitterMs == 20 && summary.LossPercent == 25);
            Assert(SessionMetrics.Latency(points, true).AverageMs == 1);
        });
        check("Live interruptions require consecutive losses and distinguish an open interval", () =>
        {
            var points = new[] { Sample(0, null), Sample(1, 15), Sample(2, null), Sample(3, null),
                Sample(4, 25), Sample(5, null), Sample(6, null), Sample(7, null) };
            var gaps = SessionMetrics.Interruptions(points).ToArray();
            Assert(gaps.Length == 2 && gaps[0].Start == start.AddSeconds(2) && gaps[0].Recovered == start.AddSeconds(4));
            Assert(gaps[1].Misses == 3 && gaps[1].Recovered == null);
        });
        check("Lag diagnostics make no positive claim about an absent router or unavailable sensors", () =>
        {
            var points = Enumerable.Range(0, 8).Select(i => Sample(i, 18, null)).ToArray();
            string report = SessionMetrics.Report(points, false, "Проверка");
            Assert(report.Contains("нельзя оценить") && !report.Contains("Шлюз отвечает стабильно"));
            Assert(!report.Contains("Температура CPU") && !report.Contains("Шлюз ·"));
            Assert(SessionMetrics.Advice(points.Select(p => p with { Cpu = 95, CpuC = 94 }).ToArray(), false).Contains("охлаждение"));
        });
        check("Adapter rates use actual elapsed time and tolerate a reset of network counters", () =>
        {
            var counter = new TrafficCounter();
            Assert(counter.Sample(100, 200, TimeSpan.Zero) == null);
            var rate = counter.Sample(1_000_100, 500_200, TimeSpan.FromSeconds(2));
            Assert(rate?.In == 4 && rate?.Out == 2);
            Assert(counter.Sample(0, 0, TimeSpan.FromSeconds(3)) == null);
            Assert(counter.Sample(250_000, 0, TimeSpan.FromSeconds(4))?.In == 2);
            Assert(counter.Received == 1_250_000 && counter.Sent == 500_000);
        });
        check("PresentMon groups separate swap chains and quoted process names before analysis", () =>
        {
            var rows = FrameAnalysis.Read(new StringReader("Application,ProcessID,SwapChainAddress,FrameTime\n\"Game, One.exe\",1,A,10\n\"Game, One.exe\",1,A,20\n\"Game, One.exe\",1,B,50\nOther.exe,2,A,NaN"), default);
            Assert(rows.Length == 2 && rows[0].Milliseconds.SequenceEqual([10d, 20d]) && rows[1].Milliseconds.Single() == 50);
            var old = FrameAnalysis.Read(new StringReader("Application;MsBetweenPresents\nGame;0\nGame;16,6\nGame;NA"), default);
            Assert(old.Single().Milliseconds.Single() == 16.6);
        });
        check("PresentMon rejects missing metrics and responds to cancellation", () =>
        {
            try { FrameAnalysis.Read(new StringReader("Name,Latency\nfoo,15"), default); throw new Exception("Invalid input accepted"); }
            catch (InvalidDataException) { }
            try { FrameAnalysis.Read(new StringReader("FrameTime\n10"), new CancellationToken(true)); throw new Exception("Cancellation ignored"); }
            catch (OperationCanceledException) { }
        });
        check("FPS lows use the slowest frame times and preserve isolated stalls on a compact chart", () =>
        {
            var frames = Enumerable.Repeat(10d, 990).Concat(Enumerable.Repeat(20d, 9)).Append(120d).ToArray();
            var result = FrameAnalysis.Calculate(frames);
            Assert(Math.Abs(result.Average - 1000000d / 10200) < 1e-8);
            Assert(Math.Abs(result.Low1!.Value - 1000d / 30) < 1e-8 && result.Low01 == 1000d / 120);
            Assert(result.Peaks.Length <= 360 && result.Peaks.Max() == 120 && result.Slow == 1);
            Assert(FrameAnalysis.Calculate([5, 10]) is { Low1: null, Low01: null });
        });
        check("Controller deflection handles signed endpoints and clamps diagonal reach", () =>
        {
            Assert(PeripheralMetrics.Axis(short.MinValue) == -1 && PeripheralMetrics.Axis(short.MaxValue) == 1);
            Assert(PeripheralMetrics.Deviation(0, 0) == 0 && PeripheralMetrics.Deviation(short.MinValue, short.MaxValue) == 100);
            Assert(PeripheralMetrics.Deviation(-16384, 0) == 50);
        });
        check("Stereo tests send a bounded calibration signal exclusively to the selected channel", () =>
        {
            foreach (bool left in new[] { false, true })
            {
                using var tone = PeripheralMetrics.ChannelTone(left);
                var bytes = tone.ToArray();
                Assert(tone.Position == 0 && bytes.Length == 44 + 44100 * 2 && bytes.AsSpan(0, 4).SequenceEqual("RIFF"u8));
                int peak = 0;
                for (int i = 44; i < bytes.Length; i += 4)
                {
                    int l = Math.Abs((int)BitConverter.ToInt16(bytes, i)), r = Math.Abs((int)BitConverter.ToInt16(bytes, i + 2));
                    Assert((left ? r : l) == 0);
                    peak = Math.Max(peak, l + r);
                }
                Assert(peak is > 2500 and <= 3000);
            }
        });
    }
    private static void Assert(bool success) { if (!success) throw new InvalidOperationException("Live tools regression"); }
}
