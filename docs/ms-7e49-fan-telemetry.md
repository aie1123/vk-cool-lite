# 微星 MPG X870E CARBON WIFI（MS-7E49）风扇转速

**Lite 已支持通过 PawnIO 读取 MS-7E49 的七路风扇转速。** 在自由布局中点选「CPU 风扇 → 选择数据源」或「CPU 组合 → 子项与数据源」。自动模式优先使用 CPU_FAN1，原生读数缺失时沿用已有的 HWiNFO CPU 风扇来源。每个控件均可单独指定接口。显卡风扇仍按原有路径采集。

## 为什么会显示横线

旧版仅在 HWiNFO 共享内存中寻找名称含 CPU 的 RPM 项。测试机上没有该共享区，Windows 的 `Win32_Fan`、`CIM_Tachometer` 与 `CIM_NumericSensor` 也没有实例。普通进程访问 PawnIO 返回 `0x80070005`。使用管理员权限和现有的 PawnIO 2.2.0 驱动后，Lite 采样器连续五次成功取得七路读数。此结果验证了采集路径，具体接线仍以实物为准。

首次打开选源页时请等待一到两个刷新周期。手动绑定离线时保留原选择，显示「—」。`0 RPM` 表示接口报告零转速，可能是空接、停转或没有测速信号。自动选择不会用水泵或机箱风扇代替 CPU_FAN1，也不会用其他值覆盖有效零值。

## 主板与通道

[微星官方规格](https://www.msi.cn/Motherboard/MPG-X870E-CARBON-WIFI/Specification)与[手册第 19–20 页](https://download.msi.com/archive/mnu_exe/mb/MPGX870ECARBONWIFI_English.pdf#page=19)列出 Nuvoton NCT6687-R 和七个独立四针接口。[第 53 页](https://download.msi.com/archive/mnu_exe/mb/MPGX870ECARBONWIFI_English.pdf#page=53)标注每个接口第 3 脚为测速信号。泵口也可连接普通风扇，因此界面应保留接口原名。

| 主板接口 | LibreHardwareMonitor 索引 | RPM 起始寄存器 |
| --- | ---: | --- |
| CPU_FAN1 | 0 | `0x140` |
| PUMP_SYS1 | 1 | `0x142` |
| SYS_FAN1 | 10 | `0x15E` |
| SYS_FAN2 | 11 | `0x15C` |
| SYS_FAN3 | 12 | `0x15A` |
| SYS_FAN4 | 13 | `0x158` |
| SYS_FAN5 | 14 | `0x156` |

表中索引和地址来自 LibreHardwareMonitor（LHM）的[风扇名称表](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L656-L673)与[转速寄存器表](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L631-L647)。Linux 社区驱动也[列出 MS-7E49](https://github.com/Fred78290/nct6687d/blob/master/nct6687.c#L518)，[七路映射](https://github.com/Fred78290/nct6687d/blob/master/nct6687.c#L353-L361)与 LHM 一致。该驱动参考了 LHM，因此这两份源码只证明实现一致。

另有一个 [JAF_2 组合接口](https://download.msi.com/archive/mnu_exe/mb/MPGX870ECARBONWIFI_English.pdf#page=57)，第 5 脚为测速信号。LHM 的 EZ-Connect 候选地址为 `0x146`。这个接口与通用表中的芯片组、SYS_FAN6、SYS_FAN7 都不计入上面七路。未确认实物接线时，建议先隐藏这些额外项。

## 同型号公开报告的离线核对

以下数据全部来自另一台 MS-7E49 的 [2024 年 12 月 LHM 报告](https://github.com/user-attachments/files/18222063/LibreHardwareMonitor.Report.txt)及其[原始讨论](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1488#issuecomment-2558467078)。该报告使用早期版本，其风扇列表索引与当前源码不同。按接口名称匹配，取寄存器转储中的两个字节，以高字节乘 256 加低字节计算。

| 接口 | 原始字节 | 换算 RPM | 报告当前 RPM | 报告最小至最大 RPM |
| --- | --- | ---: | ---: | ---: |
| CPU_FAN1 | `02 64` | 612 | 612 | 610–684 |
| PUMP_SYS1 | `07 14` | 1812 | 1801 | 1767–1846 |
| SYS_FAN1 | `02 21` | 545 | 543 | 540–551 |
| SYS_FAN2 | `00 C4` | 196 | 202 | 186–241 |
| SYS_FAN3 | `00 00` | 0 | 0 | 0–0 |
| SYS_FAN4 | `00 C4` | 196 | 196 | 193–199 |
| SYS_FAN5 | `00 CA` | 202 | 202 | 199–205 |

七路结果均落在报告对应通道的采样区间内，四路和当前值相同。转储与当前值未说明是否同步，且部分通道区间重叠，因此这项检查只能支持换算方式与映射的合理性。报告中的 `Chip Id` 字段为 `0xFFFF`，不能用它确认硬件 ID。Lite 在本机另行核验芯片 ID 与监控地址。

## 接入与限制

1. [主板采集器](../src-tauri/src/pawnio/board_fans.rs)使用 [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12) 原版签名模块 `LpcIO.bin`，与 AMD 温度和功耗模块分开。沿用已安装的 PawnIO 驱动。模块内嵌于程序，大小 18,076 字节，SHA-256 为 `B3896A1CAB0D808FCA31FE2EBCAE045D59DAC690DA87B17C858BB8DA357EB45E`。[模块源码](https://github.com/namazso/PawnIO.Modules/tree/0.2.12)和[许可文本](../src-tauri/resources/LICENSE-PawnIO-Modules.txt)可供核对。
2. 仅在 x64、主板厂商和完整型号匹配时尝试连接。核验芯片标识 `0xD592`、逻辑设备启用状态、基址 `0x0A20` 和监控状态。选择逻辑设备和寄存器页后恢复原逻辑设备并释放页。未启用监控、监控地址不符或权限不足时停止本次读取。
3. 双屏与预览共用[每秒更新一次的快照](../src-tauri/src/lib.rs)。仅在布局或编辑器需要时请求采样。后台线程按[模块文档](https://github.com/namazso/PawnIO.Modules/blob/0.2.12/LpcIO.p#L126-L165)使用 ISA 互斥锁，等待上限 800 毫秒。总线或页短时忙时可以复用不足 3 秒的有效样本，硬件错误立即作废。无请求 3 秒后释放设备句柄，线程休眠。
4. [数据源](../src-tauri/src/telemetry/sensors.rs)使用稳定的接口 ID，归入 CPU 风扇项。两个屏幕可分别指定来源。其他型号仍可使用 HWiNFO 共享内存，即使芯片相同也不会套用本表。

## 硬件核对依据

- 按[主板完整型号](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/Identification.cs#L710-L711)和[芯片 ID 与修订号](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs#L407-L427)共同识别。LHM 对微星 X870 系列的 `0xD5 / 0x92` 使用 NCT6687DR 分支。旧板可能报告同一编号，套用旧表会影响机箱风扇识别。
- LHM [复核运行时基址](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs#L472-L522)，再用 [Nuvoton eSIO 接口](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs#L788-L805)读取芯片内部寄存器。每路取连续两个字节，[高位在前，合并后即为 RPM](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L1093-L1131)。
- [LHM 的初始化](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c1b6a530f7f29ed8a9028639184ef9ddc02e038f/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L653-L658)可能写入 `0x180`。Lite 跳过该写入，不改变 PWM、DC、风扇曲线或 BIOS 设置。若无法得到可信读数，保留缺失提示。
- [同型号用户反馈](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1488#issuecomment-2558467078)和[已合并的支持补丁](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1644)表明有成功先例。另有[同型号反馈](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1688#issuecomment-3862830961)说明 Fan Control 的控制项与转速标签可能不同。建议用 BIOS 的 Hardware Monitor 对照接口，保留手动选源。空接、未回传测速信号和风扇停转都可能导致零读数，单看转速无法断定接线。
