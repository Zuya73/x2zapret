namespace Zapret.Client.Layout;

public readonly record struct PixelBounds(int Left, int Top, int Width, int Height);

public static class WindowGeometry
{
    public static PixelBounds Fit(PixelBounds window, PixelBounds work)
    {
        int width = Math.Min(window.Width, work.Width), height = Math.Min(window.Height, work.Height);
        return new(Math.Clamp(window.Left, work.Left, work.Left + work.Width - width),
            Math.Clamp(window.Top, work.Top, work.Top + work.Height - height), width, height);
    }

    public static (double Width, double Height) Minimum(PixelBounds work, uint dpi) =>
        (Math.Min(1040, work.Width * 96.0 / dpi), Math.Min(760, work.Height * 96.0 / dpi));

    // WM_GETMINMAXINFO uses monitor-relative physical pixels, including on monitors left of the primary.
    public static PixelBounds Maximized(PixelBounds monitor, PixelBounds work) =>
        new(work.Left - monitor.Left, work.Top - monitor.Top, work.Width, work.Height);
}
