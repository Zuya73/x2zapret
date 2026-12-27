using System.Windows;
using Zapret.Core;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private async void ClearCache_Click(object sender, RoutedEventArgs e)
    {
        if (maintenance == null) return;
        if (MessageBox.Show(this, "Очистка удалит временные файлы Discord. Перед очисткой полностью закройте Discord через меню значка рядом с часами. Продолжить?", "Кэш Discord", MessageBoxButton.YesNo) != MessageBoxResult.Yes) return;
        await Execute(_ => { maintenance.ClearDiscordCache(); Log("Кэш Discord очищен."); return Task.CompletedTask; }, "Очистка кэша");
    }
    private async void Timestamps_Click(object sender, RoutedEventArgs e)
    {
        if (MessageBox.Show(this, "Включить временные метки TCP в сетевых пакетах Windows? Используйте эту настройку, если она требуется выбранному профилю.", "TCP timestamps", MessageBoxButton.YesNo) != MessageBoxResult.Yes) return;
        await Execute(async token =>
        {
            var result = await ProcessRunner.RunAsync(ProcessRunner.SystemTool("netsh.exe"), ["interface", "tcp", "set", "global", "timestamps=enabled"], TimeSpan.FromSeconds(15), token);
            if (result.ExitCode != 0) throw new InvalidOperationException(result.Output + result.Error);
            Log("TCP timestamps включены. Для применения перезапустите движок.");
        }, "Настройка TCP timestamps");
    }
    private async void UpdateIpSet_Click(object sender, RoutedEventArgs e)
    {
        if (maintenance != null) await Execute(async token => { await maintenance.UpdateIpSetAsync(token); Log("Список IP-адресов обновлён. Отключите и снова включите обход, чтобы применить изменения."); }, "Загрузка IPSet");
    }
    private async void UpdateHosts_Click(object sender, RoutedEventArgs e)
    {
        if (maintenance == null) return;
        if (MessageBox.Show(this, "В файл Windows hosts будут добавлены адреса от Flowseal. Этот файл задаёт адреса сайтов вручную. Ваши записи сохранятся, а перед изменением будет создана резервная копия. Продолжить?", "Обновление hosts", MessageBoxButton.YesNo) != MessageBoxResult.Yes) return;
        await Execute(async token => { await maintenance.UpdateHostsAsync(token); Log("Блок x2zapret в hosts обновлён."); }, "Обновление hosts");
    }
    private async void RemoveHosts_Click(object sender, RoutedEventArgs e)
    { if (maintenance != null) await Execute(_ => { maintenance.ModifyHosts(null); Log("Управляемый блок hosts удалён."); return Task.CompletedTask; }, "Восстановление hosts"); }
}
