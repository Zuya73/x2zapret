using System.Diagnostics;
using System.Security.Cryptography;
using System.Text.RegularExpressions;

namespace Zapret.Core;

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
        RejectLinkedPath(destination);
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
            using var response = await UpdateHttp.GetAsync(client, update.DownloadUrl, "application/octet-stream", cancellationToken);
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
            RejectLinkedPath(destination);
            File.Move(partial, destination, overwrite: true);
            RemoveLegacyCopies(cacheDirectory, filename);
            return destination;
        }
        finally
        {
            File.Delete(partial);
        }
    }

    // Keep this read handle open through Process.Start so the installer cannot be replaced after verification on Windows.
    public static async Task<FileStream> OpenVerifiedAsync(string path, AppUpdate update, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        RejectLinkedPath(path);
        if (Path.GetFileName(path) != $"x2zapret-Setup-{update.Version.ToString(3)}-x64.exe" ||
            !UpdateManifest.TrustedDownload(update.DownloadUrl) || update.Size is < 4096 or > UpdateManifest.MaximumInstallerSize)
            throw new InvalidDataException("Не удалось подтвердить путь установщика.");
        var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read, 65536, useAsync: true);
        try
        {
            if (!await VerifyAsync(stream, update.Size, Convert.FromHexString(update.Sha256), token).ConfigureAwait(false))
                throw new InvalidDataException("Файл установщика изменился. Запуск отменён.");
            return stream;
        }
        catch { stream.Dispose(); throw; }
    }

    private static void RejectLinkedPath(string path)
    {
        for (FileSystemInfo? item = new FileInfo(path); item != null; item = Directory.GetParent(item.FullName))
            if (item.Exists && item.Attributes.HasFlag(FileAttributes.ReparsePoint))
                throw new InvalidDataException("В каталоге обновлений обнаружена ссылка. Установка остановлена.");
    }

    private static async Task<bool> VerifyAsync(FileStream stream, long size, byte[] hash, CancellationToken token)
    {
        if (stream.Length != size || stream.ReadByte() != 'M' || stream.ReadByte() != 'Z') return false;
        stream.Position = 0;
        return CryptographicOperations.FixedTimeEquals(await SHA256.HashDataAsync(stream, token).ConfigureAwait(false), hash);
    }

    private static async Task<bool> IsVerifiedAsync(string path, long size, byte[] hash, CancellationToken token)
    {
        try
        {
            await using var stream = new FileStream(path, FileMode.Open, FileAccess.Read,
                FileShare.Read | FileShare.Delete, 65536, useAsync: true);
            return await VerifyAsync(stream, size, hash, token);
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
