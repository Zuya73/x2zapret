namespace Zapret.Core;

public sealed record AppUpdate(Version Version, string Tag, Uri DownloadUrl, long Size, string Sha256);
