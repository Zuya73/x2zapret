using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Data;
using Microsoft.Win32;
using Zapret.Core;
using Zapret.Core.SystemTools;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

internal sealed record SystemRow(string Name, string Value, string Detail = "", string Status = "", object? Item = null)
{
    internal string[] Fields => [Name, Value, Detail, Status];
}

internal sealed class SystemPane : StackPanel
{
    private readonly WrapPanel actions = new();
    private readonly TextBlock state = new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 12, 0, 8) };
    private readonly TextBox filter = new() { Width = 220, Margin = new Thickness(0, 4, 12, 6), ToolTip = "Поиск по всем столбцам" };
    private readonly DataGrid grid = new() { Height = 340, SelectionMode = DataGridSelectionMode.Extended,
        SelectionUnit = DataGridSelectionUnit.FullRow, IsReadOnly = true, AutoGenerateColumns = false, CanUserAddRows = false };
    private readonly Button cancel;
    private readonly CancellationToken lifetime;
    private readonly bool preview;
    private readonly MainWindow owner;
    private CancellationTokenSource? running;
    private SystemRow[] rows = [];
    private readonly string[] captions;
    private readonly TextBlock detail = new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 10, 0, 0) };
    internal string Info { set => state.Text = value; }
    internal SystemRow[] Selected => grid.SelectedItems.OfType<SystemRow>().ToArray();
    internal SystemRow One => Selected.Length == 1 ? Selected[0] : throw new InvalidOperationException("Выберите одну строку.");
    internal string? Folder(string title)
    {
        var dialog = new OpenFolderDialog { Title = title };
        return dialog.ShowDialog(owner) == true ? dialog.FolderName : null;
    }

    internal SystemPane(MainWindow owner, bool preview, CancellationToken lifetime, string title, string description, params string[] captions)
    {
        this.owner = owner; this.preview = preview; this.lifetime = lifetime;
        this.captions = captions.Length == 4 ? captions : ["Параметр", "Значение", "Подробности", "Состояние"];
        var body = new StackPanel();
        var card = new Border { Child = body };
        card.SetResourceReference(StyleProperty, "Card");
        Children.Add(card);
        var heading = new TextBlock { Text = title };
        heading.SetResourceReference(StyleProperty, "Heading");
        var intro = new TextBlock { Text = description, Margin = new Thickness(0, 0, 0, 12) };
        intro.SetResourceReference(StyleProperty, "Muted");
        body.Children.Add(heading); body.Children.Add(intro); body.Children.Add(actions);
        var search = new WrapPanel();
        search.Children.Add(new TextBlock { Text = "Поиск", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 10, 0) });
        AutomationProperties.SetName(filter, "Поиск · " + title);
        search.Children.Add(filter);
        var export = Button("Сохранить CSV");
        export.Click += (_, _) =>
        {
            try
            {
                if (grid.Items.Count == 0) { Info = "Нет строк для сохранения."; return; }
                var dialog = new SaveFileDialog { Filter = "Таблица CSV|*.csv", FileName = "x2-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") };
                if (dialog.ShowDialog(owner) != true) return;
                AtomicFile.Write(dialog.FileName, SystemReport.Csv(grid.Items.OfType<SystemRow>().Select(row => row.Fields).Prepend(this.captions)));
                Info = "Сохранены видимые строки. Перед отправкой проверьте личные данные в отчёте.";
            }
            catch (Exception e) { Info = UserMessages.Error(e); }
        };
        search.Children.Add(export);
        cancel = Button("Отменить"); cancel.Visibility = Visibility.Collapsed;
        cancel.Click += (_, _) => running?.Cancel();
        search.Children.Add(cancel);
        body.Children.Add(search); body.Children.Add(state); body.Children.Add(grid); body.Children.Add(detail);
        AutomationProperties.SetName(grid, title);
        var paths = new[] { "Name", "Value", "Detail", "Status" };
        for (int i = 0; i < paths.Length; i++)
            grid.Columns.Add(new DataGridTextColumn { Header = this.captions[i], Binding = new Binding(paths[i]),
                Width = new DataGridLength(i is 0 or 2 ? 1.5 : 1, DataGridLengthUnitType.Star), MinWidth = 100 });
        grid.SelectionChanged += (_, _) => detail.Text = Selected.Length switch
        {
            0 => "", 1 => string.Join("   ·   ", One.Fields.Where(x => !string.IsNullOrWhiteSpace(x))),
            _ => "Выбрано строк: " + Selected.Length
        };
        filter.TextChanged += (_, _) => Refresh();
        Info = "Выберите действие. Полные сведения появятся под таблицей при выборе строки.";
    }

    private static Button Button(string text)
    {
        var button = new Button { Content = text, Margin = new Thickness(0, 4, 8, 4), Padding = new Thickness(13, 9, 13, 9) };
        button.SetResourceReference(StyleProperty, "Chip");
        return button;
    }

    internal void Add(string label, Func<CancellationToken, Task> action, bool changes = false, bool cancellable = true)
    {
        var button = Button(label);
        if (actions.Children.Count == 0) button.SetResourceReference(StyleProperty, "Primary");
        button.Click += async (_, _) =>
        {
            if (running != null || lifetime.IsCancellationRequested) return;
            if (preview && changes) { Info = "В режиме просмотра изменения недоступны."; return; }
            using var source = CancellationTokenSource.CreateLinkedTokenSource(lifetime);
            running = source;
            actions.IsEnabled = filter.IsEnabled = grid.IsEnabled = false;
            cancel.Visibility = cancellable ? Visibility.Visible : Visibility.Collapsed;
            Info = label + "…";
            try { await owner.RunSystemAction(this, label, source, action); }
            catch (OperationCanceledException) { Info = "Операция остановлена. Уже выполненные действия сохраняются."; }
            catch (Exception e) { Info = UserMessages.Error(e); }
            finally
            {
                actions.IsEnabled = filter.IsEnabled = grid.IsEnabled = true;
                cancel.Visibility = Visibility.Collapsed;
                running = null;
            }
        };
        actions.Children.Add(button);
    }

    internal bool Confirm(string message)
    {
        if (!preview && MessageBox.Show(owner, message, "Подтвердите действие", MessageBoxButton.YesNo,
            MessageBoxImage.Warning, MessageBoxResult.No) == MessageBoxResult.Yes) return true;
        Info = "Изменения отменены.";
        return false;
    }

    internal void Show(IEnumerable<SystemRow> entries, string caption)
    {
        rows = entries.ToArray();
        filter.Clear();
        Refresh();
        Info = $"{DateTime.Now:HH:mm:ss}  ·  {caption}  ·  Строк: {rows.Length}";
    }

    private void Refresh()
    {
        string text = filter.Text.Trim();
        grid.ItemsSource = text.Length == 0 ? rows : rows.Where(row =>
            row.Fields.Any(f => f.Contains(text, StringComparison.CurrentCultureIgnoreCase))).ToArray();
    }
}
