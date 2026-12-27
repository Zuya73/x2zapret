using System.Buffers.Binary;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using Zapret.Core.SystemTools;

namespace Zapret.Desktop;

// Read-only Windows Storage Protocol query for NVMe log page 02h. No pass-through or write commands.
internal static class NvmeLog
{
    public static NvmeHealth? Read(int device)
    {
        if (device < 0) return null;
        using var handle = CreateFile(@"\\.\PhysicalDrive" + device, 0, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
        if (handle.IsInvalid) return null;
        const int protocol = 8, header = 40;
        var data = new byte[protocol + header + 512];
        void Write(int offset, int value) => BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(offset), value);
        int ReadInt(int offset) => BinaryPrimitives.ReadInt32LittleEndian(data.AsSpan(offset));
        Write(0, 50); // StorageDeviceProtocolSpecificProperty
        Write(protocol, 3); // ProtocolTypeNvme
        Write(protocol + 4, 2); // NVMeDataTypeLogPage
        Write(protocol + 8, 2); // NVME_LOG_PAGE_HEALTH_INFO
        Write(protocol + 16, header);
        Write(protocol + 20, 512);
        if (!DeviceIoControl(handle, 0x002D1400, data, data.Length, data, data.Length, out int length, IntPtr.Zero) ||
            length < data.Length || ReadInt(0) != protocol + header || ReadInt(4) != protocol + header ||
            ReadInt(protocol + 16) != header || ReadInt(protocol + 20) < 512) return null;
        return NvmeHealth.Parse(data.AsSpan(protocol + header));
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool DeviceIoControl(SafeFileHandle handle, uint code, [In] byte[] input, int inputSize,
        [Out] byte[] output, int outputSize, out int returned, IntPtr overlapped);
}
