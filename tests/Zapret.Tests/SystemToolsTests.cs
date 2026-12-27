using System.Buffers.Binary;
using Zapret.Core.SystemTools;

internal static partial class SystemToolsTests
{
    internal static void Run(Action<string, Action> check)
    {
        check("Review matches file contents rather than names or lengths", () => WithFolder((root, held) =>
        {
            File.WriteAllText(Path.Combine(root, "one"), "1234");
            File.WriteAllText(Path.Combine(root, "two"), "1234");
            File.WriteAllText(Path.Combine(root, "three"), "4567");
            var result = FileReview.Scan(root, 1, null, default);
            Assert(result.Files.Length == 2 && result.Files.All(x => x.Digest == result.Files[0].Digest));
            Throws<InvalidOperationException>(() => FileReview.Move(result, result.Files[0], result.Files.ToHashSet(), held, default));
            Assert(Directory.GetFiles(root).Length == 3 && !Directory.EnumerateFiles(held).Any());
        }));
        check("Quarantine verifies both copies and refuses to overwrite a newly created original", () => WithFolder((root, held) =>
        {
            File.WriteAllText(Path.Combine(root, "a"), "copy");
            File.WriteAllText(Path.Combine(root, "b"), "copy");
            var scan = FileReview.Scan(root, 1, null, default);
            var item = scan.Files[0];
            var selected = new HashSet<ReviewFile> { item };
            var move = FileReview.Move(scan, item, selected, held, default);
            Assert(!File.Exists(item.Path) && File.ReadAllText(move.StoredPath) == "copy");
            File.WriteAllText(item.Path, "new");
            Throws<IOException>(() => FileReview.Restore(move, default));
            Assert(File.ReadAllText(item.Path) == "new");
            File.Delete(item.Path);
            FileReview.Restore(move, default);
            Assert(File.ReadAllText(item.Path) == "copy" && !File.Exists(move.StoredPath));
            var kept = scan.Files[1];
            File.WriteAllText(kept.Path, "edit");
            File.SetLastWriteTimeUtc(kept.Path, kept.ModifiedUtc);
            Throws<IOException>(() => FileReview.Move(scan, item, selected, held, default));
            Assert(File.Exists(item.Path));
        }));
        check("File review rejects stale snapshots, invalid targets and interrupted scans", () => WithFolder((root, held) =>
        {
            string old = Path.Combine(root, "old");
            File.WriteAllText(old, "old"); File.SetLastWriteTimeUtc(old, DateTime.UtcNow.AddDays(-10));
            File.WriteAllText(Path.Combine(root, "new"), "new");
            var scan = FileReview.Scan(root, 0, DateTime.UtcNow.AddDays(-7), default);
            Assert(scan.Files.Length == 1 && scan.Files[0].Path == old);
            var file = scan.Files.Single();
            var selected = scan.Files.ToHashSet();
            Throws<ArgumentException>(() => FileReview.Move(scan, file, selected, root, default));
            File.AppendAllText(old, " changed");
            Throws<IOException>(() => FileReview.Move(scan, file, selected, held, default));
            Throws<OperationCanceledException>(() => FileReview.Scan(root, 0, null, new CancellationToken(true)));
            Assert(FileReview.Scan(root, 0, null, default, limit: 1).Partial);
        }));
        check("NVMe log parser checks bounds and preserves 128-bit counters", () =>
        {
            byte[] page = new byte[512];
            Assert(NvmeHealth.Parse(page) == null && NvmeHealth.Parse(page.AsSpan(0, 400)) == null);
            page[0] = 4; page[5] = 12;
            BinaryPrimitives.WriteUInt16LittleEndian(page.AsSpan(1), 313);
            BinaryPrimitives.WriteUInt128LittleEndian(page.AsSpan(48), UInt128.One << 72);
            page[112] = 2; page[128] = 8; page[160] = 3;
            var parsed = NvmeHealth.Parse(page)!;
            Assert(parsed.Warning == 4 && parsed.Celsius == 40 && parsed.Wear == 12 &&
                parsed.UnitsWritten == UInt128.One << 72 && parsed.PowerCycles == 2 && parsed.Hours == 8 && parsed.MediaErrors == 3);
        });
        check("Quarantine cannot be created in a scanned folder and cancellation leaves files intact", () => WithFolder((root, held) =>
        {
            string path = Path.Combine(root, "cache");
            File.WriteAllText(path, "cache");
            var scan = FileReview.Scan(root, 0, DateTime.UtcNow.AddDays(1), default);
            Throws<ArgumentException>(() => FileReview.CreateQuarantine(scan, root));
            Assert(!Directory.EnumerateDirectories(root).Any());
            string destination = FileReview.CreateQuarantine(scan, held);
            using var cancellation = new CancellationTokenSource();
            Throws<OperationCanceledException>(() => FileReview.Move(scan, scan.Files.Single(), scan.Files.ToHashSet(),
                destination, cancellation.Token, (_, _) => cancellation.Cancel()));
            Assert(File.Exists(path) && !Directory.EnumerateFiles(destination).Any());
        }));
        check("Quarantine rejects changed contents even when length and timestamp are preserved", () => WithFolder((root, held) =>
        {
            string file = Path.Combine(root, "cache");
            File.WriteAllText(file, "abc");
            var scan = FileReview.Scan(root, 0, DateTime.UtcNow.AddDays(1), default);
            var moved = FileReview.Move(scan, scan.Files.Single(), scan.Files.ToHashSet(), held, default);
            File.WriteAllText(moved.StoredPath, "xyz");
            File.SetLastWriteTimeUtc(moved.StoredPath, moved.Original.ModifiedUtc);
            Throws<IOException>(() => FileReview.Restore(moved, default));
            Assert(!File.Exists(file) && File.Exists(moved.StoredPath));
        }));
        check("WinGet recognizes translated columns and rejects malformed package requests", () =>
        {
            var table = """
                Имя         ИД              Версия  Доступно
                --------------------------------------------
                Программа   Vendor.Product  1.2     2.1
                Ошибка      Vendor.Produc…  2       3
                """;
            var result = SystemReport.Packages(table, true).Single();
            Assert(result.Id == "Vendor.Product" && result.Installed == "1.2" && result.Available == "2.1");
            Assert(SystemReport.PackageArguments(result.Id, true).SequenceEqual(
                new[] { "uninstall", "--id", "Vendor.Product", "--exact", "--source", "winget", "--interactive" }));
            foreach (string invalid in new[] { "", "A.B --all", "-x.y", "A.B\n", "X...Z", "A.B&command" })
                Throws<ArgumentException>(() => SystemReport.PackageArguments(invalid, false));
        });
        check("CSV escapes formulas, quotes and separators", () =>
        {
            string csv = SystemReport.Csv([[" =A1", "x;\"y\"", "безопасно"]]);
            Assert(csv == "\uFEFF\"' =A1\";\"x;\"\"y\"\"\";\"безопасно\"");
        });
    }

    private static void WithFolder(Action<string, string> action)
    {
        var root = Directory.CreateTempSubdirectory();
        try { action(root.CreateSubdirectory("scan").FullName, root.CreateSubdirectory("hold").FullName); }
        finally { root.Delete(true); }
    }
    private static void Throws<T>(Action action) where T : Exception
    {
        try { action(); } catch (T) { return; }
        throw new InvalidOperationException("Expected " + typeof(T).Name);
    }
    private static void Assert(bool ok) { if (!ok) throw new InvalidOperationException("System tools regression."); }
}
