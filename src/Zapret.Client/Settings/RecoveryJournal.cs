using Zapret.Core;

namespace Zapret.Client.Settings;

public sealed class RecoveryJournal(string path)
{
    public bool Pending => File.Exists(path);

    public void Begin(EngineSnapshot snapshot, AppSettings settings)
    {
        if (Pending) throw new InvalidOperationException("Сначала восстановите подключение после прерванной проверки.");
        AtomicFile.WriteJson(path, new RecoveryRecord(snapshot, settings));
    }

    public void Complete() => File.Delete(path);

    // Interrupted restoration or a failed settings write must leave a retryable record.
    public async Task<EngineSnapshot?> RestoreAsync(IEngineController engine, SettingsSession session,
        IReadOnlyList<Strategy> strategies, IReadOnlyList<string> fakes, bool startupLaunch,
        Action<string> log, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        var record = SettingsRecovery.ReadJournal(path, log);
        if (record == null) return null;
        var settings = SettingsMigration.ForBundle(record.Settings, strategies, fakes);
        var snapshot = startupLaunch && settings.Startup == StartupMode.Tray
            ? record.Snapshot with { WasRunning = false } : record.Snapshot;
        if (snapshot.WasRunning && !strategies.Any(x => x.Id == snapshot.StrategyId))
            snapshot = snapshot with { StrategyId = settings.StrategyId };
        await engine.StopAsync(token);
        await engine.RestoreAsync(snapshot, settings, token);
        session.Commit(settings);
        Complete();
        return snapshot;
    }
}
