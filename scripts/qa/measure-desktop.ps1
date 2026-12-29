# Requires the two isolated QA builds. Do not run other QA windows concurrently.
param([ValidateRange(1,120)][int]$Warmup=12,[ValidateRange(2,600)][int]$Seconds=30,
      [ValidateRange(1,100)][int]$Cycles=20,[string]$Name='desktop',
      [ValidateSet('all','static-tray','static-window','static-closed','dynamic-tray','dynamic-window','cycles')]
      [string]$Only='all')
. (Join-Path $PSScriptRoot 'common.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'MemoryCounters.cs')
$cores=[Environment]::ProcessorCount
function Read-LedMetrics($App) {
    $App.Refresh()
    if ($App.HasExited) {throw 'Lost the primary test process'}
    [pscustomobject]@{timeMs=[math]::Round($App.TotalProcessorTime.TotalMilliseconds,4)
        workingSet=$App.WorkingSet64;privateWorkingSet=[LedProcessCounters]::ReadPrivateWorkingSet($App.Handle)
        privateBytes=$App.PrivateMemorySize64;handles=$App.HandleCount;threads=$App.Threads.Count}
}
function Show-LedTestWindow($App,$Exe,$File) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $other=New-LedTestProcess $Exe $File
    try {
        $null=Read-LedStage $App shown
        $elapsed=[math]::Round($clock.Elapsed.TotalMilliseconds,2)
        if (!$other.WaitForExit(6000) -or $other.ExitCode -ne 0) {throw 'Secondary process exit failure'}
        return $elapsed
    } finally { Stop-LedTestProcess $other; $other.Dispose() }
}
function Measure-LedRun([string]$Build,[string]$Scenario) {
    $exe=if ($Build -eq 'Rust') {$qaRust}else{$qaOld}
    $dynamic=$Scenario.StartsWith('dynamic')
    $fixture=New-LedFixture "bench-$Build" -Dynamic:$dynamic
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $app=New-LedTestProcess $exe $fixture @('--startup')
    try {
        $ready=Read-LedStage $app ready
        $startup=[math]::Round($clock.Elapsed.TotalMilliseconds,2)
        if (!$ready.connected -or $ready.dual -lt 1 -or $ready.playing -ne (2*[int]$dynamic)) {throw 'Profile restore mismatch'}
        $row=[ordered]@{build=$Build;scenario=$Scenario;startupMs=$startup;ready=$ready}
        if ($Scenario -eq 'cycles') {
            Invoke-LedDuplicate $exe $fixture -Silent
            $row.before=Read-LedMetrics $app
            $row.cycles=@(foreach ($i in 1..$Cycles) {
                $wake=Show-LedTestWindow $app $exe $fixture
                Start-Sleep -Milliseconds 750
                $visible=Read-LedMetrics $app
                $closed=Send-LedCase $app hide closed
                if ($closed.transactions -ne 1 -or $closed.writes -ne 0) {throw 'Window lifecycle caused a device update'}
                Start-Sleep -Milliseconds 1000
                [pscustomobject]@{cycle=$i;wakeMs=$wake;opened=$visible;closed=(Read-LedMetrics $app);state=$closed}
            })
            Start-Sleep -Seconds $Warmup
            $row.settled=Read-LedMetrics $app
            $row.final=Send-LedCase $app status status
            if ($row.final.transactions -ne 1 -or $row.final.writes -ne 0) {throw 'Unexpected device update'}
            return [pscustomobject]$row
        }
        if (!$Scenario.EndsWith('tray')) {
            $row.wakeMs=Show-LedTestWindow $app $exe $fixture
            if ($Scenario -eq 'static-closed') {
                Start-Sleep -Seconds 2
                $null=Send-LedCase $app hide closed
            }
        }
        Start-Sleep -Seconds $Warmup
        $row.start=Send-LedCase $app status status
        $first=Read-LedMetrics $app
        $row.initial=$first
        $clock.Restart()
        $series=@(foreach ($i in 1..$Seconds) {
            $due=1000*$i-$clock.Elapsed.TotalMilliseconds
            if ($due -gt 0) {Start-Sleep -Milliseconds ([math]::Ceiling($due))}
            $sample=Read-LedMetrics $app
            $sample | Add-Member -NotePropertyName wallMs -NotePropertyValue ([math]::Round($clock.Elapsed.TotalMilliseconds,2))
            $sample
        })
        $row.end=Send-LedCase $app status status
        $row.samples=$series
        $last=$series[-1]
        $cpu=$last.timeMs-$first.timeMs
        $row.metrics=[ordered]@{cpuMs=[math]::Round($cpu,4);wallMs=$last.wallMs;cpuPercent=[math]::Round(100*$cpu/$last.wallMs/$cores,5)
            transactions=$row.end.transactions-$row.start.transactions;dual=$row.end.dual-$row.start.dual
            writes=$row.end.writes-$row.start.writes;paints=$(if($Build -eq 'Rust'){$row.end.paints-$row.start.paints}else{$null})}
        foreach ($key in 'workingSet','privateWorkingSet','privateBytes','handles','threads') {
            $row.metrics[$key]=[math]::Round(($series|Measure-Object -Property $key -Average).Average,2)
        }
        if (!$row.end.connected -or $row.end.playing -ne (2*[int]$dynamic) -or
            (!$dynamic -and ($row.end.writes -ne 0 -or $row.end.transactions -ne 1)) -or
            ($dynamic -and ($row.metrics.dual -le 0 -or $row.metrics.writes -le 0))) {throw 'Unexpected device behavior'}
        return [pscustomobject]$row
    } finally { Stop-LedTestProcess $app }
}
$results=[ordered]@{startedUtc=[datetime]::UtcNow.ToString('o');os=[Environment]::OSVersion.VersionString;logicalProcessors=$cores;
    warmupSeconds=$Warmup;sampleSeconds=$Seconds;openCloseCycles=$Cycles;
    rustSha256=(Get-FileHash $qaRust).Hash;wpfAssemblySha256=(Get-FileHash ([IO.Path]::ChangeExtension($qaOld,'dll'))).Hash;
    referenceCommit='1a95c9c1b96a63c3c029f4d5d936c5a865f9a647';runs=@()}
$file=Join-Path $qaDir "$Name.json"
$reverse=$false
foreach ($scenario in 'static-tray','static-window','static-closed','dynamic-tray','dynamic-window','cycles') {
    if ($Only -ne 'all' -and $scenario -ne $Only) {continue}
    $order=if($reverse){'Rust','Csharp'}else{'Csharp','Rust'}
    $reverse=!$reverse
    foreach ($build in $order) {
        Write-Host "$(Get-Date -Format T) $build $scenario"
        $row=Measure-LedRun $build $scenario
        $results.runs+=$row
        $results|ConvertTo-Json -Depth 12|Set-Content -LiteralPath $file -Encoding utf8NoBOM
        if ($scenario -ne 'cycles') {Write-Host ($row.metrics|ConvertTo-Json -Compress)}
    }
}
$results.finishedUtc=[datetime]::UtcNow.ToString('o')
$results|ConvertTo-Json -Depth 12|Set-Content -LiteralPath $file -Encoding utf8NoBOM
Write-Host "Saved $file"
