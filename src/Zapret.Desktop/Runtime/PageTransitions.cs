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
    }

    internal void Select(FrameworkElement page, Button button, Action title)
    {
        if (current == page) return;
        SmoothScroll.Stop(scroll);
        if (current != null)
        {
            offsets[current] = scroll.VerticalOffset;
            if (current.IsKeyboardFocusWithin) button.Focus();
        }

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
        scroll.UpdateLayout();
        Reveal();
    }

    private void Reveal() => Motion.To(scroll, UIElement.OpacityProperty, 1, 150, .78);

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
        Motion.To(Motion.Translation(marker), TranslateTransform.YProperty, y, animate ? 185 : 0);
    }

    internal void Finish()
    {
        Motion.To(scroll, UIElement.OpacityProperty, 1, 0);
        MoveMarker(false);
        SmoothScroll.Stop(scroll);
    }
    public void Dispose() => navigation.SizeChanged -= NavigationSizeChanged;
}
