using Zapret.Core;
using Zapret.Core.SystemTools;
using Zapret.Client.Workspace;

internal static class WorkspaceTests
{
    internal static void Run(Action<string, Action> check)
    {
        check("Thermal summary never substitutes a board temperature or infers throttling from a hot chip", () =>
        {
            HardwareReading board = new("/board/0", "Board", "CPU", "Temperature", 93);
            HardwareReading gpu = new("/gpu/0", "GPU", "GPU Core", "Temperature", 94);
            var results = ThermalReport.Evaluate([board, gpu]).ToList();
            Require(results.Count == 2 && results[0].Celsius == null && results[1].Hot);
            Require(!ThermalReport.IsThrottleFlag(gpu));
            Require(ThermalReport.IsThrottleFlag(new("x", "cpu", "Thermal Throttling", "Level", 1)));
        });
        check("All tool IDs are unique and search ignores case, hyphens and Russian spelling variants", () =>
        {
            Require(ToolCatalog.Entries.DistinctBy(x => x.Id).Count() == ToolCatalog.Entries.Count);
            foreach (var (query, expected) in new[] { ("Wi-Fi", "wifi"), ("тЕМПЕРАТУРА gpu", "sensors"), ("ТЕМНАЯ", "Settings"), ("звук", "audio"), ("фпс", "session") })
                Require(ToolCatalog.Search(query, ToolCatalog.All, []).First().Id == expected);
            Require(!ToolCatalog.Search("диск", "Сеть", []).Any());
            Require(ToolCatalog.Search("", ToolCatalog.Favorites, ["smart"]).Single().Id == "smart");
        });
        check("Dashboard order and enabled widgets survive save and backward moves", () =>
        {
            var temp = Directory.CreateTempSubdirectory("x2-workspace-");
            try
            {
                string path = Path.Combine(temp.FullName, "options.json");
                var edit = new WorkspaceStore(path);
                edit.Save(edit.Current.Move("telegram", "quick") with { Favorites = ["lag", "lag", "unknown"], Muted = ["Ошибки"], Opacity = 0 });
                var read = new WorkspaceStore(path);
                read.Load();
                Require(read.Current.VisibleCards.SequenceEqual(["telegram", "quick", "profile"]));
                Require(read.Current.Move("telegram", "profile").VisibleCards.SequenceEqual(["quick", "profile", "telegram"]));
                Require(read.Current.Favorites.SequenceEqual(["lag"]) && read.Current.Opacity == .5);
                Require(read.Current.Muted.SequenceEqual(["Ошибки"]));
                Require(WorkspaceOptions.Toggle(read.Current.Favorites, "lag").Length == 0);
                Require(read.Current.Move("missing", "quick") == read.Current);
            }
            finally { temp.Delete(true); }
        });
        check("Corrupt workspace entries cannot add nonexistent routes or delete previous preferences on write failure", () =>
        {
            var temp = Directory.CreateTempSubdirectory();
            try
            {
                var store = new WorkspaceStore(temp.FullName);
                var malformed = new WorkspaceOptions { Favorites = null!, VisibleCards = ["bad", "drives", "drives"], Opacity = double.NaN };
                Require(malformed.Normalize().VisibleCards.SequenceEqual(["drives"]) && malformed.Normalize().Opacity == 1);
                try { store.Save(malformed); throw new Exception("Unexpected write success"); }
                catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
                Require(store.Current.VisibleCards.Contains("quick"));
            }
            finally { temp.Delete(true); }
        });
    }

    private static void Require(bool ok) { if (!ok) throw new InvalidOperationException("Workspace invariant failed"); }
}
