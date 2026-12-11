using System.Net.Http;
using System.Security.Cryptography;

namespace Zapret.Desktop.Runtime;

internal static class TelegramProxy
{
    private const string Release = "v1.12.0";
    private const string FileName = "TgWsProxy_windows.exe";
    private const long DownloadSize = 21_843_941;
    private const string Sha256 = "859575ced24c65fadfa189bef8c75611f3f0a149633e553320434625fa84d67a";
    private static readonly HttpClient Client = new();
    private static readonly Uri DownloadUrl = new($"https://github.com/Flowseal/tg-ws-proxy/releases/download/{Release}/{FileName}");

    internal static string CacheDirectory(string dataRoot) => Path.Combine(dataRoot, $"telegram-proxy-{Release}");

    // Keep the verified executable open with shared read access until Explorer has launched it.
    internal static async Task<FileStream> PrepareAsync(string dataRoot, IProgress<int> progress, CancellationToken cancellationToken)
    {
        string directory = CacheDirectory(dataRoot);
        EnsureRegularDirectory(dataRoot);
        EnsureRegularDirectory(directory);
        // The desktop instance and the proxy button serialize preparation.
        foreach (string abandoned in Directory.EnumerateFiles(directory, "*.download"))
        {
            if (!Guid.TryParseExact(Path.GetFileNameWithoutExtension(abandoned), "N", out _)) continue;
            try { File.Delete(abandoned); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
        }
        string path = Path.Combine(directory, FileName);
        if (await OpenVerifiedAsync(path, cancellationToken) is { } cached)
            return cached;

        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(TimeSpan.FromMinutes(5));
        CancellationToken token = timeout.Token;
        string partial = Path.Combine(directory, $"{Guid.NewGuid():N}.download");
        try
        {
            using var response = await Client.GetAsync(DownloadUrl, HttpCompletionOption.ResponseHeadersRead, token);
            response.EnsureSuccessStatusCode();
            if (response.Content.Headers.ContentLength is long length && length != DownloadSize)
                throw new InvalidDataException("Размер файла TG WS Proxy отличается от опубликованного.");

            await using var input = await response.Content.ReadAsStreamAsync(token);
            var buffer = new byte[65_536];
            long received = 0;
            int lastPercent = 0;
            await using (var output = new FileStream(partial, FileMode.CreateNew, FileAccess.Write, FileShare.None, buffer.Length, useAsync: true))
            {
                int count;
                while ((count = await input.ReadAsync(buffer.AsMemory(), token)) != 0)
                {
                    received += count;
                    if (received > DownloadSize)
                        throw new InvalidDataException("Размер файла TG WS Proxy отличается от опубликованного.");
                    await output.WriteAsync(buffer.AsMemory(0, count), token);
                    int percent = (int)(received * 100 / DownloadSize);
                    if (percent == lastPercent) continue;
                    lastPercent = percent;
                    progress.Report(percent);
                }
            }

            var verified = await OpenVerifiedAsync(partial, token) ?? throw InvalidDownload();
            await verified.DisposeAsync();
            token.ThrowIfCancellationRequested();
            File.Move(partial, path, overwrite: true);
            return await OpenVerifiedAsync(path, token) ?? throw InvalidDownload();
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            throw new TimeoutException("Не удалось вовремя скачать TG WS Proxy. Проверьте доступ к GitHub и повторите попытку.");
        }
        finally
        {
            try { File.Delete(partial); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
        }
    }

    private static void EnsureRegularDirectory(string path)
    {
        var directory = Directory.CreateDirectory(path);
        if ((directory.Attributes & FileAttributes.ReparsePoint) != 0)
            throw new IOException("Папка TG WS Proxy перенаправлена. Восстановите обычную папку данных x2zapret.");
    }

    private static async Task<FileStream?> OpenVerifiedAsync(string path, CancellationToken token)
    {
        if (!File.Exists(path)) return null;
        if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
            throw new IOException("Файл TG WS Proxy перенаправлен. Проверьте папку данных x2zapret.");

        var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read, 65_536, useAsync: true);
        try
        {
            if (stream.Length == DownloadSize &&
                CryptographicOperations.FixedTimeEquals(await SHA256.HashDataAsync(stream, token), Convert.FromHexString(Sha256)))
                return stream;
        }
        catch
        {
            await stream.DisposeAsync();
            throw;
        }
        await stream.DisposeAsync();
        return null;
    }

    private static InvalidDataException InvalidDownload() =>
        new("Контрольная сумма TG WS Proxy не совпала. Повторите загрузку.");

    internal static void LaunchFromExplorer(string path)
    {
        const int desktopWindow = 8; // SWC_DESKTOP
        const int requireDispatch = 1; // SWFO_NEEDDISPATCH
        const int showNormal = 1; // SW_SHOWNORMAL

        // Use the interactive desktop's Explorer so the proxy runs as the signed-in user.
        var type = Type.GetTypeFromCLSID(new Guid("9BA05972-F6A8-11CF-A442-00A0C90A8F39"), throwOnError: true)!;
        dynamic windows = Activator.CreateInstance(type)!;
        object desktopLocation = 0; // CSIDL_DESKTOP
        object root = null!;
        dynamic? desktop = windows.FindWindowSW(ref desktopLocation, ref root, desktopWindow, out int hwnd, requireDispatch);
        if ((object?)desktop is null || hwnd == 0)
            throw new InvalidOperationException("Рабочий стол Windows недоступен.");

        desktop!.Document.Application.ShellExecute(path, "", Path.GetDirectoryName(path), "open", showNormal);
    }
}
