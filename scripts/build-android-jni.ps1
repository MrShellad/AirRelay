<#
.SYNOPSIS
    Cross-compiles `crates/relay-android-ffi` into Android JNI `.so` libraries with 16 KB page alignment.
.EXAMPLE
    ./scripts/build-android-jni.ps1 -Profile release -Abis arm64-v8a
#>
param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "release",
    [string[]]$Abis = @("arm64-v8a")
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")

function Find-NdkRoot {
    if ($env:ANDROID_NDK_HOME -and (Test-Path $env:ANDROID_NDK_HOME)) {
        return $env:ANDROID_NDK_HOME
    }
    $sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME }
           elseif ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT }
           else { Join-Path $env:LOCALAPPDATA "Android\Sdk" }
    $ndkParent = Join-Path $sdk "ndk"
    if (-not (Test-Path $ndkParent)) {
        throw "Android NDK not found under $ndkParent. Set ANDROID_NDK_HOME or install NDK via SDK Manager."
    }
    $latest = Get-ChildItem -Directory $ndkParent | Sort-Object Name -Descending | Select-Object -First 1
    if (-not $latest) {
        throw "No NDK version directory found under $ndkParent."
    }
    return $latest.FullName
}

$ndkRoot = Find-NdkRoot
$toolchainBin = Join-Path $ndkRoot "toolchains\llvm\prebuilt\windows-x86_64\bin"
if (-not (Test-Path $toolchainBin)) {
    throw "NDK LLVM toolchain not found at $toolchainBin"
}

$abiMap = @{
    "arm64-v8a"   = @{ Target = "aarch64-linux-android";  Env = "AARCH64_LINUX_ANDROID";  ClangPrefix = "aarch64-linux-android29" }
    "armeabi-v7a" = @{ Target = "armv7-linux-androideabi"; Env = "ARMV7_LINUX_ANDROIDEABI"; ClangPrefix = "armv7a-linux-androideabi29" }
    "x86_64"      = @{ Target = "x86_64-linux-android";   Env = "X86_64_LINUX_ANDROID";   ClangPrefix = "x86_64-linux-android29" }
}

$jniLibsRoot = Join-Path $RepoRoot "apps\android\app\src\main\jniLibs"
$arPath = Join-Path $toolchainBin "llvm-ar.exe"

Push-Location $RepoRoot
try {
    foreach ($abi in $Abis) {
        if (-not $abiMap.ContainsKey($abi)) {
            throw "Unsupported ABI: $abi. Supported: $($abiMap.Keys -join ', ')"
        }
        $info = $abiMap[$abi]
        $target = $info.Target
        $linker = Join-Path $toolchainBin "$($info.ClangPrefix)-clang.cmd"
        if (-not (Test-Path $linker)) {
            throw "NDK linker not found: $linker"
        }

        Write-Host "==> Building relay-android-ffi for $abi ($target, $Profile)..." -ForegroundColor Cyan

        Set-Item -Path "Env:CARGO_TARGET_$($info.Env)_LINKER" -Value $linker
        Set-Item -Path "Env:CARGO_TARGET_$($info.Env)_AR" -Value $arPath
        Set-Item -Path "Env:CC_$($target -replace '-', '_')" -Value $linker
        Set-Item -Path "Env:AR_$($target -replace '-', '_')" -Value $arPath
        Set-Item -Path "Env:CARGO_TARGET_$($info.Env)_RUSTFLAGS" -Value "-C link-arg=-Wl,-z,max-page-size=16384"

        $cargoArgs = @("build", "-p", "relay-android-ffi", "--target", $target)
        if ($Profile -eq "release") {
            $cargoArgs += "--release"
        }
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed for $target with exit code $LASTEXITCODE"
        }

        $builtSo = Join-Path $RepoRoot "target\$target\$Profile\librelay_android_ffi.so"
        $outDir = Join-Path $jniLibsRoot $abi
        New-Item -ItemType Directory -Path $outDir -Force | Out-Null
        Copy-Item -Path $builtSo -Destination (Join-Path $outDir "librelay_android_ffi.so") -Force
        Write-Host "    Copied to $outDir\librelay_android_ffi.so" -ForegroundColor Green
    }
}
finally {
    Pop-Location
}
