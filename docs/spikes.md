# 技术验证结论（Spikes）

这里保留已经采用的技术方案和需要实机确认的 Windows 行为，不再单独维护原型工程。执行顺序见[路线图](ROADMAP.md)，通用回归见[验收清单](TESTING.md)。窗口、字体、Toast 和出图的视觉效果仍需实机验证，不由开发代理运行 Echo.exe。

## S1 Slint 自绘窗口

### 做法

保留系统边框（`WS_OVERLAPPEDWINDOW`），子类化 HWND，把标题栏并进客户区。这样系统阴影、边缘缩放、Aero Snap、Win11 贴靠布局都由系统提供，我们只画内容。

| 问题 | 做法 | 位置 |
| --- | --- | --- |
| 拿到 HWND 并在第一帧之前子类化 | winit 在事件循环启动后创建窗口并立即显示，中间没有回调。创建前装**线程级 CBT 钩子**（`SetWindowsHookExW(WH_CBT)`），在 `HCBT_CREATEWND` 按类名 `Echo.UI.Main` 认出主窗口后 `SetWindowSubclass`。类名由 `BackendSelector::with_winit_window_attributes_hook` 里的 `WindowAttributesExtWindows::with_class_name` 设置（只给第一个窗口）。兜底：300ms 后若仍未子类化，用 `WinitWindowAccessor::with_winit_window` + `raw_window_handle` 取 HWND，再子类化并 `SWP_FRAMECHANGED` | `src/window.rs`：`prepare` / `attributes_hook` / `cbt_proc` / `attach` |
| 去掉标题栏 | `WM_NCCALCSIZE`：先交给默认处理（左右下三边照旧），再把 `top` 恢复成原值；最大化时 `top += SM_CYSIZEFRAME + SM_CXPADDEDBORDER`（按窗口 DPI），避免内容溢出屏幕；自动隐藏的任务栏所在边留 2px | `nc_calc_size` |
| 命中测试 | `WM_NCHITTEST`：默认结果不是 HTCLIENT 就直接返回（左右下缩放边）；非最大化时顶部一条缩放边 = `HTTOP`；标题栏 40px 内：关闭 / 最小化 = HTCLIENT（Slint 处理），最大化 = `HTMAXBUTTON`（Win11 贴靠布局），其余 = `HTCAPTION`（拖动、双击最大化、右键系统菜单）。侧边栏顶部也属于可拖动区 | `hit_test` / `caption_hit`（有单测） |
| 最大化按钮的状态 | 鼠标消息不经过 Slint：`WM_NCMOUSEMOVE`（+`TrackMouseEvent(TME_LEAVE｜TME_NONCLIENT)`）/ `WM_NCMOUSELEAVE` / `WM_NCLBUTTONDOWN` / `WM_NCLBUTTONUP` 维护悬停、按下，抬起时切换最大化。状态通过 `Timer::single_shot(0)` 推给 `Chrome` 全局，避免在窗口过程里重入 Slint | `subclass_proc`、`sync_chrome` |
| 圆角、深色边框 | `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`；深色主题时 `DWMWA_USE_IMMERSIVE_DARK_MODE` | `on_created` / `set_dark_frame` |
| 最小尺寸、DPI | winit 按标准标题栏算尺寸，所以 `WM_GETMINMAXINFO` 在默认处理之后改写 `ptMinTrackSize`（960×640 逻辑像素 + 边框）；`WM_DPICHANGED` 在默认处理之后改用系统建议的矩形 | `subclass_proc` |
| 记住位置 | 退出时 `GetWindowPlacement`（工作区坐标转屏幕坐标）+ 所在显示器 DPI + 是否最大化，写 `<数据目录>\ui-state.toml`。启动时：显示器还在就按 DPI 比例换算尺寸、塞回工作区；否则鼠标所在显示器居中 1200×780。第一次 `SWP_SHOWWINDOW` 时改写 WINDOWPOS；最大化的先摆成最大化矩形，随后 `SetWindowPlacement(SW_SHOWMAXIMIZED)` 并保留还原位置 | `src/placement.rs`、`src/ui_state.rs` |
| 单实例 | 命名 Mutex `Local\Echo.UI`；已存在就 `FindWindowW("Echo.UI.Main")`（最多等 2 秒）→ 还原 → `SetForegroundWindow`，然后退出 | `src/single_instance.rs` |
| 图标 | 资源 1（`assets/app.ico`），`WM_CREATE` 后按 DPI 加载大小图标并 `WM_SETICON`；忽略别人发来的空图标 | `on_created` |

标题栏按钮 46×40，关闭悬停 `Theme.close-hover`（`#C42B1C`），按钮画在 `ui/components/nav.slint` 的 `TitleBar`。

### 人工验证清单

- [ ] 100% / 150% / 200% DPI 下：标题栏高度、按钮宽度、命中区域和画出来的一致；文字不糊。
- [ ] 两台不同 DPI 的显示器之间拖动窗口：跨过去后尺寸按比例变化、内容不错位，无闪烁的系统标题栏。
- [ ] 悬停最大化按钮：Win11 弹出贴靠布局菜单；按钮高亮同步；移开后高亮消失。
- [ ] 双击标题栏空白处最大化 / 还原；拖到屏幕顶部最大化、拖到左右半屏；Win+方向键。
- [ ] 最大化后内容不溢出屏幕（顶部按钮完整可见）；自动隐藏任务栏时最大化仍能唤出任务栏。
- [ ] 四边和四角都能拖动缩放；顶部边缘非最大化时可缩放；最小 960×640。
- [ ] 右键标题栏出现系统菜单；Alt+Space 也行。
- [ ] Win11 圆角、阴影；Win10 直角但有阴影。
- [ ] 关闭后重新打开：位置、大小、最大化状态恢复；拔掉副屏后打开：出现在主屏。
- [ ] 已经开着时再启动 Echo.exe：激活原窗口，不出现第二个。

### 风险

- CBT 钩子依赖 winit 用我们给的类名注册窗口类；若升级 slint / winit 后失效，会走 300ms 兜底（首帧可能闪一下系统标题栏），日志会有警告。
- winit 首次显示用 `SW_SHOWNOACTIVATE`，我们在显示后 `SetForegroundWindow`；若系统拒绝前台切换，窗口会在任务栏闪烁。

## S2 字体与渲染器

### 字体

- `build.rs` 扫描 `assets/fonts/*.ttf|otf|ttc`，为每个文件生成 `include_bytes!`（`$OUT_DIR/embedded_fonts.rs`）。
- 启动时 `src/fonts.rs` 用 slint 1.18 的 `slint::fontique_011::shared_collection().register_fonts(Blob, None)` 注册（需要 `unstable-fontique-011` feature）。
- 只有 **HarmonyOS Sans SC 的 Regular / Medium / Bold 三个字重都在**时才把 `Theme.font-family` 设为它，否则整套界面回退到系统的 **Microsoft YaHei UI**（避免两套字体混排）。
- 把官方字体文件放进 `assets/fonts/` 重新编译即可生效，不用改代码。
- 现状：仓库里只有拉丁版 `HarmonyOS_Sans_Regular.ttf`，不满足条件，所以**当前界面用微软雅黑 UI**。
- 数字：大数字用 `TabularNumber` 组件，逐位定宽排列（用最宽数字的宽度），不依赖字体的 `tnum` 特性，换字体也不会跳动。

**授权待办**：HarmonyOS Sans 的授权协议需要人工核对是否允许随安装包再分发、是否需要附带许可文本；确认前不要把 SC 字体文件提交进仓库。

### 渲染器

| | FemtoVG（默认） | Skia | 软件渲染 |
| --- | --- | --- | --- |
| 质量 | 抗锯齿好，阴影、圆角裁剪、变换都支持 | 最好 | 没有阴影、圆角裁剪、旋转缩放 |
| 体积 | 小（纯 Rust + OpenGL） | 大（+十几 MB） | 最小 |
| 构建 | 离线可构建 | `skia-bindings` 构建时从 GitHub **下载预编译库**，离线 / 受限网络无法构建 | 离线 |
| 内存 | 有 GL 上下文开销 | 更高 | 最低 |

结论：默认 `renderer-femtovg` + `renderer-software`。winit 后端按 FemtoVG → 软件渲染的顺序尝试，创建 GL 失败时自动回退（`try_create_window_with_fallback_renderer`）。也可用环境变量 `SLINT_BACKEND=winit-software` 强制。Skia 只保留为可选 feature（`--no-default-features --features renderer-skia,renderer-software`），**没有构建过**。

## S3 后台采集：实现与实测分开验收

- **窗口与调度**：[main.rs](../crates/echo-daemon/src/main.rs) 用隐藏的普通顶层窗口，而不是仅消息窗口，以便收到电源与任务栏重建广播。单线程同时处理窗口消息与命名管道事件。
- **计时**：[app.rs](../crates/echo-daemon/src/app.rs) 每 5 秒检查状态、约每 60 秒尝试落盘。只提交已确认的在场区间，其余保留在内存，便于判定离开后回溯。[记录状态机测试](../crates/echo-daemon/src/recorder_tests.rs)覆盖跨落盘切窗、锁屏、熄屏、暂停和睡眠中断。
- **实时读取**：界面在 [live_snapshot](../crates/echo-ui/src/ipc_client.rs) 内配合 SQLite 读快照获取后台增量，避免落盘交界处重复计数。
- **待实测**：管理员窗口、UWP、媒体播放和多屏场景按 [TESTING.md](TESTING.md) 执行；1 小时性能和 7 天稳定性结果写入 [perf.md](perf.md)。单元测试不替代实机结论。

## S4 Toast 通知（daemon）

### 做法

- **发送**：`windows` crate 的 WinRT（Toast 使用 `UI_Notifications`、`Data_Xml_Dom`，`Win32_System_WinRT` 用于 `RoInitialize`）。`ToastNotificationManager::CreateToastNotifierWithId("Echo.App")` → `XmlDocument::LoadXml` → `ToastNotification::CreateToastNotification` → `Show`。代码在 `crates/echo-daemon/src/toast.rs`。
- **AUMID**：安装包给开始菜单快捷方式写 `AppUserModelID: Echo.App`；daemon 启动时也调用 `SetCurrentProcessExplicitAppUserModelID`。
- **WinRT 初始化**：主线程 `RoInitialize(RO_INIT_MULTITHREADED)`。选 MTA 是为了让 `Show` 这类跨进程调用在主线程上同步阻塞、**不在 COM 模态循环里重入我们的窗口过程**（STA 会在调用期间分发 WM_INPUT 等消息）。初始化、创建 notifier、发送的所有错误都只记日志（`daemon.log`），不影响采集。
- **插画**：Toast 的 `appLogoOverride` 只接受磁盘路径。`include_bytes!` 嵌入 4 张 @1x 插画（bobo-tea / bobo-blanket / bobo-celebrate / bobo-wave，共约 110 KB），启动时释放到 `%LOCALAPPDATA%\Echo\cache\`（已存在且大小一致就跳过）。文案里的其他插画名按 `toast::art_for` 映射到这 4 张。
- **按钮 = 协议激活**：Toast 根节点 `launch="echo://open/home" activationType="protocol"`，按钮 `activationType="protocol" arguments="echo://..."`，「好的 / 知道了」用 `activationType="system" arguments="dismiss"`。安装包在 `HKCU\Software\Classes\echo` 注册 URL 协议 → `"{app}\Echo.exe" "%1"`（卸载时删除）。这样不需要 COM 激活器（`INotificationActivationCallback` + CLSID 注册），daemon 也不用常驻回调。
- **URI 约定**（`echo_core::ipc::uri::EchoUri` 负责解析 / 生成）：`echo://open/<page>`（home / screen / achievements / report/weekly …）、`echo://snooze/<sedentary|eye|late_night>?minutes=10`。Echo.exe 收到 snooze 后用管道发 `Request::Snooze { kind, minutes }` 给 daemon，然后退出。
- 同类 Toast 用同一个 `Tag`（`sedentary` / `eye` / 成就 id …），`Group = "echo"`，通知中心里新的替换旧的。
- **S4 时的构建体积**：release `EchoDaemon.exe` 2,109,440 字节（2.01 MB，之前 1.75 MB；增加的约 280 KB 中 110 KB 是嵌入的插画，其余是 WinRT 绑定和提醒 / 仪式逻辑），低于 3 MB 目标。

### 为什么必须安装后才能看到 Toast

未打包（非 MSIX）的桌面程序发 Toast 时，Windows 用 AUMID 去开始菜单里找**带同一 AUMID 的快捷方式**，以此确定通知的应用名、图标和设置项。找不到时 `CreateToastNotifierWithId` / `Show` 往往**不报错，但什么也不显示**（有的系统版本返回 `0x80070490`）。所以直接 `cargo run` 的 daemon 看不到 Toast；协议激活也依赖安装包写入的 `echo` 协议键。验证必须用安装包装好之后进行。

### 免打扰

`SHQueryUserNotificationState`：`QUNS_BUSY` / `QUNS_RUNNING_D3D_FULL_SCREEN` / `QUNS_APP` 视为全屏，`QUNS_PRESENTATION_MODE` 视为演示，`QUNS_QUIET_TIME` 视为专注；交给 `ReminderState` 推迟。系统「专注助手 / 勿扰」没有可靠的公开 API（只有未公开的 WNF 状态），**不读取**；Windows 在专注 / 勿扰时本来就不会弹 Toast 横幅（直接进通知中心），代价是这条提醒不会在专注结束后补弹。

### 人工验证清单（需安装后）

- [ ] 安装后首次启动：日志无「创建 ToastNotifier 失败」；`%LOCALAPPDATA%\Echo\cache\` 有 4 张 PNG；弹出欢迎卡片（`Echo.exe --card welcome`），同时收到「解锁成就：初次回响」Toast（左侧是撒花波波）。
- [ ] 把 `[reminders.sedentary] minutes` 改成 1，`ReloadConfig`：约 1 分钟后弹「歇一会儿吧」Toast，左侧是捧茶波波，有「稍后提醒」「好的」两个按钮。
- [ ] 点「稍后提醒」：启动 Echo.exe（参数 `echo://snooze/sedentary?minutes=10`），daemon 日志「10 分钟后再提醒：sedentary」，10 分钟后（在场时）再弹一次。点「好的」：Toast 收起，不启动任何程序。
- [ ] 点 Toast 本身：启动 Echo.exe，参数 `echo://open/home`。
- [ ] 通知中心里同类提醒只保留最新一条；Toast 应用名显示「Echo」、图标为 app 图标。
- [ ] 全屏播放视频 / PPT 放映时到点：不弹，日志「免打扰中，推迟提醒」；退出全屏后（`max_defer_minutes` 内）补弹。
- [ ] 开启系统「勿扰」：到点不弹横幅，提醒出现在通知中心。
- [ ] 卸载后 `HKCU\Software\Classes\echo` 被删除。

## S5 离屏出图（报告分享图）

Slint 的 `set_platform` 每个进程只能调用一次。主窗口使用 winit，出图因此在新进程内使用软件渲染平台。实现见 [report/render.rs](../crates/echo-ui/src/pages/report/render.rs)。

```text
Echo.exe --render-report <week|month|year> <期间> <out.png> [--dark] [--accent <预设>] [--index <序号>]
```

- 期间：周报传那一周的周一 `2026-11-30`（任意一天都会对齐到周一），月报 `2026-11`，年度 `2026`；`--accent` 取 `apricot / mint / sky / berry / amber / graphite`；`--index` 只出第几张（从 0 开始），不传则整组。
- `main()` 第一件事就是检查 `--render-report`（`render::run_if_requested`），在单实例锁、winit 后端之前，所以主界面开着时也能出图；日志写 `render` 前缀的文件。退出码：0 成功、1 参数错误、2 没有数据、3 渲染 / 写文件失败。
- 平台：`RenderPlatform` 实现 `slint::platform::Platform`，`create_window_adapter` 返回同一个 `MinimalSoftwareWindow`（`RepaintBufferType::NewBuffer`）；`duration_since_start` 加了一个可拨动的偏移，截图前往后拨 10 秒再 `update_timers_and_animations()`，保证数字滚动、图表生长都停在终值（同时 `Theme.reduce-motion = true`）。
- 字体：`set_platform` 之后调用同一个 `fonts::register()`，再把返回的家族写进出图组件自己的 `Theme.font-family`，与界面一致。
- 组件：`ReportRenderWindow`（`ui/pages/report.slint`，从 `app.slint` 导出）竖排同一套 `ReportCard`（`ui/components/report-card.slint`），四周和卡片之间留 24；数据由子进程自己查库（`data::load`，与界面共用），不经过命令行传递。
- 尺寸：逻辑 408 × (24 + N × 664)，派发 `WindowEvent::ScaleFactorChanged { scale_factor: 2.0 }` 后 `set_size(LogicalSize)`，即 @2x：单张 816×1376，周报整组（8 张）816×10 672。
- 编码：`take_snapshot()` 得到 RGBA，去掉 alpha 存 RGB PNG（`png` 0.18，slint 的图片解码本来就依赖它，不增加体积），写 pHYs = 144 DPI。
- 整组导出成**一张长图**而不是每张一个文件：手机上看 / 分享长图更顺手，一次保存一个文件也更好管理；单张用卡片上悬停出现的「保存这张」。
- 主进程：`IFileSaveDialog`（windows-sys 没有 COM 方法封装，按 vtable 手写 SetFileTypes / SetOptions / SetFileName / Show / GetResult）选保存位置 → 后台线程启动子进程（`CREATE_NO_WINDOW`，最多等 60 秒）→ 回到界面线程给出低调提示和「打开所在文件夹」（`explorer /select,"路径"`）。
- 软件渲染器限制的应对：卡片不用阴影、不用圆角裁剪，层次只靠 surface / surface-2 底色和 1px 描边。

**待用户验证**：开发代理按约定不运行 Echo.exe，PNG 实际效果（字体、颜色、波波和 SVG 图标的清晰度）见 `docs/TESTING.md`「报告」一节。

## S6 仪式卡片小窗（`Echo.exe --card`）

### 做法（`crates/echo-ui/src/card/win.rs`）

- **圆角和阴影用 DWM，不用透明窗口自绘**。winit 照常创建带 `WS_CAPTION` 的窗口，CBT 钩子按类名 `Echo.UI.Card` 在创建时子类化，`WM_NCCALCSIZE` 返回 0 把非客户区全部去掉：DWM 照常画阴影，Win11 再设 `DWMWCP_ROUND` 得到系统圆角，`DWMWA_BORDER_COLOR` 设成 `Theme.border`。
  - 不选透明窗口：软件渲染回退时（softbuffer）不支持 alpha，会出现黑边；阴影留出的透明边距还会挡住桌面点击。
  - 代价：Win11 的 DWM 圆角半径固定约 8px（不是设计稿的 16）；Win10 是直角 + 系统阴影。
- 不抢焦点、不进任务栏：`with_active(false)`、`WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`、`WM_MOUSEACTIVATE → MA_NOACTIVATE`、所有位置变化都加 `SWP_NOACTIVATE`；置顶用 Slint `always-on-top` + `HWND_TOPMOST`。
- 位置：主显示器工作区右下角，边距 20 逻辑像素，按 `GetDpiForMonitor` 换算；尺寸 / 位置在 `WM_WINDOWPOSCHANGING` 里强制（winit 按带标题栏的样式算出的外框尺寸不对）。
- 动画：`WS_EX_LAYERED` + `SetLayeredWindowAttributes(LWA_ALPHA)` 淡入 250ms、同时上移 16px（系统关闭动画效果时不位移），8 秒后淡出 200ms 并退出；悬停（`WM_MOUSEMOVE` + `TME_LEAVE`）时暂停计时。
- 单张卡片：命名 Mutex `Local\Echo.UI.Card`，已有卡片时新进程直接退出；不占主窗口的 `Local\Echo.UI`。
- 点卡片 / 按钮打开主窗口：`AllowSetForegroundWindow(ASFW_ANY)` 后启动 `Echo.exe echo://open/<page>`；已有主窗口时由新进程用 `WM_COPYDATA`（`dwData = "ECOP"`，≤ 64 字节的 `[a-z0-9/_-]` 页面名）转发给它（`src/protocol.rs`）。

### 人工验证清单

- [ ] 100% / 150% / 200% DPI 主显示器：卡片 360×420 逻辑像素，贴右下角工作区（任务栏在底部 / 右侧 / 自动隐藏都试）。
- [ ] Win11 圆角 + 阴影 + 细边框；Win10 有阴影；软件渲染（`SLINT_BACKEND=winit-software`）下内容正常。
- [ ] 出现时不抢焦点（正在打字的窗口不失去焦点），任务栏和 Alt+Tab 里没有它；点击按钮也不激活。
- [ ] 淡入上移顺滑；悬停时不自动收起，移开后继续计时；GL 下分层窗口的透明度正常（无黑框、无闪烁）。
