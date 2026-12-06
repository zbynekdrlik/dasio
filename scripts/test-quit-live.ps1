# quit-live.ps1 against fake Live windows (dasio#28): a window that closes, one that answers the close with a
# "Save changes?" dialog, one that ignores the close, and none at all. Windows PowerShell 5.1, CI job ps-parse.
$ErrorActionPreference = 'Stop'
$quit = Join-Path $PSScriptRoot 'quit-live.ps1'
$failed = 0

function Start-Fake([string]$title, [string]$onClose) {
    $code = @"
Add-Type -AssemblyName System.Windows.Forms
`$f = New-Object System.Windows.Forms.Form
`$f.Text = '$title'
`$f.Add_FormClosing({ param(`$s, `$e)
    if ('$onClose' -eq 'dialog') { `$e.Cancel = `$true; [void][System.Windows.Forms.MessageBox]::Show('Save changes?', 'Live') }
    elseif ('$onClose' -eq 'ignore') { `$e.Cancel = `$true }
})
[System.Windows.Forms.Application]::Run(`$f)
"@
    $p = Start-Process powershell -ArgumentList '-NoProfile', '-Command', $code -PassThru
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        $p.Refresh()
        if ($p.MainWindowHandle -ne 0) { return $p }
        Start-Sleep -Milliseconds 200
    }
    throw "the fake window '$title' did not show within 30 s"
}

function Check([string]$name, [int]$wantCode, [bool]$wantAlive, $p, [string]$title, [int]$timeout = 10, [string]$image = 'powershell') {
    $out = & powershell -NoProfile -ExecutionPolicy Bypass -File $quit -Title $title -Image $image -TimeoutSec $timeout
    $got = $LASTEXITCODE
    $out | ForEach-Object { "  $_" }
    $alive = if ($p) { -not $p.HasExited } else { $false }
    if ($got -ne $wantCode -or $alive -ne $wantAlive) {
        "FAIL $name : exit $got (want $wantCode), alive $alive (want $wantAlive)"
        $script:failed++
    } else { "ok   $name" }
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }
}

$id = [guid]::NewGuid().ToString('N').Substring(0, 8)

Check 'no matching window: nothing to quit' 0 $false $null "NoSuchLive-$id"

$t = "Fake1-$id - Ableton Live 12 Suite"
Check 'a window that closes exits 0' 0 $false (Start-Fake $t 'close') $t

$t = "Fake2-$id - Ableton Live 12 Suite"
Check 'a save dialog stops with 2 and nothing is killed' 2 $true (Start-Fake $t 'dialog') $t

$t = "Fake4-$id - Ableton Live 12 Suite"
Check 'a matching title of another image (a browser tab) is left alone' 0 $true (Start-Fake $t 'close') $t 10 'Ableton Live*'

$t = "Fake3-$id - Ableton Live 12 Suite"
Check 'a window that ignores the close fails with 1 and is not killed' 1 $true (Start-Fake $t 'ignore') $t 3

if ($failed -gt 0) { throw "$failed quit-live case(s) failed" }
'all quit-live cases passed'
# The last case's child exit code (1) would otherwise become this script's exit code in CI.
exit 0
