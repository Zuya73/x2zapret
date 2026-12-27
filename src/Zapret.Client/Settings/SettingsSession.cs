using Zapret.Core;

namespace Zapret.Client.Settings;

/// <summary>Single owner of the current settings on the client thread. Publish changes only after the atomic write.</summary>
public sealed class SettingsSession(string path)
{
    public bool Exists => File.Exists(path);
    public AppSettings Current { get; private set; } = new();

    public void Load(IReadOnlyList<Strategy> strategies, IReadOnlyList<string> fakes, Action<string> log)
    {
        var saved = SettingsRecovery.ReadSettings(path, log);
        var migrated = SettingsMigration.ForBundle(saved, strategies, fakes);
        if (saved == migrated)
        {
            Current = saved;
            return;
        }

        string backup = path + ".before-components-update";
        if (File.Exists(path) && !File.Exists(backup)) File.Copy(path, backup);
        Commit(migrated);
        log("Недоступные или некорректные параметры заменены. Настройки обновлены для текущей версии.");
    }

    public void Commit(AppSettings updated)
    {
        ArgumentNullException.ThrowIfNull(updated);
        AtomicFile.WriteJson(path, updated);
        Current = updated;
    }
}
