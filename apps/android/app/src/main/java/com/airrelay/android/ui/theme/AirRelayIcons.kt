package com.airrelay.android.ui.theme

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.airrelay.android.R
import com.airrelay.android.core.AppTab
import com.airrelay.android.core.PeerDeviceKind

/**
 * Centralized Phosphor Icons (`fill` weight) registry for the Android UI layer.
 * Never mix other icon libraries or emoji into functional controls.
 */
enum class AirRelayIcon(@DrawableRes val resId: Int) {
    Broadcast(R.drawable.ic_ph_broadcast),
    Microphone(R.drawable.ic_ph_microphone),
    SpeakerHigh(R.drawable.ic_ph_speaker_high),
    SpeakerLow(R.drawable.ic_ph_speaker_low),
    SpeakerNone(R.drawable.ic_ph_speaker_none),
    SpeakerX(R.drawable.ic_ph_speaker_x),
    Headphones(R.drawable.ic_ph_headphones),
    VideoCamera(R.drawable.ic_ph_video_camera),
    Desktop(R.drawable.ic_ph_device_pc),
    DevicePc(R.drawable.ic_ph_device_pc),
    DeviceMac(R.drawable.ic_ph_device_mac),
    DevicePhone(R.drawable.ic_ph_device_phone),
    DevicePad(R.drawable.ic_ph_device_pad),
    WifiHigh(R.drawable.ic_ph_wifi_high),
    QrCode(R.drawable.ic_ph_qr_code),
    Gear(R.drawable.ic_ph_gear),
    Refresh(R.drawable.ic_ph_arrow_clockwise),
    Play(R.drawable.ic_ph_play),
    Pause(R.drawable.ic_ph_pause),
    Stop(R.drawable.ic_ph_stop),
    Close(R.drawable.ic_ph_x),
    Warning(R.drawable.ic_ph_warning),
    ShieldCheck(R.drawable.ic_ph_shield_check);

    companion object {
        fun forTab(tab: AppTab): AirRelayIcon = when (tab) {
            AppTab.STREAM -> Broadcast
            AppTab.VIDEO -> VideoCamera
            AppTab.DEVICES -> Desktop
            AppTab.SETTINGS -> Gear
        }

        fun forDeviceIconKind(iconKind: com.airrelay.android.core.DeviceIconKind): AirRelayIcon = when (iconKind) {
            com.airrelay.android.core.DeviceIconKind.PC -> DevicePc
            com.airrelay.android.core.DeviceIconKind.MAC -> DeviceMac
            com.airrelay.android.core.DeviceIconKind.PHONE -> DevicePhone
            com.airrelay.android.core.DeviceIconKind.PAD -> DevicePad
        }

        fun forDevice(kind: PeerDeviceKind, name: String): AirRelayIcon =
            forDeviceIconKind(com.airrelay.android.core.DeviceIconKind.infer(kind, name))
    }
}

@Composable
fun PhosphorIcon(
    icon: AirRelayIcon,
    contentDescription: String?,
    modifier: Modifier = Modifier,
    size: Dp = 20.dp,
    tint: Color = AirRelayTokens.TextPrimary
) {
    Icon(
        painter = painterResource(id = icon.resId),
        contentDescription = contentDescription,
        modifier = modifier.size(size),
        tint = tint
    )
}
