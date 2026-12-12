using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using Microsoft.Win32;
using Zapret.Core;
using Zapret.Desktop.Runtime;
using Forms = System.Windows.Forms;
using Validation = Zapret.Core.Validation;

namespace Zapret.Desktop;

public sealed record RecoveryRecord(EngineSnapshot Snapshot, AppSettings Settings);
public sealed record ProbeRow(string Strategy, string Target, string Protocol, string Status, string Latency, string Detail);

public partial class MainWindow : Window
{
    internal WindowWorkArea WorkAreaBehavior { get; }
    private readonly PageTransitions pageTransitions;
    private FrameworkElement[] Pages => [HomePanel, TestsPanel, StrategiesPanel, DiagnosticsPanel, ToolsPanel, SettingsPanel, LogsPanel];
    internal void SelectPage(string page) => Navigate_Click(new Button { Tag = page }, new RoutedEventArgs());
    internal void ApplyMotionPreferences() { pageTransitions.Finish(); Motion.Refresh(this); UpdateStatePulse(); }
    private void MotionPreferencesChanged(object? sender, PropertyChangedEventArgs e)
    { if (e.PropertyName == nameof(SystemParameters.ClientAreaAnimation)) Dispatcher.BeginInvoke(() => ApplyMotionPreferences()); }
    private readonly AppPaths paths;
    private readonly bool preview;
    private readonly bool startupLaunch;
    private Task? initialization;
    private readonly ObservableCollection<ProbeRow> probeRows = [];
    private readonly object logLock = new();
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(2) };
    private readonly DispatcherTimer updateTimer = new() { Interval = TimeSpan.FromHours(6) };
    private readonly CancellationTokenSource lifetime = new();
    private readonly UpdateManager updates = new();
    private AppUpdate? availableUpdate;
    private bool checkingUpdate, downloadingUpdate;
    private IReadOnlyList<Strategy> strategies = [];
    private IReadOnlyList<ProbeTarget> targets = [];
    private AppSettings settings = new();
    private EngineController? engine;
    private EngineFileInUseException? pendingComponents;
    private Maintenance? maintenance;
    private Forms.NotifyIcon? tray;
    private CancellationTokenSource? operationCancellation;
    private TestSession? lastSession;
    private bool ready, busy, forceExit, exitRequested;
    private string? activeStrategy;
    private bool restoringStrategySelection;
    private int loadedUserList = -1;
    private readonly Dictionary<int, string> listDrafts = new();
    private static readonly string[] UserFiles = ["list-general-user.txt", "list-exclude-user.txt", "ipset-exclude-user.txt", "ipset-include-user.txt"];

    internal bool StartupSucceeded => ready && ErrorBanner.Visibility != Visibility.Visible;
    internal string StartupError => ErrorText.Text;
    internal bool EngineUpdatePending => pendingComponents != null;
    internal void ShowSettingsPreview()
    {
        Navigate_Click(new Button { Tag = "Settings" }, new RoutedEventArgs());
        if (preview) { StartupSwitch.IsChecked = true; StartupConnectSwitch.IsChecked = true; }
    }

    public MainWindow(bool preview = false, bool startupLaunch = false, ShutdownTimerController? shutdownTimer = null, IPcInformationSource? pcInformation = null, IDiskBenchmarkRunner? diskBenchmark = null, AppPaths? paths = null)
    {
        this.paths = paths ?? new AppPaths();
        this.preview = preview;
        this.startupLaunch = startupLaunch;
        InitializeComponent();
        SelectThemePicker(ThemeManager.Preference);
        WorkAreaBehavior = new WindowWorkArea(this);
        InitializeTools(shutdownTimer);
        InitializePcInformation(pcInformation);
        InitializeDiskTool(diskBenchmark);
        InitializeConnectionMonitor();
        InitializeExtendedTools();
        InitializeCleanup();
        pageTransitions = new PageTransitions(Pages, PageScroll, NavigationPanel, NavigationMarker);
        Loaded += (_, _) => pageTransitions.Open();
        StateChanged += (_, _) => { UpdateWindowChrome(); UpdateStatePulse(); };
        StatePulse.IsVisibleChanged += (_, _) => UpdateStatePulse();
        SystemParameters.StaticPropertyChanged += MotionPreferencesChanged;
        ThemeManager.Changed += ThemeChanged;
        Navigate_Click(new Button { Tag = "Home" }, new RoutedEventArgs());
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
            settings = ReadSettings();
            var bundleFakes = paths.AvailableFakes();
            var migrated = SettingsMigration.ForBundle(settings, strategies, bundleFakes);
            if (migrated != settings)
            {
                if (File.Exists(paths.Settings) && !File.Exists(paths.Settings + ".before-components-update"))
                    File.Copy(paths.Settings, paths.Settings + ".before-components-update");
                settings = migrated;
                AtomicFile.WriteJson(paths.Settings, settings);
                Log("Недоступные или некорректные параметры заменены. Прежние настройки сохранены в резервной копии.");
            }
            engine = new(paths, strategies, Log);
            await Task.Run(paths.InitializeData, lifetime.Token);
            try { await engine.SynchronizeComponentsAsync(settings, false, lifetime.Token); }
            catch (EngineFileInUseException error)
            {
                pendingComponents = error;
                Log(error.Message);
            }
            maintenance = new(paths);
            LoadSettings();
            CreateTray();
            ready = true;
            connectionWanted = engine.IsRunning;
            if (connectionWanted) activeStrategy = (await engine.CaptureAsync(lifetime.Token)).StrategyId;
            LoadUserList();
            Log("x2zapret " + UpdateManifest.CurrentVersion.ToString(3) + ". Подготовлено профилей: " + strategies.Count);
            if (pendingComponents == null && File.Exists(paths.Recovery))
            {
                await Execute(async token =>
                {
                    var record = AtomicFile.ReadJson<RecoveryRecord>(paths.Recovery)
                        ?? throw new InvalidDataException("Не удалось прочитать сведения о прерванной проверке. Сохраните журнал программы, чтобы разобраться в ошибке.");
                    await engine.StopAsync(token);
                    var recovered = SettingsMigration.ForBundle(record.Settings, strategies, bundleFakes);
                    var snapshot = startupLaunch && recovered.Startup == StartupMode.Tray
                        ? record.Snapshot with { WasRunning = false } : record.Snapshot;
                    if (snapshot.WasRunning && !strategies.Any(x => x.Id == snapshot.StrategyId))
                        snapshot = snapshot with { StrategyId = recovered.StrategyId };
                    await engine.RestoreAsync(snapshot, recovered, token);
                    settings = recovered; AtomicFile.WriteJson(paths.Settings, settings); LoadSettings();
                    activeStrategy = snapshot.StrategyId;
                    File.Delete(paths.Recovery);
                    Log("Восстановление после прерванной проверки завершено.");
                }, "Восстановление после прерванной проверки");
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
            ShowError(UserMessages.Error(error));
            StatusText.Text = "Не удалось запустить клиент. Откройте «Диагностику» и нажмите «Запустить диагностику».";
            SetBusy(true);
            CancelTestsButton.IsEnabled = false;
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
        if (File.Exists(paths.Recovery))
            throw new InvalidOperationException("Файлы движка готовы. Перезапустите x2zapret, чтобы восстановить подключение после прерванной проверки.");
    }

    private AppSettings ReadSettings()
    {
        try { return AtomicFile.ReadJson<AppSettings>(paths.Settings) ?? new(); }
        catch (JsonException)
        {
            // A damaged settings file must not lock the user out: keep a copy for diagnosis and start with defaults.
            string copy = paths.Settings + ".damaged-" + DateTime.Now.ToString("yyyyMMdd-HHmmss");
            try { File.Move(paths.Settings, copy, overwrite: true); } catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
            Log("Файл настроек повреждён. Используются стандартные настройки; прежний файл сохранён: " + copy);
            return new();
        }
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

    internal void NotifyStartupFailure()
    {
        if (tray == null) CreateTray();
        tray!.ShowBalloonTip(7000, "x2zapret", "Не удалось запустить клиент. Откройте x2zapret через значок рядом с часами, чтобы увидеть причину.", Forms.ToolTipIcon.Warning);
    }

    private Strategy Selected => HomeStrategyPicker.SelectedItem as Strategy
        ?? throw new InvalidOperationException("Выберите профиль.");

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
        { Navigate_Click(new Button { Tag = "Settings" }, new RoutedEventArgs()); ShowFromTray(); });
    }

    private void ShowFromTray() { ShowInTaskbar = true; WindowState = WindowState.Normal; Show(); Activate(); }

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

    private void HeroLayout_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (!e.WidthChanged) return;
        bool compact = e.NewSize.Width < 584;
        if (compact == (Grid.GetRow(HeroActions) == 1)) return;

        Grid.SetRow(HeroActions, compact ? 1 : 0);
        Grid.SetColumn(HeroActions, compact ? 0 : 1);
        HeroEmblem.Margin = compact ? new Thickness(0, 12, 0, 12) : new Thickness(0, 12, 250, 12);
        HeroEmblem.HorizontalAlignment = compact ? HorizontalAlignment.Center : HorizontalAlignment.Right;
        HeroActions.Width = compact ? double.NaN : 224;
        HeroActions.Margin = compact ? new Thickness(0, 18, 0, 0) : new Thickness(24, 0, 0, 0);
        Grid.SetColumnSpan(AutoCard, compact ? 3 : 1);
        Grid.SetColumnSpan(ServiceCard, compact ? 3 : 1);
        Grid.SetColumn(ServiceCard, compact ? 0 : 2);
        Grid.SetRow(ServiceCard, compact ? 1 : 0);
    }

    private void Navigate_Click(object sender, RoutedEventArgs e)
    {
        string page = (sender as Button)?.Tag as string ?? "Home";
        if (page == "Tools") _ = RefreshShutdownTimerAsync();
        var buttons = NavigationPanel.Children.OfType<Button>().Where(b => b.Tag is string).ToArray();
        var button = buttons.FirstOrDefault(b => (string)b.Tag == page) ?? buttons[0];
        page = (string)button.Tag;
        var panel = Pages[Array.IndexOf(buttons, button)];
        pageTransitions.Select(panel, button, () =>
        {
            (PageTitle.Text, PageSubtitle.Text) = page switch
            {
                "Tests" => ("Автоподбор", "Проверьте, какие профили подходят для вашей сети."),
                "Strategies" => ("Профили", "Выберите профиль для следующего запуска обхода."),
                "Diagnostics" => ("Диагностика", "Проверьте файлы обхода, службы Windows и доступ к сервисам."),
                "Settings" => ("Настройки", "Автозапуск, параметры обхода и обновления."),
                "Tools" => ("X2 Tools", "Сведения о ПК, тесты диска и сети, таймер."),
                "Logs" => ("Журнал", "События и ошибки клиента."),
                _ => ("Обзор", "Управляйте обходом и проверяйте доступ к сервисам.")
            };
        });
    }

    private async Task Execute(Func<CancellationToken, Task> action, string stage)
    {
        if (busy) return;
        InvalidateConnectionHealth();
        SetBusy(true);
        ErrorBanner.Visibility = Visibility.Collapsed;
        StatusText.Text = stage;
        operationCancellation = new CancellationTokenSource();
        try { await action(operationCancellation.Token); StatusText.Text = "Готово."; }
        catch (OperationCanceledException) { StatusText.Text = "Операция отменена."; Log("Операция отменена."); }
        catch (Exception error) { ShowError(UserMessages.Error(error)); Log("ОШИБКА: " + error.Message); StatusText.Text = "Действие завершилось с ошибкой. Подробности в сообщении выше."; }
        finally
        {
            operationCancellation.Dispose(); operationCancellation = null;
            SetBusy(false);
            RefreshState();
            if (exitRequested) { forceExit = true; Close(); }
        }
    }

    private void SetBusy(bool value)
    {
        busy = value;
        if (value) { graphCancellation?.Cancel(); graphHardware.Stop(); }
        foreach (Control control in new Control[] { ConnectButton, ServiceButton, HomeStrategyPicker, StartTestsButton, TestModePicker,
            OnlySelectedCheck, ChooseStrategyButton, StrategiesGrid, ClearCacheButton, SaveSettingsButton,
            SaveListButton, UserListPicker, UpdateIpSetButton, UpdateHostsButton, RemoveHostsButton, CheckUpdatesButton,
            TimestampsButton, IpSetPicker, GameFilterPicker, TcpPortsBox, UdpPortsBox, DiscordFakePicker, GameFakePicker, TrayCheck, StartupSwitch, SaveStartupButton, AutoUpdateSwitch, SaveAutoUpdateButton, HomeCheckButton, NetServicesButton })
            control.IsEnabled = !value;
        StartupConnectSwitch.IsEnabled = !value && StartupSwitch.IsChecked == true;
        CancelTestsButton.IsEnabled = value && TestsPanel.Visibility == Visibility.Visible;
        ApplyRecommendedButton.IsEnabled = !value && lastSession?.RecommendedStrategyId != null;
        InstallUpdateButton.IsEnabled = !value && availableUpdate != null;
        CancelUpdateButton.IsEnabled = value && downloadingUpdate;
        Motion.To(OperationProgress, RangeBase.ValueProperty, 0, 0);
        OperationProgress.Visibility = value ? Visibility.Visible : Visibility.Collapsed;
        OperationProgress.IsIndeterminate = value;
        if (!value) ProgressCounter.Text = "";
        UpdateDiskControls();
        UpdateExtendedControls();
        UpdateDiagnosticControls();
        SaveConnectionMonitorButton.IsEnabled = MonitorConnectionSwitch.IsEnabled = AutoReconnectSwitch.IsEnabled = !value;
    }

    private void RefreshState()
    {
        if (engine == null) return;
        bool running = engine.IsRunning;
        ConnectionTitle.Text = running ? "Обход включён" : "Обход отключён";
        StateDot.Fill = running ? (Brush)FindResource("AccentBrush") : (Brush)FindResource("SubtleBrush");
        ConnectionDetail.Text = running ? "Чтобы проверить доступ, нажмите «Проверить Discord и YouTube»." : "Выберите профиль вручную или воспользуйтесь автоподбором.";
        ConnectButton.Content = running ? "Отключить обход" : "Включить обход";
        ServiceButton.Content = engine.OwnsService ? "Отключить фоновое подключение" : "Включить фоновое подключение";
        ServiceText.Text = engine.OwnsService ? "Служба Windows настроена. Обход может работать после выхода из x2zapret." :
            engine.ServiceInstalled ? "Найдена служба другой версии zapret. Проверьте её в «Диагностике»." : "Включите фоновое подключение, чтобы обход работал после выхода из x2zapret.";
        ActiveStrategyText.Text = "Текущий профиль: " + (running ? strategies.FirstOrDefault(x => x.Id == activeStrategy)?.Name ?? "служба Windows" : "—");
        if (tray != null) tray.Text = running ? "x2zapret · обход включён" : "x2zapret · остановлен";
        RenderConnectionHealth(running);
        if (pendingComponents != null)
            ConnectionDetail.Text = "Файл движка занят. Проверим его снова перед запуском обхода.";
        SetHeaderStatus(running ? "ОБХОД ВКЛЮЧЁН" : "ОБХОД ОТКЛЮЧЁН", running);
    }

    private (string Text, bool Active) headerStatus = ("ПОДГОТОВКА", false);
    private void SetHeaderStatus(string text, bool active)
    {
        headerStatus = (text, active);
        HeaderStatusText.Text = text;
        HeaderStatusText.Foreground = (Brush)FindResource(active ? "AccentBrush" : "MutedBrush");
        HeaderStatusDot.Fill = (Brush)FindResource(active ? "AccentBrush" : "SubtleBrush");
        bypassActive = active;
        UpdateStatePulse();
    }

    private bool bypassActive;
    private Storyboard? statePulse;
    // A slow ring around the status dot while the bypass is running; it stops whenever it would not be seen.
    private void UpdateStatePulse()
    {
        bool animate = bypassActive && Motion.Enabled && StatePulse.IsVisible && WindowState != WindowState.Minimized;
        if (animate == (statePulse != null)) return;
        if (!animate)
        {
            statePulse!.Stop(StatePulse); statePulse.Remove(StatePulse); statePulse = null; StatePulse.Opacity = 0;
            return;
        }
        var pulse = new Storyboard { RepeatBehavior = RepeatBehavior.Forever, Duration = TimeSpan.FromSeconds(2.4) };
        Timeline.SetDesiredFrameRate(pulse, 30);
        var ease = new QuadraticEase { EasingMode = EasingMode.EaseOut };
        foreach (var (path, from, to) in new[] { ("Opacity", .45, 0.0),
            ("(UIElement.RenderTransform).(ScaleTransform.ScaleX)", 1.0, 2.6), ("(UIElement.RenderTransform).(ScaleTransform.ScaleY)", 1.0, 2.6) })
        {
            var animation = new DoubleAnimation(from, to, TimeSpan.FromSeconds(1.8)) { EasingFunction = ease };
            Storyboard.SetTarget(animation, StatePulse); Storyboard.SetTargetProperty(animation, new PropertyPath(path));
            pulse.Children.Add(animation);
        }
        pulse.Begin(StatePulse, true); statePulse = pulse;
    }

    // Brushes copied out of the palette in code are reapplied after a theme switch; XAML follows it on its own.
    private void ThemeChanged()
    {
        Motion.Refresh(this); pageTransitions.RefreshNavigation();
        if (engine == null) StateDot.Fill = (Brush)FindResource("SubtleBrush");
        SetHeaderStatus(headerStatus.Text, headerStatus.Active);
        RefreshState();
        foreach (var (name, verdict) in shownVerdicts.ToArray()) ShowVerdict(name, verdict);
        SensorPlot.InvalidateVisual();
    }

    private bool loadingTheme;
    private void ThemePicker_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (loadingTheme || ThemePicker.SelectedItem is not ComboBoxItem { Tag: string theme }) return;
        ThemeManager.Apply(theme);
        if (!ready || preview) return;
        try { var updated = settings with { Theme = theme }; AtomicFile.WriteJson(paths.Settings, updated); settings = updated; }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { ShowError(UserMessages.Error(error)); }
    }
    private void SelectThemePicker(string theme)
    {
        loadingTheme = true;
        ThemePicker.SelectedItem = ThemePicker.Items.OfType<ComboBoxItem>().FirstOrDefault(i => (string)i.Tag == ThemeManager.Normalize(theme));
        loadingTheme = false;
    }

    private void UpdateWindowChrome()
    {
        bool maximized = WindowState == WindowState.Maximized;
        MaximizeButton.Content = maximized ? "\uE923" : "\uE922";
        MaximizeButton.ToolTip = maximized ? "Восстановить" : "Развернуть";
        WindowFrame.BorderThickness = new Thickness(maximized ? 0 : 1);
    }

    private async void Connect_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || engine == null || busy) return;
        await Execute(async token =>
        {
            if (engine.IsRunning) { connectionWanted = false; await engine.StopAsync(token); Log("Обход отключён."); }
            else
            {
                await EnsureEngineReadyAsync(token);
                await engine.StartAsync(Selected, settings, token); activeStrategy = Selected.Id; connectionWanted = true;
            }
        }, "Переключение режима обхода…");
    }

    private async void Service_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || engine == null) return;
        await Execute(async token =>
        {
            if (engine.OwnsService) { connectionWanted = false; await engine.RemoveServiceAsync(token); }
            else
            {
                await EnsureEngineReadyAsync(token);
                await engine.InstallServiceAsync(Selected, settings, token); activeStrategy = Selected.Id; connectionWanted = true;
            }
        }, "Настройка фонового подключения…");
    }

    private void HomeStrategy_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (HomeStrategyPicker.SelectedItem is not Strategy selected) return;
        StrategyDescription.Text = selected.Description + " · " + selected.Source;
        if (!ready || busy || restoringStrategySelection || settings.StrategyId == selected.Id) return;
        try { CommitSettings(settings with { StrategyId = selected.Id }); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            restoringStrategySelection = true;
            try { HomeStrategyPicker.SelectedItem = strategies.FirstOrDefault(x => x.Id == settings.StrategyId); }
            finally { restoringStrategySelection = false; }
            ShowError(UserMessages.Error(error));
        }
    }

    private void CommitSettings(AppSettings updated)
    {
        AtomicFile.WriteJson(paths.Settings, updated);
        settings = updated;
    }

    private void ChooseStrategy_Click(object sender, RoutedEventArgs e)
    {
        if (StrategiesGrid.SelectedItem is Strategy selected)
        {
            HomeStrategyPicker.SelectedItem = selected;
            if (HomeStrategyPicker.SelectedItem is Strategy current && current.Id == selected.Id)
                StatusText.Text = "Выбран профиль: " + selected.Name;
        }
    }

    private async void StartTests_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || engine == null || maintenance == null) return;
        TestMode mode = TestModePicker.SelectedIndex switch { 1 => TestMode.Full, 2 => TestMode.Dpi, _ => TestMode.Quick };
        var chosen = OnlySelectedCheck.IsChecked == true ? new[] { Selected } : mode == TestMode.Quick
            ? new[] { Selected }.Concat(strategies.Where(x => new[] { "general", "general-alt", "general-alt2", "general-alt6", "general-fake-tls-auto" }.Contains(x.Id))).Concat(strategies).DistinctBy(x => x.Id).Take(5).ToArray()
            : strategies.ToArray();
        await Execute(async token =>
        {
            if (File.Exists(paths.Recovery)) throw new InvalidOperationException("Перезапустите x2zapret, чтобы восстановить подключение после прерванной проверки.");
            await EnsureEngineReadyAsync(token);
            var selectedTargets = mode == TestMode.Dpi ? await maintenance.LoadDpiTargetsAsync(token) : mode == TestMode.Quick
                ? targets.Where(x => new[] { "DiscordMain", "DiscordGateway", "DiscordCDN", "YouTubeWeb", "YouTubeImage", "GoogleMain" }.Contains(x.Id)).ToArray()
                : targets;
            string testDirectory = paths.PrepareLists(settings, dpi: mode == TestMode.Dpi, test: true);
            probeRows.Clear(); lastSession = null; ExportTestsButton.IsEnabled = false; AdviceBox.Visibility = Visibility.Collapsed;
            RecommendationTitle.Text = "Идёт проверка соединения";
            ConnectionTitle.Text = "Идёт автоподбор";
            ConnectionDetail.Text = "Временно переключаем профили обхода.";
            RecommendationDetail.Text = "По завершении прежнее подключение будет восстановлено.";
            OperationProgress.IsIndeterminate = false;
            var progress = new Progress<TestProgress>(p =>
            {
                StatusText.Text = p.Stage;
                OperationProgress.Maximum = Math.Max(1, p.Total);
                Motion.To(OperationProgress, RangeBase.ValueProperty, p.Completed);
                ProgressCounter.Text = p.Completed + " / " + p.Total;
                if (p.Result is { } result)
                {
                    probeRows.Add(new(p.Stage, result.TargetName, result.Protocol, StatusLabel(result.Status),
                        result.Milliseconds.ToString("F0"), result.Detail));
                }
            });
            try
            {
                var runner = new TestCoordinator(engine, new CurlProbe(paths.Root));
                lastSession = await runner.RunAsync(chosen, selectedTargets, mode, testDirectory, settings, progress,
                    snapshot => AtomicFile.WriteJson(paths.Recovery, new RecoveryRecord(snapshot, settings)),
                    () => File.Delete(paths.Recovery), token);
                string saved = Path.Combine(paths.Results, "test-" + DateTime.Now.ToString("yyyyMMdd-HHmmss-ffff") + ".json");
                AtomicFile.WriteJson(saved, lastSession);
                ExportTestsButton.IsEnabled = true;
                string? recommended = strategies.FirstOrDefault(x => x.Id == lastSession.RecommendedStrategyId)?.Name;
                RecommendationTitle.Text = lastSession.Cancelled ? "Проверка отменена" : recommended != null ? "Рекомендуем: " + recommended : "Подходящий профиль не найден";
                RecommendationDetail.Text = lastSession.Cancelled ? "Прежнее подключение восстановлено. Результаты завершённых проверок сохранены." :
                    recommended != null ? "Профиль прошёл основную и повторную проверку. Чтобы применить его, нажмите «Включить рекомендованный профиль»." :
                    "Ни один профиль не подтвердил доступ к нужным сервисам. Возможные действия указаны ниже.";
                if (!lastSession.Cancelled && recommended == null)
                {
                    AdviceText.Text = string.Join("\n", AutoselectAdvice.For(lastSession).Select((tip, i) => $"{i + 1}. {tip}"));
                    AdviceBox.Visibility = Visibility.Visible;
                }
                Log("Отчёт сохранён: " + saved);
            }
            finally
            {
                if (!File.Exists(paths.Recovery))
                    try { Directory.Delete(testDirectory, true); } catch (IOException) { }
            }
        }, "Подготовка автоподбора");
    }

    private static string StatusLabel(ProbeStatus status) => status switch
    { ProbeStatus.Passed => "Успешно", ProbeStatus.Failed => "Ошибка", ProbeStatus.Unsupported => "Недоступно", _ => "Не подтверждён" };

    private void CancelTests_Click(object sender, RoutedEventArgs e)
    { operationCancellation?.Cancel(); CancelTestsButton.IsEnabled = false; StatusText.Text = "Остановка и восстановление…"; }

    private async void ApplyRecommended_Click(object sender, RoutedEventArgs e)
    {
        if (lastSession?.RecommendedStrategyId is not string id || engine == null) return;
        var selected = strategies.Single(x => x.Id == id);
        await Execute(async token =>
        {
            await EnsureEngineReadyAsync(token);
            var snapshot = await engine.CaptureAsync(token);
            var updated = settings with { StrategyId = id };
            await ConnectionChange.ApplyAsync(engine, snapshot, selected, settings, updated, () => CommitSettings(updated), token);
            HomeStrategyPicker.SelectedItem = selected; activeStrategy = id;
            connectionWanted = true;
        }, "Применение профиля");
    }

    private void ExportTests_Click(object sender, RoutedEventArgs e)
    {
        if (lastSession == null) return;
        var dialog = new SaveFileDialog { Filter = "Файл для технического разбора (JSON)|*.json|Текстовый отчёт (*.txt)|*.txt", FilterIndex = 2, FileName = "x2zapret-tests-" + DateTime.Now.ToString("yyyyMMdd-HHmm") };
        if (dialog.ShowDialog(this) != true) return;
        try
        {
            if (dialog.FilterIndex == 1) AtomicFile.WriteJson(dialog.FileName, lastSession);
            else
            {
                var lines = new List<string> { "x2zapret — результаты сетевых проверок", lastSession.Started.ToString("O"), "Рекомендация: " + (lastSession.RecommendedStrategyId ?? "нет"), "" };
                foreach (var report in new[] { lastSession.Baseline }.Concat(lastSession.Reports).Concat(lastSession.Confirmation))
                {
                    lines.Add(report.Name + " | " + report.StartError);
                    lines.AddRange(report.Results.Select(x => $"  {x.TargetName} | {x.Protocol} | {x.Status} | HTTP {x.HttpCode} | {x.Milliseconds:F0} ms | {x.Detail}"));
                }
                AtomicFile.Write(dialog.FileName, string.Join(Environment.NewLine, lines));
            }
            StatusText.Text = "Отчёт сохранён.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }

    private void LoadSettings()
    {
        HomeStrategyPicker.SelectedItem = strategies.FirstOrDefault(x => x.Id == settings.StrategyId) ?? strategies[0];
        IpSetPicker.SelectedIndex = (int)settings.IpSet; GameFilterPicker.SelectedIndex = (int)settings.GameFilter;
        TcpPortsBox.Text = settings.TcpPorts; UdpPortsBox.Text = settings.UdpPorts; TrayCheck.IsChecked = settings.MinimizeToTray;
        StartupSwitch.IsChecked = settings.Startup != StartupMode.Disabled;
        StartupConnectSwitch.IsChecked = settings.Startup == StartupMode.TrayAndConnect;
        StartupConnectSwitch.IsEnabled = StartupSwitch.IsChecked == true;
        AutoUpdateSwitch.IsChecked = settings.AutoUpdate;
        advancedTools = settings.AdvancedTools; ApplyAdvancedTools();
        OverheatCheck.IsChecked = settings.OverheatAlert;
        SelectThemePicker(settings.Theme); ThemeManager.Apply(settings.Theme);
        var fakes = paths.AvailableFakes();
        DiscordFakePicker.ItemsSource = fakes; GameFakePicker.ItemsSource = fakes;
        DiscordFakePicker.SelectedItem = fakes.Contains(settings.DiscordFake) ? settings.DiscordFake : fakes.FirstOrDefault();
        GameFakePicker.SelectedItem = fakes.Contains(settings.GameFake) ? settings.GameFake : fakes.FirstOrDefault();
    }

    private void StartupSwitch_Changed(object sender, RoutedEventArgs e)
    {
        if (StartupConnectSwitch == null) return;
        if (StartupSwitch.IsChecked != true) StartupConnectSwitch.IsChecked = false;
        StartupConnectSwitch.IsEnabled = !busy && StartupSwitch.IsChecked == true;
    }

    private async void SaveStartup_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy) return;
        var mode = StartupSwitch.IsChecked != true ? StartupMode.Disabled :
            StartupConnectSwitch.IsChecked == true ? StartupMode.TrayAndConnect : StartupMode.Tray;
        await Execute(async token =>
        {
            var previous = settings;
            var manager = new StartupTaskManager();
            try
            {
                await manager.ApplyAsync(mode, token);
                var updated = settings with { Startup = mode };
                AtomicFile.WriteJson(paths.Settings, updated);
                settings = updated;
            }
            catch
            {
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(30));
                await manager.ApplyAsync(previous.Startup, timeout.Token);
                throw;
            }
            Log(mode switch
            {
                StartupMode.Tray => "При входе в Windows x2zapret будет запускаться рядом с часами.",
                StartupMode.TrayAndConnect => "При входе в Windows x2zapret будет запускаться и включать обход.",
                _ => "Автозапуск приложения отключён."
            });
        }, "Сохранение автозапуска");
    }

    private async void SaveSettings_Click(object sender, RoutedEventArgs e)
    {
        if (engine == null) return;
        await Execute(async token =>
        {
            var updated = settings with
            {
                IpSet = (IpSetMode)IpSetPicker.SelectedIndex, GameFilter = (GameFilterMode)GameFilterPicker.SelectedIndex,
                TcpPorts = Validation.Ports(TcpPortsBox.Text), UdpPorts = Validation.Ports(UdpPortsBox.Text),
                DiscordFake = DiscordFakePicker.SelectedItem as string ?? throw new InvalidOperationException("Выберите служебный пакет для Discord в дополнительных настройках."),
                GameFake = GameFakePicker.SelectedItem as string ?? throw new InvalidOperationException("Выберите служебный пакет для игр в дополнительных настройках."),
                MinimizeToTray = TrayCheck.IsChecked == true
            };
            var snapshot = await engine.CaptureAsync(token);
            if (snapshot.WasRunning)
            {
                await EnsureEngineReadyAsync(token);
                await ConnectionChange.ApplyAsync(engine, snapshot, ConnectionChange.RunningStrategy(snapshot, strategies),
                    settings, updated, () => CommitSettings(updated), token);
            }
            else CommitSettings(updated);
            Log("Настройки сохранены.");
        }, "Применение настроек");
    }

    private void UserList_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (!ready) return;
        try { LoadUserList(); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            UserListPicker.SelectedIndex = loadedUserList;
            ShowError(UserMessages.Error(error));
        }
    }
    private void LoadUserList()
    {
        int index = UserListPicker.SelectedIndex;
        if (index < 0 || index >= UserFiles.Length || index == loadedUserList) return;
        if (loadedUserList >= 0) listDrafts[loadedUserList] = UserListBox.Text;
        if (!listDrafts.TryGetValue(index, out var text))
        {
            string path = Path.Combine(paths.Lists, UserFiles[index]);
            text = File.Exists(path) ? File.ReadAllText(path) : "";
        }
        UserListBox.Text = text;
        loadedUserList = index;
    }
    private void SaveList_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || loadedUserList < 0 || loadedUserList != UserListPicker.SelectedIndex) return;
        try
        {
            string validated = Validation.UserList(UserListBox.Text, loadedUserList >= 2);
            AtomicFile.Write(Path.Combine(paths.Lists, UserFiles[loadedUserList]), validated);
            UserListBox.Text = validated;
            listDrafts.Remove(loadedUserList);
            StatusText.Text = "Список сохранён. Отключите и снова включите обход, чтобы применить изменения.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }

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
    private async void CheckUpdates_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy) return;
        if (checkingUpdate)
        {
            StatusText.Text = "Проверка обновлений уже выполняется.";
            return;
        }
        await Execute(token => CheckUpdatesCoreAsync(token, automatic: false), "Проверка обновлений");
    }

    private async Task CheckAutomaticUpdatesAsync()
    {
        if (!ready || busy || !settings.AutoUpdate || lifetime.IsCancellationRequested) return;
        try { await CheckUpdatesCoreAsync(lifetime.Token, automatic: true); }
        catch (OperationCanceledException) { }
        catch (Exception error) { Log("Не удалось автоматически проверить обновления: " + error.Message); }
    }

    private async Task CheckUpdatesCoreAsync(CancellationToken token, bool automatic)
    {
        if (checkingUpdate) return;
        checkingUpdate = true;
        if (!automatic) UpdateStatusText.Text = "Проверяем обновления на GitHub…";
        try
        {
            var update = await updates.CheckAsync(token);
            if (!CanShowResult()) return;
            bool newVersionFound = update != null && update.Version != availableUpdate?.Version;
            availableUpdate = update;
            UpdateStatusText.Text = update == null ? "У вас последняя доступная версия: " + UpdateManifest.CurrentVersion.ToString(3) + "." :
                $"Доступна версия {update.Version.ToString(3)} · {update.Size / 1048576.0:F1} МиБ.";
            InstallUpdateButton.IsEnabled = !busy && update != null;
            Log(UpdateStatusText.Text);
            if (automatic && newVersionFound && update != null)
                tray?.ShowBalloonTip(7000, "Обновление x2zapret", "Доступна версия " + update.Version.ToString(3) + ". Откройте настройки, чтобы установить её.", Forms.ToolTipIcon.Info);
        }
        catch (Exception error) when (error is not OperationCanceledException && CanShowResult())
        {
            UpdateStatusText.Text = availableUpdate is { } known
                ? $"Не удалось проверить обновления. Ранее найдена версия {known.Version.ToString(3)}."
                : "Не удалось проверить обновления на GitHub. Попробуйте ещё раз.";
            throw;
        }
        finally { checkingUpdate = false; }

        bool CanShowResult() => !lifetime.IsCancellationRequested && !downloadingUpdate && (!automatic || settings.AutoUpdate);
    }

    private void SaveAutoUpdate_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy) return;
        try
        {
            var updated = settings with { AutoUpdate = AutoUpdateSwitch.IsChecked == true };
            AtomicFile.WriteJson(paths.Settings, updated); settings = updated;
            if (settings.AutoUpdate) { updateTimer.Start(); _ = CheckAutomaticUpdatesAsync(); }
            else updateTimer.Stop();
            StatusText.Text = settings.AutoUpdate ? "Автоматическая проверка обновлений включена." : "Автоматическая проверка обновлений отключена.";
        }
        catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }

    private void CancelUpdate_Click(object sender, RoutedEventArgs e)
    {
        CancelUpdateButton.IsEnabled = false;
        UpdateStatusText.Text = "Отменяем загрузку…";
        operationCancellation?.Cancel();
    }

    internal void RenderUpdateProgress(DownloadProgress progress, double bytesPerSecond)
    {
        Motion.To(UpdateDownloadBar, RangeBase.ValueProperty, progress.Percentage, 220);
        Motion.To(OperationProgress, RangeBase.ValueProperty, progress.Percentage, 220);
        ProgressCounter.Text = $"{progress.Percent}%";
        UpdateDownloadAmount.Text = $"{progress.Percent}% · {progress.Received / 1048576d:0.0} из {progress.Total / 1048576d:0.0} МиБ";
        UpdateDownloadSpeed.Text = bytesPerSecond >= 1048576 ? $"{bytesPerSecond / 1048576:0.0} МиБ/с" :
            bytesPerSecond >= 1024 ? $"{bytesPerSecond / 1024:0.0} КиБ/с" : $"{bytesPerSecond:0} Б/с";
    }

    private async void InstallUpdate_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || availableUpdate is not { } update) return;
        if (MessageBox.Show(this, $"Скачать и установить x2zapret {update.Version.ToString(3)}? Во время установки x2zapret закроется, а обход временно остановится. Настройки и списки сохранятся.",
            "Обновление x2zapret", MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
        downloadingUpdate = true;
        try
        {
            await Execute(async token =>
            {
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
                timeout.CancelAfter(TimeSpan.FromMinutes(10));
                OperationProgress.IsIndeterminate = false; OperationProgress.Maximum = 100;
                Motion.To(UpdateDownloadBar, RangeBase.ValueProperty, 0, 0);
                UpdateDownloadPanel.Visibility = Visibility.Visible;
                UpdateStatusText.Text = "Подключаемся к GitHub…";
                var latest = new DownloadProgress(0, update.Size);
                RenderUpdateProgress(latest, 0);
                var transfer = Stopwatch.StartNew();
                var rate = new DownloadRate();
                var ticker = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
                ticker.Tick += (_, _) =>
                {
                    if (token.IsCancellationRequested) return;
                    RenderUpdateProgress(latest, rate.Sample(latest.Received, transfer.Elapsed));
                    if (latest.Received > 0) UpdateStatusText.Text = latest.Received == latest.Total ?
                        "Проверяем установщик…" : "Скачиваем установщик…";
                };
                var progress = new Progress<DownloadProgress>(p => latest = p);
                ticker.Start();
                try
                {
                    string installer = await Task.Run(() => updates.DownloadAsync(update, paths, progress, timeout.Token), timeout.Token);
                    token.ThrowIfCancellationRequested();
                    ticker.Stop();
                    RenderUpdateProgress(new(update.Size, update.Size), rate.Sample(update.Size, transfer.Elapsed));
                    CancelUpdateButton.IsEnabled = false;
                    UpdateStatusText.Text = "Установщик проверен. Открываем мастер установки…";
                    // The installer waits for this process and records the service state before stopping it.
                    var launch = new ProcessStartInfo(installer) { UseShellExecute = true };
                    launch.ArgumentList.Add("/UPDATEPID=" + Environment.ProcessId);
                    using var child = Process.Start(launch) ?? throw new InvalidOperationException("Не удалось запустить установщик.");
                    exitRequested = true; forceExit = true;
                }
                catch (OperationCanceledException) when (token.IsCancellationRequested)
                {
                    UpdateStatusText.Text = "Загрузка отменена.";
                    throw;
                }
                catch (OperationCanceledException)
                {
                    UpdateStatusText.Text = "Истекло время загрузки. Попробуйте ещё раз.";
                    throw new TimeoutException(UpdateStatusText.Text);
                }
                catch
                {
                    UpdateStatusText.Text = "Не удалось подготовить обновление. Подробности в сообщении об ошибке.";
                    throw;
                }
                finally
                {
                    ticker.Stop();
                    if (!exitRequested || token.IsCancellationRequested) UpdateDownloadPanel.Visibility = Visibility.Collapsed;
                }
            }, "Загрузка обновления");
        }
        finally { downloadingUpdate = false; CancelUpdateButton.IsEnabled = false; }
    }

    private void Minimize_Click(object sender, RoutedEventArgs e) => SystemCommands.MinimizeWindow(this);
    private void Maximize_Click(object sender, RoutedEventArgs e)
    { if (WindowState == WindowState.Maximized) SystemCommands.RestoreWindow(this); else SystemCommands.MaximizeWindow(this); }
    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    private void Log(string message)
    {
        string line = DateTime.Now.ToString("HH:mm:ss") + "  " + message;
        lock (logLock)
        {
            try { Directory.CreateDirectory(Path.GetDirectoryName(paths.Log)!); File.AppendAllText(paths.Log, line + Environment.NewLine); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
        }
        if (Dispatcher.HasShutdownStarted) return;
        Dispatcher.BeginInvoke(() =>
        {
            LogBox.AppendText(line + Environment.NewLine);
            if (LogBox.Text.Length > 200_000) LogBox.Text = LogBox.Text[^100_000..];
            LogBox.ScrollToEnd();
        });
    }
    private void ShowError(string text)
    {
        ErrorText.Text = text; ErrorBanner.Visibility = Visibility.Visible;
        Motion.To(ErrorBanner, UIElement.OpacityProperty, 1, 180, 0);
        Motion.To(Motion.Translation(ErrorBanner), TranslateTransform.YProperty, 0, 200, -5);
    }
    private async void CheckHome_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || preview) return;
        HomeCheckButton.IsEnabled = false; HomeCheckText.Text = "Проверяем…";
        try { await CheckConnectionAsync(manual: true); }
        finally { HomeCheckButton.IsEnabled = !busy; HomeCheckText.Text = "Проверить Discord и YouTube"; }
    }
    private async void CheckServices_Click(object sender, RoutedEventArgs e)
    {
        if (!ready || busy || preview) return;
        NetServicesButton.IsEnabled = false; NetServicesButton.Content = "Проверяем…";
        try { await CheckConnectionAsync(manual: true); }
        finally { NetServicesButton.IsEnabled = !busy; NetServicesButton.Content = "Проверить сейчас"; }
    }
    private void OpenNetworkTools_Click(object sender, RoutedEventArgs e) { SelectPage("Tools"); ShowExtendedTool("Network"); }
    private void DismissError_Click(object sender, RoutedEventArgs e) => ErrorBanner.Visibility = Visibility.Collapsed;
    private void ExportLog_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new SaveFileDialog { Filter = "Текстовый журнал|*.txt", FileName = "x2zapret-log.txt" };
        if (dialog.ShowDialog(this) == true)
            try { AtomicFile.Write(dialog.FileName, LogBox.Text); } catch (Exception error) { ShowError(UserMessages.Error(error)); }
    }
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
