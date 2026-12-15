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
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.ActivePairing
import com.airrelay.android.ui.components.AirRelayButton
import com.airrelay.android.ui.components.AirRelayButtonSize
import com.airrelay.android.ui.components.AirRelayButtonStyle
import com.airrelay.android.ui.components.IconBadgeBox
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
                    tint = AirRelayTokens.AccentCyan,
                    background = AirRelayTokens.AccentCyan.copy(alpha = 0.16f),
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
                    text = if (pairing.localConfirmed) "等待对端" else "配对码一致",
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

@Composable
fun DiagnosticsDialog(
    state: AirRelayUiState,
    onDismiss: () -> Unit
) {
    val snap = state.snapshot
    val streaming = snap?.streaming
    val receiving = snap?.receiving

    Dialog(onDismissRequest = onDismiss) {
        SurfaceCard(containerColor = AirRelayTokens.SurfaceCard, cornerRadius = 24.dp, contentPadding = 20.dp) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "实时链路诊断",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Bold
                )
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .background(AirRelayTokens.SurfaceElevated)
                        .clickable(onClick = onDismiss)
                        .padding(horizontal = 10.dp, vertical = 6.dp)
                ) {
                    Text(
                        text = "完成",
                        color = AirRelayTokens.AccentCyan,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
            }

            Spacer(modifier = Modifier.height(14.dp))
            DiagnosticMetricRow("本机服务端口", "${snap?.servicePort ?: 8899}")
            DiagnosticMetricRow("发送状态", streaming?.status ?: "idle")
            DiagnosticMetricRow("发送延迟", streaming?.latencyMs?.let { "$it ms" } ?: "—")
            DiagnosticMetricRow("已发包 / 丢帧", "${streaming?.packetsSent ?: 0} / ${streaming?.droppedTxFrames ?: 0}")
            DiagnosticMetricRow("接收延迟", receiving?.latencyMs?.let { "$it ms" } ?: "—")
            DiagnosticMetricRow("接收缓冲深度", "${receiving?.bufferDepthMs ?: 0} ms")
            DiagnosticMetricRow("已收包 / 溢出丢弃", "${receiving?.packetsReceived ?: 0} / ${receiving?.overflowDrops ?: 0}")
            DiagnosticMetricRow("视频推流", if (state.videoTelemetry.active) "${state.videoTelemetry.resolutionLabel} @ ${state.videoTelemetry.fps}fps" else "未开启")
        }
    }
}

@Composable
private fun DiagnosticMetricRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(text = label, color = AirRelayTokens.TextSecondary, fontSize = 13.sp)
        Text(
            text = value,
            color = AirRelayTokens.TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            fontFamily = FontFamily.Monospace
        )
    }
}
