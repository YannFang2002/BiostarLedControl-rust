# Rebuild only the WPF reference under artifacts. No source, config, mutex, driver or task is shared.
param([string]$DotNet=(Join-Path $env:LOCALAPPDATA 'Microsoft/dotnet/dotnet.exe'))
. (Join-Path $PSScriptRoot 'common.ps1')
if (!(Test-Path -LiteralPath $DotNet)) { $DotNet=(Get-Command dotnet.exe).Source }
$old=(Resolve-Path (Join-Path $repo '../BiostarLedControl')).Path
if ((git -C $old rev-parse HEAD) -ne '1a95c9c1b96a63c3c029f4d5d936c5a865f9a647' -or (git -C $old status --porcelain --untracked-files=no)) {throw 'Reference source must match the pinned clean commit.'}
$dir=Join-Path $qaDir 'reference'
$null=New-Item -Path $dir -ItemType Directory -Force
foreach ($file in 'Core/HeaderRegisters.cs','Core/LightingEffects.cs','Desktop/App.xaml','Desktop/MainWindow.xaml','Desktop/MainWindow.xaml.cs','Desktop/LightingProfiles.cs') {
    Copy-Item -LiteralPath (Join-Path $old $file) -Destination $dir -Force
}
$null=New-Item -Path (Join-Path $dir 'Assets') -ItemType Directory -Force
Copy-Item -LiteralPath (Join-Path $old 'Desktop/Assets/BiostarLedControl.ico') -Destination (Join-Path $dir 'Assets') -Force
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'ReferenceHarness.cs') -Destination $dir -Force
$app=[IO.File]::ReadAllText((Join-Path $old 'Desktop/App.xaml.cs')).Replace('LightingProfiles.OpenLocal()', 'new LightingProfiles(Fixture)').Replace('BiostarLedControl.Desktop.Show.', 'BiostarLedControl.Test.WPF.Show.').Replace('Global\BiostarLedControl.Desktop.ActiveController','Local\BiostarLedControl.Test.WPF.ActiveController').Replace('await initialization;', 'await initialization; await RunTestAsync();').Replace('window.Show();','window.ContentRendered += (_,_) => Report("shown"); window.Show();')
if ($app.Contains('Global\') -or $app.Contains('OpenLocal()') -or !$app.Contains('RunTestAsync()')) {throw 'Failed to isolate WPF application'}
[IO.File]::WriteAllText((Join-Path $dir 'App.xaml.cs'),$app)
$play=[IO.File]::ReadAllText((Join-Path $old 'Desktop/LightingPlaybackService.cs')).Replace('public event Action?', 'public int PlayingCount => _playing.Count; public event Action?')
[IO.File]::WriteAllText((Join-Path $dir 'LightingPlaybackService.cs'),$play)
$proj=Join-Path $dir 'BiostarLedControl.Desktop.csproj'
[IO.File]::WriteAllText($proj,'<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>WinExe</OutputType><TargetFramework>net10.0-windows</TargetFramework><UseWPF>true</UseWPF><UseWindowsForms>true</UseWindowsForms><ImplicitUsings>enable</ImplicitUsings><Nullable>enable</Nullable><PlatformTarget>x64</PlatformTarget><ApplicationIcon>Assets\BiostarLedControl.ico</ApplicationIcon><NuGetAudit>false</NuGetAudit></PropertyGroup><ItemGroup><Using Remove="System.Drawing;System.Windows.Forms" /><Resource Include="Assets\BiostarLedControl.ico" /></ItemGroup></Project>')
& $DotNet build $proj -c Release --nologo
if ($LASTEXITCODE -ne 0) {throw 'WPF reference build failed'}
if (!(Test-Path -LiteralPath $qaOld)) {throw 'QA executable not found'}
