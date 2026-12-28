# AirRelay Windows Virtual Camera Media Source (`MFCreateVirtualCamera`)

Thin Windows 11 (Build 22000+) Media Foundation COM media source DLL that reads lock-free
double-buffered BGRA32 frames published by `AirRelay` (`crates/relay-windows/src/virtual_cam.rs`)
via `Local\AirRelayVirtualCameraFrame`.

## Architecture Boundary

- **Zero networking / zero pairing / zero UI**: This COM DLL is a pure frame consumer.
- **IPC Contract**: `include/airrelay_vcam_ipc.h` matches `crates/relay-core/src/virtual_cam.rs`
  (`64`-byte `AirRelayVcamHeader` + `2` × `1920x1080` BGRA32 slots).
- **COM CLSID**: `{7A9E4C2B-6F1D-4E8A-B3C5-9D2E1F0A8B4C}` (`AirRelay Camera`).

## Build & Register (Windows 11 + Visual Studio 2022)

```powershell
cmake -S native/virtual-camera -B native/virtual-camera/build -A x64
cmake --build native/virtual-camera/build --config Release
regsvr32 native/virtual-camera/build/Release/AirRelayVirtualCam.dll
```

After registering `AirRelayVirtualCam.dll`, AirRelay Desktop automatically detects the COM source
and activates `AirRelay Camera` via `MFCreateVirtualCamera` whenever virtual camera forwarding is enabled.
