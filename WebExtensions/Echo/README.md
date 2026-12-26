# Echo Web Time

Echo 自有的浏览器网页时间统计扩展，把「你正在浏览的网页」这段数据补进 Echo 的数字生活日记。

它只统计**焦点浏览器窗口里的当前活动标签页**的停留时间，清洗掉 URL 里的隐私部分后，通过本机 WebSocket 发到 `EchoDaemon`。

- Chrome / Edge：Manifest V3（service worker），`minimum_chrome_version` 116。
- Firefox：Manifest V2（`persistent: true` 常驻后台），`strict_min_version` 142。
- 无任何 npm 依赖，只用浏览器扩展 API 与 Node 24 内置的 `node:test`。

---

## 功能

- **只统计焦点标签页**：焦点、活动标签页和页面变化时立即检查。只在统计网页时每 15 秒复核一次，用于按分钟结算和识别休眠。失焦或暂停时停止定期查询。
- **切换即结算**：切标签页 / 窗口失焦 / 跳到非 http(s) 页面时，立即结算当前页；`duration = floor((now - start) / 1000)`，只有 `> 0` 才产生记录。
- **停留也分片**：同一页面一直停留时，每 60 秒结算一片并立刻续接下一片，下一片起点 = 上一片起点 + `duration × 1000`，不丢秒。
- **同页改标题不重置**：页面身份按**原始 URL**比较；同一页面标题变了只更新标题，计时继续。
- **防休眠误计**：若距上次检查超过 20 秒（`STALL_MS`），先把当前页结算到上次检查时刻，丢弃休眠区间，再按新状态处理。
- **三种暂停**：服务端暂停（`sleep` / `hello_ack state=sleep` / `error`）、离开电脑（5 分钟无输入）、断线离线暂停（连续 5 次重连失败）。任一条件满足即暂停并结算；全部解除后立即重新检查标签页。
- **可靠投递**：每条记录先写入待发队列并持久化到 `storage.local`，再发送。收到 `ack` 后按 `eventId` 移除；重连后和每 20 秒心跳时重发未确认的记录（每批最多 50 条）。待发上限 2000 条，超限丢最旧。
- **重启可恢复**：service worker 重启或浏览器重开后，从 `storage.local` 恢复 `clientId`、设置与待发队列并自动重连。
- **未授权保护**：服务端返回 `error: unauthorized` 时停止重连并暂停，直到用户在 popup 保存新设置后才重连，不无限打扰。
- **站点资料**：Chrome/Edge 从浏览器缓存读取真实图标，首次连接最多从已打开的标签页补齐 16 个。授权后从活动页的站点名称标记识别站名，Firefox 也可读取标签页已经选中的图标。Echo 按主域名展示站点资料，历史时长和页面标题可以直接复用。
- **Privacy by design**：发送前只保留 `scheme://host[:port]/path`，去掉 userinfo、query、`#` 片段；只统计 `http/https`；标题去首尾空白并截断到 300 字符。

---

## 与 Tai Sentry 统计思路的对应

本扩展只是对齐 Tai Sentry（[Planshit/Tai](https://github.com/Planshit/Tai)）**允许统计焦点标签页时间**的这套思路，代码为自行编写，未复制其品牌、文案或图标。

| Tai 的做法 | 本扩展对应实现 |
| --- | --- |
| 只统计焦点浏览器窗口的活动标签页 | `tabs.onActivated` / `tabs.onUpdated` / `windows.onFocusChanged` 触发检查，计时期间每 15 秒复核焦点窗口和活动标签 |
| 切换标签/页面即结算 | `shared/tracker.js` 状态机：切换原始 URL 或失焦时 `settleAt()` |
| 同一页面持续停留时按分钟切分 | 每 60s `rolloverAt()`，下一片接上一片，不丢秒 |
| 断线重连并补发 | 待发队列持久化，重连后和心跳时分批补发，服务端按 `eventId` 去重 |
| 处理服务端 sleep / wake | 解析纯文本 `"sleep"` / `"wake"` 与 `{"type":"sleep"}` / `{"type":"wake"}` / `hello_ack.state` |
| WebSocket 分片协议（60 秒片段） | `{type:"page", eventId, url, title, startTs, duration}`，文字帧 JSON |
| 空输入的纯视频页会因空闲而暂停（侧路方案已知限制） | 保留该行为，并在下方「已知限制」说明 |

---

## 目录结构

```
WebExtensions/Echo/
├── manifest 源码 / 可加载产物
│   ├── chrome/                 ← Chrome / Edge 可直接「加载已解压的扩展」
│   │   ├── manifest.json       （手写 MV3 源码）
│   │   ├── background.js       （手写：MV3 service worker）
│   │   ├── popup.html/.css/.js （构建时从 popup/ 同步）
│   │   ├── shared/*.js         （构建时从 shared/ 同步）
│   │   └── icons/icon*.png     （构建时从 icons/ 同步）
│   └── firefox/                ← Firefox 可直接「加载临时附加组件」
│       ├── manifest.json       （手写 MV2 源码）
│       ├── background.js       （构建时从 chrome/background.js 同步，两份内容一致）
│       ├── popup.html/.css/.js （构建时从 popup/ 同步）
│       ├── shared/*.js         （构建时从 shared/ 同步）
│       └── icons/icon*.png     （构建时从 icons/ 同步）
├── shared/                     ← 跨端共享源码（唯一真源）
│   ├── protocol.js             URL 清洗、标题截断、设置、hello/ping、批次、服务端帧解析、待发队列清洗
│   ├── tracker.js              纯逻辑计时状态机（可在 Node 中单测）
│   ├── ext-api.js              Chrome 回调式 / Firefox Promise 式扩展 API 适配
│   └── site-name.js            授权后读取活动网页的站点名称标记
├── popup/                      ← popup 源码（唯一真源）
│   └── popup.html / popup.css / popup.js
├── icons/                      ← 扩展图标（唯一真源，16/32/48/128 PNG）
├── scripts/
│   └── build.mjs               同步 shared/popup/icons 到 chrome/ firefox/，并校验 manifest/图标/文件完整性
├── tests/
│   ├── tracker.test.mjs        计时状态机单测
│   ├── protocol.test.mjs       协议/URL 清洗/设置校验单测
│   ├── ext-api.test.mjs        跨浏览器 API 适配单测（模拟 chrome/browser）
│   ├── background.test.mjs     background 集成测试（vm + FakeWebSocket + 假时钟）
│   └── index.js                让 `node --test tests/` 在 Node 24 下也能跑（见下）
└── README.md
```

**源码与产物的关系**：`shared/`、`popup/`、`icons/` 是唯一真源；`chrome/` 与 `firefox/` 是可直接加载的运行目录，其中除 `manifest.json` 与 `chrome/background.js` 外的文件都是 `scripts/build.mjs` 生成/同步的副本。改了真源后重新运行构建即可。

**图标来源**：从 Echo 仓库的品牌资源 `assets/app.ico`（波波应用图标）导出，16/32/48 用原图自带帧，128 由 256 帧 Lanczos 缩放，均保留透明背景，符合 Manifest 要求的 PNG。

---

## 如何加载

### Chrome / Edge（Manifest V3）

1. 打开 `chrome://extensions`（Edge 为 `edge://extensions`）。
2. 打开右上角「开发者模式」。
3. 点「加载已解压的扩展程序」，选择 **`WebExtensions/Echo/chrome`** 目录。
4. 扩展后台会立即尝试连接 `ws://127.0.0.1:19808/echo-web`。确保 EchoDaemon 已运行。

### Firefox（Manifest V2）

1. 地址栏打开 `about:debugging#/runtime/this-firefox`。
2. 点「临时载入附加组件…」，选择 **`WebExtensions/Echo/firefox/manifest.json`**。
3. 临时加载的扩展在重启 Firefox 后会消失；如需长期使用，请自行打包签名。

> 两个目录都是**纯解压目录**，无需联网安装，也没有外部依赖。加载前建议先跑一次 `node scripts/build.mjs` 确认产物最新、校验通过。

---

## Popup 设置

工具栏点扩展图标打开 popup：

- **显示区**：当前状态（圆点 + 文字，如「已连接 / 已暂停 / 离开电脑 / 等待服务 / 未授权」）、正在统计的页面标题与域名、待发送条数。
- **端口**：数字，默认 `19808`，范围 1–65535。
- **访问令牌**：密码输入框，可留空。
- **离开电脑自动暂停**：勾选后启用空闲检测（5 分钟无输入即暂停），默认勾选。
- **保存并重连**：校验后持久化到 `chrome.storage.local`，并让后台立即用新设置重连。
- **恢复默认**：一键回到默认设置（端口 19808、空令牌、空闲暂停开启）。
- **识别网站名称**：点击「授权识别」允许扩展读取活动页的站点元数据。授权也可在弹窗中取消。

设置持久化结构（`chrome.storage.local`）：

```json
{ "port": 19808, "token": "", "idlePause": true }
```

（实际存放在 `echoWebTime.settings` 键下。）

popup 遵循 MV3 CSP：**不含内联脚本、不含内联事件**，全部逻辑在 `popup.js`；`popup.html` 只按顺序加载 `shared/ext-api.js` 与 `popup.js`。

---

## 协议字段（与 EchoDaemon 一致）

默认连接 `ws://127.0.0.1:19808/echo-web`（端口与 token 可在 popup 配置；地址固定回环，token 不会进入 URL）。仅文本帧 JSON。

**客户端 → 服务端**

1. hello（连上后立即发送）
   ```json
   {"type":"hello","protocol":1,"version":"1.0.2","clientId":"<uuid>","browser":"Chrome|Edge|Firefox","token":"<可选，未配置时为空串>"}
   ```
2. ping（每 20 秒一次；服务端不回 pong 也不断线）
   ```json
   {"type":"ping","ts":1700000000000}
   ```
3. page（单片，60 秒或切页结算）
   ```json
   {"type":"page","eventId":"<uuid>","url":"https://example.com/path","title":"页面标题","startTs":1700000000,"duration":60}
   ```
4. events（批量重发/补发，一次最多 50 条 page）
   ```json
   {"type":"events","events":[ {page 对象}, ... ]}
   ```
5. icons（网站图标，每个主域名一次；可选）
   ```json
   {"type":"icons","icons":[{"domain":"example.com","png":"<base64 PNG>"}]}
   ```
6. site_name（服务端在握手中声明 `siteNames: true` 且用户授权后发送）
   ```json
   {"type":"site_name","host":"www.example.com","name":"示例网站"}
   ```

`startTs` 为 Unix **秒**，`duration` 为正整数**秒**；`url` 为清洗后的地址；`title` 已去首尾空白并截断到 300 字符。

**服务端 → 客户端**

- `{"type":"hello_ack","protocol":1,"server":"EchoDaemon","state":"active"|"sleep","tokenOk":true,"siteNames":true}`
- `{"type":"ack","eventIds":["..."],"discarded":false}`（`discarded:true` 表示服务端已丢弃，客户端同样从待发队列移除）
- `{"type":"pong","ts":...}`
- 纯文本 `"sleep"` / `"wake"`（Tai Sentry 兼容），也兼容 `{"type":"sleep"}` / `{"type":"wake"}`
- `{"type":"error","code":"unauthorized"}`：停止重连并暂停，保存新设置后再重连

**重发与去重**：断线重连后立即补发待发队列，每次心跳重发未确认事件。服务端按 `eventId` 去重。

---

## 隐私边界

- 只统计**焦点浏览器窗口的活动标签页**，后台标签页、其他窗口不计时。
- URL 在发送前自行清洗：只保留 `scheme://host[:port]/path`，**去掉 userinfo、query、`#` 片段**；只统计 `http/https` 页面。
- 站名识别只读取网页头部的站点名称标记。统计数据、站名和图标仅发往本机 `127.0.0.1` 的 EchoDaemon。
- Firefox 需要时会从标签页选中的图标地址读取图片，读取时省略 Cookie 和来源地址。
- 待发记录保存在本地 `chrome.storage.local`，发送成功后由 `ack` 清除。

---

## 已知限制

- **没有原生窗口（Windows 级）能力**：只能看到浏览器的活动标签页，无法像桌面侧那样知道系统级前台窗口；统计的是「浏览器里正在看的网页」。
- **无输入的纯视频页会被空闲暂停**：`idlePause` 开启时，长时间不碰键鼠的纯视频/挂机网页会在 5 分钟后被判定为离开电脑而暂停。这是旁路/扩展方案相对原生方案的已知限制；如果不需要该行为，可在 popup 关闭「离开电脑自动暂停」。
- **私有窗口默认不运行**：浏览器默认不允许扩展在无痕/隐私窗口运行，本扩展未申请相关开关，私有窗口内不计时。
- **内部页面不统计**：`chrome://`、`edge://`、`about:`、`file://`、扩展页等非 http/https 页面直接忽略。
- **MV3 service worker 可被回收**：连接断开后先尝试快速重连，连续失败后改为大约每分钟重试一次。Chrome/Edge 的 `alarms` 权限用于唤醒被回收的后台并重连。
- **同一浏览器的多个标签页无法精确区分「真正在看」的那一个**——只能以浏览器报告的 active tab 为准。

---

## 测试与构建

```bash
# 运行全部测试（在 WebExtensions/Echo 目录下）
node --test tests/

# 或直接跑单个测试文件
node --test tests/tracker.test.mjs
node --test tests/protocol.test.mjs
node --test tests/ext-api.test.mjs
node --test tests/background.test.mjs

# 语法检查（任选所有 JS）
node --check shared/tracker.js
node --check shared/protocol.js
node --check shared/ext-api.js
node --check chrome/background.js
node --check chrome/popup.js

# 构建：同步 shared/popup/icons 到 chrome/ 与 firefox/，并校验 manifest/图标/文件完整性
node scripts/build.mjs

# 只校验现有 chrome/ 与 firefox/（不写文件）
node scripts/build.mjs --check
```

> **关于 `node --test tests/`**：Node 24 会把位置参数当成文件/glob 解析，直接传目录不会递归展开，会报 `Cannot find module .../tests`。为兼容题目要求的命令，`tests/index.js` 用 `require()` 依次引入各 `.test.mjs`，于是 `node --test tests/` 会解析到 `tests/index.js` 并注册全部用例（Node 24 支持 require 同步 ESM）。在扩展根目录直接 `node --test`（不带参数）走默认发现，也能跑全部用例。

测试覆盖：60 秒分片连续不丢秒、切页结算、同 URL 改标题不重置、非 http 忽略、服务端/idle/离线三种暂停与恢复、20 秒挂起缺口不误计、query 不进发送 URL、URL 清洗与标题截断、设置校验、hello/ping/ack/sleep/wake 解析、批次 ≤50、待发上限 2000、以及 background 的握手/重连失败计数/未授权/重启恢复等集成行为。
