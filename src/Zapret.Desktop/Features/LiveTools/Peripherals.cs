using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using Zapret.Core.LiveTools;

namespace Zapret.Desktop;

internal sealed partial class LivePage
{
    private Border TestSurface(string title)
    {
        var label = Label(title, 16); label.HorizontalAlignment = HorizontalAlignment.Center;
        label.VerticalAlignment = VerticalAlignment.Center; label.Margin = new Thickness(14);
        var field = Add(new Border { Child = label, Height = 155, Focusable = true, BorderThickness = new Thickness(2),
            CornerRadius = new CornerRadius(12), Margin = new Thickness(0, 0, 8, 16) });
        field.SetResourceReference(Border.BackgroundProperty, "RaisedBrush");
        field.SetResourceReference(Border.BorderBrushProperty, "LineStrongBrush");
        field.IsKeyboardFocusedChanged += (_, _) => field.SetResourceReference(Border.BorderBrushProperty,
            field.IsKeyboardFocused ? "FocusBrush" : "LineStrongBrush");
        System.Windows.Automation.AutomationProperties.SetName(field, title);
        field.MouseDown += (_, _) => field.Focus();
        return field;
    }

    private void KeyboardTest()
    {
        Note("Нажмите на поле и проверяйте сочетания клавиш. Реагирует только это поле. Введённый текст не сохраняется. Esc завершает тест. Системные сочетания может перехватывать Windows.");
        var field = TestSurface("Нажмите здесь для проверки");
        var label = (TextBlock)field.Child;
        var held = new HashSet<Key>(); var seen = new HashSet<Key>(); int peak = 0;
        var stats = Add(Label(""));
        void Render()
        {
            label.Text = held.Count > 0 ? string.Join("  +  ", held) :
                field.IsKeyboardFocused ? "Ожидаю нажатия" : "Нажмите здесь для проверки";
            stats.Text = $"Сейчас {held.Count}  ·  максимум одновременно {peak}  ·  разных клавиш {seen.Count}";
        }
        var reset = Button("Начать заново"); Bar(reset);
        field.GotKeyboardFocus += (_, _) => Render();
        field.LostKeyboardFocus += (_, _) => { held.Clear(); Render(); };
        field.PreviewKeyDown += (_, e) =>
        {
            Key key = e.Key == Key.System ? e.SystemKey : e.Key;
            if (key == Key.Escape) { reset.Focus(); e.Handled = true; return; }
            if (!e.IsRepeat) { held.Add(key); seen.Add(key); peak = Math.Max(peak, held.Count); Render(); }
            e.Handled = true;
        };
        field.PreviewKeyUp += (_, e) => { held.Remove(e.Key == Key.System ? e.SystemKey : e.Key); Render(); e.Handled = true; };
        reset.Click += (_, _) => { seen.Clear(); held.Clear(); peak = 0; field.Focus(); Render(); };
        leave += () => { held.Clear(); seen.Clear(); peak = 0; Render(); };
        Render();
    }

    private void MouseTest()
    {
        Note("Двигайте мышь в поле и нажимайте кнопки по одному разу. Очень быстрые повторные нажатия могут указывать на дребезг. Двойной щелчок сам по себе не означает поломку.");
        var field = TestSurface("Поле проверки мыши");
        var label = (TextBlock)field.Child;
        var clicks = Metric("Нажатия"); var pairs = Metric("Двойные"); var quick = Metric("Повторы < 50 мс");
        var rate = Add(Label("")); var buttons = Add(Label(""));
        Note("Считаются события движения, дошедшие до окна за последнюю секунду. Windows может объединять события, поэтому частота USB может быть выше.");
        var reset = Button("Сбросить"); Bar(reset);
        var ticks = new Queue<long>();
        var last = new Dictionary<MouseButton, long>();
        var counts = new Dictionary<MouseButton, int>();
        int total = 0, doubles = 0, rapid = 0;
        double wheel = 0;
        void Clear()
        {
            total = doubles = rapid = 0; wheel = 0; counts.Clear(); last.Clear(); ticks.Clear();
            clicks.Text = pairs.Text = quick.Text = "0"; buttons.Text = ""; label.Text = "Поле проверки мыши";
        }
        Clear(); reset.Click += (_, _) => Clear();
        var timer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(200) };
        timer.Tick += (_, _) =>
        {
            while (ticks.Count > 0 && Stopwatch.GetElapsedTime(ticks.Peek()).TotalSeconds >= 1) ticks.Dequeue();
            rate.Text = $"События движения  ·  {ticks.Count} Гц     Колесо  ·  {wheel:+0;-0;0} делений";
        };
        // Intercept only over this surface, before the page's smooth scroller consumes the wheel.
        Window? host = null;
        void Wheel(object sender, MouseWheelEventArgs e)
        {
            if (!field.IsMouseOver || !field.IsVisible) return;
            wheel += e.Delta / 120d;
            e.Handled = true;
        }
        field.MouseEnter += (_, _) =>
        {
            if (host != null) return;
            host = Window.GetWindow(this);
            if (host != null) host.PreviewMouseWheel += Wheel;
            timer.Start();
        };
        void Stop()
        {
            if (host != null) host.PreviewMouseWheel -= Wheel;
            host = null; timer.Stop(); ticks.Clear(); last.Clear();
            rate.Text = $"Колесо  ·  {wheel:+0.#;-0.#;0} делений";
        }
        field.MouseLeave += (_, _) => Stop(); leave += Stop;
        field.MouseMove += (_, _) => ticks.Enqueue(Stopwatch.GetTimestamp());
        field.MouseDown += (_, e) =>
        {
            long now = Stopwatch.GetTimestamp(); var key = e.ChangedButton;
            if (e.ClickCount == 2) doubles++;
            double? interval = last.TryGetValue(key, out var time) ? Stopwatch.GetElapsedTime(time, now).TotalMilliseconds : null;
            if (interval < 50) rapid++;
            last[key] = now; counts[key] = counts.GetValueOrDefault(key) + 1;
            clicks.Text = (++total).ToString(); pairs.Text = doubles.ToString(); quick.Text = rapid.ToString();
            string Name(MouseButton b) => b switch { MouseButton.Left => "Левая", MouseButton.Middle => "Средняя", MouseButton.Right => "Правая", _ => b.ToString() };
            label.Text = $"{Name(key)}  ·  интервал {V(interval, " мс")}";
            buttons.Text = string.Join("     ", counts.Select(c => $"{Name(c.Key)} {c.Value}")); e.Handled = true;
        };
    }

    private void ScreenTest()
    {
        Note("Переместите приложение на проверяемый монитор. Разверните однотонную заливку и осмотрите экран. Щелчок, пробел или стрелки меняют цвет. Esc или правая кнопка мыши закрывают тест.");
        var colors = new[] { Brushes.Black, Brushes.White, Brushes.Red, Brushes.Lime, Brushes.Blue, Brushes.Gray };
        var picker = Picker("Начальный цвет", "Чёрный", "Белый", "Красный", "Зелёный", "Синий", "Серый");
        var show = Button("На весь экран", true); Bar(show);
        Window? display = null;
        leave += () => display?.Close();
        show.Click += (_, _) =>
        {
            int index = picker.SelectedIndex;
            var screen = new Window { Owner = Window.GetWindow(this), WindowStyle = WindowStyle.None, ResizeMode = ResizeMode.NoResize,
                ShowInTaskbar = false, WindowStartupLocation = WindowStartupLocation.CenterOwner, Width = 400, Height = 240,
                Background = colors[index], Cursor = Cursors.None, Title = "X2 · Проверка монитора" };
            display = screen;
            void Next(int step) => screen.Background = colors[index = (index + step + colors.Length) % colors.Length];
            screen.KeyDown += (_, e) =>
            {
                if (e.IsRepeat) return;
                if (e.Key == Key.Escape) screen.Close();
                else if (e.Key is Key.Space or Key.Right) Next(1);
                else if (e.Key == Key.Left) Next(-1);
            };
            screen.MouseLeftButtonDown += (_, _) => Next(1);
            screen.MouseRightButtonDown += (_, _) => screen.Close();
            screen.Loaded += (_, _) => screen.WindowState = WindowState.Maximized;
            try { screen.ShowDialog(); }
            finally { display = null; }
        };
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct PadState
    {
        public uint Packet;
        public ushort Buttons;
        public byte Left, Right;
        public short LX, LY, RX, RY;
    }
    [DllImport("xinput1_4.dll")] private static extern uint XInputGetState(uint index, out PadState state);
    private void Gamepad()
    {
        Note("Подключите геймпад XInput. Для проверки дрейфа первые пять секунд не трогайте стики. После замера двигайте их и проверяйте кнопки.");
        var pad = Picker("Номер контроллера", "1", "2", "3", "4");
        Controls("Начать проверку");
        var left = Metric("Левый стик"); var right = Metric("Правый стик");
        var result = Add(Label("")); var axes = Add(Label("")); var keys = Add(Label(""));
        Note("Проценты показывают отклонение от центра до применения мёртвой зоны. Небольшое отклонение может быть нормальным. При случайном движении перезапустите тест.");
        string[] names = ["↑", "↓", "←", "→", "Start", "Back", "LS", "RS", "LB", "RB", "", "", "A", "B", "X", "Y"];
        run = async token =>
        {
            var clock = Stopwatch.StartNew(); double maxL = 0, maxR = 0;
            result.Text = "";
            while (true)
            {
                token.ThrowIfCancellationRequested();
                if (XInputGetState((uint)pad.SelectedIndex, out var p) != 0)
                {
                    status.Text = "Контроллер не найден. Проверьте подключение и номер.";
                    completion = "контроллер не найден";
                    left.Text = right.Text = "—"; axes.Text = keys.Text = result.Text = ""; return;
                }
                var l = PeripheralMetrics.Deviation(p.LX, p.LY);
                var r = PeripheralMetrics.Deviation(p.RX, p.RY);
                left.Text = V(l, "%"); right.Text = V(r, "%");
                if (clock.Elapsed.TotalSeconds < 5)
                {
                    maxL = Math.Max(maxL, l); maxR = Math.Max(maxR, r);
                    status.Text = $"Не трогайте стики ещё {Math.Ceiling(5 - clock.Elapsed.TotalSeconds)} с";
                }
                else
                {
                    status.Text = "Проверяйте кнопки, стики и курки.";
                    result.Text = $"Максимум в покое  ·  левый {maxL:0.0}%  ·  правый {maxR:0.0}%";
                }
                axes.Text = $"LX {p.LX}   LY {p.LY}     RX {p.RX}   RY {p.RY}\nLT {p.Left / 255d:P0}   RT {p.Right / 255d:P0}";
                keys.Text = "Кнопки  ·  " + string.Join("  ", names.Where((name, i) => name.Length > 0 && (p.Buttons & (1 << i)) != 0));
                await Task.Delay(50, token);
            }
        };
    }
}
