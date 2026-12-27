using Microsoft.Win32;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private SystemPane DriverInventory()
    {
        var pane = new SystemPane(this, preview, lifetime.Token, "Устройства и пакеты драйверов",
            "В таблице указаны версия, производитель, дата и INF. Резервная копия содержит сторонние пакеты из хранилища Windows. Для восстановления выберите один доверенный INF из копии.",
            "Устройство", "Версия", "Поставщик / дата", "Состояние");
        async Task Devices(bool errorsOnly, CancellationToken token)
        {
            var devices = await WindowsInventory.ReadAsync(WindowsInventory.Drivers, token);
            pane.Show(errorsOnly ? devices.Where(row => row.Status is "Нет драйвера" or "Проверить подпись" ||
                row.Status.StartsWith("Код ", StringComparison.Ordinal) || row.Name == "Неизвестное устройство") : devices,
                errorsOnly ? "Устройства для проверки" : "Сведения диспетчера устройств");
        }
        pane.Add("Все устройства", token => Devices(false, token));
        pane.Add("Проблемные устройства", token => Devices(true, token));
        pane.Add("История", async token =>
            pane.Show(await WindowsInventory.ReadAsync(WindowsInventory.DriverLog, token), "Последние 200 событий настройки устройств"));
        pane.Add("Сделать копию", async token =>
        {
            var folder = pane.Folder("Выберите место для копии драйверов");
            if (folder == null) { pane.Info = "Выбор отменён."; return; }
            var target = Path.Combine(folder, "x2-drivers-" + DateTime.Now.ToString("yyyyMMdd-HHmmss"));
            if (Directory.Exists(target)) throw new IOException("Такая папка уже существует. Повторите через секунду.");
            if (!pane.Confirm($"Сохранить все сторонние драйверы в папку?\n{target}")) return;
            Directory.CreateDirectory(target);
            int exit = await WindowsInventory.LaunchAsync(ProcessRunner.SystemTool("pnputil.exe"), ["/export-driver", "*", target], token);
            pane.Info = CommandStatus("Экспорт", exit) + " " + target;
        }, changes: true, cancellable: false);
        pane.Add("Восстановить из INF", async token =>
        {
            var dialog = new OpenFileDialog { Filter = "Пакет драйвера Windows|*.inf", CheckFileExists = true };
            if (dialog.ShowDialog(this) != true) { pane.Info = "Выбор отменён."; return; }
            string file = dialog.FileName;
            if (!Path.GetExtension(file).Equals(".inf", StringComparison.OrdinalIgnoreCase) || file.StartsWith(@"\\", StringComparison.Ordinal))
                throw new ArgumentException("Выберите локальный INF из резервной копии.");
            if (!pane.Confirm($"Добавить пакет в хранилище и применить его к совместимым устройствам?\n{file}\n\nWindows проверит подпись и выберет подходящий драйвер. Принудительного отката нет.")) return;
            int exit = await WindowsInventory.LaunchAsync(ProcessRunner.SystemTool("pnputil.exe"), ["/add-driver", file, "/install"], token);
            pane.Info = CommandStatus("Установка драйвера", exit);
        }, changes: true, cancellable: false);
        SystemLink(pane, "Диспетчер устройств", "devmgmt.msc");
        SystemLink(pane, "Необязательные обновления", "ms-settings:windowsupdate-optionalupdates");
        return pane;
    }
}
