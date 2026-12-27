namespace Zapret.Core;

public sealed record DownloadProgress(long Received, long Total)
{
    public double Percentage => Total <= 0 ? 0 : Math.Clamp(Received * 100d / Total, 0, 100);
    public int Percent => (int)Percentage;
}

public sealed class DownloadRate
{
    private long previousBytes;
    private TimeSpan previousTime, lastData;
    private double rate;

    public double Sample(long received, TimeSpan elapsed)
    {
        if (elapsed <= previousTime) return rate;
        long bytes = Math.Max(0, received - previousBytes);
        double instant = bytes / (elapsed - previousTime).TotalSeconds;
        if (bytes > 0) lastData = elapsed;
        rate = elapsed - lastData >= TimeSpan.FromSeconds(1) ? 0 :
            rate == 0 ? instant : rate * 0.6 + instant * 0.4;
        previousBytes = received;
        previousTime = elapsed;
        return rate;
    }
}
