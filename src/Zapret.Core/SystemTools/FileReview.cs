using System.Security.Cryptography;

namespace Zapret.Core.SystemTools;

public sealed record ReviewFile(string Path, long Bytes, DateTime ModifiedUtc, string? Digest)
{
    public string Size => SystemReport.Size(Bytes);
    public string Modified => ModifiedUtc.ToLocalTime().ToString("dd.MM.yyyy HH:mm");
    public string Group => Digest?[..12] ?? "Временный";
}
public sealed record ReviewScan(string Root, ReviewFile[] Files, int Visited, int Skipped, bool Partial);
public sealed record HeldFile(ReviewFile Original, string StoredPath, string Digest);

public static class FileReview
{
    private const FileAttributes Excluded = FileAttributes.ReparsePoint | FileAttributes.System |
        FileAttributes.Offline | FileAttributes.Hidden | FileAttributes.ReadOnly;
    private static readonly StringComparison Comparison = OperatingSystem.IsWindows() ? StringComparison.OrdinalIgnoreCase : StringComparison.Ordinal;

    public static ReviewScan Scan(string folder, long minimumBytes, DateTime? olderThanUtc, CancellationToken token,
        IProgress<int>? progress = null, int limit = 100_000)
    {
        token.ThrowIfCancellationRequested();
        var root = SafeFolder(folder);
        var files = new List<ReviewFile>();
        var pending = new Stack<DirectoryInfo>();
        pending.Push(root);
        int visited = 0, skipped = 0;
        bool partial = false;
        while (pending.TryPop(out var directory))
        {
            token.ThrowIfCancellationRequested();
            try
            {
                if (SpaceAnalyzer.HasLinkedAncestorOrSelf(directory)) { skipped++; continue; }
                foreach (var item in directory.EnumerateFileSystemInfos())
                {
                    token.ThrowIfCancellationRequested();
                    if (++visited > limit) { partial = true; break; }
                    if (visited % 250 == 0) progress?.Report(visited);
                    if ((item.Attributes & (Excluded & ~FileAttributes.ReadOnly)) != 0) { skipped++; continue; }
                    if (item is DirectoryInfo child)
                    {
                        if (!child.Name.StartsWith("x2-quarantine-", StringComparison.OrdinalIgnoreCase)) pending.Push(child);
                        continue;
                    }
                    if (item is not FileInfo file || (file.Attributes & Excluded) != 0 || file.Length < minimumBytes ||
                        (olderThanUtc != null && file.LastWriteTimeUtc >= olderThanUtc)) continue;
                    files.Add(new(file.FullName, file.Length, file.LastWriteTimeUtc, null));
                }
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { skipped++; }
            if (partial) break;
        }

        if (olderThanUtc == null)
        {
            var matches = new List<ReviewFile>();
            foreach (var group in files.GroupBy(x => x.Bytes).Where(g => g.Count() > 1).OrderByDescending(g => g.Key))
            {
                var hashed = new List<ReviewFile>();
                foreach (var item in group)
                {
                    token.ThrowIfCancellationRequested();
                    try
                    {
                        using var stream = OpenVerified(root, item);
                        hashed.Add(item with { Digest = Hash(stream, token) });
                    }
                    catch (Exception e) when (e is IOException or UnauthorizedAccessException) { skipped++; }
                }
                matches.AddRange(hashed.GroupBy(x => x.Digest).Where(g => g.Count() > 1)
                    .SelectMany(g => g.OrderBy(x => x.ModifiedUtc)));
            }
            files = matches;
        }
        return new(root.FullName, files.OrderByDescending(f => f.Bytes).ToArray(), Math.Min(visited, limit), skipped, partial);
    }

    private static DirectoryInfo SafeFolder(string path)
    {
        if (!Path.IsPathFullyQualified(path) || (OperatingSystem.IsWindows() &&
            (path.StartsWith(@"\\", StringComparison.Ordinal) || new DriveInfo(Path.GetPathRoot(path)!).DriveType != DriveType.Fixed)))
            throw new ArgumentException("Выберите папку на локальном жёстком диске или SSD.");
        var root = new DirectoryInfo(Path.TrimEndingDirectorySeparator(Path.GetFullPath(path)));
        if (!root.Exists || root.Parent == null || SpaceAnalyzer.HasLinkedAncestorOrSelf(root))
            throw new ArgumentException("Выберите доступную папку. Корень диска и ссылки не поддерживаются.");
        foreach (var special in new[] { Environment.SpecialFolder.Windows, Environment.SpecialFolder.ProgramFiles,
            Environment.SpecialFolder.ProgramFilesX86, Environment.SpecialFolder.CommonApplicationData })
        {
            string reserved = Environment.GetFolderPath(special);
            if (reserved.Length > 0 && (root.FullName.Equals(reserved, Comparison) ||
                root.FullName.StartsWith(reserved + Path.DirectorySeparatorChar, Comparison) ||
                reserved.StartsWith(root.FullName + Path.DirectorySeparatorChar, Comparison)))
                throw new ArgumentException("Выберите папку с личными файлами вне системных каталогов.");
        }
        return root;
    }

    private static FileStream OpenVerified(DirectoryInfo root, ReviewFile file)
    {
        var info = new FileInfo(file.Path);
        if (!info.FullName.StartsWith(root.FullName + Path.DirectorySeparatorChar, Comparison) ||
            !info.Exists || (info.Attributes & Excluded) != 0 || SpaceAnalyzer.HasLinkedAncestorOrSelf(info.Directory!) ||
            info.LastWriteTimeUtc != file.ModifiedUtc || info.Length != file.Bytes)
            throw new IOException("Файл изменился или недоступен. Выполните поиск повторно.");
        return new FileStream(info.FullName, FileMode.Open, FileAccess.Read, FileShare.Read, 65536, FileOptions.SequentialScan);
    }

    public static string CreateQuarantine(ReviewScan scan, string parent)
    {
        var root = SafeFolder(scan.Root);
        var target = SafeFolder(parent);
        ValidateDestination(root, target);
        string path = Path.Combine(target.FullName, "x2-quarantine-" + Guid.NewGuid().ToString("N"));
        return Directory.CreateDirectory(path).FullName;
    }

    private static void ValidateDestination(DirectoryInfo root, DirectoryInfo target)
    {
        if (!root.Root.FullName.Equals(target.Root.FullName, Comparison) ||
            root.FullName.Equals(target.FullName, Comparison) ||
            target.FullName.StartsWith(root.FullName + Path.DirectorySeparatorChar, Comparison))
            throw new ArgumentException("Укажите другую папку на том же диске вне проверенной папки.");
    }

    private static string Hash(Stream stream, CancellationToken token)
    {
        using var hash = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        byte[] bytes = System.Buffers.ArrayPool<byte>.Shared.Rent(65536);
        try
        {
            int count;
            while ((count = stream.Read(bytes)) != 0)
            {
                token.ThrowIfCancellationRequested();
                hash.AppendData(bytes, 0, count);
            }
            return Convert.ToHexString(hash.GetHashAndReset());
        }
        finally { System.Buffers.ArrayPool<byte>.Shared.Return(bytes); }
    }

    // Move one explicitly selected item at a time. A verified unselected copy stays read-locked through the move.
    public static HeldFile Move(ReviewScan scan, ReviewFile file, IReadOnlySet<ReviewFile> selection, string destination,
        CancellationToken token, Action<string, string>? recordPath = null)
    {
        token.ThrowIfCancellationRequested();
        if (!selection.Contains(file) || !scan.Files.Contains(file)) throw new InvalidOperationException("Файл не выбран.");
        var root = SafeFolder(scan.Root);
        var target = SafeFolder(destination);
        ValidateDestination(root, target);
        var other = file.Digest == null ? null : scan.Files.FirstOrDefault(x =>
            x.Digest == file.Digest && !selection.Contains(x) && !x.Path.Equals(file.Path, Comparison));
        if (file.Digest != null && other == null) throw new InvalidOperationException("В каждой группе нужно оставить хотя бы один экземпляр.");
        using var keep = other == null ? null : OpenVerified(root, other);
        if (keep != null && Hash(keep, token) != file.Digest) throw new IOException("Оставленный экземпляр изменился.");
        string digest;
        using (var stream = OpenVerified(root, file)) digest = Hash(stream, token);
        if (file.Digest != null && digest != file.Digest) throw new IOException("Содержимое файла изменилось.");
        token.ThrowIfCancellationRequested();
        string stored = Path.Combine(target.FullName, Guid.NewGuid().ToString("N") + ".x2hold");
        recordPath?.Invoke(file.Path, stored);
        token.ThrowIfCancellationRequested();
        if (SpaceAnalyzer.HasLinkedAncestorOrSelf(new DirectoryInfo(target.FullName))) throw new IOException("Папка карантина изменилась.");
        using (OpenVerified(root, file)) { }
        File.Move(file.Path, stored);
        return new(file, stored, digest);
    }

    public static void Restore(HeldFile item, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        var stored = SafeFolder(Path.GetDirectoryName(item.StoredPath)!);
        var original = SafeFolder(Path.GetDirectoryName(item.Original.Path)!);
        if (!stored.Root.FullName.Equals(original.Root.FullName, Comparison))
            throw new IOException("Накопитель изменился.");
        using (var stream = OpenVerified(stored, item.Original with { Path = item.StoredPath }))
            if (Hash(stream, token) != item.Digest) throw new IOException("Файл в карантине изменился.");
        token.ThrowIfCancellationRequested();
        File.Move(item.StoredPath, item.Original.Path);
    }
}
