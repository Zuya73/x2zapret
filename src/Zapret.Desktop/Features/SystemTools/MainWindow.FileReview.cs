using System.Windows;
using Zapret.Core;
using Zapret.Core.SystemTools;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private SystemPane ReviewFiles(bool duplicates)
    {
        var pane = new SystemPane(this, preview, lifetime.Token, duplicates ? "Сравнение содержимого" : "Выборочная очистка",
            (duplicates ? "Сравнение по размеру и SHA-256. В каждой группе оставьте хотя бы одну копию. " :
            "Личные временные файлы и кэш DirectX старше семи дней. ") +
            "Для выбора нескольких строк удерживайте Ctrl. Карантин обратим и не освобождает место до удаления его содержимого.",
            "Путь", "Размер", "Изменён", "Группа");
        ReviewScan? scan = null;
        var held = new List<HeldFile>();
        async Task Inspect(string? location, long minimum, CancellationToken token)
        {
            if (location == null) { pane.Info = "Папка не выбрана."; return; }
            var progress = new Progress<int>(count => pane.Info = $"Проверено объектов: {count:N0}");
            var found = await Task.Run(() => FileReview.Scan(location, minimum, duplicates ? null : DateTime.UtcNow.AddDays(-7), token, progress), token);
            scan = found;
            pane.Show(found.Files.Select(f => new SystemRow(f.Path, f.Size, f.Modified, f.Group, f)),
                $"{found.Root} · просмотрено {found.Visited:N0} · пропущено {found.Skipped:N0}" +
                (found.Partial ? " · достигнут лимит, выберите папку поменьше" : ""));
        }
        if (duplicates)
        {
            pane.Add("Найти от 1 МиБ", token => Inspect(pane.Folder("Где искать одинаковые файлы?"), 1048576, token));
            pane.Add("Все размеры", token => Inspect(pane.Folder("Где искать одинаковые файлы?"), 1, token));
        }
        else
        {
            string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            pane.Add("Проверить Temp", token => Inspect(Path.Combine(local, "Temp"), 0, token));
            pane.Add("Кэш DirectX", token => Inspect(Path.Combine(local, "D3DSCache"), 0, token));
            pane.Add("Другие категории", _ => { Dispatcher.BeginInvoke(() => OpenEntry("space")); pane.Info = "Открыта очистка по категориям."; return Task.CompletedTask; });
        }
        pane.Add("В карантин", async token =>
        {
            var selected = pane.Selected.Select(x => x.Item).OfType<ReviewFile>().ToHashSet();
            if (scan == null || selected.Count == 0) { pane.Info = "Сначала найдите файлы и выделите нужные строки."; return; }
            if (duplicates && scan.Files.GroupBy(f => f.Digest).Any(g => g.All(selected.Contains)))
            { pane.Info = "Выделены все копии одной из групп. Оставьте хотя бы одну."; return; }
            var folder = pane.Folder("Выберите папку для карантина вне проверяемой папки на том же диске");
            if (folder == null) { pane.Info = "Перенос отменён."; return; }
            if (!pane.Confirm($"Перенести {selected.Count} файл(ов) объёмом {SystemReport.Size(selected.Sum(x => x.Bytes))} в карантин?\n{folder}\n\n" +
                "До выхода из приложения файл можно вернуть кнопкой «Восстановить». Для ручного восстановления в карантине сохраняется карта путей.")) return;
            string destination = FileReview.CreateQuarantine(scan, folder);
            int moved = 0, skipped = 0;
            string? failure = null;
            var snapshot = scan;
            foreach (var file in selected)
            {
                token.ThrowIfCancellationRequested();
                try
                {
                    var item = await Task.Run(() => FileReview.Move(snapshot, file, selected, destination, token,
                        (from, to) => File.AppendAllText(Path.Combine(destination, "restore.txt"),
                            Path.GetFileName(to) + "   →   " + from + Environment.NewLine)), token);
                    held.Add(item);
                    moved++;
                }
                catch (Exception e) when (e is IOException or UnauthorizedAccessException)
                { skipped++; failure = e.Message; }
            }
            pane.Show(HeldRows(), $"Перемещено {moved} · пропущено {skipped} · {failure ?? destination}");
            scan = null;
        }, changes: true);
        IEnumerable<SystemRow> HeldRows() => held.Select(f => new SystemRow(f.Original.Path, f.Original.Size, f.StoredPath, "Карантин", f));
        pane.Add("Карантин сеанса", _ =>
        {
            pane.Show(HeldRows(), "Выберите файлы для восстановления");
            return Task.CompletedTask;
        });
        pane.Add("Восстановить", async token =>
        {
            var items = pane.Selected.Select(r => r.Item).OfType<HeldFile>().ToArray();
            if (items.Length == 0) { pane.Info = "Откройте карантин сеанса и выберите файлы."; return; }
            if (!pane.Confirm($"Вернуть {items.Length} файл(ов) в исходные папки? Существующие файлы не заменяются.")) return;
            int count = 0;
            foreach (var item in items)
            {
                try
                {
                    await Task.Run(() => FileReview.Restore(item, token), token);
                    held.Remove(item);
                    count++;
                }
                catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException) { }
            }
            pane.Show(HeldRows(), $"Восстановлено {count} из {items.Length}. Занятые, изменённые или недоступные пути пропущены");
        }, changes: true);
        return pane;
    }
}
