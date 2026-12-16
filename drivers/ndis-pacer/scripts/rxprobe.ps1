# dasio NDIS filter: opens one kernel RX ring in copy mode, reads it for a
# while and says what came (dasio#27, B23). The frames go up to tcpip as
# ever: the device's audio does not change. Needs RxRingEnable 1 (read when
# the driver loads). Run as administrator.
#   .\rxprobe.ps1 -IfIndex 19 -Port 29864,29865 [-Address 10.0.0.5] [-Seconds 60] [-SlotCount 1024]
# -Port: the UDP ports the device receives its flows on. -Address: this PC's
# own address, or a multicast group; without it any unicast address matches.
# Output: one object with the filter's counts and the reader's, then one per
# port. Delivered must equal Frames, Full, BadSequence and BadSlot be 0.
param(
    [Parameter(Mandatory)][ValidateRange(1, 2147483647)][int]$IfIndex,
    [Parameter(Mandatory)][ValidateCount(1, 16)][ValidateRange(1, 65535)][int[]]$Port,
    [System.Net.IPAddress]$Address = [System.Net.IPAddress]::Any,
    [ValidateRange(1, 3600)][int]$Seconds = 60,
    [ValidateSet(64, 128, 256, 512, 1024, 2048, 4096)][int]$SlotCount = 1024
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "records.ps1")
. (Join-Path $PSScriptRoot "rxring-reader.ps1")

Add-Type -TypeDefinition @"
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class DasioRxProbe {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle h, uint code, byte[] inBuf, uint inLen, byte[] outBuf, uint outLen, out uint got, IntPtr ov);
    // CTL_CODE(0x17, n, METHOD_BUFFERED, FILE_WRITE_ACCESS); status: FILE_ANY_ACCESS
    public const uint OPEN = (0x17u << 16) | (2u << 14) | (23u << 2);
    public const uint MATCH = (0x17u << 16) | (2u << 14) | (24u << 2);
    public const uint CLOSE = (0x17u << 16) | (2u << 14) | (25u << 2);
    public const uint STATUS = (0x17u << 16) | (26u << 2);
    // No security attributes: the handle is not inheritable.
    public static SafeFileHandle Device() {
        var h = CreateFile(@"\\.\dasiopacer", 0xC0000000u, 3u, IntPtr.Zero, 3u, 0u, IntPtr.Zero);
        if (h.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error(), "open \\\\.\\dasiopacer");
        return h;
    }
    public static byte[] Call(SafeFileHandle h, uint code, byte[] input, int outLen) {
        var output = new byte[outLen];
        uint got;
        if (!DeviceIoControl(h, code, input, input == null ? 0u : (uint)input.Length, output, (uint)outLen, out got, IntPtr.Zero)) {
            int e = Marshal.GetLastWin32Error();
            throw new Win32Exception(e, "IOCTL " + code.ToString("x") + " failed with Windows error " + e);
        }
        var r = new byte[got];
        Array.Copy(output, r, got);
        return r;
    }
}
"@

function Match([int[]]$Ports) {
    $m = New-Object System.Collections.Generic.List[byte]
    $m.AddRange([BitConverter]::GetBytes([uint32]$Ports.Count))
    $m.AddRange([BitConverter]::GetBytes([uint32]0))
    foreach ($p in $Ports) {
        $m.AddRange($Address.GetAddressBytes())
        $m.AddRange([BitConverter]::GetBytes([uint16]$p))
        $m.AddRange([BitConverter]::GetBytes([uint16]0))
    }
    , $m.ToArray()
}

$names = "Version", "IfIndex", "Attached", "Flags", "SlotCount", "Matches", "Matched", "Delivered", "Full", "Stolen", "TooBig", "Tagged", "BadChecksum"
$device = [DasioRxProbe]::Device()
try {
    # DASIO_RX_OPEN: copy mode (Flags 0), no event.
    $open = [BitConverter]::GetBytes([uint32]$IfIndex) + [BitConverter]::GetBytes([uint32]$SlotCount) + (New-Object byte[] 16)
    $opened = [DasioRxProbe]::Call($device, [DasioRxProbe]::OPEN, $open, 16)
    if ($opened.Length -ne 16) { throw "this filter has no kernel RX (an older build): RX_OPEN gave $($opened.Length) bytes, not 16" }
    $reader = New-Object DasioRxReader ([IntPtr][BitConverter]::ToInt64($opened, 0)), ([BitConverter]::ToInt64($opened, 8))
    [void][DasioRxProbe]::Call($device, [DasioRxProbe]::MATCH, (Match $Port), 0)
    $reader.Run($Seconds)
    $detached = $reader.Detached
    # No frame matches any more, so the counts and the last read agree.
    [void][DasioRxProbe]::Call($device, [DasioRxProbe]::MATCH, (New-Object byte[] 8), 0)
    $reader.Last()
    $raw = [DasioRxProbe]::Call($device, [DasioRxProbe]::STATUS, $null, 8 * $names.Count * 64)
    $status = @(ConvertTo-StatusRecords -Values (ConvertTo-StatusValues $raw "rxring") -Layouts @{ 2 = $names } -What "rxring")
    if ($status.Count -ne 1) { throw "$($status.Count) rings are open, so the filter's counts cannot be told apart" }
    [pscustomobject][ordered]@{
        Detached = $detached; Matched = $status[0].Matched; Delivered = $status[0].Delivered; Full = $status[0].Full
        TooBig = $status[0].TooBig; Tagged = $status[0].Tagged; BadChecksum = $status[0].BadChecksum
        Frames = $reader.Frames; BadSequence = $reader.BadSequence; BadSlot = $reader.BadSlot; MaxWaiting = $reader.MaxWaiting
    }
    foreach ($p in $reader.Ports.Values) {
        [pscustomobject][ordered]@{
            Port = $p.Port; Frames = $p.Frames; PayloadBytes = $p.PayloadBytes; GapMaxUs = $p.GapMax / 10
            ReadAgeMeanUs = [Math]::Round($p.AgeSum / $p.Frames / 10, 1); ReadAgeMaxUs = $p.AgeMax / 10; TimeBack = $p.TimeBack
        }
    }
} finally {
    # Closing the handle closes the ring and takes the mapping away.
    $device.Dispose()
}
