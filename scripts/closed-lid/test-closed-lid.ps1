# closed-lid.ps1's decisions (dasio#296): the step from the attached displays,
# what counts as shown, the plug-in over stale interface entries, an action's
# calls (out before in), the start line -Install waits for. Windows PowerShell 5.1, CI job ps-parse.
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
    @{ name = 'watch: a plug-in that shows nothing is tried again after 10 min, 3 times at most'; looks = @(1..1000 | ForEach-Object { , @() }); want = 'in@1,stuck@31,in@301,stuck@331,in@601,stuck@631' },
    @{ name = 'watch: a display shown after the 3 tries counts them from 0 again'; looks = (@(1..701 | ForEach-Object { , @() }) + , @($v) + @(1..340 | ForEach-Object { , @() })); want = 'in@1,stuck@31,in@301,stuck@331,in@601,stuck@631,in@703,stuck@733,in@1003,stuck@1033' },
    @{ name = 'watch: a refused plug-in is tried again after 1 min, then every 10 min'; refused = $true; looks = @(1..700 | ForEach-Object { , @() }); want = 'in@1,in@31,in@331,in@631' },
    @{ name = 'watch: a shown display ends the wait after a refused plug-in'; refused = $true; looks = @(@(), @(), @(), @($v), @(), @()); want = '-,in,-,-,-,in' },
    @{ name = 'watch: out only after 15 looks with a real display'; looks = @(1..15 | ForEach-Object { , @($v, $r) }); want = ((@('-') * 14) + 'out' -join ',') },
    @{ name = 'watch: one look without the real display restarts the 30 s'; looks = (@(1..10 | ForEach-Object { , @($v, $r) }) + , @($v) + @(1..14 | ForEach-Object { , @($v, $r) })); want = ((@('-') * 25) -join ',') }
)
foreach ($c in $runs) {
    $st = @{ want = ''; seen = 0; pluggedAt = $null; tries = 0; failedAt = $null; fails = 0; waitLogged = $false }
    $got = @()
    for ($i = 0; $i -lt $c.looks.Count; $i++) {
        $now = $t0.AddSeconds(2 * $i)
        $a = Step-Watch $st @($c.looks[$i]) $now 2
        # The plug-in as the loop records it: worked, or refused by Windows.
        Complete-Plug $st $a $(if ($c.refused) { 'Windows error 2 on x' } else { '' }) $now
        $got += $(if ($a) { $a } else { '-' })
    }
    # A long run is compared as its actions with their look number.
    if ($c.want -match '@') { $got = @(for ($i = 0; $i -lt $got.Count; $i++) { if ($got[$i] -ne '-') { "$($got[$i])@$i" } }) }
    if (($got -join ',') -ne $c.want) { "FAIL $($c.name): $($got -join ',') (want $($c.want))"; $failed++ } else { "ok   $($c.name)" }
}
# An action's plug calls in order ($true = in, $false = out) and its log text.
$acts = @(
    @{ name = 'act: in takes one out first'; act = 'in'; out = ''; calls = 'False,True'; why = ''; first = ' (one out first: call ok)' },
    @{ name = 'act: in after a refused take-out'; act = 'in'; out = 'Windows error 2 on x'; calls = 'False,True'; why = ''; first = ' (one out first: refused, Windows error 2 on x)' },
    @{ name = 'act: out is one call'; act = 'out'; out = ''; calls = 'False'; why = ''; first = '' },
    @{ name = 'act: a refused out'; act = 'out'; out = 'Windows error 5 on x'; calls = 'False'; why = 'Windows error 5 on x'; first = '' }
)
foreach ($c in $acts) {
    $script:calls = @()
    $out = $c.out
    $d = Invoke-Act $c.act { param($on) $script:calls += $on; if ($on) { '' } else { $out } }
    if (($script:calls -join ',') -ne $c.calls -or $d.why -cne $c.why -or $d.first -cne $c.first) {
        "FAIL $($c.name): calls $($script:calls -join ','), why '$($d.why)', first '$($d.first)' (want $($c.calls), '$($c.why)', '$($c.first)')"; $failed++
    } else { "ok   $($c.name)" }
}
# The start line -Install waits for: that pid, written since the install.
$since = [datetime]::SpecifyKind((Get-Date '2026-12-17 12:00:10'), 'Utc')
$starts = @(
    @{ name = 'started: that pid since the install'; lines = @('2026-12-17T12:00:12Z watch started (pid 3432) as PC\u, attached: x'); want = $true },
    @{ name = 'started: a second before the install (log times are whole seconds)'; lines = @('2026-12-17T12:00:09Z watch started (pid 3432) as PC\u, attached: '); want = $true },
    @{ name = 'started: another pid'; lines = @('2026-12-17T12:00:12Z watch started (pid 3433) as PC\u, attached: x'); want = $false },
    @{ name = 'started: that pid, an older start'; lines = @('2026-12-16T09:00:00Z watch started (pid 3432) as PC\u, attached: x'); want = $false },
    @{ name = 'started: no start line'; lines = @('2026-12-17T12:00:12Z virtual display in (one out first: call ok), attached before: '); want = $false },
    @{ name = 'started: no log'; lines = @(); want = $false },
    @{ name = 'started: a time in another culture is skipped'; lines = @('2026-12-17T12.00.12Z watch started (pid 3432) as PC\u, attached: x'); want = $false }
)
foreach ($c in $starts) {
    $got = Test-Started $c.lines 3432 $since
    if ($got -ne $c.want) { "FAIL $($c.name): $got (want $($c.want))"; $failed++ } else { "ok   $($c.name)" }
}
# A start line written on a PC whose culture puts '.' between the hours
# and minutes (fi-FI) is still found: the stamp ignores the culture.
$fi = [Globalization.CultureInfo]'fi-FI'
$t = [datetime]::SpecifyKind((Get-Date '2026-12-17 12:00:12'), 'Utc')
$written = & { [Threading.Thread]::CurrentThread.CurrentCulture = $fi; [Threading.Thread]::CurrentThread.CurrentCulture.Name; Format-LogTime $t }
$culture, $stamp = $written
$found = Test-Started @('2026-12-17T12.00.11Z watch started (pid 3432) as PC\u, attached: x', "$stamp watch started (pid 3432) as PC\u, attached: x") 3432 $since
if ($culture -ne 'fi-FI' -or $stamp -cne '2026-12-17T12:00:12Z' -or -not $found) { "FAIL started: a fi-FI stamp after a line in another culture: culture $culture, stamp '$stamp', found $found"; $failed++ } else { "ok   started: a fi-FI stamp after a line in another culture" }
# A local time would be an hour off the log's UTC times on a CET PC.
try { [void](Test-Started @() 3432 ([datetime]::SpecifyKind($since, 'Local'))); "FAIL started: a local time is refused: no error"; $failed++ } catch { "ok   started: a local time is refused" }
# Which processes -Install and -Remove end as a running watch.
$p = 'C:\Program Files\dasio\closed-lid\closed-lid.ps1'
$lines = @(
    @{ line = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$p`""; want = $true },
    @{ line = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File $p"; want = $true },
    @{ line = "powershell.exe -File `"$p`" -EveryS 5"; want = $true },
    @{ line = 'powershell.exe -File C:\ProgramData\dasio\tools\closed-lid-0.1.220.ps1'; want = $true },
    @{ line = "powershell.exe -File `"$p`" -Install"; want = $false },
    @{ line = "powershell.exe -File `"$p`" -Remove"; want = $false },
    @{ line = "powershell.exe -File `"$p`" -Unplug"; want = $false },
    @{ line = 'powershell.exe -File C:\dasio\scripts\closed-lid\test-closed-lid.ps1'; want = $false },
    @{ line = 'powershell.exe -NoProfile -Command Get-Process'; want = $false }
)
foreach ($c in $lines) {
    $got = Test-WatchLine $c.line
    if ($got -ne $c.want) { "FAIL watch line: $($c.line) -> $got (want $($c.want))"; $failed++ } else { "ok   watch line $($c.want): $($c.line)" }
}
# A failed plug-in starts no wait; a working one does and counts a try.
$st = @{ pluggedAt = $null; tries = 0; failedAt = $null; fails = 0; waitLogged = $true }
Complete-Plug $st 'in' 'Windows error 2 on x' $t0
$okFail = ($null -eq $st.pluggedAt -and $st.tries -eq 0 -and $st.failedAt -eq $t0 -and $st.fails -eq 1)
Complete-Plug $st 'out' 'Windows error 2 on x' $t0.AddSeconds(1)
$okOut = ($null -eq $st.pluggedAt -and $st.tries -eq 0 -and $st.failedAt -eq $t0 -and $st.fails -eq 1)
Complete-Plug $st 'in' '' $t0.AddSeconds(2)
$okIn = ($st.pluggedAt -eq $t0.AddSeconds(2) -and $st.tries -eq 1 -and -not $st.waitLogged -and $null -eq $st.failedAt -and $st.fails -eq 0)
if ($okFail -and $okOut -and $okIn) { "ok   plug bookkeeping" } else { "FAIL plug bookkeeping: failed $okFail, out $okOut, in $okIn"; $failed++ }
# Which attached displays count: a panel Windows only forces (the lid closed,
# no monitor answers) has no vertical blank, and Ableton draws nothing on it
# (mbc, dasio#360).
function New-Display([string]$Name, [bool]$Forced) { return [pscustomobject]@{ Name = $Name; Forced = $Forced } }
$panel = 'AMD Radeon (TM) Graphics'
$select = @(
    @{ name = 'select: a real panel'; displays = @((New-Display $panel $false)); want = $panel; step = ''; log = $panel },
    @{ name = 'select: a forced panel is no display'; displays = @((New-Display $panel $true)); want = ''; step = 'in'; log = "$panel (forced by Windows, no monitor)" },
    @{ name = 'select: the virtual one beside a forced panel stays'; displays = @((New-Display $panel $true), (New-Display $v $false)); want = $v; step = ''; log = "$panel (forced by Windows, no monitor), $v" },
    @{ name = 'select: the virtual one counts whatever its mark'; displays = @((New-Display $v $true)); want = $v; step = ''; log = "$v (forced by Windows, no monitor)" },
    @{ name = 'select: the lid opened again'; displays = @((New-Display $panel $false), (New-Display $v $false)); want = "$panel,$v"; step = 'out'; log = "$panel, $v" },
    @{ name = 'select: nothing attached'; displays = @(); want = ''; step = 'in'; log = '' }
)
foreach ($c in $select) {
    $names = @(Select-Shown $c.displays)
    $step = Get-Step $names
    $log = Format-Displays $c.displays
    if (($names -join ',') -cne $c.want -or $step -cne $c.step -or $log -cne $c.log) {
        "FAIL $($c.name): '$($names -join ',')', step '$step', log '$log' (want '$($c.want)', '$($c.step)', '$($c.log)')"; $failed++
    } else { "ok   $($c.name)" }
}
# The Windows calls compile, and one real call answers with entries that have
# a device name and a mark.
Add-Native
$sizes = "$([Runtime.InteropServices.Marshal]::SizeOf([type][ClosedLid.Native+PathInfo])) $([Runtime.InteropServices.Marshal]::SizeOf([type][ClosedLid.Native+SourceName]))"
if ($sizes -ne '72 84') { "FAIL native: the structures are $sizes bytes (Windows wants 72 84)"; $failed++ } else { "ok   native: the structures' sizes" }
$here = @([ClosedLid.Native]::Attached())
$odd = @($here | Where-Object { $_.Device -notlike '\\.\*' -or -not $_.Name -or $_.Forced -isnot [bool] })
if ($odd.Count) { "FAIL native: $($odd.Count) of $($here.Count) entries without a device, a name or a mark"; $failed++ } else { "ok   native: $($here.Count) attached here: $(Format-Displays $here)" }
$all = $cases.Count + $shown.Count + $plugs.Count + $runs.Count + $acts.Count + $starts.Count + 2 + $lines.Count + 1 + $select.Count + 2
if ($failed) { throw "$failed of $all cases failed" }
"all $all cases passed"
