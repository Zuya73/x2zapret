using System.Buffers.Binary;
using System.Text.RegularExpressions;

namespace Zapret.Core.SystemTools;

public sealed record SystemReading(string Name, string Value, string Detail = "", string Status = "");
public sealed record PackageEntry(string Name, string Id, string Installed, string Available);

public static class SystemReport
{
    public static string Size(long value) => value switch
    {
        < 0 => "Нет данных",
        < 1024 => $"{value} Б",
        < 1048576 => $"{value / 1024d:0.##} КиБ",
        < 1073741824 => $"{value / 1048576d:0.##} МиБ",
        _ => $"{value / 1073741824d:0.##} ГиБ"
    };

    // A CSV exported from an untrusted program name, event message or path must not become a spreadsheet formula.
    public static string Csv(IEnumerable<IEnumerable<string>> rows)
    {
        static string Field(string value)
        {
            string v = value.TrimStart();
            if (v.Length > 0 && "=+-@".Contains(v[0])) value = "'" + value;
            return "\"" + value.Replace("\"", "\"\"") + "\"";
        }
        return "\uFEFF" + string.Join(Environment.NewLine, rows.Select(row => string.Join(';', row.Select(Field))));
    }

    private static readonly Regex IdFormat = new(@"^[A-Za-z0-9][A-Za-z0-9_-]*(?:\.[A-Za-z0-9][A-Za-z0-9_+-]*)+\z", RegexOptions.CultureInvariant);
    public static string[] PackageArguments(string id, bool remove)
    {
        if (id.Length > 128 || !IdFormat.IsMatch(id)) throw new ArgumentException("Не удалось однозначно определить пакет WinGet.");
        return [remove ? "uninstall" : "upgrade", "--id", id, "--exact", "--source", "winget", "--interactive"];
    }

    // Skip truncated/ambiguous rows; never guess a package id from a translated display name.
    public static PackageEntry[] Packages(string output, bool upgrades)
    {
        var lines = output.Replace("\r", "").Split('\n');
        int divider = Array.FindIndex(lines, line => line.Length >= 8 && line.Trim().All(c => c == '-'));
        if (divider < 1) return [];
        var header = Regex.Matches(lines[divider - 1], @"\S+");
        if (header.Count < (upgrades ? 4 : 3)) return [];
        int idStart = header[1].Index, versionStart = header[2].Index;
        var packages = new List<PackageEntry>();
        foreach (string line in lines.Skip(divider + 1))
        {
            if (line.Length <= versionStart || idStart < 1 || line[idStart - 1] != ' ' || line[versionStart - 1] != ' ') continue;
            string id = line[idStart..versionStart].Trim();
            if (!IdFormat.IsMatch(id)) continue;
            string[] versions = line[versionStart..].Split(' ', StringSplitOptions.RemoveEmptyEntries);
            if (versions.Length < (upgrades ? 2 : 1)) continue;
            packages.Add(new(line[..idStart].Trim(), id, versions[0], upgrades ? versions[1] : ""));
        }
        return packages.DistinctBy(p => p.Id, StringComparer.OrdinalIgnoreCase).ToArray();
    }
}

public sealed record NvmeHealth(byte Warning, int? Celsius, byte Wear, UInt128 UnitsWritten, UInt128 PowerCycles,
    UInt128 Hours, UInt128 MediaErrors)
{
    public string Written => $"{(double)UnitsWritten * 512000 / 1e12:0.###} ТБ";

    public static NvmeHealth? Parse(ReadOnlySpan<byte> page)
    {
        if (page.Length < 512 || !page[..512].ContainsAnyExcept((byte)0) || !page[..512].ContainsAnyExcept((byte)255)) return null;
        int kelvin = BinaryPrimitives.ReadUInt16LittleEndian(page[1..]);
        return new(page[0], kelvin is > 0 and < 65535 ? kelvin - 273 : null, page[5],
            BinaryPrimitives.ReadUInt128LittleEndian(page[48..]), BinaryPrimitives.ReadUInt128LittleEndian(page[112..]),
            BinaryPrimitives.ReadUInt128LittleEndian(page[128..]), BinaryPrimitives.ReadUInt128LittleEndian(page[160..]));
    }
}
