# closed-lid.ps1's decision from the attached displays (dasio#296). Windows PowerShell 5.1, CI job ps-parse.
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
if ($failed) { throw "$failed of $($cases.Count) cases failed" }
"all $($cases.Count) cases passed"
