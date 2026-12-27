namespace Zapret.Core.SystemTools;

public sealed record TemperatureCheck(string Device, string? Source, double? Celsius, bool Hot);

public static class ThermalReport
{
    // Match the identities used by the dashboard. Board and battery sensors must never stand in for the CPU.
    public static IEnumerable<TemperatureCheck> Evaluate(IReadOnlyList<HardwareReading> readings)
    {
        var series = readings.Where(x => x.Kind == "Temperature" && x.Value is >= -50 and <= 200)
            .Select(x => new SensorSeries(x.Id, x.Device, x.Name, x.Kind, [])).ToArray();
        foreach (var (title, match) in new[] { ("Процессор", SensorTiles.CpuTemperature(series)), ("Видеокарта", SensorTiles.GpuTemperature(series)) })
        {
            double? value = match == null ? null : readings.First(x => x.Id == match.Id).Value;
            yield return new(title, match?.Name, value, value >= SensorTiles.OverheatCelsius);
        }
    }

    public static bool IsThrottleFlag(HardwareReading r) =>
        r.Value is > 0 && (r.Name.Contains("Throttling", StringComparison.OrdinalIgnoreCase) ||
        r.Name.Contains("Thermal Throttle", StringComparison.OrdinalIgnoreCase)) && r.Kind is "Level" or "Control" or "Load" or "Factor";
}
