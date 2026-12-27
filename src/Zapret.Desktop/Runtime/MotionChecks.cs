using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Zapret.Core;

namespace Zapret.Desktop.Runtime;

internal static class MotionChecks
{
    internal static async Task RunAsync(MainWindow window, string destination)
    {
        bool? preference = Motion.EnabledOverride;
        var checks = new List<string>();
        var pages = new FrameworkElement[] { window.HomePanel, window.TestsPanel, window.StrategiesPanel, window.DiagnosticsPanel, window.SettingsPanel, window.LogsPanel, window.ToolsPanel };
        try
        {
            Motion.EnabledOverride = true; window.ApplyMotionPreferences();
            await Settled(() => window.IsLoaded, "Window loaded");
            string originalPorts = window.TcpPortsBox.Text;
            window.TcpPortsBox.Text = "12345";
            foreach (string page in new[] { "Tests", "Strategies", "Logs", "Settings", "Home", "Settings" })
                window.SelectPage(page);
            await Settled(PageReady, "Last page of rapid navigation");
            Require(window.SettingsPanel.Visibility == Visibility.Visible && pages.Count(p => p.Visibility == Visibility.Visible) == 1,
                "Rapid navigation keeps only the last selected page visible");
            Require(window.PageTitle.Text == "Настройки" && window.TcpPortsBox.Text == "12345", "Navigation retains form data and the correct title");
            Require(window.PageScroll.Opacity == 1 && !DependencyPropertyHelper.GetValueSource(window.PageScroll, UIElement.OpacityProperty).IsAnimated,
                "Finished page transitions release their animation clocks");
            window.TcpPortsBox.Text = originalPorts;

            window.PageScroll.ScrollToVerticalOffset(Math.Min(180, window.PageScroll.ScrollableHeight / 3));
            await Settled(() => window.PageScroll.VerticalOffset > 0, "Initial scroll");
            double remembered = window.PageScroll.VerticalOffset;
            window.SelectPage("Home"); await Settled(PageReady, "Overview");
            window.SelectPage("Settings"); await Settled(PageReady, "Remembered settings position");
            Require(Math.Abs(window.PageScroll.VerticalOffset - remembered) < 1, "Each page retains its own scroll position");

            Require(SmoothScroll.NextOffset(15, 72, 300, -30, 72) == 90 &&
                    SmoothScroll.NextOffset(15, 72, 300, 15, 72) == 6,
                "Fractional wheel input accumulates in a burst and reverses at the visible position");
            Require(SmoothScroll.NextOffset(12, double.NaN, 100, 120, 72) == 0 &&
                    SmoothScroll.NextOffset(72, double.NaN, 100, -120, 72) == 100,
                "Wheel travel is clamped to the viewport limits");
            var wheel = Wheel(window.PageScroll);
            await Settled(() => !SmoothScroll.IsScrolling(window.PageScroll), "Wheel animation");
            Require(wheel.Handled && (SystemParameters.WheelScrollLines == 0
                    ? window.PageScroll.VerticalOffset == remembered : window.PageScroll.VerticalOffset > remembered),
                "Mouse wheel respects the Windows scrolling preference");
            // A programmatic scroll must replace the last completed wheel target.
            window.PageScroll.ScrollToTop();
            await Settled(() => window.PageScroll.VerticalOffset == 0, "Scroll to top");
            double distance = SystemParameters.WheelScrollLines < 0
                ? window.PageScroll.ViewportHeight * .85 : SystemParameters.WheelScrollLines * 24;
            Wheel(window.PageScroll);
            await Settled(() => !SmoothScroll.IsScrolling(window.PageScroll), "Wheel after programmatic scroll");
            Require(Math.Abs(window.PageScroll.VerticalOffset - Math.Min(distance, window.PageScroll.ScrollableHeight)) < 1,
                "Wheel input resumes from the visible position after scrolling to the top");

            window.PageScroll.ScrollToTop();
            await Settled(() => window.PageScroll.VerticalOffset == 0, "Return to top");
            double beforeNested = window.PageScroll.VerticalOffset;
            Wheel(window.PageScroll);
            Wheel(window.UserListBox);
            Require(!SmoothScroll.IsScrolling(window.PageScroll) && Math.Abs(window.PageScroll.VerticalOffset - beforeNested) < 1,
                "Text editors retain native wheel input and interrupt pending page travel");

            window.StartupSwitch.IsChecked = false;
            var move = (TranslateTransform)((System.Windows.Shapes.Ellipse)window.StartupSwitch.Template.FindName("Thumb", window.StartupSwitch)).RenderTransform;
            await Settled(() => !move.HasAnimatedProperties, "Initial switch position");
            window.StartupSwitch.IsChecked = true;
            Require(move.HasAnimatedProperties, "Switch interaction starts an animation");
            await Settled(() => !move.HasAnimatedProperties, "Switch motion");
            Require(move.X == 24 && !move.HasAnimatedProperties, "Switch settles at the correct position and releases clocks");

            int stale = 0, finished = 0;
            Motion.To(window.OperationProgress, RangeBase.ValueProperty, 80, completed: () => stale++);
            Motion.To(window.OperationProgress, RangeBase.ValueProperty, 40, completed: () => finished++);
            Motion.To(window.OperationProgress, RangeBase.ValueProperty, 40);
            await Settled(() => !Motion.IsActive(window.OperationProgress, RangeBase.ValueProperty), "Progress motion");
            Require(stale == 0 && finished == 1, $"Retargeting drops stale callbacks and duplicate progress keeps its timeline (stale={stale}, finished={finished})");
            Require(window.OperationProgress.Value == 40 && !DependencyPropertyHelper.GetValueSource(window.OperationProgress, RangeBase.ValueProperty).IsAnimated,
                "Progress animations finish without retaining clocks");

            window.SelectPage("Home"); await Settled(PageReady, "Overview before capture");
            window.SelectPage("Settings");
            string folder = Path.GetDirectoryName(Path.GetFullPath(destination))!;
            for (int frame = 0; frame < 4; frame++)
            {
                InterfacePreview.Save(window, Path.Combine(folder, $"motion-transition-{frame}.png"));
                await Task.Delay(frame == 2 ? 240 : 90);
            }

            // Keep the text, card and page in a single coordinate space.
            window.SelectPage("Home");
            Require(window.HomePanel.IsVisible && window.PageTitle.Text == "Обзор" && window.HeroCard.Opacity == 1
                && window.PageScroll.RenderTransform.Value.IsIdentity && window.HeroCard.RenderTransform.Value.IsIdentity,
                "Navigation changes content immediately without moving or dimming the card independently");
            double maxWidth = window.HomePanel.MaxWidth;
            try
            {
                window.HomePanel.MaxWidth = 500;
                window.UpdateLayout();
                await Settled(() => Grid.GetRow(window.HeroActions) == 1, "Compact overview layout");
                Require(Grid.GetRow(window.HeroActions) == 1 && Grid.GetRow(window.ServiceCard) == 1 &&
                    window.HomeCheckText.ActualWidth <= window.HomeCheckButton.ActualWidth &&
                    window.HeroActions.ActualWidth <= window.HeroLayout.ActualWidth + 1,
                    "Compact overview stacks actions and keeps service check text inside the button");
            }
            finally { window.HomePanel.MaxWidth = maxWidth; }
            window.SelectPage("Settings");
            // Disable motion during the reveal and settle on the latest page.
            window.SelectPage("Home");
            Motion.To(window.OperationProgress, RangeBase.ValueProperty, 73);
            Motion.EnabledOverride = false; window.ApplyMotionPreferences();
            Require(window.OperationProgress.Value == 73 &&
                !DependencyPropertyHelper.GetValueSource(window.OperationProgress, RangeBase.ValueProperty).IsAnimated,
                "Disabling motion immediately settles in-flight progress");
            Require(!Motion.Translation(window.NavigationMarker).HasAnimatedProperties && PageReady(),
                "Reduced motion stops page and navigation marker animations");
            window.SelectPage("Logs");
            Require(window.LogsPanel.Visibility == Visibility.Visible && pages.Count(p => p.Visibility == Visibility.Visible) == 1 && window.PageScroll.Opacity == 1,
                "Reduced motion switches pages immediately, including during an interrupted transition");
            window.PopulateLogPreview();
            window.LogSearch.Text = "ОБНОВЛЕНИЙ";
            Require(window.SaveFilteredLog.IsEnabled && window.LogBox.Text.Contains("обновлений"),
                "Journal search uses case-insensitive matching");
            window.LogErrors.IsChecked = true;
            Require(!window.SaveFilteredLog.IsEnabled && window.LogBox.Text.Length == 0,
                "Empty filter results cannot be exported");
            window.LogSearch.Clear();
            Require(window.LogBox.Text.Contains("ошибки проверки диска") && !window.LogBox.Text.Contains("обновлений"),
                "Journal filter displays only errors");
            window.LogErrors.IsChecked = false;
            Require(window.LogBox.Text.Contains("обновлений"), "Resetting filters restores the journal");
            window.StartupSwitch.IsChecked = false; window.StartupSwitch.IsChecked = true;
            Require(move.X == 24 && !move.HasAnimatedProperties, "Reduced motion switches controls immediately");
            window.SelectPage("Home");
            await WorkspaceChecks.RunAsync(window, folder, Require);
            AtomicFile.WriteJson(destination, new { passed = checks.Count, checks });
        }
        finally { Motion.EnabledOverride = preference; window.ApplyMotionPreferences(); }

        void Require(bool condition, string name)
        { if (!condition) throw new InvalidOperationException(name); checks.Add(name); }

        bool PageReady() => !Motion.IsActive(window.PageScroll, UIElement.OpacityProperty) &&
            window.PageScroll.Opacity == 1 &&
            !DependencyPropertyHelper.GetValueSource(window.PageScroll, UIElement.OpacityProperty).IsAnimated;
        static MouseWheelEventArgs Wheel(UIElement target)
        {
            var wheel = new MouseWheelEventArgs(Mouse.PrimaryDevice, Environment.TickCount, -120)
                { RoutedEvent = Mouse.PreviewMouseWheelEvent };
            target.RaiseEvent(wheel);
            return wheel;
        }
        static async Task Settled(Func<bool> ready, string stage)
        {
            var timeout = System.Diagnostics.Stopwatch.StartNew();
            while (true)
            {
                await Dispatcher.Yield(DispatcherPriority.ContextIdle);
                if (ready()) return;
                if (timeout.Elapsed > TimeSpan.FromSeconds(8)) throw new TimeoutException(stage);
                await Task.Delay(16);
            }
        }
    }
}
