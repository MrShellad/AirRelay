param(
    [switch]$SkipCargoBuild,
    [string]$OutputDir = 'dist',
    [string]$Version = '',
    [ValidateSet('store-unsigned', 'sideload-self-signed', 'signed')]
    [string]$SigningMode = 'store-unsigned',
    [string]$PfxPath = '',
    [string]$PfxPassword = '',
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Resolve-WindowsSdkTool {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ToolName
    )

    $kitsBin = 'C:\Program Files (x86)\Windows Kits\10\bin'
    if (Test-Path -LiteralPath $kitsBin -PathType Container) {
        $candidates = Get-ChildItem -LiteralPath $kitsBin -Directory |
            Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
            Sort-Object { [version]$_.Name } -Descending
        foreach ($dir in $candidates) {
            $candidate = Join-Path $dir.FullName "x64\$ToolName"
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                return $candidate
            }
        }
    }

    $cmd = Get-Command -Name $ToolName -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }

    throw "Cannot locate Windows SDK tool '$ToolName'. Install Windows 10/11 SDK."
}

function Resolve-MsixVersion {
    param(
        [Parameter(Mandatory = $true)]
        [string]$RepoRoot,
        [string]$RequestedVersion
    )

    if (-not [string]::IsNullOrWhiteSpace($RequestedVersion)) {
        $trimmed = $RequestedVersion.Trim()
        if ($trimmed -match '^(\d+)\.(\d+)\.(\d+)$') {
            $parts = @([int]$Matches[1], [int]$Matches[2], [int]$Matches[3], 0)
        }
        elseif ($trimmed -match '^(\d+)\.(\d+)\.(\d+)\.(\d+)$') {
            $parts = @([int]$Matches[1], [int]$Matches[2], [int]$Matches[3], [int]$Matches[4])
        }
        else {
            throw "Version '$RequestedVersion' must be a 3-part (X.Y.Z) or 4-part (X.Y.Z.W) numeric version."
        }
    }
    else {
        $manifestPath = Join-Path $RepoRoot 'apps/windows/Cargo.toml'
        $packageText = Get-Content -LiteralPath $manifestPath -Raw
        $versionMatch = [regex]::Match($packageText, '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$')
        if (-not $versionMatch.Success -and $packageText -match '(?m)^version(?:\.workspace\s*=\s*true|\s*=\s*\{\s*workspace\s*=\s*true\s*\})\s*$') {
            $workspaceManifestPath = Join-Path $RepoRoot 'Cargo.toml'
            $workspaceText = Get-Content -LiteralPath $workspaceManifestPath -Raw
            $workspacePackageMatch = [regex]::Match($workspaceText, '(?ms)^\[workspace\.package\]\s*(.*?)(?=^\[|\z)')
            if ($workspacePackageMatch.Success) {
                $versionMatch = [regex]::Match($workspacePackageMatch.Groups[1].Value, '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$')
            }
        }
        if (-not $versionMatch.Success) {
            throw "Cannot read a three-part version from $manifestPath or workspace Cargo.toml"
        }
        $parts = @(
            [int]$versionMatch.Groups[1].Value,
            [int]$versionMatch.Groups[2].Value,
            [int]$versionMatch.Groups[3].Value,
            0
        )
    }

    foreach ($segment in $parts) {
        if ($segment -lt 0 -or $segment -gt 65535) {
            throw "MSIX version segment '$segment' must be between 0 and 65535."
        }
    }

    return ($parts -join '.')
}

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$outputDirPath = if ([System.IO.Path]::IsPathRooted($OutputDir)) {
    $OutputDir
} else {
    Join-Path $repoRoot $OutputDir
}
New-Item -ItemType Directory -Path $outputDirPath -Force | Out-Null

$msixVersion = Resolve-MsixVersion -RepoRoot $repoRoot -RequestedVersion $Version
if ($SigningMode -eq 'store-unsigned' -and -not $msixVersion.EndsWith('.0')) {
    Write-Warning "Microsoft Store requires the 4th version segment (revision) to be 0. Current version: $msixVersion"
}

$targetTriple = 'x86_64-pc-windows-msvc'
$exePath = Join-Path $repoRoot "target/$targetTriple/release/airrelay-desktop.exe"
$licensePath = Join-Path $repoRoot 'apps/windows/assets/phosphor/LICENSE'
$templateManifestPath = Join-Path $repoRoot 'installer/msix/AppxManifest.xml'
$assetsSourceDir = Join-Path $repoRoot 'installer/msix/Assets'
$stageDir = Join-Path $repoRoot 'target/msix-stage'
$outputPath = Join-Path $outputDirPath "AirRelay-$msixVersion-x64.msix"

$makeAppx = Resolve-WindowsSdkTool -ToolName 'makeappx.exe'
$signTool = $null
if ($SigningMode -ne 'store-unsigned') {
    $signTool = Resolve-WindowsSdkTool -ToolName 'signtool.exe'
}

Push-Location $repoRoot
try {
    if (-not $SkipCargoBuild) {
        $previousErrorActionPreference = $ErrorActionPreference
        try {
            $ErrorActionPreference = 'Continue'
            & cargo build --release --locked --target $targetTriple -p airrelay-desktop 2>&1 |
                ForEach-Object { Write-Host $_ }
            $cargoExitCode = $LASTEXITCODE
        }
        finally {
            $ErrorActionPreference = $previousErrorActionPreference
        }
        if ($cargoExitCode -ne 0) {
            throw "Cargo release build failed (exit code $cargoExitCode)."
        }
    }

    if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        throw "Release executable is missing: $exePath"
    }
    if (-not (Test-Path -LiteralPath $licensePath -PathType Leaf)) {
        throw "Phosphor license is missing: $licensePath"
    }
    if (-not (Test-Path -LiteralPath $templateManifestPath -PathType Leaf)) {
        throw "MSIX manifest template is missing: $templateManifestPath"
    }
    if (-not (Test-Path -LiteralPath $assetsSourceDir -PathType Container)) {
        throw "MSIX assets directory is missing: $assetsSourceDir"
    }

    if (Test-Path -LiteralPath $stageDir) {
        Remove-Item -LiteralPath $stageDir -Recurse -Force
    }
    $stageAssetsDir = Join-Path $stageDir 'Assets'
    New-Item -ItemType Directory -Path $stageAssetsDir -Force | Out-Null

    $manifestText = (Get-Content -LiteralPath $templateManifestPath -Raw).Replace('__VERSION__', $msixVersion)
    $stagedManifestPath = Join-Path $stageDir 'AppxManifest.xml'
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($stagedManifestPath, $manifestText, $utf8NoBom)

    Copy-Item -LiteralPath $exePath -Destination (Join-Path $stageDir 'AirRelay.exe') -Force
    Copy-Item -LiteralPath $licensePath -Destination (Join-Path $stageDir 'Phosphor-LICENSE.txt') -Force
    Copy-Item -Path (Join-Path $assetsSourceDir '*.png') -Destination $stageAssetsDir -Force

    Write-Host "Using MakeAppx: $makeAppx"
    & $makeAppx pack /o /d $stageDir /p $outputPath
    if ($LASTEXITCODE -ne 0) {
        throw "MakeAppx pack failed (exit code $LASTEXITCODE)."
    }

    if ($SigningMode -eq 'sideload-self-signed') {
        [xml]$manifestXml = $manifestText
        $publisher = $manifestXml.Package.Identity.Publisher
        if ([string]::IsNullOrWhiteSpace($publisher)) {
            throw 'Cannot read Package/Identity/@Publisher from AppxManifest.xml'
        }

        Write-Host "Generating ephemeral self-signed certificate for $publisher ..."
        $cert = New-SelfSignedCertificate `
            -Type Custom `
            -Subject $publisher `
            -KeyUsage DigitalSignature `
            -FriendlyName 'AirRelay MSIX Sideload' `
            -CertStoreLocation 'Cert:\CurrentUser\My' `
            -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
        try {
            $cerOutputPath = Join-Path $outputDirPath "AirRelay-$msixVersion-x64-sideload.cer"
            Export-Certificate -Cert $cert -FilePath $cerOutputPath -Force | Out-Null

            Write-Host "Signing MSIX with SignTool: $signTool"
            & $signTool sign /fd SHA256 /sha1 $cert.Thumbprint $outputPath
            if ($LASTEXITCODE -ne 0) {
                throw "SignTool self-signed signing failed (exit code $LASTEXITCODE)."
            }
            Write-Output "Sideload certificate ready: $cerOutputPath"
        }
        finally {
            Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($cert.Thumbprint)" -ErrorAction SilentlyContinue
        }
    }
    elseif ($SigningMode -eq 'signed') {
        if ([string]::IsNullOrWhiteSpace($PfxPath) -or -not (Test-Path -LiteralPath $PfxPath -PathType Leaf)) {
            throw "SigningMode 'signed' requires an existing -PfxPath."
        }
        $signArgs = @('sign', '/fd', 'SHA256', '/f', $PfxPath)
        if (-not [string]::IsNullOrEmpty($PfxPassword)) {
            $signArgs += @('/p', $PfxPassword)
        }
        if (-not [string]::IsNullOrWhiteSpace($TimestampUrl)) {
            $signArgs += @('/tr', $TimestampUrl, '/td', 'SHA256')
        }
        $signArgs += $outputPath

        Write-Host "Signing MSIX with SignTool: $signTool"
        & $signTool @signArgs
        if ($LASTEXITCODE -ne 0) {
            throw "SignTool signing failed (exit code $LASTEXITCODE)."
        }
    }

    Copy-Item -LiteralPath $licensePath -Destination (Join-Path $outputDirPath 'Phosphor-LICENSE.txt') -Force
    Write-Output "MSIX ready ($SigningMode): $outputPath"
}
finally {
    Pop-Location
}
