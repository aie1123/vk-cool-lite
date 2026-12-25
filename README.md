# VK-Cool Lite · 双屏版

**[下载 Windows x64 单文件版](https://github.com/aie1123/vk-cool-lite/releases/latest/download/vk-cool-lite.exe)** · [更新说明与 SHA-256 校验](https://github.com/aie1123/vk-cool-lite/releases/latest)

下载 `vk-cool-lite.exe` 即可运行，无需编译。首次使用请核对[设备和驱动要求](#设备支持)。升级前先从托盘退出旧版，再原位替换 EXE。

用一个 Windows 程序同时驱动 **A005 水冷方屏**和 **MCVKC03 机箱前屏**。两块屏各自选择背景、控件、亮度和启停状态。可以让方屏显示正在播放的歌曲，前屏显示实时网速和应用轮盘，也可以只启用其中一块。

[从源码构建](#从源码构建) · [首次使用](#首次使用) · [双屏操作手册](VK03.md) · [设备检查与协议](VK03.md#适配依据与边界)

![双屏布局示例。左侧方屏显示歌曲、歌手和播放进度，右侧横屏显示应用图标、展开的轮盘和以太网上下行网速。](docs/dual-display.png)

*两块画布的模拟预览，使用示例曲目和网速数据。*

## 设备支持

| 项目 | A005 水冷方屏 | MCVKC03 机箱前屏 |
| --- | --- | --- |
| Windows 设备名示例 | `Vk-Copl-08` | `MS USB Display` |
| 画布 | 480 × 480 | 960 × 360 横向编辑，自动旋转到 360 × 960 面板 |
| 显示接口 | `374A:A005`，WinUSB | `345F:9132 / MI_03`，libusb-win32 |
| 布局 | 经典表盘、自由布局 | 自由布局、触控控件 |
| 实物触控 | 无 | 可选，默认关闭 |
| [Windows 扩展桌面](VK03.md#mcvkc03-扩展-windows-桌面) | 无 | 四个方向，横竖各六档分辨率，支持 Win + P 切换和单指触摸 |
| 随系统睡眠 | 发送黑帧，背光可能保持开启 | 关闭显示，唤醒时恢复 |

实机验证中，A005 与 MCVKC03 可以同时显示不同内容。测试用的 MCVKC03 走视频端口 5，端口 6 仅做过离线验证。其他型号可能复用相同的 USB ID，请先核对实物型号。

> [!IMPORTANT]
> 前屏需要系统中已有的 64 位 `libusb0.dll` 和触摸 HID 设备 `374A:A401`。即使关闭触控，程序仍会核对 HID 描述符。程序不依赖 Myth.Cool 常驻，也不会替换 USB 驱动。卸载官方客户端时请保留显示和触摸驱动。

## 从源码构建

在 Windows 10/11 x64 上准备 Git、Node.js LTS 和 npm、Rust stable（`x86_64-pc-windows-msvc`）、Visual Studio C++ 构建工具及 Windows SDK。控制台需要 WebView2，视频播放使用 Windows Media Foundation。Windows N 版需启用媒体功能包。

默认分支 `main` 已包含双屏支持。请在 PowerShell 中运行以下命令。

```powershell
git clone https://github.com/aie1123/vk-cool-lite.git
Set-Location vk-cool-lite
npm ci
npm run build
cargo build --locked --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol --release --bin vk-cool-lite
```

构建产物为 **`src-tauri\target\release\vk-cool-lite.exe`**。将这一个文件放到固定的本地目录即可运行，无需安装或释放 FFmpeg。自选背景仍从原路径读取，请保留素材文件。

## 首次使用

1. **释放 USB 接口。** 从托盘退出 Myth.Cool、VK03 Studio 等正在控制屏幕的程序。
2. **启动控制台。** 双击 `vk-cool-lite.exe`，按 Windows 提示授予管理员权限。顶部标签读取实际设备名，底部状态栏显示所选设备和连接状态。
3. **分别启用屏幕。** 方屏可沿用经典表盘，或点击「自由布局」。前屏首次默认暂停，确认设备型号后，在对应页点击「恢复输出」。切换标签不会中断另一块屏。
4. **设置后台运行。** 关闭窗口后，程序在托盘继续运行。右上角「应用设置」里的「开机自启」默认关闭。启用后，当前用户登录 Windows 时会以管理员权限启动到托盘，恢复各屏上次的启停状态。

### 工作台

| MS USB Display · 横屏控件编辑 | Vk-Copl-08 · 方屏主题库 |
| --- | --- |
| [![横屏工作台，画布在工具栏上方](docs/workbench-wide.png)](docs/workbench-wide.png) | [![方屏工作台，左侧预览，右侧选择主题](docs/workbench-square.png)](docs/workbench-square.png) |

*使用内置主题和模拟读数演示，点击图片可查看原图。*

选择设备后，在顶部切换模式、调节亮度和暂停输出。横屏的工具在画布下方，方屏在右侧，两块屏各自记住当前工具和选中控件。底栏分别显示配置保存与 USB 推送状态。「已推送」表示设备接口已接受这一版画面。

- **主题与方案**　搜索和预览完整主题，用控件模板替换排版，或在「我的方案」管理已保存的版本。「导出此方案」使用列表里的方案，「导出当前画面」使用编辑器内容。导入后先检查，再点「应用到本屏」。
- **背景与控件**　在「背景」点「拖动取景」，松手保存，Esc 取消。进入「控件 → 添加」可按名称筛选类型。拖动、缩放或输入数值后，可用 Ctrl+Z 撤销。
- **设备与托盘**　在「设备 → 设备诊断」查看读数和驱动状态。左键单击托盘图标打开控制台，右键可分别暂停、恢复两块屏。断开副屏前会提示窗口可能移回主屏。

## 布局与监控

### 双屏内置主题

单文件版内置 [35 款自由布局主题](docs/mythcool-theme-compatibility.md)，其中 12 款带动态背景，另有 4 款带可开关的控件动效。方屏在「自由布局 → 主题与方案 → 完整主题」中选择 32 款布局，前屏在监控模式的「主题与方案 → 完整主题」中选择 3 款。重复点击当前主题会保留编辑。要载入新版布局，先在「我的方案」另存现有排版和应用绑定，再点「恢复主题默认」。

前屏《梦境》和《落英》均可绑定 5 个应用。控制台点选图标进入编辑，实物屏启用触控后点按启动。按下时高亮，滑出取消，松手后绿勾表示请求已发送，红叉表示请求失败，橙色加号表示未绑定。

![梦境主题的方屏和前屏模拟画面](docs/dreamland.png)

*《梦境》使用模拟读数。方屏是单个 CPU 三角表盘，前屏分别显示 CPU 和 GPU，右下角可以绑定五个应用。*

在「背景」中换成自己的图片、GIF 或视频，原有组件框和实时控件会保留。用「组件框不透明度」单独调整装饰层。调整取景不会移动控件。未选中的动画不会在后台解码。

### 其他布局与数据

- **经典表盘**　方屏提供 6 套内置主题，保留原有 CPU、GPU、内存和时钟分组。点击「调整控件」即可整组拖动、等比缩放，分别调节文字和底板的不透明度。
- **自由布局**　两屏都可选择图片、GIF 或视频，调整裁切、缩放和偏移，并在背景上叠加文字、进度条、指针和分段圆弧。动态背景可选 2、8、12、15 或 30 FPS。视频推荐 H.264 编码的 MP4，其他格式取决于系统解码支持。
- **组合监控**　在「主题与方案 → 控件模板 → 组合监控」套用布局，或单独添加 CPU、GPU、内存、网速、日期时间和播放器组合。用「子项与数据源」或「设置子项」调整显示名称、子项、顺序和列数。两块屏的方案独立保存。
- **网卡与网速**　上传、下载和网速组合优先显示 Windows 网卡名，例如「以太网」。自动模式选择本次采样收发总量最大的网卡，空闲时沿用上次选择。选源列表显示完整型号，可分别指定上下行网卡，也可选「所有活动网卡」查看合计。
- **正在播放**　从 Windows 媒体会话读取歌名、歌手、专辑和进度。可显示的字段取决于播放器。

### 机箱前屏的触控与快捷轮盘

在「控件」中选择「启动应用」或「快捷轮盘」。使用轮盘时先点选一个位置。点击 **「已安装应用」**，按名称搜索或切换到「商店应用」，选中图标后点击「确认绑定」。无需查找 WindowsApps 目录。也可以点「选择文件…」绑定本机可信的 EXE 或 LNK。

新建控件默认上方显示图标、下方显示名称，入口底板不透明度为 16%，可调到 0%。轮盘最多容纳 8 项，支持改名和排序。

「预览轮盘」只展示布局。要在实物屏操作，请先到「设备」勾选「启用实物屏触控」。轻点单个图标启动应用，长按轮盘后滑向目标并松手，滑回中心可取消。前屏还支持媒体键、音量和亮度控件。

「系统开关」从左到右为麦克风、扬声器、睡眠、重启、关机。前两个单击切换 Windows 默认多媒体设备的静音状态。后三个须在实物屏 **2 秒内连续轻点同一个键 3 次**，每次抬手。屏幕会提示 1/3、2/3。超时、换键或滑出会取消原计数。第三次即向 Windows 发出请求，请先保存工作。控制台预览只用于编辑。

### 把机箱前屏用作 Windows 副屏

前屏连接后，在「MS USB Display」点击「扩展桌面」。首次使用时按提示安装内置的签名虚拟显示驱动。已有 Lite 旧版两档配置时，点击「更新分辨率并连接」即可备份和扩充分辨率，无需重装驱动。

默认横向 1920×720。想在固定横装的前屏上侧着阅读长对话，可将「方向」设为 **270° · 顶部在左** 或 **90° · 顶部在右**，先试 540×1440。选中窗口后按 **Win + Shift + 左右方向键** 移入副屏。数值越小，文字越大。点击「恢复横向」即可回到上次的横屏分辨率。

保持副屏接入，按 **Win + P** 选择「仅电脑屏幕」回到监控，选择「扩展」返回桌面。要完全断开虚拟副屏，点「监控」或「断开副屏并恢复监控」并确认。桌面触摸需单独开启，详见[校准、推屏帧率上限和驱动说明](VK03.md#mcvkc03-扩展-windows-桌面)。

## 常见问题

**温度、功耗或风扇显示横线怎么办？**

在单项控件中点击「选择数据源」，组合控件使用「子项与数据源」。经典表盘的入口在「监控项」旁。手选来源离线时保留绑定，重新连接后恢复读数。

Windows 提供基础占用率、内存和网速。支持的 AMD 处理器可选装 PawnIO 读取温度和功耗。NVIDIA 和 AMD 显卡分别使用 NVML 和 ADL2。也可选用已开启共享内存的 HWiNFO 读数。具体项目取决于硬件、驱动与传感器权限。

微星 MPG X870E CARBON WIFI（MS-7E49）可通过已安装的 PawnIO 直接读取[七路主板转速](docs/ms-7e49-fan-telemetry.md)。在自由布局中打开「CPU 风扇 → 选择数据源」或「CPU 组合 → 子项与数据源」。自动优先读取 CPU_FAN1，两屏可独立指定 PUMP_SYS1 或 SYS_FAN1–5。手动来源离线显示「—」，有效零值显示「0 RPM」。Lite 不调整风扇转速或 BIOS 设置。

「CPU 频率」默认显示整体频率。选源可切换至当前最低或最高核心频率。两项使用 Windows 性能计数器对同一个采样周期内各逻辑处理器的频率做估算，再取有效值的最小值或最大值。系统报告为停放的核心不参与计算。

**前屏无法连接，如何检查？**

打开前屏「设备 → 检查接口」，或在管理员 PowerShell 中从仓库根目录运行下面的只读命令。它会检查设备、HID 描述符和系统 DLL，不向屏幕写入画面。

```powershell
& .\src-tauri\target\release\vk-cool-lite.exe --vk03-inventory 2>&1 | Out-String
```

**如何更新和备份？**

先从托盘选择「退出 VK-Cool Lite」，备份 `%LOCALAPPDATA%\VK-Cool-Lite` 和原始背景素材，再原位替换 EXE。移动程序后请检查自启路径。更新便携版无需运行卸载脚本。卸载脚本默认保留用户数据。仅在明确需要清除共享配置和导入素材时，使用 `.\uninstall.ps1 -RemoveUserData` 并输入 `REMOVE`。

方案库可以导出含背景和布局的 `.vklite` 文件，也能导入部分 VK03 Studio v1 的 `.vk03` 方案。应用目标不会随方案导出，导入后需在本机重新绑定。分享方案前请检查背景素材和手选传感器标识。

## 测试与参考

在安装了 Microsoft Edge 的 Windows 电脑上，从仓库根目录执行常规测试。

```powershell
npm ci
npm test
powershell.exe -NoProfile -File tests/installation.ps1
cargo test --locked --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol --release --lib
```

常规测试不会向实物屏写入画面。触控、应用启动和睡眠恢复采用模拟验证。请勿批量运行所有忽略的测试，其中包含实际写屏操作。界面回归与模块职责见[工作台维护说明](docs/workbench.md)，更多验证步骤见[测试说明](VK03.md#构建和离线测试)。

- 本仓库基于 [ysyms/vk-cool-lite](https://github.com/ysyms/vk-cool-lite)，采用 [MIT 许可](LICENSE)。
- 主题参考 [Myth.Cool](https://www.valkyrie.com.cn/)，由 Lite 原生控件呈现。第三方图片和字体的权利归原权利人，项目代码的 MIT 许可不涵盖这些素材。
- Windows 副屏功能内置 [Virtual Display Driver 26.12.3 x64](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3)，附带[驱动许可](src-tauri/resources/LICENSE-MttVDD.txt)和[实现与测试记录](docs/windows-secondary-display.md)。
- 机箱前屏适配参考 [VK03 Studio](https://github.com/bondwang666-k9999w11/vk03-home-panel/tree/vk03-studio)，保留[原项目许可](src-tauri/src/vk03/LICENSE-VK03.txt)。协议与实现来源见[适配依据](VK03.md#适配依据与边界)。
- 传感器组件来自 [PawnIO](https://github.com/namazso/PawnIO) 和 [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)，遵循各自的许可。
- 主板测速使用 [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/tree/0.2.12) 的原版 LpcIO 模块，见 [LGPL 许可](src-tauri/resources/LICENSE-PawnIO-Modules.txt)。
