using System.Windows;
using System.Diagnostics;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private void OpenServices_Click(object sender, RoutedEventArgs e) => Open("services.msc");
    private void GitHub_Click(object sender, RoutedEventArgs e) => Open("https://github.com/Zuya73/x2zapret");
    private void Releases_Click(object sender, RoutedEventArgs e) => Open("https://github.com/Zuya73/x2zapret/releases");
    private void Open(string target)
    {
        try { Process.Start(new ProcessStartInfo(target) { UseShellExecute = true }); }
        catch (Exception error) when (error is System.ComponentModel.Win32Exception or InvalidOperationException)
        { ShowError("Не удалось открыть " + target + ". Откройте ссылку или путь вручную. " + UserMessages.Error(error)); }
    }
}
