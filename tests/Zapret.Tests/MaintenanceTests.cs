using System.Security.Cryptography;
using System.Text.Json;
using Zapret.Client.Backups;
using Zapret.Client.Settings;
using Zapret.Client.Updates;
using Zapret.Core;

internal static class MaintenanceTests
{
    private static readonly Version Current = new(2, 0, 0);
    private static readonly Strategy[] Strategies = [new("general", "", "", "", ["--test"])];
    private static readonly string[] Fakes = [new AppSettings().GameFake, new AppSettings().DiscordFake];
    private static readonly string[] Names =
        ["list-general-user.txt", "list-exclude-user.txt", "ipset-exclude-user.txt", "ipset-include-user.txt"];

    public static void Run(Action<string, Action> check)
    {
        check("Stable, beta, repair and rollback only offer matching non-draft releases", () =>
        {
            var json = JsonSerializer.Serialize(new[] { Release("1.0.0"), Release("1.9.0"), Release("1.9.1", true),
                Release("2.0.0"), Release("2.1.0"), Release("2.3.0-beta.2", true), Release("3.0.0", draft: true) });
            Assert(UpdateManifest.Parse(json, Current)?.Tag == "desktop-v2.1.0");
            Assert(UpdateManifest.Parse(json, Current, UpdateChannel.Beta, UpdateTarget.Upgrade)
                is { Tag: "desktop-v2.3.0-beta.2", Notes: "Примечания", IsPrerelease: true });
            Assert(UpdateManifest.Parse(json, Current, UpdateChannel.Beta, UpdateTarget.PreviousStable)?.Tag == "desktop-v1.9.0");
            Assert(UpdateManifest.Parse(json, Current, UpdateChannel.Stable, UpdateTarget.ReinstallStable)?.Version == Current);
            Assert(UpdateManifest.Parse("[]", Current, UpdateChannel.Stable, UpdateTarget.PreviousStable) == null);
            Reject<InvalidDataException>(() => UpdateManifest.Parse(json.Replace("github.com/", "example.org/"),
                Current, UpdateChannel.Beta, UpdateTarget.PreviousStable));
        });
        check("Deferred update checks survive restart and resume at the deadline", () => Temp(root =>
        {
            var now = DateTimeOffset.UtcNow;
            new UpdatePreferences(UpdateChannel.Beta, now.AddDays(1)).Save(root);
            var options = UpdatePreferences.Load(root, _ => throw new Exception());
            Assert(options.Channel == UpdateChannel.Beta && options.IsDeferred(now) && !options.IsDeferred(now.AddDays(1)));
        }));
        check("The installer is verified a second time immediately before launch", () => Temp(root =>
        {
            byte[] data = new byte[4096]; data[0] = 77; data[1] = 90;
            string file = Path.Combine(root, "x2zapret-Setup-2.0.0-x64.exe");
            var info = new AppUpdate(Current, "desktop-v2.0.0", new Uri("https://github.com" + UpdateManifest.DownloadPrefix +
                "desktop-v2.0.0/" + Path.GetFileName(file)), data.Length, Convert.ToHexString(SHA256.HashData(data)));
            File.WriteAllBytes(file, data);
            using (UpdateDownloader.OpenVerifiedAsync(file, info, default).GetAwaiter().GetResult()) { }
            data[^1] = 1;
            File.WriteAllBytes(file, data);
            Reject<InvalidDataException>(() => UpdateDownloader.OpenVerifiedAsync(file, info, default).GetAwaiter().GetResult());
        }));
        check("Backup import verifies integrity, normalizes obsolete preferences and previews differences", () => Temp(root =>
        {
            var store = new BackupStore(root);
            var original = store.Capture(new());
            string path = store.Save(original, BackupReason.Manual);
            var roundtrip = BackupArchive.Read(path);
            Assert(BackupComparison.Changes(original, roundtrip).Count == 0);
            var incoming = roundtrip with { Settings = new() { Theme = "Light", StrategyId = "obsolete" },
                Lists = ["example.org", "", "127.0.0.1", ""] };
            var result = BackupStore.Prepare(incoming, Strategies, Fakes);
            Assert(result.Settings.StrategyId == "general" && BackupComparison.Changes(original, result).Contains("+ example.org"));
            Reject<InvalidDataException>(() => store.Export(original, Path.Combine(root, "settings.json")));
            Reject<FormatException>(() => BackupArchive.Serialize(incoming with { Lists = ["../example.org", "", "", ""] }));
            File.WriteAllText(path, File.ReadAllText(path).Replace("Dark", "Light"));
            Reject<InvalidDataException>(() => BackupArchive.Read(path));
        }));
        check("Restore commits preferences and all four lists, and saves a reversible snapshot", () => Temp(root =>
        {
            var store = new BackupStore(root);
            var session = new SettingsSession(Path.Combine(root, "settings.json"));
            var original = store.Capture(session.Current);
            var imported = original with { Settings = new() { Theme = "Light" }, Lists = ["example.org", "example.com", "127.0.0.1", "10.0.0.0/8"] };
            int safetyEvents = 0;
            var safety = store.RestoreAsync(imported, session, Strategies, Fakes, (_, _) => throw new Exception(), default,
                () => safetyEvents++).GetAwaiter().GetResult();
            Assert(safetyEvents == 1);
            Assert(BackupComparison.Changes(original, BackupArchive.Read(safety)).Count == 0);
            Assert(BackupComparison.Changes(imported, store.Capture(session.Current)).Count == 0);
            Assert(AtomicFile.ReadJson<AppSettings>(Path.Combine(root, "settings.json"))?.Theme == "Light");
        }));
        check("A cancelled restore never changes preferences or lists", () => Temp(root =>
        {
            var store = new BackupStore(root);
            var session = new SettingsSession(Path.Combine(root, "settings.json"));
            var original = store.Capture(session.Current);
            var next = original with { Settings = new() { Theme = "Light", Startup = StartupMode.Tray },
                Lists = ["example.org", "", "", ""] };
            using var stop = new CancellationTokenSource();
            var calls = new List<StartupMode>();
            Reject<OperationCanceledException>(() => store.RestoreAsync(next, session, Strategies, Fakes,
                (mode, _) => { calls.Add(mode); stop.Cancel(); return Task.CompletedTask; }, stop.Token).GetAwaiter().GetResult());
            Assert(calls.SequenceEqual([StartupMode.Tray, StartupMode.Disabled]));
            Assert(!File.Exists(Path.Combine(root, "settings.json")) && BackupComparison.Changes(original, store.Capture(session.Current)).Count == 0);
        }));
        check("Exports preserve Unicode data outside the managed settings directory", () => Temp(root =>
        {
            var store = new BackupStore(root);
            var snapshot = store.Capture(new()) with { Lists = ["# Проверка\nexample.org", "", "", ""] };
            string file = Path.Combine(Path.GetTempPath(), $"x2-test-{Guid.NewGuid():N}.json");
            try
            {
                store.Export(snapshot, file);
                Assert(BackupArchive.Read(file).Lists[0] == snapshot.Lists[0]);
            }
            finally { File.Delete(file); }
        }));
        check("Failed preferences commit rolls back user lists and startup mode", () => Temp(root =>
        {
            var store = new BackupStore(root);
            var session = new SettingsSession(Path.Combine(root, "lists"));
            var original = store.Capture(session.Current);
            var incoming = original with { Settings = new() { Startup = StartupMode.Tray },
                Lists = ["example.org", "example.com", "127.0.0.1", "10.0.0.0/8"] };
            var calls = new List<StartupMode>();
            try
            {
                store.RestoreAsync(incoming, session, Strategies, Fakes,
                    (mode, _) => { calls.Add(mode); return Task.CompletedTask; }, default).GetAwaiter().GetResult();
                throw new Exception("Settings were written over a directory");
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
            Assert(calls.SequenceEqual([StartupMode.Tray, StartupMode.Disabled]));
            Assert(BackupComparison.Changes(original, store.Capture(session.Current)).Count == 0 && store.History().Length == 1);
        }));
    }

    private static object Release(string version, bool prerelease = false, bool draft = false)
    {
        string tag = "desktop-v" + version, name = $"x2zapret-Setup-{version}-x64.exe";
        return new { tag_name = tag, prerelease, draft, body = "Примечания",
            assets = new[] { new { name, digest = "sha256:" + new string('f', 64), size = 8192,
                browser_download_url = "https://github.com" + UpdateManifest.DownloadPrefix + tag + "/" + name } } };
    }

    private static void Temp(Action<string> test)
    {
        var temp = Directory.CreateTempSubdirectory("x2-maintenance-");
        try
        {
            string lists = temp.CreateSubdirectory("lists").FullName;
            foreach (string name in Names) File.WriteAllText(Path.Combine(lists, name), "");
            test(temp.FullName);
        }
        finally { temp.Delete(true); }
    }

    private static void Assert(bool value) { if (!value) throw new Exception("Maintenance check failed."); }
    private static void Reject<T>(Action action) where T : Exception
    {
        try { action(); }
        catch (T) { return; }
        throw new Exception("Expected " + typeof(T).Name);
    }
}
