using System.Diagnostics;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace Zapret.Core;

public sealed record AppUpdate(Version Version, string Tag, Uri DownloadUrl, long Size, string Sha256);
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

public static class UpdateManifest
{
    public const string ApiUrl = "https://api.github.com/repos/Zuya73/x2zapret/releases?per_page=30";
    public const string DownloadPrefix = "/Zuya73/x2zapret/releases/download/";
    private const string LegacyDownloadPrefix = "/Zuya73/Z-zapret/releases/download/";
    public const long MaximumInstallerSize = 300L * 1024 * 1024;

    public static Version CurrentVersion
    {
        get
        {
            var version = typeof(AppSettings).Assembly.GetName().Version ?? new Version(0, 1, 0);
            return new(version.Major, version.Minor, Math.Max(version.Build, 0));
        }
    }

    public static bool TrustedDownload(Uri uri) => uri.IsAbsoluteUri && uri.Scheme == Uri.UriSchemeHttps &&
        uri.Host.Equals("github.com", StringComparison.OrdinalIgnoreCase) && uri.IsDefaultPort &&
        uri.Query.Length == 0 && uri.Fragment.Length == 0 &&
        uri.UserInfo.Length == 0 && (uri.AbsolutePath.StartsWith(DownloadPrefix, StringComparison.Ordinal) ||
            uri.AbsolutePath.StartsWith(LegacyDownloadPrefix, StringComparison.Ordinal));

    public static AppUpdate? Parse(string json, Version current)
    {
        try
        {
            using var document = JsonDocument.Parse(json);
            return ParseReleases(document.RootElement, current);
        }
        catch (Exception error) when (error is JsonException or InvalidOperationException or KeyNotFoundException or FormatException)
        {
            throw new InvalidDataException("Не удалось прочитать сведения об обновлениях с GitHub. Повторите проверку позже.", error);
        }
    }

    private static AppUpdate? ParseReleases(JsonElement releases, Version current)
    {
        var candidates = new List<(Version Version, string Tag, JsonElement Release)>();
        foreach (var release in releases.EnumerateArray())
        {
            if (release.GetProperty("draft").GetBoolean() || release.GetProperty("prerelease").GetBoolean()) continue;
            string tag = release.GetProperty("tag_name").GetString() ?? "";
            var match = Regex.Match(tag, @"^desktop-v([0-9]+\.[0-9]+\.[0-9]+)\z", RegexOptions.CultureInvariant);
            if (match.Success && Version.TryParse(match.Groups[1].Value, out var version) && version > current)
                candidates.Add((version, tag, release));
        }
        if (candidates.Count == 0) return null;
        var latest = candidates.OrderByDescending(x => x.Version).First();
        string filename = $"x2zapret-Setup-{latest.Version.ToString(3)}-x64.exe";
        string assetPath = $"{latest.Tag}/{filename}";
        foreach (var asset in latest.Release.GetProperty("assets").EnumerateArray())
        {
            if (asset.GetProperty("name").GetString() != filename) continue;
            if (!Uri.TryCreate(asset.GetProperty("browser_download_url").GetString(), UriKind.Absolute, out var uri) ||
                !TrustedDownload(uri) || (uri.AbsolutePath != DownloadPrefix + assetPath && uri.AbsolutePath != LegacyDownloadPrefix + assetPath))
                throw new InvalidDataException("Адрес установщика не соответствует выпуску x2zapret. Скачивание остановлено.");
            long size = asset.GetProperty("size").GetInt64();
            string digest = asset.TryGetProperty("digest", out var value) ? value.GetString() ?? "" : "";
            if (size is < 4096 or > MaximumInstallerSize || !Regex.IsMatch(digest, @"^sha256:[0-9a-fA-F]{64}\z"))
                throw new InvalidDataException("Не хватает данных для проверки установщика. Обновление пока недоступно; повторите проверку позже.");
            return new(latest.Version, latest.Tag, uri, size, digest[7..].ToLowerInvariant());
        }
        throw new InvalidDataException($"В релизе {latest.Tag} отсутствует установщик {filename}.");
    }
}

public static class UpdateDownloader
{
    public static async Task<string> DownloadAsync(HttpClient client, AppUpdate update, string cacheDirectory,
        IProgress<DownloadProgress> progress, CancellationToken cancellationToken)
    {
        if (!UpdateManifest.TrustedDownload(update.DownloadUrl) || update.Size is < 4096 or > UpdateManifest.MaximumInstallerSize ||
            !Regex.IsMatch(update.Sha256, @"^[0-9a-fA-F]{64}\z")) throw new InvalidDataException("Не удалось проверить сведения об обновлении. Повторите поиск новой версии.");
        Directory.CreateDirectory(cacheDirectory);
        cancellationToken.ThrowIfCancellationRequested();
        string filename = $"x2zapret-Setup-{update.Version.ToString(3)}-x64.exe";
        string folder = Path.Combine(cacheDirectory, update.Sha256.ToLowerInvariant());
        string destination = Path.Combine(folder, filename);
        byte[] expectedHash = Convert.FromHexString(update.Sha256);
        if (await IsVerifiedAsync(destination, update.Size, expectedHash, cancellationToken))
        {
            RemoveLegacyCopies(cacheDirectory, filename);
            progress.Report(new(update.Size, update.Size));
            return destination;
        }

        string partial = Path.Combine(cacheDirectory, $"{Guid.NewGuid():N}.download");
        try
        {
            using var response = await client.GetAsync(update.DownloadUrl, HttpCompletionOption.ResponseHeadersRead, cancellationToken);
            response.EnsureSuccessStatusCode();
            if (response.Content.Headers.ContentLength is long length && length != update.Size)
                throw new InvalidDataException("Размер скачиваемого установщика изменился. Повторите проверку обновлений.");
            await using var input = await response.Content.ReadAsStreamAsync(cancellationToken);
            using var hash = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
            long received = 0; var buffer = new byte[65536];
            var reportClock = Stopwatch.StartNew();
            await using (var output = new FileStream(partial, FileMode.CreateNew, FileAccess.Write, FileShare.None, 65536, useAsync: true))
            {
                while (true)
                {
                    int count = await input.ReadAsync(buffer, cancellationToken);
                    if (count == 0) break;
                    received += count;
                    if (received > update.Size) throw new InvalidDataException("Размер скачанного файла отличается от ожидаемого. Установка отменена; повторите загрузку.");
                    hash.AppendData(buffer, 0, count);
                    await output.WriteAsync(buffer.AsMemory(0, count), cancellationToken);
                    if (received == update.Size || reportClock.ElapsedMilliseconds >= 100)
                    {
                        progress.Report(new(received, update.Size));
                        reportClock.Restart();
                    }
                }
                await output.FlushAsync(cancellationToken);
                output.Flush(flushToDisk: true);
            }
            if (received != update.Size || !CryptographicOperations.FixedTimeEquals(hash.GetHashAndReset(), expectedHash))
                throw new InvalidDataException("Скачанный установщик повреждён или отличается от опубликованного. Установка отменена; скачайте обновление ещё раз.");
            using (var header = File.OpenRead(partial))
                if (header.ReadByte() != 'M' || header.ReadByte() != 'Z') throw new InvalidDataException("Вместо установщика получен другой файл. Установка отменена; попробуйте загрузить обновление позже.");
            cancellationToken.ThrowIfCancellationRequested();
            Directory.CreateDirectory(folder);
            File.Move(partial, destination, overwrite: true);
            RemoveLegacyCopies(cacheDirectory, filename);
            return destination;
        }
        finally
        {
            File.Delete(partial);
        }
    }

    private static async Task<bool> IsVerifiedAsync(string path, long size, byte[] hash, CancellationToken token)
    {
        try
        {
            await using var stream = new FileStream(path, FileMode.Open, FileAccess.Read,
                FileShare.Read | FileShare.Delete, 65536, useAsync: true);
            if (stream.Length != size || stream.ReadByte() != 'M' || stream.ReadByte() != 'Z') return false;
            stream.Position = 0;
            return CryptographicOperations.FixedTimeEquals(await SHA256.HashDataAsync(stream, token), hash);
        }
        catch (FileNotFoundException) { return false; }
        catch (DirectoryNotFoundException) { return false; }
    }

    private static void RemoveLegacyCopies(string cacheDirectory, string filename)
    {
        try
        {
            foreach (var directory in new DirectoryInfo(cacheDirectory).EnumerateDirectories())
            {
                if (!Guid.TryParseExact(directory.Name, "N", out _) ||
                    (directory.Attributes & FileAttributes.ReparsePoint) != 0) continue;
                string path = Path.Combine(directory.FullName, filename);
                if (!File.Exists(path)) continue;
                try
                {
                    File.Delete(path);
                    if (!directory.EnumerateFileSystemInfos().Any()) directory.Delete();
                }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
            }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
    }
}
