using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Xml.Linq;
using Zapret.Core;

namespace Zapret.Desktop;

internal sealed record ScheduledEntry(string Folder, string Name);

internal static class ScheduledDelay
{
    // Only update existing interactive, least-privilege tasks of the current user. Never add a task or change its action.
    public static void Change(ScheduledEntry entry, string delay)
    {
        using var identity = WindowsIdentity.GetCurrent();
        string sid = identity.User?.Value ?? throw new InvalidOperationException("Не удалось определить текущего пользователя.");
        if (entry.Folder.StartsWith(@"\Microsoft\", StringComparison.OrdinalIgnoreCase) || delay is not ("PT1M" or "PT0S"))
            throw new InvalidOperationException("Системную задачу нельзя изменить из x2zapret.");
        object? service = null, folder = null, task = null, updated = null;
        try
        {
            service = Activator.CreateInstance(Type.GetTypeFromProgID("Schedule.Service", throwOnError: true)!);
            ((dynamic)service!).Connect();
            folder = ((dynamic)service!).GetFolder(entry.Folder);
            task = ((dynamic)folder!).GetTask(entry.Name);
            string xml = (string)((dynamic)task!).Xml;
            var root = XElement.Parse(xml);
            var ns = StartupPolicy.TaskNamespace;
            var principals = root.Element(ns + "Principals")?.Elements().ToArray();
            var triggers = root.Element(ns + "Triggers")?.Elements().ToArray();
            if (principals is not { Length: 1 } || principals[0].Element(ns + "UserId")?.Value != sid ||
                principals[0].Element(ns + "LogonType")?.Value != "InteractiveToken" ||
                principals[0].Element(ns + "RunLevel")?.Value is not (null or "LeastPrivilege") ||
                triggers is not { Length: 1 } || triggers[0].Name != ns + "LogonTrigger" ||
                triggers[0].Element(ns + "UserId")?.Value != sid)
                throw new InvalidOperationException("Изменение доступно только для личной задачи без повышения прав с одним триггером входа. Остальные задачи можно проверить в планировщике Windows.");
            var old = triggers[0].Element(ns + "Delay");
            if (delay == "PT1M" && old?.Value is not (null or "PT0S" or "PT1M"))
                throw new InvalidOperationException("У задачи уже есть другая задержка. Измените её вручную в планировщике.");
            if (delay == "PT0S" && old?.Value != "PT1M")
                throw new InvalidOperationException("Можно снять только минутную задержку.");
            triggers[0].SetElementValue(ns + "Delay", delay);
            if ((string)((dynamic)task!).Xml != xml) throw new InvalidOperationException("Задача изменилась, обновите список.");
            // TASK_UPDATE | TASK_IGNORE_REGISTRATION_TRIGGERS, TASK_LOGON_INTERACTIVE_TOKEN.
            updated = ((dynamic)folder!).RegisterTask(entry.Name, root.ToString(), 4 | 32, sid, null, 3, null);
        }
        finally
        {
            foreach (var obj in new[] { updated, task, folder, service })
                if (obj != null && Marshal.IsComObject(obj)) Marshal.FinalReleaseComObject(obj);
        }
    }
}
