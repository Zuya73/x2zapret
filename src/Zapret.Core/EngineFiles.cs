using System.Security.Cryptography;

namespace Zapret.Core;

public sealed class EngineFileInUseException(string name, IOException cause) :
    IOException($"Файл {name} занят. Если обход не включается, закройте другие программы, использующие WinDivert, или перезагрузите Windows.", cause);

public static class EngineFiles
{
    public static string Hash(string path)
    { using var stream = File.OpenRead(path); return Convert.ToHexString(SHA256.HashData(stream)); }
    private static bool Mutable(string name) => name.StartsWith("ACTIVE_", StringComparison.Ordinal);
    private static List<string> Changes(string source, string destination, IReadOnlyDictionary<string, string> hashes)
    {
        var changed = new List<string>();
        foreach (var (name, expected) in hashes)
        {
            if (Path.GetFileName(name) != name || name.Contains('\\') || name.Contains('/') || name is "." or "..")
                throw new InvalidDataException("Не удалось прочитать список файлов обхода. Скачайте и распакуйте полный архив x2zapret.");
            string incoming = Path.Combine(source, name), current = Path.Combine(destination, name);
            if (!File.Exists(incoming) || !string.Equals(Hash(incoming), expected, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException($"Не пройдена проверка целостности: {name}. Загрузите полный архив приложения.");
            if (!File.Exists(current) || !Mutable(name) && !string.Equals(InstalledHash(current), expected, StringComparison.OrdinalIgnoreCase))
                changed.Add(name);
        }
        return changed;
    }

    private static bool IsSharingViolation(IOException error) =>
        OperatingSystem.IsWindows() && (error.HResult & 0xFFFF) is 32 or 33;

    private static string InstalledHash(string file)
    {
        try
        {
            using var stream = File.Open(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            return Convert.ToHexString(SHA256.HashData(stream));
        }
        catch (IOException error) when (IsSharingViolation(error))
        { throw new EngineFileInUseException(Path.GetFileName(file), error); }
    }

    public static bool NeedsUpdate(string source, string destination, IReadOnlyDictionary<string, string> hashes) =>
        Changes(source, destination, hashes).Count != 0;

    public static void Synchronize(string source, string destination, IReadOnlyDictionary<string, string> hashes)
    {
        var changed = Changes(source, destination, hashes); // Validate the entire source before changing a single file.
        if (changed.Count == 0) return;
        Directory.CreateDirectory(destination);
        string stage = Path.Combine(destination, ".update-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(stage);
        var installed = new List<(string Name, bool Existed)>();
        bool retainBackup = false;
        try
        {
            foreach (string name in changed)
            {
                File.Copy(Path.Combine(source, name), Path.Combine(stage, name));
                string current = Path.Combine(destination, name);
                try
                {
                    if (File.Exists(current)) File.Copy(current, Path.Combine(stage, name + ".previous"));
                }
                catch (IOException error) when (IsSharingViolation(error))
                { throw new EngineFileInUseException(name, error); }
            }
            foreach (string name in changed)
            {
                string current = Path.Combine(destination, name);
                bool existed = File.Exists(current);
                try { File.Move(Path.Combine(stage, name), current, true); }
                catch (IOException error) when (IsSharingViolation(error))
                { throw new EngineFileInUseException(name, error); }
                installed.Add((name, existed));
            }
        }
        catch (Exception updateError)
        {
            var failures = new List<Exception> { updateError };
            foreach (var (name, existed) in installed.AsEnumerable().Reverse())
                try
                {
                    string current = Path.Combine(destination, name);
                    if (existed) File.Move(Path.Combine(stage, name + ".previous"), current, true);
                    else File.Delete(current);
                }
                catch (Exception rollbackError) { failures.Add(rollbackError); retainBackup = true; }
            if (failures.Count > 1) throw new AggregateException("Не удалось вернуть все прежние файлы обхода. Резервная копия находится здесь: " + stage, failures);
            throw;
        }
        finally
        {
            if (!retainBackup && Directory.Exists(stage))
                try { Directory.Delete(stage, recursive: true); }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
        }
    }
}
