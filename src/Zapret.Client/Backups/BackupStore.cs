using Zapret.Client.Settings;
using Zapret.Core;

namespace Zapret.Client.Backups;

public enum BackupReason { Manual, BeforeUpdate, BeforeRestore, Imported }

public sealed class BackupStore(string root)
{
    private static readonly string[] Names =
        ["list-general-user.txt", "list-exclude-user.txt", "ipset-exclude-user.txt", "ipset-include-user.txt"];
    private readonly string directory = Path.Combine(root, "backups");
    private readonly string lists = Path.Combine(root, "lists");

    public string[] History()
    {
        CheckDirectories();
        return Directory.Exists(directory) ? Directory.EnumerateFiles(directory, "x2-*.json")
            .OrderDescending(StringComparer.Ordinal).Take(100).ToArray() : [];
    }

    public BackupSnapshot Capture(AppSettings current)
    {
        CheckDirectories();
        return new(DateTimeOffset.UtcNow, UpdateManifest.CurrentVersion.ToString(3), current, Names.Select(name =>
        {
            string path = Path.Combine(lists, name);
            BackupArchive.RejectLink(path);
            if (new FileInfo(path).Length > 16 * 1024 * 1024) throw new InvalidDataException("Слишком большой список: " + name);
            return File.ReadAllText(path);
        }).ToArray());
    }

    public string Save(BackupSnapshot snapshot, BackupReason reason)
    {
        CheckDirectories();
        string path = Path.Combine(directory, $"x2-{DateTime.UtcNow:yyyyMMdd-HHmmss-fffffff}-{reason}-{Guid.NewGuid():N}.json");
        AtomicFile.Write(path, BackupArchive.Serialize(snapshot));
        return path;
    }

    public void Export(BackupSnapshot snapshot, string path)
    {
        string full = Path.GetFullPath(path);
        if (!Path.GetExtension(full).Equals(".json", StringComparison.OrdinalIgnoreCase) ||
            full.StartsWith(Path.TrimEndingDirectorySeparator(Path.GetFullPath(root)) + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("Сохраните копию в отдельной папке с расширением .json.");
        BackupArchive.RejectLink(full);
        for (var parent = Directory.GetParent(full); parent != null; parent = parent.Parent)
            BackupArchive.RejectLink(parent.FullName);
        AtomicFile.Write(full, BackupArchive.Serialize(snapshot));
    }

    public static BackupSnapshot Prepare(BackupSnapshot snapshot, IReadOnlyList<Strategy> strategies, IReadOnlyList<string> fakes)
    {
        BackupArchive.Validate(snapshot);
        return snapshot with { Settings = SettingsMigration.ForBundle(snapshot.Settings, strategies, fakes) };
    }

    // Commit preferences last. On any error undo completed list writes and the optional Windows startup change.
    public async Task<string> RestoreAsync(BackupSnapshot snapshot, SettingsSession preferences,
        IReadOnlyList<Strategy> strategies, IReadOnlyList<string> fakes,
        Func<StartupMode, CancellationToken, Task> changeStartup, CancellationToken token, Action? safetyCopyCreated = null)
    {
        token.ThrowIfCancellationRequested();
        var next = Prepare(snapshot, strategies, fakes);
        var original = Capture(preferences.Current);
        string safetyCopy = Save(original, BackupReason.BeforeRestore);
        safetyCopyCreated?.Invoke();
        bool startupChanged = original.Settings.Startup != next.Settings.Startup;
        var written = new Stack<int>();
        try
        {
            if (startupChanged) await changeStartup(next.Settings.Startup, token);
            CheckDirectories();
            for (int i = 0; i < Names.Length; i++)
            {
                token.ThrowIfCancellationRequested();
                if (original.Lists[i] == next.Lists[i]) continue;
                string path = Path.Combine(lists, Names[i]);
                BackupArchive.RejectLink(path);
                if (File.ReadAllText(path) != original.Lists[i]) throw new IOException("Списки изменились. Проверьте различия ещё раз.");
                AtomicFile.Write(path, next.Lists[i]);
                written.Push(i);
            }
            token.ThrowIfCancellationRequested();
            preferences.Commit(next.Settings);
            return safetyCopy;
        }
        catch (Exception failure)
        {
            var errors = new List<Exception> { failure };
            foreach (int i in written)
            {
                try
                {
                    CheckDirectories();
                    AtomicFile.Write(Path.Combine(lists, Names[i]), original.Lists[i]);
                }
                catch (Exception error) { errors.Add(error); }
            }
            if (startupChanged)
            {
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(30));
                try { await changeStartup(original.Settings.Startup, timeout.Token); }
                catch (Exception error) { errors.Add(error); }
            }
            if (errors.Count > 1) throw new AggregateException("Не все изменения удалось отменить. Откройте «Резервные копии» и выберите копию перед восстановлением.", errors);
            throw;
        }
    }

    private void CheckDirectories()
    {
        BackupArchive.RejectLink(root);
        BackupArchive.RejectLink(directory);
        BackupArchive.RejectLink(lists);
        BackupArchive.RejectLink(Path.Combine(root, "settings.json"));
    }
}
