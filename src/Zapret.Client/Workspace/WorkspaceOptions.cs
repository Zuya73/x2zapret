using Zapret.Core;

namespace Zapret.Client.Workspace;

public sealed record WorkspaceOptions
{
    public static readonly string[] Cards = ["live", "drives", "favorites", "quick", "profile", "telegram"];
    public static readonly string[] Channels = ["Ошибки", "Обновления", "Датчики", "Накопители", "Инструменты", "Резервные копии"];
    public string[] Favorites { get; init; } = [];
    public string[] VisibleCards { get; init; } = ["quick", "profile", "telegram"];
    public string[] Muted { get; init; } = [];
    public bool Narrow { get; init; }
    public bool Welcomed { get; init; }
    public bool Pinned { get; init; }
    public double Opacity { get; init; } = 1;

    public WorkspaceOptions Normalize() => this with
    {
        Favorites = (Favorites ?? []).Intersect(ToolCatalog.Entries.Select(x => x.Id)).ToArray(),
        VisibleCards = (VisibleCards ?? new WorkspaceOptions().VisibleCards).Intersect(Cards).ToArray(),
        Muted = (Muted ?? []).Intersect(Channels).ToArray(),
        Opacity = double.IsFinite(Opacity) ? Math.Clamp(Opacity, .5, 1) : 1
    };

    public WorkspaceOptions Move(string source, string target)
    {
        var order = VisibleCards.ToList();
        int index = order.IndexOf(target);
        if (index < 0 || !order.Remove(source)) return this;
        order.Insert(index, source);
        return this with { VisibleCards = order.ToArray() };
    }
    public static string[] Toggle(string[] values, string id) =>
        values.Contains(id) ? values.Where(x => x != id).ToArray() : [..values, id];
}

public sealed class WorkspaceStore(string? path)
{
    public WorkspaceOptions Current { get; private set; } = new();
    public void Load()
    {
        if (path == null || !File.Exists(path)) return;
        if (new FileInfo(path).Length > 65536) throw new InvalidDataException("Слишком большой файл параметров интерфейса.");
        Current = (AtomicFile.ReadJson<WorkspaceOptions>(path) ?? new()).Normalize();
    }
    public void Save(WorkspaceOptions options)
    {
        var next = options.Normalize();
        if (path != null) AtomicFile.WriteJson(path, next);
        Current = next;
    }
}
