using Zapret.Core;

namespace Zapret.Client.Settings;

/// <summary>Unsaved edits stay local to each list until the user explicitly saves.</summary>
public sealed class UserListEditor(string directory)
{
    private static readonly (string Name, bool Ip)[] Files =
    [
        ("list-general-user.txt", false), ("list-exclude-user.txt", false),
        ("ipset-exclude-user.txt", true), ("ipset-include-user.txt", true)
    ];
    private readonly Dictionary<int, string> drafts = [];
    public int Selected { get; private set; } = -1;

    public string Select(int index, string currentText)
    {
        if (index < 0 || index >= Files.Length || index == Selected) return currentText;
        if (!drafts.TryGetValue(index, out var next))
        {
            string path = Path.Combine(directory, Files[index].Name);
            try { next = File.ReadAllText(path); }
            catch (FileNotFoundException) { next = ""; }
            catch (DirectoryNotFoundException) { next = ""; }
        }
        if (Selected >= 0) drafts[Selected] = currentText;
        Selected = index;
        return next;
    }

    public string Save(string text)
    {
        if (Selected < 0) throw new InvalidOperationException("Выберите список.");
        var file = Files[Selected];
        string validated = Validation.UserList(text, file.Ip);
        AtomicFile.Write(Path.Combine(directory, file.Name), validated);
        drafts.Remove(Selected);
        return validated;
    }
}
