# closed-lid.ps1's decisions (dasio#296): the step from the attached displays,
# what counts as shown, what switching the virtual display answers, an action's
# calls (out before in), the start line -Install waits for. Windows PowerShell 5.1, CI job ps-parse.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'closed-lid.ps1') -FunctionsOnly
$v = 'Virtual Display Driver'
$rustdesk = 'USB Mobile Monitor Virtual Display'
$cases = @(
    @{ name = 'lid closed, nothing attached'; attached = @(); want = 'in' },
    @{ name = 'only the stand-in'; attached = @('WinDisc'); want = 'in' },
    @{ name = 'only the virtual one'; attached = @($v); want = '' },
    @{ name = 'only RustDesk''s virtual one counts as none'; attached = @($rustdesk); want = 'in' },
    @{ name = 'RustDesk''s beside ours'; attached = @($rustdesk, $v); want = '' },
    @{ name = 'RustDesk''s beside a real one is not ours to take out'; attached = @($rustdesk, 'AMD Radeon 760M Graphics'); want = '' },
    @{ name = 'RustDesk''s and ours beside a real one'; attached = @($rustdesk, $v, 'AMD Radeon 760M Graphics'); want = 'out' },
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
    @{ name = 'shown: only RustDesk''s'; attached = @($rustdesk); want = $false },
    @{ name = 'shown: a real one'; attached = @('AMD Radeon 760M Graphics'); want = $true }
)
foreach ($c in $shown) {
    $got = Test-Shown $c.attached
    if ($got -ne $c.want) { "FAIL $($c.name): $got (want $($c.want))"; $failed++ } else { "ok   $($c.name)" }
}
# What Windows answers when the watch switches the device, the device's state after it (its
# problem), and what the watch makes of both: only the state counts. With the lid closed Windows
# took pnputil's order to switch off its only display and kept it for its next start, and from then
# on it called every order done (songs-snv, 1.1.2027, dasio#399).
$id = 'ROOT\DISPLAY\0001'; $on = 'CM_PROB_NONE'; $off = 'CM_PROB_DISABLED'
$later = 'Windows gave no reason, it may keep the order for its next start'
$plugs = @(
    @{ name = 'plug in: on'; on = $true; said = ''; after = $on; want = ''; asked = "$id True" },
    @{ name = 'plug in: on although Windows complained'; on = $true; said = 'on already'; after = $on; want = ''; asked = "$id True" },
    @{ name = 'plug in: kept for the next start'; on = $true; said = ''; after = $off; want = "$id is not on ($off): $later"; asked = "$id True" },
    @{ name = 'plug in: refused'; on = $true; said = 'The device is not connected.'; after = $off; want = "$id is not on ($off): The device is not connected."; asked = "$id True" },
    @{ name = 'plug in: its driver does not start'; on = $true; said = ''; after = 'CM_PROB_FAILED_START'; want = "$id is not on (CM_PROB_FAILED_START): $later"; asked = "$id True" },
    @{ name = 'plug in: its state cannot be read'; on = $true; said = ''; after = { throw 'no answer' }; want = "$id is not on (unreadable: no answer): $later"; asked = "$id True" },
    @{ name = 'plug out: off'; on = $false; said = ''; after = $off; want = ''; asked = "$id False" },
    @{ name = 'plug out: kept for the next start'; on = $false; said = ''; after = $on; want = "$id is not off ($on): $later"; asked = "$id False" },
    @{ name = 'plug out: its driver does not start'; on = $false; said = ''; after = 'CM_PROB_FAILED_START'; want = "$id is not off (CM_PROB_FAILED_START): $later"; asked = "$id False" }
)
foreach ($c in $plugs) {
    $script:asked = ''
    $said = $c.said; $after = $c.after
    $got = try { Set-Virtual $c.on $id { param($device, $on) $script:asked = "$device $on"; $said } { param($device) if ($after -is [scriptblock]) { & $after } else { $after } } } catch { "threw: $($_.Exception.Message)" }
    $type = if ($null -eq $got) { 'null' } else { $got.GetType().Name }
    if ($type -ne 'String' -or $got -cne $c.want -or $script:asked -cne $c.asked) {
        "FAIL $($c.name): [$type] '$got' after '$($script:asked)' (want '$($c.want)' after '$($c.asked)')"; $failed++
    } else { "ok   $($c.name)" }
}
$script:asked = ''
$got = Set-Virtual $true '' { $script:asked = 'asked' } { $true }
if ($got -cne 'no virtual display on this PC (virtual-display.ps1 installs it)' -or $script:asked) { "FAIL plug: no device: '$got' '$($script:asked)'"; $failed++ } else { 'ok   plug: no device' }
# pnputil answers 1167 (not connected) for a device that was off when Windows started and switches
# nothing: after a start with the lid closed the PC had no display (songs-snv, 1.1.2027). CI cannot
# restart its Windows, so this looks at what the watch calls.
$calls = @([Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot 'closed-lid.ps1'), [ref]$null, [ref]$null).FindAll({ param($n) ($n -is [Management.Automation.Language.StringConstantExpressionAst] -or $n -is [Management.Automation.Language.ExpandableStringExpressionAst]) -and $n.Value -like '*pnputil*' }, $true))
if ($calls.Count) { "FAIL the watch switches with pnputil (line $($calls[0].Extent.StartLineNumber))"; $failed++ } else { 'ok   the watch does not switch with pnputil' }
# How an install leaves the virtual display: off beside a screen, on without one, and a failure
# ('') where Windows shows neither or its device has a problem (a driver that does not start would
# otherwise show only once the lid is closed).
$ours = @{ Name = 'Virtual Display Driver'; Forced = $false }; $amd = 'AMD Radeon 760M Graphics'
$leaves = @(
    @{ name = 'leave: the lid is open'; shown = @($ours, @{ Name = $amd; Forced = $false }); want = 'off' },
    @{ name = 'leave: the lid is open, ours turned off in Windows'' settings'; shown = @(, @{ Name = $amd; Forced = $false }); want = 'off' },
    @{ name = 'leave: the lid is closed, the panel is gone'; shown = @(, $ours); want = 'on' },
    @{ name = 'leave: the lid is closed, Windows forces the panel'; shown = @($ours, @{ Name = $amd; Forced = $true }); want = 'on' },
    @{ name = 'leave: Windows did not say whether it forces the panel'; shown = @($ours, @{ Name = $amd; Forced = $null }); want = 'on' },
    @{ name = 'leave: only RustDesk''s beside ours'; shown = @($ours, @{ Name = 'USB Mobile Monitor Virtual Display'; Forced = $false }); want = 'on' },
    @{ name = 'leave: the lid is closed and ours does not show'; shown = @(, @{ Name = $amd; Forced = $true }); want = '' },
    @{ name = 'leave: nothing shows'; shown = @(); want = '' },
    @{ name = 'leave: the lid is open and its driver does not start'; shown = @(, @{ Name = $amd; Forced = $false }); problem = 'CM_PROB_FAILED_START'; want = '' }
)
foreach ($c in $leaves) {
    $got = Get-Leave @($c.shown | ForEach-Object { [pscustomobject]$_ }) $(if ($c.problem) { $c.problem } else { 'CM_PROB_NONE' })
    if ($got -isnot [string] -or $got -cne $c.want) { "FAIL $($c.name): '$got' (want '$($c.want)')"; $failed++ } else { "ok   $($c.name)" }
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
    @{ name = 'watch: ours comes in beside RustDesk''s, once'; looks = @(@($rustdesk), @($rustdesk), @($rustdesk, $v), @($rustdesk, $v)); want = '-,in,-,-' },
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
# (mbc, dasio#360). Entries as Attached() gives them: the status of each
# active target, 0x1 = in use, 0x11 = in use and forced by the system.
function New-Attached([string]$Name, [uint32[]]$Targets, [double]$Hz) { return [pscustomobject]@{ Name = $Name; Targets = $Targets; Hz = $Hz } }
$panel = 'AMD Radeon (TM) Graphics'
$no = ' (forced by Windows, no monitor)'; $silent = ' (Windows did not say whether it is forced)'
$select = @(
    @{ name = 'select: a real panel'; attached = @((New-Attached $panel @(1))); want = $panel; step = ''; log = $panel },
    @{ name = 'select: a panel forced by the system is no display'; attached = @((New-Attached $panel @(0x11))); want = ''; step = 'in'; log = "$panel$no" },
    @{ name = 'select: forced since the boot'; attached = @((New-Attached $panel @(0x5))); want = ''; step = 'in'; log = "$panel$no" },
    @{ name = 'select: forced for its path'; attached = @((New-Attached $panel @(0x9))); want = ''; step = 'in'; log = "$panel$no" },
    @{ name = 'select: only forcible (0x2) is a real one'; attached = @((New-Attached $panel @(0x3))); want = $panel; step = ''; log = $panel },
    @{ name = 'select: a clone with one real target'; attached = @((New-Attached $panel @(0x11, 1))); want = $panel; step = ''; log = $panel },
    @{ name = 'select: a clone, both forced'; attached = @((New-Attached $panel @(0x11, 0x5))); want = ''; step = 'in'; log = "$panel$no" },
    @{ name = 'select: the virtual one beside a forced panel stays'; attached = @((New-Attached $panel @(0x11)), (New-Attached $v @(1))); want = $v; step = ''; log = "$panel$no, $v" },
    @{ name = 'select: the virtual one counts whatever its mark'; attached = @((New-Attached $v @(0x11))); want = $v; step = ''; log = "$v$no" },
    @{ name = 'select: the lid opened again'; attached = @((New-Attached $panel @(1)), (New-Attached $v @(1))); want = "$panel,$v"; step = 'out'; log = "$panel, $v" },
    @{ name = 'select: Windows did not say, only RustDesk''s'; attached = @((New-Attached $rustdesk @())); want = $rustdesk; step = 'in'; log = $rustdesk },
    @{ name = 'select: nothing attached'; attached = @(); want = ''; step = 'in'; log = '' },
    @{ name = 'select: the log says the rate'; attached = @((New-Attached $v @(1) 165), (New-Attached $panel @(0x11) 59.94)); want = $v; step = ''; log = "$v at 165 Hz, $panel at 59.9 Hz$no" },
    @{ name = 'select: Windows did not say, a panel beside the virtual one'; attached = @((New-Attached $panel @()), (New-Attached $v @())); unknown = $true; log = "$panel$silent, $v" },
    @{ name = 'select: Windows did not say, only the virtual one'; attached = @((New-Attached $v @())); want = $v; step = ''; log = $v },
    @{ name = 'select: Windows did not say, only the stand-in'; attached = @((New-Attached 'WinDisc' @())); want = 'WinDisc'; step = 'in'; log = 'WinDisc' }
)
foreach ($c in $select) {
    $displays = @(ConvertTo-Display $c.attached)
    $unknown = Test-Unknown $displays
    $names = @(Select-Shown $displays)
    $step = Get-Step $names
    $log = Format-Displays $displays
    $good = $unknown -eq [bool]$c.unknown -and $log -ceq $c.log
    if (-not $c.unknown) { $good = $good -and ($names -join ',') -ceq $c.want -and $step -ceq $c.step }
    if ($good) { "ok   $($c.name)" } else {
        "FAIL $($c.name): '$($names -join ',')', step '$step', unknown $unknown, log '$log' (want '$($c.want)', '$($c.step)', $([bool]$c.unknown), '$($c.log)')"; $failed++
    }
}
# The Windows calls compile, the structures have Windows' sizes, and where a
# display is attached and Windows answers, each has the status of a target in use.
Add-Native
$sizes = "$([Runtime.InteropServices.Marshal]::SizeOf([type][ClosedLid.Native+PathInfo])) $([Runtime.InteropServices.Marshal]::SizeOf([type][ClosedLid.Native+SourceName]))"
if ($sizes -ne '72 84') { "FAIL native: the structures are $sizes bytes (Windows wants 72 84)"; $failed++ } else { "ok   native: the structures' sizes" }
$here = @([ClosedLid.Native]::Attached())
$e = [ClosedLid.Native]::QueryError
$odd = @($here | Where-Object { $_.Device -notlike '\\.\*' -or -not $_.Name -or ($e -eq 0 -and (-not $_.Targets.Count -or @($_.Targets | Where-Object { -not ($_ -band 1) }).Count)) })
$text = "$($here.Count) attached here, Windows error $e, targets $(@($here | ForEach-Object { $_.Targets | ForEach-Object { '0x{0:x}' -f $_ } }) -join ' '): $(Format-Displays @(ConvertTo-Display $here))"
if ($odd.Count) { "FAIL native: $($odd.Count) entries without a device, a name or a target in use; $text"; $failed++ } else { "ok   native: $text" }
# 2 after the plugs: no device, and no pnputil.
$all = $cases.Count + $shown.Count + $plugs.Count + 2 + $leaves.Count + $runs.Count + $acts.Count + $starts.Count + 2 + $lines.Count + 1 + $select.Count + 2
if ($failed) { throw "$failed of $all cases failed" }
"all $all cases passed"
