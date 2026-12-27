namespace Zapret.Core.LiveTools;

public static class PeripheralMetrics
{
    public static double Axis(short n) => n < 0 ? n / 32768d : n / 32767d;
    public static double Deviation(short x, short y) =>
        100 * Math.Min(1, Math.Sqrt(Math.Pow(Axis(x), 2) + Math.Pow(Axis(y), 2)));

    // Short quiet stereo calibration tone with a rounded attack/release. No microphone samples are stored.
    public static MemoryStream ChannelTone(bool left)
    {
        const int rate = 44100, frames = rate / 2, length = frames * 4;
        var stream = new MemoryStream(44 + length);
        using var writer = new BinaryWriter(stream, System.Text.Encoding.ASCII, true);
        writer.Write("RIFF"u8); writer.Write(length + 36); writer.Write("WAVEfmt "u8);
        writer.Write(16); writer.Write((short)1); writer.Write((short)2); writer.Write(rate);
        writer.Write(rate * 4); writer.Write((short)4); writer.Write((short)16);
        writer.Write("data"u8); writer.Write(length);
        for (int i = 0; i < frames; i++)
        {
            double gain = Math.Min(1, Math.Min(i, frames - 1 - i) / 600d);
            short sample = (short)(gain * 3000 * Math.Sin(2 * Math.PI * 500 * i / rate));
            writer.Write(left ? sample : (short)0); writer.Write(left ? (short)0 : sample);
        }
        stream.Position = 0;
        return stream;
    }
}
