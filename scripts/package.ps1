param([switch]$SkipBuild)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
$root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$outputRoot=(Resolve-Path (Join-Path $root '../../outputs')).Path
$package=Join-Path $outputRoot 'BiostarLedControl-rust-win-x64'
$zip=Join-Path $outputRoot 'BiostarLedControl-rust-win-x64.zip'
if ((Test-Path -LiteralPath $package) -or (Test-Path -LiteralPath $zip)) { throw 'Rust package output already exists. Remove it only after independently archiving and reviewing it.' }
$stage=Join-Path $root ('artifacts/package-staging-'+[guid]::NewGuid().ToString('N'))
$null=New-Item -ItemType Directory -Path (Join-Path $stage 'licenses') -Force
try {
    Push-Location $root
    if (!$SkipBuild) { cargo build --workspace --release --locked --offline --target x86_64-pc-windows-msvc }
    $release=Join-Path $root 'target/x86_64-pc-windows-msvc/release'
    $cli=Join-Path $release 'BiostarLedControl.exe'; $desktop=Join-Path $release 'biostar-led-control-desktop.exe'
    foreach($file in $cli,$desktop) { if (!(Test-Path -LiteralPath $file)) { throw "Missing release binary $file" } }
    Copy-Item $cli (Join-Path $stage 'BiostarLedControl.exe')
    Copy-Item $desktop (Join-Path $stage 'BiostarLedControl.Desktop.exe')
    $module=Join-Path (Resolve-Path (Join-Path $root '../BiostarLedControl/artifacts/PawnIO')).Path 'SmbusPIIX4.bin'
    if (!(Test-Path -LiteralPath $module)) { throw 'PawnIO module source is missing' }
    $expected='91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5'; $actual=(Get-FileHash -LiteralPath $module -Algorithm SHA256).Hash
    if ($actual -cne $expected) { throw "PawnIO module hash mismatch: $actual" }
    Copy-Item $module (Join-Path $stage 'SmbusPIIX4.bin')
    $copying=Join-Path (Resolve-Path (Join-Path $root '../BiostarLedControl')).Path 'artifacts/PawnIO.Modules-COPYING.txt'
    if (!(Test-Path $copying)) { $copying=Join-Path $outputRoot 'BiostarLedControl-win-x64/licenses/PawnIO.Modules-COPYING.txt' }
    Copy-Item $copying (Join-Path $stage 'licenses/PawnIO.Modules-COPYING.txt')
    $mt='D:/Windows Kits/10/bin/10.0.26100.0/x64/mt.exe'
    if (!(Test-Path $mt)) { $mt=(Get-Command mt.exe).Source }
    $manifestOut=Join-Path $stage 'desktop.manifest.xml'; & $mt -nologo "-inputresource:$desktop;#1" "-out:$manifestOut" |Out-Null
    $manifestText=Get-Content $manifestOut -Raw
    if ($manifestText -notmatch 'requireAdministrator' -or $manifestText -notmatch 'PerMonitorV2') { throw 'Desktop manifest verification failed' }
    Remove-Item $manifestOut -Force
    $dump='D:/Program Files/Microsoft Visual Studio/18/Community/VC/Tools/MSVC/14.51.36231/bin/HostX64/x64/dumpbin.exe'
    if (!(Test-Path $dump)) { $dump=(Get-Command dumpbin.exe).Source }
    foreach($name in 'BiostarLedControl.exe','BiostarLedControl.Desktop.exe') {
        $deps=(& $dump /dependents (Join-Path $stage $name)|Out-String)
        if ($deps -match 'hostfxr|coreclr|mscoree') { throw "$name links to .NET" }
        [IO.File]::WriteAllText((Join-Path $stage "$name.dependents.txt"),$deps,[Text.UTF8Encoding]::new($false))
    }
    $readme=@'
Biostar 灯控 Rust 便携版 | Windows 11 x64

这是 BiostarLedControl 的 Rust 重写包。程序不包含 .NET 或 WPF。

使用方法
1. 将整个目录解压到固定路径，并安装官方 PawnIO。包内 SmbusPIIX4.bin 来自 PawnIO.Modules 0.2.12。
2. 双击 BiostarLedControl.Desktop.exe。桌面程序需要管理员授权，首次启动会读取两个灯区并保留在托盘。
3. 命令行程序使用 BiostarLedControl.exe probe。set 和 off 命令需要管理员授权。
4. 设置中的登录自启默认关闭。只有用户明确操作并确认迁移时才会修改任务计划程序。

回退
Rust 包与旧版分目录保存。出现灯区读回不一致、配置失败或任务异常时退出 Rust，恢复 lighting.json 与原任务备份，再启动旧版只读核对。恢复文件不会自动恢复硬件灯效。

来源与许可
SmbusPIIX4.bin 来自 PawnIO.Modules 0.2.12
https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12
模块 SHA-256：91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5
Rust 依赖和字体许可见 licenses 目录。源代码位于工程仓库，并由 Cargo.lock 固定版本。
'@
    [IO.File]::WriteAllText((Join-Path $stage '使用说明.txt'),$readme,[Text.UTF8Encoding]::new($false))
    $meta=(cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc|ConvertFrom-Json)
    $lines=[Collections.Generic.List[string]]::new(); $lines.Add('Rust/Cargo dependency license declarations from cargo metadata'); $lines.Add('Generated: '+[datetime]::UtcNow.ToString('o')); $lines.Add('')
    foreach($p in ($meta.packages|Sort-Object name,version)) { if($p.source) { $lines.Add("$($p.name) $($p.version) | $($p.license) | $($p.repository)") } }
    [IO.File]::WriteAllLines((Join-Path $stage 'licenses/Rust-dependencies.txt'),$lines,[Text.UTF8Encoding]::new($false))
    $fontSrc=Join-Path $env:USERPROFILE '.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/epaint_default_fonts-0.31.1/fonts'
    Copy-Item (Join-Path $fontSrc 'OFL.txt') (Join-Path $stage 'licenses/epaint-default-fonts-OFL.txt')
    Copy-Item (Join-Path $fontSrc 'UFL.txt') (Join-Path $stage 'licenses/epaint-default-fonts-UFL.txt')
    $files=Get-ChildItem $stage -Recurse -File|Where-Object Name -ne 'package-metadata.json'|Sort-Object FullName
    $sum=$files|ForEach-Object { "$( (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant())  $($_.FullName.Substring($stage.Length+1).Replace('\\','/'))" }
    [IO.File]::WriteAllLines((Join-Path $stage 'SHA256SUMS'),$sum,[Text.UTF8Encoding]::new($false))
    $null=New-Item -ItemType Directory -Path $package -Force
    Copy-Item (Join-Path $stage '*') $package -Recurse
    Compress-Archive -Path (Join-Path $package '*') -DestinationPath $zip -CompressionLevel Optimal
    $summary=[ordered]@{createdUtc=[datetime]::UtcNow.ToString('o');commit=(git rev-parse HEAD);toolchain=(rustc -V);zipBytes=(Get-Item $zip).Length;files=(Get-ChildItem $package -Recurse -File).Count;uncompressedBytes=((Get-ChildItem $package -Recurse -File|Measure-Object Length -Sum).Sum);zipSha256=(Get-FileHash $zip).Hash;moduleSha256=$actual}
    $summary.shaManifestExcludes=@('package-metadata.json','SHA256SUMS')
    $summary|ConvertTo-Json|Set-Content (Join-Path $package 'package-metadata.json') -Encoding utf8NoBOM
    Write-Host ($summary|ConvertTo-Json)
} finally { Pop-Location; if(Test-Path $stage){Remove-Item $stage -Recurse -Force} }
