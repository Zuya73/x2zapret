using System.Net.Http;
using System.Runtime.InteropServices;
using System.Windows;
using Microsoft.CSharp.RuntimeBinder;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private CancellationTokenSource? telegramProxyOperation;

    private async void StartTelegramProxy_Click(object sender, RoutedEventArgs e)
    {
        if (preview || telegramProxyOperation != null) return;

        using var cancellation = CancellationTokenSource.CreateLinkedTokenSource(lifetime.Token);
        telegramProxyOperation = cancellation;
        StartTelegramProxyButton.IsEnabled = false;
        CancelTelegramProxyButton.Visibility = Visibility.Visible;
        TelegramProxyFolderButton.Visibility = Visibility.Collapsed;
        TelegramProxyStatus.Text = "Готовим прокси для Telegram…";
        var progress = new Progress<int>(percent =>
        {
            if (telegramProxyOperation == cancellation && !cancellation.IsCancellationRequested)
                TelegramProxyStatus.Text = $"Скачиваем TG WS Proxy · {percent} %";
        });

        try
        {
            using var executable = await Task.Run(() => TelegramProxy.PrepareAsync(paths.Root, progress, cancellation.Token), cancellation.Token);
            cancellation.Token.ThrowIfCancellationRequested();
            TelegramProxyFolderButton.Visibility = Visibility.Visible;
            try
            {
                TelegramProxy.LaunchFromExplorer(executable.Name);
                TelegramProxyStatus.Text = "Откройте меню значка TG WS Proxy рядом с часами, выберите «Открыть в Telegram» и подтвердите подключение в Telegram Desktop.";
            }
            catch (Exception error) when (error is COMException or InvalidOperationException or RuntimeBinderException)
            {
                TelegramProxyStatus.Text = "Не удалось запустить прокси. Нажмите «Открыть папку прокси» и запустите TgWsProxy_windows.exe.";
                LogError("TG WS Proxy — " + error.Message);
            }
        }
        catch (OperationCanceledException)
        {
            TelegramProxyStatus.Text = "Запуск TG WS Proxy отменён.";
        }
        catch (HttpRequestException error)
        {
            TelegramProxyStatus.Text = "Не удалось скачать TG WS Proxy. Проверьте доступ к GitHub и повторите попытку.";
            LogError("TG WS Proxy — " + error.Message);
        }
        catch (Exception error) when (error is InvalidDataException or IOException or UnauthorizedAccessException or TimeoutException)
        {
            TelegramProxyStatus.Text = error is UnauthorizedAccessException
                ? "Не удалось открыть папку прокси. Проверьте права доступа к папке данных x2zapret."
                : error.Message;
            LogError("TG WS Proxy — " + error.Message);
        }
        finally
        {
            telegramProxyOperation = null;
            CancelTelegramProxyButton.Visibility = Visibility.Collapsed;
            StartTelegramProxyButton.IsEnabled = true;
        }
    }

    private void CancelTelegramProxy_Click(object sender, RoutedEventArgs e) => telegramProxyOperation?.Cancel();
    private void OpenTelegramProxyFolder_Click(object sender, RoutedEventArgs e) => Open(TelegramProxy.CacheDirectory(paths.Root));
}
