using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private SystemPane StartupInventory()
    {
        var pane = new SystemPane(this, preview, lifetime.Token, "Состояние запуска",
            "Показывает отсутствующие файлы и повторяющиеся команды. Отключение сохраняет исходную запись. Для личной задачи с единственным триггером входа можно настроить задержку.",
            "Программа", "Запуск", "Расположение", "Проверка");
        var changes = new Stack<(StartupEntry Entry, bool Before)>();
        async Task Load(CancellationToken token)
        {
            var items = await Task.Run(StartupPrograms.List, token);
            var repeated = items.GroupBy(e => e.Command, StringComparer.OrdinalIgnoreCase)
                .Where(g => g.Count() > 1).Select(g => g.Key).ToHashSet(StringComparer.OrdinalIgnoreCase);
            var rows = await Task.Run(() => items.Select(entry =>
            {
                token.ThrowIfCancellationRequested();
                string path = entry.ApprovalKey.EndsWith("StartupFolder", StringComparison.Ordinal)
                    ? entry.Command : StartupApproval.Executable(entry.Command);
                string status = !Path.IsPathFullyQualified(path) || path.StartsWith(@"\\", StringComparison.Ordinal)
                    ? "Не проверено" : !File.Exists(path) ? "Недоступно" :
                    repeated.Contains(entry.Command) ? "Повтор" : "Файл найден";
                return new SystemRow(entry.Name, entry.Enabled ? "Включён" : "Отключён", $"{entry.Scope} · {path}", status, entry);
            }).ToArray(), token);
            pane.Show(rows, "Включено программ: " + items.Count(e => e.Enabled));
        }
        pane.Add("Проверить программы", Load);
        pane.Add("Включить / отключить", async token =>
        {
            if (pane.One.Item is not StartupEntry entry) { pane.Info = "Сначала выберите строку в списке программ."; return; }
            if (!pane.Confirm($"{(entry.Enabled ? "Отключить" : "Включить")} запуск «{entry.Name}» при входе?\n{entry.Scope}")) return;
            if (!StartupPrograms.List().Contains(entry)) throw new InvalidOperationException("Запись изменилась. Обновите список.");
            StartupPrograms.SetEnabled(entry, !entry.Enabled);
            changes.Push((entry with { Enabled = !entry.Enabled }, entry.Enabled));
            await Load(token);
        }, changes: true);
        pane.Add("Отменить переключение", async token =>
        {
            if (!changes.TryPeek(out var last)) { pane.Info = "В этом сеансе нет переключений."; return; }
            if (!pane.Confirm($"Вернуть прежнее состояние автозапуска «{last.Entry.Name}»?")) return;
            if (!StartupPrograms.List().Contains(last.Entry)) throw new InvalidOperationException("Запись изменилась. Автоматический возврат отменён.");
            StartupPrograms.SetEnabled(last.Entry, last.Before);
            changes.Pop();
            await Load(token);
        }, changes: true);
        async Task Tasks(CancellationToken token)
        {
            var tasks = await WindowsInventory.ReadAsync(WindowsInventory.Tasks, token);
            pane.Show(tasks.Select(t => t with { Item = new ScheduledEntry(t.Detail, t.Name) }), "Задачи входа и загрузки вне раздела Microsoft Windows");
        }
        pane.Add("Задачи входа", Tasks);
        foreach (var (label, delay) in new[] { ("Отложить на минуту", "PT1M"), ("Убрать задержку", "PT0S") })
        {
            pane.Add(label, async token =>
            {
                if (pane.One.Item is not ScheduledEntry item) { pane.Info = "Выберите строку в «Задачах входа»."; return; }
                if (!pane.Confirm($"{label} для задачи «{item.Name}»?\n\nМеняется только задержка входа текущего пользователя.")) return;
                await Task.Run(() => ScheduledDelay.Change(item, delay), token);
                await Tasks(token);
            }, changes: true, cancellable: false);
        }
        SystemLink(pane, "Планировщик заданий", "taskschd.msc");
        SystemLink(pane, "Автозагрузка Windows", "ms-settings:startupapps");
        return pane;
    }
}
