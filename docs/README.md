# AirRelay 设计文档

AirRelay 是面向局域网的跨设备实时音视频转发工具。本目录描述产品范围和拟采用的技术方案；文中的性能数值是验收目标，须通过真实设备测量验证。

- [需求设计](requirements.md)：目标用户、使用场景、功能分期、验收标准与非功能需求。
- [系统架构](architecture.md)：技术选型、模块边界、数据流、协议、安全与交付方案。
- [桌面端 UI/UX 规范](ui-ux.md)：基于布局草图的页面结构、交互流程、状态和无障碍要求。
- [Design Token 规范](design-tokens.md)：深浅主题、颜色、字体、间距、控件与动效数值。
- [编码规范](coding-standards.md)：模块解耦、Rust/GPUI/Kotlin/JNI 约定、协议与测试要求；配套仓库级 skill 约束。

## 当前决策

| 项目 | 决策 |
| --- | --- |
| 首发平台 | Windows 11（build 22000+）与 Android 10+ |
| 桌面 UI | GPUI |
| Android UI | Kotlin + Jetpack Compose |
| 共享核心 | Rust；Android 通过 JNI 调用 |
| 首个可交付场景 | Windows 系统声音经局域网传至 Android 播放 |
| 后续方向 | Android 麦克风传至电脑、虚拟麦克风、手机摄像头与 Windows 虚拟摄像头 |

变更平台范围或增加新设备类型时，先更新需求和架构中的兼容性、权限与验收条款。
