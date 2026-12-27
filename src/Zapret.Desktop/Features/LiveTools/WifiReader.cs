using System.Net.NetworkInformation;
using System.Runtime.InteropServices;
using System.Text;

namespace Zapret.Desktop;

// Native WLAN API. Only query connected local adapters and their own cached association.
internal static class WifiReader
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Ssid
    {
        public uint Length;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 32)] public byte[] Bytes;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct Connection
    {
        public uint State, Mode;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Profile;
        public Ssid Ssid;
        public uint BssType;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 6)] public byte[] Bssid;
        public uint Phy, Index, Quality, RxKbps, TxKbps;
        public int Security, OneX;
        public uint Authentication, Cipher;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct Bss
    {
        public Ssid Ssid;
        public uint PhyId;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 6)] public byte[] Bssid;
        public uint Type, Phy;
        public int Rssi;
        public uint Quality;
        public byte Region;
        public ushort Beacon;
        public ulong Timestamp, HostTime;
        public ushort Capability;
        public uint FrequencyKHz, RateLength;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 126)] public ushort[] Rates;
        public uint IeOffset, IeSize;
    }

    [DllImport("wlanapi.dll")] private static extern uint WlanOpenHandle(uint version, IntPtr reserved, out uint negotiated, out IntPtr handle);
    [DllImport("wlanapi.dll")] private static extern uint WlanCloseHandle(IntPtr handle, IntPtr reserved);
    [DllImport("wlanapi.dll")] private static extern void WlanFreeMemory(IntPtr memory);
    [DllImport("wlanapi.dll")] private static extern uint WlanQueryInterface(IntPtr handle, in Guid adapter, int opcode,
        IntPtr reserved, out uint size, out IntPtr data, IntPtr source);
    [DllImport("wlanapi.dll")] private static extern uint WlanGetNetworkBssList(IntPtr handle, in Guid adapter,
        in Ssid ssid, uint type, int security, IntPtr reserved, out IntPtr list);

    private static Bss? AccessPoint(IntPtr handle, Guid id, Connection connection)
    {
        if (connection.Ssid.Length is 0 or > 32 || WlanGetNetworkBssList(handle, id, connection.Ssid,
            connection.BssType, connection.Security, IntPtr.Zero, out var data) != 0 || data == IntPtr.Zero) return null;
        try
        {
            int size = Marshal.ReadInt32(data), count = Marshal.ReadInt32(data, 4), stride = Marshal.SizeOf<Bss>();
            if (size < 8 || count < 1 || count > (size - 8) / stride) return null;
            for (int i = 0; i < count; i++)
            {
                var bss = Marshal.PtrToStructure<Bss>(data + 8 + i * stride);
                if (bss.Bssid.SequenceEqual(connection.Bssid)) return bss;
            }
            return null;
        }
        finally { WlanFreeMemory(data); }
    }

    public static string Current()
    {
        var adapters = NetworkInterface.GetAllNetworkInterfaces()
            .Where(n => n.NetworkInterfaceType == NetworkInterfaceType.Wireless80211 && n.OperationalStatus == OperationalStatus.Up).ToArray();
        if (adapters.Length == 0) return "Нет активного подключения по Wi-Fi.";
        if (WlanOpenHandle(2, IntPtr.Zero, out _, out var handle) != 0) return "Служба автонастройки WLAN недоступна.";
        try
        {
            var rows = new List<string>();
            foreach (var nic in adapters)
            {
                if (!Guid.TryParse(nic.Id, out var id)) continue;
                var code = WlanQueryInterface(handle, id, 7, IntPtr.Zero, out uint size, out var data, IntPtr.Zero);
                if (code == 5) { rows.Add("Windows ограничила доступ к Wi-Fi. Проверьте разрешение на местоположение в настройках конфиденциальности."); continue; }
                if (code != 0 || data == IntPtr.Zero) continue;
                Connection info;
                try
                {
                    if (size < Marshal.SizeOf<Connection>()) continue;
                    info = Marshal.PtrToStructure<Connection>(data);
                }
                finally { WlanFreeMemory(data); }
                if (info.State != 1 || info.Ssid.Length > 32) continue;
                var name = new string(Encoding.UTF8.GetString(info.Ssid.Bytes, 0, (int)info.Ssid.Length).Where(c => !char.IsControl(c)).ToArray());
                int channel = 0;
                if (WlanQueryInterface(handle, id, 8, IntPtr.Zero, out size, out data, IntPtr.Zero) == 0 && data != IntPtr.Zero)
                {
                    try { if (size >= 4) channel = Marshal.ReadInt32(data); }
                    finally { WlanFreeMemory(data); }
                }
                var access = AccessPoint(handle, id, info);
                string frequency = access is { FrequencyKHz: > 0 } b ? $"{b.FrequencyKHz / 1000d:0.#} МГц" : "—";
                string strength = access is { Rssi: < 0 } point ? $"  ·  {point.Rssi} дБм" : "";
                rows.Add($"{nic.Name}  ·  {name}\nСигнал {info.Quality}%{strength}  ·  канал {(channel > 0 ? channel.ToString() : "—")}  ·  {frequency}\n" +
                    $"Скорость линии  ·  ↓ {info.RxKbps / 1000d:0.#} Мбит/с  ·  ↑ {info.TxKbps / 1000d:0.#} Мбит/с" +
                    (info.Quality < 45 ? "\nСлабый сигнал. Повторите замер ближе к роутеру." : ""));
            }
            return rows.Count == 0 ? "Драйвер не предоставил данные подключения." : string.Join("\n\n", rows);
        }
        finally { WlanCloseHandle(handle, IntPtr.Zero); }
    }
}
