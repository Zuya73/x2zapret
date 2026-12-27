using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using Microsoft.Win32;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private SpaceScan? spaceReport;
    private void BrowseSpace_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new OpenFolderDialog { Title = "Папка для анализа занятого места" };
        if (dialog.ShowDialog(this) == true) SpacePathBox.Text = dialog.FolderName;
    }
    private void ParentSpace_Click(object sender, RoutedEventArgs e)
    {
        try { SpacePathBox.Text = Directory.GetParent(Path.GetFullPath(SpacePathBox.Text))?.FullName ?? SpacePathBox.Text; }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
    internal async Task RunSpaceAsync()
    {
        if (busy || pcExporting) return;
        string root = SpacePathBox.Text;
        extendedRunning = true;
        await Execute(async token =>
        {
            try
            {
                SpaceFolderGrid.ItemsSource = SpaceFilesGrid.ItemsSource = null; spaceReport = null;
                var progress = new Progress<SpaceProgress>(p => SpaceStatusText.Text = $"Файлов: {p.Files:N0} · {p.Bytes / 1073741824d:0.00} ГиБ · пропущено: {p.Skipped:N0}");
                spaceReport = await Task.Run(() => SpaceAnalyzer.Scan(root, progress, token));
                RenderSpaceReport(spaceReport);
                if (token.IsCancellationRequested) throw new OperationCanceledException(token);
            }
            finally { extendedRunning = false; }
        }, "Анализ занятого места…");
    }
    internal void RenderSpaceReport(SpaceScan report)
    {
        SpaceFolderGrid.ItemsSource = report.Folders.Select(x => new SpaceView(x, report.Bytes)).ToArray();
        SpaceFilesGrid.ItemsSource = report.LargestFiles.Select(x => new SpaceView(x, report.Bytes)).ToArray();
        SpaceStatusText.Text = $"{(report.Partial ? "Частичный результат" : "Готово")} · {report.Files:N0} файлов · {report.Bytes / 1073741824d:0.00} ГиБ · пропущено: {report.Skipped:N0}";
    }
    internal sealed record SpaceView(SpaceEntry Entry, long Total)
    {
        public string Path => Entry.Path; public string Size => Entry.Size;
        public double Percent => Total == 0 ? 0 : 100d * Entry.Bytes / Total;
        public string Share => Percent.ToString("0.0") + "%";
    }
    private void SpaceSelection_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (!extendedInitialized || e.AddedItems.Count == 0) return;
        if (ReferenceEquals(sender, SpaceFilesGrid)) SpaceFolderGrid.SelectedItem = null;
        else SpaceFilesGrid.SelectedItem = null;
    }
    private async void StartSpace_Click(object sender, RoutedEventArgs e) => await RunSpaceAsync();
    private async void SpaceFolder_DoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (!busy && SpaceFolderGrid.SelectedItem is SpaceView view && view.Entry.Directory && view.Path != spaceReport?.Root)
        { SpacePathBox.Text = view.Path; await RunSpaceAsync(); }
    }
    private void OpenSpace_Click(object sender, RoutedEventArgs e)
    {
        if (busy) return;
        var view = SpaceFilesGrid.SelectedItem as SpaceView ?? SpaceFolderGrid.SelectedItem as SpaceView;
        if (view == null) return;
        try
        {
            var start = new ProcessStartInfo("explorer.exe") { UseShellExecute = true };
            start.ArgumentList.Add("/select,"); start.ArgumentList.Add(view.Path); Process.Start(start);
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
}
