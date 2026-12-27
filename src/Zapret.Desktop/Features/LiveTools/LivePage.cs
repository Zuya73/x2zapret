using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using Zapret.Core.LiveTools;
using Zapret.Desktop.Runtime;

namespace Zapret.Desktop;

public partial class MainWindow
{
    private UIElement CreateLiveTools(string id) => new LivePage(id, SaveText, message => Log("X2 Tools · " + message));
}

internal sealed partial class LivePage : StackPanel
{
    private readonly Action<string, string> save;
    private readonly Action<string> notify;
    private readonly string toolName;
    private readonly TextBlock status;
    private readonly Button start, stop;
    private readonly List<Control> inputs = [];
    private CancellationTokenSource? active;
    private string? completion;
    private Func<CancellationToken, Task>? run;
    private Action? leave;

    internal LivePage(string id, Action<string, string> save, Action<string> notify)
    {
        this.save = save; this.notify = notify;
        toolName = Zapret.Client.Workspace.ToolCatalog.Get(id).Title;
        status = Label("", 13, "MutedBrush");
        start = Button("Начать", true); stop = Button("Остановить"); stop.IsEnabled = false;
        start.Click += async (_, _) => await Run();
        stop.Click += (_, _) => active?.Cancel();
        void Stop() { active?.Cancel(); leave?.Invoke(); }
        IsVisibleChanged += (_, _) => { if (!IsVisible) Stop(); };
        Unloaded += (_, _) => Stop();
        switch (id)
        {
            case "lag": case "session": case "stability": Monitoring(id); break;
            case "speed": Speed(); break;
            case "traffic": Traffic(); break;
            case "wifi": Wifi(); break;
            case "keyboard": KeyboardTest(); break;
            case "mouse": MouseTest(); break;
            case "gamepad": Gamepad(); break;
            case "screen": ScreenTest(); break;
            case "audio": AudioTest(); break;
            default: status.Text = "Инструмент недоступен."; break;
        }
        if (status.Parent == null) Children.Add(status);
    }

    private async Task Run()
    {
        if (active != null || run == null || !IsVisible) return;
        using var source = new CancellationTokenSource();
        active = source; start.IsEnabled = false; stop.IsEnabled = true;
        foreach (var input in inputs) input.IsEnabled = false;
        status.Text = "Подготовка…"; completion = null;
        try
        {
            await run(source.Token);
            if (source.IsCancellationRequested) status.Text = "Измерение остановлено.";
            notify(toolName + " · " + (source.IsCancellationRequested ? "измерение остановлено" : completion ?? "измерение завершено"));
        }
        catch (OperationCanceledException)
        {
            status.Text = source.IsCancellationRequested ? "Измерение остановлено." : "Истекло время ожидания.";
            notify(toolName + " · " + status.Text);
        }
        catch (Exception error) { status.Text = UserMessages.Error(error); notify(toolName + " · ошибка измерения"); }
        finally
        {
            start.IsEnabled = true; stop.IsEnabled = false; active = null;
            foreach (var input in inputs) input.IsEnabled = true;
        }
    }

    private T Add<T>(T item) where T : UIElement { Children.Add(item); return item; }
    private static TextBlock Label(string text, double size = 14, string brush = "TextBrush")
    {
        var label = new TextBlock { Text = text, FontSize = size, TextWrapping = TextWrapping.Wrap,
            Margin = new Thickness(0, 0, 0, 12), LineHeight = size * 1.5 };
        label.SetResourceReference(TextBlock.ForegroundProperty, brush);
        return label;
    }
    private void Note(string text) => Add(Label(text, 13, "MutedBrush"));
    private void Heading(string text) => Add(new TextBlock { Text = text, FontSize = 16, FontWeight = FontWeights.SemiBold,
        Margin = new Thickness(0, 9, 0, 10), TextWrapping = TextWrapping.Wrap });
    private static Button Button(string text, bool primary = false)
    {
        var b = new Button { Content = text, Margin = new Thickness(0, 0, 8, 8) };
        if (primary) b.SetResourceReference(StyleProperty, "Primary");
        return b;
    }
    private void Bar(params UIElement[] items)
    {
        var row = Add(new WrapPanel { Margin = new Thickness(0, 4, 0, 4) });
        foreach (var item in items) row.Children.Add(item);
    }
    private void Controls(string caption, params UIElement[] extra)
    {
        start.Content = caption;
        Bar([start, stop, ..extra]); Add(status);
    }
    private ComboBox Picker(string title, params string[] items)
    {
        Note(title);
        var picker = Add(new ComboBox { ItemsSource = items, SelectedIndex = 0, Margin = new Thickness(0, 0, 0, 12) });
        System.Windows.Automation.AutomationProperties.SetName(picker, title);
        inputs.Add(picker);
        return picker;
    }
    private TextBlock Metric(string title)
    {
        var panel = new StackPanel();
        panel.Children.Add(Label(title, 12, "MutedBrush"));
        var value = Label("—", 20); value.Margin = new Thickness(0);
        value.SetResourceReference(TextBlock.FontFamilyProperty, "MonoFont");
        panel.Children.Add(value);
        var tile = new Border { CornerRadius = new CornerRadius(10), Margin = new Thickness(0, 0, 8, 10),
            Padding = new Thickness(14, 10, 14, 10), Child = panel };
        tile.SetResourceReference(Border.BackgroundProperty, "RaisedBrush");
        if (Children.Count == 0 || Children[^1] is not UniformGrid grid)
            grid = Add(new UniformGrid { Rows = 1 });
        grid.Children.Add(tile);
        return value;
    }
    private static string V(double? value, string unit = "") => SessionMetrics.Value(value, unit);
    private static async Task WaitTick(System.Diagnostics.Stopwatch clock, TimeSpan since, CancellationToken token)
    {
        var delay = TimeSpan.FromSeconds(1) - (clock.Elapsed - since);
        if (delay > TimeSpan.Zero) await Task.Delay(delay, token);
    }
}

// Draw only visible samples. Missing probes are marked at the baseline and never joined by a line.
internal sealed class LivePlot : FrameworkElement
{
    private double?[] samples = [];
    public LivePlot()
    {
        Height = 128; Margin = new Thickness(0, 0, 8, 12);
        SetResourceReference(InkProperty, "TextBrush");
        SetResourceReference(SurfaceProperty, "ChartSurfaceBrush");
    }
    private static readonly DependencyProperty InkProperty = DependencyProperty.Register("Ink", typeof(Brush),
        typeof(LivePlot), new FrameworkPropertyMetadata(Brushes.White, FrameworkPropertyMetadataOptions.AffectsRender));
    private static readonly DependencyProperty SurfaceProperty = DependencyProperty.Register("Surface", typeof(Brush),
        typeof(LivePlot), new FrameworkPropertyMetadata(Brushes.Black, FrameworkPropertyMetadataOptions.AffectsRender));
    public void Set(IEnumerable<double?> values)
    {
        samples = values.TakeLast(360).ToArray(); InvalidateVisual();
    }
    protected override void OnRender(DrawingContext dc)
    {
        var ink = (Brush)GetValue(InkProperty);
        dc.DrawRoundedRectangle((Brush)GetValue(SurfaceProperty), null, new Rect(RenderSize), 10, 10);
        if (ActualWidth < 25 || samples.Length == 0) return;
        double w = ActualWidth - 24, h = ActualHeight - 22, top = Math.Max(1, samples.Max() ?? 1);
        Pen line = new(ink, 1.6);
        dc.PushOpacity(.14);
        for (int i = 0; i <= 4; i++) dc.DrawLine(new Pen(ink, 1), new(12, 10 + h * i / 4), new(w + 12, 10 + h * i / 4));
        dc.Pop();
        Point? last = null;
        for (int i = 0; i < samples.Length; i++)
        {
            double x = 12 + w * i / Math.Max(1, samples.Length - 1);
            if (samples[i] is not double n) { dc.DrawLine(line, new(x, h + 5), new(x, h + 13)); last = null; continue; }
            Point next = new(x, 10 + h * (1 - n / top));
            if (last is Point p) dc.DrawLine(line, p, next);
            else dc.DrawEllipse(ink, null, next, 2, 2);
            last = next;
        }
        if (last is Point end) dc.DrawEllipse(ink, null, end, 3, 3);
    }
}
