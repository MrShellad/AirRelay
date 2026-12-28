<img src="logo.svg" alt="AirRelay logo" width="80">

# AirRelay

[简体中文](README.md) · **English** · [日本語](README.ja.md)

**Stream audio and video between a Windows PC and your phone.**

Listen to PC audio through your phone or its headphones, use your phone as a wireless microphone, or send its camera or screen to your PC. Devices pair and stream over your local network without an account.

| What you want to do | Where to start |
| --- | --- |
| Listen to PC audio on your phone | Choose an audio source in the Windows mixer and send the mix to your phone. |
| Use your phone as a wireless microphone | Turn on microphone streaming on your phone and add it as an input track in the Windows mixer. |
| View your phone's camera or screen on your PC | Start a video stream on your phone and preview it in AirRelay on Windows. |
| Use phone audio or video in OBS or a meeting app | Set up a Windows virtual microphone or camera and select it as an input in the app. |

## Screenshots

### Windows Desktop (Multi-track Mixer & Output Routes)

![AirRelay Windows desktop multi-track mixer and output routes](screenshot/PC.png)

*Create per-app or device audio tracks, monitor live levels, latency, and bitrate, and route audio to phones, local monitoring, and virtual microphones simultaneously.*

### Mobile (iOS / iPadOS Streaming Console)

![AirRelay iPad streaming interface showing audio capture, speaker playback, and screen broadcast](screenshot/iPhone.PNG)

*Manage paired connection status, wireless microphone capture, PC audio playback, and camera or screen broadcast streaming in one view (Android also provides adaptive phone and tablet layouts).*

## Installation

| Platform | How to install |
| --- | --- |
| **Windows 11 x64** | Install the MSI and open AirRelay from the Start menu, or run the portable EXE directly. To create either package from source, see the [Windows packaging guide](about/windows-packaging.md). |
| **Android 10 or later** | Install an APK that matches your device architecture. Get a debug APK from the [Build Android APK workflow](https://github.com/MrShellad/AirRelay/actions/workflows/android-build.yml) or [build from source](apps/android/README.md). |
| **iOS 16 or later** | Install a signed IPA, or sign an unsigned build before sideloading it. See the [iOS build and installation guide](apps/ios/README.md). |

## Pair your devices

1. Connect both devices to the same local network and open AirRelay on each. The PC can connect to the router over Ethernet while the phone uses the router's Wi-Fi.
2. Open **Devices** (**设备**) on your phone and choose your PC from the local network list. You can also scan the pairing QR code shown on the PC or enter its local IP address and service port manually.
3. Check that both devices show the same **six-digit pairing code**, then confirm on both.

## Start streaming

### Listen to PC audio on your phone

1. In the Windows **Mixer**, select **Add track** and choose a local audio source.
2. Under **Output routes**, enable your paired phone.
3. On Android, open the streaming tab and enable **接收电脑声音（本机监听）** (receive PC audio). On iOS, open **Stream**, enable the speaker toggle (**扬声器**), select your PC, and tap **Start streaming**. To listen through headphones, connect them to your phone.

### Use your phone as a microphone

1. On your phone's streaming tab, select the paired PC. On Android, enable **无线麦克风** (wireless microphone). On iOS, enable audio capture (**音频采集**), select the microphone (**麦克风**), and tap **Start streaming**. Grant microphone permission when prompted.
2. Add an **Input track** for the phone from the Windows device sidebar. Use the mixer to adjust the volume or turn on **Local monitoring**.
3. To send audio to OBS or a meeting app, select a configured virtual microphone backend in AirRelay under **Settings → Audio & Video**, then choose the corresponding microphone in the other app. See the [virtual microphone guide](native/virtual-mic/README.md) for backend options.

### Send phone video to your PC

1. On your phone's video tab, select the paired PC and choose your camera or screen as the source. Start streaming and grant the requested permission.
2. In the Windows device sidebar, select **Use for video** for your phone to open a preview.
3. To use the feed as a camera in OBS or a meeting app, [set up the Windows virtual camera](native/virtual-camera/README.md) and choose **AirRelay Camera** in that app.

The Windows MSI installs the AirRelay desktop app. Set up virtual microphones and cameras separately.

## Troubleshooting

- **Your PC doesn't appear.** Check that AirRelay is open on both devices and that they can reach each other over the local network. Guest networks may isolate devices. If discovery fails, try pairing by QR code or entering the PC's local IP address and service port.
- **Your phone is paired but plays no sound.** Check for signal on the Windows mixer track, confirm that the phone is enabled as an output route, and check that audio reception is on in the mobile app.
- **Streaming stutters when the phone is far from the router.** If the phone is near the PC, join the Windows mobile hotspot and connect to AirRelay using the PC's hotspot IP address. Pairing requires an existing IP connection between the devices. In-app Wi-Fi Direct setup is not yet available.
- **Streaming continues after you close the Windows window.** If AirRelay is configured to run in the background when its window closes, choose **Exit** from the system tray or disable the relevant output route.

## Run from source

On Windows 11, install Rust stable and the MSVC build tools, then run this command from the repository root.

```powershell
cargo run -p airrelay-desktop
```

See also the [project overview](about/README.md), [Android build guide](apps/android/README.md), and [iOS build guide](apps/ios/README.md).
