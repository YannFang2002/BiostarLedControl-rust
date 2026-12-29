# Offline verification only. No calls to the CLI, Windows Task Scheduler or the device.
param([string]$Directory = (Join-Path $PSScriptRoot '../acceptance/p4-write-2026-12-29'))
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$entries = @{}
foreach ($line in Get-Content -LiteralPath (Join-Path $Directory 'SHA256SUMS')) {
    if ($line -cnotmatch '^([0-9a-f]{64})  ([a-z0-9.-]+\.(?:txt|json))$') { throw "Invalid entry $line" }
    $expected, $name = $Matches[1], $Matches[2]
    $path = Join-Path $Directory $name
    if ($entries.ContainsKey($name) -or (Get-FileHash -LiteralPath $path).Hash -ne $expected) {
        throw "Duplicate or changed evidence for $name"
    }
    $entries[$name] = [IO.File]::ReadAllText((Resolve-Path -LiteralPath $path).Path)
}
if ($entries.Count -ne 29) { throw 'Incomplete manifest' }
$summary = $entries['summary.json'] | ConvertFrom-Json
if (!$summary.administrator -or !$summary.success -or $summary.primaryError -or $summary.steps.Count -ne 10) {
    throw 'Incomplete administrator run'
}
foreach ($field in 'formalConfigSha256','oldCoreSha256','oldModuleSha256','oldProcess','scheduledTask') {
    if (($summary.metadataBefore.$field | ConvertTo-Json -Compress) -cne
        ($summary.metadataFinal.$field | ConvertTo-Json -Compress)) { throw "Changed $field" }
}
if (!$summary.metadataFinal.oldProcess.running -or $summary.metadataFinal.scheduledTask.state -ne 'Running' -or
    $summary.metadataFinal.scheduledTask.arguments -ne '--startup' -or
    $summary.metadataFinal.scheduledTask.execute -ne $summary.metadataFinal.oldProcess.path -or
    $summary.rustModuleSha256 -ne $summary.metadataFinal.oldModuleSha256) { throw 'Unexpected host state' }
function Assert-Transcript([string]$name, [string]$command, [int]$code) {
    $record = $entries[$name].TrimEnd([char]10) -split '\n'
    if ($record[0] -cne "command: BiostarLedControl.exe $command" -or $record[1] -cne "exitCode: $code" -or
        $record[2] -cne '--- stdout ---' -or ($code -eq 0 -and $record[-1] -cne '--- stderr ---') -or
        ($code -ne 0 -and ($record[3] -ne '' -or $record[4] -cne '--- stderr ---' -or !$record[5]))) {
        throw "Incorrect command, exit code or output stream in $name"
    }
}
Assert-Transcript 'cli-help.txt' '--help' 0
Assert-Transcript 'cli-invalid-color.txt' 'set --zone led-h1 --color XYZ' 2
Assert-Transcript 'cli-invalid-zone.txt' 'off --zone unknown' 2
if ($entries['nonadmin-cli.txt'] -notmatch '(?m)^non_admin_set_exit=3$' -or
    $entries['nonadmin-cli.txt'] -notmatch '管理员身份') { throw 'Missing privilege rejection' }
$baseline = $entries['baseline-probe-1.txt']
foreach ($name in 'baseline-probe-1.txt','baseline-probe-2.txt','final-probe.txt') {
    Assert-Transcript $name 'probe --controller' 0
    if ($entries[$name] -cne $baseline) { throw "Baseline differs in $name" }
}
$colors = @{'led-h1'='AD91FF'; 'led-io'='4B1473'}
$modes = @{'led-h1'='81'; 'led-io'='89'}
for ($i = 0; $i -lt 10; $i++) {
    $step = $summary.steps[$i]
    $id = if ($i -lt 5) { 'led-h1' } else { 'led-io' }
    $stage = $i % 5
    $rgb = @('FF0000','00FF00','00FF00',$colors[$id],$colors[$id])[$stage]
    $enabled = $stage -in 0,1,3
    $label = if ($enabled) { '已设为常亮' } else { '已关闭' }
    $argsExpected = if ($stage -eq 1) { "set --color $rgb --zone $id" }
        elseif ($enabled) { "set --zone $id --color $rgb" } else { "off --zone $id" }
    $number = '{0:D2}' -f ($i + 1)
    if ($step.zone -cne $id -or $step.exitCode -ne 0 -or ($step.arguments -join ' ') -ne $argsExpected -or
        $step.rawCommandFile -cne "$number-$($step.name)-command.txt" -or
        $step.rawProbeFile -cne "$number-$($step.name)-probe.txt") { throw "Incorrect step $number" }
    Assert-Transcript $step.rawCommandFile ($step.arguments -join ' ') 0
    Assert-Transcript $step.rawProbeFile 'probe --controller' 0
    $confirmation = "$id $label，颜色 #$rgb，模式 0x$($modes[$id])。"
    if ($step.confirmation -cne $confirmation -or ($entries[$step.rawCommandFile] -split '\n')[3] -cne $confirmation) {
        throw "Confirmation differs in step $number"
    }
    $expected = $baseline
    foreach ($zone in $colors.Keys) {
        $state = $step.statesAfter.$zone
        $on = $zone -eq $id -and $enabled
        $color = if ($zone -eq $id) { $rgb } else { $colors[$zone] }
        $status = if ($on) { '开启' } else { '关闭' }
        $initial = "$zone 读回状态为关闭，颜色 #$($colors[$zone])，模式 0x$($modes[$zone])。"
        if (!$baseline.Contains($initial) -or $state.enabled -ne $on -or $state.color -cne $color -or
            !$state.solid -or $state.mode.ToString('X2') -cne $modes[$zone]) { throw "Invalid $zone in $number" }
        $expected = $expected.Replace($initial, "$zone 读回状态为$status，颜色 #$color，模式 0x$($modes[$zone])。")
    }
    if ($entries[$step.rawProbeFile] -cne $expected) { throw "Unexpected readback in $number" }
}
'P4 OK. 29 hashes, 10 commands, 13 dual-zone reads, final baseline, CLI exit codes and host metadata verified.'
