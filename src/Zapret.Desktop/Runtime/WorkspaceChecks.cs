using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using Zapret.Client.Workspace;

namespace Zapret.Desktop.Runtime;

internal static class WorkspaceChecks
{
    internal static async Task RunAsync(MainWindow window, string folder, Action<bool, string> require)
    {
        window.OpenCatalog(true);
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        require(window.CatalogView.IsVisible && window.CatalogResults.Children.Count == ToolCatalog.Entries.Count,
            "Tool catalog renders every registered destination");
        InterfacePreview.Save(window, Path.Combine(folder, "catalog-preview.png"));
        window.CatalogSearch.Text = "вайфай";
        require(window.CatalogResults.Children.Count == 1, "Russian synonym narrows the visible results");
        window.CatalogSearch.Clear();

        foreach (var item in ToolCatalog.Entries.Where(x => x.Host is not (ToolHost.Classic or ToolHost.Page) && x.Id != "compact"))
        {
            window.OpenEntry(item.Id);
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            require(window.ToolSurface.Content is FrameworkElement { IsVisible: true, ActualHeight: > 0 } &&
                window.ModuleHeading.Text == item.Title && window.ErrorBanner.Visibility != Visibility.Visible,
                "Opens without executing a command: " + item.Id + " " + window.ErrorText.Text);
            if (item.Id is "updates" or "dashboard" or "pc-health" or "session")
                InterfacePreview.Save(window, Path.Combine(folder, item.Id + "-preview.png"));
        }
        window.ModuleStar.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        require(window.ModuleStar.Content.ToString()!.Contains("★"), "Favorite star responds");
        window.OpenEntry("timer");
        require(window.StandardTools.IsVisible && window.ShutdownToolPanel.IsVisible && window.ToolSurface.Content == null,
            "Classic tools remain accessible after lazy modules");
        window.SelectPage("Home");
        window.ShowCompactWindow();
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        var mini = window.OwnedWindows.Cast<Window>().Single();
        require(mini.IsVisible && mini.ActualWidth > 200, "Compact mode opens on the active desktop");
        mini.Close();
        window.SidebarAction.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        require(window.MenuWidth.Width.Value < 100, "Icon-only navigation");
        window.SidebarAction.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        require(window.MenuWidth.Width.Value >= 200, "Full navigation restored");
    }
}
