# dasio#26: wake a dasio PC from a full shutdown by a magic packet (Wake-on-LAN). A PC that hangs in a warm
# restart (FOH at its RAM's EXPO speed) restarts as `shutdown /s` plus this, sent from another PC on its LAN.
# The MAC and the broadcast address are arguments: no site data here.
param(
  [Parameter(Mandatory = $true)][string]$Mac,
  [string]$Broadcast = '255.255.255.255'
)
$ErrorActionPreference = 'Stop'

$bytes = [byte[]]($Mac -split '[-:]' | ForEach-Object { [Convert]::ToByte($_, 16) })
if ($bytes.Count -ne 6) { throw "not a MAC address: $Mac" }
$packet = [byte[]](,0xFF * 6) + ($bytes * 16)
$udp = New-Object Net.Sockets.UdpClient
try {
  $udp.EnableBroadcast = $true
  foreach ($port in 7, 9) { [void]$udp.Send($packet, $packet.Length, $Broadcast, $port) }
} finally {
  $udp.Close()
}
"$((Get-Date).ToUniversalTime().ToString('HH:mm:ss'))Z magic packet sent to $Mac via $Broadcast (ports 7, 9)"
