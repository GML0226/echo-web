# 网站统计（Echo Web Time）

> 目标：在 Echo 里看到「今天 / 本周 / 本月在哪些网站上花了多久」，思路参照 Tai Sentry，但数据只在本机、
> 默认关闭、与屏幕总时长分开统计。

## 组成

| 部分 | 位置 | 作用 |
| --- | --- | --- |
| 浏览器扩展 | `WebExtensions/Echo/` | 只统计焦点窗口的活动标签页；切页即结算、停留每 60 秒分片、断线补发、随 Echo 暂停 |
| 本机接收 | `crates/echo-daemon/src/web.rs` | 独立线程承载 WebSocket，只监听 `127.0.0.1`；主线程校验、去重、批量落盘并回 ack |
| 纯逻辑 | `crates/echo-core/src/web.rs` | URL 清洗、消息解析、时长聚合 |
| 存储 | `web_span`（schema v3） | 一条记录 = 一次页面停留片段 |
| 界面 | `crates/echo-ui/src/pages/web.rs` + `ui/pages/web.slint` | 侧边栏「网站」页：总时长、域名排行、时间分布、页面明细 |

## 数据口径

- 网页时长是**浏览器应用时长的子集**，单独展示，**不叠加**到「屏幕使用」总时长里，避免重复计数。
- 同一**主域名**下的子域名合并统计（`cn.bing.com`、`mail.google.com` 分别归到 `bing.com`、`google.com`）；
  页面明细仍保留原始路径。主域名按常见二级后缀保守判断，不依赖外部公共后缀列表。
- 时区与「一天的起点」（默认 4:00）沿用 Echo 的既有设置；跨日界线或整点的片段按实际重叠秒数切分。
- 只保存 `http` / `https` 页面；URL 去掉 `userinfo`、`query`、`fragment`；标题可在设置里关闭保存。
- 单条片段最长 6 小时，未来时间超过 5 分钟的片段会被丢弃（挡住异常时钟和伪造数据）。
- 网站图标由 Chrome/Edge 扩展通过浏览器 `_favicon` 接口读取 32px PNG，按主域名缓存在 `web_icon`；
  Firefox 没有该接口，显示主域名首字母占位。
- 界面支持日 / 周 / 月切换和前后翻页，与「屏幕使用」共用同一套日期逻辑。

## 配置（`config.toml`）

```toml
[web]
enabled = false          # 默认关闭；设置 → 记录 → 网站统计 打开
port = 19808             # 只监听 127.0.0.1
token = ""               # 可选共享令牌，扩展 hello 里携带
store_titles = true      # 关闭后只存域名 / 路径 / 时长
excluded_domains = []    # 支持 *.example.com
allowlist_enabled = false
allowed_domains = []
```

## 兼容

- 新协议：`ws://127.0.0.1:<port>/echo-web`，见 [扩展 README](../WebExtensions/Echo/README.md)。
- 旧 Tai Sentry：同一端口路径 `/TaiWebSentry`，负载 `{Url, Title, Duration, ActiveTime}`；按内容生成稳定 ID 去重。
  旧插件写死 `8908`，与 Tai 同端口冲突，仅作过渡。

## 云构建

`.github/workflows/echo-web-build.yml`：推送 `main` 或手动触发，在 `windows-latest` 上运行
`cargo test -p echo-core`、扩展测试，再用 Inno Setup 打包，产物含安装包、两个 exe 和
`Echo-Web-Time-chrome.zip` / `Echo-Web-Time-firefox.zip`，在 Actions 页面下载 Artifacts 即可，本地无需安装 Rust / VS。

## 已知限制

- 本分支关闭了上游自动更新（`echo_core::update::DISABLE_UPSTREAM_UPDATE`），避免官方安装包覆盖网站统计功能；
  升级请从自己的仓库重新下载产物。
- 扩展的「5 分钟无输入算离开」会让纯视频页面暂停计时。
- 私有窗口默认不运行扩展；浏览器内部页面不统计。
- 单浏览器多窗口：只统计有焦点的那个窗口里的活动标签页。
