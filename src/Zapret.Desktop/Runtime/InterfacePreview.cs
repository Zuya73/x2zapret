using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Zapret.Core;

namespace Zapret.Desktop.Runtime;

internal static class InterfacePreview
{
    internal static FileStream LockFixtureDriver(DirectoryInfo scratch)
    {
        string path = Path.Combine(scratch.CreateSubdirectory("bin").FullName, "WinDivert64.sys");
        var fixture = File.Open(path, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None);
        fixture.WriteByte(0);
        fixture.Flush();
        return fixture;
    }

    internal static void VerifyUserListDrafts(MainWindow window)
    {
        int initialIndex = window.UserListPicker.SelectedIndex;
        string original = window.UserListBox.Text;
        const string draft = "draft.example.invalid";
        window.UserListBox.Text = draft;
        window.UserListPicker.SelectedIndex = 1;
        if (window.UserListBox.Text == draft)
            throw new InvalidOperationException("The selected user list shows another list's draft.");
        window.UserListPicker.SelectedIndex = initialIndex;
        if (window.UserListBox.Text != draft)
            throw new InvalidOperationException("Changing the selected user list lost its unsaved text.");
        window.UserListBox.Text = original;
    }

    internal static void VerifyUpdateProgress(MainWindow window)
    {
        bool? animations = Motion.EnabledOverride;
        try
        {
            Motion.EnabledOverride = false;
            window.RenderUpdateProgress(new DownloadProgress(2 * 1048576, 8 * 1048576), 1048576);
            if (window.UpdateDownloadBar.Value != 25 || !window.UpdateDownloadAmount.Text.StartsWith("25%") ||
                !window.UpdateDownloadSpeed.Text.EndsWith("МиБ/с"))
                throw new InvalidOperationException("The update progress UI did not display the fraction and download speed.");
        }
        finally
        {
            window.OperationProgress.Value = 0;
            window.UpdateDownloadBar.Value = 0;
            window.ProgressCounter.Text = "";
            Motion.EnabledOverride = animations;
        }
    }

    internal static void Save(Window window, string path)
    {
        window.UpdateLayout();
        var content = (FrameworkElement)window.Content;
        var image = new RenderTargetBitmap((int)Math.Ceiling(content.ActualWidth), (int)Math.Ceiling(content.ActualHeight), 96, 96, PixelFormats.Pbgra32);
        image.Render(content);
        var encoder = new PngBitmapEncoder(); encoder.Frames.Add(BitmapFrame.Create(image));
        using var stream = File.Create(path); encoder.Save(stream);
    }
}
