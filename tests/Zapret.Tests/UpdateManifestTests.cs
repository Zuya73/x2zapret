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
