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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.DeviceIconKind
import com.airrelay.android.core.DiscoveredPeer
import com.airrelay.android.core.PairedDevice
import com.airrelay.android.ui.components.AirRelayButton
import com.airrelay.android.ui.components.AirRelayButtonSize
import com.airrelay.android.ui.components.AirRelayButtonStyle
import com.airrelay.android.ui.components.IconBadgeBox
import com.airrelay.android.ui.components.SectionHeader
import com.airrelay.android.ui.components.SegmentedChoiceBar
import com.airrelay.android.ui.components.StatusBadgePill
import com.airrelay.android.ui.components.StatusDot
import com.airrelay.android.ui.components.SurfaceCard
import com.airrelay.android.ui.theme.AirRelayIcon
import com.airrelay.android.ui.theme.AirRelayTokens
import com.airrelay.android.ui.theme.PhosphorIcon

/**
 * Tab 3: Devices ("设备") — aligned 1-to-1 with iOS `DevicesTabView.swift`:
 * 1. Paired remote services (per-service enable toggle, 输入轨/输出轨/未启用 badges, rename & delete dialogs)
 * 2. Discovered LAN peers (NSD refresh, device kind & version, pair button)
 * 3. Add & Pairing tools (QR code scanner + expandable manual IP & Port form -> 6-digit verification)
 * Adapts to 2-column split on Android Pad (`isLargeScreen = true`).
 */
@Composable
fun DevicesTabScreen(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    onToggleRemoteServiceEnabled: (String, Boolean) -> Unit,
    onRenameRemoteDevice: (String, String, DeviceIconKind) -> Unit,
    onBeginPairing: (String) -> Unit,
    onBeginQrPairing: (String) -> Unit,
    onBeginManualPairing: (String) -> Unit,
    onRevokePairing: (String) -> Unit,
    onRefreshDiscovery: () -> Unit,
    onRequestCameraPermission: () -> Unit,
    onOpenSystemSettings: () -> Unit
) {
    val paired = state.snapshot?.pairedDevices.orEmpty()
    val unpaired = state.snapshot?.discoveredPeers.orEmpty().filter { !it.isPaired }

    var showQrScanner by remember { mutableStateOf(false) }
    var renamingDevice by remember { mutableStateOf<PairedDevice?>(null) }
    var deletingDevice by remember { mutableStateOf<PairedDevice?>(null) }

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        state.snapshot?.lastPairingOutcome?.takeIf { it.isNotBlank() }?.let { outcome ->
            SurfaceCard(contentPadding = 12.dp) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    PhosphorIcon(
                        icon = AirRelayIcon.ShieldCheck,
                        contentDescription = null,
                        size = 16.dp,
                        tint = AirRelayTokens.AccentCyan
                    )
                    Text(
                        text = outcome,
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium
                    )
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
                    verticalArrangement = Arrangement.spacedBy(14.dp)
                ) {
                    PairedServicesSection(
                        state = state,
                        paired = paired,
                        onToggleEnabled = onToggleRemoteServiceEnabled,
                        onRequestRename = { renamingDevice = it },
                        onRequestDelete = { deletingDevice = it }
                    )
                }
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(14.dp)
                ) {
                    DiscoveredPeersSection(
                        peers = unpaired,
                        isRefreshing = state.isRefreshingDiscovery,
                        onPair = onBeginPairing,
                        onRefresh = onRefreshDiscovery
                    )
                    PairingToolsSection(
                        onOpenQrScanner = { showQrScanner = true },
                        onBeginManualPairing = onBeginManualPairing
                    )
                }
            }
        } else {
            PairedServicesSection(
                state = state,
                paired = paired,
                onToggleEnabled = onToggleRemoteServiceEnabled,
                onRequestRename = { renamingDevice = it },
                onRequestDelete = { deletingDevice = it }
            )
            DiscoveredPeersSection(
                peers = unpaired,
                isRefreshing = state.isRefreshingDiscovery,
                onPair = onBeginPairing,
                onRefresh = onRefreshDiscovery
            )
            PairingToolsSection(
                onOpenQrScanner = { showQrScanner = true },
                onBeginManualPairing = onBeginManualPairing
            )
        }
    }

    if (showQrScanner) {
        QrCodeScannerDialog(
            hasCameraPermission = state.hasCameraPermission,
            onRequestCameraPermission = onRequestCameraPermission,
            onOpenSystemSettings = onOpenSystemSettings,
            onScanned = onBeginQrPairing,
            onDismiss = { showQrScanner = false }
        )
    }

    renamingDevice?.let { target ->
        RenameRemoteDeviceDialog(
            currentName = state.displayNameFor(target),
            currentIconKind = state.iconKindFor(target),
            onDismiss = { renamingDevice = null },
            onSave = { newName, newIcon ->
                onRenameRemoteDevice(target.deviceId, newName, newIcon)
                renamingDevice = null
            }
        )
    }

    deletingDevice?.let { target ->
        DeletePairingConfirmDialog(
            displayName = state.displayNameFor(target),
            onDismiss = { deletingDevice = null },
            onConfirmDelete = {
                onRevokePairing(target.deviceId)
                deletingDevice = null
            }
        )
    }
}

@Composable
private fun PairedServicesSection(
    state: AirRelayUiState,
    paired: List<PairedDevice>,
    onToggleEnabled: (String, Boolean) -> Unit,
    onRequestRename: (PairedDevice) -> Unit,
    onRequestDelete: (PairedDevice) -> Unit
) {
    val enabledCount = paired.count { state.isRemoteServiceEnabled(it.deviceId) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(title = "已配对远端服务") {
            if (paired.isNotEmpty()) {
                StatusBadgePill(
                    text = "已启用 $enabledCount/${paired.size}",
                    foreground = if (enabledCount > 0) AirRelayTokens.AccentCyan else AirRelayTokens.TextSecondary,
                    background = (if (enabledCount > 0) AirRelayTokens.AccentCyan else AirRelayTokens.TextSecondary).copy(alpha = 0.16f)
                )
            }
        }

        if (paired.isEmpty()) {
            SurfaceCard {
                Text(
                    text = "暂无已配对远端服务。请在下方局域网列表中点击设备，或使用「扫码配对」「手动输入 IP 与端口」完成 6 位数字配对。",
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
            }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                paired.forEach { device ->
                    val isEnabled = state.isRemoteServiceEnabled(device.deviceId)
                    val isInputTrack = state.isSendTargetEnabled(device.deviceId)
                    val isOutputTrack = state.isReceiveSourceEnabled(device.deviceId)
                    val title = state.displayNameFor(device)
                    val versionLabel = device.appVersion?.takeIf { it.isNotBlank() }
                        ?: device.protocolVersion?.takeIf { it.isNotBlank() }

                    SurfaceCard {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp)
                        ) {
                            IconBadgeBox(
                                icon = AirRelayIcon.forDeviceIconKind(state.iconKindFor(device)),
                                tint = if (isEnabled) AirRelayTokens.ActionPrimary else AirRelayTokens.TextSecondary,
                                background = if (isEnabled) AirRelayTokens.ActionPrimary.copy(alpha = 0.14f) else AirRelayTokens.SurfaceElevated,
                                boxSize = 48.dp,
                                iconSize = 22.dp,
                                cornerRadius = 12.dp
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
                                        text = title,
                                        color = AirRelayTokens.TextPrimary,
                                        fontSize = 15.sp,
                                        fontWeight = FontWeight.SemiBold,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                                Spacer(modifier = Modifier.height(2.dp))
                                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    Text(
                                        text = device.resolvedKind.label,
                                        color = AirRelayTokens.TextSecondary,
                                        fontSize = 11.sp
                                    )
                                    if (versionLabel != null) {
                                        Text(
                                            text = if (versionLabel.startsWith("v", true)) versionLabel else "v$versionLabel",
                                            color = if (!device.compatible) AirRelayTokens.StatusRed else AirRelayTokens.TextSecondary,
                                            fontSize = 11.sp,
                                            fontFamily = FontFamily.Monospace
                                        )
                                    }
                                }
                                Text(
                                    text = "${device.address} · ${device.transportBadge}",
                                    color = AirRelayTokens.TextSecondary,
                                    fontSize = 11.sp,
                                    fontFamily = FontFamily.Monospace,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }

                            Switch(
                                checked = isEnabled,
                                onCheckedChange = { onToggleEnabled(device.deviceId, it) },
                                colors = SwitchDefaults.colors(
                                    checkedThumbColor = Color.White,
                                    checkedTrackColor = AirRelayTokens.StatusGreen,
                                    uncheckedThumbColor = AirRelayTokens.TextSecondary,
                                    uncheckedTrackColor = AirRelayTokens.SurfaceElevated
                                )
                            )
                        }

                        Spacer(modifier = Modifier.height(10.dp))
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                if (isInputTrack) {
                                    StatusBadgePill(
                                        text = "输入轨",
                                        foreground = AirRelayTokens.AccentBlue,
                                        background = AirRelayTokens.AccentBlue.copy(alpha = 0.16f)
                                    )
                                }
                                if (isOutputTrack) {
                                    StatusBadgePill(
                                        text = "输出轨",
                                        foreground = AirRelayTokens.AccentCyan,
                                        background = AirRelayTokens.AccentCyan.copy(alpha = 0.16f)
                                    )
                                }
                                if (!isInputTrack && !isOutputTrack) {
                                    StatusBadgePill(
                                        text = "未启用",
                                        foreground = AirRelayTokens.TextSecondary,
                                        background = AirRelayTokens.SurfaceElevated
                                    )
                                }
                            }

                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                AirRelayButton(
                                    text = "改名",
                                    onClick = { onRequestRename(device) },
                                    style = AirRelayButtonStyle.Secondary,
                                    size = AirRelayButtonSize.Compact
                                )
                                AirRelayButton(
                                    text = "删除",
                                    onClick = { onRequestDelete(device) },
                                    style = AirRelayButtonStyle.DangerTint,
                                    size = AirRelayButtonSize.Compact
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
private fun DiscoveredPeersSection(
    peers: List<DiscoveredPeer>,
    isRefreshing: Boolean,
    onPair: (String) -> Unit,
    onRefresh: () -> Unit
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(title = "局域网发现列表 (NSD)") {
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(AirRelayTokens.SurfaceElevated)
                    .clickable(onClick = onRefresh)
                    .padding(horizontal = 10.dp, vertical = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                PhosphorIcon(
                    icon = AirRelayIcon.Refresh,
                    contentDescription = "刷新扫描",
                    size = 13.dp,
                    tint = AirRelayTokens.AccentCyan
                )
                Text(
                    text = if (isRefreshing) "扫描中..." else "刷新扫描",
                    color = AirRelayTokens.AccentCyan,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }
        }

        if (peers.isEmpty()) {
            SurfaceCard {
                Text(
                    text = "正在扫描同一局域网内运行 AirRelay 的电脑…",
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 13.sp
                )
                Spacer(modifier = Modifier.height(4.dp))
                Text(
                    text = "若路由器禁用组播，请使用下方「扫码配对」或「手动输入 IP 与端口」发起配对。",
                    color = AirRelayTokens.TextMuted,
                    fontSize = 12.sp,
                    lineHeight = 18.sp
                )
            }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                peers.forEach { peer ->
                    val versionLabel = peer.appVersion?.takeIf { it.isNotBlank() } ?: peer.protocolVersion
                    SurfaceCard {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp)
                        ) {
                            IconBadgeBox(
                                icon = AirRelayIcon.forDevice(peer.resolvedKind, peer.deviceName),
                                tint = AirRelayTokens.TextSecondary,
                                background = AirRelayTokens.SurfaceElevated,
                                boxSize = 48.dp,
                                iconSize = 22.dp,
                                cornerRadius = 12.dp
                            )
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = peer.deviceName,
                                    color = AirRelayTokens.TextPrimary,
                                    fontSize = 14.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    Text(
                                        text = peer.resolvedKind.label,
                                        color = AirRelayTokens.TextSecondary,
                                        fontSize = 11.sp
                                    )
                                    Text(
                                        text = if (versionLabel.startsWith("v", true)) versionLabel else "v$versionLabel",
                                        color = if (!peer.compatible) AirRelayTokens.StatusRed else AirRelayTokens.TextSecondary,
                                        fontSize = 11.sp,
                                        fontFamily = FontFamily.Monospace
                                    )
                                }
                                Text(
                                    text = "${peer.address} · ${peer.transportBadge}",
                                    color = AirRelayTokens.TextSecondary,
                                    fontSize = 11.sp,
                                    fontFamily = FontFamily.Monospace
                                )
                            }

                            if (peer.compatible) {
                                AirRelayButton(
                                    text = "配对",
                                    onClick = { onPair(peer.deviceId) },
                                    style = AirRelayButtonStyle.Primary,
                                    size = AirRelayButtonSize.Compact
                                )
                            } else {
                                StatusBadgePill(
                                    text = "版本不兼容",
                                    foreground = AirRelayTokens.StatusRed,
                                    background = AirRelayTokens.StatusRed.copy(alpha = 0.16f)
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
private fun PairingToolsSection(
    onOpenQrScanner: () -> Unit,
    onBeginManualPairing: (String) -> Unit
) {
    var showManualForm by remember { mutableStateOf(false) }
    var manualHost by remember { mutableStateOf("") }
    var manualPort by remember { mutableStateOf("8899") }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(title = "添加与配对")

        SurfaceCard(contentPadding = 14.dp) {
            // QR Code Pairing row
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(AirRelayTokens.SurfaceElevated)
                    .clickable(onClick = onOpenQrScanner)
                    .padding(horizontal = 12.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                IconBadgeBox(
                    icon = AirRelayIcon.QrCode,
                    tint = AirRelayTokens.AccentCyan,
                    background = AirRelayTokens.AccentCyan.copy(alpha = 0.16f),
                    boxSize = 34.dp,
                    iconSize = 18.dp,
                    cornerRadius = 10.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "扫码配对",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "扫描电脑端 AirRelay 二维码快速发起 6 位验证",
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 11.sp
                    )
                }
                StatusBadgePill(
                    text = "扫一扫",
                    foreground = AirRelayTokens.AccentCyan,
                    background = AirRelayTokens.SurfacePill
                )
            }

            Spacer(modifier = Modifier.height(10.dp))

            // Expandable Manual IP + Port row
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(AirRelayTokens.SurfaceElevated)
                    .clickable { showManualForm = !showManualForm }
                    .padding(horizontal = 12.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                IconBadgeBox(
                    icon = AirRelayIcon.WifiHigh,
                    tint = AirRelayTokens.AccentBlue,
                    background = AirRelayTokens.AccentBlue.copy(alpha = 0.16f),
                    boxSize = 34.dp,
                    iconSize = 18.dp,
                    cornerRadius = 10.dp
                )
                Text(
                    text = "手动输入 IP 与端口",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.weight(1f)
                )
                Text(
                    text = if (showManualForm) "收起" else "展开",
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium
                )
            }

            if (showManualForm) {
                Spacer(modifier = Modifier.height(12.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    OutlinedTextField(
                        value = manualHost,
                        onValueChange = { manualHost = it },
                        placeholder = { Text("IP 地址，如 192.168.1.10", color = AirRelayTokens.TextMuted, fontSize = 12.sp) },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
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
                    OutlinedTextField(
                        value = manualPort,
                        onValueChange = { manualPort = it.filter(Char::isDigit).take(5) },
                        placeholder = { Text("8899", color = AirRelayTokens.TextMuted, fontSize = 12.sp) },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.width(96.dp),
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
                }

                Spacer(modifier = Modifier.height(10.dp))
                val canSubmit = manualHost.trim().isNotEmpty()
                AirRelayButton(
                    text = "发起 6 位验证码配对",
                    onClick = {
                        val host = manualHost.trim()
                        val port = manualPort.trim()
                        val addr = if (host.contains(":") || port.isEmpty()) host else "$host:$port"
                        onBeginManualPairing(addr)
                    },
                    style = AirRelayButtonStyle.Primary,
                    size = AirRelayButtonSize.Standard,
                    enabled = canSubmit,
                    modifier = Modifier.fillMaxWidth()
                )
            }
        }
    }
}

@Composable
private fun RenameRemoteDeviceDialog(
    currentName: String,
    currentIconKind: DeviceIconKind,
    onDismiss: () -> Unit,
    onSave: (String, DeviceIconKind) -> Unit
) {
    var draft by remember { mutableStateOf(currentName) }
    var selectedIcon by remember { mutableStateOf(currentIconKind) }
    Dialog(onDismissRequest = onDismiss) {
        SurfaceCard(cornerRadius = 22.dp, contentPadding = 20.dp) {
            Text(
                text = "修改设备名称与图标",
                color = AirRelayTokens.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.Bold
            )
            Spacer(modifier = Modifier.height(6.dp))
            Text(
                text = "留空保存将恢复远端设备原始名称；可按需指定 PC / Mac / 手机 / Pad 图标。",
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp
            )
            Spacer(modifier = Modifier.height(12.dp))
            OutlinedTextField(
                value = draft,
                onValueChange = { draft = it },
                placeholder = { Text("输入设备备注名称", color = AirRelayTokens.TextMuted, fontSize = 13.sp) },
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
            Spacer(modifier = Modifier.height(12.dp))
            SegmentedChoiceBar(
                options = DeviceIconKind.entries.map { it.label },
                selectedIndex = DeviceIconKind.entries.indexOf(selectedIcon).coerceAtLeast(0),
                onSelect = { idx -> selectedIcon = DeviceIconKind.entries[idx] }
            )
            Spacer(modifier = Modifier.height(16.dp))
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
                    onClick = { onSave(draft, selectedIcon) },
                    style = AirRelayButtonStyle.Primary,
                    size = AirRelayButtonSize.Standard,
                    modifier = Modifier.weight(1f)
                )
            }
        }
    }
}

@Composable
private fun DeletePairingConfirmDialog(
    displayName: String,
    onDismiss: () -> Unit,
    onConfirmDelete: () -> Unit
) {
    Dialog(onDismissRequest = onDismiss) {
        SurfaceCard(cornerRadius = 22.dp, contentPadding = 20.dp) {
            Text(
                text = "确认删除配对？",
                color = AirRelayTokens.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.Bold
            )
            Spacer(modifier = Modifier.height(8.dp))
            Text(
                text = "删除后将断开与「$displayName」的配对关系，再次连接需重新验证 6 位配对码。",
                color = AirRelayTokens.TextSecondary,
                fontSize = 13.sp,
                lineHeight = 19.sp
            )
            Spacer(modifier = Modifier.height(16.dp))
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                AirRelayButton(
                    text = "取消",
                    onClick = onDismiss,
                    style = AirRelayButtonStyle.Secondary,
                    size = AirRelayButtonSize.Standard,
                    modifier = Modifier.weight(1f)
                )
                AirRelayButton(
                    text = "删除配对",
                    onClick = onConfirmDelete,
                    style = AirRelayButtonStyle.Destructive,
                    size = AirRelayButtonSize.Standard,
                    modifier = Modifier.weight(1f)
                )
            }
        }
    }
}
