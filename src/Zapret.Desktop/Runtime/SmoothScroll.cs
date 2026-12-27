using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;

namespace Zapret.Desktop.Runtime;

public static class SmoothScroll
{
    public static readonly DependencyProperty EnabledProperty = DependencyProperty.RegisterAttached("Enabled", typeof(bool), typeof(SmoothScroll), new PropertyMetadata(false, Changed));
    public static bool GetEnabled(DependencyObject target) => (bool)target.GetValue(EnabledProperty);
    public static void SetEnabled(DependencyObject target, bool value) => target.SetValue(EnabledProperty, value);
    private static readonly DependencyProperty OffsetProperty = DependencyProperty.RegisterAttached("Offset", typeof(double), typeof(SmoothScroll),
        new PropertyMetadata(0.0, (target, e) => ((ScrollViewer)target).ScrollToVerticalOffset((double)e.NewValue)));
    private static readonly DependencyProperty TargetProperty = DependencyProperty.RegisterAttached("Target", typeof(double), typeof(SmoothScroll), new PropertyMetadata(double.NaN));

    private static void Changed(DependencyObject target, DependencyPropertyChangedEventArgs e)
    {
        if (target is not ScrollViewer viewer) return;
        viewer.PreviewMouseWheel -= Wheel; viewer.PreviewMouseDown -= Pointer; viewer.PreviewKeyDown -= Key; viewer.Unloaded -= Unloaded;
        if (!(bool)e.NewValue) { Stop(viewer); return; }
        viewer.PreviewMouseWheel += Wheel; viewer.PreviewMouseDown += Pointer; viewer.PreviewKeyDown += Key; viewer.Unloaded += Unloaded;
    }
    private static void Wheel(object sender, MouseWheelEventArgs e)
    {
        var viewer = (ScrollViewer)sender;
        if (!Motion.Enabled || Keyboard.Modifiers != ModifierKeys.None || e.Delta == 0 ||
            UseNativeWheel(e.OriginalSource as DependencyObject, viewer, e.Delta))
        {
            Stop(viewer);
            return;
        }
        double lines = SystemParameters.WheelScrollLines;
        if (lines == 0) { Stop(viewer); e.Handled = true; return; }
        double distance = lines < 0 ? viewer.ViewportHeight * .85 : lines * 24;
        double previous = (double)viewer.GetValue(TargetProperty);
        double target = NextOffset(viewer.VerticalOffset, previous, viewer.ScrollableHeight, e.Delta, distance);
        if (Math.Abs(target - viewer.VerticalOffset) < .01) { Stop(viewer); return; }
        e.Handled = true;
        if (previous == target) return;
        viewer.SetValue(TargetProperty, target);
        // Short impulses from a high-resolution wheel should not trail the pointer for a full wheel notch.
        int duration = (int)Math.Clamp(75 + Math.Abs(target - viewer.VerticalOffset) * .85, 75, 155);
        Motion.To(viewer, OffsetProperty, target, duration, viewer.VerticalOffset,
            () => viewer.ClearValue(TargetProperty));
    }

    internal static double NextOffset(double visible, double previous, double maximum, int delta, double distance)
    {
        // Continue a burst towards its pending destination, but reverse from the visible position.
        double origin = double.IsNaN(previous) || (previous - visible) * delta > 0 ? visible : previous;
        return Math.Clamp(origin - delta / 120.0 * distance, 0, maximum);
    }

    internal static bool IsScrolling(ScrollViewer viewer) => !double.IsNaN((double)viewer.GetValue(TargetProperty));

    private static bool UseNativeWheel(DependencyObject? source, ScrollViewer viewer, int delta)
    {
        // Multi-line editors keep their native wheel input. Nested lists and grids scroll themselves until they reach
        // an edge in the wheel direction; after that the page continues, so the pointer never gets stuck over a table.
        for (var node = source; node != null && node != viewer; node = Parent(node))
        {
            if (node is TextBoxBase { AcceptsReturn: true } or ScrollBar or Slider) return true;
            if (node is ScrollViewer inner)
            {
                if (inner.TemplatedParent is TextBoxBase { AcceptsReturn: true }) return true;
                if (delta < 0 ? inner.VerticalOffset < inner.ScrollableHeight - .5 : inner.VerticalOffset > .5) return true;
            }
        }
        return false;
    }
    private static DependencyObject? Parent(DependencyObject node) => node is Visual ? VisualTreeHelper.GetParent(node) : LogicalTreeHelper.GetParent(node);
    private static void Pointer(object sender, MouseButtonEventArgs e) => Stop((ScrollViewer)sender);
    private static void Key(object sender, KeyEventArgs e) => Stop((ScrollViewer)sender);
    private static void Unloaded(object sender, RoutedEventArgs e) => Stop((ScrollViewer)sender);
    internal static void Stop(ScrollViewer viewer)
    {
        if (!IsScrolling(viewer)) return;
        Motion.Stop(viewer, OffsetProperty);
        viewer.ClearValue(TargetProperty);
    }
}
