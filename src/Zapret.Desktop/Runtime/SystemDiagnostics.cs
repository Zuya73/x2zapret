using System.ComponentModel;
using System.Diagnostics;
using System.Security;
using Microsoft.Win32;
using Zapret.Core;

namespace Zapret.Desktop.Runtime;

internal static class SystemDiagnostics
{
    internal static IReadOnlyList<DiagnosticCheck> Collect(AppPaths paths, EngineController engine, string? profile,
        bool startupFailed, CancellationToken token)
    {
        var checks = new List<DiagnosticCheck>();
        Add("Файлы движка", () =>
        {
            try
            {
                return paths.EngineUpdateRequired
                    ? new("Файлы движка", DiagnosticStatus.Warning, "Установленные файлы отличаются от комплекта приложения.",
                        "Перезапустите x2zapret, чтобы обновить комплект.")
                    : new("Файлы движка", DiagnosticStatus.Passed, "Контрольные суммы файлов совпадают.");
            }
            catch (EngineFileInUseException)
            {
                return new("Файлы движка", DiagnosticStatus.Error, "Один из файлов движка занят, поэтому проверка отложена.",
                    "Закройте программы, использующие WinDivert, или перезагрузите Windows.");
            }
            catch (Exception error) when (error is FileNotFoundException or DirectoryNotFoundException or InvalidDataException)
            {
                return new("Файлы движка", DiagnosticStatus.Error, "Файлы комплекта отсутствуют или не прошли проверку целостности.",
                    "Запустите установщик x2zapret повторно или заново распакуйте полный архив.");
            }
        });
        Add("Движок x2zapret", () => engine.IsRunning
            ? new("Движок x2zapret", DiagnosticStatus.Passed,
                profile == null ? "Движок работает." : $"Движок работает. Активный профиль — {profile}.")
            : new("Движок x2zapret", DiagnosticStatus.Information, "Движок сейчас остановлен."));
        Add("Сторонний zapret", () => engine.GetForeignEngineProblem() is { } conflict
            ? new("Сторонний zapret", DiagnosticStatus.Error, conflict)
            : new("Сторонний zapret", DiagnosticStatus.Passed, "Посторонних процессов или службы zapret не обнаружено."));
        Add("Фоновое подключение", () => new("Фоновое подключение", DiagnosticStatus.Information, engine.OwnedServiceState switch
        {
            0 => "Служба x2zapret не установлена.",
            1 => "Служба x2zapret остановлена.",
            4 => "Служба x2zapret работает.",
            7 => "Служба x2zapret приостановлена.",
            _ => "Служба x2zapret меняет состояние."
        }));
        Add("Служба Windows BFE", () => WindowsService.State("BFE") == 4
            ? new("Служба Windows BFE", DiagnosticStatus.Passed, "Базовая служба фильтрации работает.")
            : new("Служба Windows BFE", DiagnosticStatus.Error, "Базовая служба фильтрации не работает.",
                "Откройте «Службы Windows» и проверьте состояние Base Filtering Engine."));
        Add("Драйвер WinDivert", () =>
        {
            bool running = WindowsService.State("WinDivert") == 4;
            return new("Драйвер WinDivert", running ? DiagnosticStatus.Passed : DiagnosticStatus.Information,
                running ? "Драйвер загружен Windows." : "Драйвер сейчас не загружен. Он нужен при включении обхода.");
        });
        Add("curl", () => File.Exists(ProcessRunner.SystemTool("curl.exe"))
            ? new("curl", DiagnosticStatus.Passed, "Системный curl доступен для автоподбора.")
            : new("curl", DiagnosticStatus.Warning, "Системный curl не найден. Автоподбор профиля может не запуститься."));
        Add("Системный прокси", () =>
        {
            using var internet = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
            bool manual = internet?.GetValue("ProxyEnable") is 1;
            bool script = internet?.GetValue("AutoConfigURL") is string { Length: > 0 };
            return manual || script
                ? new("Системный прокси", DiagnosticStatus.Warning, "В Windows настроен прокси или сценарий его настройки.",
                    "Сравните результаты с браузером. Диагностика подключается напрямую.")
                : new("Системный прокси", DiagnosticStatus.Information, "Ручной прокси и сценарий настройки не заданы.");
        });
        foreach (var (service, label) in new[] { ("AdguardSvc", "AdGuard"), ("GoodbyeDPI", "GoodbyeDPI"),
            ("discordfix_zapret", "discordfix_zapret"), ("winws1", "winws1"), ("winws2", "winws2"),
            ("TracSrvWrapper", "Check Point VPN"), ("HappService", "Happ"), ("EPWD", "Killer Network"),
            ("Killer Network Service", "Killer Network"), ("SmartByte Network Service", "SmartByte") })
        {
            token.ThrowIfCancellationRequested();
            if (checks.Any(check => check.Name == label)) continue;
            try
            {
                if (WindowsService.State(service) == 4)
                    checks.Add(new(label, DiagnosticStatus.Warning, "Работает служба другой сетевой программы.",
                        "При проблемах сравните подключение после её временного отключения."));
            }
            catch (Win32Exception)
            {
                checks.Add(new(label, DiagnosticStatus.Unavailable, "Windows не предоставила состояние службы."));
            }
        }
        if (!checks.Any(check => check.Name == "AdGuard"))
        {
            var instances = Process.GetProcessesByName("AdguardSvc");
            foreach (var instance in instances) instance.Dispose();
            if (instances.Length > 0)
                checks.Add(new("AdGuard", DiagnosticStatus.Warning, "Работает отдельный процесс AdGuard.",
                    "При проблемах сравните подключение после его временного отключения."));
        }
        if (startupFailed)
            checks.Add(new("Запуск x2zapret", DiagnosticStatus.Error, "Клиент не завершил подготовку к работе.",
                "Скопируйте отчёт и при необходимости приложите сообщение об ошибке запуска."));
        checks.Add(new("Windows", DiagnosticStatus.Information,
            $"Версия {Environment.OSVersion.Version} · {(Environment.Is64BitProcess ? "x64" : "x86")}"));
        return checks;

        void Add(string name, Func<DiagnosticCheck> check)
        {
            token.ThrowIfCancellationRequested();
            try { checks.Add(check()); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or Win32Exception or SecurityException or InvalidOperationException)
            { checks.Add(new(name, DiagnosticStatus.Unavailable, "Windows или приложение не предоставили данные для проверки.")); }
        }
    }
}
