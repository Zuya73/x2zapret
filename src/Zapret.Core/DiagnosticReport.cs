using System.Text;

namespace Zapret.Core;

public enum DiagnosticStatus { Passed, Information, Unavailable, Warning, Error }

public sealed record DiagnosticCheck(string Name, DiagnosticStatus Status, string Detail, string? Action = null)
{
    public bool NeedsAttention => Status is DiagnosticStatus.Unavailable or DiagnosticStatus.Warning or DiagnosticStatus.Error;
    public string StatusText => Status switch
    {
        DiagnosticStatus.Passed => "В норме",
        DiagnosticStatus.Information => "Сведения",
        DiagnosticStatus.Warning => "Внимание",
        DiagnosticStatus.Error => "Проблема",
        _ => "Не проверено"
    };
}

public sealed record DiagnosticReport(DateTimeOffset CheckedAt, string Version,
    IReadOnlyList<DiagnosticCheck> SystemChecks, IReadOnlyList<DiagnosticCheck> NetworkChecks)
{
    public DiagnosticCheck? MainIssue => NetworkChecks.Concat(SystemChecks)
        .Where(check => check.NeedsAttention).OrderByDescending(check => check.Status)
        .ThenByDescending(check => check.Action != null).FirstOrDefault();

    public static IReadOnlyList<DiagnosticCheck> FromNetwork(ConnectionHealth? connection)
    {
        if (connection is not { Checks.Count: > 0 })
            return [new("Доступность сервисов", DiagnosticStatus.Unavailable, "Не удалось выполнить сетевые проверки.",
                "Повторите диагностику после подключения к интернету.")];

        return new[] { "Internet", "Discord", "YouTube" }.Select(group =>
        {
            string name = group == "Internet" ? "Контрольные сайты" : group;
            var checks = connection.Checks.Where(check => check.Group == group).ToArray();
            if (checks.Length == 0)
                return new DiagnosticCheck(name, DiagnosticStatus.Unavailable, "Результат проверки отсутствует.");

            bool passed = connection.GroupAvailable(group);
            string detail = string.Join(Environment.NewLine, checks.Select(check =>
                $"{check.Name} · {(check.Available ? $"{check.Milliseconds:0} мс" : check.Detail)}"));
            string? action = null;
            if (!passed && !connection.InternetAvailable)
                action = group == "Internet" ? "Проверьте обычные сайты в браузере и подключение Windows." :
                    "Сначала проверьте, открываются ли обычные сайты в браузере.";
            else if (!passed && group != "Internet")
                action = "Если сервис также недоступен в браузере, попробуйте другой профиль в «Автоподборе».";
            return new(name, passed ? DiagnosticStatus.Passed : DiagnosticStatus.Warning, detail, action);
        }).ToArray();
    }

    public string Format()
    {
        var report = new StringBuilder().AppendLine($"x2zapret {Version} · Диагностика")
            .AppendLine($"Проверено {CheckedAt.ToLocalTime():dd.MM.yyyy HH:mm:ss zzz}").AppendLine();
        foreach (var (title, checks) in new[] { ("Windows и движок", SystemChecks), ("Доступность сервисов", NetworkChecks) })
        {
            report.AppendLine(title);
            foreach (var check in checks)
            {
                report.AppendLine($"- {check.Name} · {check.StatusText}");
                report.AppendLine(check.Detail);
                if (check.Action != null) report.AppendLine(check.Action);
            }
            report.AppendLine();
        }
        return report.ToString();
    }
}
