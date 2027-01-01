# Installs the virtual display that closed-lid.ps1 switches on while a PC has
# no screen (dasio#399), at the size and rate given here. A program that
# draws in step with the screen (Resolume Arena: the LED wall's picture) falls
# to half its pictures on a display of 60 Hz and loses 2 of 60 on ours at 165;
# at 240 it has them all. RustDesk's own virtual one (usbmmidd) has 60 Hz
# compiled in.
#   virtual-display.ps1 [-Width 2560] [-Height 1440] [-Hz 240]
# It needs the closed-lid.ps1 of the same version beside it.
# Run elevated, once per PC and again for another mode or a newer driver. The
# display is one device. It is left switched off where a screen is (the watch
# switches it on within seconds where none is), and on where none is. It stays
# as it is over a restart of Windows.
# Driver: VirtualDrivers/Virtual-Display-Driver (MIT), from its release on
# GitHub, signed by the SignPath Foundation. Its settings hold this one mode,
# so Windows has no other to choose.
param([ValidateRange(640, 7680)][int]$Width = 2560, [ValidateRange(480, 4320)][int]$Height = 1440, [ValidateRange(24, 500)][int]$Hz = 240)
$ErrorActionPreference = 'Stop'
# Asked first: without it a driver would be installed and then left switched on.
$watch = Join-Path $PSScriptRoot 'closed-lid.ps1'
if (-not (Select-String -LiteralPath $watch -Pattern '^function Get-Leave\b' -Quiet)) { throw "$watch is another version than this script; nothing changed" }
$release = '26.12.3'
$url = "https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/$release/VirtualDisplayDriver-x64.Driver.Only.zip"
$sha256 = '9238068C6288E05445381E7BFB111D71E1A554D44F5F9293D5156D181C83C066'
$hardwareId = 'Root\MttVDD'
$pnputil = Join-Path ([Environment]::SystemDirectory) 'pnputil.exe'
# Everything lives where only administrators write; Program Files is read from
# HKLM for the reason closed-lid.ps1 gives.
$programFiles = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion' -Name ProgramFilesDir).ProgramFilesDir
$dir = Join-Path $programFiles 'dasio\closed-lid\display'
$files = Join-Path $dir $release
$tmp = Join-Path $dir 'tmp'
New-Item -ItemType Directory -Force $tmp | Out-Null
$env:TEMP = $tmp; $env:TMP = $tmp

$inf = Join-Path $files 'MttVDD.inf'
if (-not (Test-Path -LiteralPath $inf)) {
    # Unpacked beside its place first: an unpacking that stops halfway must
    # not pass for a whole one the next time.
    $unpacked = Join-Path $tmp 'driver'
    if (Test-Path -LiteralPath $unpacked) { Remove-Item -LiteralPath $unpacked -Recurse -Force }
    $zip = Join-Path $tmp 'driver.zip'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    $got = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    if ($got -ne $sha256) { Remove-Item -LiteralPath $zip -Force; throw "the driver from $url is not the pinned one: SHA-256 $got" }
    Expand-Archive -LiteralPath $zip -DestinationPath $unpacked -Force
    Move-Item -LiteralPath $unpacked -Destination $files
    Remove-Item -LiteralPath $zip -Force
}
# Windows installs a driver without asking only when its publisher is trusted.
$signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $files 'MttVDD.cat')
if ($signature.Status -ne 'Valid') { throw "the driver's signature is not valid: $($signature.Status) ($($signature.StatusMessage))" }
$store = New-Object Security.Cryptography.X509Certificates.X509Store 'TrustedPublisher', 'LocalMachine'
$store.Open('ReadWrite')
try { $store.Add($signature.SignerCertificate) } finally { $store.Close() }

# The driver reads its settings each time its device is switched on. Direct3D
# 12, new in this release, stays off: 11 is what it has run on for years.
@"
<?xml version='1.0' encoding='utf-8'?>
<vdd_settings>
  <monitors><count>1</count></monitors>
  <gpu><friendlyname>default</friendlyname></gpu>
  <resolutions><resolution><width>$Width</width><height>$Height</height><refresh_rate>$Hz</refresh_rate></resolution></resolutions>
  <logging><SendLogsThroughPipe>false</SendLogsThroughPipe><logging>false</logging><debuglogging>false</debuglogging></logging>
  <colour><SDR10bit>false</SDR10bit><HDRPlus>false</HDRPlus><ColourFormat>RGB</ColourFormat></colour>
  <cursor><HardwareCursor>true</HardwareCursor><CursorMaxX>128</CursorMaxX><CursorMaxY>128</CursorMaxY><AlphaCursorSupport>true</AlphaCursorSupport><XorCursorSupportLevel>2</XorCursorSupportLevel></cursor>
  <iddcx><D3D12SwapChain>false</D3D12SwapChain></iddcx>
</vdd_settings>
"@ | Set-Content -LiteralPath (Join-Path $dir 'vdd_settings.xml') -Encoding UTF8
$key = 'HKLM:\SOFTWARE\MikeTheTech\VirtualDisplayDriver'
New-Item -Path $key -Force | Out-Null
Set-ItemProperty -Path $key -Name VDDPATH -Value $dir

# The device, as Microsoft's devcon makes one.
Add-Type -Namespace ClosedLid -Name Install -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)]
public struct DevInfo { public int Size; public Guid Class; public uint Inst; public IntPtr Reserved; }
[DllImport("setupapi.dll", SetLastError=true)]
static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid cls, IntPtr window);
[DllImport("setupapi.dll", SetLastError=true, CharSet=CharSet.Unicode)]
static extern bool SetupDiCreateDeviceInfoW(IntPtr set, string name, ref Guid cls, string description, IntPtr window, uint flags, ref DevInfo dev);
[DllImport("setupapi.dll", SetLastError=true)]
static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr set, ref DevInfo dev, uint property, byte[] data, uint size);
[DllImport("setupapi.dll", SetLastError=true)]
static extern bool SetupDiCallClassInstaller(uint function, IntPtr set, ref DevInfo dev);
[DllImport("setupapi.dll")]
static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);
[DllImport("newdev.dll", SetLastError=true, CharSet=CharSet.Unicode)]
static extern bool UpdateDriverForPlugAndPlayDevicesW(IntPtr window, string hardwareId, string inf, uint flags, out bool restart);
static void Check(bool good, string what) {
    if (!good) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error(), what + ": Windows error " + Marshal.GetLastWin32Error());
}
public static void Create(string hardwareId) {
    const uint GenerateId = 1, HardwareId = 1, Register = 0x19;
    var display = new Guid("4d36e968-e325-11ce-bfc1-08002be10318");
    IntPtr set = SetupDiCreateDeviceInfoList(ref display, IntPtr.Zero);
    Check(set != new IntPtr(-1), "SetupDiCreateDeviceInfoList");
    try {
        var dev = new DevInfo();
        dev.Size = Marshal.SizeOf(dev);
        Check(SetupDiCreateDeviceInfoW(set, "Display", ref display, null, IntPtr.Zero, GenerateId, ref dev), "SetupDiCreateDeviceInfo");
        byte[] id = System.Text.Encoding.Unicode.GetBytes(hardwareId + "\0\0");
        Check(SetupDiSetDeviceRegistryPropertyW(set, ref dev, HardwareId, id, (uint)id.Length), "the hardware id");
        Check(SetupDiCallClassInstaller(Register, set, ref dev), "DIF_REGISTERDEVICE");
    } finally { SetupDiDestroyDeviceInfoList(set); }
}
// Returns whether Windows wants a restart.
public static bool Update(string hardwareId, string inf) {
    bool restart;
    const uint Force = 1;
    Check(UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, hardwareId, inf, Force, out restart), "UpdateDriverForPlugAndPlayDevices");
    return restart;
}
'@
function Get-Device {
    return @(Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Enum\ROOT\DISPLAY' -ErrorAction SilentlyContinue |
        Where-Object { @($_.GetValue('HardwareID')) -contains $hardwareId } | ForEach-Object { "ROOT\DISPLAY\$($_.PSChildName)" })
}
$devices = @(Get-Device)
if ($devices.Count -gt 1) { throw "more than one virtual display device: $($devices -join ', ')" }
$new = $devices.Count -eq 0
if ($new) { [ClosedLid.Install]::Create($hardwareId) }
try { $restart = [ClosedLid.Install]::Update($hardwareId, $inf) } catch {
    # A device without a driver is no display: it goes again.
    if ($new) { foreach ($d in @(Get-Device)) { & $pnputil /remove-device $d | Out-Null } }
    throw
}
$device = @(Get-Device)
if ($device.Count -ne 1) { throw "no virtual display device after the install: $($device -join ', ')" }
# Windows switches a device on when it gives it its driver, also one that was
# off, so the display shows for a moment. Off and on again is also how the
# driver comes to read new settings.
# Where it is the only display (the lid is closed) it stays on: without one
# nothing of the PC can be seen from afar.
$left = & {
    . $watch -FunctionsOnly
    Add-Native
    # Looks for 10 s at most until Windows shows the new display: it may
    # change what it shows beside it then.
    $until = (Get-Date).AddSeconds(10)
    do {
        Start-Sleep -Milliseconds 500
        $displays = @(ConvertTo-Display @([ClosedLid.Native]::Attached()))
    } while (-not @($displays | Where-Object { Test-Ours $_.Name }).Count -and (Get-Date) -lt $until)
    $problem = [string](Get-PnpDevice -InstanceId $device[0]).Problem
    $leave = Get-Leave $displays $problem
    if (-not $leave) { throw "the virtual display is installed, but Windows does not show it$(if ($restart) { ': it wants a restart first' }) ($problem, attached: $(Format-Displays $displays))" }
    if ($leave -eq 'on') { return 'left on, no screen is there; a mode other than before comes with its next switching on' }
    $why = Set-Plugged $false
    if ($why) { throw "the virtual display is installed but not switched off: $why" }
    'switched off'
}
"virtual display $release on $($device[0]): ${Width}x$Height at $Hz Hz, $left (closed-lid.ps1 -Install is its watch)$(if ($restart) { '; Windows wants a restart' })"
