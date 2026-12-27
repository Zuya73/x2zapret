using System.Media;
using System.Runtime.InteropServices;
using System.Windows.Controls;
using Zapret.Core.LiveTools;

namespace Zapret.Desktop;

internal sealed partial class LivePage
{
    private void AudioTest()
    {
        Heading("Левый и правый каналы");
        Note("Уменьшите громкость перед тестом. Короткий сигнал прозвучит на устройстве вывода Windows по умолчанию. При включённом монозвуке его слышно с обеих сторон.");
        var left = Button("Левый канал"); var right = Button("Правый канал");
        Bar(left, right);
        var tone = Add(Label("", 13, "MutedBrush"));
        SoundPlayer? player = null;
        MemoryStream? stream = null;
        void Release()
        {
            player?.Stop(); player?.Dispose(); player = null;
            stream?.Dispose(); stream = null;
        }
        leave += Release;
        void Play(bool isLeft)
        {
            Release();
            try
            {
                stream = PeripheralMetrics.ChannelTone(isLeft);
                player = new SoundPlayer(stream);
                player.Load(); player.Play();
                tone.Text = isLeft ? "Сигнал отправлен в левый канал." : "Сигнал отправлен в правый канал.";
            }
            catch (Exception e) { Release(); tone.Text = "Не удалось воспроизвести сигнал. " + e.Message; }
        }
        left.Click += (_, _) => Play(true);
        right.Click += (_, _) => Play(false);

        Heading("Уровень микрофона");
        Note("После запуска говорите в микрофон по умолчанию. Обрабатывается только уровень звука. Аудио остаётся в оперативной памяти, не сохраняется в файл и не отправляется в сеть.");
        Controls("Проверить микрофон");
        var level = Add(new ProgressBar { Height = 12, Minimum = 0, Maximum = 100 });
        var summary = Add(Label(""));
        run = async token =>
        {
            level.Value = 0; summary.Text = "";
            using var mic = new Microphone();
            double peak = 0;
            status.Text = "Проверяем микрофон в течение 20 секунд…";
            var clock = System.Diagnostics.Stopwatch.StartNew();
            while (clock.Elapsed.TotalSeconds < 20)
            {
                await Task.Delay(75, token);
                if (mic.Poll() is not double n) continue;
                peak = Math.Max(peak, n);
                level.Value = n;
                summary.Text = $"Сейчас {n:0.0}%   ·   пик {peak:0.0}%";
            }
            status.Text = peak switch {
                >= 99 => "Сигнал достигает предела. Уменьшите усиление микрофона и повторите тест.",
                < .4 => "Сигнал очень слабый. Проверьте выбранное устройство, разрешения и кнопку выключения микрофона.",
                _ => "Микрофон передаёт сигнал."
            };
        };
    }
}

// Poll completed PCM buffers on the UI thread. The driver owns queued headers until reset.
internal sealed class Microphone : IDisposable
{
    [StructLayout(LayoutKind.Sequential, Pack = 2)]
    private struct Format
    {
        public ushort Tag, Channels;
        public uint Rate, BytesPerSecond;
        public ushort Alignment, Bits, Extra;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct Header
    {
        public IntPtr Data;
        public uint Length, Recorded;
        public UIntPtr User;
        public uint Flags, Loops;
        public IntPtr Next;
        public UIntPtr Reserved;
    }
    [DllImport("winmm.dll")] private static extern uint waveInOpen(out IntPtr handle, uint device, ref Format format, IntPtr callback, IntPtr user, uint flags);
    [DllImport("winmm.dll")] private static extern uint waveInPrepareHeader(IntPtr handle, IntPtr header, int bytes);
    [DllImport("winmm.dll")] private static extern uint waveInUnprepareHeader(IntPtr handle, IntPtr header, int bytes);
    [DllImport("winmm.dll")] private static extern uint waveInAddBuffer(IntPtr handle, IntPtr header, int bytes);
    [DllImport("winmm.dll")] private static extern uint waveInStart(IntPtr handle);
    [DllImport("winmm.dll")] private static extern uint waveInReset(IntPtr handle);
    [DllImport("winmm.dll")] private static extern uint waveInClose(IntPtr handle);

    private const int Samples = 2205;
    private static readonly int HeaderSize = Marshal.SizeOf<Header>();
    private readonly List<IntPtr> headers = [];
    private readonly short[] samples = new short[Samples];
    private IntPtr handle;
    private static void Check(uint result)
    {
        if (result != 0) throw new InvalidOperationException($"Не удалось получить звук с микрофона. Проверьте устройство и доступ в Windows. Код {result}.");
    }
    internal Microphone()
    {
        var format = new Format { Tag = 1, Channels = 1, Rate = 44100, BytesPerSecond = 88200, Bits = 16, Alignment = 2 };
        Check(waveInOpen(out handle, uint.MaxValue, ref format, IntPtr.Zero, IntPtr.Zero, 0));
        try
        {
            for (int i = 0; i < 6; i++)
            {
                var h = Marshal.AllocHGlobal(HeaderSize + Samples * 2);
                headers.Add(h);
                Marshal.StructureToPtr(new Header { Data = h + HeaderSize, Length = Samples * 2 }, h, false);
                Check(waveInPrepareHeader(handle, h, HeaderSize));
                Check(waveInAddBuffer(handle, h, HeaderSize));
            }
            Check(waveInStart(handle));
        }
        catch { Dispose(); throw; }
    }
    internal double? Poll()
    {
        int peak = -1;
        foreach (var h in headers)
        {
            var header = Marshal.PtrToStructure<Header>(h);
            if ((header.Flags & 1) == 0) continue; // WHDR_DONE
            int count = (int)Math.Min(header.Recorded / 2, Samples);
            Marshal.Copy(header.Data, samples, 0, count);
            for (int i = 0; i < count; i++) peak = Math.Max(peak, Math.Abs((int)samples[i]));
            Check(waveInAddBuffer(handle, h, HeaderSize));
        }
        return peak < 0 ? null : peak * 100d / 32768;
    }
    public void Dispose()
    {
        if (handle == IntPtr.Zero) return;
        waveInReset(handle);
        Array.Clear(samples);
        foreach (var h in headers)
        {
            if (waveInUnprepareHeader(handle, h, HeaderSize) != 0) continue;
            Marshal.Copy(samples, 0, h + HeaderSize, Samples);
            Marshal.FreeHGlobal(h);
        }
        headers.Clear();
        waveInClose(handle); handle = IntPtr.Zero;
    }
}
