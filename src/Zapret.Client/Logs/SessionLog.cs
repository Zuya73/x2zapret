using System.Text;

namespace Zapret.Client.Logs;

public sealed record LogView(string Text, int Matches, int Total);

/// <summary>Filters whole events, including multiline errors. The file always receives unfiltered events.</summary>
public sealed class SessionLog(string? path)
{
    private const int Capacity = 200_000;
    private readonly Queue<(string Text, bool Error)> entries = new();
    private int length;

    public void Append(string message, bool error = false)
    {
        lock (entries)
        {
            string line = DateTime.Now.ToString("HH:mm:ss") + "  " + message + Environment.NewLine;
            try
            {
                if (path != null)
                {
                    Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(path))!);
                    File.AppendAllText(path, line);
                }
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                // Keep the journal readable in memory even on a read-only volume.
            }
            if (line.Length > Capacity) line = line[..(Capacity - 1)] + "…";
            while (length + line.Length > Capacity) length -= entries.Dequeue().Text.Length;
            entries.Enqueue((line, error));
            length += line.Length;
        }
    }

    public LogView Read(string query = "", bool errorsOnly = false)
    {
        query = query.Trim();
        (string Text, bool Error)[] snapshot;
        lock (entries) snapshot = entries.ToArray();
        var text = new StringBuilder();
        int count = 0;
        foreach (var item in snapshot)
        {
            if (errorsOnly && !item.Error || !item.Text.Contains(query, StringComparison.OrdinalIgnoreCase)) continue;
            text.Append(item.Text);
            count++;
        }
        return new(text.ToString(), count, snapshot.Length);
    }
}
