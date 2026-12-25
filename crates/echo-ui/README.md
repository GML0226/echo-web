# echo-ui（Echo.exe）

Slint 界面进程。按需启动，关闭窗口即退出；统计查询使用只读连接，设置写 `config.toml` 后通知 daemon。写库例外见[技术架构](../../docs/ARCHITECTURE.md)。

```bash
cargo build -p echo-ui                          # 调试构建
cargo clippy -p echo-ui --all-targets -- -D warnings
cargo test -p echo-ui
cargo build --release -p echo-ui                # target/release/Echo.exe（单文件，资源全部编译进去）
```

渲染器 feature：默认 `renderer-femtovg` + `renderer-software`（GL 失败自动回退软件渲染）；可选 `renderer-skia`（构建时要联网下载，见 `docs/spikes.md` S2）。运行时可用 `SLINT_BACKEND=winit-software` 强制软件渲染。

## 目录

```
build.rs              编译 .slint（图片全部嵌入）、生成字体表、嵌入图标 + manifest（PerMonitorV2 / 长路径 / UTF-8）
res/echo.manifest
ui/theme.slint        Theme（全部 token）+ Layout（窗口宽度、两列 / 三列）
ui/router.slint       Page 枚举 + Router 全局
ui/components.slint   组件库总入口（页面只 import 它）
ui/components/*.slint 各组件
ui/pages/<page>.slint 每页一个文件：export global <Page>Data + export component <Page>Page
ui/app.slint          AppWindow：侧边栏、标题栏、页面切换、快捷键
src/main.rs           启动流程
src/app.rs            AppCtx（共享上下文）
src/pages/<page>.rs   每页一个模块：pub fn setup(ui: &AppWindow, ctx: &Rc<AppCtx>)
src/window.rs         自绘标题栏（子类化、命中测试、圆角）      ← 页面开发者不用碰
src/placement.rs      窗口位置保存 / 恢复
src/theme.rs          强调色、深浅色、系统「动画效果」
src/fonts.rs          嵌入字体注册（HarmonyOS Sans SC 齐全才用，否则微软雅黑 UI）
```

## 页面开发约定（可以并行开发，互不冲突）

以「屏幕使用」为例，从下列入口开始：

1. `ui/pages/screen.slint`
   - 在 `ui/pages/screen-data.slint` 的 `export global ScreenData { ... }` 里加属性和回调（数据从 Rust 进来，交互通过回调出去）。
   - `ScreenPage` 里用 `ScreenData.xxx` 渲染；外层是 `ScrollView`，第一个子元素是 `PageHeader`。
   - `in property <bool> active` 表示页面是否在前台，用它暂停动画（如 `Bobo { idle-animation: root.active; }`）。
2. `src/pages/screen.rs`
   - `setup` 里设初值、挂 `ScreenData` 的回调；耗时查询放在 `ctx.on_page_shown(|page| ...)` 里，页面切到前台时再做。
   - 查数据库：`ctx.with_db(|db| ...)`，返回 `None` 表示还没有数据库（显示空状态）。
   - 改设置：`ctx.update_config(|cfg| ...)`（自动保存并通知 daemon）。
   - 设置页控制命令通过 `ctx.pipe.enqueue` 排队，避免在界面线程等待管道。配置写入成功后自动合并待发的重载通知，窗口关闭后由 `ctx.pipe.finish()` 等待队列处理完毕。
   - 周期查询放在各页面的工作线程。需要合并实时增量时参考 [ipc_client::live_snapshot](src/ipc_client.rs)。

全局名称：`HomeData` / `ScreenData` / `KeyboardData` / `NotificationsData` / `SettingsData` / `ReportData` / `AchievementData`；`Page::{Home, Screen, Keyboard, Notifications, Settings, Report, Achievements}`；`Router.go(Page.xxx)` 跳页。新加全局要在 `ui/app.slint` 里 export，Rust 才能访问。

硬性规则：

- 不写字面色值、字号、圆角、时长，一律用 `Theme.*`（颜色只能出现在 `theme.slint`）。
- 只有波波可以弹跳；界面动画用 `Theme.ease`，位移动画时长用 `Theme.move-*`（系统关闭动画时为 0）。
- 图片、图标用 `@image-url`（编译进 exe）；图标走 `Icons.<名字>`，新图标先放 `assets/icons/` 再在 `icons.slint` 登记。
- 应用颜色用 `Theme.data-color(app-id)`（Rust 侧 `theme::data_color_index`），保证同一应用在所有图表里同色。

## 组件

| 组件 | 用途 / 主要属性 |
| --- | --- |
| `Label` | 文本，`style: Theme.body`（display / title / heading / body / body-strong / caption） |
| `Icon` | `source: Icons.xxx`、`size`、`color` |
| `Divider` / `VDivider` | 1px 分割线 |
| `FocusRing` / `KeyboardFocus` | 只在键盘聚焦时显示的焦点环；`activated()`（空格 / 回车）、`arrow(delta)` |
| `Button` | `text`、`icon`、`kind: ButtonKind.primary / secondary / text / danger`、`enabled`、`tooltip`、`clicked()` |
| `IconButton` | 方形图标按钮，`checked`、`tooltip` |
| `Switch` | `checked`、`toggled(bool)`，150ms |
| `SegmentedControl` | `items: ["日", "周"]`、`current-index`、`changed(int)`，滑块 200ms |
| `Dropdown` | `items`、`current-index`、`placeholder`、`selected(int)` |
| `Card` | `title`、`action-text` + `action-clicked()`、`compact`、`flat`（无框分区），内部竖排子元素 |
| `ProgressBar` | `value`（0–1）、`color` |
| `Chip` | `text`、`icon`、`tone: ChipTone.*` |
| `Keycap` | 键帽样式的按键名 |
| `Tooltip` | 放在任意元素里：`Tooltip { text: "..."; active: area.has-hover; }`，300ms 延迟、反色 |
| `ScrollView` | 页面滚动容器，自带竖排布局；`spacing`、`inset-top/bottom/x`、`max-content-width`；6px 滚动条只在悬停 / 滚动时出现 |
| `PageHeader` | 页面标题 `title` + `subtitle`，二级页提供 `back-label` 与 `back()`，右侧可放子元素 |
| `TabularNumber` | 大数字：`value`、`decimals`、`group-thousands`、`style`；逐位定宽，变化时 400ms 滚动 |
| `Bobo` | `pose: BoboPose.*`、`size`、`idle-animation`（4–6 秒眨眼）、`interactive`（点击弹跳） |
| `EmptyState` | 波波 + 标题 + 说明 + 可选按钮（`action-text` / `action()`） |
| `SkeletonBlock` | 骨架屏占位块：首次加载时按真实版式摆放，轻微呼吸（减少动画时静止）；放在 `surface-2` 底上时设 `on-muted` |
| `NavItem` / `TitleBar` | 侧边栏项（`motion: NavMotion.*` 悬停微动效）、标题栏（框架内部使用）；选中底色是侧边栏共享的滑动指示块 |

## 大数据量下的绘制

- 主页与日视图共用 [TimelineTrack](ui/components/timeline.slint)。[Rust](src/pages/timeline.rs) 根据物理宽度生成一行像素，Slint 拉伸到色带高度。时间段按起点排序、互不重叠，供二分查找悬停提示。数据变化时替换整个模型，保证缓存的图像随之更新。
- 展开的应用表按行高计算可见范围，上下各多绘制两行。所有行保留键盘和无障碍入口。设置和通知页共用的应用选择器在后台查询最近使用时间，只创建一屏和一行缓冲区的控件。
- 图表的入场进度由页面驱动，柱高和横条宽度从当前比例直接计算。仅当数据比例改变时单独插值，避免在入场或调整窗口大小时逐帧重新启动过渡。

## 导航与调试

- `Ctrl+1…4` 切换主页面，`Ctrl+,` 打开设置。主导航固定为 64 个逻辑像素，悬停可查看页面名与快捷键。设置分类栏常驻，右侧内容独立滚动。
- 页面根据 `Layout.content-width` 布局。扣除侧栏、分隔线和页边距后不足 880 时，`Layout.compact` 为 true。
- 在「设置 → 开发者」打开本次会话的调试工具。可刷新后台与数据库状态、复制诊断摘要、打开日志或数据目录、显示布局尺寸、模拟减少动态效果、模拟今天的日期（`src/clock.rs`，提前验收年度回响和节日彩蛋，只影响界面进程和它启动的出图子进程）、预览成就动画。关闭开发者模式会撤销临时预览。复制内容不包括路径、应用名或使用记录。

调试构建支持离屏截图。建议将 `ECHO_DATA_DIR` 指向测试目录。以下命令输出深色小窗口截图。

```powershell
.\target\debug\Echo.exe --snapshot target\ui-preview --size 960x640 --dark --pages settings,settings-record,settings-privacy,settings-about,developer
```

报告长图可以直接离屏导出（`--long`；不带它是卡片竖排，`--index N` 是单张卡片）。`ECHO_CLOCK_OFFSET`（秒）可以模拟日期：

```powershell
.\target\debug\Echo.exe --render-report week 2026-12-01 target\week.png --long
```

## 体积

安装版体积与工作集统一记录在[性能记录](../../docs/perf.md)，以同一版本的发布构建为准。
