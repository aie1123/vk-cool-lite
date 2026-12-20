# VK-Cool Lite

> 本分支支持 **一个程序同时管理 A005 水冷屏与 MCVKC03 机箱前屏**。顶部显示实际设备名。两块屏分别设置内容、亮度和开关。两块屏都支持自由布局、视频和 GIF 背景、独立方案库和随系统睡眠黑屏。「方案库 → 组合监控」提供 CPU、GPU、内存、网速和日期时间布局，另有播放器组合。可自定义名称、子项、顺序和列数，按控件手选数据源。A005 经典表盘保留原有分组，支持整组拖动、等比缩放、文字和底板独立调节不透明度及手动选源。快捷轮盘、应用启动和实物触控仅在 MCVKC03 上提供。详见[双屏使用与验证说明](VK03.md)。下文保留上游水冷屏介绍，原有性能数据不代表双屏实测。

超轻量、零 GPU 占用的 **瓦尔基里（Valkyrie）带屏水冷** 开源替代控制软件，基于 **Rust + Tauri v2 + WinUSB + PawnIO** 构建。

告别近 300 MB 的 32 位 Electron 缝合怪与动辄吃掉 10%~40% GPU 的官方控制软件，让水冷真正回归安静与低温。

> [!IMPORTANT]
> **仅提供源码，不发布预编译 Release**：本仓库仅开源全部源代码，不提供预编译二进制安装包，请拉取源码后按下方说明在本地自行编译。

---

## 本机实测配置与硬件兼容说明（请先阅读）

本项目完全基于作者个人主机逆向与开发，**仅在以下唯一硬件环境中完成实机验证**：

| 部件 | 本机实际型号 / 参数 |
| :--- | :--- |
| **水冷型号** | **瓦尔基里 VK B360-LCD**（USB 屏幕设备名 `Vk-Copl-08`，`USB\VID_374A&PID_A005`，`480×480` 方形屏，宏晶微 MSDisplay v2 协议） |
| **CPU** | **AMD Ryzen 7 9800X3D**（Zen 5） |
| **主板** | **技嘉 GIGABYTE X870E AORUS PRO ICE** |
| **内存** | **48GB DDR5** |
| **显卡** | **NVIDIA GeForce RTX 4080 SUPER** |
| **操作系统** | Windows 11 x64 |

### ⚠️ 无法直接适配其他型号 — 需自行修改源码

由于作者手上没有其他型号的水冷及其他平台硬件，**本项目无法保证开箱适配其他水冷型号、屏幕分辨率或非 AMD+NVIDIA 组合**；如果你使用其他设备，需要按实际情况自行修改源码并重新编译：

1. **其他水冷型号 / 不同屏幕分辨率**：
   - 请先用 USB 抓包工具确认自己设备的 `VID / PID`、分辨率及通信协议，修改 [src-tauri/src/usb_display.rs](src-tauri/src/usb_display.rs) 中的 `VK_VID`、`VK_PID`、`FRAME_WIDTH`、`FRAME_HEIGHT` 与握手/分包逻辑，并同步调整 [src-tauri/src/compositor.rs](src-tauri/src/compositor.rs) 中的画面尺寸与 HUD 坐标。
2. **Intel CPU 用户**：
   - 目前的 **CPU 温度** 与 **CPU 功耗** 通过内置的微软签名 `PawnIO` + `AMDFamily17.bin`（SMN `0x00059800` 与 AMD RAPL MSR `0xC0010299 / 0xC001029B`）直读，适用于 AMD Zen 1 ~ Zen 5 处理器。
   - Intel CPU 用户需自行在 [src-tauri/src/pawnio.rs](src-tauri/src/pawnio.rs) 与 [src-tauri/src/telemetry.rs](src-tauri/src/telemetry.rs) 中补充 Intel MSR 读取模块（或自行开启 HWiNFO64 共享内存作为温度兜底）。
3. **显卡支持说明**：
   - **NVIDIA 显卡**通过 `NVML`、**AMD 显卡**通过 `ADL2 PMLog` 原生直读温度、功耗与频率；**Intel 显卡**用户需自行在 [src-tauri/src/telemetry.rs](src-tauri/src/telemetry.rs) 中扩展。
   - **CPU 占用率、CPU 频率、GPU 占用率（Windows PDH 同任务管理器口径）、内存占用率** 均走 Windows 原生 API，AMD / Intel / NVIDIA 全平台通用。

### 社区衍生适配（第三方 Fork）

如果你使用的是其他型号的瓦尔基里屏幕，可优先查看社区维护的适配分支：

* **[txjyt0599-cell/vk-cool-lite](https://github.com/txjyt0599-cell/vk-cool-lite)**（`feat/al125-amd-moontide-admin-startup` 分支）：适配 **VK AL125（240×240 风冷屏）**、新增 **月潮（Moontide）** 主题与 AMD 热点监控。

*(欢迎有其他水冷或硬件平台的朋友 Fork 自行适配，或提 Issue 将你的适配仓库登记到上方列表。)*

---

## 实测性能对比（本机任务管理器口径）

> 测试条件：同步播放 60 FPS 本地视频 + 全部实时监控开启

| 对比指标 | 官方 `Myth.Cool`（后台） | 官方 `Myth.Cool`（前台） | **`VK-Cool Lite`（后台 60fps）** |
| :--- | :--- | :--- | :--- |
| **磁盘占用** | `297.3 MB` | `297.3 MB` | **`~14.6 MB`**（单文件 `.exe`） |
| **进程数** | `7 ~ 8 个` | `8 ~ 9 个` | **`1 个`**（关窗即销毁 WebView2） |
| **CPU 占用** | `4.9%`（含 HwMonitor） | `5.7% ~ 7.2%` | **`0.2% ~ 0.4%`** |
| **GPU 占用** | `11.5%` | **`40.5%`** | **`0.0%`** |
| **内存（专用工作集）** | `388.9 MB` | `500.3 ~ 576.3 MB` | **`~192 MB`**（含 360 帧 60fps 缓存；静态/表盘主题仅 ~25 MB） |

---

## 核心特性

* **单文件播放**。视频使用 Windows Media Foundation，GIF 由程序内置解码器读取。经典表盘预解码为 480×480 RGB565 帧并循环播放。两块屏的自由布局分别按需解码，预览与实物输出共用画面，无需额外的播放器或解码程序。
* **关窗即销毁前端进程 & 可靠前台唤醒**：关闭窗口彻底销毁全部 `WebView2` 进程，仅留单个原生 Rust 后台线程与托盘图标；后台状态下点击托盘图标、桌面快捷方式或再次启动 `.exe` 会毫秒级唤醒并将窗口拉回最前台。
* **原生直读 10 项硬件监控（零第三方常驻软件）**：
  - `CPU 温度 (°C)` / `CPU 功耗 (W)`（AMD PawnIO SMN + RAPL MSR）
  - `CPU 占用 (%)` / `CPU 频率 (GHz)`（Windows 原生 `GetSystemTimes` + `CallNtPowerInformation` + PDH）
  - `GPU 温度 (°C)` / `GPU 功耗 (W)` / `GPU 频率 (MHz)`（NVIDIA `NVML` & AMD `ADL2` 原生直读）
  - `GPU 占用 (%)`（Windows PDH `GPU Engine` 聚合，与任务管理器完全同口径）
  - `内存占用 (%)`（Windows 原生 `GlobalMemoryStatusEx`）
  - `时钟与日期`
* **6 套高清晰 480×480 内置秒针主题（4 亮色 + 2 深色）**：**冰川指针** / **晨曦极简** / **晴空仪表** / **薄荷青瓷** / **极光扫秒** / **机械表盘**，全部自带 1 FPS 实时走动机械秒针或 60 秒扫秒弧；同时支持拖入/选择 `MP4 / MOV / MKV / WebM / GIF / PNG / JPG / WebP`。
* **4K 全屏自适应 UI**：亮色高分屏对称双列界面，默认紧凑小窗与 2K/4K 最大化全屏均可矢量清晰铺满。

---

## 从源码构建与使用

### 环境要求
* Rust (`stable`, `x86_64-pc-windows-msvc`)
* Node.js 18+ & npm
* Windows 10/11（自带 Edge WebView2）
* Windows Media Foundation。Windows N 版需启用媒体功能包。视频推荐 H.264 编码的 MP4，其他封装和编码的可用性取决于系统。

### 构建步骤
```powershell
git clone --branch feat/mcvkc03 https://github.com/aie1123/vk-cool-lite.git
cd vk-cool-lite
npm install
npm run tauri build -- --no-bundle
```
编译产物位于：`src-tauri/target/release/vk-cool-lite.exe`。

### 运行步骤
1. **先彻底退出官方 `Myth.Cool`**（WinUSB 为独占接口，避免同时占用）。
2. 双击运行 `vk-cool-lite.exe`，按 Windows 提示授权。程序默认要求管理员权限，取消授权时不会启动。
3. 支持的 AMD 处理器如需读取温度与功耗，可在「CPU 温度」旁点击「装驱动」安装内置微软签名的 PawnIO 驱动。
4. **开机自启**默认关闭。在右上角开启后，当前用户登录 Windows 时，程序以管理员权限静默进入托盘，按双屏各自保存的状态恢复显示。便携版可直接使用这个开关。
5. 可选的 `一键安装桌面快捷方式.bat` 会复制一份程序到本地应用目录，并创建按需启动的快捷方式。自启仍由程序内的开关管理。删除便携版前请先关闭自启。安装版的 `一键卸载.bat` 会移除安装版任务、快捷方式并清理 `%LOCALAPPDATA%\VK-Cool-Lite`，包括双屏配置和方案，请先备份。

---

## 架构概览

```text
vk-cool-lite/
├── index.html                  # 亮色 4K 自适应双列控制界面
├── src/main.js                 # 即改即生效交互、rAF 同频内存帧预览与拖拽支持
├── install_shortcut.ps1        # 按需启动的桌面快捷方式
├── uninstall.ps1               # 一键停用自启与彻底卸载脚本
└── src-tauri/src/
    ├── usb_display.rs          # WinUSB / MSDisplay v2 协议直推与容错重连（改型号入口）
    ├── compositor.rs           # RGB565 零分配渲染、6 套带秒针表盘、自适应双行 HUD
    ├── pawnio.rs               # PawnIO 驱动通信 & AMD SMN 温度 / RAPL 功耗直读
    ├── telemetry.rs            # Windows PDH CPU 频率与 GPU 占用、NVML/ADL2、单实例唤醒置顶
    ├── telemetry/amd.rs        # AMD 显卡 ADL2 PMLog 只读监控模块
    ├── startup.rs              # Windows 登录任务管理和单实例启动方式
    └── lib.rs                  # Tauri v2 生命周期、异步解码、配置持久化与托盘管理
```

---

## 致谢与许可

* 本项目采用 [MIT License](./LICENSE) 开源。
* 内置驱动安装器与传感器模块来源于开源项目 [PawnIO](https://github.com/namazso/PawnIO) 与 [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)，遵循各自原始许可协议。
