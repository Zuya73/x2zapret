using System.Text.Json;
using Zapret.Core;

namespace Zapret.Client.Updates;

public sealed record UpdatePreferences(UpdateChannel Channel = UpdateChannel.Stable, DateTimeOffset? DeferredUntil = null)
{
    public bool IsDeferred(DateTimeOffset now) => DeferredUntil > now;

    public static UpdatePreferences Load(string directory, Action<string> log)
    {
        try
        {
            var options = AtomicFile.ReadJson<UpdatePreferences>(FilePath(directory));
            if (options == null) return new();
            if (!Enum.IsDefined(options.Channel)) throw new JsonException();
            return options;
        }
        catch (Exception error) when (error is JsonException or IOException or UnauthorizedAccessException)
        {
            log("Не удалось прочитать параметры обновлений. Выбран стабильный канал.");
            return new();
        }
    }

    public void Save(string directory) => AtomicFile.WriteJson(FilePath(directory), this);

    private static string FilePath(string directory) => Path.Combine(directory, "update-preferences.json");
}
