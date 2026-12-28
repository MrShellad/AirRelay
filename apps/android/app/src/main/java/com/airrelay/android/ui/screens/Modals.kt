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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.ActivePairing
import com.airrelay.android.ui.components.AirRelayButton
import com.airrelay.android.ui.components.AirRelayButtonSize
import com.airrelay.android.ui.components.AirRelayButtonStyle
import com.airrelay.android.ui.components.IconBadgeBox
import com.airrelay.android.ui.components.SectionHeader
import com.airrelay.android.ui.components.StatusBadgePill
import com.airrelay.android.ui.components.StatusDot
import com.airrelay.android.ui.components.SurfaceCard
import com.airrelay.android.ui.theme.AirRelayIcon
import com.airrelay.android.ui.theme.AirRelayTokens

@Composable
fun PairingConfirmDialog(
    pairing: ActivePairing,
    onConfirm: () -> Unit,
    onReject: () -> Unit
) {
    Dialog(onDismissRequest = onReject) {
        SurfaceCard(containerColor = AirRelayTokens.SurfaceCard, cornerRadius = 24.dp, contentPadding = 20.dp) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                IconBadgeBox(
                    icon = AirRelayIcon.ShieldCheck,
                    tint = AirRelayTokens.ActionPrimary,
                    background = AirRelayTokens.ActionPrimary.copy(alpha = 0.16f),
                    boxSize = 40.dp,
                    iconSize = 22.dp
                )
                Column {
                    Text(
                        text = "确认 6 位配对码",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.Bold
                    )
                    Text(
                        text = "${pairing.peerName} (${pairing.peerAddress})",
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 12.sp
                    )
                }
            }

            Spacer(modifier = Modifier.height(18.dp))

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(16.dp))
                    .background(AirRelayTokens.SurfaceElevated)
                    .padding(vertical = 20.dp),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    text = pairing.codeGrouped,
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 34.sp,
                    fontWeight = FontWeight.Bold,
                    fontFamily = FontFamily.Monospace,
                    letterSpacing = 4.sp,
                    textAlign = TextAlign.Center
                )
            }

            Spacer(modifier = Modifier.height(12.dp))
            Text(
                text = if (pairing.localConfirmed) {
                    "本机已确认，等待对端点击确认…（剩余 ${pairing.remainingSeconds} 秒）"
                } else {
                    "请核对两端显示的 6 位数字完全一致后再确认（剩余 ${pairing.remainingSeconds} 秒）"
                },
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth()
            )

            Spacer(modifier = Modifier.height(18.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                AirRelayButton(
                    text = "拒绝",
                    onClick = onReject,
                    style = AirRelayButtonStyle.DangerTint,
                    size = AirRelayButtonSize.Standard,
                    modifier = Modifier.weight(1f)
                )
                AirRelayButton(
                    text = if (pairing.localConfirmed) "等待中" else "确认配对",
                    onClick = onConfirm,
                    style = AirRelayButtonStyle.Primary,
                    size = AirRelayButtonSize.Standard,
                    enabled = !pairing.localConfirmed,
                    modifier = Modifier.weight(1f)
                )
            }
        }
    }
}

/**
 * Multi-select remote routing dialog opened from the Stream tab Hero card.
 * Mirrors `apps/ios/Sources/UI/RemoteRoutingSheetView.swift`.
 */
@Composable
fun RemoteRoutingDialog(
    state: AirRelayUiState,
    onToggleSendTarget: (String, Boolean) -> Unit,
    onToggleReceiveSource: (String, Boolean) -> Unit,
    onManageDevices: () -> Unit,
    onDismiss: () -> Unit
) {
    val paired = state.snapshot?.pairedDevices.orEmpty()
    val sendCount = state.sendTargetDevices.count()
    val recvCount = state.receiveSourceDevices.count()

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        SurfaceCard(
            containerColor = AirRelayTokens.SurfaceCanvas,
            cornerRadius = 24.dp,
            contentPadding = 20.dp,
            modifier = Modifier
                .padding(horizontal = 20.dp, vertical = 24.dp)
                .widthIn(max = 560.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "音频路由",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    AirRelayButton(
                        text = "管理",
                        onClick = {
                            onDismiss()
                            onManageDevices()
                        },
                        style = AirRelayButtonStyle.Secondary,
                        size = AirRelayButtonSize.Compact
                    )
                    AirRelayButton(
                        text = "完成",
                        onClick = onDismiss,
                        style = AirRelayButtonStyle.Primary,
                        size = AirRelayButtonSize.Compact
                    )
                }
            }

            Spacer(modifier = Modifier.height(14.dp))

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 460.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                if (paired.isEmpty()) {
                    SurfaceCard {
                        Text(
                            text = "尚未配对远端设备",
                            color = AirRelayTokens.TextPrimary,
                            fontSize = 15.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Spacer(modifier = Modifier.height(6.dp))
                        Text(
                            text = "请先前往「设备」页通过局域网发现、扫码或手动输入 IP 完成 6 位配对。",
                            color = AirRelayTokens.TextSecondary,
                            fontSize = 12.sp
                        )
                    }
                } else {
                    SurfaceCard(contentPadding = 12.dp) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                StatusBadgePill(
                                    text = "输入轨 $sendCount 台",
                                    foreground = if (sendCount > 0) AirRelayTokens.ActionPrimary else AirRelayTokens.TextSecondary,
                                    background = (if (sendCount > 0) AirRelayTokens.ActionPrimary else AirRelayTokens.TextSecondary).copy(alpha = 0.15f)
                                )
                                StatusBadgePill(
                                    text = "输出轨 $recvCount 台",
                                    foreground = if (recvCount > 0) AirRelayTokens.AccentCyan else AirRelayTokens.TextSecondary,
                                    background = (if (recvCount > 0) AirRelayTokens.AccentCyan else AirRelayTokens.TextSecondary).copy(alpha = 0.15f)
                                )
                            }
                            Text(text = "支持多选", color = AirRelayTokens.TextSecondary, fontSize = 11.sp)
                        }
                    }

                    paired.forEach { device ->
                        val isSend = state.isSendTargetEnabled(device.deviceId)
                        val isRecv = state.isReceiveSourceEnabled(device.deviceId)
                        SurfaceCard {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(12.dp)
                            ) {
                                IconBadgeBox(
                                    icon = AirRelayIcon.forDeviceIconKind(state.iconKindFor(device)),
                                    tint = if (isSend || isRecv) AirRelayTokens.ActionPrimary else AirRelayTokens.TextSecondary,
                                    background = if (isSend || isRecv) AirRelayTokens.ActionPrimary.copy(alpha = 0.15f) else AirRelayTokens.SurfaceElevated,
                                    boxSize = 44.dp,
                                    iconSize = 20.dp
                                )
                                Column(modifier = Modifier.weight(1f)) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                                    ) {
                                        StatusDot(
                                            color = if (device.online) AirRelayTokens.StatusGreen else AirRelayTokens.TextMuted,
                                            size = 7.dp
                                        )
                                        Text(
                                            text = state.displayNameFor(device),
                                            color = AirRelayTokens.TextPrimary,
                                            fontSize = 14.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                    }
                                    Text(
                                        text = "${device.address} · ${device.transportBadge}",
                                        color = AirRelayTokens.TextSecondary,
                                        fontSize = 11.sp,
                                        fontFamily = FontFamily.Monospace
                                    )
                                }
                            }
                            Spacer(modifier = Modifier.height(10.dp))
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(10.dp)
                            ) {
                                RouteChipButton(
                                    label = if (isSend) "输入轨 ✓" else "输入轨",
                                    selected = isSend,
                                    accent = AirRelayTokens.ActionPrimary,
                                    onClick = { onToggleSendTarget(device.deviceId, !isSend) },
                                    modifier = Modifier.weight(1f)
                                )
                                RouteChipButton(
                                    label = if (isRecv) "输出轨 ✓" else "输出轨",
                                    selected = isRecv,
                                    accent = AirRelayTokens.AccentCyan,
                                    onClick = { onToggleReceiveSource(device.deviceId, !isRecv) },
                                    modifier = Modifier.weight(1f)
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun RouteChipButton(
    label: String,
    selected: Boolean,
    accent: androidx.compose.ui.graphics.Color,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .background(if (selected) accent.copy(alpha = 0.16f) else AirRelayTokens.SurfaceElevated)
            .clickable(onClick = onClick)
            .padding(vertical = 9.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = if (selected) accent else AirRelayTokens.TextSecondary,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold
        )
    }
}

/**
 * Full Diagnostics & Telemetry modal aligned with `apps/ios/Sources/UI/StatusTabView.swift`.
 * Supports Reset Diagnostics, Copy Diagnostics Report, Permission Checklist, Event Log, and 2-column Pad layout.
 */
@Composable
fun DiagnosticsDialog(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    onResetDiagnostics: () -> Unit,
    onBuildReportText: () -> String,
    onDismiss: () -> Unit
) {
    val clipboard = LocalClipboardManager.current
    var copiedNotice by remember { mutableStateOf(false) }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        SurfaceCard(
            containerColor = AirRelayTokens.SurfaceCanvas,
            cornerRadius = 24.dp,
            contentPadding = 20.dp,
            modifier = Modifier
                .padding(horizontal = 18.dp, vertical = 24.dp)
                .widthIn(max = if (isLargeScreen) 920.dp else 540.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "诊断信息",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    AirRelayButton(
                        text = "重置",
                        onClick = onResetDiagnostics,
                        style = AirRelayButtonStyle.Secondary,
                        size = AirRelayButtonSize.Compact
                    )
                    AirRelayButton(
                        text = if (copiedNotice) "已复制" else "复制",
                        onClick = {
                            clipboard.setText(AnnotatedString(onBuildReportText()))
                            copiedNotice = true
                        },
                        style = AirRelayButtonStyle.Secondary,
                        size = AirRelayButtonSize.Compact
                    )
                    AirRelayButton(
                        text = "完成",
                        onClick = onDismiss,
                        style = AirRelayButtonStyle.Primary,
                        size = AirRelayButtonSize.Compact
                    )
                }
            }

            Spacer(modifier = Modifier.height(14.dp))

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 520.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                if (isLargeScreen) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                        verticalAlignment = Alignment.Top
                    ) {
                        Column(
                            modifier = Modifier.weight(1f),
                            verticalArrangement = Arrangement.spacedBy(12.dp)
                        ) {
                            TelemetryMetricsCard(state = state)
                        }
                        Column(
                            modifier = Modifier.weight(1f),
                            verticalArrangement = Arrangement.spacedBy(12.dp)
                        ) {
                            EventLogCard(state = state)
                        }
                    }
                } else {
                    TelemetryMetricsCard(state = state)
                    EventLogCard(state = state)
                }
            }
        }
    }
}

@Composable
private fun TelemetryMetricsCard(state: AirRelayUiState) {
    val snap = state.snapshot
    val streaming = snap?.streaming
    val receiving = snap?.receiving

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(title = "音频引擎与网络遥测")
        SurfaceCard {
            DiagnosticMetricRow("本机服务端口", "${snap?.servicePort ?: 8899}")
            DiagnosticMetricRow("采集模式", state.audioCaptureMode.title)
            DiagnosticMetricRow("编码质量", state.bitratePreset.label)
            DiagnosticMetricRow("发送状态", streaming?.status ?: "idle")
            DiagnosticMetricRow("发送延迟", streaming?.latencyMs?.let { "$it ms" } ?: "—")
            DiagnosticMetricRow("已发包 / 丢帧", "${streaming?.packetsSent ?: 0} / ${streaming?.droppedTxFrames ?: 0}")
            DiagnosticMetricRow("接收延迟", receiving?.latencyMs?.let { "$it ms" } ?: "—")
            DiagnosticMetricRow("接收缓冲深度", "${receiving?.bufferDepthMs ?: 0} ms")
            DiagnosticMetricRow("已收包 / 溢出丢弃", "${receiving?.packetsReceived ?: 0} / ${receiving?.overflowDrops ?: 0}")
            DiagnosticMetricRow(
                "视频推流",
                if (state.videoTelemetry.active) {
                    "${state.videoTelemetry.resolutionLabel} @ ${state.videoTelemetry.fps} fps"
                } else {
                    "未开启"
                }
            )
            DiagnosticMetricRow("视频已发 / 丢帧", "${state.videoTelemetry.framesSent} / ${state.videoTelemetry.droppedFrames}")
        }
    }
}

@Composable
private fun EventLogCard(state: AirRelayUiState) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(title = "运行事件日志")
        SurfaceCard {
            if (state.diagnosticLogs.isEmpty()) {
                Text(
                    text = "暂无运行事件记录。",
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 12.sp
                )
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    state.diagnosticLogs.take(20).forEach { entry ->
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.Top
                        ) {
                            Text(
                                text = entry.timestamp,
                                color = AirRelayTokens.TextMuted,
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace
                            )
                            Text(
                                text = entry.message,
                                color = if (entry.isWarning) AirRelayTokens.StatusAmber else AirRelayTokens.TextPrimary,
                                fontSize = 12.sp,
                                modifier = Modifier.weight(1f)
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun DiagnosticMetricRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 5.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(text = label, color = AirRelayTokens.TextSecondary, fontSize = 12.sp)
        Text(
            text = value,
            color = AirRelayTokens.TextPrimary,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            fontFamily = FontFamily.Monospace
        )
    }
}
