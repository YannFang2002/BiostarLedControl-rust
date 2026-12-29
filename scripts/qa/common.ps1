# Requires PowerShell 7. Test binaries use an isolated stdin/stdout protocol.
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$qaDir = Join-Path $repo 'artifacts/qa'
$null = New-Item -ItemType Directory -Force -Path $qaDir
$qaRust = Join-Path $repo 'target-simulation/x86_64-pc-windows-msvc/release/biostar-led-control-desktop.exe'
$qaOld = Join-Path $qaDir 'reference/bin/Release/net10.0-windows/BiostarLedControl.Desktop.exe'
function New-LedTestProcess([string]$Exe,[string]$Profile,[string[]]$Arguments) {
    if ($Exe -notin @($qaRust,$qaOld)) {throw 'Only isolated QA binaries may run here'}
    $start = [Diagnostics.ProcessStartInfo]::new($Exe)
    $start.WorkingDirectory=Split-Path $Exe
    $start.UseShellExecute=$false
    $start.CreateNoWindow=$true
    $start.RedirectStandardOutput=$true
    $start.RedirectStandardError=$true
    $start.RedirectStandardInput=$true
    $start.StandardOutputEncoding=[Text.Encoding]::UTF8
    $start.Environment['BIOSTAR_LED_PROTOTYPE_CONFIG']=$Profile
    $start.Environment['BIOSTAR_LED_QA_MODE']='benchmark'
    if ($env:LOCALAPPDATA) { $start.Environment['DOTNET_ROOT']=Join-Path $env:LOCALAPPDATA 'Microsoft/dotnet' }
    foreach ($arg in $Arguments) {$start.ArgumentList.Add($arg)}
    [Diagnostics.Process]::Start($start)
}
function Read-LedStage($Process,[string]$Stage) {
    $line = $Process.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(12)).GetAwaiter().GetResult()
    if (!$line) {
        if($Process.WaitForExit(2000)) {throw "QA process exited before $Stage. $($Process.StandardError.ReadToEnd())"}
        throw "No protocol data for $Stage"
    }
    $values=$line.Split(' ')
    if ($values[0] -cne $Stage) {throw "Expected $Stage, received $line"}
    if ($Stage -eq 'captured') {return}
    [pscustomobject]@{stage=$Stage;transactions=[int]$values[1];dual=[int]$values[2];writes=[int]$values[3];paints=[int]$values[4];connected=[int]$values[5];playing=[int]$values[6];zone=$values[7];color=$values[8];effect=$values[9];warning=[int]$values[10]}
}
function Send-LedCase($Process,[string]$Command,[string]$Expect) {
    $Process.StandardInput.WriteLine($Command)
    Read-LedStage $Process $Expect
}
function Stop-LedTestProcess($Process) {
    if (!$Process -or $Process.HasExited) {return}
    try {
        $Process.StandardInput.WriteLine('exit')
        if (!$Process.WaitForExit(10000)) {throw 'Isolated QA process failed to exit'}
        if ($Process.ExitCode -ne 0) { throw "QA exit $($Process.ExitCode) $($Process.StandardError.ReadToEnd())" }
    } finally {
        if (!$Process.HasExited) { $Process.Kill(); $Process.WaitForExit() }
        $Process.Dispose()
    }
}
function Invoke-LedDuplicate([string]$Exe,[string]$Profile,[switch]$Silent) {
    $second=New-LedTestProcess $Exe $Profile $(if ($Silent) { '--startup' })
    try {
        if (!$second.WaitForExit(6000) -or $second.ExitCode -ne 0) { throw 'Duplicate process did not exit successfully' }
    } finally { Stop-LedTestProcess $second }
}
function New-LedFixture([string]$Label,[switch]$Dynamic) {
    $dir=Join-Path $qaDir $Label
    $null=New-Item -ItemType Directory -Force -Path $dir
    $profile=Join-Path $dir 'lighting.json'
    $data=if ($Dynamic){'{"led-h1":{"enabled":true,"effect":"Rainbow","color":"AD91FF","speed":3},"led-io":{"enabled":true,"effect":"Aurora","color":"2BB5FF","speed":3}}'} else {'{"led-h1":{"enabled":true,"effect":"Solid","color":"AD91FF","speed":3},"led-io":{"enabled":false,"effect":"Breathe","color":"2BB5FF","speed":4}}'}
    [IO.File]::WriteAllText($profile,$data)
    $profile
}
