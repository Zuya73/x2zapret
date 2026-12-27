using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using Zapret.Client.Workspace;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private readonly WorkspaceStore workspace;
    private WorkspaceOptions Options => workspace.Current;
    private string catalogFilter = ToolCatalog.All;
    private string? currentModule;
    private ToolEntry? firstResult;
    private readonly Dictionary<string, UIElement> moduleCache = new();

    private bool SaveWorkspace(WorkspaceOptions next)
    {
        try { workspace.Save(next); return true; }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        { ShowError("Не удалось сохранить параметры интерфейса. " + ex.Message); return false; }
    }

    private void InitializeWorkspace()
    {
        try { workspace.Load(); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or System.Text.Json.JsonException or InvalidDataException)
        { LogError("Параметры интерфейса недоступны. " + ex.Message); }
        PreviewKeyDown += (_, e) =>
        {
            if (Keyboard.Modifiers != ModifierKeys.Control || e.Key != Key.K) return;
            e.Handled = true;
            OpenCatalog(true);
        };
        ApplySidebar();
        InitializeDashboard();
        if (!preview && !startupLaunch && !Options.Welcomed && !preferences.Exists)
            WelcomeHint.Visibility = Visibility.Visible;
    }

    private void Sidebar_Click(object sender, RoutedEventArgs e)
    {
        if (SaveWorkspace(Options with { Narrow = !Options.Narrow })) ApplySidebar();
    }

    private void ApplySidebar()
    {
        var visible = Options.Narrow ? Visibility.Collapsed : Visibility.Visible;
        MenuWidth.Width = new GridLength(Options.Narrow ? 94 : 248);
        BrandHeader.Visibility = SidebarFooter.Visibility = visible;
        foreach (var b in NavigationPanel.Children.OfType<Button>())
        {
            if (b.Content is not StackPanel row || row.Children.Count < 2) continue;
            row.Children[1].Visibility = visible;
            b.ToolTip = Options.Narrow ? AutomationProperties.GetName(b) : null;
        }
    }

    private Button ActionChip(string label, Action click, bool active = false)
    {
        var b = new Button { Content = label, Style = (Style)FindResource(active ? "ChipActive" : "Chip") };
        b.Click += (_, _) => click();
        return b;
    }

    private void Library_Click(object sender, RoutedEventArgs e) => OpenCatalog(false);
    private void Search_Click(object sender, RoutedEventArgs e) => OpenCatalog(true);
    private void Notices_Click(object sender, RoutedEventArgs e) => OpenEntry("notifications");
    private void Widget_Click(object sender, RoutedEventArgs e) => OpenEntry((string)((Button)sender).Tag);

    private bool CanChangeTool()
    {
        if (!diskBenchmarkRunning && !extendedRunning && !pcExporting && !busy) return true;
        StatusText.Text = "Дождитесь завершения операции или отмените её.";
        return false;
    }

    private void ShowToolsView(StackPanel view)
    {
        foreach (var item in new[] { CatalogView, ModuleView, StandardTools })
            item.Visibility = item == view ? Visibility.Visible : Visibility.Collapsed;
        if (view != ModuleView) { ToolSurface.Content = null; currentModule = null; }
        LibraryButton.Content = view == CatalogView ? "Открыть «О ПК»" : "Каталог инструментов";
        if (ToolsPanel.IsVisible) { SmoothScroll.Stop(PageScroll); PageScroll.ScrollToTop(); }
    }

    internal void OpenCatalog(bool reset)
    {
        if (!CanChangeTool()) return;
        if (!reset && CatalogView.IsVisible) { OpenEntry("pc"); return; }
        ShowToolsView(CatalogView);
        SelectPage("Tools");
        if (reset) { catalogFilter = ToolCatalog.All; CatalogSearch.Clear(); }
        RenderCatalog();
        PageScroll.ScrollToTop();
        CatalogSearch.Focus();
        CatalogSearch.SelectAll();
    }

    private void CatalogSearch_Changed(object sender, TextChangedEventArgs e)
    {
        if (CatalogResults == null) return;
        if (CatalogSearch.Text.Length > 0) catalogFilter = ToolCatalog.All;
        RenderCatalog();
    }
    private void CatalogSearch_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && firstResult != null) { e.Handled = true; OpenEntry(firstResult.Id); }
        if (e.Key == Key.Escape)
        {
            e.Handled = true;
            if (CatalogSearch.Text.Length == 0) SelectPage("Home"); else CatalogSearch.Clear();
        }
    }

    private void RenderCatalog()
    {
        CatalogCategories.Children.Clear();
        foreach (string category in new[] { ToolCatalog.All, ToolCatalog.Favorites }.Concat(ToolCatalog.Entries.Select(x => x.Category).Distinct()))
            CatalogCategories.Children.Add(ActionChip(category, () => { catalogFilter = category; RenderCatalog(); }, catalogFilter == category));
        CatalogResults.Children.Clear();
        var results = ToolCatalog.Search(CatalogSearch.Text, catalogFilter, Options.Favorites).ToList();
        firstResult = results.FirstOrDefault();
        CatalogCount.Text = results.Count == 0 ? catalogFilter == ToolCatalog.Favorites ? "Нажмите звезду рядом с инструментом, чтобы закрепить его." : "Совпадений нет. Попробуйте другое слово." :
            $"Найдено: {results.Count}    ·    Enter открывает первый результат";
        foreach (var entry in results)
        {
            var row = new DockPanel { Margin = new Thickness(0, 0, 0, 8) };
            bool marked = Options.Favorites.Contains(entry.Id);
            var star = ActionChip(marked ? "★" : "☆", () => ToggleFavorite(entry.Id), marked);
            star.FontSize = 17;
            star.Margin = new Thickness(8, 0, 0, 0);
            star.ToolTip = marked ? "Убрать из избранного" : "В избранное";
            AutomationProperties.SetName(star, star.ToolTip + " · " + entry.Title);
            DockPanel.SetDock(star, Dock.Right);
            row.Children.Add(star);
            var labels = new DockPanel();
            var group = new TextBlock { Text = entry.Category, Style = (Style)FindResource("Muted"), FontSize = 12, Margin = new Thickness(8, 0, 0, 0) };
            DockPanel.SetDock(group, Dock.Right);
            labels.Children.Add(group);
            labels.Children.Add(new TextBlock { Text = entry.Title, TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center });
            var open = new Button { Content = labels, HorizontalContentAlignment = HorizontalAlignment.Stretch };
            AutomationProperties.SetName(open, entry.Title);
            open.Click += (_, _) => OpenEntry(entry.Id);
            row.Children.Add(open);
            CatalogResults.Children.Add(row);
        }
    }

    private void ModuleStar_Click(object sender, RoutedEventArgs e)
    { if (currentModule != null) ToggleFavorite(currentModule); }

    private void ToggleFavorite(string id)
    {
        if (!SaveWorkspace(Options with { Favorites = WorkspaceOptions.Toggle(Options.Favorites, id) })) return;
        if (CatalogView.IsVisible) RenderCatalog();
        UpdateFavoriteActions();
        UpdateStar();
    }

    private void UpdateStar() => ModuleStar.Content = currentModule != null && Options.Favorites.Contains(currentModule)
        ? "★  В избранном" : "☆  В избранное";

    internal void OpenEntry(string id)
    {
        var entry = ToolCatalog.Get(id);
        if (entry.Host == ToolHost.Page) { SelectPage(id); return; }
        if (id == "compact") { ShowCompactWindow(); return; }
        if (!CanChangeTool()) return;
        try
        {
            if (entry.Host == ToolHost.Classic)
            {
                switch (id)
                {
                    case "pc": ShowPcTool(); break;
                    case "timer": ShowShutdownTool(); break;
                    case "startup-basic": ShowStartupTool(); break;
                    case "disk": ShowDiskTool(); break;
                    case "sensors": ShowExtendedTool("Sensors"); break;
                    case "network": ShowExtendedTool("Network"); break;
                    case "space": ShowExtendedTool("Space"); break;
                    default: throw new InvalidOperationException(id);
                }
            }
            else
            {
                if (!moduleCache.TryGetValue(id, out var element))
                {
                    element = entry.Host switch
                    {
                        ToolHost.System => CreateSystemTools(id),
                        ToolHost.Live => CreateLiveTools(id),
                        ToolHost.Maintenance => CreateMaintenanceTools(id),
                        _ => id switch
                        {
                            "dashboard" => CreateWidgetEditor(),
                            "notifications" => CreateNotices(),
                            "welcome" => CreateWelcome(),
                            _ => throw new InvalidOperationException(id)
                        }
                    };
                    if (entry.Host != ToolHost.Workspace) moduleCache[id] = element;
                }
                ShowToolsView(ModuleView);
                currentModule = id;
                ModuleHeading.Text = entry.Title;
                UpdateStar();
                ToolSurface.Content = element;
                Motion.To(ToolSurface, OpacityProperty, 1, 150, .88);
            }
            SelectPage("Tools");
            PageScroll.ScrollToTop();
        }
        catch (Exception error) { LogError(entry.Title + " · " + error.Message); ShowError(UserMessages.Error(error)); }
    }
}
