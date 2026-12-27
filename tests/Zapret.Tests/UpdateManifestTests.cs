using System.Net;
using System.Text.Json;
using Zapret.Core;

internal static class UpdateManifestTests
{
    private const string Filename = "x2zapret-Setup-2.0.0-x64.exe";
    private const string Asset = "desktop-v2.0.0/" + Filename;
    private static readonly Version Current = new(1, 0, 0);

    internal static void Run(Action<string, Action> check)
    {
        check("Installer URL must match the exact release tag and file", () =>
        {
            if (UpdateManifest.Parse(Manifest(), Current)?.Tag != "desktop-v2.0.0")
                throw new Exception("The matching installer was not offered.");
            Reject(Manifest("desktop-v1.9.0/" + Filename));
            Reject(Manifest("desktop-v2.0.0/extra/" + Filename));
            Reject(Manifest(Asset + "?download=1"));
            Reject(Manifest(Asset + "#fragment"));
            if (UpdateManifest.TrustedDownload(new Uri(Asset, UriKind.Relative)))
                throw new Exception("A relative download URL was accepted.");
        });
        check("Malformed GitHub metadata produces an update error", () =>
        {
            Reject("[");
            Reject("[{}]");
            Reject(Manifest(size: "8192"));
            Reject(Manifest(size: 8192.5));
            Reject(Manifest(digestSuffix: "\n"));
        });
        check("Update checks request GitHub JSON and compare the installed version", () =>
        {
            using var http = new HttpClient(new Handler((request, _) =>
            {
                if (request.Method != HttpMethod.Get || request.RequestUri?.AbsoluteUri != UpdateManifest.ApiUrl ||
                    request.Headers.Accept.ToString() != "application/vnd.github+json" ||
                    !request.Headers.UserAgent.ToString().StartsWith("x2zapret/", StringComparison.Ordinal))
                    throw new Exception("Incorrect release request.");
                return new(HttpStatusCode.OK) { Content = new StringContent(Manifest()) };
            }));
            var client = new UpdateClient(http);
            if (client.CheckAsync(Current, default).GetAwaiter().GetResult()?.Tag != "desktop-v2.0.0" ||
                client.CheckAsync(new Version(2, 0, 0), default).GetAwaiter().GetResult() != null)
                throw new Exception("Incorrect update decision.");
            if (http.DefaultRequestHeaders.Accept.Any() || http.DefaultRequestHeaders.UserAgent.Any())
                throw new Exception("The update client changed unrelated requests.");
        });
        check("HTTP errors are distinct from invalid release lists and oversized responses", () =>
        {
            ExpectFailure<HttpRequestException>((_, _) => new(HttpStatusCode.ServiceUnavailable));
            ExpectFailure<InvalidDataException>((_, _) => new(HttpStatusCode.OK) { Content = new StringContent("[") });
            ExpectFailure<InvalidDataException>((_, _) => new(HttpStatusCode.OK)
                { Content = new StringContent("[]" + new string(' ', 8_000_000)) });
        });
        check("Cancelling an update check is distinct from a transport timeout", () =>
        {
            ExpectFailure<TimeoutException>((_, _) => throw new TaskCanceledException());
            using var stop = new CancellationTokenSource();
            ExpectFailure<OperationCanceledException>((_, token) =>
            {
                stop.Cancel();
                token.ThrowIfCancellationRequested();
                throw new Exception("The cancellation token did not reach the HTTP handler.");
            }, stop.Token);
            ExpectFailure<OperationCanceledException>((_, _) => throw new Exception("Sent a cancelled request."), stop.Token);
        });
    }

    private sealed class Handler(Func<HttpRequestMessage, CancellationToken, HttpResponseMessage> send) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(send(request, cancellationToken));
    }

    private static void ExpectFailure<T>(Func<HttpRequestMessage, CancellationToken, HttpResponseMessage> send,
        CancellationToken token = default) where T : Exception
    {
        using var http = new HttpClient(new Handler(send));
        try { new UpdateClient(http).CheckAsync(Current, token).GetAwaiter().GetResult(); }
        catch (T) { return; }
        throw new Exception("Expected " + typeof(T).Name);
    }

    private static string Manifest(string path = Asset, object? size = null, string digestSuffix = "") =>
        JsonSerializer.Serialize(new[]
        {
            new
            {
                tag_name = "desktop-v2.0.0", draft = false, prerelease = false,
                assets = new[]
                {
                    new
                    {
                        name = Filename, size = size ?? 8192,
                        browser_download_url = "https://github.com" + UpdateManifest.DownloadPrefix + path,
                        digest = "sha256:" + new string('a', 64) + digestSuffix
                    }
                }
            }
        });

    private static void Reject(string json)
    {
        try { UpdateManifest.Parse(json, Current); }
        catch (InvalidDataException) { return; }
        throw new Exception("Expected an invalid release to be rejected.");
    }
}
