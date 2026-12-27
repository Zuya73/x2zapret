namespace Zapret.Core;

public static class SettingsMigration
{
    private static readonly AppSettings Defaults = new();

    public static AppSettings ForBundle(AppSettings saved, IReadOnlyList<Strategy> strategies, IReadOnlyList<string> fakes)
    {
        if (strategies.Count == 0 || fakes.Count == 0) throw new InvalidDataException("Не хватает профилей или служебных пакетов. Загрузите и распакуйте полный архив программы.");
        string fallback = fakes.FirstOrDefault(x => x.StartsWith("quic_", StringComparison.OrdinalIgnoreCase)) ?? fakes[0];
        return saved with
        {
            StrategyId = strategies.Any(x => x.Id == saved.StrategyId) ? saved.StrategyId :
                strategies.FirstOrDefault(x => x.Id == "general")?.Id ?? strategies[0].Id,
            DiscordFake = fakes.Contains(saved.DiscordFake) ? saved.DiscordFake : fallback,
            GameFake = fakes.Contains(saved.GameFake) ? saved.GameFake : fallback,
            IpSet = Enum.IsDefined(saved.IpSet) ? saved.IpSet : Defaults.IpSet,
            GameFilter = Enum.IsDefined(saved.GameFilter) ? saved.GameFilter : Defaults.GameFilter,
            SensorAlerts = ReadAlerts(saved.SensorAlerts),
            Startup = Enum.IsDefined(saved.Startup) ? saved.Startup : Defaults.Startup,
            TcpPorts = ReadPorts(saved.TcpPorts, Defaults.TcpPorts),
            UdpPorts = ReadPorts(saved.UdpPorts, Defaults.UdpPorts)
        };
    }

    private static SensorAlert[] ReadAlerts(SensorAlert[]? alerts)
    {
        static bool Valid(SensorAlert? alert) => alert != null && !string.IsNullOrWhiteSpace(alert.SensorId)
            && double.IsFinite(alert.Above) && Math.Abs(alert.Above) <= 1_000_000_000;
        if (alerts == null) return [];
        // Keep the same array for unchanged settings so record equality does not force a rewrite at every launch.
        return alerts.All(Valid) ? alerts : alerts.Where(Valid).ToArray();
    }

    private static string ReadPorts(string? ports, string fallback)
    {
        if (ports == null) return fallback;
        try { return Validation.Ports(ports); }
        catch (FormatException) { return fallback; }
    }
}
