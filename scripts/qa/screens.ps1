# Capture only each application's own render surface. Scale checks don't change display settings.
. (Join-Path $PSScriptRoot 'common.ps1')
foreach ($build in 'Csharp','Rust') {
    $exe=if($build -eq 'Rust') {$qaRust}else{$qaOld}
    $profilePath=New-LedFixture "screens-$build"
    $p=New-LedTestProcess $exe $profilePath @('--startup')
    try {
        $ready=Read-LedStage $p ready
        if (!$ready.connected -or $ready.dual -ne 1) {throw 'Failed to restore profile'}
        Invoke-LedDuplicate $exe $profilePath -Silent
        Invoke-LedDuplicate $exe $profilePath
        $shown=Read-LedStage $p shown
        $cases=if($build -eq 'Rust') { 'native','100','125','150','200','minimum','settings' }else{ 'native' }
        foreach ($case in $cases) {
            if($case -eq 'settings') {
                $null=Send-LedCase $p settings settings
            }elseif($case -ne 'native') {
                $null=Send-LedCase $p $case resized
            }
            Start-Sleep -Milliseconds 700
            Send-LedCase $p capture captured
            $frame=Join-Path (Split-Path $profilePath) 'frame.png'
            $dest=Join-Path $qaDir "$build-$case.png"
            Copy-Item -LiteralPath $frame -Destination $dest -Force
            Write-Host "$build $case $((Get-Item $dest).Length) bytes"
        }
        $null=Send-LedCase $p hide closed
    } finally {Stop-LedTestProcess $p}
}
