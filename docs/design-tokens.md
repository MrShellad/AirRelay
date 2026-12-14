# AirRelay Design Token 规范

状态：设计初稿（2026-12-11）。与[桌面端 UI/UX 规范](ui-ux.md)配套。数值是工程起点，需在 GPUI 实现和实机对比检查后校准。

## 1. Token 结构与命名

采用三层：`primitive` 定义原始值；`semantic` 表达用途；`component` 仅覆盖具体组件的特殊值。业务代码只引用语义或组件 Token，不直接散落十六进制颜色、像素常量。

```text
primitive.color.blue.500       → semantic.color.action.primary
primitive.space.4              → semantic.layout.card.gap
semantic.color.surface.raised  → component.deviceCard.background
```

命名格式：小写、点分段、含义优先，例如 `color.text.secondary`、`space.4`、`radius.card`、`motion.fast`。Token 在深色、浅色、高对比主题下保持同名，由主题替换值。尺寸以逻辑像素 `dp` 表示，GPUI 落地时映射到对应的 UI 像素单位；截图中的物理像素不直接作为设计值。

**层级规则：所有容器与控件禁用描边、边框、分割线和侧边色条。** 用完整表面色块与同心圆角区分画布、面板、卡片、悬停、选中与键盘焦点；允许通过统一 Theme Token 为浮层、抬升卡片、推子帽/分段滑块提供柔和环境投影，以及为状态灯、实时电平柱和主按钮提供极克制的外发光（禁用高饱和霓虹风格）；间距只负责分组，不用细线补足对比。

## 2. 色彩

### 语义色映射

| Token | 深色主题 | 浅色主题 | 用途 |
| --- | --- | --- | --- |
| `color.canvas` | `#080A0FA8`（亚克力透底） | `#DFE8ED` | 中央工作区底色、VU 凹槽 |
| `color.chrome` | `#0D1118C4`（亚克力透底） | `#F3F7FA` | 顶部工具栏、底部遥测栏 |
| `color.surface.base` | `#131924CC`（亚克力透底） | `#E7ECF0` | 左侧来源池、右侧检查器、混音台容器 |
| `color.surface.raised` | `#1C2536DE`（亚克力透底） | `#FDFDFD` | 设备卡、音轨卡、主总线卡、下拉选择 |
| `color.surface.hover` | `#26334AE8` | `#D2DBE0` | 悬停、分段轨道与凹槽 |
| `color.surface.selected` | `#1A3559E6` | `#E0F3FE` | 选中设备/音轨/页签 |
| `color.surface.focus` | `#3B82F6`（不透明实色） | `#01AAFB` | 键盘焦点的完整控件填充 |
| `color.text.primary` | `#F5F7FB` | `#012233` | 主标题、数值 |
| `color.text.secondary` | `#B7C5D8` | `#375462` | 描述、辅助信息 |
| `color.text.tertiary` | `#9AAEC6` | `#526F7D` | 非关键提示；须逐场景复核对比度 |
| `color.action.primary` | `#3578F6` | `#01AAFB` | 主按钮、选中切换（品牌主色） |
| `color.action.secondary` | `#38C9F3` | `#0072AD` | 链接、聚焦的实时指标 |
| `color.text.onAction` | `#08121F` | `#FFFFFF` | 主按钮文字；按背景值分别验证 |
| `color.status.success` | `#32D4A2` | `#087B59` | 已连接、正常推流 |
| `color.status.warning` | `#F7C65B` | `#946000` | 待机、弱网、需注意 |
| `color.status.danger` | `#FF647C` | `#BD2442` | 失败、断开、危险操作 |

深色截图的高饱和青蓝只用于少数交互点和实时值；大面积容器保持低饱和。暗色、亮色、高对比主题均按语义映射，不用对深色 Token 直接反相。Apple HIG 要求颜色不单独承担信息，并建议为自定义色准备浅色、深色和增强对比版本。[色彩指导](https://developer.apple.com/design/human-interface-guidelines/color)

### 高对比主题

高对比主题使用系统“增加对比度”或 Windows 高对比/强制颜色信号映射：以更鲜明的完整表面色区分区域与焦点，不增加描边或焦点环；系统强制颜色模式以系统前景、背景、强调色优先。不得仅改亮度而保留不可辨认的状态色。高对比主题的具体 HEX 值待系统主题适配验证后锁定，业务 UI 不硬编码。

### 对比度门槛

- 普通文字 ≥ 4.5:1，建议关键小字 ≥ 7:1；大号文字和键盘焦点色块与相邻表面 ≥ 3:1。任意带透明度或落在预览画面的文字按**实际合成背景**测量。[Apple 深色模式](https://developer.apple.com/design/human-interface-guidelines/dark-mode) · [无障碍](https://developer.apple.com/design/human-interface-guidelines/accessibility)
- 表中颜色是设计起点；每组实际文字/背景、焦点/相邻背景都须计算对比度。组件叠层、禁用态与渐变仍需逐项验证。
- `status.success/warning/danger` 同时配文本、图标或形状；不能仅凭红绿识别设备状态。
- 输入框、选中卡片和焦点控件都使用整块背景色变化；焦点色块与相邻背景至少 3:1，焦点文字仍达到 4.5:1。
- 预览叠层使用不透明度足够的暗底色块，不直接把小号青色字压在动态视频上。

## 3. 字体与数字

Windows 桌面字体栈：`Segoe UI Variable` → `Segoe UI` → 系统无衬线；中文回退由系统选择。等宽数字使用 `Cascadia Mono` → 系统等宽字体，仅用于 IP、端口、延迟、电平等数值。无需把 Apple SF Pro 作为发布资源；借鉴 HIG 的字号层级和可读性原则。[Apple Typography](https://developer.apple.com/design/human-interface-guidelines/typography)

| Token | 字号 / 行高 | 字重 | 用途 |
| --- | --- | --- | --- |
| `type.title` | 22 / 30 dp | 650 | 页面或模式标题 |
| `type.section` | 16 / 24 dp | 600 | 栏标题、分组标题 |
| `type.body` | 14 / 21 dp | 400 | 默认正文、设置项 |
| `type.body.strong` | 14 / 21 dp | 600 | 设备名、主状态 |
| `type.caption` | 12 / 18 dp | 400 | 辅助说明、诊断 |
| `type.metric` | 14 / 20 dp | 600，等宽数字 | 延迟、码率、IP |
| `type.badge` | 12 / 16 dp | 600 | 标签、短状态 |

正文不得小于 12 dp。文字缩放随 Windows 文本大小设置或应用缩放配置调整至 200%；容器随内容增高，不固定截断主状态。使用 tabular figures 或等宽数字避免指标跳动；端到端延迟显示如 `17 ms`，码率如 `13.9 Mbps`，电平如 `−33.5 dBFS`。

## 4. 间距与布局

| Token | 值 | 典型用途 |
| --- | --- | --- |
| `space.0` | 0 dp | 无间距 |
| `space.1` | 4 dp | 图标与短标签 |
| `space.2` | 8 dp | 紧凑控件内部 |
| `space.3` | 12 dp | 卡片内部次级项、卡片间 |
| `space.4` | 16 dp | 标准控件间距 |
| `space.5` | 20 dp | 面板内边距 |
| `space.6` | 24 dp | 分组间距 |
| `space.8` | 32 dp | 大区块间距 |

| Token | 值 | 用途 |
| --- | --- | --- |
| `layout.toolbar.height` | 56 dp | 自绘顶部工具栏与窗口拖动区 |
| `layout.status.height` | 40 dp | 诊断栏，可随文字增高 |
| `layout.sidebar.width` | 320 dp | 左侧设备栏默认宽 |
| `layout.inspector.width` | 320 dp | 右侧检查器默认宽 |
| `layout.main.minWidth` | 520 dp | 中央工作区宽屏下限 |
| `layout.window.minWidth` | 800 dp | 窗口最小宽 |
| `layout.window.minHeight` | 640 dp | 窗口最小高 |
| `layout.panel.padding` | 20 dp | 三栏面板内边距 |
| `layout.preview.aspect` | 16:9 | 视频预览默认比例；适配真实源比例 |

断点使用窗口**内容区域**逻辑宽度：`compact < 1120 dp`、`medium 1120–1439 dp`、`wide ≥ 1440 dp`。断点只决定侧栏呈现，核心操作不因断点消失。布局保持一致对齐和渐进披露。[Apple Layout](https://developer.apple.com/design/human-interface-guidelines/layout)

## 5. 形状与色块

| Token | 值 | 用途 |
| --- | --- | --- |
| `radius.control` | 8 dp | 按钮、选择器、输入框 |
| `radius.card` | 12 dp | 设备卡、检查器卡 |
| `radius.panel` | 16 dp | 弹出层、主要容器 |
| `radius.pill` | 999 dp | 状态胶囊、分段选择 |

卡片和弹出层用完整填充色、同心圆角（`R_inner = max(R_outer - inset, 4 dp)`）与克制的 Token 化柔和投影形成层级；不添加描边、分割线或侧边色条。键盘焦点通过整个控件的背景色切换呈现，不能只改变文字颜色。

### 克制光影与微发光 Token

| Token | 深色主题建议 | 浅色主题建议 | 允许使用场景 |
| --- | --- | --- | --- |
| `shadow.floating` | 双层黑影 `0 16px 36px rgba(0,0,0,0.44)` + `0 4px 12px rgba(0,0,0,0.24)` | `0 12px 28px rgba(15,23,42,0.14)` + `0 3px 8px rgba(15,23,42,0.06)` | Popover、Modal、诊断面板、右键菜单 |
| `shadow.card` | `0 4px 14px rgba(0,0,0,0.24)` | `0 3px 10px rgba(15,23,42,0.07)` | 在线设备卡、采集音源卡、混音台音轨卡 |
| `shadow.control` | `0 2px 6px rgba(0,0,0,0.42)` | `0 2px 5px rgba(15,23,42,0.14)` | 硬件推子帽、分段控件激活滑块 |
| `glow.ambient` | `0 0 8–12px` 语义色（alpha 0.20–0.45） | 语义色（alpha 0.12–0.22） | 在线/推流状态灯、活跃实时电平柱、主按钮、选中音轨微环境光 |

## 6. 控件规格

| 控件 | 默认规格 | 状态 |
| --- | --- | --- |
| 主按钮 | 高 36 dp，水平内边距 14 dp | 默认、悬停、按下、焦点、禁用、进行中 |
| 图标按钮 | 视觉 32 × 32 dp；命中区至少 32 × 32 dp | 悬停提示、读屏名称、焦点 |
| 设备卡 | 内边距 16 dp，最小高 104 dp | 未配对、可用、选中、连接中、运行中、失败 |
| 下拉选择 | 高 40 dp，标签置于上方 | 默认、展开、焦点、禁用、错误 |
| 开关 | 与标签同一行，状态文字常显 | 关闭、开启、禁用、切换中 |
| 滑块 | 轨道 4 dp，高度含命中区至少 32 dp | 默认、拖动、焦点、禁用；值可键盘调整 |
| 徽标 | 高 22–24 dp，水平内边距 8 dp | 中性色、成功、警告、错误 |

主按钮只代表当前流程的一个主要动作。启用虚拟设备的开关、开始媒体流按钮和“被应用使用”状态分别建模，不共用同一布尔值。按钮需用明确文案说明作用。[Apple Buttons](https://developer.apple.com/design/human-interface-guidelines/buttons) · [Toggles](https://developer.apple.com/design/human-interface-guidelines/toggles)

## 7. 图标、动效与声音

- 产品功能图标统一使用 [Phosphor Icons 官方 SVG 资源](https://github.com/phosphor-icons/core)，桌面端默认采用清晰的 `regular` 权重（避免小尺寸实心块产生 Emoji 观感），14/16/20/24 dp 分档；同一语义全局使用同一个图标名称与权重。品牌 Logo 可独立设计，不充当功能图标。
- 图标颜色使用 `color.text.*`、`color.action.*` 或 `color.status.*` 语义 Token；不得混用其他图标库、Emoji 或手绘替代图标。Phosphor 图标自身的线条属于图形内容，不用于绘制控件描边或分割线。
- GPUI 桌面端从官方资源按需打包 SVG，并由 UI 图标适配层统一映射名称、尺寸与颜色；Android 端使用同一图标语义表和官方资源转换后的平台资源。图标资源版本需固定，发布包保留其 MIT 许可声明。图标旁尽量配文字，纯图标按钮必须有提示与辅助技术标签。
- 动效时长：`motion.instant = 0 ms`、`motion.fast = 120 ms`、`motion.normal = 180 ms`、`motion.slow = 240 ms`。只用于悬停、侧栏展开、状态切换；连接进度按真实阶段更新，不伪造匀速进度。
- 缓动：进入 `ease-out`，退出 `ease-in`。系统减少动效时设为 0 ms 或简单淡入；不以动画作为唯一反馈。[Apple Motion](https://developer.apple.com/design/human-interface-guidelines/motion)
- 错误提示默认不播放声音；媒体传输本身不受 UI 提示音干扰。音量、电平与网络诊断只更新显示，不触发装饰性音效。

## 8. Token 落地与检查

建议以单一结构化源文件维护 Token，再生成 Rust `Theme` 常量/结构；GPUI 组件只接收主题与状态，避免各组件自行定义色值。Android Compose 可复用语义名称和品牌色，但遵循 Android 控件与文字缩放规范，不强制复制桌面尺寸。

示意接口：

```rust
struct Theme {
    canvas: Color,
    surface_base: Color,
    surface_raised: Color,
    text_primary: Color,
    text_secondary: Color,
    action_primary: Color,
    status_success: Color,
    surface_focus: Color,
}
```

实施检查：

1. 深色、浅色、高对比三套主题在 100% 与 200% 文字缩放下截图比对。
2. 逐组件计算前景/背景对比度，特别检查焦点色块、按钮文字、禁用态、选中卡片和视频叠层；确认没有描边或分割线。
3. 测试设备卡和参数面板在长中文/英文设备名、无设备、多个设备下的布局。
4. 校验窗口最小尺寸、断点、键盘焦点顺序和减少动效设置。

Token 表中的数值属于 AirRelay 自定义设计，不是 Apple 官方规定的色值或尺寸。
