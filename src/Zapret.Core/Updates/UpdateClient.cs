namespace Zapret.Core;

/// <summary>Checks GitHub releases and downloads installers using a caller-owned HTTP client.</summary>
public sealed class UpdateClient(HttpClient client)
{
    private const int MaximumManifestSize = 8_000_000;
    private const string OversizedManifest = "Получен слишком большой ответ GitHub.";
    private static readonly TimeSpan CheckTimeout = TimeSpan.FromSeconds(20);
    private readonly HttpClient http = client ?? throw new ArgumentNullException(nameof(client));

    public static UpdateClient Shared { get; } = new(new HttpClient { Timeout = Timeout.InfiniteTimeSpan });

    public Task<AppUpdate?> CheckAsync(Version current, CancellationToken cancellationToken) =>
        FindAsync(current, UpdateChannel.Stable, UpdateTarget.Upgrade, cancellationToken);

    public async Task<AppUpdate?> FindAsync(Version current, UpdateChannel channel, UpdateTarget target,
        CancellationToken cancellationToken)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(CheckTimeout);
        try
        {
            using var response = await UpdateHttp.GetAsync(http, new Uri(UpdateManifest.ApiUrl),
                "application/vnd.github+json", timeout.Token).ConfigureAwait(false);
            response.EnsureSuccessStatusCode();
            if (response.Content.Headers.ContentLength > MaximumManifestSize)
                throw new InvalidDataException(OversizedManifest);
            // Limit even chunked responses without changing a shared client's settings or restricting installers.
            await response.Content.LoadIntoBufferAsync(MaximumManifestSize, timeout.Token).ConfigureAwait(false);
            string json = await response.Content.ReadAsStringAsync(timeout.Token).ConfigureAwait(false);
            timeout.Token.ThrowIfCancellationRequested();
            return UpdateManifest.Parse(json, current, channel, target);
        }
        catch (HttpRequestException error) when (error.HttpRequestError == HttpRequestError.ConfigurationLimitExceeded)
        {
            throw new InvalidDataException(OversizedManifest, error);
        }
        catch (OperationCanceledException error) when (!cancellationToken.IsCancellationRequested)
        {
            throw new TimeoutException("GitHub не ответил на проверку обновлений. Попробуйте позже.", error);
        }
    }

    public Task<string> DownloadAsync(AppUpdate update, string cacheDirectory, IProgress<DownloadProgress> progress,
        CancellationToken cancellationToken) =>
        UpdateDownloader.DownloadAsync(http, update, cacheDirectory, progress, cancellationToken);
}
