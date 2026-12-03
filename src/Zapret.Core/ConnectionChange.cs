namespace Zapret.Core;

public static class ConnectionChange
{
    public static async Task ApplyAsync(IEngineController engine, EngineSnapshot snapshot, Strategy strategy,
        AppSettings previous, AppSettings updated, Action save, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        try
        {
            await engine.StopAsync(token);
            await engine.StartAsync(strategy, updated, token);
            token.ThrowIfCancellationRequested();
            save();
        }
        catch (Exception changeError)
        {
            try
            {
                using var recovery = new CancellationTokenSource(TimeSpan.FromSeconds(45));
                await engine.StopAsync(recovery.Token);
                await engine.RestoreAsync(snapshot, previous, recovery.Token);
            }
            catch (Exception recoveryError)
            {
                throw new AggregateException("Не удалось применить настройки и восстановить прежнее подключение.",
                    changeError, recoveryError);
            }
            throw;
        }
    }

    public static Strategy RunningStrategy(EngineSnapshot snapshot, IReadOnlyList<Strategy> strategies) =>
        strategies.FirstOrDefault(x => x.Id == snapshot.StrategyId) ??
        throw new InvalidOperationException("Не найден активный профиль. Отключите обход и повторите сохранение настроек.");
}
