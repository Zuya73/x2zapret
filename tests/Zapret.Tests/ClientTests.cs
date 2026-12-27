using Zapret.Client.Logs;
using Zapret.Client.Settings;
using Zapret.Core;

internal static class ClientTests
{
    private static readonly Strategy[] Profiles = [new("general", "General", "", "", [])];
    private static readonly string[] Fakes = ["quic_example.bin"];

    internal static void Run(Action<string, Action> check)
    {
        check("Settings migration preserves the original and a failed write cannot change live settings", () => WithFolder(root =>
        {
            string path = Path.Combine(root, "settings.json");
            var session = new SettingsSession(path);
            AtomicFile.WriteJson(path, new AppSettings { Theme = "Light", StrategyId = "old" });
            session.Load(Profiles, Fakes, _ => { });
            Assert(session.Current.Theme == "Light" && session.Current.StrategyId == "general");
            Assert(AtomicFile.ReadJson<AppSettings>(path + ".before-components-update")!.StrategyId == "old");
            File.Delete(path);
            Directory.CreateDirectory(path);
            try { session.Commit(session.Current with { Theme = "Dark" }); throw new Exception("Write should have failed"); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
            Assert(session.Current.Theme == "Light");
        }));
        check("Recovery survives failure and retries with the current catalog", () => WithFolder(root =>
        {
            var session = new SettingsSession(Path.Combine(root, "settings.json"));
            var journal = new RecoveryJournal(Path.Combine(root, "recovery.json"));
            journal.Begin(new("missing", true, true), new() { StrategyId = "missing", Theme = "Light" });
            var engine = new FakeEngine { FailRestore = true };
            EngineSnapshot? Restore() => journal.RestoreAsync(engine, session, Profiles, Fakes, false,
                _ => { }, CancellationToken.None).GetAwaiter().GetResult();
            try { Restore(); throw new Exception("Expected restoration failure"); } catch (IOException) { }
            Assert(journal.Pending && session.Current.Theme == "Dark");
            engine.FailRestore = false;
            Assert(Restore() == new EngineSnapshot("general", true, true));
            Assert(engine.Restored && !journal.Pending && session.Current.Theme == "Light" && Restore() == null);
        }));
        check("Tray launch does not start a previously active profile during recovery", () => WithFolder(root =>
        {
            var session = new SettingsSession(Path.Combine(root, "settings.json"));
            var journal = new RecoveryJournal(Path.Combine(root, "recovery.json"));
            journal.Begin(new("general", true, false), new() { Startup = StartupMode.Tray });
            var engine = new FakeEngine();
            journal.RestoreAsync(engine, session, Profiles, Fakes, true, _ => { }, CancellationToken.None).GetAwaiter().GetResult();
            Assert(engine.RestoredSnapshot is { WasRunning: false } && !journal.Pending);
        }));
        check("User list drafts survive switching and invalid addresses cannot replace saved content", () => WithFolder(root =>
        {
            var editor = new UserListEditor(root);
            Assert(editor.Select(0, "") == "");
            Assert(editor.Select(2, "example.com") == "");
            Assert(editor.Select(0, "192.0.2.1") == "example.com");
            Assert(editor.Select(2, "example.org") == "192.0.2.1");
            var written = editor.Save("192.0.2.1");
            try { editor.Save("example.com"); throw new Exception("Bad IP accepted"); } catch (FormatException) { }
            Assert(File.ReadAllText(Path.Combine(root, "ipset-exclude-user.txt")) == written);
            Assert(editor.Select(0, written) == "example.org");
        }));
        check("Log search intersects structured errors, preserves multiline entries and exports all events", () => WithFolder(root =>
        {
            string file = Path.Combine(root, "events.log");
            var log = new SessionLog(file);
            log.Append("Проверка без ошибок");
            log.Append("Диск\nНет доступа", true);
            log.Append("Сеть", true);
            var view = log.Read("  ДОСТУПА ", true);
            Assert(view.Total == 3 && view.Matches == 1 && view.Text.Contains("Диск"));
            Assert(log.Read("", true).Matches == 2 && log.Read("ошибок", true).Matches == 0);
            Assert(log.Read().Text == File.ReadAllText(file));
            log.Append(new string('a', 210000));
            log.Append("Последнее событие");
            Assert(log.Read().Text.Length <= 200000 && log.Read().Matches == 1 && log.Read().Text.Contains("Последнее"));
        }));
    }

    private static void WithFolder(Action<string> test)
    {
        var folder = Directory.CreateTempSubdirectory("x2-client-");
        try { test(folder.FullName); }
        finally { folder.Delete(true); }
    }

    private static void Assert(bool value)
    {
        if (!value) throw new InvalidOperationException("Unexpected client state.");
    }
}
