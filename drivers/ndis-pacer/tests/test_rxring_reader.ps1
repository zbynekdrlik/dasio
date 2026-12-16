# Tests of scripts/rxring-reader.ps1 on a ring made by hand in plain memory,
# laid out as core/rx_ring.h says (dasio#27). Windows PowerShell 5.1 (CI:
# pacer-core, Windows).
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "..\scripts\rxring-reader.ps1")
$M = [Runtime.InteropServices.Marshal]

$script:failed = 0
$script:checks = 0
function Equal($got, $want, [string]$what) {
    $script:checks++
    if ($got -ne $want) { $script:failed++; Write-Output "FAIL: $what is $got, not $want" }
}
function Throws([scriptblock]$block, [string]$want, [string]$what) {
    $script:checks++
    try { & $block | Out-Null } catch {
        if ($_.Exception.ToString() -notlike "*$want*") { $script:failed++; Write-Output "FAIL ($($_.Exception.Message)): $what" }
        return
    }
    $script:failed++
    Write-Output "FAIL (no error): $what"
}

$slots = 64
$bytes = 4096 + $slots * 2048
$mem = $M::AllocHGlobal($bytes)
function Reset-Ring([long]$At) {
    $M::Copy((New-Object byte[] $bytes), 0, $mem, $bytes)
    $M::Copy([Text.Encoding]::ASCII.GetBytes("DRXR"), 0, $mem, 4)
    $M::WriteInt32($mem, 4, 1)
    $M::WriteInt32($mem, 8, $slots)
    $M::WriteInt32($mem, 12, 2048)
    $M::WriteInt32($mem, 16, 4096)
    $M::WriteInt64($mem, 64, $At)
    $M::WriteInt64($mem, 128, $At)
}
function Add-Frame([long]$Time, [int]$Port, [int]$Length, [int]$Skew = 0, [int]$Cut = 0) {
    $n = $M::ReadInt64($mem, 64)
    $at = 4096 + ($n % $slots) * 2048
    $M::WriteInt64($mem, $at, $Time)
    $M::Copy([BitConverter]::GetBytes([uint16]$Port), 0, [IntPtr]($mem.ToInt64() + $at + 18), 2)
    $M::WriteInt16($mem, $at + 20, 42)
    $M::WriteInt16($mem, $at + 22, $Length)
    $M::WriteInt16($mem, $at + 24, 42 + $Length - $Cut)
    $M::WriteInt32($mem, $at + 28, $n + $Skew)
    $M::WriteInt64($mem, 64, $n + 1)
}

try {
    # Two ports, over the ring's end (the first frame is number 62).
    Reset-Ring 62
    $r = New-Object DasioRxReader $mem, $bytes
    Add-Frame 1000 40000 100
    Add-Frame 1500 50001 200
    Add-Frame 4000 40000 100
    Add-Frame 5000 40000 100
    Equal $r.Drain(6000) 4 "the frames of the first read"
    Equal $M::ReadInt64($mem, 128) 66 "the tail given back"
    Equal $r.Frames 4 "Frames"
    Equal $r.BadSequence 0 "BadSequence"
    Equal $r.BadSlot 0 "BadSlot"
    Equal $r.Ports.Count 2 "the ports seen"
    Equal $r.Ports[40000].Frames 3 "port 40000's frames"
    Equal $r.Ports[40000].PayloadBytes 300 "port 40000's bytes"
    Equal $r.Ports[40000].Lengths[100] 3 "port 40000's frames of 100 bytes"
    Equal $r.Ports[40000].Lengths.Count 1 "port 40000's lengths"
    Equal $r.Ports[40000].GapMax 3000 "port 40000's longest gap"
    Equal $r.Ports[40000].AgeMax 5000 "port 40000's oldest frame"
    Equal $r.Ports[40000].AgeSum 8000 "port 40000's ages"
    Equal $r.Ports[50001].Frames 1 "a port above 32767"
    Equal $r.Drain(7000) 0 "a read with nothing new"

    # The gap goes on over two reads; a time that goes back is counted.
    Add-Frame 9500 40000 100
    Add-Frame 9400 40000 100
    Equal $r.Drain(9600) 2 "the second read"
    Equal $r.Ports[40000].GapMax 4500 "the gap over two reads"
    Equal $r.Ports[40000].TimeBack 1 "TimeBack"
    Equal $r.MaxWaiting 4 "MaxWaiting"

    # A wrong number and a frame longer than its slot.
    Add-Frame 9700 40000 100 1
    Add-Frame 9800 40000 2000
    [void]$r.Drain(9900)
    Equal $r.BadSequence 1 "a slot with another number"
    Equal $r.BadSlot 1 "a frame longer than its slot"
    Add-Frame 9850 40000 100 0 1
    [void]$r.Drain(9900)
    Equal $r.BadSlot 2 "a payload past its frame's end"

    # The live reads: the time bound, and the stop on a detached ring.
    Add-Frame 1 40000 100
    $took = $r.Run(1)
    Equal ($took -ge 1 -and $took -lt 5) $true "Run(1)'s $took s"
    Equal $M::ReadInt64($mem, 128) $M::ReadInt64($mem, 64) "Run's tail"
    Add-Frame 2 40000 100
    Equal $r.DrainNow() 1 "DrainNow"
    Equal ($r.Ports[40000].AgeMax -gt 9900) $true "DrainNow's own time"
    Equal $r.Detached $false "attached"
    $M::WriteInt32($mem, 256, 1)
    Equal $r.Detached $true "detached"
    $took = $r.Run(30)
    Equal ($took -lt 1) $true "Run(30) on a detached ring: $took s"

    # A full ring is read whole; more than a ring is refused.
    Reset-Ring 0
    $r = New-Object DasioRxReader $mem, $bytes
    for ($i = 0; $i -lt $slots; $i++) { Add-Frame (100 * $i) 40000 10 }
    Equal $r.Drain(6400) $slots "a full ring"
    $M::WriteInt64($mem, 64, 2 * $slots + 1)
    Throws { $r.Drain(6500) } "does not fit tail" "a head more than a ring ahead"
    $M::WriteInt64($mem, 64, 1)
    Throws { $r.Drain(6500) } "does not fit tail" "a head behind the tail"

    # Headers that are not a ring.
    Throws { New-Object DasioRxReader $mem, 4095 } "no header page" "less than a page"
    Throws { New-Object DasioRxReader $mem, ($bytes - 1) } "64 slots in" "slots past the memory"
    foreach ($bad in (0, 1), (4, 2), (12, 1024), (16, 64)) {
        Reset-Ring 0
        $M::WriteInt32($mem, $bad[0], $bad[1])
        Throws { New-Object DasioRxReader $mem, $bytes } "not a ring this script reads" "header offset $($bad[0]) = $($bad[1])"
    }
    foreach ($bad in 32, 100, 8192) {
        Reset-Ring 0
        $M::WriteInt32($mem, 8, $bad)
        Throws { New-Object DasioRxReader $mem, $bytes } "a ring of $bad slots" "$bad slots"
    }
} finally {
    $M::FreeHGlobal($mem)
}
Write-Output "$script:checks checks, $script:failed failed"
if ($script:failed) { exit 1 }
