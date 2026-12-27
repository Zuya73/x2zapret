using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;
using Microsoft.Win32;
using Zapret.Client.Logs;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private readonly SessionLog sessionLog;
    private int logRefreshQueued;

    private void Log(string message) => RecordEvent(message, false);
    private void LogError(string message) => RecordEvent(message, true);

    private void RecordEvent(string message, bool error)
    {
        sessionLog.Append(message, error);
        CaptureNotice(message, error);
        // Coalesce bursts from worker threads. A hidden log does not need text layout.
        if (Dispatcher.HasShutdownStarted || Interlocked.Exchange(ref logRefreshQueued, 1) != 0) return;
        Dispatcher.BeginInvoke(DispatcherPriority.Background, new Action(() =>
        {
            Interlocked.Exchange(ref logRefreshQueued, 0);
            if (LogsPanel.IsVisible) RefreshLog();
        }));
    }

    internal void PopulateLogPreview()
    {
        if (!preview) throw new InvalidOperationException();
        Log("Проверка обновлений завершена.");
        LogError("Пример ошибки проверки диска.");
        RefreshLog(reset: true);
    }

    private void LogFilterChanged(object sender, RoutedEventArgs e)
    {
        if (LogBox != null) RefreshLog(reset: true);
    }

    private void RefreshLog(bool reset = false)
    {
        var view = sessionLog.Read(LogSearch.Text, LogErrors.IsChecked == true);
        LogCount.Text = $"Показано событий: {view.Matches} из {view.Total}";
        SaveFilteredLog.IsEnabled = view.Matches > 0;
        if (LogBox.Text == view.Text) return;
        bool follow = LogBox.VerticalOffset + LogBox.ViewportHeight >= LogBox.ExtentHeight - 2;
        double offset = LogBox.VerticalOffset;
        if (!reset && view.Text.StartsWith(LogBox.Text, StringComparison.Ordinal))
            LogBox.AppendText(view.Text[LogBox.Text.Length..]);
        else LogBox.Text = view.Text;
        if (reset && view.Matches != view.Total) LogBox.ScrollToHome();
        else if (reset || follow) LogBox.ScrollToEnd();
        else LogBox.ScrollToVerticalOffset(offset);
    }

    private void LogShortcut(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.F && Keyboard.Modifiers == ModifierKeys.Control)
        {
            LogSearch.Focus();
            LogSearch.SelectAll();
            e.Handled = true;
        }
        else if (e.Key == Key.Escape && LogSearch.IsKeyboardFocusWithin)
        {
            LogSearch.Clear();
            e.Handled = true;
        }
    }

    private void ExportLog_Click(object sender, RoutedEventArgs e)
    {
        bool filtered = sender == SaveFilteredLog;
        var dialog = new SaveFileDialog { Filter = "Текстовый журнал|*.txt",
            FileName = filtered ? "x2zapret-selection.txt" : "x2zapret-log.txt" };
        if (dialog.ShowDialog(this) != true) return;
        try { AtomicFile.Write(dialog.FileName, filtered ? LogBox.Text : sessionLog.Read().Text); }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
}
