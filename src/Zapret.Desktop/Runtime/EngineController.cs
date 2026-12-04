using System.Diagnostics;
using Microsoft.Win32;
using Zapret.Core;

namespace Zapret.Desktop.Runtime;

public sealed class EngineController(AppPaths paths, IReadOnlyList<Strategy> strategies, Action<string> log) : IEngineController, IDisposable
{
    private const string ServiceName = "zapret";
    private const string ServiceKey = @"SYSTEM\CurrentControlSet\Services\zapret";
    private const string Executable = "winws2.exe";
    private const string PreviousExecutable = "winws.exe";
    private Process? process;
    private ChildProcessJob? job;
    private string? currentStrategy;
    private readonly SemaphoreSlim operations = new(1, 1);
    public bool TestProcessRunning => process is { HasExited: false };
    public bool ServiceInstalled => WindowsService.State(ServiceName) != 0;
    public bool OwnsService
    {
        get
        {
            using var key = Registry.LocalMachine.OpenSubKey(ServiceKey);
            string? image = key?.GetValue("ImagePath") as string;
            return key?.GetValue("ZZapretOwner") as string == AppPaths.Owner &&
                (UsesExecutable(image, Executable) || UsesExecutable(image, PreviousExecutable));
        }
    }
    public bool ServiceNeedsMigration
    {
        get
        {
            using var key = Registry.LocalMachine.OpenSubKey(ServiceKey);
            return key?.GetValue("ZZapretOwner") as string == AppPaths.Owner &&
                UsesExecutable(key.GetValue("ImagePath") as string, PreviousExecutable);
        }
    }

    private bool UsesExecutable(string? image, string name) =>
        image?.StartsWith(StrategyCatalog.QuoteWindowsArgument(Path.Combine(paths.Bin, name)) + " ",
            StringComparison.OrdinalIgnoreCase) == true;

    internal int OwnedServiceState => OwnsService ? WindowsService.State(ServiceName) : 0;
    public bool IsRunning => process is { HasExited: false } || OwnedServiceState == 4;

    public Task<EngineSnapshot> CaptureAsync(CancellationToken cancellationToken)
    {
        cancellationToken.ThrowIfCancellationRequested();
        CheckForeign();
        using var key = Registry.LocalMachine.OpenSubKey(ServiceKey);
        bool service = OwnedServiceState == 4;
        return Task.FromResult(new EngineSnapshot(service ? key?.GetValue("ZZapretStrategy") as string : currentStrategy,
            IsRunning, service));
    }

    public async Task StartAsync(Strategy strategy, AppSettings settings, CancellationToken cancellationToken)
    {
        await operations.WaitAsync(cancellationToken);
        try
        {
            CheckForeign();
            if (IsRunning) throw new InvalidOperationException("Сначала отключите обход, затем включите выбранный профиль.");
            string lists = await PrepareAsync(settings, cancellationToken);
            if (OwnsService)
            {
                await ConfigureService(strategy, lists, settings, cancellationToken);
                await ScAsync(["start", ServiceName], cancellationToken);
                await WindowsService.WaitAsync(ServiceName, 4, cancellationToken);
            }
            else await StartProcess(strategy, lists, settings, cancellationToken);
            currentStrategy = strategy.Id;
            log($"Обход включён с профилем: {strategy.Name}.");
        }
        finally { operations.Release(); }
    }

    public async Task StartTestAsync(Strategy strategy, string listsDirectory, AppSettings settings, CancellationToken cancellationToken)
    {
        await operations.WaitAsync(cancellationToken);
        try
        {
            CheckForeign();
            await Task.Run(() => paths.ApplyFakes(settings), cancellationToken);
            await StartProcess(strategy, listsDirectory, settings, cancellationToken);
            currentStrategy = strategy.Id;
        }
        finally { operations.Release(); }
    }

    private async Task StartProcess(Strategy strategy, string lists, AppSettings settings, CancellationToken cancellationToken)
    {
        if (process is { HasExited: false }) throw new InvalidOperationException("Обход уже включён. Чтобы сменить профиль, сначала отключите его.");
        var info = new ProcessStartInfo(Path.Combine(paths.Bin, Executable))
        {
            WorkingDirectory = paths.Bin, UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, RedirectStandardError = true
        };
        foreach (string arg in StrategyCatalog.Expand(strategy, paths.Bin, lists, settings)) info.ArgumentList.Add(arg);
        job?.Dispose(); job = null;
        process?.Dispose();
        process = null;
        var child = new Process { StartInfo = info };
        child.OutputDataReceived += (_, e) => { if (!string.IsNullOrWhiteSpace(e.Data)) log(e.Data); };
        child.ErrorDataReceived += (_, e) => { if (!string.IsNullOrWhiteSpace(e.Data)) log(e.Data); };
        try
        {
            child.Start();
            process = child;
            job = new ChildProcessJob(child);
            child.BeginOutputReadLine(); child.BeginErrorReadLine();
            await Task.Delay(1200, cancellationToken);
            if (child.HasExited) throw new InvalidOperationException($"Модуль обхода неожиданно завершился. Код ошибки: {child.ExitCode}. Подробности в журнале.");
        }
        catch
        {
            job?.Dispose(); job = null;
            try
            {
                if (process != null && !child.HasExited)
                    try { child.Kill(entireProcessTree: true); } catch (InvalidOperationException) { }
            }
            finally
            {
                child.Dispose();
                process = null;
            }
            throw;
        }
    }

    public async Task StopAsync(CancellationToken cancellationToken)
    {
        await operations.WaitAsync(cancellationToken);
        try
        {
            if (process is { HasExited: false })
            {
                // The engine may exit on its own between the check and the kill.
                try { process.Kill(entireProcessTree: true); } catch (InvalidOperationException) { }
                await process.WaitForExitAsync(cancellationToken);
            }
            job?.Dispose(); job = null;
            process?.Dispose(); process = null;
            if (OwnsService && WindowsService.State(ServiceName) is not (0 or 1))
            {
                using var serviceProcess = TryGetServiceProcess();
                if (WindowsService.State(ServiceName) != 3) await ScAsync(["stop", ServiceName], cancellationToken);
                await WindowsService.WaitAsync(ServiceName, 1, cancellationToken);
                if (serviceProcess != null) await serviceProcess.WaitForExitAsync(cancellationToken);
            }
        }
        finally { operations.Release(); }
    }

    public async Task RestoreAsync(EngineSnapshot snapshot, AppSettings settings, CancellationToken cancellationToken)
    {
        if (!snapshot.WasRunning) return;
        var strategy = strategies.SingleOrDefault(x => x.Id == snapshot.StrategyId)
            ?? throw new InvalidOperationException("Не найден прежний профиль подключения. Сведения для восстановления сохранены; перезапустите программу и откройте «Диагностику».");
        // The service configuration is never changed during a test. Restore the same launch mode.
        if (snapshot.ServiceMode)
        {
            if (!OwnsService) throw new InvalidOperationException("Настройки фонового подключения изменились во время проверки. Автоматическое восстановление остановлено; проверьте «Диагностику».");
            await ConfigureService(strategy, await PrepareAsync(settings, cancellationToken), settings, cancellationToken);
            await ResumeConfiguredServiceAsync(cancellationToken);
            currentStrategy = strategy.Id;
        }
        else
        {
            await StartProcess(strategy, await PrepareAsync(settings, cancellationToken), settings, cancellationToken);
            currentStrategy = strategy.Id;
        }
        log("Предыдущее подключение восстановлено.");
    }

    internal async Task MigrateServiceAsync(AppSettings settings, bool resume, CancellationToken cancellationToken)
    {
        if (!OwnsService) return;
        CheckForeign();
        using var key = Registry.LocalMachine.OpenSubKey(ServiceKey);
        string? saved = key?.GetValue("ZZapretStrategy") as string;
        var strategy = strategies.FirstOrDefault(x => x.Id == saved) ?? strategies.First(x => x.Id == settings.StrategyId);
        await ConfigureService(strategy, await PrepareAsync(settings, cancellationToken), settings, cancellationToken);
        if (resume) await ResumeConfiguredServiceAsync(cancellationToken);
        currentStrategy = strategy.Id;
    }

    internal async Task SynchronizeComponentsAsync(AppSettings settings, bool resumeAfterInstall, CancellationToken token)
    {
        bool resume = resumeAfterInstall && OwnsService;
        bool migrate = ServiceNeedsMigration;
        bool update;
        try
        {
            update = await CheckFilesAsync(() => paths.EngineUpdateRequired, token);
            if ((update || migrate) && OwnsService && IsRunning)
            {
                resume = true;
                await StopAsync(token);
            }
            if (update)
                await CheckFilesAsync(() => { paths.SynchronizeEngine(); return true; }, token);
        }
        catch (Exception error) when (error is not AggregateException && resume && !IsRunning)
        {
            using var recovery = new CancellationTokenSource(TimeSpan.FromSeconds(30));
            await ResumeConfiguredServiceAsync(recovery.Token);
            throw;
        }
        if (migrate || resume) await MigrateServiceAsync(settings, resume && !IsRunning, token);
    }

    private static async Task<T> CheckFilesAsync<T>(Func<T> action, CancellationToken token)
    {
        for (int attempt = 0; ; attempt++)
        {
            try { return await Task.Run(action, token); }
            catch (EngineFileInUseException) when (attempt < 2)
            { await Task.Delay(150 * (attempt + 1), token); }
        }
    }

    internal async Task ResumeConfiguredServiceAsync(CancellationToken cancellationToken)
    {
        if (!OwnsService) throw new InvalidOperationException("Служба x2zapret недоступна.");
        await ScAsync(["start", ServiceName], cancellationToken);
        await WindowsService.WaitAsync(ServiceName, 4, cancellationToken);
    }

    public async Task InstallServiceAsync(Strategy strategy, AppSettings settings, CancellationToken cancellationToken)
    {
        CheckForeign();
        await StopAsync(cancellationToken);
        string lists = await PrepareAsync(settings, cancellationToken);
        if (!ServiceInstalled)
        {
            string command = ServiceCommand(strategy, lists, settings);
            await ScAsync(["create", ServiceName, "binPath=", command, "DisplayName=", "x2zapret", "start=", "auto"], cancellationToken);
            using var key = Registry.LocalMachine.OpenSubKey(ServiceKey, writable: true)!;
            key.SetValue("ZZapretOwner", AppPaths.Owner);
        }
        await ConfigureService(strategy, lists, settings, cancellationToken);
        await ScAsync(["description", ServiceName, "x2zapret desktop - network engine"], cancellationToken);
        await ScAsync(["start", ServiceName], cancellationToken);
        await WindowsService.WaitAsync(ServiceName, 4, cancellationToken);
        currentStrategy = strategy.Id;
        log("Фоновое подключение включено. Обход работает как служба Windows и может работать без открытого окна.");
    }

    public async Task RemoveServiceAsync(CancellationToken cancellationToken)
    {
        if (!OwnsService) throw new InvalidOperationException("Эта служба не принадлежит x2zapret, поэтому программа не может её отключить. Используйте программу, которая её установила.");
        await StopAsync(cancellationToken);
        await ScAsync(["delete", ServiceName], cancellationToken);
        await WindowsService.WaitAsync(ServiceName, 0, cancellationToken);
        log("Фоновое подключение отключено. Общий сетевой драйвер WinDivert оставлен: его могут использовать другие программы.");
    }

    private async Task ConfigureService(Strategy strategy, string lists, AppSettings settings, CancellationToken cancellationToken)
    {
        await ScAsync(["config", ServiceName, "binPath=", ServiceCommand(strategy, lists, settings), "start=", "auto"], cancellationToken);
        using var key = Registry.LocalMachine.OpenSubKey(ServiceKey, writable: true)!;
        key.SetValue("ZZapretStrategy", strategy.Id);
        key.SetValue("zapret-discord-youtube", strategy.Source);
    }

    // Copying fakes and lists touches several megabytes; keep it off the UI thread so the window stays responsive.
    private Task<string> PrepareAsync(AppSettings settings, CancellationToken cancellationToken) =>
        Task.Run(() => { paths.ApplyFakes(settings); return paths.PrepareLists(settings); }, cancellationToken);

    private string ServiceCommand(Strategy strategy, string lists, AppSettings settings) =>
        StrategyCatalog.QuoteWindowsArgument(Path.Combine(paths.Bin, Executable)) + " --chdir " +
        string.Join(' ', StrategyCatalog.Expand(strategy, paths.Bin, lists, settings).Select(StrategyCatalog.QuoteWindowsArgument));

    private void CheckForeign()
    {
        if (GetForeignEngineProblem() is { } problem) throw new InvalidOperationException(problem);
    }

    internal string? GetForeignEngineProblem()
    {
        if (ServiceInstalled && !OwnsService)
            return "На компьютере уже установлена служба другой версии zapret. Откройте прежнюю программу и отключите в ней фоновое подключение. Если использовали BAT-файлы, воспользуйтесь её меню service.bat. Затем повторите запуск x2zapret.";
        int ownedServiceId = OwnsService ? WindowsService.ProcessId(ServiceName) : 0;
        int ownedProcessId = process?.Id ?? 0;
        foreach (string name in new[] { "winws", "winws2" })
        {
            var instances = Process.GetProcessesByName(name);
            try
            {
                if (instances.Any(other => other.Id != ownedProcessId && other.Id != ownedServiceId))
                    return $"Другая программа уже запустила модуль обхода {name}.exe. Закройте её или отключите в ней обход, затем повторите запуск.";
            }
            finally { foreach (var instance in instances) instance.Dispose(); }
        }
        return null;
    }

    private static Process? TryGetServiceProcess()
    {
        int id = WindowsService.ProcessId(ServiceName);
        if (id == 0) return null;
        try
        {
            var value = Process.GetProcessById(id);
            _ = value.SafeHandle; // Capture this process before the service stops; never follow a reused PID.
            return value;
        }
        catch (ArgumentException) { return null; }
    }

    private static async Task ScAsync(string[] args, CancellationToken cancellationToken)
    {
        var result = await ProcessRunner.RunAsync(ProcessRunner.SystemTool("sc.exe"), args, TimeSpan.FromSeconds(25), cancellationToken);
        if (result.ExitCode != 0) throw new InvalidOperationException($"Ошибка службы ({result.ExitCode}): {result.Output} {result.Error}");
    }

    public void Dispose()
    {
        job?.Dispose();
        process?.Dispose();
        operations.Dispose();
    }
}
