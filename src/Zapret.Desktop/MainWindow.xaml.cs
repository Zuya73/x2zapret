using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using Zapret.Client.Settings;
using Zapret.Core;
using Zapret.Desktop.Runtime;
using Forms = System.Windows.Forms;

namespace Zapret.Desktop;

public sealed record ProbeRow(string Strategy, string Target, string Protocol, string Status, string Latency, string Detail);

public partial class MainWindow : Window
{
    internal WindowWorkArea WorkAreaBehavior { get; }
    private readonly PageTransitions pageTransitions;
    private readonly Dictionary<string, (Button Button, FrameworkElement Panel)> pages;
    internal void ApplyMotionPreferences() { pageTransitions.Finish(); Motion.Refresh(this); UpdateStatePulse(); }
    private void MotionPreferencesChanged(object? sender, PropertyChangedEventArgs e)
    { if (e.PropertyName == nameof(SystemParameters.ClientAreaAnimation)) Dispatcher.BeginInvoke(() => ApplyMotionPreferences()); }
    private readonly AppPaths paths;
    private readonly bool preview;
    private readonly bool startupLaunch;
    private Task? initialization;
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(2) };
    private readonly CancellationTokenSource lifetime = new();
    private IReadOnlyList<Strategy> strategies = [];
    private IReadOnlyList<ProbeTarget> targets = [];
    private readonly SettingsSession preferences;
    private readonly RecoveryJournal journal;
    private UserListEditor lists;
    private AppSettings settings => preferences.Current;
    private EngineController? engine;
    private EngineFileInUseException? pendingComponents;
    private Maintenance? maintenance;
    private Forms.NotifyIcon? tray;
    private CancellationTokenSource? operationCancellation;
    private bool ready, busy, forceExit, exitRequested;
    private string? activeStrategy;
    private bool restoringStrategySelection;

    internal bool StartupSucceeded => ready && ErrorBanner.Visibility != Visibility.Visible;
    internal string StartupError => ErrorText.Text;
    internal bool EngineUpdatePending => pendingComponents != null;
    internal void ShowSettingsPreview()
    {
        SelectPage("Settings");
        if (preview) { StartupSwitch.IsChecked = true; StartupConnectSwitch.IsChecked = true; }
    }

    public MainWindow(bool preview = false, bool startupLaunch = false, ShutdownTimerController? shutdownTimer = null, IPcInformationSource? pcInformation = null, IDiskBenchmarkRunner? diskBenchmark = null, AppPaths? paths = null)
    {
        this.paths = paths ?? new AppPaths();
        sessionLog = new(preview ? null : this.paths.Log);
        preferences = new(this.paths.Settings);
        journal = new(this.paths.Recovery);
        lists = new(this.paths.Lists);
        this.preview = preview;
        this.startupLaunch = startupLaunch;
        workspace = new(preview || paths != null ? null : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "x2zapret", "workspace.json"));
        InitializeComponent();
        LogsPanel.IsVisibleChanged += (_, _) => { if (LogsPanel.IsVisible) RefreshLog(reset: true); };
        PreviewKeyDown += (sender, e) => { if (LogsPanel.IsVisible) LogShortcut(sender, e); };
        SelectThemePicker(ThemeManager.Preference);
        WorkAreaBehavior = new WindowWorkArea(this);
        InitializeTools(shutdownTimer);
        InitializePcInformation(pcInformation);
        InitializeDiskTool(diskBenchmark);
        InitializeConnectionMonitor();
        InitializeExtendedTools();
        InitializeCleanup();
        pages = NavigationPanel.Children.OfType<Button>().Where(b => b.Tag is string)
            .ToDictionary(b => (string)b.Tag, b => (b, (FrameworkElement)FindName(b.Tag + "Panel")
                ?? throw new InvalidOperationException($"Не найден раздел {b.Tag}.")));
        pageTransitions = new PageTransitions(pages.Values.Select(p => p.Panel).ToArray(), PageScroll, NavigationPanel, NavigationMarker);
        Loaded += (_, _) => pageTransitions.Open();
        StateChanged += (_, _) => { UpdateWindowChrome(); UpdateStatePulse(); };
        StatePulse.IsVisibleChanged += (_, _) => UpdateStatePulse();
        SystemParameters.StaticPropertyChanged += MotionPreferencesChanged;
        ThemeManager.Changed += ThemeChanged;
        InitializeWorkspace();
        SelectPage("Home");
        AppVersionText.Text = "Версия " + UpdateManifest.CurrentVersion.ToString(3);
        if (startupLaunch) ShowInTaskbar = false;
        ProbeGrid.ItemsSource = probeRows;
        Loaded += Window_Loaded;
        Closing += Window_Closing;
        Closed += (_, _) =>
        {
            SystemParameters.StaticPropertyChanged -= MotionPreferencesChanged; ThemeManager.Changed -= ThemeChanged; pageTransitions.Dispose();
            timer.Stop(); updateTimer.Stop(); lifetime.Cancel(); tray?.Dispose(); engine?.Dispose(); operationCancellation?.Dispose();
            if (startupLaunch) Application.Current.Shutdown();
        };
        timer.Tick += (_, _) => { if (!busy && ready) RefreshState(); };
        updateTimer.Tick += async (_, _) => await CheckAutomaticUpdatesAsync();
    }

    private async void Window_Loaded(object sender, RoutedEventArgs e) => await InitializeAsync();

    internal Task InitializeAsync() => initialization ??= InitializeCoreAsync();

    private async Task InitializeCoreAsync()
    {
        try
        {
            strategies = StrategyCatalog.Load(Path.Combine(paths.Catalogs, "strategies.json"));
            targets = AtomicFile.ReadJson<ProbeTarget[]>(Path.Combine(paths.Catalogs, "targets.json"))
                ?? throw new InvalidDataException("Не найден список серверов для проверки. Распакуйте весь архив x2zapret и откройте программу из этой папки.");
            HomeStrategyPicker.ItemsSource = strategies;
            FullTestModeItem.Content = $"Полный · профилей: {strategies.Count}";
            StrategiesGrid.ItemsSource = strategies;
            if (preview)
            {
                HomeStrategyPicker.SelectedIndex = 0;
                ConnectionTitle.Text = "Готов к работе";
                SetHeaderStatus("ГОТОВ К РАБОТЕ", false);
                StatusText.Text = $"Профилей: {strategies.Count} · встроенное автотестирование · Windows x64";
                StrategyDescription.Text = "Подберите профиль для своей сети и включайте обход одной кнопкой.";
                return;
            }
            var bundleFakes = paths.AvailableFakes();
            preferences.Load(strategies, bundleFakes, Log);
            engine = new(paths, strategies, Log);
            await Task.Run(paths.InitializeData, lifetime.Token);
            try { await engine.SynchronizeComponentsAsync(settings, false, lifetime.Token); }
            catch (EngineFileInUseException error)
            {
                pendingComponents = error;
                LogError(error.Message);
            }
            maintenance = new(paths);
            LoadSettings();
            CreateTray();
            ready = true;
            RefreshMaintenanceControls();
            connectionWanted = engine.IsRunning;
            if (connectionWanted) activeStrategy = (await engine.CaptureAsync(lifetime.Token)).StrategyId;
            LoadUserList();
            Log("x2zapret " + UpdateManifest.CurrentVersion.ToString(3) + ". Подготовлено профилей: " + strategies.Count);
            if (pendingComponents == null && journal.Pending)
            {
                await Execute(async token =>
                {
                    var snapshot = await journal.RestoreAsync(engine, preferences, strategies, bundleFakes,
                        startupLaunch, LogError, token);
                    if (snapshot == null) return;
                    LoadSettings();
                    activeStrategy = snapshot.StrategyId;
                    Log("Восстановление после прерванной проверки завершено.");
                }, "Восстановление после прерванной проверки", writesSettings: true);
            }
            if (paths.PreservedSeedLists.Count > 0)
                Log("Изменённые стандартные списки сохранены: " + string.Join(", ", paths.PreservedSeedLists) + ". Версии Flowseal находятся рядом с расширением .upstream.");
            RefreshState(); timer.Start();
            connectionWanted = engine.IsRunning;
            ConfigureConnectionMonitor();
            StatusText.Text = pendingComponents == null ? "Клиент готов к работе." :
                "Файл движка занят. При включении обхода программа проверит его снова.";
            if (settings.AutoUpdate) { updateTimer.Start(); _ = CheckAutomaticUpdatesAsync(); }
        }
        catch (Exception error)
        {
            ready = false;
            startupFailed = true;
            LogError("Запуск: " + error.Message);
            ShowError(UserMessages.Error(error));
            StatusText.Text = "Не удалось запустить клиент. Откройте «Диагностику» и нажмите «Запустить диагностику».";
            SetBusy(true);
            SetHeaderStatus("ОШИБКА ЗАПУСКА", false);
        }
        finally { UpdateDiagnosticControls(); }
    }

    internal async Task EnsureEngineReadyAsync(CancellationToken token)
    {
        if (engine == null) return;
        if (pendingComponents != null)
        {
            try { await engine.SynchronizeComponentsAsync(settings, false, token); }
            catch (EngineFileInUseException error)
            {
                pendingComponents = error;
                throw;
            }
            pendingComponents = null;
            if (!busy)
            {
                RefreshState();
                StatusText.Text = "Клиент готов к работе.";
            }
        }
        if (journal.Pending)
            throw new InvalidOperationException("Файлы движка готовы. Перезапустите x2zapret, чтобы восстановить подключение после прерванной проверки.");
    }

    internal async Task ConnectOnStartupAsync()
    {
        if (!StartupSucceeded || engine == null) return;
        await Execute(token => StartupPolicy.ConnectAsync(startupLaunch, settings.Startup, engine.IsRunning, async ct =>
        {
            await EnsureEngineReadyAsync(ct);
            await engine.StartAsync(Selected, settings, ct);
            activeStrategy = Selected.Id;
            connectionWanted = true;
        }, token), "Автоматическое подключение");
    }
}
