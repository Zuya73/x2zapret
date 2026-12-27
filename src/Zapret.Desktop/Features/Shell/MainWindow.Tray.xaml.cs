using Forms = System.Windows.Forms;
using System.ComponentModel;
using System.Windows;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    internal void NotifyStartupFailure()
    {
        if (tray == null) CreateTray();
        tray!.ShowBalloonTip(7000, "x2zapret", "Не удалось запустить клиент. Откройте x2zapret через значок рядом с часами, чтобы увидеть причину.", Forms.ToolTipIcon.Warning);
    }
    private void CreateTray()
    {
        tray = new Forms.NotifyIcon
        {
            Icon = System.Drawing.Icon.ExtractAssociatedIcon(Environment.ProcessPath!) ?? System.Drawing.SystemIcons.Application,
            Text = "x2zapret", Visible = true
        };
        var menu = new Forms.ContextMenuStrip();
        menu.Items.Add("Открыть x2zapret", null, (_, _) => Dispatcher.Invoke(ShowFromTray));
        menu.Items.Add("Включить или отключить обход", null, (_, _) => Dispatcher.Invoke(() => Connect_Click(this, new RoutedEventArgs())));
        menu.Items.Add("X2 Tools", null, (_, _) => Dispatcher.Invoke(() => { SelectPage("Tools"); ShowFromTray(); }));
        var timerItem = new Forms.ToolStripMenuItem { Visible = false };
        timerItem.Click += (_, _) => Dispatcher.Invoke(() => { SelectPage("Tools"); ShowShutdownTool(); ShowFromTray(); });
        menu.Items.Add(timerItem);
        menu.Opening += (_, _) => Dispatcher.Invoke(() => { string? summary = TimerSummary(); timerItem.Visible = summary != null; timerItem.Text = summary ?? ""; });
        menu.Items.Add("Проверить обновления", null, (_, _) => Dispatcher.Invoke(() =>
        {
            SelectPage("Settings");
            ShowFromTray();
            CheckUpdates_Click(this, new RoutedEventArgs());
        }));
        menu.Items.Add(new Forms.ToolStripSeparator());
        menu.Items.Add("Выход", null, (_, _) => Dispatcher.Invoke(() => { forceExit = true; Close(); }));
        tray.ContextMenuStrip = menu;
        tray.DoubleClick += (_, _) => Dispatcher.Invoke(ShowFromTray);
        tray.BalloonTipClicked += (_, _) => Dispatcher.Invoke(() =>
        { SelectPage("Settings"); ShowFromTray(); });
    }

    private void ShowFromTray() { if (miniWindow != null) { miniWindow.Close(); return; } ShowInTaskbar = true; WindowState = WindowState.Normal; Show(); Activate(); }

    private void Window_Closing(object? sender, CancelEventArgs e)
    {
        if (preview) return;
        if (!forceExit && ready && settings.MinimizeToTray)
        { e.Cancel = true; Hide(); return; }
        if (busy && operationCancellation != null)
        {
            e.Cancel = true; exitRequested = true;
            operationCancellation.Cancel();
            StatusText.Text = "Завершение операции и восстановление подключения…";
        }
    }

    public void ExitForSmokeTest() { forceExit = true; Close(); }
}
