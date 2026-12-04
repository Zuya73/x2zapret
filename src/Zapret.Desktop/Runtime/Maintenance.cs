using System.Diagnostics;
using System.Net.Http;
using System.Text.Json;
using Zapret.Core;

namespace Zapret.Desktop.Runtime;

public sealed class Maintenance(AppPaths paths)
{
    private static readonly HttpClient Http = new() { Timeout = TimeSpan.FromSeconds(20) };
    private const string Upstream = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/main/";

    public async Task UpdateIpSetAsync(CancellationToken cancellationToken)
    {
        string text = await Http.GetStringAsync(Upstream + ".service/ipset-service.txt", cancellationToken);
        var lines = text.Split(['\r', '\n'], StringSplitOptions.RemoveEmptyEntries);
        if (lines.Length is < 100 or > 200_000 || lines.Any(x => !Validation.IpOrSubnet(x.Trim())))
            throw new InvalidDataException("Список адресов не прошёл проверку. Предыдущий список сохранён.");
        AtomicFile.Write(Path.Combine(paths.Lists, "ipset-all.txt.backup"), string.Join('\n', lines.Distinct()) + "\n");
    }

    public async Task UpdateHostsAsync(CancellationToken cancellationToken)
    {
        string text = await Http.GetStringAsync(Upstream + ".service/hosts", cancellationToken);
        if (text.Length is < 10 or > 256_000) throw new InvalidDataException("Получен неожиданный файл адресов hosts. Изменения не применены; повторите загрузку позже.");
        ModifyHosts(text);
    }

    public void ModifyHosts(string? replacement)
    {
        string path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), "drivers", "etc", "hosts");
        byte[] bytes = File.Exists(path) ? File.ReadAllBytes(path) : [];
        // Latin-1 is a lossless byte mapping for BOM-less hosts, including legacy ANSI comments.
        System.Text.Encoding encoding = bytes.AsSpan().StartsWith(new byte[] { 0xFF, 0xFE }) ? System.Text.Encoding.Unicode :
            bytes.AsSpan().StartsWith(new byte[] { 0xFE, 0xFF }) ? System.Text.Encoding.BigEndianUnicode :
            bytes.AsSpan().StartsWith(new byte[] { 0xEF, 0xBB, 0xBF }) ? new System.Text.UTF8Encoding(true) : System.Text.Encoding.Latin1;
        int preamble = encoding.GetPreamble().Length;
        string original = encoding.GetString(bytes, Math.Min(preamble, bytes.Length), Math.Max(0, bytes.Length - preamble));
        if (replacement == null && !original.Contains(HostsBlock.Begin, StringComparison.Ordinal)) return;
        string changed = HostsBlock.Merge(original, replacement);
        string backups = Path.Combine(paths.Root, "hosts-backups");
        Directory.CreateDirectory(backups);
        File.WriteAllBytes(Path.Combine(backups, DateTime.UtcNow.ToString("yyyyMMdd-HHmmss-fffffff") + ".hosts"), bytes);
        // Preserve hosts ACL and attributes by writing through the existing file.
        File.WriteAllText(path, changed, encoding);
    }

    public async Task<IReadOnlyList<ProbeTarget>> LoadDpiTargetsAsync(CancellationToken cancellationToken)
    {
        string json;
        string cache = Path.Combine(paths.Root, "dpi-suite.json");
        try { json = await Http.GetStringAsync("https://hyperion-cs.github.io/dpi-checkers/ru/tcp-16-20/suite.v2.json", cancellationToken); }
        // Blocked or slow networks often time out instead of failing fast; both fall back to the last good list.
        catch (Exception error) when (error is HttpRequestException || error is TaskCanceledException && !cancellationToken.IsCancellationRequested)
        {
            if (!File.Exists(cache)) throw;
            json = File.ReadAllText(cache);
        }
        using var doc = JsonDocument.Parse(json);
        var result = new List<ProbeTarget>();
        foreach (var entry in doc.RootElement.EnumerateArray())
        {
            string? host = entry.GetProperty("host").GetString();
            string? id = entry.GetProperty("id").GetString();
            string? provider = entry.GetProperty("provider").GetString();
            if (host == null || id == null || !Validation.Domain(host) || result.Count >= 72)
                throw new InvalidDataException("Не удалось прочитать список серверов для проверки передачи данных (DPI). Попробуйте позже или выберите быстрый режим.");
            result.Add(new(id, provider + " / " + id, "DPI", "https://" + host, true));
        }
        if (result.Count == 0 || result.Select(x => x.Id).Distinct().Count() != result.Count)
            throw new InvalidDataException("Не найдены серверы для проверки передачи данных (DPI). Попробуйте позже или выберите быстрый режим.");
        AtomicFile.Write(cache, json);
        return result;
    }

    public void ClearDiscordCache()
    {
        foreach (string name in new[] { "Discord", "DiscordPTB", "DiscordCanary", "DiscordDevelopment" })
            foreach (var process in Process.GetProcessesByName(name))
            { process.Dispose(); throw new InvalidOperationException("Полностью закройте Discord, включая значок рядом с часами, и повторите очистку."); }
        foreach (string edition in new[] { "discord", "discordptb", "discordcanary", "discorddevelopment" })
            foreach (string folder in new[] { "Cache", "Code Cache", "GPUCache" })
            {
                string directory = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), edition, folder);
                if (Directory.Exists(directory)) Directory.Delete(directory, recursive: true);
            }
    }
}
