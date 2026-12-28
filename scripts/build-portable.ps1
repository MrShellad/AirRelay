param(
    [switch]$SkipCargoBuild,
    [string]$OutputDir = 'dist'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$outputDir = if ([System.IO.Path]::IsPathRooted($OutputDir)) {
    $OutputDir
} else {
    Join-Path $repoRoot $OutputDir
}
New-Item -ItemType Directory -Path $outputDir -Force | Out-Null
$logPath = Join-Path $outputDir 'build-portable.log'
$transcriptStarted = $false

try {
Start-Transcript -LiteralPath $logPath -Force | Out-Null
$transcriptStarted = $true
Write-Host "Build log: $logPath"

$manifestPath = Join-Path $repoRoot 'apps/windows/Cargo.toml'
$packageText = Get-Content -LiteralPath $manifestPath -Raw
$versionMatch = [regex]::Match($packageText, '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$')
if (-not $versionMatch.Success -and $packageText -match '(?m)^version(?:\.workspace\s*=\s*true|\s*=\s*\{\s*workspace\s*=\s*true\s*\})\s*$') {
    $workspaceManifestPath = Join-Path $repoRoot 'Cargo.toml'
    $workspaceText = Get-Content -LiteralPath $workspaceManifestPath -Raw
    $workspacePackageMatch = [regex]::Match($workspaceText, '(?ms)^\[workspace\.package\]\s*(.*?)(?=^\[|\z)')
    if ($workspacePackageMatch.Success) {
        $versionMatch = [regex]::Match($workspacePackageMatch.Groups[1].Value, '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$')
    }
}
if (-not $versionMatch.Success) {
    throw "Cannot read a three-part version from $manifestPath or workspace Cargo.toml"
}
$version = '{0}.{1}.{2}' -f $versionMatch.Groups[1].Value, $versionMatch.Groups[2].Value, $versionMatch.Groups[3].Value

$targetTriple = 'x86_64-pc-windows-msvc'
$exePath = Join-Path $repoRoot "target/$targetTriple/release/airrelay-desktop.exe"
$licensePath = Join-Path $repoRoot 'apps/windows/assets/phosphor/LICENSE'
$outputPath = Join-Path $outputDir "AirRelay-$version-x64-portable.exe"

Push-Location $repoRoot
try {
    if (-not $SkipCargoBuild) {
        $previousErrorActionPreference = $ErrorActionPreference
        try {
            # Windows PowerShell treats native stderr as error records when redirected.
            $ErrorActionPreference = 'Continue'
            & cargo build --release --locked --target $targetTriple -p airrelay-desktop 2>&1 |
                ForEach-Object { Write-Host $_ }
            $cargoExitCode = $LASTEXITCODE
        }
        finally {
            $ErrorActionPreference = $previousErrorActionPreference
        }
        if ($cargoExitCode -ne 0) { throw "Cargo release build failed (exit code $cargoExitCode)." }
    }
    if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        throw "Release executable is missing: $exePath"
    }
    if (-not (Test-Path -LiteralPath $licensePath -PathType Leaf)) {
        throw "Phosphor license is missing: $licensePath"
    }

    Copy-Item -LiteralPath $exePath -Destination $outputPath -Force
    Copy-Item -LiteralPath $licensePath -Destination (Join-Path $outputDir 'Phosphor-LICENSE.txt') -Force
    Write-Output "Portable EXE ready: $outputPath"
}
finally {
    Pop-Location
}
}
catch {
    Write-Host "Portable build failed: $($_.Exception.Message)" -ForegroundColor Red
    throw
}
finally {
    if ($transcriptStarted) { Stop-Transcript | Out-Null }
}
