package com.airrelay.android.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import com.airrelay.android.BuildConfig
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.AppAppearanceMode
import com.airrelay.android.core.AudioBitratePreset
import com.airrelay.android.core.IdleAutoStopPreset
import com.airrelay.android.core.MaxReconnectAttemptsPreset
import com.airrelay.android.platform.VideoUdpSender
import com.airrelay.android.ui.components.AirRelayButton
import com.airrelay.android.ui.components.AirRelayButtonSize
import com.airrelay.android.ui.components.AirRelayButtonStyle
import com.airrelay.android.ui.components.SectionHeader
import com.airrelay.android.ui.components.SegmentedChoiceBar
import com.airrelay.android.ui.components.StatusBadgePill
import com.airrelay.android.ui.components.SurfaceCard
import com.airrelay.android.ui.theme.AirRelayTokens

/**
 * Tab 4: Settings ("设置") — full parity with iOS `SettingsTabView`:
 * 1. Launch & Automation (auto-start, default target, restore last only, interruption auto-resume)
 * 2. Audio & Transport (5-tier quality + Hi-Res 24-bit 2.30 Mbps, denoise, QUIC TLS 1.3, 440Hz test tone)
 * 3. Power & Reconnect Protection (idle auto-stop + max reconnect attempts)
 * 4. Appearance & Haptics (system/dark/light + haptics)
 * 5. Permissions & Diagnostics
 * 6. About & Local Device Name
 */
@Composable
fun SettingsTabScreen(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    onToggleAutoStart: (Boolean) -> Unit,
    onSelectAutoStartTarget: (String?) -> Unit,
    onToggleRestoreLastOnly: (Boolean) -> Unit,
    onToggleAutoResumeInterruption: (Boolean) -> Unit,
    onSelectBitrate: (AudioBitratePreset) -> Unit,
    onToggleHiRes24Bit: (Boolean) -> Unit,
    onToggleEncrypted: (Boolean) -> Unit,
    onSelectDenoise: (Int) -> Unit,
    onToggleTestTone: (Boolean) -> Unit,
    onSelectIdleAutoStop: (IdleAutoStopPreset) -> Unit,
    onSelectMaxReconnectAttempts: (MaxReconnectAttemptsPreset) -> Unit,
    onSelectAppearanceMode: (AppAppearanceMode) -> Unit,
    onToggleHaptics: (Boolean) -> Unit,
    onToggleDiagnosticLogging: (Boolean) -> Unit,
    onUpdateLocalDeviceName: (String) -> Unit,
    onOpenDiagnostics: () -> Unit,
    onOpenSystemSettings: () -> Unit
) {
    var showTargetMenu by remember { mutableStateOf(false) }
    var showRenameDialog by remember { mutableStateOf(false) }
    val paired = state.snapshot?.pairedDevices.orEmpty()
    val port = state.snapshot?.servicePort ?: 8899

    val leftColumnContent: @Composable () -> Unit = {
        // 1. Launch & Automation
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SectionHeader(title = "启动与自动化")
            SurfaceCard {
                SettingToggleRow(
                    title = "启动时自动开始串流",
                    subtitle = "打开应用后自动连接已配对电脑",
                    checked = state.autoStartStreamingOnLaunch,
                    onCheckedChange = onToggleAutoStart,
                    activeColor = AirRelayTokens.StatusGreen
                )

                if (state.autoStartStreamingOnLaunch) {
                    Spacer(modifier = Modifier.height(12.dp))
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(AirRelayTokens.SurfaceElevated)
                            .clickable { showTargetMenu = true }
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = "默认连接设备",
                            color = AirRelayTokens.TextPrimary,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium
                        )
                        Box {
                            Text(
                                text = state.autoStartTargetDisplayName,
                                color = AirRelayTokens.AccentCyan,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                            DropdownMenu(
                                expanded = showTargetMenu,
                                onDismissRequest = { showTargetMenu = false },
                                modifier = Modifier.background(AirRelayTokens.SurfaceElevated)
                            ) {
                                DropdownMenuItem(
                                    text = { Text("上次使用的设备", color = AirRelayTokens.TextPrimary, fontSize = 13.sp) },
                                    onClick = {
                                        showTargetMenu = false
                                        onSelectAutoStartTarget(null)
                                    }
                                )
                                paired.forEach { dev ->
                                    DropdownMenuItem(
                                        text = { Text(state.displayNameFor(dev), color = AirRelayTokens.TextPrimary, fontSize = 13.sp) },
                                        onClick = {
                                            showTargetMenu = false
                                            onSelectAutoStartTarget(dev.deviceId)
                                        }
                                    )
                                }
                            }
                        }
                    }

                    Spacer(modifier = Modifier.height(12.dp))
                    SettingToggleRow(
                        title = "仅恢复上次未停止的串流",
                        subtitle = "若上次退出前已手动停止，则不自动开启",
                        checked = state.restoreLastSessionStateOnly,
                        onCheckedChange = onToggleRestoreLastOnly,
                        activeColor = AirRelayTokens.StatusGreen
                    )
                }

                Spacer(modifier = Modifier.height(12.dp))
                SettingToggleRow(
                    title = "来电与语音结束后自动恢复",
                    subtitle = "系统通话或语音占用音频焦点时自动避让，结束后恢复",
                    checked = state.autoResumeAfterInterruption,
                    onCheckedChange = onToggleAutoResumeInterruption,
                    activeColor = AirRelayTokens.StatusGreen
                )
            }
        }

        // 2. Audio & Transport (with Hi-Res 24-bit)
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SectionHeader(title = "音频与传输")
            SurfaceCard {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "音频编码质量",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = state.bitratePreset.label,
                        color = if (state.bitratePreset.isHiRes24Bit) AirRelayTokens.StatusAmber else AirRelayTokens.AccentCyan,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        fontFamily = FontFamily.Monospace
                    )
                }
                Spacer(modifier = Modifier.height(10.dp))
                val primaryTiers = AudioBitratePreset.primaryTiers
                SegmentedChoiceBar(
                    options = primaryTiers.map { it.shortLabel },
                    selectedIndex = primaryTiers.indexOf(state.bitratePreset.primaryTierSelection).coerceAtLeast(0),
                    onSelect = { idx ->
                        val picked = primaryTiers[idx]
                        if (picked == AudioBitratePreset.LOSSLESS_PCM && state.bitratePreset.isHiRes24Bit) {
                            onSelectBitrate(AudioBitratePreset.HIRES_PCM_24)
                        } else {
                            onSelectBitrate(picked)
                        }
                    }
                )

                Spacer(modifier = Modifier.height(14.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier.weight(1f)
                    ) {
                        Text(
                            text = "Hi-Res 24-bit 无损母带",
                            color = AirRelayTokens.TextPrimary,
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Medium
                        )
                        StatusBadgePill(
                            text = "2.30 Mbps",
                            foreground = AirRelayTokens.StatusAmber,
                            background = AirRelayTokens.StatusAmber.copy(alpha = 0.16f)
                        )
                    }
                    Switch(
                        checked = state.bitratePreset.isHiRes24Bit,
                        onCheckedChange = onToggleHiRes24Bit,
                        colors = SwitchDefaults.colors(
                            checkedThumbColor = Color.White,
                            checkedTrackColor = AirRelayTokens.StatusAmber,
                            uncheckedThumbColor = AirRelayTokens.TextSecondary,
                            uncheckedTrackColor = AirRelayTokens.SurfaceElevated
                        )
                    )
                }

                Spacer(modifier = Modifier.height(14.dp))
                Text(
                    text = "语音降噪（发送端）",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Spacer(modifier = Modifier.height(8.dp))
                SegmentedChoiceBar(
                    options = listOf("关闭", "标准", "强效"),
                    selectedIndex = state.denoiseLevel.coerceIn(0, 2),
                    onSelect = onSelectDenoise
                )

                Spacer(modifier = Modifier.height(14.dp))
                SettingToggleRow(
                    title = "局域网加密传输 (QUIC TLS 1.3)",
                    subtitle = "关闭时走低延迟局域网 UDP 直连",
                    checked = state.encryptedTransport,
                    onCheckedChange = onToggleEncrypted,
                    activeColor = AirRelayTokens.StatusGreen
                )

                Spacer(modifier = Modifier.height(12.dp))
                SettingToggleRow(
                    title = "内置 440 Hz 测试音",
                    subtitle = "用于排查麦克风采集与网络链路",
                    checked = state.testToneEnabled,
                    onCheckedChange = onToggleTestTone
                )
            }
        }

        // 3. Power & Reconnect Protection
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SectionHeader(title = "省电与断线保护")
            SurfaceCard {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "闲置自动关闭串流",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Text(
                        text = state.idleAutoStopPreset.label,
                        color = AirRelayTokens.AccentCyan,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
                Spacer(modifier = Modifier.height(10.dp))
                SegmentedChoiceBar(
                    options = IdleAutoStopPreset.entries.map { it.shortLabel },
                    selectedIndex = IdleAutoStopPreset.entries.indexOf(state.idleAutoStopPreset).coerceAtLeast(0),
                    onSelect = { idx -> onSelectIdleAutoStop(IdleAutoStopPreset.entries[idx]) }
                )

                Spacer(modifier = Modifier.height(16.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "非正常断线最大重连次数",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Text(
                        text = state.maxReconnectAttempts.label,
                        color = AirRelayTokens.AccentCyan,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
                Spacer(modifier = Modifier.height(10.dp))
                SegmentedChoiceBar(
                    options = MaxReconnectAttemptsPreset.entries.map { it.shortLabel },
                    selectedIndex = MaxReconnectAttemptsPreset.entries.indexOf(state.maxReconnectAttempts).coerceAtLeast(0),
                    onSelect = { idx -> onSelectMaxReconnectAttempts(MaxReconnectAttemptsPreset.entries[idx]) }
                )
            }
        }
    }

    val rightColumnContent: @Composable () -> Unit = {
        // 4. Appearance & Haptics
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SectionHeader(title = "外观与交互")
            SurfaceCard {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "界面外观",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Text(
                        text = state.appearanceMode.label,
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 12.sp
                    )
                }
                Spacer(modifier = Modifier.height(10.dp))
                SegmentedChoiceBar(
                    options = AppAppearanceMode.entries.map { it.label },
                    selectedIndex = AppAppearanceMode.entries.indexOf(state.appearanceMode).coerceAtLeast(0),
                    onSelect = { idx -> onSelectAppearanceMode(AppAppearanceMode.entries[idx]) }
                )

                Spacer(modifier = Modifier.height(14.dp))
                SettingToggleRow(
                    title = "操作触觉反馈 (Haptics)",
                    subtitle = "切换标签、开关与主控按钮时提供轻触反馈",
                    checked = state.hapticsEnabled,
                    onCheckedChange = onToggleHaptics,
                    activeColor = AirRelayTokens.StatusGreen
                )
            }
        }

        // 5. Permissions & Diagnostics
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SectionHeader(title = "权限与诊断")
            SurfaceCard {
                PermissionRow(label = "麦克风（RECORD_AUDIO）", granted = state.hasMicPermission)
                Spacer(modifier = Modifier.height(10.dp))
                PermissionRow(label = "相机（CAMERA）", granted = state.hasCameraPermission)
                Spacer(modifier = Modifier.height(10.dp))
                PermissionRow(label = "前台服务通知（POST_NOTIFICATIONS）", granted = state.hasNotificationPermission)
                Spacer(modifier = Modifier.height(12.dp))
                SettingToggleRow(
                    title = "记录诊断日志",
                    subtitle = "仅记录连接状态、重连与性能事件，不含媒体内容",
                    checked = state.diagnosticLoggingEnabled,
                    onCheckedChange = onToggleDiagnosticLogging,
                    activeColor = AirRelayTokens.StatusGreen
                )
                Spacer(modifier = Modifier.height(14.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    AirRelayButton(
                        text = "系统权限设置",
                        onClick = onOpenSystemSettings,
                        style = AirRelayButtonStyle.Secondary,
                        size = AirRelayButtonSize.Standard,
                        modifier = Modifier.weight(1f)
                    )
                    AirRelayButton(
                        text = "实时链路诊断",
                        onClick = onOpenDiagnostics,
                        style = AirRelayButtonStyle.Secondary,
                        size = AirRelayButtonSize.Standard,
                        modifier = Modifier.weight(1f)
                    )
                }
            }
        }

        // 6. About & Local Device Name
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SectionHeader(title = "关于 AirRelay")
            SurfaceCard {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(AirRelayTokens.SurfaceElevated)
                        .clickable { showRenameDialog = true }
                        .padding(horizontal = 12.dp, vertical = 11.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(text = "本机名称", color = AirRelayTokens.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                    Text(text = "${state.localDeviceName} · 修改", color = AirRelayTokens.AccentCyan, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                }
                Spacer(modifier = Modifier.height(12.dp))
                AboutInfoRow("应用版本", "v${BuildConfig.VERSION_NAME}")
                AboutInfoRow("配对 / QUIC 端口", "$port")
                AboutInfoRow("免加密 UDP 端口", "${port + 1000}")
                AboutInfoRow("视频 H.264 UDP/TCP 端口", "${VideoUdpSender.videoPortFor(port)}")
                AboutInfoRow("传输引擎核心", "Rust Quinn + Mousiki Opus")
            }
        }
    }

    if (isLargeScreen) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            verticalAlignment = Alignment.Top
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                leftColumnContent()
            }
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                rightColumnContent()
            }
        }
    } else {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            leftColumnContent()
            rightColumnContent()
        }
    }

    if (showRenameDialog) {
        RenameLocalDeviceDialog(
            currentName = state.localDeviceName,
            onDismiss = { showRenameDialog = false },
            onSave = { newName ->
                showRenameDialog = false
                onUpdateLocalDeviceName(newName)
            }
        )
    }
}

@Composable
private fun RenameLocalDeviceDialog(
    currentName: String,
    onDismiss: () -> Unit,
    onSave: (String) -> Unit
) {
    var draft by remember { mutableStateOf(currentName) }
    Dialog(onDismissRequest = onDismiss) {
        SurfaceCard(cornerRadius = 22.dp, contentPadding = 20.dp) {
            Text(
                text = "修改本机名称",
                color = AirRelayTokens.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.Bold
            )
            Spacer(modifier = Modifier.height(6.dp))
            Text(
                text = "该名称用于局域网设备发现与配对展示，留空则恢复系统默认设备名。",
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp
            )
            Spacer(modifier = Modifier.height(12.dp))
            OutlinedTextField(
                value = draft,
                onValueChange = { draft = it },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(12.dp),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedContainerColor = AirRelayTokens.SurfaceElevated,
                    unfocusedContainerColor = AirRelayTokens.SurfaceElevated,
                    focusedBorderColor = Color.Transparent,
                    unfocusedBorderColor = Color.Transparent,
                    focusedTextColor = AirRelayTokens.TextPrimary,
                    unfocusedTextColor = AirRelayTokens.TextPrimary
                )
            )
            Spacer(modifier = Modifier.height(14.dp))
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                AirRelayButton(
                    text = "取消",
                    onClick = onDismiss,
                    style = AirRelayButtonStyle.Secondary,
                    size = AirRelayButtonSize.Standard,
                    modifier = Modifier.weight(1f)
                )
                AirRelayButton(
                    text = "保存",
                    onClick = { onSave(draft) },
                    style = AirRelayButtonStyle.Primary,
                    size = AirRelayButtonSize.Standard,
                    modifier = Modifier.weight(1f)
                )
            }
        }
    }
}

@Composable
private fun AboutInfoRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 5.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(text = label, color = AirRelayTokens.TextSecondary, fontSize = 12.sp)
        Text(text = value, color = AirRelayTokens.TextPrimary, fontSize = 12.sp, fontFamily = FontFamily.Monospace)
    }
}

@Composable
private fun SettingToggleRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    activeColor: Color = AirRelayTokens.AccentCyan
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
            Text(
                text = title,
                color = AirRelayTokens.TextPrimary,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium
            )
            Text(
                text = subtitle,
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp
            )
        }
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color.White,
                checkedTrackColor = activeColor,
                uncheckedThumbColor = AirRelayTokens.TextSecondary,
                uncheckedTrackColor = AirRelayTokens.SurfaceElevated
            )
        )
    }
}

@Composable
private fun PermissionRow(label: String, granted: Boolean) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Text(text = label, color = AirRelayTokens.TextPrimary, fontSize = 13.sp)
        StatusBadgePill(
            text = if (granted) "已授权" else "未授权",
            foreground = if (granted) AirRelayTokens.StatusGreen else AirRelayTokens.StatusAmber,
            background = (if (granted) AirRelayTokens.StatusGreen else AirRelayTokens.StatusAmber).copy(alpha = 0.16f)
        )
    }
}
