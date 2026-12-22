# MCVKC03 作为 Windows 触摸副屏

用户操作见[扩展桌面与触摸校准](../VK03.md#mcvkc03-扩展-windows-桌面)。本功能只用于 MCVKC03，不接管 A005 或 UU 远程的 GameViewer 显示适配器。

## 当前实现与 Windows 11 实测

- [驱动安装](../src-tauri/src/vk03/driver.rs)将 [MttVDD 26.12.3 x64](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3) 签名包和许可嵌入单 EXE。首次确认后在临时目录解包，用系统 PnPUtil 加入驱动库。已安装检查在实机通过。首次安装测试用真实压缩包和隔离目录模拟驱动库写入，未重复安装。原始 ZIP 的 SHA-256 为 `9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066`。
- [显示会话](../src-tauri/src/vk03/desktop.rs)用 SwDeviceCreate 创建临时软件设备。每次取帧核对显示器的 PnP 父设备、桌面位置与主屏标志，仅读取目标的 GDI 设备上下文。通过 ChangeDisplaySettingsExW 测试并临时应用所选尺寸。横向先缩放至 960×360，纵向先缩放至 360×960，按实际比例绘制指针后再旋转成同一份 960×360 预览和推屏帧。最后的 USB 编码继续处理面板自身的安装方向。
- **方向与分辨率**　四个方向和六种等比尺寸共 24 种组合通过离线画面检查。Windows 枚举了全部 12 个宽高组合，逐项执行 `CDS_TEST` 均成功。实机 270° 时画面顶部在左，副屏为 540×1440、60 Hz，随后也确认横向 1280×480 可用。旧版 `desktop.json` 中的横向选择与帧率会保留，横竖屏分别记忆长边。
- [投影状态](../src-tauri/src/vk03/mod.rs)跟随系统活动路径。用 Windows DisplaySwitch 的 `/internal` 和 `/extend` 验证 Win + P 对应的模式，活动屏幕数为 2 → 1 → 2，虚拟适配器始终在线。恢复后副屏为 1920×720、60 Hz，主屏保持 2560×1440、260 Hz。Lite 的断开按钮会关闭软件设备句柄，Win + P 此后无法单独唤回前屏。
- [触摸输入](../src-tauri/src/vk03/pointer.rs)优先核对 A401 的 Windows 指针设备及绑定范围。测试机只枚举到虚拟触控设备，使用单指转发。三点校准只验证坐标方向与落点，随后才启用 InjectTouchInput。先把触点换算为固定横装面板上的归一化坐标 `(y / 4096, 1 - x / 4096)`，再按桌面转角逆向换算并加上副屏原点。单触点初始化使用编号 0，编号 1 在测试机首次按下时会返回错误 87。实物点按在原版 1920×720 副屏中央测试区收到一对 Windows `PT_TOUCH` 按下与抬起事件。四方向的触点映射和旋转后的投影状态恢复已做离线测试，尚未实测竖屏点按和竖屏 Win + P 往返。多指操作未启用。
- **刷新策略**　动态画面最高 15、24 或 30 FPS。比较原始位图后才分配并转换变化帧。静止 750 毫秒后每 200 毫秒检查一次，未变化时复用上次图像，每秒左右重发一次。Windows 的显示模式刷新率与 USB 实际送帧率分别计算。

### 首版验证

- Windows 11 上使用 [Virtual Display Driver 26.12.3 x64](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3)。在虚拟副屏中央交替绘制白、黑色块，成功从该屏读回纯白和纯黑像素。撤销后活动桌面回到测试前状态。
- 初版完全跳过静止帧，实测曾在 53 秒没有传输后报 USB 写入错误 `-116`，显示线程随后撤销虚拟屏。首版修复时将变化帧上限设为 15 帧/秒，静止时约每秒发送一帧。
- [实机回归测试](../src-tauri/src/vk03/mod.rs) `desktop_stays_active_and_returns_to_monitoring` 在独立配置副本下运行。110 秒内前屏保持扩展桌面，包含静止和动态画面，水冷屏保持连接。主动停止后验证监控继续推送、配置未改动。该测试会写入两块实物屏，只应在确认设备空闲后单独运行。

## 初期调研记录

下文保留接入前的硬件检查、原始设计选项和验证计划。实际行为以上面的实现和实测记录为准。

### 接入前的只读检查与代码依据

| 检查 | 结果 | 对方案的影响 |
| --- | --- | --- |
| Windows 11 活动桌面、PnP 设备和驱动 | 当前只有一个活动桌面。前屏 `MS USB Display` 的 `345F:9132 / MI_03` 接口使用 libusb0。另有 GameViewer 虚拟显示适配器，未发现已激活的第二屏 | 目前 Windows 没有可供前屏使用的桌面。未确认 GameViewer 支持第三方控制、独立取帧和所需分辨率，不把它当作依赖 |
| `374A:A401` 触摸 HID 的预解析数据 | 顶层集合为触摸屏 `0x0D/0x04`。32 字节输入报告声明 5 组触点状态、编号和 X/Y，坐标逻辑范围为 0–4096，另有触点计数字段。最大触点数的 Feature 字段上限为 5 | 描述符提供了多点数据结构，未读取实际最大触点数，未验证五指输入。触摸与 USB 视频接口的设备容器 ID 不同 |
| `GetPointerDevices` 与 `GetRawInputDeviceInfoW` 交叉核对 | 当前列出的 10 点触控设备路径为 `VIRTUAL_DIGITIZER`，无法与 `374A:A401` 对应 | 不能据此认定前屏支持 10 点、已经可以控制主屏或能被系统自动绑定到副屏 |
| [前屏线程](../src-tauri/src/vk03/mod.rs#L428-L443)和 [USB 编码](../src-tauri/src/vk03/protocol.rs#L188-L266) | 当前画布为 960×360 RGBA，端口 5 编码时顺时针旋转到 360×960，输出 UYVY 4:2:2 | 可在同一发送线程中切换帧来源，保留现有方向和颜色处理 |
| [触点解析](../src-tauri/src/vk03/touch.rs#L56-L71)和[手势分发](../src-tauri/src/vk03/touch.rs#L192-L285) | 当前只用首个触点，将两个轴交换并反转其中一轴，超过 4095 的值会丢弃 | 须实测边缘是否会报告 4096。画面旋转和触摸坐标要分别校准，不能把现有手势解析直接当作多点输入 |

### 显示与安装

- **微软文档**　[间接显示驱动 IDD](https://learn.microsoft.com/en-us/windows-hardware/drivers/display/indirect-display-driver-model-overview) 在会话 0 运行，通过 UMDF 和 IddCx 报告显示器和支持的模式，接收 DirectX 桌面帧。[官方示例](https://github.com/microsoft/Windows-driver-samples/tree/main/video/IndirectDisplay) 包含软件设备和取帧流程，未实现 USB 推屏。
- **建议**　为副屏单独创建软件设备，保留现有 USB 驱动。IDD 把最新帧交给 Lite，由 Lite 在桌面帧与监控画布间二选一，复用旋转、颜色转换和 USB 发送，避免两个程序争用接口。先测 [目标模式](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/iddcx/nc-iddcx-evt_idd_cx_monitor_query_target_modes) 960×360 能否被系统采用。若不行，再试同宽高比的较高分辨率缩放输出，并检查文字可读性和触点。
- **部署边界**　按 [Driver Store](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/driver-store) 的要求，驱动包需有 INF、相关文件及可信签名的目录文件。通过 [SwDeviceCreate](https://learn.microsoft.com/en-us/windows/win32/api/swdevice/nf-swdevice-swdevicecreate) 枚举软件设备需管理员权限。建议把驱动作为副屏模式的可选安装项，普通监控仍用单 EXE。关闭软件设备句柄可在[按句柄管理生命周期](https://learn.microsoft.com/en-us/windows/win32/api/swdevice/nf-swdevice-swdeviceclose)时触发移除，驱动包仍留在系统中。

### 软件开关与 Win+P

[Win+P](https://support.microsoft.com/en-us/windows/how-to-use-multiple-monitors-in-windows-329c6962-5a4d-b481-7baa-bec9671f728a) 提供仅电脑屏幕、复制、扩展、仅第二屏幕四种整体投影模式。建议区分两个状态。

1. **前屏是否接入 Windows**　软件开关让 IDD 报告[连接](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/iddcx/nf-iddcx-iddcxmonitorarrival)或[断开](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/iddcx/nf-iddcx-iddcxmonitordeparture)。断开后，Win+P 无法单独唤回这块屏。若希望用 Win+P 来回切换，应保持接入，在前屏路径停用时恢复仪表盘，重新激活时恢复桌面。此行为需实测。
2. **前屏是否正在显示桌面**　通过[连接时返回的适配器 LUID 和目标 ID](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/iddcx/ns-iddcx-idarg_out_monitorarrival)匹配 [QueryDisplayConfig](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig) 的活动路径。若提供只切前屏的按钮，应保留其他活动路径和模式，用 [SetDisplayConfig](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setdisplayconfig) 先验证再应用并回读，失败时回退。直接请求 `SDC_TOPOLOGY_EXTEND` 可能恢复整套旧布局。

建议在「MS USB Display」页增加默认关闭的「Windows 副屏」开关。下表是计划行为，切换依据为系统实际启用的前屏路径。

| 开关与系统状态 | 前屏画面 | 触摸处理 |
| --- | --- | --- |
| 开关关闭 | 撤销虚拟显示目标，恢复原监控布局 | 确认没有主屏误触后，按原设置使用本地控件 |
| 开关开启，Win+P 选择「扩展」且前屏路径已激活 | 显示扩展桌面，允许拖入窗口 | 暂停轮盘和快捷动作，验证绑定后启用桌面触摸 |
| 开关开启，Win+P 选择「仅电脑屏幕」且前屏路径已停用 | 保留接入状态，恢复原监控布局 | 结束桌面触点，检查系统映射后恢复本地控件 |

Win+P 会影响其他显示器，不能给它添加 Lite 的专属选项。首版不主动请求「复制」或「仅第二屏幕」。前者有宽高比差异，后者可能关闭主屏。如果用户自行切换，仍应以系统实际路径为准，避免活动桌面被监控画面遮住。

### 触摸与误触

- **系统识别**　[触控 HID 规范](https://learn.microsoft.com/en-us/windows-hardware/design/component-guidelines/touchscreen-required-hid-top-level-collections) 还要求触点和最大接触数等报告。仅看 `0x0D/0x04` 或打开设备查询属性不能证明能读触点，Windows 对[标准触摸集合使用独占访问](https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/hid-architecture)。
- **原生映射优先**　[微软的匹配规则](https://learn.microsoft.com/en-us/windows-hardware/design/component-guidelines/digitizer-display-mapping)区分内外屏。多外屏按容器 ID 匹配，匹配失败可能落到主屏。可测试让 IDD 的 [MonitorContainerId](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/iddcx/ns-iddcx-iddcx_monitor_info) 与已确认属于前屏的触摸设备共享有效且唯一的容器 ID。多内屏还依赖 ACPI 物理位置。`IsIntegrated` [描述触摸层是否集成](https://learn.microsoft.com/en-us/uwp/api/windows.devices.input.pointerdevice.isintegrated)，单凭此值无法保证自动匹配成功。若映射错误，可尝试「控制面板 → 硬件和声音 → Tablet PC 设置 → 设置」手动指定。
- **先确认设备身份**　用 [GetPointerDevices](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getpointerdevices) 枚举系统指针设备，核对是否对应机箱屏的物理 HID。若只发现虚拟触控设备，它的触点数和映射都不能证明前屏支持原生多点。确认身份后检查 [POINTER_DEVICE_INFO.monitor](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-pointer_device_info) 指向的显示器。[ScreenRect](https://learn.microsoft.com/en-us/uwp/api/windows.devices.input.pointerdevice.screenrect) 使用设备独立像素。
- **验证开关两端**　验证四角、拖动、缩放、睡眠恢复与拔插。尤其要验证切回仪表盘时触控是否回落主屏。关闭 Lite 手势只能停止应用动作，无法保证系统停止响应。
- **避免重复输入**　副屏工作时停用轮盘和快捷动作。仅在确认能单独取得触点且没有原生输入冲突时，才考虑 [InjectTouchInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-injecttouchinput) 模拟当前会话桌面内的触摸。它不能修正原始设备的映射。

### 验证顺序和性能预算

1. **先验证桌面**　先只传画面，验证系统能枚举、扩展并拖入窗口，主屏分辨率和刷新率保持原值，水冷屏持续更新。先测 960×360，若无法采用再测 1920×720 缩到 960×360。检查常用窗口的最小高度、细字和有色文字的可读性。
2. **再验证触摸**　确认前屏设备身份和输入路径。检查中心、四角、拖动、抬手、双指，以及副屏位于主屏左侧、不同缩放比例等情况。切回监控时验证主屏不收到点击、快捷动作只触发一次。不能排除误触时不开放桌面触摸。
3. **验证退出和恢复**　测试 Win+P 往返、睡眠唤醒、USB 拔插、程序正常退出和异常中断。切换时释放触点，断线时撤销不可见的显示目标，重连后重新核对目标身份。保留原布局和水冷屏状态。
4. **最后测开销**　按[端口 5 每帧编码](../src-tauri/src/vk03/protocol.rs#L240-L266)计算，完整帧为 960 × 360 × 2 + 16 = 691,216 字节。连续传输 15 或 30 帧/秒分别约为 10.37 或 20.74 MB/s，不含额外控制传输和 USB 协议开销。先从 15 帧/秒试起，只保留最新帧，静态桌面降低发送频率，再测 30 帧/秒。对比监控与扩展模式的 CPU、GPU、游戏帧时间和触摸延迟。以上是带宽估算，实际帧率和延迟待测。
