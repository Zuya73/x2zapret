using System.Text.Json;
using System.Text.RegularExpressions;

namespace Zapret.Core;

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
