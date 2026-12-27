using System.Net.Http;
using Zapret.Core;

namespace Zapret.Desktop.Runtime;

public sealed class UpdateManager
{
    private static readonly HttpClient Http = CreateClient();
    private static HttpClient CreateClient()
    {
        // Bound the release list while it is buffered. Installers use ResponseHeadersRead and stream separately.
        var client = new HttpClient { Timeout = Timeout.InfiniteTimeSpan, MaxResponseContentBufferSize = 8_000_000 };
        client.DefaultRequestHeaders.UserAgent.ParseAdd("x2zapret/" + UpdateManifest.CurrentVersion.ToString(3));
        client.DefaultRequestHeaders.Accept.ParseAdd("application/vnd.github+json");
        return client;
    }

    public async Task<AppUpdate?> CheckAsync(CancellationToken cancellationToken)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(TimeSpan.FromSeconds(20));
        try
        {
            using var response = await Http.GetAsync(UpdateManifest.ApiUrl, timeout.Token);
            response.EnsureSuccessStatusCode();
            string json = await response.Content.ReadAsStringAsync(timeout.Token);
            return UpdateManifest.Parse(json, UpdateManifest.CurrentVersion);
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            throw new TimeoutException("GitHub не ответил на проверку обновлений. Попробуйте позже.");
        }
    }

    public Task<string> DownloadAsync(AppUpdate update, AppPaths paths, IProgress<DownloadProgress> progress, CancellationToken cancellationToken) =>
        UpdateDownloader.DownloadAsync(Http, update, Path.Combine(paths.Root, "updates"), progress, cancellationToken);
}
