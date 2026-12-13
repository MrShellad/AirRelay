#!/usr/bin/env bash
set -euo pipefail

# Builds `crates/relay-ios-ffi` into `apps/ios/Frameworks/AirRelayCoreFFI.xcframework`.
# Usage:
#   ./scripts/build-ios-xcframework.sh [device|simulator|both] [release|debug]

MODE="${1:-device}"
PROFILE="${2:-release}"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HEADERS_DIR="${ROOT_DIR}/crates/relay-ios-ffi/include"
OUT_XCFRAMEWORK="${ROOT_DIR}/apps/ios/Frameworks/AirRelayCoreFFI.xcframework"

CARGO_PROFILE_FLAG="--release"
PROFILE_DIR="release"
if [[ "${PROFILE}" == "debug" ]]; then
  CARGO_PROFILE_FLAG=""
  PROFILE_DIR="debug"
fi

export IPHONEOS_DEPLOYMENT_TARGET="16.0"

XCFRAMEWORK_ARGS=()

build_target() {
  local target="$1"
  echo "==> Building relay-ios-ffi for ${target} (${PROFILE_DIR})"
  rustup target add "${target}"
  cargo build \
    --manifest-path "${ROOT_DIR}/Cargo.toml" \
    -p relay-ios-ffi \
    --target "${target}" \
    ${CARGO_PROFILE_FLAG}

  local lib_path="${ROOT_DIR}/target/${target}/${PROFILE_DIR}/librelay_ios_ffi.a"
  if [[ ! -f "${lib_path}" ]]; then
    echo "ERROR: Expected static library not found at ${lib_path}" >&2
    exit 1
  fi
  XCFRAMEWORK_ARGS+=(-library "${lib_path}" -headers "${HEADERS_DIR}")
}

case "${MODE}" in
  device)
    build_target "aarch64-apple-ios"
    ;;
  simulator)
    build_target "aarch64-apple-ios-sim"
    ;;
  both)
    build_target "aarch64-apple-ios"
    build_target "aarch64-apple-ios-sim"
    ;;
  *)
    echo "Unknown mode: ${MODE} (expected device | simulator | both)" >&2
    exit 1
    ;;
esac

mkdir -p "$(dirname "${OUT_XCFRAMEWORK}")"
rm -rf "${OUT_XCFRAMEWORK}"

echo "==> Packaging ${OUT_XCFRAMEWORK}"
xcodebuild -create-xcframework \
  "${XCFRAMEWORK_ARGS[@]}" \
  -output "${OUT_XCFRAMEWORK}"

echo "==> Done: ${OUT_XCFRAMEWORK}"
