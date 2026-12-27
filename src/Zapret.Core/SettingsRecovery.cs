using System.Text.Json;

namespace Zapret.Core;

public sealed record RecoveryRecord(EngineSnapshot Snapshot, AppSettings Settings);

public static class SettingsRecovery
{
    // Missing snapshot flags must not silently turn into a request to stop a running connection.
    private static readonly JsonSerializerOptions JournalOptions = new(StrategyCatalog.JsonOptions)
    {
        RespectRequiredConstructorParameters = true
    };

    public static AppSettings ReadSettings(string path, Action<string> log) =>
        Read<AppSettings>(path, StrategyCatalog.JsonOptions, copy =>
            log("Файл настроек повреждён. Используются стандартные настройки. Прежний файл сохранён: " + copy)) ?? new();

    public static RecoveryRecord? ReadJournal(string path, Action<string> log) =>
        Read<RecoveryRecord>(path, JournalOptions, copy =>
            log("Данные прерванной проверки повреждены. Восстановление пропущено. Файл сохранён: " + copy));

    private static T? Read<T>(string path, JsonSerializerOptions options, Action<string> reportBackup) where T : class
    {
        string json;
        try { json = File.ReadAllText(path); }
        catch (FileNotFoundException) { return null; }
        catch (DirectoryNotFoundException) { return null; }

        try
        {
            var value = JsonSerializer.Deserialize<T>(json, options);
            if (value is null or RecoveryRecord { Snapshot: null } or RecoveryRecord { Settings: null })
                throw new JsonException();
            return value;
        }
        catch (JsonException)
        {
            // If this fails, propagate the I/O error instead of overwriting the only copy with defaults.
            string copy = path + ".damaged-" + Guid.NewGuid().ToString("N");
            File.Move(path, copy);
            reportBackup(copy);
            return null;
        }
    }
}
