using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace Zapret.Desktop.Runtime;

public enum MotionKind { None, Button, Card, Switch }

public static class Motion
{
    internal static bool? EnabledOverride { get; set; }
    internal static bool Enabled => EnabledOverride ?? SystemParameters.ClientAreaAnimation;
    private sealed record Transition(AnimationClock Clock, object Destination, Action? Completed);
    private static readonly ConditionalWeakTable<DependencyObject, Dictionary<DependencyProperty, Transition>> Clocks = new();
    private static readonly ConditionalWeakTable<FrameworkElement, Feedback> Feedbacks = new();
    public static readonly DependencyProperty AllowSweepProperty = DependencyProperty.RegisterAttached("AllowSweep", typeof(bool), typeof(Motion), new PropertyMetadata(true));
    public static bool GetAllowSweep(DependencyObject target) => (bool)target.GetValue(AllowSweepProperty);
    public static void SetAllowSweep(DependencyObject target, bool value) => target.SetValue(AllowSweepProperty, value);
    public static readonly DependencyProperty KindProperty = DependencyProperty.RegisterAttached("Kind", typeof(MotionKind), typeof(Motion), new PropertyMetadata(MotionKind.None, KindChanged));
    public static MotionKind GetKind(DependencyObject target) => (MotionKind)target.GetValue(KindProperty);
    public static void SetKind(DependencyObject target, MotionKind value) => target.SetValue(KindProperty, value);
    public static readonly DependencyProperty SelectedProperty = DependencyProperty.RegisterAttached("Selected", typeof(bool), typeof(Motion), new PropertyMetadata(false, SelectedChanged));
    public static bool GetSelected(DependencyObject target) => (bool)target.GetValue(SelectedProperty);
    public static void SetSelected(DependencyObject target, bool value) => target.SetValue(SelectedProperty, value);

    internal static void To(DependencyObject target, DependencyProperty property, double value,
        int milliseconds = 160, double? from = null, Action? completed = null)
    {
        if (from == null && completed == null && milliseconds > 0 && Enabled && HeadingTo(target, property, value)) return;
        double start = from ?? (double)target.GetValue(property);
        if (start == value || !Enabled || milliseconds <= 0)
        {
            Stop(target, property);
            target.SetValue(property, value);
            completed?.Invoke();
            return;
        }
        Run(target, property, value, new DoubleAnimation(start, value, TimeSpan.FromMilliseconds(milliseconds))
        { EasingFunction = Ease }, completed);
    }

    // One shared, frozen curve: a quick start with a long soft landing reads as smooth without feeling slow.
    private static readonly IEasingFunction Ease = CreateEase();
    private static IEasingFunction CreateEase() { var ease = new CubicEase { EasingMode = EasingMode.EaseOut }; ease.Freeze(); return ease; }

    private static void ColorTo(SolidColorBrush brush, Color value, int milliseconds)
    {
        if (milliseconds > 0 && Enabled && HeadingTo(brush, SolidColorBrush.ColorProperty, value)) return;
        if (brush.Color == value || !Enabled || milliseconds <= 0)
        {
            Stop(brush, SolidColorBrush.ColorProperty);
            brush.Color = value;
            return;
        }
        Run(brush, SolidColorBrush.ColorProperty, value, new ColorAnimation(brush.Color, value, TimeSpan.FromMilliseconds(milliseconds))
        { EasingFunction = Ease });
    }

    // Hover, focus and selection can change within one frame. Keep unrelated transitions on their original timeline.
    // A scheduled clock can be pending before WPF reports an animated value on the first frame.
    internal static bool IsActive(DependencyObject target, DependencyProperty property) =>
        Clocks.TryGetValue(target, out var clocks) && clocks.ContainsKey(property);

    private static bool HeadingTo(DependencyObject target, DependencyProperty property, object value) =>
        Clocks.TryGetValue(target, out var clocks) && clocks.TryGetValue(property, out var active) &&
        Equals(active.Destination, value);

    private static void Run(DependencyObject target, DependencyProperty property, object value, AnimationTimeline animation, Action? completed = null)
    {
        var clock = animation.CreateClock();
        var clocks = Clocks.GetOrCreateValue(target);
        var transition = new Transition(clock, value, completed);
        clocks[property] = transition;
        clock.Completed += (_, _) => Complete(target, property, transition);
        // The new animation already starts at the sampled value. Removing the old clock first
        // would briefly expose the base value and queue an extra scroll command.
        ((IAnimatable)target).ApplyAnimationClock(property, clock, HandoffBehavior.SnapshotAndReplace);
    }

    private static void Complete(DependencyObject target, DependencyProperty property, Transition transition)
    {
        if (!Clocks.TryGetValue(target, out var clocks) || !clocks.TryGetValue(property, out var active) ||
            active.Clock != transition.Clock) return;
        clocks.Remove(property);
        target.SetValue(property, transition.Destination);
        ((IAnimatable)target).ApplyAnimationClock(property, null);
        transition.Completed?.Invoke();
    }

    private static void Finish(DependencyObject target)
    {
        if (!Clocks.TryGetValue(target, out var clocks) || clocks.Count == 0) return;
        foreach (var (property, transition) in clocks.ToArray()) Complete(target, property, transition);
    }

    internal static void Stop(DependencyObject target, DependencyProperty property)
    {
        // Preserve the current visual value when a newer interaction replaces a transition.
        if (!Clocks.TryGetValue(target, out var clocks) || !clocks.Remove(property)) return;
        target.SetValue(property, target.GetValue(property));
        ((IAnimatable)target).ApplyAnimationClock(property, null);
    }

    internal static TranslateTransform Translation(FrameworkElement element)
    {
        if (element.RenderTransform is TranslateTransform translate)
        { if (translate.IsFrozen) { translate = translate.Clone(); element.RenderTransform = translate; } return translate; }
        var result = new TranslateTransform(); element.RenderTransform = result; return result;
    }

    internal static IEnumerable<FrameworkElement> Descendants(DependencyObject root)
    {
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(root); i++)
        {
            var child = VisualTreeHelper.GetChild(root, i);
            if (child is FrameworkElement element) yield return element;
            foreach (var descendant in Descendants(child)) yield return descendant;
        }
    }

    internal static void Refresh(DependencyObject root)
    {
        bool reduced = !Enabled;
        foreach (var element in Descendants(root))
        {
            if (reduced)
            {
                if (element is ScrollViewer viewer && SmoothScroll.GetEnabled(viewer)) SmoothScroll.Stop(viewer);
                Finish(element);
                if (element.RenderTransform is TranslateTransform translation) Finish(translation);
            }
            if (Feedbacks.TryGetValue(element, out var feedback)) { feedback.Retheme(); feedback.Update(true); }
        }
    }

    private static Color ResourceColor(FrameworkElement element, string key, Color fallback) =>
        element.TryFindResource(key) is SolidColorBrush brush ? brush.Color : fallback;
    private static Color Mix(Color from, Color to, double amount) => Color.FromRgb(
        (byte)Math.Round(from.R + (to.R - from.R) * amount), (byte)Math.Round(from.G + (to.G - from.G) * amount), (byte)Math.Round(from.B + (to.B - from.B) * amount));

    private static void SelectedChanged(DependencyObject target, DependencyPropertyChangedEventArgs e)
    { if (target is FrameworkElement element && Feedbacks.TryGetValue(element, out var feedback)) feedback.Update(); }
    private static void KindChanged(DependencyObject target, DependencyPropertyChangedEventArgs e)
    {
        if (target is not FrameworkElement element) return;
        element.Loaded -= Loaded; element.Unloaded -= Unloaded;
        Unloaded(element, new RoutedEventArgs());
        if ((MotionKind)e.NewValue == MotionKind.None) return;
        element.Loaded += Loaded; element.Unloaded += Unloaded;
        if (element.IsLoaded) Loaded(element, new RoutedEventArgs());
    }
    private static void Loaded(object sender, RoutedEventArgs e)
    {
        var element = (FrameworkElement)sender;
        if (!Feedbacks.TryGetValue(element, out _)) Feedbacks.Add(element, new Feedback(element));
    }
    private static void Unloaded(object sender, RoutedEventArgs e)
    {
        var element = (FrameworkElement)sender;
        if (Feedbacks.TryGetValue(element, out var feedback)) { feedback.Dispose(); Feedbacks.Remove(element); }
    }

    private sealed class Feedback : IDisposable
    {
        private readonly FrameworkElement element;
        private readonly DependencyPropertyDescriptor? pressed;
        private readonly SolidColorBrush? cardBrush;
        private SolidColorBrush? thumbBrush;
        private readonly string cardOutline = "LineBrush";
        private Color cardIdle, cardHover;
        internal Feedback(FrameworkElement element)
        {
            this.element = element;
            if (element is Control control) control.ApplyTemplate();
            if (element is Border card)
            {
                // Each card keeps its own outline token at rest and moves it slightly towards the text colour under the pointer.
                if (ReferenceEquals(card.BorderBrush, card.TryFindResource("LineStrongBrush"))) cardOutline = "LineStrongBrush";
                cardBrush = new SolidColorBrush(); card.BorderBrush = cardBrush;
                Retheme();
            }
            if (element is Button button)
            {
                pressed = DependencyPropertyDescriptor.FromProperty(ButtonBase.IsPressedProperty, typeof(Button));
                pressed?.AddValueChanged(button, Changed);
            }
            element.MouseEnter += MouseChanged; element.MouseLeave += MouseChanged;
            element.GotKeyboardFocus += FocusChanged; element.LostKeyboardFocus += FocusChanged;
            element.IsEnabledChanged += EnabledChanged;
            if (element is CheckBox toggle) { toggle.Checked += CheckedChanged; toggle.Unchecked += CheckedChanged; }
            Update(true);
        }
        internal void Retheme()
        {
            if (cardBrush == null) return;
            cardIdle = ResourceColor(element, cardOutline, Color.FromRgb(30, 30, 30));
            cardHover = Mix(cardIdle, ResourceColor(element, "TextBrush", Colors.White), .14);
        }
        private void Changed(object? sender, EventArgs e) => Update();
        private void MouseChanged(object sender, MouseEventArgs e) => Update();
        private void FocusChanged(object sender, KeyboardFocusChangedEventArgs e) => Update();
        private void EnabledChanged(object sender, DependencyPropertyChangedEventArgs e) => Update();
        private void CheckedChanged(object sender, RoutedEventArgs e) => Update();

        internal void Update(bool immediate = false)
        {
            int duration = immediate ? 0 : 160;
            if (cardBrush != null)
            { ColorTo(cardBrush, element.IsMouseOver ? cardHover : cardIdle, duration); return; }
            if (element is not Control control) return;
            object? Part(string name) => control.Template.FindName(name, control);
            if (element is Button button)
            {
                void Surface(string name, bool visible, int milliseconds)
                {
                    if (Part(name) is UIElement part)
                        To(part, UIElement.OpacityProperty, visible ? 1 : 0, immediate ? 0 : milliseconds);
                }
                Surface("HoverSurface", button.IsEnabled && button.IsMouseOver, 125);
                Surface("PressSurface", button.IsPressed, button.IsPressed ? 60 : 115);
                Surface("FocusSurface", button.IsKeyboardFocused, 90);
                Surface("SelectionSurface", GetSelected(button), 150);
                if (Part("Chrome") is FrameworkElement chrome)
                {
                    To(chrome, UIElement.OpacityProperty, button.IsEnabled ? 1 : .4, duration);
                }
            }
            else if (element is CheckBox toggle)
            {
                bool on = toggle.IsChecked == true;
                if (Part("CheckedTrack") is UIElement track) To(track, UIElement.OpacityProperty, on ? 1 : 0, duration);
                if (Part("Thumb") is System.Windows.Shapes.Ellipse thumb && thumb.Fill is SolidColorBrush fill)
                {
                    To(Translation(thumb), TranslateTransform.XProperty, on ? 24 : 0, duration);
                    // Never animate a shared palette brush, even when WPF has not frozen it.
                    if (fill != thumbBrush) thumb.Fill = thumbBrush = fill.CloneCurrentValue();
                    ColorTo(thumbBrush!, on ? ResourceColor(toggle, "AccentForegroundBrush", Colors.Black) : ResourceColor(toggle, "SwitchThumbBrush", Colors.Gray), duration);
                }
            }
        }
        public void Dispose()
        {
            pressed?.RemoveValueChanged(element, Changed);
            element.MouseEnter -= MouseChanged; element.MouseLeave -= MouseChanged;
            element.GotKeyboardFocus -= FocusChanged; element.LostKeyboardFocus -= FocusChanged;
            element.IsEnabledChanged -= EnabledChanged;
            if (element is CheckBox toggle) { toggle.Checked -= CheckedChanged; toggle.Unchecked -= CheckedChanged; }
            Update(true);
        }
    }
}
