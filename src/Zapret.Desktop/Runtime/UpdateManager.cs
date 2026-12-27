using Zapret.Core;

namespace Zapret.Desktop.Runtime;

public sealed class UpdateManager
{
    public Task<AppUpdate?> CheckAsync(CancellationToken cancellationToken) =>
        UpdateClient.Shared.CheckAsync(UpdateManifest.CurrentVersion, cancellationToken);

    public Task<string> DownloadAsync(AppUpdate update, AppPaths paths, IProgress<DownloadProgress> progress, CancellationToken cancellationToken) =>
        UpdateClient.Shared.DownloadAsync(update, Path.Combine(paths.Root, "updates"), progress, cancellationToken);
}
