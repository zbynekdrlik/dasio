# quit-mixer.ps1 against fake mixers (dasio#410): one that ends when it is told, with a child of the same name, one
# that answers and stays, one whose page does not answer, and none at all. Windows PowerShell 5.1, CI job ps-parse.
$ErrorActionPreference = 'Stop'
$quit = Join-Path $PSScriptRoot 'quit-mixer.ps1'
$failed = 0
$dir = Join-Path ([IO.Path]::GetTempPath()) ('quit-mixer-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory $dir | Out-Null

# A program of its own name: a copy of PowerShell. It says its port in a file, answers one POST and then does as told.
function Start-Fake([string]$name, [string]$onStop) {
    $exe = Join-Path $dir "$name.exe"
    Copy-Item (Join-Path $PSHOME 'powershell.exe') $exe
    $port = Join-Path $dir "$name.port"; $asked = Join-Path $dir "$name.asked"
    $code = @"
`$child = if ('$onStop' -eq 'end') { Start-Process '$exe' -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile', '-Command', 'Start-Sleep 60' }
`$l = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Loopback, 0); `$l.Start()
if ('$onStop' -eq 'deaf') { `$p = `$l.LocalEndpoint.Port; `$l.Stop(); Set-Content '$port' `$p; Start-Sleep 60; exit }
Set-Content '$port' `$l.LocalEndpoint.Port
`$c = `$l.AcceptTcpClient(); `$s = `$c.GetStream(); `$r = New-Object IO.StreamReader `$s
Set-Content '$asked' `$r.ReadLine()
while (`$r.ReadLine()) { }
`$b = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK``r``nContent-Length: 0``r``nConnection: close``r``n``r``n")
`$s.Write(`$b, 0, `$b.Length); `$s.Flush(); `$c.Close()
if ('$onStop' -eq 'stay') { Start-Sleep 60 }
Start-Sleep 1; `$child.Kill()
"@
    $file = Join-Path $dir "$name.ps1"; Set-Content $file $code
    Start-Process $exe -WindowStyle Hidden -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $file | Out-Null
    $deadline = (Get-Date).AddSeconds(30)
    while (-not ((Test-Path $port) -and (Get-Content $port))) {
        if ((Get-Date) -gt $deadline) { throw "the fake mixer '$name' did not start within 30 s" }
        Start-Sleep -Milliseconds 200
    }
    Get-Content $port
}

function Check([string]$what, [int]$wantCode, [int]$wantLeft, [string]$name, [string]$port, [string]$wantAsked, [int]$timeout = 15) {
    $out = & powershell -NoProfile -ExecutionPolicy Bypass -File $quit -Name $name -Url "http://127.0.0.1:$port/api/stop" -TimeoutSec $timeout
    $got = $LASTEXITCODE
    $out | ForEach-Object { "  $_" }
    $left = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
    $file = Join-Path $dir "$name.asked"
    $asked = if (Test-Path $file) { Get-Content $file } else { '' }
    if ($got -ne $wantCode -or $left.Count -ne $wantLeft -or $asked -ne $wantAsked) {
        "FAIL $what : exit $got (want $wantCode), left $($left.Count) (want $wantLeft), asked '$asked' (want '$wantAsked')"
        $script:failed++
    } else { "ok   $what" }
    $left | Stop-Process -Force
}

try {
    Check 'no mixer runs: nothing to end' 0 0 'mixer-none' '9' ''
    Check 'a mixer that ends, and its child, exits 0' 0 0 'mixer-end' (Start-Fake 'mixer-end' 'end') 'POST /api/stop HTTP/1.1'
    Check 'a mixer that stays fails with 1 and is not killed' 1 1 'mixer-stay' (Start-Fake 'mixer-stay' 'stay') 'POST /api/stop HTTP/1.1' 3
    Check 'a mixer that does not answer fails with 1 and is not killed' 1 1 'mixer-deaf' (Start-Fake 'mixer-deaf' 'deaf') '' 3
}
finally {
    Get-Process -Name 'mixer-*' -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir*" } | Stop-Process -Force
    Start-Sleep 1
    Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
}
if ($failed -gt 0) { throw "$failed quit-mixer case(s) failed" }
'all quit-mixer cases passed'
# The last case's child exit code (1) would otherwise become this script's exit code in CI.
exit 0
