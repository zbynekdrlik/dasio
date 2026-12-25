# install.ps1's Get-TomlString (dasio#361): a string of the file's own part (before its first table), whatever follows it on the line.
$ErrorActionPreference = "Stop"
$errs = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot "install.ps1"), [ref]$null, [ref]$errs)
$fn = @($ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq "Get-TomlString" }, $true))
if ($fn.Count -ne 1) { throw "install.ps1 has $($fn.Count) Get-TomlString" }
. ([scriptblock]::Create($fn[0].Extent.Text))

$file = Join-Path ([System.IO.Path]::GetTempPath()) "dasio-toml-string.toml"
$bad = 0
function Test-Name([string]$What, [string[]]$Lines, $Want) {
    Set-Content -Path $file -Value $Lines
    $got = Get-TomlString $file "name"
    if ($got -cne $Want) { $script:bad++; Write-Output "FAIL ${What}: '$got', not '$Want'" } else { Write-Output "ok   $What" }
}
$table = @("[[registry]]", 'name = "ActivePowerScheme"')
Test-Name "a plain name" (@('name = "pc-1"') + $table) "pc-1"
Test-Name "a literal string" (@("name = 'pc-1'") + $table) "pc-1"
Test-Name "a comment behind it" (@('name = "pc-1" # the bridge') + $table) "pc-1"
Test-Name "a # inside it" (@('name = "pc #1"') + $table) "pc #1"
Test-Name "a quote in the comment" (@('name = "pc-1" # the "bridge"') + $table) "pc-1"
Test-Name "none of its own: never a table's" $table $null
Test-Name "a longer key" (@('config_name = "x"', 'name = "pc-1"') + $table) "pc-1"
Remove-Item $file
if ($bad) { throw "$bad case(s) failed" }
