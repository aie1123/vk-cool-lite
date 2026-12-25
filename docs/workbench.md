# 双屏工作台维护说明

## 设备和编辑行为

顶部标签选择编辑对象。方屏可切换经典表盘和自由布局，横屏可切换监控和扩展桌面。底部状态栏区分配置落盘与设备接受画面，预览图本身不能证明 USB 发送成功。

| 功能 | 入口 | 行为 |
| --- | --- | --- |
| 浏览、恢复主题 | 主题与方案 → 完整主题 | 按名称、编号或动效筛选，确认后应用到本屏。再次点击当前主题保留编辑。 |
| 只换控件 | 主题与方案 → 控件模板 | 保留个人素材。背景已有内置装饰时，应用前可以选择是否保留。 |
| 备份、分享 | 另存方案、主题与方案 → 我的方案 | 新增默认不覆盖。「导出此方案」取选中快照，「导出当前画面」取编辑中的画面。导入先入库。 |
| 取景 | 背景 → 拖动取景 | 用素材尺寸计算可移动范围。按下后展示裁切草稿，松手提交一次，Esc 撤销拖动。 |
| 选取和编辑 | 控件 → 添加 | 按分类或名称找控件。选层后修改位置、外观和数据源。方屏不提供触控类控件。 |
| 设备及应用 | 设备 → 设备诊断、右上角应用设置 | 诊断可查看传感器提示，前屏还会检查虚拟显示驱动。安装和开机自启均需用户操作。 |
| 扩展桌面 | 横屏模式栏 | 断开或暂停前先确认。Win + P 选「仅电脑屏幕」保留待命副屏，选「扩展」可返回。 |
| 托盘 | 左键打开、右键菜单 | 两块屏单独暂停或恢复。退出程序释放连接，并撤销临时副屏。 |

## 改动入口

- [页面骨架](../index.html)、[主题变量](../src/tokens.css)、[工作台](../src/workbench.js)和[通用布局](../src/workbench.css)负责导航、添加控件与诊断。横屏画布在上，方屏画布在左。工具内容在自己的区域滚动。
- [经典模式](../src/main.js)和[分组编辑](../src/classic.js)保留 CPU、GPU、内存和时钟四组。编辑经典媒体失败时恢复上次成功配置。
- [自由布局会话](../src/vk03.js)在换屏前等待写入。每块屏有独立的工具位置、选中层和撤销历史。事件归属和拖动收尾分别见 [editorInput](../src/editorInput.js) 和 [editorCanvas](../src/editorCanvas.js)。
- [主题](../src/themeGallery.js)、[模板](../src/templates.js)、[方案库](../src/projects.js)、[取景](../src/framing.js)及[桌面](../src/desktopControls.js)分别处理自己的动作。异步结果必须与发起请求的设备和当前编辑版本一致才可应用。
- [采样和方屏发送](../src-tauri/src/runtime.rs)由不同线程负责。监控只保留最新快照，方屏 USB 传输不占用合成器锁。前屏通过[独立工作线程](../src-tauri/src/vk03/output.rs)持有 USB 和虚拟桌面会话。触控有效区域随成功提交的画面切换。
- [经典设置](../src-tauri/src/classic_settings.rs)先准备素材再发布配置。[方案库](../src-tauri/src/vk03/projects.rs)在覆盖或删除时校验读取版本。[方屏写入事务](../src-tauri/src/vk03/projects/square.rs)协调经典和自由布局两个文件。若存在未完成的事务，重启时检查两边的内容再恢复。

## 回归验证

Windows x64 需要 Microsoft Edge、Node.js、Rust 和项目所需 Windows 编译环境。浏览器测试使用锁定版本的 Playwright Core 启动 Edge，读取本地生产构建，模拟 Tauri 命令。

```powershell
npm ci
npm test
cargo test --manifest-path src-tauri/Cargo.toml --locked --features tauri/custom-protocol --release --lib
powershell.exe -NoProfile -File tests/installation.ps1
pwsh -NoProfile -File tests/installation.ps1
```

[编辑器](../tests/editor.cjs)、[输入和历史](../tests/interaction.cjs)、[工作台](../tests/workbench.cjs)共同覆盖切屏、焦点、取消、失败回读、导出目标、主题异步切换、设备状态和缩放。安装卸载用[内存模拟](../tests/installation.ps1)，没有 PowerShell 7 时可单独运行 Windows PowerShell 版本。禁止在无人确认的设备上批量运行 Rust 忽略项，部分会实际推屏。

性能对比应分别记录两版的亮度、素材、帧率上限和窗口状态。建议每组预热 30 秒，采集 90 秒，重复三轮。进程树应包含 WebView2，CPU 按整机归一。有效发送帧率由 USB 成功提交次数计算，另列相邻提交间隔的第 95 百分位，以及每份采样首次送达的延迟。扩展桌面静止时会降频并发送保活帧，需注明内容是否持续变化。
