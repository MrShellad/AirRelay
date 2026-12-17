# AirRelay 系统架构

状态：初稿（2026-12-11）。对应[需求设计](requirements.md)。

## 1. 架构原则

1. UI 与实时媒体处理分离。UI 线程不执行音频回调、视频编解码或网络收发。
2. 共享协议、会话状态机、编解码封装与缓冲策略放在 Rust 核心；系统采集、播放和虚拟设备由平台适配层负责。
3. 音频与视频使用独立媒体流，复用身份、配对、发现和连接管理。
4. 丢弃过期媒体优先于累积延迟；任何有界队列均定义满载策略。
5. 从第一版开始保留协议版本与能力协商，避免后期虚拟设备功能破坏旧客户端。

## 2. 系统组成

```mermaid
flowchart LR
    subgraph Windows[Windows 11]
      GPUI[GPUI 界面]
      WC[Windows Rust 核心]
      WASAPI[WASAPI Loopback]
      Speaker[音频输出]
      VMic[虚拟麦克风适配器 M3]
      VCam[MF 虚拟摄像头适配器 M4]
      WASAPI --> WC
      WC --> Speaker
      WC --> VMic
      WC --> VCam
      GPUI <--> WC
    end
    subgraph Android[Android 10+]
      Compose[Compose 界面]
      AC[Android Rust 核心]
      Audio[AudioTrack / AudioRecord]
      Camera[CameraX + 视频编码器]
      Compose <--> AC
      AC <--> Audio
      Camera --> AC
    end
    WC <-->|配对、控制与媒体流| AC
```

### 平台职责

| 组件 | 职责 | 建议技术 |
| --- | --- | --- |
| Windows 应用 | UI、设备选择、状态与日志展示 | Rust + GPUI |
| Windows 音频适配器 | 系统混音采集、音频输出 | `wasapi` crate；必要时直接调用 Windows API。该 crate 支持 Loopback。[wasapi 文档](https://docs.rs/wasapi/latest/wasapi/) |
| Android 应用 | UI、权限、前台服务、相机预览、系统生命周期 | Kotlin + Jetpack Compose + CameraX。[Compose](https://developer.android.com/compose) · [CameraX Compose](https://developer.android.com/media/camera/camerax/compose) |
| Android 媒体适配器 | 音频输入输出和视频硬件编码 | AudioRecord、AudioTrack、CameraX、MediaCodec；通过窄 JNI 接口与 Rust 核心交互 |
| 共享 Rust 核心 | 协议、配对状态、连接、编解码、抖动缓冲与指标 | Cargo workspace；Tokio 仅用于网络和控制任务 |
| Windows 虚拟摄像头 | 向系统暴露视频源 | Media Foundation 自定义媒体源 + `MFCreateVirtualCamera`；初期参考微软 C++ 示例，Rust 通过 IPC 提供帧。[微软示例](https://github.com/microsoft/Windows-Camera/blob/master/Samples/VirtualCamera/README.md) |
| Windows 虚拟麦克风 | 向系统暴露音频输入端点 | M2 先接用户已有虚拟音频设备；M3 评估基于 SysVAD 的自有驱动。[SysVAD 示例](https://learn.microsoft.com/en-us/samples/microsoft/windows-driver-samples/sysvad-virtual-audio-device-driver-sample/) |

GPUI 用于桌面；移动端采用原生 UI。共享的是业务与媒体核心，不强求跨平台共享界面。GPUI 官方主要列出桌面平台，iOS 仍标为实验性。[GPUI 平台说明](https://gpui.rs/)

## 3. 建议仓库结构

```text
AirRelay/
├─ docs/
├─ crates/
│  ├─ relay-protocol/       # 消息、版本、能力协商与序列化
│  ├─ relay-core/           # 会话状态机、时钟、缓冲、指标
│  ├─ relay-transport/      # 发现、连接、加密传输与重连
│  ├─ relay-audio/          # PCM、Opus、重采样适配接口
│  ├─ relay-video/          # 视频帧模型、时间戳与丢帧策略（M4）
│  ├─ relay-windows/        # WASAPI、设备枚举与 Windows 后端
│  └─ relay-android-ffi/    # 对 Kotlin 暴露的 JNI 接口
├─ apps/
│  ├─ windows/              # GPUI 应用
│  └─ android/              # Gradle / Kotlin / Compose 应用
└─ native/
   ├─ virtual-mic/          # M3：Windows 虚拟麦克风
   └─ virtual-camera/       # M4：Media Foundation COM 组件
```

目录是拟议布局，按阶段创建；M0 不需要空的 M3/M4 工程。

## 4. 媒体数据流

### M0–M1：电脑声音到手机

```text
Windows 输出设备 → WASAPI Loopback → PCM 格式归一化
→ Opus 编码（M0 暂用 PCM）→ 加密媒体数据报 → Android 接收
→ 重排 / 丢包处理 / 抖动缓冲 → Opus 解码 → AudioTrack
```

- 建议内部音频格式：48 kHz、单声道或双声道、浮点 PCM；网络编码初始选 Opus 20 ms 帧，按测量结果调整。Opus 支持短帧，适合实时音频。[Opus 官方说明](https://www.opus-codec.org/)
- 音频回调只做复制或向有界队列提交数据；重采样、编码和发包在独立任务中完成。发送队列满时丢弃最旧的待发帧并记录指标。
- 接收端以小缓冲启动，根据迟到和丢包指标在限定范围内调整缓冲；时间戳对应采集时刻，不能用到包时间作为播放时钟。
- M0 用 PCM 验证链路及测量基线；M1 升级 Opus 后通过能力协商与旧客户端明确拒绝或兼容，不能静默误解码。

### M2–M3：多设备音频混音与虚拟麦克风总输出

```text
Android 设备 A AudioRecord → Opus ──┐
Android 设备 B AudioRecord → Opus ──┼→ 各路独立有界抖动缓冲 + 时钟漂移重采样 (48 kHz)
Windows 本机 WASAPI Loopback ───────┘         ↓
                                   无锁多轨混音总线（增益 / 静音 / 独奏 / 软限幅）
                                      ├→ Windows 虚拟麦克风（主输出总线）
                                      ├→ 本机耳机监听（按轨开关）
                                      └→ 下行至指定手机（PC → 手机音频路由）
```

- 每台连入服务端的设备持有独立会话与有界接收队列；“已连接”与“已加入混音台”状态分离，由应用编排层管理混音路由表。
- 实时混音线程按固定 48 kHz 节拍从各激活音轨的无锁环形缓冲读取帧，完成增益、静音/独奏、路由矩阵叠加与软限幅；绝不在实时回调中分配内存、加锁等待 UI 或执行网络 I/O。
- 单路设备断开、丢包或权限撤销时，仅将该音轨置为静默并上报 `Reconnecting` / `PermissionDenied`，主输出总线与其他音轨持续平稳运行。

### M4：手机摄像头到电脑

```text
Android CameraX → 硬件 H.264 编码 → 分片媒体流
→ Windows 帧重组 / 过期帧丢弃 → 硬件解码 → GPUI 预览
                                      └→ 虚拟摄像头媒体源
```

- 辅助摄像头目标档位为 720p/60 fps；设备不支持时可选择 30 fps。视频帧使用采集时间戳，关键帧请求走可靠控制通道。
- Windows 解码后由独立视频输出任务执行画面处理并投递虚拟摄像头；UI 仅获取最新预览帧。后续 Live2D 等效果在此输出任务中以有界耗时的离屏渲染阶段接入，不进入网络接收线程、UI 渲染或虚拟设备回调。
- 可选的摄像头同步收音模式应将相机视频与手机麦克风作为同一会话的独立媒体流，使用同一采集时间基；PC 端按时间戳联合调度，避免麦克风在普通混音和配对输出中重复播放。启用该模式前必须完成采集时钟与输出时钟的映射。
- 先验证 Windows 应用内预览，再接入虚拟摄像头。虚拟摄像头需要可被系统枚举的 Media Foundation 自定义媒体源；微软示例包含媒体源与配置应用。[微软虚拟摄像头示例](https://github.com/microsoft/Windows-Camera/blob/master/Samples/VirtualCamera/README.md)
- 虚拟摄像头适配器通过本机 IPC 从 Rust 进程取最近一帧，限定队列长度；主应用停止或断开时输出占位帧或结束流，避免无限等待。

## 5. 连接、协议与安全

### 发现与连接

- M0：手动地址连接。
- M1：mDNS 宣告设备名、协议主版本和连接端口；发现是便利功能，不作为安全信任依据。Android 在部分网络下可能无法收到组播，始终保留地址或二维码连接。
- Wi-Fi 与 USB 网络共享均按 IP 网络处理，不设计专用 USB 音视频协议。
- 服务端支持多台已配对设备同时连接至来源池；每个会话可包含多条独立单向媒体流，并由工作区显式决定是否路由至混音台或视频舞台。

### 传输选型

M1 目标是使用成熟 QUIC 实现：可靠流承载配对、能力协商和控制；数据报承载实时媒体。Rust 可评估 `quinn`。M0 为降低验证成本可临时使用本地 UDP/PCM，但该原型不能作为未加密的正式发布协议。若 QUIC 数据报在目标设备上的验证失败，再评估带成熟加密层的 UDP 媒体方案。不得自行设计密码算法或将配对码直接当作加密密钥。

### 协议边界

控制消息建议包含 `protocol_version`、`session_id`、`device_id`、`capabilities`、`stream_id`、`direction`、`codec`、`sample_rate` 或 `video_profile`。媒体包头至少包含 `session_id`、`stream_id`、`sequence`、`capture_timestamp`、`flags` 和负载长度；实际二进制布局在实现前由 `relay-protocol` 定版。

状态机：`Idle → Discovering/Connecting → Pairing → Negotiating → Streaming → Reconnecting → Stopped`。每次重连重新协商流；旧会话包不可进入新会话缓冲。新主版本不兼容时给出清晰提示。

### 配对与授权

- 首次连接要求两端用户确认短码或二维码，并使用加密通道保存对端身份指纹；后续连接验证已保存身份。配对码只用于确认对端，密钥协商交给成熟传输库。
- 每条媒体流都需要明确授权；发现广播不能泄露媒体或详细设备信息。
- 配对记录保存在各平台的受保护存储中；支持撤销配对。普通日志不得包含媒体内容、配对码或私钥。

## 6. 时间、缓冲与背压

- 每台设备使用单调时钟；会话握手估计时钟偏移。音频和视频共享会话时间基，但不依赖系统墙上时间。
- 有界队列分别用于采集到编码、编码到网络、网络到解码、解码到播放。音频队列满时优先丢弃旧帧并快速恢复；视频队列满时丢弃过期非关键帧，必要时请求关键帧。
- 网络任务不能阻塞音频回调；UI 仅订阅低频聚合指标，不读取媒体缓冲。
- 记录采集到编码、网络、解码、播放各阶段耗时及缓冲深度，以定位延迟来源。

## 7. Android 与 Windows 系统约束

- Android 前台服务类型、运行时权限和服务启动时机按当前目标 SDK 实现；Android 14+ 的相机、麦克风前台服务受“使用期间”权限限制。[Android 官方规则](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start)
- Windows 虚拟摄像头使用 `MFCreateVirtualCamera` 的最低 build 为 22000。媒体源涉及 COM 与进程边界；先以微软 C++ 示例实现薄适配层，Rust 保持网络与媒体核心。[API 文档](https://learn.microsoft.com/en-us/windows/win32/api/mfvirtualcamera/nf-mfvirtualcamera-mfcreatevirtualcamera)
- Windows 虚拟麦克风并非普通应用的音频输出端点。自带设备需要驱动、签名、安装与升级验证；M2 阶段先支持用户已有的虚拟音频设备，M3 再决定自有驱动方案。

## 8. 验证与发布门槛

| 阶段 | 必须验证的链路 |
| --- | --- |
| M0 | WASAPI 采集 → 网络 → Android 播放；记录真实延迟、格式与设备切换行为 |
| M1 | 配对拒绝、撤销配对、断网重连、组播失效回退、Wi-Fi 与 USB 网络共享、60 分钟持续播放 |
| M2 | 录音权限拒绝/撤销、锁屏、前台服务停止、电脑监听与现有虚拟设备输出 |
| M3 | 干净系统安装/卸载、升级、会议软件识别、静音与设备占用 |
| M4 | 前后摄切换、旋转、断网、音画同步、Windows 相机应用和选定会议软件识别 |

跨端协议测试使用固定消息样本和版本兼容样本；媒体性能测试必须在真实设备上运行。发布前记录测试设备、系统版本、编码配置和测量结果，未达成目标时在发行说明中明确限制。
