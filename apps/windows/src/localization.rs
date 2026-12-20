//! Desktop-only UI language selection and static display strings.
//! Protocol values, persisted IDs, and real-time media paths never use this catalog.

mod additional;

/// Network addresses and ports use ASCII digits even when entered on an Arabic keyboard.
pub(crate) fn normalize_network_digits(value: &str) -> String {
    value
        .trim()
        .chars()
        .map(|ch| match ch {
            '٠'..='٩' => (b'0' + (ch as u32 - '٠' as u32) as u8) as char,
            '۰'..='۹' => (b'0' + (ch as u32 - '۰' as u32) as u8) as char,
            '٫' => '.',
            _ => ch,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum LanguageChoice {
    System,
    #[default]
    SimplifiedChinese,
    TraditionalChinese,
    English,
    Arabic,
}

impl LanguageChoice {
    pub(crate) const ALL: [Self; 5] = [
        Self::System,
        Self::SimplifiedChinese,
        Self::TraditionalChinese,
        Self::English,
        Self::Arabic,
    ];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::SimplifiedChinese => "zh-CN",
            Self::TraditionalChinese => "zh-TW",
            Self::English => "en-US",
            Self::Arabic => "ar",
        }
    }

    pub(crate) fn from_str_lossy(value: &str) -> Self {
        match value {
            "system" => Self::System,
            "zh-CN" | "zh-Hans" => Self::SimplifiedChinese,
            "zh-TW" | "zh-Hant" | "zh-HK" | "zh-MO" => Self::TraditionalChinese,
            "en-US" => Self::English,
            "ar" => Self::Arabic,
            _ => Self::SimplifiedChinese,
        }
    }

    pub(crate) fn resolve(self) -> Language {
        match self {
            Self::SimplifiedChinese => Language::SimplifiedChinese,
            Self::TraditionalChinese => Language::TraditionalChinese,
            Self::English => Language::English,
            Self::Arabic => Language::Arabic,
            Self::System => Language::from_system_tag(sys_locale::get_locale().as_deref()),
        }
    }

    pub(crate) const fn label(self, language: Language) -> &'static str {
        match self {
            Self::System => language.text(Message::SystemLanguage),
            Self::SimplifiedChinese => "简体中文",
            Self::TraditionalChinese => "繁體中文",
            Self::English => "English",
            Self::Arabic => "العربية",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Language {
    SimplifiedChinese,
    TraditionalChinese,
    English,
    Arabic,
}

impl Language {
    pub(crate) const fn is_rtl(self) -> bool {
        matches!(self, Self::Arabic)
    }

    pub(crate) const fn horizontal_sign(self) -> f32 {
        if self.is_rtl() { -1.0 } else { 1.0 }
    }

    pub(crate) fn notice(self, value: &str) -> String {
        if self == Self::SimplifiedChinese {
            return value.to_string();
        }
        if matches!(self, Self::TraditionalChinese | Self::Arabic) {
            return additional::notice(self, value);
        }
        let translated = match value {
            "请先向远端设备推流，再点击延迟校对" => {
                "Start streaming to a remote device before calibrating latency"
            }
            "未检测到远端回声，请调大远端扬声器音量并靠近麦克风重试" => {
                "No remote echo detected. Raise the remote speaker volume and move it closer to the microphone."
            }
            "请先在右侧「混音输出」选择一个输出设备再开启测试音" => {
                "Select an output device in the right panel before starting the test tone"
            }
            "未配对设备已拦截：仅允许向已配对设备推送音频" => {
                "Unpaired device blocked. Audio can only be streamed to paired devices."
            }
            "请先点击「添加音源」选择要采集的应用" => {
                "Choose an app source to capture first"
            }
            "QUIC 音频传输端口未就绪" => "QUIC audio transport port is not ready",
            "仅允许控制已配对设备" => "Only paired devices can be controlled",
            "对方未认可配对凭据，媒体流已被拦截" => {
                "The other device rejected the pairing credentials. The media stream was blocked."
            }
            "对方地址无效或配对通道未就绪，需双方在线确认" => {
                "The remote address is invalid or pairing is not ready. Both devices must be online."
            }
            "对方已拒绝配对" => "The other device rejected pairing",
            _ => "",
        };
        if !translated.is_empty() {
            return translated.to_string();
        }
        if let Some(error) = value.strip_prefix("无法打开输出音频设备：") {
            return format!("Could not open audio output: {error}");
        }
        if let Some(role) = value.strip_prefix("已下发模式切换：") {
            return format!("Requested audio role: {}", self.display_label(role));
        }
        if let Some(name) = value
            .strip_prefix("已完成与 ")
            .and_then(|s| s.strip_suffix(" 的配对并加入来源池"))
        {
            return format!("Paired with {name} and added to sources");
        }
        if let Some(name) = value
            .strip_prefix("与 ")
            .and_then(|s| s.strip_suffix(" 的配对请求已超时"))
        {
            return format!("Pairing request with {name} timed out");
        }
        if let Some(name) = value.strip_suffix(" 已取消配对并从列表移除") {
            return format!("Pairing with {name} cancelled and device removed");
        }
        if let Some(rest) = value.strip_prefix("与 ")
            && let Some((name, reason)) = rest.split_once(" 的配对未完成：")
        {
            return format!(
                "Pairing with {name} did not complete: {}",
                self.notice(reason)
            );
        }
        value.to_string()
    }

    pub(crate) fn active_outputs(self, count: usize) -> String {
        match self {
            Self::SimplifiedChinese => format!("当前 {count} 路活跃"),
            Self::TraditionalChinese => format!("目前有 {count} 路輸出運作中"),
            Self::English => format!("{count} active outputs"),
            Self::Arabic => format!("المخارج النشطة: {count}"),
        }
    }

    pub(crate) fn quick_enabled_one(self, name: &str) -> String {
        match self {
            Self::SimplifiedChinese => format!("已启用 · {name}（点击停用）"),
            Self::TraditionalChinese => format!("已啟用 · {name}（點選停用）"),
            Self::English => format!("Enabled · {name} (click to disable)"),
            Self::Arabic => format!("مفعّل · {name} (انقر للتعطيل)"),
        }
    }

    pub(crate) fn quick_enabled_many(self, count: usize) -> String {
        match self {
            Self::SimplifiedChinese => format!("已启用 {count} 路（点击停用）"),
            Self::TraditionalChinese => format!("已啟用 {count} 路（點選停用）"),
            Self::English => format!("{count} outputs enabled (click to disable)"),
            Self::Arabic => format!("المخارج المفعّلة: {count} (انقر للتعطيل)"),
        }
    }

    pub(crate) fn quick_streaming_one(self, name: &str) -> String {
        match self {
            Self::SimplifiedChinese => format!("推流中 · {name}（点击停用）"),
            Self::TraditionalChinese => format!("串流中 · {name}（點選停止）"),
            Self::English => format!("Streaming · {name} (click to stop)"),
            Self::Arabic => format!("البث جارٍ · {name} (انقر للإيقاف)"),
        }
    }

    pub(crate) fn quick_streaming_many(self, count: usize) -> String {
        match self {
            Self::SimplifiedChinese => format!("同时推流 {count} 台设备（点击停用）"),
            Self::TraditionalChinese => format!("同時串流至 {count} 部裝置（點選停止）"),
            Self::English => format!("Streaming to {count} devices (click to stop)"),
            Self::Arabic => format!("الأجهزة التي تتلقى البث: {count} (انقر للإيقاف)"),
        }
    }

    pub(crate) fn volume_label(self, target: Message, percent: &str) -> String {
        match (self, target) {
            (Self::SimplifiedChinese, Message::TrackVolume) => {
                format!("拖动调节音轨音量：{percent}")
            }
            (Self::English, Message::TrackVolume) => format!("Adjust track volume: {percent}"),
            (Self::SimplifiedChinese, Message::AppVolume) => format!("拖动调节软件音量：{percent}"),
            (Self::English, Message::AppVolume) => format!("Adjust app volume: {percent}"),
            (Self::SimplifiedChinese, Message::MasterVolume) => {
                format!("拖动调节总输出音量：{percent}")
            }
            (Self::English, Message::MasterVolume) => format!("Adjust master volume: {percent}"),
            (Self::TraditionalChinese, Message::TrackVolume) => {
                format!("調整音軌音量：{percent}")
            }
            (Self::TraditionalChinese, Message::AppVolume) => {
                format!("調整應用程式音量：{percent}")
            }
            (Self::TraditionalChinese, Message::MasterVolume) => {
                format!("調整主輸出音量：{percent}")
            }
            (Self::Arabic, Message::TrackVolume) => format!("ضبط مستوى صوت المسار: {percent}"),
            (Self::Arabic, Message::AppVolume) => format!("ضبط مستوى صوت التطبيق: {percent}"),
            (Self::Arabic, Message::MasterVolume) => format!("ضبط مستوى الصوت الرئيسي: {percent}"),
            _ => percent.to_string(),
        }
    }

    pub(crate) fn measured_latency(self, latency_ms: f32, confidence: f32) -> String {
        match self {
            Self::SimplifiedChinese => format!(
                "实测总延迟 {latency_ms:.1} ms · 置信度 {:.0}%",
                confidence * 100.0
            ),
            Self::English => format!(
                "Measured latency {latency_ms:.1} ms · Confidence {:.0}%",
                confidence * 100.0
            ),
            Self::TraditionalChinese => format!(
                "實測總延遲 {latency_ms:.1} ms · 信賴度 {:.0}%",
                confidence * 100.0
            ),
            Self::Arabic => format!(
                "زمن الانتقال المقاس: {latency_ms:.1} مللي ثانية · درجة الثقة: {:.0}٪",
                confidence * 100.0
            ),
        }
    }

    pub(crate) fn mixer_output_summary(
        self,
        local_count: usize,
        remote_on: bool,
        active_tracks: usize,
    ) -> String {
        match (self, local_count, remote_on) {
            (Self::SimplifiedChinese, 0, false) => format!("未选输出目标 · {active_tracks} 路活跃"),
            (Self::SimplifiedChinese, 0, true) => format!("远端推流中 · {active_tracks} 路活跃"),
            (Self::SimplifiedChinese, n, false) => {
                format!("本机 {n} 路输出 · {active_tracks} 路活跃")
            }
            (Self::SimplifiedChinese, n, true) => {
                format!("本机 {n} 路 + 远端推流 · {active_tracks} 路活跃")
            }
            (Self::English, 0, false) => {
                format!("No output selected · {active_tracks} active tracks")
            }
            (Self::English, 0, true) => {
                format!("Streaming remotely · {active_tracks} active tracks")
            }
            (Self::English, n, false) => {
                format!("{n} local outputs · {active_tracks} active tracks")
            }
            (Self::English, n, true) => {
                format!("{n} local outputs + remote stream · {active_tracks} active tracks")
            }
            (Self::TraditionalChinese, 0, false) => {
                format!("未選擇輸出目標 · {active_tracks} 路運作中")
            }
            (Self::TraditionalChinese, 0, true) => format!("遠端串流中 · {active_tracks} 路運作中"),
            (Self::TraditionalChinese, n, false) => {
                format!("本機 {n} 路輸出 · {active_tracks} 路運作中")
            }
            (Self::TraditionalChinese, n, true) => {
                format!("本機 {n} 路輸出 + 遠端串流 · {active_tracks} 路運作中")
            }
            (Self::Arabic, 0, false) => format!("لم يُحدّد مخرج · المسارات النشطة: {active_tracks}"),
            (Self::Arabic, 0, true) => {
                format!("البث البعيد جارٍ · المسارات النشطة: {active_tracks}")
            }
            (Self::Arabic, n, false) => {
                format!("المخارج المحلية: {n} · المسارات النشطة: {active_tracks}")
            }
            (Self::Arabic, n, true) => {
                format!("المخارج المحلية: {n} مع بث بعيد · المسارات النشطة: {active_tracks}")
            }
        }
    }

    /// Translates legacy display labels carried by desktop view models.
    /// IDs and protocol values are never translated.
    pub(crate) fn display_label(self, label: &str) -> &str {
        match self {
            Self::SimplifiedChinese => return label,
            Self::TraditionalChinese => return additional::legacy_label(label).0,
            Self::Arabic => return additional::legacy_label(label).1,
            Self::English => {}
        }
        match label {
            "设备音频" => "Device audio",
            "输入轨" => "Input track",
            "输出轨" => "Output track",
            "应用音源" => "App source",
            "手机麦克风" => "Phone microphone",
            "手机" => "Phone",
            "音乐" => "Music",
            "浏览器" => "Browser",
            "影音" => "Video",
            "语音" => "Voice",
            "创作" => "Creative",
            "待机" => "Standby",
            "作为输入" => "Input source",
            "作为输出" => "Output speaker",
            "双向" => "Two-way",
            "保持连接，当前不传输音频" => "Stay connected without transferring audio",
            "接收该设备声音并汇入本机混音台" => {
                "Receive this device's audio into the local mixer"
            }
            "将本机混音推向该设备播放（临时喇叭 / 虚拟麦）" => {
                "Play the local mix on this device"
            }
            "同时接收该设备声音并向其播放本机混音" => {
                "Receive and play audio in both directions"
            }
            "关闭" => "Off",
            "标准" => "Standard",
            "强效" => "Strong",
            "无损" => "Lossless",
            "本地 + 远端" => "Local + Remote",
            "本地" => "Local",
            "远端" => "Remote",
            "未路由" => "Not routed",
            "立体声" => "Stereo",
            "单声道合并" => "Mono mix",
            "后置主摄 (24mm f/1.78)" => "Rear main (24mm f/1.78)",
            "后置超广角 (13mm f/2.2)" => "Rear ultrawide (13mm f/2.2)",
            "后置长焦 (77mm 3x 光学)" => "Rear telephoto (77mm 3x optical)",
            "前置原深感镜头 (自拍模式)" => "Front TrueDepth (selfie)",
            "30 FPS (省电)" => "30 FPS (power saving)",
            "60 FPS (丝滑)" => "60 FPS (smooth)",
            "H.265 (HEVC) · NVIDIA NVENC 硬件加速" => {
                "H.265 (HEVC) · NVIDIA NVENC hardware acceleration"
            }
            "H.264 (AVC) · 极致兼容性" => "H.264 (AVC) · Maximum compatibility",
            "AV1 · 超低延迟实验模式" => "AV1 · Experimental low latency",
            "左上角" => "Top left",
            "顶部横栏" => "Top dock",
            "右上角" => "Top right",
            "左侧竖栏" => "Left dock",
            "居中预览" => "Center",
            "右侧竖栏" => "Right dock",
            "左下角" => "Bottom left",
            "底部横栏" => "Bottom dock",
            "右下角" => "Bottom right",
            "正常" => "Normal",
            "微热" => "Warm",
            "偏热" => "Hot",
            "过热" => "Overheating",
            "直连" => "Direct",
            "手动直连" => "Manual direct",
            "有线局域网" => "Wired LAN",
            _ => label,
        }
    }

    fn from_system_tag(tag: Option<&str>) -> Self {
        let tag = tag.unwrap_or_default().to_ascii_lowercase();
        let mut subtags = tag.split(['-', '_']);
        match subtags.next() {
            Some("ar") => Self::Arabic,
            Some("zh") => {
                let subtags: Vec<_> = subtags.collect();
                if !subtags.contains(&"hans")
                    && subtags
                        .iter()
                        .any(|part| matches!(*part, "hant" | "tw" | "hk" | "mo"))
                {
                    Self::TraditionalChinese
                } else {
                    Self::SimplifiedChinese
                }
            }
            _ => Self::English,
        }
    }

    pub(crate) fn format_on_air_badge(
        self,
        status: crate::view_model::LocalOnAirStatus,
    ) -> Option<String> {
        if !status.is_active() {
            return None;
        }
        if status.is_on_air() {
            let mut parts: Vec<&'static str> = Vec::with_capacity(3);
            let (mix, stream, video) = match self {
                Self::SimplifiedChinese => ("混音", "推流", "视频"),
                Self::TraditionalChinese => ("混音", "串流", "視訊"),
                Self::English => ("Mixing", "Streaming", "Video"),
                Self::Arabic => ("المزج", "البث", "الفيديو"),
            };
            if status.mixing {
                parts.push(mix);
            }
            if status.streaming {
                parts.push(stream);
            }
            if status.video {
                parts.push(video);
            }
            return Some(match self {
                Self::SimplifiedChinese | Self::TraditionalChinese => {
                    format!("ON AIR · {}中", parts.join("+"))
                }
                Self::English => format!("ON AIR · {}", parts.join(" + ")),
                Self::Arabic => format!("على الهواء · {}", parts.join(" + ")),
            });
        }
        if status.is_preview() {
            return Some(
                match (self, status.local_preview, status.remote_preview) {
                    (Language::SimplifiedChinese, true, true) => "PREVIEW · 本地+远端预览中",
                    (Language::SimplifiedChinese, true, false) => "PREVIEW · 监听预览中",
                    (Language::SimplifiedChinese, false, true) => "PREVIEW · 远端预览中",
                    (Language::English, true, true) => "PREVIEW · Local + Remote preview",
                    (Language::English, true, false) => "PREVIEW · Monitoring preview",
                    (Language::English, false, true) => "PREVIEW · Remote preview",
                    (Language::TraditionalChinese, true, true) => "PREVIEW · 本機＋遠端預覽中",
                    (Language::TraditionalChinese, true, false) => "PREVIEW · 監聽預覽中",
                    (Language::TraditionalChinese, false, true) => "PREVIEW · 遠端預覽中",
                    (Language::Arabic, true, true) => "المعاينة · محلية وبعيدة",
                    (Language::Arabic, true, false) => "المعاينة · المراقبة المحلية",
                    (Language::Arabic, false, true) => "المعاينة · بعيدة",
                    _ => return None,
                }
                .to_string(),
            );
        }
        None
    }

    pub(crate) const fn text(self, message: Message) -> &'static str {
        let (zh, en) = match message {
            Message::DeviceProperties => ("属性", "Properties"),
            Message::InputLink => ("输入链路", "Input link"),
            Message::FromDevice => ("设备 → 本机", "Device to this PC"),
            Message::OutputLink => ("输出链路", "Output link"),
            Message::ToDevice => ("本机 → 设备", "This PC to device"),
            Message::LatencyHistory => ("实时链路延迟", "Live link latency"),
            Message::PacketLoss => ("丢包率", "Packet loss"),
            Message::AvailableSources => ("可添加音源", "Available sources"),
            Message::SortRemove => ("排序 / 移除", "Reorder / remove"),
            Message::VmicBackend => ("桌面端虚拟麦克风后端", "Virtual microphone backend"),
            Message::VbCableMic => ("虚拟麦克风（VB-Cable）", "Virtual microphone (VB-Cable)"),
            Message::DriverNotFound => ("未检测到驱动", "Driver not found"),
            Message::VmicDownload => ("前往下载", "Download"),
            Message::VmicReprobe => ("重新检测", "Check again"),
            Message::VmicProbing => (
                "正在重新检测虚拟声卡设备...",
                "Checking for virtual audio devices...",
            ),
            Message::VmicAutoHint => (
                "自动模式优先接入 AirRelay 自有驱动（native/virtual-mic），未安装时无缝回退至 VB-Cable / VoiceMeeter",
                "Automatic mode prefers the AirRelay driver and falls back to VB-Cable or VoiceMeeter.",
            ),
            Message::VmicSetup => ("启用虚拟麦克风", "Set up a virtual microphone"),
            Message::VmicSetupHint => (
                "未检测到虚拟声卡驱动。若需在 OBS、TeamSpeak、Discord 中接收 AirRelay 混音，推荐安装免费的 VB-Cable（约 1 MB，安装后无需重启软件）。",
                "No virtual audio driver was found. Install VB-Cable to receive the AirRelay mix in OBS, TeamSpeak, or Discord.",
            ),
            Message::VmicSampleRateHint => (
                "在系统声音设置中将 CABLE Input 与 CABLE Output 的采样率设为 48000 Hz。",
                "Set both CABLE Input and CABLE Output to 48 kHz in system sound settings.",
            ),
            Message::VmicGetVbCable => (
                "前往官网下载 VB-Cable",
                "Download VB-Cable from its official site",
            ),
            Message::VmicInstalled => ("已安装，重新检测", "Installed, check again"),
            Message::NotNow => ("暂不需要", "Not now"),
            Message::NativeDriver => ("自有驱动", "AirRelay driver"),
            Message::NotInstalled => ("未安装", "Not installed"),
            Message::VirtualAudioEndpoints => ("虚拟音频端点", "Virtual audio endpoints"),
            Message::VirtualAudioEndpointHint => ("建议统一设为 48000 Hz", "48 kHz recommended"),
            Message::VbCableMixHint => (
                "安装免费 VB-Cable 后，即可在 OBS / TeamSpeak / Discord 中直接选用 AirRelay 混音",
                "Install VB-Cable to select the AirRelay mix in OBS, TeamSpeak, or Discord.",
            ),
            Message::CurrentEndpoint => ("当前端点", "Current endpoint"),
            Message::VmicBackendChanged => {
                ("虚拟麦克风后端已切换", "Virtual microphone backend changed")
            }
            Message::ReceivedShort => ("收", "Rx"),
            Message::SentShort => ("发", "Tx"),
            Message::Settings => ("本机设置", "Settings"),
            Message::SettingsDialog => ("本机常规设置", "AirRelay settings"),
            Message::General => ("常规", "General"),
            Message::Appearance => ("外观", "Appearance"),
            Message::AudioVideo => ("音视频", "Audio & Video"),
            Message::Streaming => ("串流", "Streaming"),
            Message::Network => ("网络与端口", "Network & Ports"),
            Message::GeneralTitle => ("常规设置", "General settings"),
            Message::GeneralSubtitle => (
                "界面语言、设备身份、开机自启与系统托盘行为",
                "Language, device identity, startup, and system tray",
            ),
            Message::AppearanceTitle => ("外观设置", "Appearance settings"),
            Message::AppearanceSubtitle => (
                "界面主题、全局缩放比例与显示字体",
                "Theme, scale, and display font",
            ),
            Message::AudioVideoTitle => ("音视频设置", "Audio & video settings"),
            Message::AudioVideoSubtitle => (
                "本机播放预缓冲、控制端降噪策略与视频硬件解码器",
                "Playback buffer, noise reduction, and video decoder",
            ),
            Message::StreamingTitle => ("串流设置", "Streaming settings"),
            Message::StreamingSubtitle => (
                "局域网音频串流码率、Hi-Res 无损与远程控制权限",
                "LAN audio bitrate, Hi-Res, and remote control",
            ),
            Message::NetworkTitle => ("网络与端口", "Network & ports"),
            Message::NetworkSubtitle => (
                "自定义服务监听端口与当前局域网连接状态",
                "Service port and LAN connection status",
            ),
            Message::CloseSettings => ("关闭设置", "Close settings"),
            Message::SettingsAutosaved => {
                ("所有设置自动保存至本地配置", "Settings are saved locally")
            }
            Message::Done => ("完成", "Done"),
            Message::DeviceName => ("本机设备名称", "Device name"),
            Message::NameRestartHint => ("修改后下次启动生效", "Changes take effect after restart"),
            Message::DefaultSystemName => ("默认使用系统名称：", "System name: "),
            Message::NameSavedNotice => (
                "设备名称已保存，重启后将按新名称在局域网广播",
                "Device name saved. Restart to broadcast the new name on your LAN.",
            ),
            Message::NameResetNotice => (
                "已恢复默认系统名称，重启后生效",
                "System device name restored. Restart to apply it.",
            ),
            Message::LaunchAtStartup => ("开机自动启动", "Launch at startup"),
            Message::LaunchAtStartupHint => (
                "登录 Windows 时自动在后台拉起 AirRelay",
                "Start AirRelay in the background when you sign in to Windows",
            ),
            Message::StartupEnabledNotice => {
                ("已开启 Windows 开机自动启动", "Launch at startup enabled")
            }
            Message::StartupDisabledNotice => {
                ("已关闭 Windows 开机自动启动", "Launch at startup disabled")
            }
            Message::CloseToTray => ("关闭窗口时隐藏到系统托盘", "Close to system tray"),
            Message::CloseToTrayHint => (
                "点击关闭按钮后在后台保持推流，右键托盘图标可彻底退出",
                "Keep streaming in the background. Right-click the tray icon to quit.",
            ),
            Message::Language => ("界面语言", "Language"),
            Message::LanguageHint => (
                "部分界面已支持，切换后立即生效",
                "Applies immediately to supported screens",
            ),
            Message::SystemLanguage => ("跟随系统", "System default"),
            Message::Theme => ("界面主题", "Theme"),
            Message::UiScale => ("界面缩放比例", "UI scale"),
            Message::Font => ("界面字体", "Display font"),
            Message::FontHint => (
                "仅展示本机已安装的常用优化字体",
                "Showing selected fonts installed on this PC",
            ),
            Message::SystemDefaultFont => ("系统默认 (Segoe UI)", "System default (Segoe UI)"),
            Message::LoadingFonts => ("正在读取已安装字体...", "Loading installed fonts..."),
            Message::Switching => ("切换中", "Changing"),
            Message::Unavailable => ("不可用", "Unavailable"),
            Message::On => ("开启", "On"),
            Message::Off => ("关闭", "Off"),
            Message::OutputBuffer => ("本机播放预缓冲延迟", "Playback buffer delay"),
            Message::ForceDenoise => ("控制端强制启用本地降噪", "Force local noise reduction"),
            Message::ForceDenoiseHint => (
                "默认仅在推流被控端执行降噪，控制端只作远程开关以降低负载；开启后可在本机强制执行降噪",
                "Noise reduction normally runs on the sending device. Enable this to also process audio locally.",
            ),
            Message::ForceDenoiseOn => {
                ("已开启控制端强制本地降噪", "Local noise reduction enabled")
            }
            Message::ForceDenoiseOff => (
                "已恢复默认：降噪仅在推流被控端执行",
                "Noise reduction restored to the sending device",
            ),
            Message::SoftwareDecoder => (
                "仅 CPU 软解（MediaFoundation SW）",
                "CPU decoding only (MediaFoundation SW)",
            ),
            Message::AutoDecoder => (
                "自动选择（优先 GPU 硬解）",
                "Automatic (prefer GPU decoding)",
            ),
            Message::Ready => ("就绪", "Ready"),
            Message::DecoderChangedPrefix => ("已切换视频解码器：", "Video decoder changed to: "),
            Message::VideoDecoder => (
                "视频硬件解码器 (1080p / 4K 加速)",
                "Video decoder (1080p / 4K acceleration)",
            ),
            Message::VideoDecoderHint => (
                "双显卡主机可指定核显（QuickSync）或独显（NVDEC/AMF）承担 H.264 硬解，切换即时生效",
                "Choose the integrated GPU (QuickSync) or discrete GPU (NVDEC/AMF) for H.264 decoding. Changes apply immediately.",
            ),
            Message::Standard => ("标准", "Standard"),
            Message::Economy => ("省流", "Economy"),
            Message::HighQuality => ("高清", "High quality"),
            Message::Maximum => ("极致", "Maximum"),
            Message::Bitrate => ("局域网串流码率品质 (Opus)", "LAN stream quality (Opus)"),
            Message::BitrateControl => ("局域网串流码率品质", "LAN stream quality"),
            Message::LosslessPcm => ("无损 PCM · 1.54 Mbps", "Lossless PCM · 1.54 Mbps"),
            Message::Lossless => ("无损", "Lossless"),
            Message::BitrateLosslessNotice => (
                "已实时切换为无损 PCM（48 kHz 16-bit，不断流）",
                "Switched to lossless PCM (48 kHz, 16-bit) without interrupting the stream",
            ),
            Message::BitrateChangedPrefix => (
                "已实时切换串流码率为 Opus ",
                "Stream bitrate changed to Opus ",
            ),
            Message::BitrateChangedSuffix => (" kbps（不断流）", " kbps without interruption"),
            Message::HiResTitle => ("Hi-Res 24-bit 无损母带", "Hi-Res 24-bit lossless audio"),
            Message::HiResHint => (
                "48 kHz · 24-bit 立体声直传（2.5 ms 超短帧，建议千兆有线或 5 GHz Wi-Fi）",
                "48 kHz · 24-bit stereo (2.5 ms frames; Gigabit Ethernet or 5 GHz Wi-Fi recommended)",
            ),
            Message::HiResEnable => ("启用 Hi-Res 24-bit 无损", "Enable Hi-Res 24-bit lossless"),
            Message::HiResOnNotice => (
                "已实时切换为 Hi-Res 24-bit 无损 PCM（48 kHz / 2.30 Mbps，不断流）",
                "Switched to Hi-Res 24-bit lossless PCM (48 kHz / 2.30 Mbps) without interruption",
            ),
            Message::HiResOffNotice => (
                "已切回标准无损 PCM（48 kHz 16-bit / 1.54 Mbps）",
                "Switched to standard lossless PCM (48 kHz, 16-bit / 1.54 Mbps)",
            ),
            Message::RemoteControl => (
                "允许已配对设备远程控制",
                "Allow paired devices to control this PC",
            ),
            Message::RemoteControlHint => (
                "允许远端一键将本机切换为临时喇叭或拉取本机音源",
                "Let paired devices use this PC as a temporary speaker or request its audio source",
            ),
            Message::NoLanIp => ("未检测到局域网 IP", "No LAN IP detected"),
            Message::ServicePort => ("服务监听端口 (TCP / UDP)", "Service port (TCP / UDP)"),
            Message::ServicePortHint => (
                "默认 8899 · 范围 1024-65535",
                "Default 8899 · Range 1024–65535",
            ),
            Message::PortResetNotice => (
                "已恢复默认端口 8899，重启后生效",
                "Default port 8899 restored. Restart to apply it.",
            ),
            Message::ApplyPort => ("应用端口", "Apply port"),
            Message::PortSavedPrefix => ("已保存监听端口 ", "Port "),
            Message::PortSavedSuffix => ("，重启应用后生效", " saved. Restart to apply it."),
            Message::InvalidPort => (
                "端口号无效，请输入 1024 到 65535 之间的数字",
                "Enter a port number from 1024 to 65535",
            ),
            Message::EncryptedTransport => (
                "局域网加密传输 (QUIC TLS 1.3)",
                "Encrypted LAN transport (QUIC TLS 1.3)",
            ),
            Message::EncryptionOnNotice => (
                "已开启局域网加密传输（对外推流使用 QUIC TLS 1.3）",
                "Encrypted LAN streaming enabled (QUIC TLS 1.3)",
            ),
            Message::EncryptionOffNotice => (
                "已切换为局域网免加密直连（低延迟 UDP，秒连）",
                "Switched to direct LAN transport (low latency UDP)",
            ),
            Message::EncryptionHint => (
                "默认关闭以使用免加密低延迟局域网 UDP 直连；开启后本机对外推流走 QUIC TLS 1.3 加密。接收端同时兼容加密与直连。",
                "Off by default for low latency UDP on your LAN. When enabled, outgoing streams use QUIC TLS 1.3. Receivers support both modes.",
            ),
            Message::NetworkStatus => ("当前本机网络状态", "Current network status"),
            Message::ConnectionType => ("本机连接方式", "Connection type"),
            Message::LanAddress => ("当前局域网地址", "LAN address"),
            Message::DeviceId => ("本机设备 ID", "Device ID"),
            Message::ThemeDark => ("深邃暗黑", "Obsidian Dark"),
            Message::ThemeMidnight => ("午夜深蓝", "Midnight Slate"),
            Message::ThemeLight => ("纯净浅色", "Studio Light"),
            Message::AddConnectDevices => ("添加与连接设备", "Add and connect devices"),
            Message::Scanning => ("扫描中", "Scanning"),
            Message::DiscoverScanManual => ("发现 / 扫码 / 手动", "Discover / Scan / Manual"),
            Message::UnpinWindow => ("取消窗口置顶", "Unpin window"),
            Message::PinWindow => ("置顶窗口", "Pin window"),
            Message::WindowPin => ("窗口置顶", "Always on top"),
            Message::Pinned => ("已置顶", "Pinned"),
            Message::Unpinned => ("未置顶", "Not pinned"),
            Message::HideParameters => ("收起参数", "Hide controls"),
            Message::Parameters => ("参数", "Controls"),
            Message::OpenSettings => ("打开本机设置", "Open settings"),
            Message::SettingsOpen => ("已打开", "Open"),
            Message::AppearanceAudio => ("外观与音频", "Appearance and audio"),
            Message::MinimizeWindow => ("最小化窗口", "Minimize window"),
            Message::RestoreWindow => ("还原窗口", "Restore window"),
            Message::MaximizeWindow => ("最大化窗口", "Maximize window"),
            Message::CloseWindow => ("关闭窗口", "Close window"),
            Message::MixBus => ("混音", "Mix"),
            Message::EndToEndLatency => ("延迟", "Latency"),
            Message::LiveBitrateColon => ("码率", "Bitrate"),
            Message::PacketLossColon => ("丢包", "Loss"),
            Message::Diagnostics => ("诊断", "Diagnostics"),
            Message::DiagnosticsDialog => {
                ("网络与音频实时诊断", "Live network and audio diagnostics")
            }
            Message::DiagnosticsTitle => {
                ("实时网络与音频诊断", "Live network and audio diagnostics")
            }
            Message::CloseDiagnostics => ("关闭诊断面板", "Close diagnostics"),
            Message::NetworkTransport => ("网络与传输", "Network and transport"),
            Message::LinkStatus => ("链路状态", "Link status"),
            Message::LocalAddressPaired => ("本机地址 / 已配对", "Local address / Paired"),
            Message::NotAvailable => ("未获取", "Unavailable"),
            Message::OneWayLatency => ("网络单程延迟", "One-way network latency"),
            Message::LiveBitrate => ("实时码率", "Live bitrate"),
            Message::PacketLossBuffer => ("丢包率 / 抖动缓冲", "Packet loss / Jitter buffer"),
            Message::PacketCounters => ("发 / 收 / 丢包计数", "Sent / Received / Dropped"),
            Message::AudioEngineBuffers => ("音频引擎与缓冲", "Audio engine and buffers"),
            Message::MasterOutputDevice => ("主总线输出设备", "Master output device"),
            Message::CaptureCounters => ("采集 帧/断流/丢帧", "Capture frames / Gaps / Drops"),
            Message::MixerOutputFrames => ("混音输出帧", "Mixed output frames"),
            Message::RemoteMixCounters => (
                "远端混音 水位/欠载/裁剪",
                "Remote mix fill / Underruns / Trims",
            ),
            Message::PlaybackCounters => (
                "播放 水位/重载/溢出",
                "Playback fill / Rebuffers / Overflows",
            ),
            Message::PlaybackUnderrun => ("播放欠载采样", "Playback underrun samples"),
            Message::QualityLatency => ("质量与延迟校对", "Quality and latency"),
            Message::ClippedSamples => ("削波采样 (发/收)", "Clipped samples (Tx/Rx)"),
            Message::DecodeCounters => (
                "解码异常 / PLC / 乱序",
                "Decode errors / PLC / Out of order",
            ),
            Message::AcousticLatency => ("声学实测总延迟", "Measured acoustic latency"),
            Message::VideoDiagnostics => ("视频管线诊断", "Video pipeline"),
            Message::DecoderSource => ("解码后端 / 视频源", "Decoder / Video source"),
            Message::ChunksDecode => ("收片 / 重组→解码", "Chunks / Assembly → Decode"),
            Message::VideoDropCounters => (
                "丢帧 / 队列 / 错 / 耗时",
                "Dropped / Queued / Errors / Time",
            ),
            Message::Calibrating => ("校对中...", "Calibrating..."),
            Message::CalibrateLatency => ("延迟校对", "Calibrate latency"),
            Message::StopTestTone => ("停止测试音", "Stop test tone"),
            Message::TestTone => ("440Hz 测试音", "440 Hz test tone"),
            Message::Reset => ("重置", "Reset"),
            Message::ExportDiagnostics => ("导出诊断报告", "Export report"),
            Message::RemoteOnly => ("仅远端推流", "Remote streaming only"),
            Message::IdleReady => ("空闲就绪", "Idle"),
            Message::Connecting => ("正在连接", "Connecting"),
            Message::UnpairedBlocked => ("未配对已拦截", "Unpaired device blocked"),
            Message::Uncalibrated => ("未校对", "Not calibrated"),
            Message::CalibrationRunning => {
                ("正在发射脉冲并监听...", "Emitting pulse and listening...")
            }
            Message::Uninitialized => ("未初始化", "Not initialized"),
            Message::ConnectedOpus => ("已连接 · Opus 48kHz / 5ms", "Connected · Opus 48kHz / 5ms"),
            Message::ConnectedPcm16 => ("已连接 · PCM 48kHz / 5ms", "Connected · PCM 48kHz / 5ms"),
            Message::ConnectedPcm24 => (
                "已连接 · Hi-Res PCM 24-bit / 2.5ms",
                "Connected · Hi-Res PCM 24-bit / 2.5ms",
            ),
            Message::ReconnectingPrefix => ("自动重连中（第 ", "Reconnecting (attempt "),
            Message::ReconnectingSuffix => (" 次）", ")"),
            Message::DeviceCountSuffix => (" 台", " devices"),
            Message::ConfidencePrefix => (" (置信 ", " (confidence "),
            Message::Standby => ("待机", "Standby"),
            Message::ChunksPerSecond => (" 片/s", " chunks/s"),
            Message::ExportedPrefix => ("已导出：", "Exported: "),
            Message::ExportFailedPrefix => ("导出失败：", "Export failed: "),
            Message::SidebarTabs => (
                "左侧设备与音源切换",
                "Switch between devices and app sources",
            ),
            Message::Devices => ("设备", "Devices"),
            Message::AppSources => ("应用音源", "App sources"),
            Message::NoPairedDevices => ("暂无已配对设备", "No paired devices"),
            Message::NoPairedDevicesHint => (
                "扫描同局域网设备并完成配对后将显示在此处",
                "Scan and pair devices on the same LAN to see them here",
            ),
            Message::AddDevice => ("+ 添加设备", "+ Add device"),
            Message::CollapseSidebar => ("收起侧栏", "Collapse sidebar"),
            Message::Offline => ("离线", "Offline"),
            Message::AddedToMix => ("已加入混音", "Added to mixer"),
            Message::OnlineAddToMix => ("在线 · 点击加入混音台", "Online · Click to add to mixer"),
            Message::ExpandSidebar => ("展开左侧设备栏", "Expand device sidebar"),
            Message::RefreshMediaApps => ("刷新运行中的媒体软件", "Refresh running media apps"),
            Message::NoMediaApps => (
                "未检测到已打开的音乐或媒体软件",
                "No open music or media apps detected",
            ),
            Message::Playing => ("播放中", "Playing"),
            Message::Captured => ("已采集", "Captured"),
            Message::OfflineReconnecting => ("离线 · 等待重连", "Offline · Waiting to reconnect"),
            Message::OnlineStandby => ("在线 · 待机", "Online · Standby"),
            Message::InputTrack => ("输入轨", "Input"),
            Message::OutputTrack => ("输出轨", "Output"),
            Message::ReadyToStream => ("待推流", "Armed"),
            Message::StreamingLive => ("推流中", "Streaming"),
            Message::RouteEnabled => ("已启用", "Enabled"),
            Message::RouteDisabled => ("未启用", "Off"),
            Message::VideoPreviewing => ("画面 · 预览中", "Video · Previewing"),
            Message::SetAsVideo => ("设为画面", "Use for video"),
            Message::VideoTrack => ("画面", "Video"),
            Message::SelectedAppsPrefix => ("已选 ", "Selected "),
            Message::SelectedAppsSuffix => (" 款应用", " apps"),
            Message::DetectedAppsPrefix => ("检测到 ", "Found "),
            Message::DetectedAppsSuffix => (" 款可采集应用", " capturable apps"),
            Message::CancelCapturePrefix => ("取消采集 ", "Stop capturing "),
            Message::AddCapturePrefix => ("添加采集 ", "Capture "),
            Message::OnlineActivePrefix => ("在线 · ", "Online · "),
            Message::OnlineActiveSuffix => (" 路流活跃", " active streams"),
            Message::Charging => ("充电 ", "Charging "),
            Message::Battery => ("电量 ", "Battery "),
            Message::ManualDirectConnect => ("手动地址直连", "Connect by address"),
            Message::Connect => ("连接", "Connect"),
            Message::ScanningLan => ("正在扫描局域网...", "Scanning LAN..."),
            Message::AutoDiscoverLan => ("自动发现局域网设备", "Discover LAN devices"),
            Message::RescanLan => ("重新扫描局域网设备", "Scan LAN again"),
            Message::AllFoundAdded => (
                "局域网内发现的设备均已添加",
                "All discovered devices have been added",
            ),
            Message::SearchingLan => (
                "正在同网段搜寻 AirRelay 设备...",
                "Searching for AirRelay devices on this network...",
            ),
            Message::NoNewLanDevice => (
                "暂未发现新的同网段 AirRelay 设备",
                "No new AirRelay devices found",
            ),
            Message::LanDiscoveryHint => (
                "请确认设备处于同一局域网，组播受限时可直接在下方输入 IP 连接。",
                "Check that devices share a LAN. If discovery is blocked, enter an IP address below.",
            ),
            Message::ProtocolIncompatible => ("协议不兼容", "Incompatible protocol"),
            Message::Added => ("已添加", "Added"),
            Message::NotAdded => ("未加入", "Not added"),
            Message::Add => ("+ 添加", "+ Add"),
            Message::FirstPair => ("首次配对", "Pair first"),
            Message::ScanQrToAdd => ("扫码添加", "Add with QR code"),
            Message::NoSetup => ("免配置", "No setup"),
            Message::WaitingLanIp => ("等待局域网 IP", "Waiting for LAN IP"),
            Message::WaitingLanConnection => ("等待局域网连接", "Waiting for LAN connection"),
            Message::ChooseMixSource => (
                "选择要加入混音的来源",
                "Choose a source to add to the mixer",
            ),
            Message::AudioMixer => ("混音台", "Mixer"),
            Message::MixerSourceTabs => ("混音台来源分类", "Mixer source categories"),
            Message::DeviceAudio => ("设备音频", "Device audio"),
            Message::AppMusic => ("软件音乐", "App audio"),
            Message::SoloMode => ("独奏模式", "Solo mode"),
            Message::AddSourceTrack => ("添加音轨", "Add track"),
            Message::CloseVideo => ("关闭画面", "Close video"),
            Message::InspectVideo => ("检查画面", "Inspect video"),
            Message::FloatingVideoInspection => ("悬浮视频画面检查", "Floating video preview"),
            Message::PreviewRelease => (
                "预览中（点击关闭释放渲染）",
                "Previewing (close to stop rendering)",
            ),
            Message::VirtualCameraForwarding => (
                "虚拟摄像头后台转发中（零 UI 渲染）",
                "Forwarding to virtual camera in background",
            ),
            Message::VideoHidden => ("未显示（零渲染开销）", "Hidden (no rendering)"),
            Message::NoDeviceTracks => ("暂无设备音轨", "No device audio tracks"),
            Message::NoDeviceTracksHint => (
                "在左侧设备栏点击「+ 输入轨」即可将设备输入添加到混音台",
                "Select + Input in the device sidebar to add a device input track",
            ),
            Message::NoAppTracks => ("暂无软件音乐音源", "No app audio sources"),
            Message::NoAppTracksHint => (
                "在左侧「采集应用音源」点击「添加音源」勾选音乐或媒体软件",
                "Choose an app in the left source pool to capture its audio",
            ),
            Message::MixerOutput => ("混音输出", "Output"),
            Message::ClearInput => ("清空输入", "Clear input"),
            Message::ClosePopover => ("关闭弹层", "Close popover"),
            Message::InvalidManualAddress => (
                "请输入有效的 IP:端口（例如 192.168.1.105:8899）",
                "Enter a valid IP:port (for example, 192.168.1.105:8899)",
            ),
            Message::DiagnosticsResetNotice => ("已重置诊断统计计数", "Diagnostic counters reset"),
            Message::PictureInPicture => ("画中画", "Picture-in-picture"),
            Message::NotEnabled => ("未启用", "Disabled"),
            Message::TrackVolume => ("音轨音量", "Track volume"),
            Message::AppVolume => ("软件音量", "App volume"),
            Message::MasterVolume => ("总输出音量", "Master volume"),
            Message::VideoPaused => ("已暂停", "Paused"),
            Message::WaitingVideo => ("等待画面", "Waiting for video"),
            Message::AeAfLocked => ("AE/AF 锁定", "AE/AF locked"),
            Message::Rotate90 => ("旋转 90°", "Rotate 90°"),
            Message::FlipHorizontal => ("水平镜像", "Flip horizontally"),
            Message::FlipVertical => ("垂直翻转", "Flip vertically"),
            Message::GridLines => ("参考线", "Grid"),
            Message::ResetVideo => ("重置画面", "Reset video"),
            Message::Brightness => ("画面亮度", "Brightness"),
            Message::Contrast => ("对比度", "Contrast"),
            Message::DigitalZoom => ("数码裁切缩放", "Digital crop zoom"),
            Message::WaitingMobileVideo => {
                ("等待移动端视频推流", "Waiting for mobile video stream")
            }
            Message::VideoStreamPaused => ("视频流输出已暂停", "Video stream paused"),
            Message::PipPositionHint => (
                "切换画中画停靠位置（居中 / 四角 / 两侧）",
                "Change picture-in-picture position",
            ),
            Message::PipPosition => ("画中画停靠位置", "Picture-in-picture position"),
            Message::CloseTemporaryPreview => (
                "关闭临时画面预览（虚拟摄像头保持后台转发）",
                "Close preview (virtual camera continues in background)",
            ),
            Message::HideVideoControls => ("收起调节", "Hide controls"),
            Message::VideoControls => ("画面调节", "Video controls"),
            Message::VirtualMicrophone => ("虚拟麦克风", "Virtual microphone"),
            Message::LocalHeadphones => ("本机耳机", "Local headphones"),
            Message::LocalSpeakers => ("本机扬声器", "Local speakers"),
            Message::OutputRoutes => ("输出路径", "Output routes"),
            Message::PauseAllOutputs => ("一键暂停全部输出", "Pause all outputs"),
            Message::RestoreOutputs => ("一键恢复上次输出", "Restore outputs"),
            Message::PauseAllOutputRoutes => ("暂停全部输出路径", "Pause all output routes"),
            Message::RestoreOutputRoutes => ("恢复上次输出路径", "Restore output routes"),
            Message::AllOutputsPaused => ("已全部暂停", "All outputs paused"),
            Message::RefreshOutputs => ("刷新可用输出设备", "Refresh available outputs"),
            Message::RefreshAudioOutputs => ("刷新音频输出设备", "Refresh audio outputs"),
            Message::SelectedOutputRoutes => ("已选择的输出路径", "Selected output routes"),
            Message::Selected => ("已选择", "Selected"),
            Message::LocalSpeakersHeadphones => {
                ("本机扬声器 / 耳机", "Local speakers / headphones")
            }
            Message::PairedDeviceStreams => ("已配对设备推流", "Paired device streams"),
            Message::NoActiveOutputRoutes => (
                "暂无已启用的输出路径，可切换到右侧分类一键启用",
                "No active output route. Choose a category on the right to enable one.",
            ),
            Message::NoOutputDevices => (
                "暂未检测到该分类下的可用输出设备",
                "No available output device in this category",
            ),
            Message::QuickEnableHint => (
                "未启用 · 点击快捷启用（右键更多）",
                "Disabled · Click to enable (right-click for more)",
            ),
            Message::QuickStreamHint => (
                "未推流 · 点击快捷推流（右键更多）",
                "Not streaming · Click to start (right-click for more)",
            ),
            Message::VirtualMicOutput => ("虚拟麦克风输出", "Virtual microphone output"),
            Message::LocalSpeakerOutput => {
                ("本机扬声器 / 耳机输出", "Local speaker / headphone output")
            }
            Message::Muted => ("已静音", "Muted"),
            Message::LocalMixRouteAction => ("切换输出到本地混音", "Toggle output to local mix"),
            Message::LocalMixRoute => ("本地混音路由", "Local mix route"),
            Message::Enabled => ("已开启", "Enabled"),
            Message::Disabled => ("已关闭", "Disabled"),
            Message::RemoteDeviceRouteAction => {
                ("切换输出到远端设备", "Toggle output to remote device")
            }
            Message::RemoteDeviceRoute => ("远端设备路由", "Remote device route"),
            Message::UnmuteTrack => ("取消此音轨静音", "Unmute this track"),
            Message::MuteTrack => ("静音此音轨", "Mute this track"),
            Message::Unmute => ("取消静音", "Unmute"),
            Message::MuteTrackShort => ("静音音轨", "Mute track"),
            Message::SoloTrack => ("独奏此音轨", "Solo this track"),
            Message::TrackSolo => ("音轨独奏", "Track solo"),
            Message::Soloing => ("独奏中", "Soloing"),
            Message::Monitor => ("监", "Mon"),
            Message::MonitorTrack => ("本机监听此音轨", "Monitor this track locally"),
            Message::LocalMonitor => ("本机监听", "Local monitoring"),
            Message::Monitoring => ("监听中", "Monitoring"),
            Message::Mute => ("静音", "Mute"),
            Message::MuteApp => ("静音此软件", "Mute this app"),
            Message::MasterOutput => ("总输出", "Master output"),
            Message::LocalMasterSwitch => ("本地输出总控开关", "Local master output"),
            Message::LocalMaster => ("总输出 · 本地总控", "Master output · Local"),
            Message::RemoteMasterSwitch => ("远端推流总控开关", "Remote stream master output"),
            Message::RemoteMaster => ("总输出 · 远端总控", "Master output · Remote"),
            Message::Allowed => ("放行", "On"),
            Message::OutputRoutePrefix => ("输出路由：", "Output route: "),
            Message::ForcedDenoiseTitle => {
                ("语音降噪（控制端强制）", "Noise reduction (forced locally)")
            }
            Message::LocalExecuted => ("本机执行", "runs locally"),
            Message::ForcedDenoiseHint => (
                "已在设置中开启控制端强制降噪，本机将对本轨执行实时降噪",
                "Forced local noise reduction is enabled in Settings for this track",
            ),
            Message::TrackDenoiseHint => (
                "本机仅作远程遥控开关，降噪由推流被控端执行（可在设置中强制本机开启）",
                "Noise reduction runs on the sender; this PC controls it remotely",
            ),
            Message::DenoiseLevel => ("语音降噪等级", "Noise reduction level"),
            Message::ChannelMapping => ("声道映射", "Channel mapping"),
            Message::PhoneLens => ("手机镜头源", "Phone lens"),
            Message::OutputResolution => ("输出分辨率", "Output resolution"),
            Message::TargetFrameRate => ("目标帧率", "Target frame rate"),
            Message::CodecFormat => ("硬件解码与编码格式", "Hardware codec"),
            Message::LiveLinkLatency => ("实时链路与延迟", "Live link and latency"),
            Message::WaitingLatencyWave => (
                "等待音频流建立后显示延迟波形...",
                "Waiting for audio stream to show latency history...",
            ),
            Message::AverageLatency => ("平均延迟", "Average latency"),
            Message::MaxLatency => ("最大延迟", "Maximum latency"),
            Message::JitterBuffer => ("抖动缓冲", "Jitter buffer"),
            Message::PlaybackBuffer => ("播放缓冲", "Playback buffer"),
            Message::LossConcealment => ("丢包 / 补帧", "Loss / Concealment"),
            Message::PingIdleHint => (
                "发送 20ms 声学脉冲并由本机麦克风测回声总延迟",
                "Send a 20 ms acoustic pulse and measure the return with this PC's microphone",
            ),
            Message::PingRunningHint => (
                "正在发射脉冲并监听远端扬声器回声...",
                "Emitting a pulse and listening for the remote speaker echo...",
            ),
            Message::SwitchRemoteDevice => ("切换到远端设备", "Switch to remote device"),
            Message::RemoteExecuted => ("被控端执行", "runs on remote device"),
            Message::NoRemoteDevice => ("暂无可控制的远端设备", "No remote device available"),
            Message::NoRemoteDeviceHint => (
                "请先在左侧添加并配对设备，点击设备卡片即可切换其输入 / 临时喇叭状态。",
                "Add and pair a device in the left sidebar, then select it to control its input or playback.",
            ),
            Message::RemoteDevice => ("远端设备", "Remote device"),
            Message::Sync => ("同步", "Sync"),
            Message::RemoteControlDenied => (
                "对方已关闭「允许已配对设备远程控制」，目前仅可查看状态。",
                "The other device has disabled remote control. Its status is read-only.",
            ),
            Message::RemoteRoutingHint => (
                "输入轨请在左侧设备栏或混音台管理；输出轨请在「输出路径」统一控制。",
                "Manage input tracks in the device sidebar or mixer; control output tracks uniformly in Output Routes.",
            ),
            Message::AutoDefaultSpeaker => {
                ("自动使用默认扬声器", "Use default speaker automatically")
            }
            Message::WaitingRemoteDevices => {
                ("等待对方同步设备列表...", "Waiting for the device list...")
            }
            Message::DisableRemotePlayback => ("关闭远端播放", "Disable remote playback"),
            Message::VirtualMicTag => (" [虚拟麦]", " [Virtual mic]"),
            Message::DefaultTag => (" [默认]", " [Default]"),
            Message::RemotePlaybackTarget => {
                ("远端播放落点（临时喇叭）", "Remote playback destination")
            }
            Message::RemoteOutputDevice => ("对端输出设备", "Remote output device"),
            Message::RemotePlaybackMute => ("远端播放静音", "Mute remote playback"),
            Message::DefaultMicRefresh => (
                "默认麦克风（点击右上角「同步」刷新）",
                "Default microphone (use Sync to refresh)",
            ),
            Message::FollowDefaultMic => ("跟随设备默认麦克风", "Use device default microphone"),
            Message::MobileMic => ("移动设备麦克风", "Mobile device microphone"),
            Message::MicInputDevice => ("麦克风输入设备", "Microphone input device"),
            Message::RemoteStreamQuality => ("远端串流码率品质", "Remote stream quality"),
            Message::RemoteBitrateControl => ("遥控远端串流码率", "Control remote stream bitrate"),
            Message::HiResRemote => (
                "Hi-Res 24-bit 无损母带 (2.30 Mbps)",
                "Hi-Res 24-bit lossless (2.30 Mbps)",
            ),
            Message::ToggleRemoteHiRes => (
                "切换远端 Hi-Res 24-bit 无损",
                "Toggle remote Hi-Res 24-bit lossless",
            ),
            Message::RemoteDenoise => ("远端语音降噪", "Remote noise reduction"),
            Message::RemoteDenoiseGroup => ("远端语音降噪等级", "Remote noise reduction level"),
            Message::RemoteDenoiseHint => (
                "降噪计算保留在推流被控端，本机仅作远程遥控以降低负载",
                "Noise reduction runs on the sending device; this PC only controls it remotely",
            ),
            Message::RemoteCaptureSources => ("远端采集音源", "Remote capture sources"),
            Message::NoRemoteApps => (
                "未检测到对方正在运行的白名单媒体软件，或尚未同步状态。",
                "No supported media apps detected on the other device, or status has not synced yet.",
            ),
            Message::Capturing => ("采集中", "Capturing"),
            Message::ClickToCapture => ("点击拉取", "Click to capture"),
            Message::RemoteMixHint => (
                "声音已汇入本机混音台，请在本机混音台调节音量与静音。",
                "Audio is in the local mixer. Adjust its volume and mute there.",
            ),
            Message::VirtualDriverStatus => ("PC 虚拟驱动输出状态", "PC virtual device status"),
            Message::VideoDriverWaiting => (
                "本地预览已就绪 · 等待虚拟摄像头驱动",
                "Local preview ready · Waiting for virtual camera driver",
            ),
            Message::VideoOutputPaused => {
                ("已禁用 · 预览输出暂停", "Disabled · Preview output paused")
            }
            Message::MasterBusOutput => ("混音总线总输出", "Mixer master output"),
            Message::MasterBusMuted => (
                "已禁用 · 本机总输出静音",
                "Disabled · Local master output muted",
            ),
            Message::NoVirtualAudioDevice => (
                "未检测到虚拟音频设备（可安装 VB-Cable）",
                "No virtual audio device found (VB-Cable can be installed)",
            ),
            Message::VirtualMicDisabled => ("未启用虚拟麦克风", "Virtual microphone disabled"),
            Message::ClearVirtualMic => ("清空虚拟麦克风输出", "Clear virtual microphone outputs"),
            Message::LocalSpeakersDisabled => (
                "未启用本机扬声器 / 耳机",
                "Local speakers / headphones disabled",
            ),
            Message::ClearLocalSpeakers => (
                "清空本机扬声器 / 耳机输出",
                "Clear local speaker / headphone outputs",
            ),
            Message::NoRemoteStream => ("未推流至已配对设备", "Not streaming to paired devices"),
            Message::StopAllRemoteStreams => ("停止全部远端设备推流", "Stop all remote streams"),
            Message::MixOutputTargets => ("混音输出目标", "Mixer output targets"),
            Message::RefreshOutputDevices => {
                ("刷新 Windows 输出音频设备", "Refresh Windows audio outputs")
            }
            Message::VirtualMicMulti => {
                ("虚拟麦克风（支持多选）", "Virtual microphones (multiple)")
            }
            Message::LocalSpeakersMulti => (
                "本机扬声器 / 耳机（支持多选）",
                "Speakers / headphones (multiple)",
            ),
            Message::PairedDevicesMulti => (
                "已配对设备（支持多选推流）",
                "Paired devices (multiple streams)",
            ),
            Message::OutputLatencyParams => ("输出与延迟参数", "Output and latency"),
            Message::MixerSampleRate => ("混音总线采样率", "Mixer sample rate"),
            Message::LimiterTitle => ("防削波软限幅器 (Limiter)", "Soft limiter"),
            Message::LimiterHint => (
                "防止多路音频叠加时爆音失真",
                "Prevent clipping when multiple audio sources are mixed",
            ),
            Message::LimiterLabel => ("防削波软限幅器", "Soft limiter"),
            Message::BitrateBufferSettings => ("串流码率与缓冲设置", "Stream bitrate and buffer"),
            Message::SettingsButton => ("设置", "Settings"),
            Message::SyncOffset => ("音画同步偏移", "Audio/video sync offset"),
            Message::FloatPcm => ("浮点 PCM", "Float PCM"),
            Message::LosslessPcmShort => ("无损 PCM", "Lossless PCM"),
            Message::DefaultSuffix => (" · 默认", " · Default"),
            Message::StreamingSuffix => (" · 推流中", " · Streaming"),
            Message::OnlineSuffix => (" · 在线", " · Online"),
            Message::OfflineSuffix => (" · 离线", " · Offline"),
            Message::PairAriaPrefix => ("与 ", "Pair with "),
            Message::PairAriaMiddle => (
                " 配对，请确认对方屏幕上显示数字 ",
                ". Confirm the code shown on the other device: ",
            ),
            Message::PairQuestionPrefix => ("与 “", "Pair with “"),
            Message::PairQuestionSuffix => ("” 配对？", "”?"),
            Message::PairWaitingHint => (
                "你已接受，请在对方设备上点击「接受」完成配对",
                "You accepted. Tap Accept on the other device to complete pairing.",
            ),
            Message::PairCompareHint => (
                "请确认对方设备上显示相同数字",
                "Confirm that the same code appears on the other device",
            ),
            Message::Reject => ("拒绝", "Reject"),
            Message::PairRejected => ("已拒绝配对", "Pairing rejected"),
            Message::PairCancelled => ("已取消配对", "Pairing cancelled"),
            Message::ResizeSidebar => (
                "拖动调整左侧来源池宽度（双击重置）",
                "Drag to resize the source sidebar (double-click to reset)",
            ),
            Message::ResizeInspector => (
                "拖动调整右侧检查器宽度（双击重置）",
                "Drag to resize the inspector (double-click to reset)",
            ),
            Message::WaitingPeerAccept => ("等待对方接受...", "Waiting for the other device..."),
            Message::Accept => ("接受", "Accept"),
            Message::DeviceActionsSuffix => (" 操作菜单", " actions"),
            Message::RenameDevice => ("重命名设备", "Rename device"),
            Message::RemoveDevice => ("移除设备", "Remove device"),
            Message::ConfirmRemovePrefix => ("确认移除设备 ", "Confirm removal of "),
            Message::RemoveQuestionPrefix => ("移除 “", "Remove “"),
            Message::RemoveQuestionSuffix => ("”？", "”?"),
            Message::RemoveWarning => (
                "移除后将取消配对，下次连接需要重新确认",
                "Removing this device cancels pairing. You will need to confirm it again next time.",
            ),
            Message::Cancel => ("取消", "Cancel"),
            Message::Remove => ("移除", "Remove"),
            Message::RenameHint => (
                "留空将恢复设备原始名称",
                "Leave blank to restore the original device name",
            ),
            Message::RenamePlaceholder => ("输入设备备注名...", "Enter a device nickname..."),
            Message::DeviceIcon => ("设备图标", "Device icon"),
            Message::Save => ("保存", "Save"),
            Message::InspectorTabs => ("右侧栏功能切换", "Inspector sections"),
            Message::TrackSettings => ("音轨设置", "Tracks"),
            Message::RemoteControlTab => ("远端控制", "Remote"),
            Message::InspectorContext => ("检查器上下文切换", "Inspector context"),
            Message::CurrentTrack => ("当前音轨", "Current track"),
            Message::VideoFrame => ("视频画面", "Video"),
            Message::SelectTrackHint => (
                "请先在混音台添加或选中一条音轨。",
                "Add or select a track in the mixer first.",
            ),
        };
        match self {
            Self::SimplifiedChinese => zh,
            Self::TraditionalChinese => additional::message(message).0,
            Self::English => en,
            Self::Arabic => additional::message(message).1,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Message {
    DeviceProperties,
    InputLink,
    FromDevice,
    OutputLink,
    ToDevice,
    LatencyHistory,
    PacketLoss,
    AvailableSources,
    SortRemove,
    VmicBackend,
    VbCableMic,
    DriverNotFound,
    VmicDownload,
    VmicReprobe,
    VmicProbing,
    VmicAutoHint,
    VmicSetup,
    VmicSetupHint,
    VmicSampleRateHint,
    VmicGetVbCable,
    VmicInstalled,
    NotNow,
    NativeDriver,
    NotInstalled,
    VirtualAudioEndpoints,
    VirtualAudioEndpointHint,
    VbCableMixHint,
    CurrentEndpoint,
    VmicBackendChanged,
    ReceivedShort,
    SentShort,
    Settings,
    SettingsDialog,
    General,
    Appearance,
    AudioVideo,
    Streaming,
    Network,
    GeneralTitle,
    GeneralSubtitle,
    AppearanceTitle,
    AppearanceSubtitle,
    AudioVideoTitle,
    AudioVideoSubtitle,
    StreamingTitle,
    StreamingSubtitle,
    NetworkTitle,
    NetworkSubtitle,
    CloseSettings,
    SettingsAutosaved,
    Done,
    DeviceName,
    NameRestartHint,
    DefaultSystemName,
    NameSavedNotice,
    NameResetNotice,
    LaunchAtStartup,
    LaunchAtStartupHint,
    StartupEnabledNotice,
    StartupDisabledNotice,
    CloseToTray,
    CloseToTrayHint,
    Language,
    LanguageHint,
    SystemLanguage,
    Theme,
    UiScale,
    Font,
    FontHint,
    SystemDefaultFont,
    LoadingFonts,
    Switching,
    Unavailable,
    On,
    Off,
    OutputBuffer,
    ForceDenoise,
    ForceDenoiseHint,
    ForceDenoiseOn,
    ForceDenoiseOff,
    SoftwareDecoder,
    AutoDecoder,
    Ready,
    DecoderChangedPrefix,
    VideoDecoder,
    VideoDecoderHint,
    Standard,
    Economy,
    HighQuality,
    Maximum,
    Bitrate,
    BitrateControl,
    LosslessPcm,
    Lossless,
    BitrateLosslessNotice,
    BitrateChangedPrefix,
    BitrateChangedSuffix,
    HiResTitle,
    HiResHint,
    HiResEnable,
    HiResOnNotice,
    HiResOffNotice,
    RemoteControl,
    RemoteControlHint,
    NoLanIp,
    ServicePort,
    ServicePortHint,
    PortResetNotice,
    ApplyPort,
    PortSavedPrefix,
    PortSavedSuffix,
    InvalidPort,
    EncryptedTransport,
    EncryptionOnNotice,
    EncryptionOffNotice,
    EncryptionHint,
    NetworkStatus,
    ConnectionType,
    LanAddress,
    DeviceId,
    ThemeDark,
    ThemeMidnight,
    ThemeLight,
    AddConnectDevices,
    Scanning,
    DiscoverScanManual,
    UnpinWindow,
    PinWindow,
    WindowPin,
    Pinned,
    Unpinned,
    HideParameters,
    Parameters,
    OpenSettings,
    SettingsOpen,
    AppearanceAudio,
    MinimizeWindow,
    RestoreWindow,
    MaximizeWindow,
    CloseWindow,
    MixBus,
    EndToEndLatency,
    LiveBitrateColon,
    PacketLossColon,
    Diagnostics,
    DiagnosticsDialog,
    DiagnosticsTitle,
    CloseDiagnostics,
    NetworkTransport,
    LinkStatus,
    LocalAddressPaired,
    NotAvailable,
    OneWayLatency,
    LiveBitrate,
    PacketLossBuffer,
    PacketCounters,
    AudioEngineBuffers,
    MasterOutputDevice,
    CaptureCounters,
    MixerOutputFrames,
    RemoteMixCounters,
    PlaybackCounters,
    PlaybackUnderrun,
    QualityLatency,
    ClippedSamples,
    DecodeCounters,
    AcousticLatency,
    VideoDiagnostics,
    DecoderSource,
    ChunksDecode,
    VideoDropCounters,
    Calibrating,
    CalibrateLatency,
    StopTestTone,
    TestTone,
    Reset,
    ExportDiagnostics,
    RemoteOnly,
    IdleReady,
    Connecting,
    UnpairedBlocked,
    Uncalibrated,
    CalibrationRunning,
    Uninitialized,
    ConnectedOpus,
    ConnectedPcm16,
    ConnectedPcm24,
    ReconnectingPrefix,
    ReconnectingSuffix,
    DeviceCountSuffix,
    ConfidencePrefix,
    Standby,
    ChunksPerSecond,
    ExportedPrefix,
    ExportFailedPrefix,
    SidebarTabs,
    Devices,
    AppSources,
    NoPairedDevices,
    NoPairedDevicesHint,
    AddDevice,
    CollapseSidebar,
    Offline,
    AddedToMix,
    OnlineAddToMix,
    ExpandSidebar,
    RefreshMediaApps,
    NoMediaApps,
    Playing,
    Captured,
    OfflineReconnecting,
    OnlineStandby,
    InputTrack,
    OutputTrack,
    ReadyToStream,
    StreamingLive,
    RouteEnabled,
    RouteDisabled,
    VideoPreviewing,
    SetAsVideo,
    VideoTrack,
    SelectedAppsPrefix,
    SelectedAppsSuffix,
    DetectedAppsPrefix,
    DetectedAppsSuffix,
    CancelCapturePrefix,
    AddCapturePrefix,
    OnlineActivePrefix,
    OnlineActiveSuffix,
    Charging,
    Battery,
    ManualDirectConnect,
    Connect,
    ScanningLan,
    AutoDiscoverLan,
    RescanLan,
    AllFoundAdded,
    SearchingLan,
    NoNewLanDevice,
    LanDiscoveryHint,
    ProtocolIncompatible,
    Added,
    NotAdded,
    Add,
    FirstPair,
    ScanQrToAdd,
    NoSetup,
    WaitingLanIp,
    WaitingLanConnection,
    ChooseMixSource,
    AudioMixer,
    MixerSourceTabs,
    DeviceAudio,
    AppMusic,
    SoloMode,
    AddSourceTrack,
    CloseVideo,
    InspectVideo,
    FloatingVideoInspection,
    PreviewRelease,
    VirtualCameraForwarding,
    VideoHidden,
    NoDeviceTracks,
    NoDeviceTracksHint,
    NoAppTracks,
    NoAppTracksHint,
    MixerOutput,
    ClearInput,
    ClosePopover,
    InvalidManualAddress,
    DiagnosticsResetNotice,
    PictureInPicture,
    NotEnabled,
    TrackVolume,
    AppVolume,
    MasterVolume,
    VideoPaused,
    WaitingVideo,
    AeAfLocked,
    Rotate90,
    FlipHorizontal,
    FlipVertical,
    GridLines,
    ResetVideo,
    Brightness,
    Contrast,
    DigitalZoom,
    WaitingMobileVideo,
    VideoStreamPaused,
    PipPositionHint,
    PipPosition,
    CloseTemporaryPreview,
    HideVideoControls,
    VideoControls,
    VirtualMicrophone,
    LocalHeadphones,
    LocalSpeakers,
    OutputRoutes,
    PauseAllOutputs,
    RestoreOutputs,
    PauseAllOutputRoutes,
    RestoreOutputRoutes,
    AllOutputsPaused,
    RefreshOutputs,
    RefreshAudioOutputs,
    SelectedOutputRoutes,
    Selected,
    LocalSpeakersHeadphones,
    PairedDeviceStreams,
    NoActiveOutputRoutes,
    NoOutputDevices,
    QuickEnableHint,
    QuickStreamHint,
    VirtualMicOutput,
    LocalSpeakerOutput,
    Muted,
    LocalMixRouteAction,
    LocalMixRoute,
    Enabled,
    Disabled,
    RemoteDeviceRouteAction,
    RemoteDeviceRoute,
    UnmuteTrack,
    MuteTrack,
    Unmute,
    MuteTrackShort,
    SoloTrack,
    TrackSolo,
    Soloing,
    Monitor,
    MonitorTrack,
    LocalMonitor,
    Monitoring,
    Mute,
    MuteApp,
    MasterOutput,
    LocalMasterSwitch,
    LocalMaster,
    RemoteMasterSwitch,
    RemoteMaster,
    Allowed,
    OutputRoutePrefix,
    ForcedDenoiseTitle,
    LocalExecuted,
    ForcedDenoiseHint,
    TrackDenoiseHint,
    DenoiseLevel,
    ChannelMapping,
    PhoneLens,
    OutputResolution,
    TargetFrameRate,
    CodecFormat,
    LiveLinkLatency,
    WaitingLatencyWave,
    AverageLatency,
    MaxLatency,
    JitterBuffer,
    PlaybackBuffer,
    LossConcealment,
    PingIdleHint,
    PingRunningHint,
    SwitchRemoteDevice,
    RemoteExecuted,
    NoRemoteDevice,
    NoRemoteDeviceHint,
    RemoteDevice,
    Sync,
    RemoteControlDenied,
    RemoteRoutingHint,
    AutoDefaultSpeaker,
    WaitingRemoteDevices,
    DisableRemotePlayback,
    VirtualMicTag,
    DefaultTag,
    RemotePlaybackTarget,
    RemoteOutputDevice,
    RemotePlaybackMute,
    DefaultMicRefresh,
    FollowDefaultMic,
    MobileMic,
    MicInputDevice,
    RemoteStreamQuality,
    RemoteBitrateControl,
    HiResRemote,
    ToggleRemoteHiRes,
    RemoteDenoise,
    RemoteDenoiseGroup,
    RemoteDenoiseHint,
    RemoteCaptureSources,
    NoRemoteApps,
    Capturing,
    ClickToCapture,
    RemoteMixHint,
    VirtualDriverStatus,
    VideoDriverWaiting,
    VideoOutputPaused,
    MasterBusOutput,
    MasterBusMuted,
    NoVirtualAudioDevice,
    VirtualMicDisabled,
    ClearVirtualMic,
    LocalSpeakersDisabled,
    ClearLocalSpeakers,
    NoRemoteStream,
    StopAllRemoteStreams,
    MixOutputTargets,
    RefreshOutputDevices,
    VirtualMicMulti,
    LocalSpeakersMulti,
    PairedDevicesMulti,
    OutputLatencyParams,
    MixerSampleRate,
    LimiterTitle,
    LimiterHint,
    LimiterLabel,
    BitrateBufferSettings,
    SettingsButton,
    SyncOffset,
    FloatPcm,
    LosslessPcmShort,
    DefaultSuffix,
    StreamingSuffix,
    OnlineSuffix,
    OfflineSuffix,
    PairAriaPrefix,
    PairAriaMiddle,
    PairQuestionPrefix,
    PairQuestionSuffix,
    PairWaitingHint,
    PairCompareHint,
    Reject,
    PairRejected,
    PairCancelled,
    ResizeSidebar,
    ResizeInspector,
    WaitingPeerAccept,
    Accept,
    DeviceActionsSuffix,
    RenameDevice,
    RemoveDevice,
    ConfirmRemovePrefix,
    RemoveQuestionPrefix,
    RemoveQuestionSuffix,
    RemoveWarning,
    Cancel,
    Remove,
    RenameHint,
    RenamePlaceholder,
    DeviceIcon,
    Save,
    InspectorTabs,
    TrackSettings,
    RemoteControlTab,
    InspectorContext,
    CurrentTrack,
    VideoFrame,
    SelectTrackHint,
}

#[cfg(test)]
mod tests {
    use super::{Language, LanguageChoice, Message, normalize_network_digits};

    #[test]
    fn system_language_and_saved_choice_have_stable_fallbacks() {
        assert_eq!(
            Language::from_system_tag(Some("zh-Hans-CN")),
            Language::SimplifiedChinese
        );
        assert_eq!(Language::from_system_tag(Some("en-US")), Language::English);
        assert_eq!(
            LanguageChoice::from_str_lossy("unknown"),
            LanguageChoice::SimplifiedChinese
        );
        assert_eq!(
            LanguageChoice::from_str_lossy("system"),
            LanguageChoice::System
        );
        assert_eq!(
            LanguageChoice::from_str_lossy("en-US").resolve(),
            Language::English
        );
        assert_eq!(Language::English.text(Message::Done), "Done");
    }

    #[test]
    fn added_languages_follow_system_tags_and_round_trip_through_settings() {
        for (tag, choice, language) in [
            (
                "zh-Hant-HK",
                LanguageChoice::TraditionalChinese,
                Language::TraditionalChinese,
            ),
            (
                "zh_TW",
                LanguageChoice::TraditionalChinese,
                Language::TraditionalChinese,
            ),
            ("ar-SA", LanguageChoice::Arabic, Language::Arabic),
        ] {
            assert_eq!(Language::from_system_tag(Some(tag)), language);
            assert_eq!(
                LanguageChoice::from_str_lossy(choice.as_str()).resolve(),
                language
            );
        }
        assert_eq!(
            Language::from_system_tag(Some("zh-Hans-TW")),
            Language::SimplifiedChinese
        );
        assert_eq!(Language::TraditionalChinese.horizontal_sign(), 1.0);
        assert_eq!(Language::Arabic.horizontal_sign(), -1.0);
        assert_eq!(Language::TraditionalChinese.text(Message::Devices), "裝置");
        assert_eq!(Language::Arabic.text(Message::Devices), "الأجهزة");
    }

    #[test]
    fn arabic_network_numbers_keep_their_native_address_order() {
        assert_eq!(
            normalize_network_digits(" ١٩٢٫١٦٨٫١٫١٠:۸۸۹۹ "),
            "192.168.1.10:8899"
        );
        assert_eq!(
            normalize_network_digits("[٢٠٠١:db8::۱]:8899"),
            "[2001:db8::1]:8899"
        );
    }
}
