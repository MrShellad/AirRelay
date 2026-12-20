//! Traditional Chinese and Arabic translations for the desktop UI.

use super::{Language, Message};

pub(super) fn notice(language: Language, value: &str) -> String {
    let translations = match value {
        "请先向远端设备推流，再点击延迟校对" => (
            "請先將音訊串流至遠端裝置，再測量延遲。",
            "ابدأ البث إلى جهاز بعيد قبل قياس زمن الانتقال.",
        ),
        "未检测到远端回声，请调大远端扬声器音量并靠近麦克风重试" => (
            "未偵測到遠端回音。請調高遠端揚聲器的音量並靠近麥克風後再試。",
            "لم يُرصد صدى من الجهاز البعيد. ارفع صوت مكبّره وقرّبه من الميكروفون، ثم أعد المحاولة.",
        ),
        "请先在右侧「混音输出」选择一个输出设备再开启测试音" => (
            "請先在「混音輸出」選擇輸出裝置，再播放測試音。",
            "اختر جهاز إخراج في «الإخراج» قبل تشغيل نغمة الاختبار.",
        ),
        "未配对设备已拦截：仅允许向已配对设备推送音频" => (
            "已封鎖未配對的裝置。音訊只能串流至已配對的裝置。",
            "حُظر جهاز غير مقترن. يمكن بث الصوت إلى الأجهزة المقترنة فقط.",
        ),
        "请先点击「添加音源」选择要采集的应用" => (
            "請先選擇要擷取聲音的應用程式。",
            "اختر تطبيقًا أولًا لالتقاط صوته.",
        ),
        "QUIC 音频传输端口未就绪" => (
            "QUIC 音訊傳輸連接埠尚未就緒。",
            "منفذ نقل الصوت عبر QUIC غير جاهز.",
        ),
        "仅允许控制已配对设备" => (
            "只能控制已配對的裝置。",
            "يمكن التحكم في الأجهزة المقترنة فقط.",
        ),
        "对方未认可配对凭据，媒体流已被拦截" => (
            "對方拒絕了配對憑證，已封鎖媒體串流。",
            "رفض الجهاز الآخر بيانات الإقران، فحُظر بث الوسائط.",
        ),
        "对方地址无效或配对通道未就绪，需双方在线确认" => (
            "遠端位址無效或配對通道尚未就緒。兩部裝置都必須在線確認。",
            "العنوان البعيد غير صالح أو قناة الإقران غير جاهزة. يجب اتصال الجهازين للتأكيد.",
        ),
        "对方已拒绝配对" => ("對方已拒絕配對。", "رفض الجهاز الآخر الإقران."),
        _ => ("", ""),
    };
    let rtl = language.is_rtl();
    let translated = if rtl { translations.1 } else { translations.0 };
    if !translated.is_empty() {
        return translated.into();
    }
    if let Some(error) = value.strip_prefix("无法打开输出音频设备：") {
        return if rtl {
            format!("تعذّر فتح جهاز إخراج الصوت: {error}")
        } else {
            format!("無法開啟音訊輸出裝置：{error}")
        };
    }
    if let Some(role) = value.strip_prefix("已下发模式切换：") {
        let role = language.display_label(role);
        return if rtl {
            format!("طُلب تغيير وظيفة الصوت إلى: {role}")
        } else {
            format!("已要求切換音訊模式：{role}")
        };
    }
    if let Some(name) = value
        .strip_prefix("已完成与 ")
        .and_then(|s| s.strip_suffix(" 的配对并加入来源池"))
    {
        return if rtl {
            format!("تم الإقران مع «{name}» وإضافته إلى المصادر")
        } else {
            format!("已與 {name} 配對並加入來源清單")
        };
    }
    if let Some(name) = value
        .strip_prefix("与 ")
        .and_then(|s| s.strip_suffix(" 的配对请求已超时"))
    {
        return if rtl {
            format!("انتهت مهلة طلب الإقران مع «{name}»")
        } else {
            format!("與 {name} 的配對要求已逾時")
        };
    }
    if let Some(name) = value.strip_suffix(" 已取消配对并从列表移除") {
        return if rtl {
            format!("أُلغي الإقران مع «{name}» وأُزيل الجهاز من القائمة")
        } else {
            format!("已解除與 {name} 的配對並從清單移除")
        };
    }
    if let Some((name, reason)) = value
        .strip_prefix("与 ")
        .and_then(|s| s.split_once(" 的配对未完成："))
    {
        let reason = language.notice(reason);
        return if rtl {
            format!("لم يكتمل الإقران مع «{name}»: {reason}")
        } else {
            format!("未能與 {name} 完成配對：{reason}")
        };
    }
    value.into()
}

pub(super) const fn message(message: Message) -> (&'static str, &'static str) {
    match message {
        Message::DeviceProperties => ("屬性", "الخصائص"),
        Message::InputLink => ("輸入連線", "اتصال الإدخال"),
        Message::FromDevice => ("裝置至本機", "من الجهاز إلى هذا الكمبيوتر"),
        Message::OutputLink => ("輸出連線", "اتصال الإخراج"),
        Message::ToDevice => ("本機至裝置", "من هذا الكمبيوتر إلى الجهاز"),
        Message::LatencyHistory => ("即時連線延遲", "زمن انتقال الاتصال الحالي"),
        Message::PacketLoss => ("封包遺失率", "فقد الحزم"),
        Message::AvailableSources => ("可加入的音源", "المصادر المتاحة"),
        Message::SortRemove => ("排序／移除", "إعادة الترتيب / الإزالة"),
        Message::VmicBackend => ("虛擬麥克風後端", "النظام الخلفي للميكروفون الافتراضي"),
        Message::VbCableMic => ("虛擬麥克風（VB-Cable）", "الميكروفون الافتراضي (VB-Cable)"),
        Message::DriverNotFound => ("找不到驅動程式", "لم يُعثر على برنامج التشغيل"),
        Message::VmicDownload => ("前往下載", "تنزيل"),
        Message::VmicReprobe => ("重新偵測", "إعادة التحقق"),
        Message::VmicProbing => (
            "正在重新偵測虛擬音訊裝置…",
            "جارٍ التحقق من أجهزة الصوت الافتراضية…",
        ),
        Message::VmicAutoHint => (
            "自動模式優先使用 AirRelay 驅動程式，未安裝時會改用 VB-Cable 或 VoiceMeeter。",
            "يفضّل الوضع التلقائي برنامج تشغيل AirRelay، ويستخدم VB-Cable أو VoiceMeeter عند غيابه.",
        ),
        Message::VmicSetup => ("啟用虛擬麥克風", "إعداد ميكروفون افتراضي"),
        Message::VmicSetupHint => (
            "找不到虛擬音訊驅動程式。若要在 OBS、TeamSpeak 或 Discord 接收 AirRelay 混音，可安裝 VB-Cable。",
            "لم يُعثر على برنامج تشغيل صوت افتراضي. ثبّت VB-Cable لاستقبال مزيج AirRelay في OBS أو TeamSpeak أو Discord.",
        ),
        Message::VmicSampleRateHint => (
            "請在系統音效設定中將 CABLE Input 和 CABLE Output 的取樣率都設為 48 kHz。",
            "اضبط معدل عيّنات CABLE Input وCABLE Output على 48 كيلوهرتز في إعدادات صوت النظام.",
        ),
        Message::VmicGetVbCable => ("從官方網站下載 VB-Cable", "تنزيل VB-Cable من موقعه الرسمي"),
        Message::VmicInstalled => ("已安裝，重新偵測", "تم التثبيت، تحقّق مجددًا"),
        Message::NotNow => ("暫時不用", "ليس الآن"),
        Message::NativeDriver => ("AirRelay 驅動程式", "برنامج تشغيل AirRelay"),
        Message::NotInstalled => ("未安裝", "غير مثبّت"),
        Message::VirtualAudioEndpoints => ("虛擬音訊端點", "نقاط نهاية الصوت الافتراضية"),
        Message::VirtualAudioEndpointHint => ("建議統一設為 48 kHz", "يُوصى بمعدل 48 كيلوهرتز"),
        Message::VbCableMixHint => (
            "安裝 VB-Cable 後，即可在 OBS、TeamSpeak 或 Discord 選擇 AirRelay 混音。",
            "ثبّت VB-Cable لاختيار مزيج AirRelay في OBS أو TeamSpeak أو Discord.",
        ),
        Message::CurrentEndpoint => ("目前端點", "نقطة النهاية الحالية"),
        Message::VmicBackendChanged => (
            "已切換虛擬麥克風後端",
            "تم تغيير النظام الخلفي للميكروفون الافتراضي",
        ),
        Message::ReceivedShort => ("收", "استقبال"),
        Message::SentShort => ("傳", "إرسال"),
        Message::Settings => ("本機設定", "الإعدادات"),
        Message::SettingsDialog => ("本機常規設定", "إعدادات AirRelay"),
        Message::General => ("常規", "عام"),
        Message::Appearance => ("外觀", "المظهر"),
        Message::AudioVideo => ("影音", "الصوت والفيديو"),
        Message::Streaming => ("串流", "البث"),
        Message::Network => ("網路與連接埠", "الشبكة والمنافذ"),
        Message::GeneralTitle => ("常規設定", "الإعدادات العامة"),
        Message::GeneralSubtitle => (
            "界面語言、裝置身份、開機自啟與系統托盤行為",
            "اللغة وهوية الجهاز وبدء التشغيل وسلوك علبة النظام",
        ),
        Message::AppearanceTitle => ("外觀設定", "إعدادات المظهر"),
        Message::AppearanceSubtitle => (
            "界面主題、全局縮放比例與顯示字體",
            "السمة والمقياس وخط العرض",
        ),
        Message::AudioVideoTitle => ("影音設定", "إعدادات الصوت والفيديو"),
        Message::AudioVideoSubtitle => (
            "本機播放預緩沖、控制端降噪策略與視訊硬體解碼器",
            "مخزن التشغيل المؤقت وتقليل الضجيج وفك ترميز الفيديو",
        ),
        Message::StreamingTitle => ("串流設定", "إعدادات البث"),
        Message::StreamingSubtitle => (
            "區域網路音訊串流位元率、Hi-Res 無損與遠程控制權限",
            "معدل بت الصوت عبر الشبكة المحلية والصوت عالي الدقة والتحكم عن بُعد",
        ),
        Message::NetworkTitle => ("網路與連接埠", "الشبكة والمنافذ"),
        Message::NetworkSubtitle => (
            "自定義服務監聽連接埠與當前區域網路連接狀態",
            "منفذ الخدمة وحالة الاتصال بالشبكة المحلية",
        ),
        Message::CloseSettings => ("關閉設定", "إغلاق الإعدادات"),
        Message::SettingsAutosaved => (
            "所有設定會自動儲存在本機",
            "تُحفظ الإعدادات تلقائيًا على هذا الجهاز",
        ),
        Message::Done => ("完成", "تم"),
        Message::DeviceName => ("本機裝置名稱", "اسم الجهاز"),
        Message::NameRestartHint => ("修改后下次啟動生效", "تسري التغييرات بعد إعادة التشغيل"),
        Message::DefaultSystemName => ("預設使用系統名稱：", "اسم النظام: "),
        Message::NameSavedNotice => (
            "裝置名稱已儲存，重啟后將按新名稱在區域網路廣播",
            "حُفظ اسم الجهاز. أعد التشغيل للإعلان عن الاسم الجديد على الشبكة المحلية.",
        ),
        Message::NameResetNotice => (
            "已恢復預設系統名稱，重啟後生效",
            "استُعيد اسم الجهاز في النظام. أعد التشغيل لتطبيقه.",
        ),
        Message::LaunchAtStartup => ("開機自動啟動", "التشغيل عند بدء النظام"),
        Message::LaunchAtStartupHint => (
            "登入 Windows 時自動在后臺拉起 AirRelay",
            "شغّل AirRelay في الخلفية عند تسجيل الدخول إلى Windows.",
        ),
        Message::StartupEnabledNotice => ("已啟用開機自動啟動", "تم تفعيل التشغيل عند بدء النظام"),
        Message::StartupDisabledNotice => ("已停用開機自動啟動", "تم تعطيل التشغيل عند بدء النظام"),
        Message::CloseToTray => (
            "關閉窗口時隱藏到系統托盤",
            "التصغير إلى علبة النظام عند الإغلاق",
        ),
        Message::CloseToTrayHint => (
            "點擊關閉按鈕后在后臺保持串流，右鍵托盤圖標可徹底退出",
            "يستمر البث في الخلفية. انقر بزر الماوس الأيمن على أيقونة علبة النظام للخروج.",
        ),
        Message::Language => ("界面語言", "اللغة"),
        Message::LanguageHint => (
            "部分界面已支持，切換后立即生效",
            "يتغير العرض فورًا في الواجهات المدعومة",
        ),
        Message::SystemLanguage => ("跟隨系統", "حسب إعدادات النظام"),
        Message::Theme => ("界面主題", "السمة"),
        Message::UiScale => ("界面縮放比例", "مقياس الواجهة"),
        Message::Font => ("界面字體", "خط العرض"),
        Message::FontHint => (
            "僅展示本機已安裝的常用優化字體",
            "تُعرض خطوط مختارة مثبّتة على هذا الكمبيوتر",
        ),
        Message::SystemDefaultFont => ("系統預設 (Segoe UI)", "خط النظام الافتراضي (Segoe UI)"),
        Message::LoadingFonts => ("正在讀取已安裝字體...", "جارٍ تحميل الخطوط المثبّتة…"),
        Message::Switching => ("切換中", "جارٍ التغيير"),
        Message::Unavailable => ("不可用", "غير متاح"),
        Message::On => ("開啟", "مفعّل"),
        Message::Off => ("關閉", "متوقف"),
        Message::OutputBuffer => ("本機播放預緩沖延遲", "تأخير مخزن التشغيل المؤقت"),
        Message::ForceDenoise => ("控制端強制啟用本地降噪", "فرض تقليل الضجيج محليًا"),
        Message::ForceDenoiseHint => (
            "預設僅在串流被控端執行降噪，控制端只作遠程開關以降低負載；開啟后可在本機強制執行降噪",
            "يُعالَج الضجيج عادةً على الجهاز المرسل. فعّل الخيار لمعالجة الصوت محليًا أيضًا.",
        ),
        Message::ForceDenoiseOn => ("已啟用本機降噪", "تم تفعيل تقليل الضجيج المحلي"),
        Message::ForceDenoiseOff => (
            "已恢復預設：降噪僅在串流被控端執行",
            "أُعيد تقليل الضجيج إلى الجهاز المرسل",
        ),
        Message::SoftwareDecoder => (
            "僅 CPU 軟解（MediaFoundation SW）",
            "فك الترميز بالمعالج فقط (Media Foundation)",
        ),
        Message::AutoDecoder => (
            "自動選擇（優先 GPU 硬解）",
            "تلقائي (يفضّل فك الترميز بمعالج الرسومات)",
        ),
        Message::Ready => ("就緒", "جاهز"),
        Message::DecoderChangedPrefix => {
            ("已切換視訊解碼器：", "تم تغيير مفكك ترميز الفيديو إلى: ")
        }
        Message::VideoDecoder => (
            "視訊硬體解碼器 (1080p / 4K 加速)",
            "فك ترميز الفيديو (تسريع 1080p و4K)",
        ),
        Message::VideoDecoderHint => (
            "雙顯卡主機可指定核顯（QuickSync）或獨顯（NVDEC/AMF）承擔 H.264 硬解，切換即時生效",
            "اختر معالج الرسومات المدمج (QuickSync) أو المنفصل (NVDEC/AMF) لفك ترميز H.264. يسري التغيير فورًا.",
        ),
        Message::Standard => ("標準", "قياسي"),
        Message::Economy => ("省流", "اقتصادي"),
        Message::HighQuality => ("高清", "جودة عالية"),
        Message::Maximum => ("極致", "الحد الأقصى"),
        Message::Bitrate => (
            "區域網路串流位元率品質 (Opus)",
            "جودة البث عبر الشبكة المحلية (Opus)",
        ),
        Message::BitrateControl => ("區域網路串流位元率品質", "جودة البث عبر الشبكة المحلية"),
        Message::LosslessPcm => ("無損 PCM · 1.54 Mbps", "PCM بلا فقد · 1.54 ميغابت/ث"),
        Message::Lossless => ("無損", "بلا فقد"),
        Message::BitrateLosslessNotice => (
            "已即時切換為無損 PCM（48 kHz 16-bit，不斷流）",
            "تم التبديل إلى PCM بلا فقد (48 كيلوهرتز، 16 بت) دون انقطاع البث",
        ),
        Message::BitrateChangedPrefix => (
            "已即時切換串流位元率為 Opus ",
            "تم تغيير معدل البت إلى Opus ‏ ",
        ),
        Message::BitrateChangedSuffix => (" kbps（不斷流）", " كيلوبت/ث دون انقطاع"),
        Message::HiResTitle => ("Hi-Res 24-bit 無損母帶", "صوت عالي الدقة بلا فقد · 24 بت"),
        Message::HiResHint => (
            "48 kHz · 24-bit 立體聲直傳（2.5 ms 超短影格，建議千兆有線或 5 GHz Wi-Fi）",
            "ستيريو 48 كيلوهرتز و24 بت (إطارات بطول 2.5 مللي ثانية، ويُفضّل اتصال Ethernet جيجابت أو Wi-Fi بتردد 5 غيغاهرتز)",
        ),
        Message::HiResEnable => (
            "啟用 Hi-Res 24-bit 無損",
            "تفعيل الصوت عالي الدقة بلا فقد بدقة 24 بت",
        ),
        Message::HiResOnNotice => (
            "已即時切換為 Hi-Res 24-bit 無損 PCM（48 kHz / 2.30 Mbps，不斷流）",
            "تم التبديل إلى PCM عالي الدقة بلا فقد (24 بت، 48 كيلوهرتز، 2.30 ميغابت/ث) دون انقطاع",
        ),
        Message::HiResOffNotice => (
            "已切回標準無損 PCM（48 kHz 16-bit / 1.54 Mbps）",
            "تم التبديل إلى PCM قياسي بلا فقد (48 كيلوهرتز، 16 بت، 1.54 ميغابت/ث)",
        ),
        Message::RemoteControl => (
            "允許已配對裝置遠程控制",
            "السماح للأجهزة المقترنة بالتحكم في هذا الكمبيوتر",
        ),
        Message::RemoteControlHint => (
            "允許遠端一鍵將本機切換為臨時喇叭或拉取本機音源",
            "اسمح للأجهزة المقترنة باستخدام هذا الكمبيوتر كمكبّر صوت مؤقت أو بطلب مصدر الصوت الخاص به.",
        ),
        Message::NoLanIp => ("未檢測到區域網路 IP", "لم يُعثر على عنوان IP للشبكة المحلية"),
        Message::ServicePort => ("服務監聽連接埠 (TCP / UDP)", "منفذ الخدمة (TCP / UDP)"),
        Message::ServicePortHint => (
            "預設 8899 · 范圍 1024-65535",
            "الافتراضي 8899 · النطاق 1024–65535",
        ),
        Message::PortResetNotice => (
            "已恢復預設連接埠 8899，重啟後生效",
            "استُعيد المنفذ الافتراضي 8899. أعد التشغيل لتطبيقه.",
        ),
        Message::ApplyPort => ("應用連接埠", "تطبيق المنفذ"),
        Message::PortSavedPrefix => ("已儲存監聽連接埠 ", "المنفذ "),
        Message::PortSavedSuffix => ("，重啟應用後生效", " محفوظ. أعد التشغيل لتطبيقه."),
        Message::InvalidPort => (
            "連接埠號無效，請輸入 1024 到 65535 之間的數字",
            "أدخل رقم منفذ بين 1024 و65535",
        ),
        Message::EncryptedTransport => (
            "區域網路加密傳輸 (QUIC TLS 1.3)",
            "نقل مشفّر عبر الشبكة المحلية (QUIC TLS 1.3)",
        ),
        Message::EncryptionOnNotice => (
            "已開啟區域網路加密傳輸（對外串流使用 QUIC TLS 1.3）",
            "تم تفعيل البث المشفّر على الشبكة المحلية (QUIC TLS 1.3)",
        ),
        Message::EncryptionOffNotice => (
            "已切換為區域網路免加密直接連線（低延遲 UDP，秒連）",
            "تم التبديل إلى النقل المباشر عبر الشبكة المحلية (UDP بزمن انتقال منخفض)",
        ),
        Message::EncryptionHint => (
            "預設關閉以使用免加密低延遲區域網路 UDP 直接連線；開啟后本機對外串流走 QUIC TLS 1.3 加密。接收端同時相容加密與直接連線。",
            "يكون التشفير متوقفًا افتراضيًا لتقليل زمن انتقال UDP على الشبكة المحلية. عند تفعيله يستخدم البث الصادر QUIC TLS 1.3. يدعم الاستقبال الوضعين.",
        ),
        Message::NetworkStatus => ("當前本機網路狀態", "حالة الشبكة الحالية"),
        Message::ConnectionType => ("本機連接方式", "نوع الاتصال"),
        Message::LanAddress => ("當前區域網路地址", "عنوان الشبكة المحلية"),
        Message::DeviceId => ("本機裝置 ID", "معرّف الجهاز"),
        Message::ThemeDark => ("深邃暗黑", "أسود سبجي"),
        Message::ThemeMidnight => ("午夜深藍", "رمادي ليلي"),
        Message::ThemeLight => ("純凈淺色", "استوديو فاتح"),
        Message::AddConnectDevices => ("添加與連接裝置", "إضافة الأجهزة وتوصيلها"),
        Message::Scanning => ("掃描中", "جارٍ البحث"),
        Message::DiscoverScanManual => ("發現 / 掃碼 / 手動", "اكتشاف / مسح / إدخال يدوي"),
        Message::UnpinWindow => ("取消窗口置頂", "إلغاء تثبيت النافذة"),
        Message::PinWindow => ("置頂窗口", "تثبيت النافذة"),
        Message::WindowPin => ("窗口置頂", "في المقدمة دائمًا"),
        Message::Pinned => ("已置頂", "مثبّتة"),
        Message::Unpinned => ("未置頂", "غير مثبّتة"),
        Message::HideParameters => ("收起參數", "إخفاء عناصر التحكم"),
        Message::Parameters => ("參數", "عناصر التحكم"),
        Message::OpenSettings => ("打開本機設定", "فتح الإعدادات"),
        Message::SettingsOpen => ("已打開", "مفتوحة"),
        Message::AppearanceAudio => ("外觀與音訊", "المظهر والصوت"),
        Message::MinimizeWindow => ("最小化窗口", "تصغير النافذة"),
        Message::RestoreWindow => ("還原窗口", "استعادة النافذة"),
        Message::MaximizeWindow => ("最大化窗口", "تكبير النافذة"),
        Message::CloseWindow => ("關閉窗口", "إغلاق النافذة"),
        Message::MixBus => ("混音", "المزيج"),
        Message::EndToEndLatency => ("延遲", "زمن الانتقال"),
        Message::LiveBitrateColon => ("位元率", "معدل البت"),
        Message::PacketLossColon => ("丟包", "الفقد"),
        Message::Diagnostics => ("診斷", "التشخيص"),
        Message::DiagnosticsDialog => ("即時網路與音訊診斷", "التشخيص المباشر للشبكة والصوت"),
        Message::DiagnosticsTitle => ("即時網路與音訊診斷", "التشخيص المباشر للشبكة والصوت"),
        Message::CloseDiagnostics => ("關閉診斷面板", "إغلاق التشخيص"),
        Message::NetworkTransport => ("網路與傳輸", "الشبكة والنقل"),
        Message::LinkStatus => ("鏈路狀態", "حالة الاتصال"),
        Message::LocalAddressPaired => ("本機地址 / 已配對", "العنوان المحلي / الأجهزة المقترنة"),
        Message::NotAvailable => ("未獲取", "غير متاح"),
        Message::OneWayLatency => ("網路單程延遲", "زمن انتقال الشبكة في اتجاه واحد"),
        Message::LiveBitrate => ("即時位元率", "معدل البت الحالي"),
        Message::PacketLossBuffer => ("丟包率 / 抖動緩沖", "فقد الحزم / مخزن التذبذب المؤقت"),
        Message::PacketCounters => ("發 / 收 / 丟包計數", "المرسلة / المستلمة / المستبعَدة"),
        Message::AudioEngineBuffers => ("音訊引擎與緩沖", "محرّك الصوت والمخازن المؤقتة"),
        Message::MasterOutputDevice => ("主總線輸出裝置", "جهاز الإخراج الرئيسي"),
        Message::CaptureCounters => (
            "擷取 影格/斷流/丟影格",
            "إطارات الالتقاط / الفجوات / الإطارات المستبعَدة",
        ),
        Message::MixerOutputFrames => ("混音輸出影格", "إطارات خرج المزيج"),
        Message::RemoteMixCounters => (
            "遠端混音 水位/欠載/裁剪",
            "امتلاء مخزن المزيج البعيد / النقص / الاقتطاع",
        ),
        Message::PlaybackCounters => (
            "播放 水位/重載/溢出",
            "امتلاء مخزن التشغيل / إعادة التخزين / التجاوز",
        ),
        Message::PlaybackUnderrun => ("播放欠載取樣", "العيّنات المفقودة عند نفاد مخزن التشغيل"),
        Message::QualityLatency => ("質量與延遲校對", "الجودة وزمن الانتقال"),
        Message::ClippedSamples => ("削波取樣 (發/收)", "العيّنات المقصوصة (إرسال / استقبال)"),
        Message::DecodeCounters => (
            "解碼異常 / PLC / 亂序",
            "أخطاء فك الترميز / التعويض عن الفقد / الحزم خارج الترتيب",
        ),
        Message::AcousticLatency => ("聲學實測總延遲", "زمن الانتقال الصوتي المقاس"),
        Message::VideoDiagnostics => ("視訊管線診斷", "مسار معالجة الفيديو"),
        Message::DecoderSource => ("解碼后端 / 視訊源", "مفكك الترميز / مصدر الفيديو"),
        Message::ChunksDecode => ("收片 / 重組→解碼", "الأجزاء / التجميع ثم فك الترميز"),
        Message::VideoDropCounters => (
            "丟影格 / 隊列 / 錯 / 耗時",
            "المستبعَدة / المصطفّة / الأخطاء / الزمن",
        ),
        Message::Calibrating => ("校對中...", "جارٍ القياس…"),
        Message::CalibrateLatency => ("延遲校對", "قياس زمن الانتقال"),
        Message::StopTestTone => ("停止測試音", "إيقاف نغمة الاختبار"),
        Message::TestTone => ("440Hz 測試音", "نغمة اختبار بتردد 440 هرتز"),
        Message::Reset => ("重置", "إعادة الضبط"),
        Message::ExportDiagnostics => ("導出診斷報告", "تصدير التقرير"),
        Message::RemoteOnly => ("僅遠端串流", "البث البعيد فقط"),
        Message::IdleReady => ("空閑就緒", "خامل"),
        Message::Connecting => ("正在連接", "جارٍ الاتصال"),
        Message::UnpairedBlocked => ("未配對已攔截", "تم حظر جهاز غير مقترن"),
        Message::Uncalibrated => ("未校對", "لم يُقَس بعد"),
        Message::CalibrationRunning => ("正在發出脈衝並監聽…", "جارٍ إرسال نبضة والاستماع…"),
        Message::Uninitialized => ("未初始化", "لم تتم التهيئة"),
        Message::ConnectedOpus => (
            "已連接 · Opus 48kHz / 5ms",
            "متصل · Opus ‏48 كيلوهرتز / 5 مللي ثانية",
        ),
        Message::ConnectedPcm16 => (
            "已連接 · PCM 48kHz / 5ms",
            "متصل · PCM ‏48 كيلوهرتز / 5 مللي ثانية",
        ),
        Message::ConnectedPcm24 => (
            "已連接 · Hi-Res PCM 24-bit / 2.5ms",
            "متصل · PCM عالي الدقة 24 بت / 2.5 مللي ثانية",
        ),
        Message::ReconnectingPrefix => ("自動重新連線中（第 ", "جارٍ إعادة الاتصال (المحاولة "),
        Message::ReconnectingSuffix => (" 次）", ")"),
        Message::DeviceCountSuffix => (" 臺", " جهاز"),
        Message::ConfidencePrefix => (" (置信 ", " (درجة الثقة "),
        Message::Standby => ("待機", "في وضع الاستعداد"),
        Message::ChunksPerSecond => (" 片/s", " جزء/ث"),
        Message::ExportedPrefix => ("已導出：", "تم التصدير: "),
        Message::ExportFailedPrefix => ("導出失敗：", "فشل التصدير: "),
        Message::SidebarTabs => ("左側裝置與音源切換", "التبديل بين الأجهزة ومصادر التطبيقات"),
        Message::Devices => ("裝置", "الأجهزة"),
        Message::AppSources => ("應用音源", "مصادر التطبيقات"),
        Message::NoPairedDevices => ("暫無已配對裝置", "لا توجد أجهزة مقترنة"),
        Message::NoPairedDevicesHint => (
            "掃描同區域網路裝置并完成配對后將顯示在此處",
            "ابحث عن أجهزة على الشبكة المحلية نفسها وأقرنها لتظهر هنا.",
        ),
        Message::AddDevice => ("+ 添加裝置", "+ إضافة جهاز"),
        Message::CollapseSidebar => ("收起側欄", "طي الشريط الجانبي"),
        Message::Offline => ("離線", "غير متصل"),
        Message::AddedToMix => ("已加入混音", "أُضيف إلى المازج"),
        Message::OnlineAddToMix => ("在線 · 點擊加入混音臺", "متصل · انقر للإضافة إلى المازج"),
        Message::ExpandSidebar => ("展開左側裝置欄", "توسيع شريط الأجهزة"),
        Message::RefreshMediaApps => ("刷新運行中的媒體軟體", "تحديث تطبيقات الوسائط قيد التشغيل"),
        Message::NoMediaApps => (
            "未檢測到已打開的音樂或媒體軟體",
            "لم يُعثر على تطبيقات موسيقى أو وسائط مفتوحة",
        ),
        Message::Playing => ("播放中", "قيد التشغيل"),
        Message::Captured => ("已擷取", "قيد الالتقاط"),
        Message::OfflineReconnecting => {
            ("離線 · 等待重新連線", "غير متصل · في انتظار إعادة الاتصال")
        }
        Message::OnlineStandby => ("在線 · 待機", "متصل · في وضع الاستعداد"),
        Message::InputTrack => ("輸入軌", "مسار الإدخال"),
        Message::OutputTrack => ("輸出軌", "مسار الإخراج"),
        Message::ReadyToStream => ("待串流", "جاهز للبث"),
        Message::StreamingLive => ("串流中", "البث جارٍ"),
        Message::RouteEnabled => ("已啟用", "مفعّل"),
        Message::RouteDisabled => ("未啟用", "معطّل"),
        Message::VideoPreviewing => ("畫面 · 預覽中", "الفيديو · المعاينة جارية"),
        Message::SetAsVideo => ("設為畫面", "استخدام للفيديو"),
        Message::VideoTrack => ("畫面", "الفيديو"),
        Message::SelectedAppsPrefix => ("已選 ", "تم تحديد "),
        Message::SelectedAppsSuffix => (" 款應用", " تطبيق"),
        Message::DetectedAppsPrefix => ("檢測到 ", "عُثر على "),
        Message::DetectedAppsSuffix => (" 款可擷取應用", " تطبيق يمكن التقاط صوته"),
        Message::CancelCapturePrefix => ("取消擷取 ", "إيقاف التقاط "),
        Message::AddCapturePrefix => ("添加擷取 ", "التقاط "),
        Message::OnlineActivePrefix => ("在線 · ", "متصل · "),
        Message::OnlineActiveSuffix => (" 路流活躍", " بث نشط"),
        Message::Charging => ("充電 ", "جارٍ الشحن "),
        Message::Battery => ("電量 ", "البطارية "),
        Message::ManualDirectConnect => ("手動地址直接連線", "الاتصال بالعنوان"),
        Message::Connect => ("連接", "اتصال"),
        Message::ScanningLan => ("正在掃描區域網路...", "جارٍ البحث في الشبكة المحلية…"),
        Message::AutoDiscoverLan => ("自動發現區域網路裝置", "اكتشاف أجهزة الشبكة المحلية"),
        Message::RescanLan => ("重新掃描區域網路裝置", "إعادة البحث في الشبكة المحلية"),
        Message::AllFoundAdded => ("區域網路內發現的裝置均已添加", "أُضيفت جميع الأجهزة المكتشفة"),
        Message::SearchingLan => (
            "正在同網段搜尋 AirRelay 裝置...",
            "جارٍ البحث عن أجهزة AirRelay على هذه الشبكة…",
        ),
        Message::NoNewLanDevice => (
            "暫未發現新的同網段 AirRelay 裝置",
            "لم يُعثر على أجهزة AirRelay جديدة",
        ),
        Message::LanDiscoveryHint => (
            "請確認裝置處于同一區域網路，組播受限時可直接在下方輸入 IP 連接。",
            "تحقق من اتصال الأجهزة بالشبكة المحلية نفسها. إذا تعذّر الاكتشاف، أدخل عنوان IP أدناه.",
        ),
        Message::ProtocolIncompatible => ("協議不相容", "البروتوكول غير متوافق"),
        Message::Added => ("已添加", "أُضيف"),
        Message::NotAdded => ("未加入", "غير مضاف"),
        Message::Add => ("+ 添加", "+ إضافة"),
        Message::FirstPair => ("首次配對", "الإقران أولًا"),
        Message::ScanQrToAdd => ("掃碼添加", "الإضافة برمز QR"),
        Message::NoSetup => ("免配置", "دون إعداد"),
        Message::WaitingLanIp => ("等待區域網路 IP", "في انتظار عنوان IP للشبكة المحلية"),
        Message::WaitingLanConnection => ("等待區域網路連接", "في انتظار اتصال الشبكة المحلية"),
        Message::ChooseMixSource => ("選擇要加入混音的來源", "اختر مصدرًا لإضافته إلى المازج"),
        Message::AudioMixer => ("混音臺", "المازج"),
        Message::MixerSourceTabs => ("混音臺來源分類", "فئات مصادر المازج"),
        Message::DeviceAudio => ("裝置音訊", "صوت الجهاز"),
        Message::AppMusic => ("軟體音樂", "صوت التطبيقات"),
        Message::SoloMode => ("獨奏模式", "وضع العزل"),
        Message::AddSourceTrack => ("添加音軌", "إضافة مسار"),
        Message::CloseVideo => ("關閉畫面", "إغلاق الفيديو"),
        Message::InspectVideo => ("檢查畫面", "فحص الفيديو"),
        Message::FloatingVideoInspection => ("懸浮視訊畫面檢查", "معاينة فيديو عائمة"),
        Message::PreviewRelease => (
            "預覽中（點擊關閉釋放繪製）",
            "المعاينة جارية (أغلقها لإيقاف العرض)",
        ),
        Message::VirtualCameraForwarding => (
            "虛擬攝影機后臺轉發中（零 UI 繪製）",
            "يُرسل الفيديو إلى الكاميرا الافتراضية في الخلفية",
        ),
        Message::VideoHidden => ("未顯示（零繪製開銷）", "مخفي (العرض متوقف)"),
        Message::NoDeviceTracks => ("暫無裝置音軌", "لا توجد مسارات صوت أجهزة"),
        Message::NoDeviceTracksHint => (
            "在左側裝置欄點擊「+ 輸入軌」即可將裝置輸入添加到混音臺",
            "اختر «+ إدخال» في شريط الأجهزة لإضافة مسار إدخال جهاز.",
        ),
        Message::NoAppTracks => ("暫無軟體音樂音源", "لا توجد مصادر صوت تطبيقات"),
        Message::NoAppTracksHint => (
            "在左側「擷取應用音源」點擊「添加音源」勾選音樂或媒體軟體",
            "اختر تطبيقًا من قائمة المصادر لالتقاط صوته.",
        ),
        Message::MixerOutput => ("混音輸出", "الإخراج"),
        Message::ClearInput => ("清空輸入", "مسح الإدخال"),
        Message::ClosePopover => ("關閉彈層", "إغلاق اللوحة المنبثقة"),
        Message::InvalidManualAddress => (
            "請輸入有效的 IP:連接埠（例如 192.168.1.105:8899）",
            "أدخل عنوان IP ومنفذًا صالحين (مثل 192.168.1.105:8899).",
        ),
        Message::DiagnosticsResetNotice => ("已重置診斷統計計數", "أُعيد ضبط عدّادات التشخيص"),
        Message::PictureInPicture => ("畫中畫", "صورة داخل صورة"),
        Message::NotEnabled => ("未啟用", "معطّل"),
        Message::TrackVolume => ("音軌音量", "مستوى صوت المسار"),
        Message::AppVolume => ("軟體音量", "مستوى صوت التطبيق"),
        Message::MasterVolume => ("總輸出音量", "مستوى الصوت الرئيسي"),
        Message::VideoPaused => ("已暫停", "متوقف مؤقتًا"),
        Message::WaitingVideo => ("等待畫面", "في انتظار الفيديو"),
        Message::AeAfLocked => ("AE/AF 鎖定", "تم قفل التعريض والتركيز (AE/AF)"),
        Message::Rotate90 => ("旋轉 90°", "تدوير 90°"),
        Message::FlipHorizontal => ("水平鏡像", "عكس أفقي"),
        Message::FlipVertical => ("垂直翻轉", "عكس عمودي"),
        Message::GridLines => ("參考線", "شبكة إرشادية"),
        Message::ResetVideo => ("重置畫面", "إعادة ضبط الفيديو"),
        Message::Brightness => ("畫面亮度", "السطوع"),
        Message::Contrast => ("對比度", "التباين"),
        Message::DigitalZoom => ("數碼裁切縮放", "تكبير رقمي بالقص"),
        Message::WaitingMobileVideo => (
            "正在等待行動裝置的視訊串流…",
            "في انتظار بث الفيديو من الجهاز المحمول…",
        ),
        Message::VideoStreamPaused => ("視訊流輸出已暫停", "بث الفيديو متوقف مؤقتًا"),
        Message::PipPositionHint => (
            "切換畫中畫停靠位置（居中 / 四角 / 兩側）",
            "تغيير موضع صورة داخل صورة",
        ),
        Message::PipPosition => ("畫中畫停靠位置", "موضع صورة داخل صورة"),
        Message::CloseTemporaryPreview => (
            "關閉臨時畫面預覽（虛擬攝影機保持后臺轉發）",
            "إغلاق المعاينة (تبقى الكاميرا الافتراضية قيد التشغيل في الخلفية)",
        ),
        Message::HideVideoControls => ("收起調節", "إخفاء عناصر التحكم"),
        Message::VideoControls => ("畫面調節", "عناصر التحكم في الفيديو"),
        Message::VirtualMicrophone => ("虛擬麥克風", "الميكروفون الافتراضي"),
        Message::LocalHeadphones => ("本機耳機", "سماعات الرأس المحلية"),
        Message::LocalSpeakers => ("本機揚聲器", "مكبّرات الصوت المحلية"),
        Message::OutputRoutes => ("輸出路徑", "مسارات الإخراج"),
        Message::PauseAllOutputs => ("一鍵暫停全部輸出", "إيقاف جميع المخارج مؤقتًا"),
        Message::RestoreOutputs => ("一鍵恢復上次輸出", "استعادة المخارج"),
        Message::PauseAllOutputRoutes => ("暫停全部輸出路徑", "إيقاف جميع مسارات الإخراج مؤقتًا"),
        Message::RestoreOutputRoutes => ("恢復上次輸出路徑", "استعادة مسارات الإخراج"),
        Message::AllOutputsPaused => ("已全部暫停", "جميع المخارج متوقفة مؤقتًا"),
        Message::RefreshOutputs => ("刷新可用輸出裝置", "تحديث المخارج المتاحة"),
        Message::RefreshAudioOutputs => ("刷新音訊輸出裝置", "تحديث مخارج الصوت"),
        Message::SelectedOutputRoutes => ("已選擇的輸出路徑", "مسارات الإخراج المحدّدة"),
        Message::Selected => ("已選擇", "محدّد"),
        Message::LocalSpeakersHeadphones => {
            ("本機揚聲器／耳機", "مكبّرات الصوت وسماعات الرأس المحلية")
        }
        Message::PairedDeviceStreams => ("已配對裝置串流", "تدفقات الأجهزة المقترنة"),
        Message::NoActiveOutputRoutes => (
            "暫無已啟用的輸出路徑，可切換到右側分類一鍵啟用",
            "لا يوجد مسار إخراج نشط. اختر فئة من اللوحة لتفعيل مسار.",
        ),
        Message::NoOutputDevices => (
            "暫未檢測到該分類下的可用輸出裝置",
            "لا يوجد جهاز إخراج متاح في هذه الفئة",
        ),
        Message::QuickEnableHint => (
            "未啟用 · 點擊快捷啟用（右鍵更多）",
            "معطّل · انقر للتفعيل (زر الماوس الأيمن للمزيد)",
        ),
        Message::QuickStreamHint => (
            "未串流 · 點擊快捷串流（右鍵更多）",
            "البث متوقف · انقر للبدء (زر الماوس الأيمن للمزيد)",
        ),
        Message::VirtualMicOutput => ("虛擬麥克風輸出", "إخراج الميكروفون الافتراضي"),
        Message::LocalSpeakerOutput => (
            "本機揚聲器／耳機輸出",
            "إخراج مكبّرات الصوت أو سماعات الرأس المحلية",
        ),
        Message::Muted => ("已靜音", "مكتوم"),
        Message::LocalMixRouteAction => ("切換輸出到本地混音", "تبديل الإخراج إلى المزيج المحلي"),
        Message::LocalMixRoute => ("本地混音路由", "مسار المزيج المحلي"),
        Message::Enabled => ("已開啟", "مفعّل"),
        Message::Disabled => ("已關閉", "معطّل"),
        Message::RemoteDeviceRouteAction => ("切換遠端裝置輸出", "تبديل الإخراج إلى الجهاز البعيد"),
        Message::RemoteDeviceRoute => ("遠端裝置路由", "مسار الجهاز البعيد"),
        Message::UnmuteTrack => ("取消此音軌靜音", "إلغاء كتم هذا المسار"),
        Message::MuteTrack => ("靜音此音軌", "كتم هذا المسار"),
        Message::Unmute => ("取消靜音", "إلغاء الكتم"),
        Message::MuteTrackShort => ("靜音音軌", "كتم المسار"),
        Message::SoloTrack => ("獨奏此音軌", "عزل هذا المسار"),
        Message::TrackSolo => ("音軌獨奏", "عزل المسار"),
        Message::Soloing => ("獨奏中", "معزول"),
        Message::Monitor => ("監", "مراقبة"),
        Message::MonitorTrack => ("本機監聽此音軌", "مراقبة هذا المسار محليًا"),
        Message::LocalMonitor => ("本機監聽", "المراقبة المحلية"),
        Message::Monitoring => ("監聽中", "قيد المراقبة"),
        Message::Mute => ("靜音", "كتم"),
        Message::MuteApp => ("靜音此軟體", "كتم هذا التطبيق"),
        Message::MasterOutput => ("總輸出", "الإخراج الرئيسي"),
        Message::LocalMasterSwitch => ("本地輸出總控開關", "الإخراج الرئيسي المحلي"),
        Message::LocalMaster => ("總輸出 · 本地總控", "الإخراج الرئيسي · محلي"),
        Message::RemoteMasterSwitch => ("遠端串流總控開關", "الإخراج الرئيسي للبث البعيد"),
        Message::RemoteMaster => ("總輸出 · 遠端總控", "الإخراج الرئيسي · بعيد"),
        Message::Allowed => ("放行", "مفعّل"),
        Message::OutputRoutePrefix => ("輸出路徑：", "مسار الإخراج: "),
        Message::ForcedDenoiseTitle => ("強制本機降噪", "فرض تقليل الضجيج محليًا"),
        Message::LocalExecuted => ("本機執行", "يُنفّذ محليًا"),
        Message::ForcedDenoiseHint => (
            "已在設定中開啟控制端強制降噪，本機將對本軌執行即時降噪",
            "تقليل الضجيج المحلي الإلزامي مفعّل لهذا المسار في الإعدادات.",
        ),
        Message::TrackDenoiseHint => (
            "本機僅作遠程遙控開關，降噪由串流被控端執行（可在設定中強制本機開啟）",
            "يُعالَج الضجيج على الجهاز المرسل ويتحكم فيه هذا الكمبيوتر عن بُعد.",
        ),
        Message::DenoiseLevel => ("語音降噪等級", "مستوى تقليل الضجيج"),
        Message::ChannelMapping => ("聲道映射", "توزيع القنوات"),
        Message::PhoneLens => ("手機鏡頭源", "عدسة الهاتف"),
        Message::OutputResolution => ("輸出解析度", "دقة الإخراج"),
        Message::TargetFrameRate => ("目標影格率", "معدل الإطارات المستهدف"),
        Message::CodecFormat => ("硬體解碼與編碼格式", "برنامج ترميز يعمل بالأجهزة"),
        Message::LiveLinkLatency => ("即時鏈路與延遲", "الاتصال المباشر وزمن الانتقال"),
        Message::WaitingLatencyWave => (
            "等待音訊流建立后顯示延遲波形...",
            "يظهر سجل زمن الانتقال بعد بدء البث الصوتي…",
        ),
        Message::AverageLatency => ("平均延遲", "متوسط زمن الانتقال"),
        Message::MaxLatency => ("最大延遲", "أقصى زمن انتقال"),
        Message::JitterBuffer => ("抖動緩沖", "مخزن التذبذب المؤقت"),
        Message::PlaybackBuffer => ("播放緩沖", "مخزن التشغيل المؤقت"),
        Message::LossConcealment => ("丟包 / 補影格", "الفقد / التعويض"),
        Message::PingIdleHint => (
            "發送 20ms 聲學脈沖并由本機麥克風測回聲總延遲",
            "أرسل نبضة صوتية بطول 20 مللي ثانية وقِس عودتها بميكروفون هذا الكمبيوتر.",
        ),
        Message::PingRunningHint => (
            "正在發射脈沖并監聽遠端揚聲器回聲...",
            "جارٍ إرسال نبضة والاستماع لصدى مكبّر الصوت البعيد…",
        ),
        Message::SwitchRemoteDevice => ("切換到遠端裝置", "التبديل إلى جهاز بعيد"),
        Message::RemoteExecuted => ("被控端執行", "يُنفّذ على الجهاز البعيد"),
        Message::NoRemoteDevice => ("暫無可控制的遠端裝置", "لا يوجد جهاز بعيد متاح"),
        Message::NoRemoteDeviceHint => (
            "請先在左側添加并配對裝置，點擊裝置卡片即可切換其輸入 / 臨時喇叭狀態。",
            "أضف جهازًا إلى شريط الأجهزة وأقرنه، ثم اختره للتحكم في الإدخال أو التشغيل.",
        ),
        Message::RemoteDevice => ("遠端裝置", "الجهاز البعيد"),
        Message::Sync => ("同步", "مزامنة"),
        Message::RemoteControlDenied => (
            "對方已關閉「允許已配對裝置遠程控制」，目前僅可查看狀態。",
            "عطّل الطرف الآخر التحكم عن بُعد. يمكنك الاطلاع على حالته فقط.",
        ),
        Message::RemoteRoutingHint => (
            "輸入軌請在左側裝置欄或混音臺管理；輸出軌請在「輸出路徑」統一控制。",
            "أدر مسارات الإدخال من شريط الأجهزة أو المازج، ومسارات الإخراج من لوحة «مسارات الإخراج».",
        ),
        Message::AutoDefaultSpeaker => {
            ("自動使用預設揚聲器", "استخدام مكبّر الصوت الافتراضي تلقائيًا")
        }
        Message::WaitingRemoteDevices => {
            ("等待遠端裝置清單同步…", "في انتظار مزامنة قائمة الأجهزة…")
        }
        Message::DisableRemotePlayback => ("關閉遠端播放", "تعطيل التشغيل البعيد"),
        Message::VirtualMicTag => (" [虛擬麥]", " [ميكروفون افتراضي]"),
        Message::DefaultTag => (" [預設]", " [افتراضي]"),
        Message::RemotePlaybackTarget => ("遠端播放目標", "وجهة التشغيل البعيدة"),
        Message::RemoteOutputDevice => ("對端輸出裝置", "جهاز الإخراج البعيد"),
        Message::RemotePlaybackMute => ("遠端播放靜音", "كتم التشغيل البعيد"),
        Message::DefaultMicRefresh => (
            "預設麥克風（點擊右上角「同步」刷新）",
            "الميكروفون الافتراضي للجهاز (استخدم «مزامنة» للتحديث)",
        ),
        Message::FollowDefaultMic => ("跟隨裝置預設麥克風", "استخدام ميكروفون الجهاز الافتراضي"),
        Message::MobileMic => ("移動裝置麥克風", "ميكروفون الجهاز المحمول"),
        Message::MicInputDevice => ("麥克風輸入裝置", "جهاز إدخال الميكروفون"),
        Message::RemoteStreamQuality => ("遠端串流位元率品質", "جودة البث البعيد"),
        Message::RemoteBitrateControl => ("遙控遠端串流位元率", "ضبط معدل بت البث البعيد"),
        Message::HiResRemote => (
            "Hi-Res 24-bit 無損母帶 (2.30 Mbps)",
            "صوت عالي الدقة بلا فقد، 24 بت (2.30 ميغابت/ث)",
        ),
        Message::ToggleRemoteHiRes => (
            "切換遠端 Hi-Res 24-bit 無損",
            "تبديل البث البعيد عالي الدقة بلا فقد، 24 بت",
        ),
        Message::RemoteDenoise => ("遠端語音降噪", "تقليل الضجيج عن بُعد"),
        Message::RemoteDenoiseGroup => ("遠端語音降噪等級", "مستوى تقليل الضجيج عن بُعد"),
        Message::RemoteDenoiseHint => (
            "降噪計算保留在串流被控端，本機僅作遠程遙控以降低負載",
            "يُعالَج الضجيج على الجهاز المرسل ويتحكم فيه هذا الكمبيوتر عن بُعد.",
        ),
        Message::RemoteCaptureSources => ("遠端擷取音源", "مصادر الالتقاط البعيدة"),
        Message::NoRemoteApps => (
            "未檢測到對方正在運行的白名單媒體軟體，或尚未同步狀態。",
            "لم يُعثر على تطبيقات وسائط مدعومة على الجهاز الآخر، أو لم تتم مزامنة حالته بعد.",
        ),
        Message::Capturing => ("擷取中", "جارٍ الالتقاط"),
        Message::ClickToCapture => ("點擊拉取", "انقر للالتقاط"),
        Message::RemoteMixHint => (
            "聲音已匯入本機混音臺，請在本機混音臺調節音量與靜音。",
            "يُرسل الصوت إلى المازج المحلي. اضبط مستواه والكتم هناك.",
        ),
        Message::VirtualDriverStatus => ("PC 虛擬驅動輸出狀態", "حالة أجهزة الكمبيوتر الافتراضية"),
        Message::VideoDriverWaiting => (
            "本地預覽已就緒 · 等待虛擬攝影機驅動",
            "المعاينة المحلية جاهزة · في انتظار برنامج تشغيل الكاميرا الافتراضية",
        ),
        Message::VideoOutputPaused => {
            ("已停用 · 預覽輸出暫停", "معطّل · إخراج المعاينة متوقف مؤقتًا")
        }
        Message::MasterBusOutput => ("混音總線總輸出", "الإخراج الرئيسي للمازج"),
        Message::MasterBusMuted => (
            "已禁用 · 本機總輸出靜音",
            "معطّل · الإخراج الرئيسي المحلي مكتوم",
        ),
        Message::NoVirtualAudioDevice => (
            "未檢測到虛擬音訊裝置（可安裝 VB-Cable）",
            "لم يُعثر على جهاز صوت افتراضي. يمكنك تثبيت VB-Cable.",
        ),
        Message::VirtualMicDisabled => ("未啟用虛擬麥克風", "الميكروفون الافتراضي معطّل"),
        Message::ClearVirtualMic => ("清空虛擬麥克風輸出", "مسح مخارج الميكروفون الافتراضي"),
        Message::LocalSpeakersDisabled => (
            "未啟用本機揚聲器 / 耳機",
            "مكبّرات الصوت وسماعات الرأس المحلية معطّلة",
        ),
        Message::ClearLocalSpeakers => (
            "清空本機揚聲器 / 耳機輸出",
            "مسح مخارج مكبّرات الصوت وسماعات الرأس المحلية",
        ),
        Message::NoRemoteStream => ("未串流至已配對裝置", "لا يوجد بث إلى الأجهزة المقترنة"),
        Message::StopAllRemoteStreams => ("停止全部遠端裝置串流", "إيقاف جميع التدفقات البعيدة"),
        Message::MixOutputTargets => ("混音輸出目標", "وجهات خرج المازج"),
        Message::RefreshOutputDevices => (
            "重新整理 Windows 音訊輸出裝置",
            "تحديث أجهزة إخراج الصوت في Windows",
        ),
        Message::VirtualMicMulti => ("虛擬麥克風（可複選）", "ميكروفونات افتراضية (اختيار متعدد)"),
        Message::LocalSpeakersMulti => (
            "本機揚聲器 / 耳機（支持多選）",
            "مكبّرات صوت وسماعات رأس (اختيار متعدد)",
        ),
        Message::PairedDevicesMulti => {
            ("已配對裝置（支持多選串流）", "أجهزة مقترنة (تدفقات متعددة)")
        }
        Message::OutputLatencyParams => ("輸出與延遲參數", "الإخراج وزمن الانتقال"),
        Message::MixerSampleRate => ("混音總線取樣率", "معدل عيّنات المازج"),
        Message::LimiterTitle => ("防削波軟限幅器 (Limiter)", "محدِّد ناعم"),
        Message::LimiterHint => (
            "防止多路音訊疊加時爆音失真",
            "تجنّب قص الصوت عند مزج عدة مصادر",
        ),
        Message::LimiterLabel => ("防削波軟限幅器", "محدِّد ناعم"),
        Message::BitrateBufferSettings => ("串流位元率與緩沖設定", "معدل بت البث والمخزن المؤقت"),
        Message::SettingsButton => ("設定", "الإعدادات"),
        Message::SyncOffset => ("音畫同步偏移", "إزاحة مزامنة الصوت والفيديو"),
        Message::FloatPcm => ("浮點 PCM", "PCM بنقطة عائمة"),
        Message::LosslessPcmShort => ("無損 PCM", "PCM بلا فقد"),
        Message::DefaultSuffix => (" · 預設", " · افتراضي"),
        Message::StreamingSuffix => (" · 串流中", " · البث جارٍ"),
        Message::OnlineSuffix => (" · 在線", " · متصل"),
        Message::OfflineSuffix => (" · 離線", " · غير متصل"),
        Message::PairAriaPrefix => ("與 ", "الإقران مع "),
        Message::PairAriaMiddle => (
            " 配對，請確認對方螢幕上顯示數字 ",
            ". تحقّق من الرمز الظاهر على الجهاز الآخر: ",
        ),
        Message::PairQuestionPrefix => ("與 “", "الإقران مع «"),
        Message::PairQuestionSuffix => ("” 配對？", "»؟"),
        Message::PairWaitingHint => (
            "你已接受，請在對方裝置上點擊「接受」完成配對",
            "أكّدت الإقران هنا. اضغط «قبول» على الجهاز الآخر لإكماله.",
        ),
        Message::PairCompareHint => (
            "請確認對方裝置上顯示相同數字",
            "تأكد من ظهور الرمز نفسه على الجهاز الآخر.",
        ),
        Message::Reject => ("拒絕", "رفض"),
        Message::PairRejected => ("已拒絕配對", "رُفض الإقران"),
        Message::PairCancelled => ("已取消配對", "أُلغي الإقران"),
        Message::ResizeSidebar => (
            "拖動調整左側來源池寬度（雙擊重置）",
            "اسحب لتغيير عرض شريط المصادر (انقر مرتين لإعادته)",
        ),
        Message::ResizeInspector => (
            "拖動調整右側檢查器寬度（雙擊重置）",
            "اسحب لتغيير عرض لوحة الفحص (انقر مرتين لإعادتها)",
        ),
        Message::WaitingPeerAccept => ("等待對方接受...", "في انتظار الجهاز الآخر…"),
        Message::Accept => ("接受", "قبول"),
        Message::DeviceActionsSuffix => (" 操作菜單", " · الإجراءات"),
        Message::RenameDevice => ("重命名裝置", "إعادة تسمية الجهاز"),
        Message::RemoveDevice => ("移除裝置", "إزالة الجهاز"),
        Message::ConfirmRemovePrefix => ("確認移除裝置 ", "تأكيد إزالة "),
        Message::RemoveQuestionPrefix => ("移除 “", "إزالة «"),
        Message::RemoveQuestionSuffix => ("”？", "»؟"),
        Message::RemoveWarning => (
            "移除后將取消配對，下次連接需要重新確認",
            "تؤدي إزالة الجهاز إلى إلغاء الإقران. ستحتاج إلى تأكيد الإقران مجددًا.",
        ),
        Message::Cancel => ("取消", "إلغاء"),
        Message::Remove => ("移除", "إزالة"),
        Message::RenameHint => (
            "留空將恢復裝置原始名稱",
            "اترك الاسم فارغًا لاستعادة اسم الجهاز الأصلي",
        ),
        Message::RenamePlaceholder => ("輸入裝置備注名...", "أدخل اسمًا مستعارًا للجهاز…"),
        Message::DeviceIcon => ("裝置圖標", "أيقونة الجهاز"),
        Message::Save => ("儲存", "حفظ"),
        Message::InspectorTabs => ("右側欄功能切換", "أقسام لوحة الفحص"),
        Message::TrackSettings => ("音軌設定", "المسارات"),
        Message::RemoteControlTab => ("遠端控制", "عن بُعد"),
        Message::InspectorContext => ("檢查器上下文切換", "سياق لوحة الفحص"),
        Message::CurrentTrack => ("當前音軌", "المسار الحالي"),
        Message::VideoFrame => ("視訊畫面", "الفيديو"),
        Message::SelectTrackHint => (
            "請先在混音臺添加或選中一條音軌。",
            "أضف مسارًا إلى المازج أو حدّد مسارًا موجودًا أولًا.",
        ),
    }
}

pub(super) fn legacy_label(label: &str) -> (&str, &str) {
    match label {
        "设备音频" => ("裝置音訊", "صوت الجهاز"),
        "输入轨" => ("輸入軌", "مسار الإدخال"),
        "输出轨" => ("輸出軌", "مسار الإخراج"),
        "应用音源" => ("應用音源", "مصدر تطبيق"),
        "手机麦克风" => ("手機麥克風", "ميكروفون الهاتف"),
        "手机" => ("手機", "هاتف"),
        "音乐" => ("音樂", "موسيقى"),
        "浏览器" => ("瀏覽器", "متصفح"),
        "影音" => ("影音", "فيديو"),
        "语音" => ("語音", "صوت بشري"),
        "创作" => ("創作", "إبداع"),
        "待机" => ("待機", "استعداد"),
        "作为输入" => ("作為輸入", "مصدر إدخال"),
        "作为输出" => ("作為輸出", "مكبّر صوت للإخراج"),
        "双向" => ("雙向", "ثنائي الاتجاه"),
        "保持连接，当前不传输音频" => {
            ("保持連接，當前不傳輸音訊", "إبقاء الاتصال دون نقل الصوت")
        }
        "接收该设备声音并汇入本机混音台" => (
            "接收該裝置聲音并匯入本機混音臺",
            "استقبال صوت هذا الجهاز وإضافته إلى المازج المحلي",
        ),
        "将本机混音推向该设备播放（临时喇叭 / 虚拟麦）" => (
            "將本機混音推向該裝置播放（臨時喇叭 / 虛擬麥）",
            "تشغيل المزيج المحلي على هذا الجهاز",
        ),
        "同时接收该设备声音并向其播放本机混音" => (
            "同時接收該裝置聲音并向其播放本機混音",
            "استقبال الصوت وتشغيله في كلا الاتجاهين",
        ),
        "关闭" => ("關閉", "متوقف"),
        "标准" => ("標準", "قياسي"),
        "强效" => ("強效", "قوي"),
        "无损" => ("無損", "بلا فقد"),
        "本地 + 远端" => ("本地 + 遠端", "محلي وبعيد"),
        "本地" => ("本地", "محلي"),
        "远端" => ("遠端", "بعيد"),
        "未路由" => ("未路由", "بلا مسار"),
        "立体声" => ("立體聲", "ستيريو"),
        "单声道合并" => ("單聲道合并", "مزيج أحادي"),
        "后置主摄 (24mm f/1.78)" => (
            "後置主攝 (24mm f/1.78)",
            "العدسة الخلفية الرئيسية (24 مم، f/1.78)",
        ),
        "后置超广角 (13mm f/2.2)" => (
            "後置超廣角 (13mm f/2.2)",
            "العدسة الخلفية فائقة الاتساع (13 مم، f/2.2)",
        ),
        "后置长焦 (77mm 3x 光学)" => (
            "後置長焦 (77mm 3x 光學)",
            "العدسة الخلفية المقرّبة (77 مم، تقريب بصري 3×)",
        ),
        "前置原深感镜头 (自拍模式)" => (
            "前置原深感鏡頭 (自拍模式)",
            "كاميرا TrueDepth الأمامية (سيلفي)",
        ),
        "30 FPS (省电)" => ("30 FPS (省電)", "30 إطار/ث (توفير الطاقة)"),
        "60 FPS (丝滑)" => ("60 FPS (絲滑)", "60 إطار/ث (حركة سلسة)"),
        "H.265 (HEVC) · NVIDIA NVENC 硬件加速" => (
            "H.265 (HEVC) · NVIDIA NVENC 硬體加速",
            "H.265 (HEVC) · تسريع NVIDIA NVENC",
        ),
        "H.264 (AVC) · 极致兼容性" => {
            ("H.264 (AVC) · 極致相容性", "H.264 (AVC) · أقصى توافق")
        }
        "AV1 · 超低延迟实验模式" => {
            ("AV1 · 超低延遲實驗模式", "AV1 · زمن انتقال منخفض تجريبي")
        }
        "左上角" => ("左上角", "أعلى اليسار"),
        "顶部横栏" => ("頂部橫欄", "الشريط العلوي"),
        "右上角" => ("右上角", "أعلى اليمين"),
        "左侧竖栏" => ("左側豎欄", "الشريط الأيسر"),
        "居中预览" => ("居中預覽", "الوسط"),
        "右侧竖栏" => ("右側豎欄", "الشريط الأيمن"),
        "左下角" => ("左下角", "أسفل اليسار"),
        "底部横栏" => ("底部橫欄", "الشريط السفلي"),
        "右下角" => ("右下角", "أسفل اليمين"),
        "正常" => ("正常", "عادي"),
        "微热" => ("微熱", "دافئ"),
        "偏热" => ("偏熱", "ساخن"),
        "过热" => ("過熱", "حرارة زائدة"),
        "直连" => ("直接連線", "مباشر"),
        "手动直连" => ("手動直接連線", "اتصال مباشر يدوي"),
        "有线局域网" => ("有線區域網路", "شبكة محلية سلكية"),
        _ => (label, label),
    }
}
