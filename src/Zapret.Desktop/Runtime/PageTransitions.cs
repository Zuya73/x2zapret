using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Zapret.Desktop.Runtime;

internal sealed class PageTransitions : IDisposable
{
    private readonly FrameworkElement[] pages;
    private readonly ScrollViewer scroll;
    private readonly Panel navigation;
    private readonly FrameworkElement marker;
    private readonly Dictionary<FrameworkElement, double> offsets = new();
    private FrameworkElement? current;
    private Button? selected;

    internal PageTransitions(FrameworkElement[] pages, ScrollViewer scroll, Panel navigation, FrameworkElement marker)
    {
        this.pages = pages;
        this.scroll = scroll;
        this.navigation = navigation;
        this.marker = marker;
        navigation.SizeChanged += NavigationSizeChanged;
        scroll.ScrollChanged += ScrollChanged;
    }

    private void ScrollChanged(object sender, ScrollChangedEventArgs e)
    {
        // Consecutive clicks can switch several pages before WPF arranges the first one.
        // Only record offsets that the outer viewer has actually displayed.
        if (current != null && e.OriginalSource == scroll) offsets[current] = e.VerticalOffset;
    }

    internal void Select(FrameworkElement page, Button button, Action title)
    {
        if (current == page) return;
        SmoothScroll.Stop(scroll);
        if (current?.IsKeyboardFocusWithin == true) button.Focus();

        // Commit title, selection and content together. Moving text and the scrollbar
        // independently of the cards causes subpixel shimmer at fractional DPI.
        selected = button;
        current = page;
        RefreshNavigation();
        MoveMarker();
        foreach (var panel in pages) panel.Visibility = panel == page ? Visibility.Visible : Visibility.Collapsed;
        title();
        if (!scroll.IsLoaded) return;
        scroll.ScrollToVerticalOffset(offsets.GetValueOrDefault(page));
        Reveal();
    }

    private void Reveal()
    {
        // Keep a running reveal during rapid navigation instead of dimming the page on every click.
        if (Motion.Enabled && DependencyPropertyHelper.GetValueSource(scroll, UIElement.OpacityProperty).IsAnimated) return;
        Motion.To(scroll, UIElement.OpacityProperty, 1, 135, .86);
    }

    internal void RefreshNavigation()
    {
        foreach (var nav in navigation.Children.OfType<Button>().Where(b => b.Tag is string))
        {
            bool active = nav == selected;
            Motion.SetSelected(nav, active);
            nav.Foreground = (Brush)nav.FindResource(active ? "AccentBrush" : "MutedBrush");
        }
    }

    internal void Open()
    {
        MoveMarker(false);
        Reveal();
    }

    private void NavigationSizeChanged(object sender, SizeChangedEventArgs e) => MoveMarker(false);
    private void MoveMarker(bool animate = true)
    {
        if (selected == null || selected.ActualHeight == 0) return;
        double y = selected.TranslatePoint(new Point(), navigation).Y + (selected.ActualHeight - marker.Height) / 2;
        Motion.To(Motion.Translation(marker), TranslateTransform.YProperty, y, animate ? 155 : 0);
    }

    internal void Finish()
    {
        Motion.To(scroll, UIElement.OpacityProperty, 1, 0);
        MoveMarker(false);
        SmoothScroll.Stop(scroll);
    }
    public void Dispose()
    {
        navigation.SizeChanged -= NavigationSizeChanged;
        scroll.ScrollChanged -= ScrollChanged;
        SmoothScroll.Stop(scroll);
    }
}
