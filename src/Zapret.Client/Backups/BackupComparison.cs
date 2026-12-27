using System.Text.Json;
using Zapret.Core;

namespace Zapret.Client.Backups;

public static class BackupComparison
{
    private static readonly string[] Labels = ["Сайты для обхода", "Сайты без обхода", "IP без обхода", "Дополнительные IP"];
    private static readonly Dictionary<string, string> Settings = new()
    {
        ["strategyId"] = "Профиль", ["ipSet"] = "IPSet", ["gameFilter"] = "Игровой фильтр",
        ["tcpPorts"] = "Порты TCP", ["udpPorts"] = "Порты UDP", ["discordFake"] = "Пакет Discord",
        ["gameFake"] = "Игровой пакет", ["minimizeToTray"] = "Сворачивать в трей", ["startup"] = "Автозапуск",
        ["autoUpdate"] = "Проверять обновления", ["monitorConnection"] = "Контроль связи",
        ["autoReconnect"] = "Восстановление связи", ["sensorAlerts"] = "Предупреждения датчиков",
        ["advancedTools"] = "Дополнительные инструменты", ["overheatAlert"] = "Предупреждение о перегреве", ["theme"] = "Тема"
    };

    public static IReadOnlyList<string> Changes(BackupSnapshot current, BackupSnapshot incoming)
    {
        var lines = new List<string>();
        var saved = JsonSerializer.SerializeToElement(current.Settings, StrategyCatalog.JsonOptions);
        var restored = JsonSerializer.SerializeToElement(incoming.Settings, StrategyCatalog.JsonOptions);
        foreach (var item in restored.EnumerateObject())
        {
            var old = saved.GetProperty(item.Name);
            if (!JsonElement.DeepEquals(old, item.Value))
                lines.Add($"{Settings.GetValueOrDefault(item.Name, item.Name)} · {Display(old)} → {Display(item.Value)}");
        }
        for (int i = 0; i < Labels.Length; i++)
        {
            if (current.Lists[i] == incoming.Lists[i]) continue;
            var a = Entries(current.Lists[i]);
            var b = Entries(incoming.Lists[i]);
            var added = b.Except(a).ToArray();
            var removed = a.Except(b).ToArray();
            lines.Add(added.Length + removed.Length == 0 ? Labels[i] + " · изменён порядок строк или комментарии"
                : $"{Labels[i]} · добавится {added.Length}, удалится {removed.Length}");
            foreach (string item in added.Take(8)) lines.Add("+ " + item);
            foreach (string item in removed.Take(8)) lines.Add("− " + item);
            if (added.Length > 8 || removed.Length > 8) lines.Add("Показаны первые 8 строк каждого вида.");
        }
        return lines;
    }

    private static HashSet<string> Entries(string text) => text.Split('\n', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries)
        .Where(line => !line.StartsWith('#')).ToHashSet();

    private static string Display(JsonElement value)
    {
        string text = value.ToString().ReplaceLineEndings(" ");
        return text switch
        {
            "True" => "да", "False" => "нет", "Disabled" => "выкл.", "Tray" => "в трей",
            "TrayAndConnect" => "в трей с подключением", "Light" => "светлая", "Dark" => "тёмная",
            "System" => "как в Windows", _ => text.Length > 100 ? text[..100] + "…" : text
        };
    }
}
