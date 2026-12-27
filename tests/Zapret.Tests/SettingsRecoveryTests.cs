using Zapret.Core;

internal static class SettingsRecoveryTests
{
    internal static void Run(Action<string, Action> check)
    {
        check("Missing and legacy settings are not treated as damaged", () => WithPath(path =>
        {
            var defaults = SettingsRecovery.ReadSettings(path, UnexpectedLog);
            Assert(defaults.Startup == StartupMode.Disabled && !File.Exists(path));
            Assert(SettingsRecovery.ReadJournal(path, UnexpectedLog) == null);
            File.WriteAllText(path, """{"theme":"Light","minimizeToTray":false}""");
            var saved = SettingsRecovery.ReadSettings(path, UnexpectedLog);
            Assert(saved.Theme == "Light" && !saved.MinimizeToTray && File.Exists(path));
        }));

        check("Malformed alert rows do not break valid sensors or trigger repeated migrations", () => WithPath(path =>
        {
            File.WriteAllText(path, """{"sensorAlerts":[null,{},{"sensorId":"cpu","above":80}],"theme":"Light"}""");
            var saved = SettingsRecovery.ReadSettings(path, UnexpectedLog);
            Strategy[] profiles = [new("general", "General", "", "", [])];
            string[] fakes = [saved.GameFake, saved.DiscordFake];
            var clean = SettingsMigration.ForBundle(saved, profiles, fakes);
            Assert(clean.Theme == "Light" && clean.SensorAlerts.Single() == new SensorAlert("cpu", 80));
            Assert(SettingsMigration.ForBundle(clean, profiles, fakes) == clean);
        }));

        check("Damaged settings are backed up once per failure without replacing prior backups", () => WithPath(path =>
        {
            var messages = new List<string>();
            foreach (string content in new[] { "{", "null" })
            {
                File.WriteAllText(path, content);
                var settings = SettingsRecovery.ReadSettings(path, messages.Add);
                Assert(settings.Startup == StartupMode.Disabled && !File.Exists(path));
            }
            var backups = Directory.GetFiles(Path.GetDirectoryName(path)!);
            Assert(messages.Count == 2 && backups.Length == 2);
            Assert(backups.Select(File.ReadAllText).ToHashSet().SetEquals(["{", "null"]));
        }));

        check("Incomplete journals cannot trigger restoration or block the next launch", () => WithPath(path =>
        {
            foreach (string content in new[] { "{", "null", "{}", """{"snapshot":null,"settings":{}}""",
                """{"snapshot":{},"settings":{}}""",
                """{"snapshot":{"strategyId":null,"wasRunning":false,"serviceMode":false},"settings":null}""" })
            {
                File.WriteAllText(path, content);
                var messages = new List<string>();
                Assert(SettingsRecovery.ReadJournal(path, messages.Add) == null);
                Assert(messages.Count == 1 && !File.Exists(path));
                Assert(SettingsRecovery.ReadJournal(path, UnexpectedLog) == null);
            }
        }));

        check("Valid recovery journals remain intact until restoration succeeds", () => WithPath(path =>
        {
            foreach (var snapshot in new[] { new EngineSnapshot(null, false, false), new EngineSnapshot("general", true, true) })
            {
                AtomicFile.WriteJson(path, new RecoveryRecord(snapshot, new AppSettings { Theme = "Light" }));
                var recovered = SettingsRecovery.ReadJournal(path, UnexpectedLog);
                Assert(recovered != null && recovered.Snapshot == snapshot && recovered.Settings.Theme == "Light");
                Assert(File.Exists(path));
            }
        }));
    }

    private static void WithPath(Action<string> action)
    {
        var dir = Directory.CreateTempSubdirectory();
        try { action(Path.Combine(dir.FullName, "data.json")); }
        finally { dir.Delete(true); }
    }

    private static void UnexpectedLog(string message) => throw new InvalidOperationException(message);
    private static void Assert(bool condition) { if (!condition) throw new InvalidOperationException("Unexpected recovery result."); }
}
