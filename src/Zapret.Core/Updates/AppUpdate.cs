namespace Zapret.Core;

public enum UpdateChannel { Stable, Beta }
public enum UpdateTarget { Upgrade, PreviousStable, ReinstallStable }

public sealed record AppUpdate(Version Version, string Tag, Uri DownloadUrl, long Size, string Sha256)
{
    public bool IsPrerelease { get; init; }
    public string Notes { get; init; } = "";
}
