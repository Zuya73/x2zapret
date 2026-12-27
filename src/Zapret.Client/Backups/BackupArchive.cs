using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using Zapret.Core;

namespace Zapret.Client.Backups;

// No file names or commands come from a backup. List positions match the four editor tabs.
public sealed record BackupSnapshot(DateTimeOffset Created, string Version, AppSettings Settings, string[] Lists);

public static class BackupArchive
{
    private const int MaxBytes = 16 * 1024 * 1024;
    private sealed record Envelope(int Format, JsonElement Data, string Sha256);
    private static readonly JsonSerializerOptions Options = new(StrategyCatalog.JsonOptions)
    {
        RespectRequiredConstructorParameters = true, AllowDuplicateProperties = false,
        UnmappedMemberHandling = JsonUnmappedMemberHandling.Disallow, MaxDepth = 12
    };

    public static string Serialize(BackupSnapshot snapshot)
    {
        Validate(snapshot);
        var data = JsonSerializer.SerializeToElement(snapshot, Options);
        string json = JsonSerializer.Serialize(new Envelope(1, data, Digest(data)), Options);
        if (Encoding.UTF8.GetByteCount(json) > MaxBytes) throw TooLarge();
        return json;
    }

    public static BackupSnapshot Read(string path)
    {
        RejectLink(path);
        using var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        if (file.Length > MaxBytes) throw TooLarge();
        byte[] bytes = new byte[file.Length];
        file.ReadExactly(bytes);
        try
        {
            var envelope = JsonSerializer.Deserialize<Envelope>(bytes, Options);
            if (envelope is not { Format: 1, Data.ValueKind: JsonValueKind.Object } || envelope.Sha256 != Digest(envelope.Data))
                throw new InvalidDataException("Формат или контрольная сумма копии не совпадает. Выберите другой файл.");
            var snapshot = envelope.Data.Deserialize<BackupSnapshot>(Options) ?? throw new JsonException();
            Validate(snapshot);
            return snapshot;
        }
        catch (JsonException error) { throw new InvalidDataException("Не удалось прочитать резервную копию x2zapret.", error); }
    }

    internal static void RejectLink(string path)
    {
        try
        {
            if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
                throw new InvalidDataException("Путь ведёт через ссылку. Выберите обычный файл или папку.");
        }
        catch (FileNotFoundException) { }
        catch (DirectoryNotFoundException) { }
    }

    // Hash the compact archived JSON before deserialization, independent of OS newlines or future setting defaults.
    private static string Digest(JsonElement data) =>
        Convert.ToHexString(SHA256.HashData(JsonSerializer.SerializeToUtf8Bytes(data)));

    internal static void Validate(BackupSnapshot snapshot)
    {
        if (snapshot is not { Settings: { } settings, Lists.Length: 4 } ||
            !Version.TryParse(snapshot.Version, out _) || settings.Theme is not ("Dark" or "Light" or "System") ||
            !Enum.IsDefined(settings.Startup) || !Enum.IsDefined(settings.IpSet) || !Enum.IsDefined(settings.GameFilter) ||
            settings.SensorAlerts == null || settings.SensorAlerts.Any(x => x == null || string.IsNullOrWhiteSpace(x.SensorId)) ||
            string.IsNullOrEmpty(settings.TcpPorts) || string.IsNullOrEmpty(settings.UdpPorts))
            throw new InvalidDataException("Копия содержит неизвестные или неполные настройки.");
        Validation.Ports(settings.TcpPorts);
        Validation.Ports(settings.UdpPorts);
        for (int i = 0; i < snapshot.Lists.Length; i++)
        {
            string text = snapshot.Lists[i];
            if (text == null || text.Contains('\0')) throw new InvalidDataException("Повреждён пользовательский список.");
            Validation.UserList(text, i >= 2);
        }
    }

    private static InvalidDataException TooLarge() => new("Размер резервной копии превышает 16 МиБ.");
}
