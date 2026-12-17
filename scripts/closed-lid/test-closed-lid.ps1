# closed-lid.ps1's decisions (dasio#296): the step from the attached displays,
# what counts as shown, and the plug-in over stale interface entries. Windows PowerShell 5.1, CI job ps-parse.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'closed-lid.ps1') -FunctionsOnly
$v = 'USB Mobile Monitor Virtual Display'
$cases = @(
    @{ name = 'lid closed, nothing attached'; attached = @(); want = 'in' },
    @{ name = 'only the stand-in'; attached = @('WinDisc'); want = 'in' },
    @{ name = 'only the virtual one'; attached = @($v); want = '' },
    @{ name = 'only a real one'; attached = @('AMD Radeon 760M Graphics'); want = '' },
    @{ name = 'the lid opened'; attached = @($v, 'AMD Radeon 760M Graphics'); want = 'out' },
    @{ name = 'the stand-in beside the virtual one'; attached = @('WinDisc', $v); want = '' },
    @{ name = 'the stand-in beside a real one'; attached = @('WinDisc', 'AMD Radeon 760M Graphics'); want = '' },
    @{ name = 'two real ones'; attached = @('AMD Radeon 760M Graphics', 'NVIDIA GeForce RTX 4060 Laptop GPU'); want = '' }
)
$failed = 0
foreach ($c in $cases) {
    $got = Get-Step $c.attached
    if ($got -cne $c.want) { "FAIL $($c.name): '$got' (want '$($c.want)')"; $failed++ } else { "ok   $($c.name)" }
}
$shown = @(
    @{ name = 'shown: nothing'; attached = @(); want = $false },
    @{ name = 'shown: only the stand-in'; attached = @('WinDisc'); want = $false },
    @{ name = 'shown: the virtual one'; attached = @($v); want = $true },
    @{ name = 'shown: a real one'; attached = @('AMD Radeon 760M Graphics'); want = $true }
)
foreach ($c in $shown) {
    $got = Test-Shown $c.attached
    if ($got -ne $c.want) { "FAIL $($c.name): $got (want $($c.want))"; $failed++ } else { "ok   $($c.name)" }
}
# Fake interface entries: a path's answer is its Windows error (0 = it took the call).
$plugs = @(
    @{ name = 'plug: a stale entry, then the live one'; answers = [ordered]@{ s = 2; live = 0 }; want = ''; tried = 's,live' },
    @{ name = 'plug: the live one first'; answers = [ordered]@{ live = 0; s = 2 }; want = ''; tried = 'live' },
    @{ name = 'plug: every entry stale'; answers = [ordered]@{ a = 2; b = 5 }; want = 'Windows error 2 on a; Windows error 5 on b'; tried = 'a,b' },
    @{ name = 'plug: no driver'; answers = [ordered]@{}; want = 'no usbmmidd virtual display driver (RustDesk installs it)'; tried = '' }
)
foreach ($c in $plugs) {
    $script:tried = @()
    $answers = $c.answers
    $got = Set-Virtual $true @($answers.Keys) { param($path, $on) $script:tried += $path; $answers[$path] }
    $type = if ($null -eq $got) { 'null' } else { $got.GetType().Name }
    if ($type -ne 'String' -or $got -cne $c.want -or ($script:tried -join ',') -ne $c.tried) {
        "FAIL $($c.name): [$type] '$got' after $($script:tried -join ',') (want '$($c.want)' after $($c.tried))"; $failed++
    } else { "ok   $($c.name)" }
}
# The watch over time: one look every 2 s, each sequence from a fresh state.
# A step is the attached displays of one look, then the action wanted ('-' = none).
$t0 = Get-Date '2026-12-17 12:00:00'
$r = 'AMD Radeon 760M Graphics'
$runs = @(
    @{ name = 'watch: in after two empty looks'; looks = @(@(), @()); want = '-,in' },
    @{ name = 'watch: a short empty look passes by'; looks = @(@(), @($r), @(), @($r)); want = '-,-,-,-' },
    @{ name = 'watch: no second plug-in while nothing shows, stuck once after 60 s'; looks = (@(1..2 | ForEach-Object { , @() }) + @(1..40 | ForEach-Object { , @() })); want = ('-,in,' + ((@('-') * 29) + 'stuck' + (@('-') * 10) -join ',')) },
    @{ name = 'watch: a shown display ends the wait, the next empty looks plug in again'; looks = @(@(), @(), @($v), @(), @()); want = '-,in,-,-,in' },
    @{ name = 'watch: out only after 15 looks with a real display'; looks = @(1..15 | ForEach-Object { , @($v, $r) }); want = ((@('-') * 14) + 'out' -join ',') },
    @{ name = 'watch: one look without the real display restarts the 30 s'; looks = (@(1..10 | ForEach-Object { , @($v, $r) }) + , @($v) + @(1..14 | ForEach-Object { , @($v, $r) })); want = ((@('-') * 25) -join ',') }
)
foreach ($c in $runs) {
    $st = @{ want = ''; seen = 0; pluggedAt = $null; waitLogged = $false }
    $got = @()
    for ($i = 0; $i -lt $c.looks.Count; $i++) {
        $now = $t0.AddSeconds(2 * $i)
        $a = Step-Watch $st @($c.looks[$i]) $now 2
        # A plug-in that worked, as the loop records it.
        if ($a -eq 'in') { $st.pluggedAt = $now; $st.waitLogged = $false }
        $got += $(if ($a) { $a } else { '-' })
    }
    if (($got -join ',') -ne $c.want) { "FAIL $($c.name): $($got -join ',') (want $($c.want))"; $failed++ } else { "ok   $($c.name)" }
}
$all = $cases.Count + $shown.Count + $plugs.Count + $runs.Count
if ($failed) { throw "$failed of $all cases failed" }
"all $all cases passed"
