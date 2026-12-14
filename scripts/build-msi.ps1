param(
    [switch]$SkipCargoBuild,
    [switch]$SkipToolRestore,
    [switch]$SkipMsiValidation
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$env:DOTNET_CLI_HOME = Join-Path $repoRoot 'target/dotnet-home'
$env:NUGET_PACKAGES = Join-Path $repoRoot 'target/nuget-packages'
$env:DOTNET_SKIP_FIRST_TIME_EXPERIENCE = '1'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$manifestPath = Join-Path $repoRoot 'apps/windows/Cargo.toml'
$packageText = Get-Content -LiteralPath $manifestPath -Raw
$versionMatch = [regex]::Match($packageText, '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$')
if (-not $versionMatch.Success) {
    throw "Cannot read a three-part MSI version from $manifestPath"
}
$major = [int]$versionMatch.Groups[1].Value
$minor = [int]$versionMatch.Groups[2].Value
$build = [int]$versionMatch.Groups[3].Value
$version = "$major.$minor.$build"
if ($major -gt 255 -or $minor -gt 255 -or $build -gt 65535) {
    throw "MSI version $version exceeds Windows Installer limits (255.255.65535)."
}

$targetTriple = 'x86_64-pc-windows-msvc'
$exePath = Join-Path $repoRoot "target/$targetTriple/release/airrelay-desktop.exe"
$licensePath = Join-Path $repoRoot 'apps/windows/assets/phosphor/LICENSE'
$sourcePath = Join-Path $repoRoot 'installer/AirRelay.wxs'
$outputDir = Join-Path $repoRoot 'dist'
$outputPath = Join-Path $outputDir "AirRelay-$version-x64.msi"

Push-Location $repoRoot
try {
    if (-not $SkipCargoBuild) {
        & cargo build --release --locked --target $targetTriple -p airrelay-desktop
        if ($LASTEXITCODE -ne 0) { throw 'Cargo release build failed.' }
    }
    if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        throw "Release executable is missing: $exePath"
    }
    if (-not (Test-Path -LiteralPath $licensePath -PathType Leaf)) {
        throw "Phosphor license is missing: $licensePath"
    }
    if (-not $SkipToolRestore) {
        & dotnet tool restore
        if ($LASTEXITCODE -ne 0) { throw 'WiX tool restore failed.' }
    }
    New-Item -ItemType Directory -Path $outputDir -Force | Out-Null
    & dotnet tool run wix -- build -arch x64 `
        -d "AirRelayVersion=$version" `
        -d "AirRelayExe=$exePath" `
        -d "PhosphorLicense=$licensePath" `
        $sourcePath -o $outputPath
    if ($LASTEXITCODE -ne 0) { throw 'WiX MSI build failed.' }
    if (-not $SkipMsiValidation) {
        & dotnet tool run wix -- msi validate $outputPath
        if ($LASTEXITCODE -ne 0) { throw 'WiX MSI validation failed.' }
    }
    if ($SkipMsiValidation) {
        Write-Output "MSI built without ICE validation: $outputPath"
    } else {
        Write-Output "MSI ready: $outputPath"
    }
}
finally {
    Pop-Location
}
