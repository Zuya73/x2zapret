namespace Zapret.Core;

internal static class UpdateHttp
{
    public static async Task<HttpResponseMessage> GetAsync(HttpClient client, Uri url, string accept, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        using var request = new HttpRequestMessage(HttpMethod.Get, url);
        request.Headers.UserAgent.ParseAdd("x2zapret/" + UpdateManifest.CurrentVersion.ToString(3));
        request.Headers.Accept.ParseAdd(accept);
        return await client.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, token).ConfigureAwait(false);
    }
}
