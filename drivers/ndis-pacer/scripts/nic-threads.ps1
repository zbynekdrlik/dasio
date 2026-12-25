# dasio NDIS filter: which priority install.ps1 gives the card's own threads
# (dasio#24). Dot-sourced by install.ps1 (tests/test_nic_threads.ps1 tests it).

# Whether the driver of the service $Service names the NetAdapterCx library
# in its file (UTF-16). A card without a driver service has none.
function Test-NetAdapterCx([string]$Service) {
    if (-not $Service) { return $false }
    $image = (Get-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Services\$Service").ImagePath -replace "^\\\?\?\\", "" -replace "^\\SystemRoot\\", "" -replace "^%SystemRoot%\\", ""
    if (-not [IO.Path]::IsPathRooted($image)) { $image = Join-Path $env:SystemRoot $image }
    return [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($image)).Contains("NetAdapterCx")
}

# The priority to write now, -1 for none (the driver then keeps running).
#   $Asked  install.ps1's -NicThreadPriority, -1 when not given
#   $Kept   the value an earlier install left, $null for none
#   $Cx     whether the card's driver is a NetAdapterCx one
#   $Driver its name, for the error
# A NetAdapterCx card nobody chose a value for gets 16: at Windows' own 8 an
# app's sound threads push the card's off their CPU (mbc: 802 us at worst,
# 120 us at 16). Any other driver completes sends inside the sender's
# thread, so a value for it is refused, an earlier one too.
function Get-NicThreadPriority([int]$Asked, $Kept, [bool]$Cx, [string]$Driver) {
    $write = $Asked
    if ($Asked -lt 0 -and $null -eq $Kept -and $Cx) { $write = 16 }
    $holds = if ($write -ge 0) { $write } else { [int]$Kept }
    if ($holds -gt 0 -and -not $Cx) {
        throw "$Driver is no NetAdapterCx driver: NicThreadPriority $holds is not for it (-NicThreadPriority 0 turns it off); nothing changed"
    }
    return $write
}
