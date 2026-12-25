# Echo 官网

Astro 静态站点，默认部署到域名根目录。使用 Node.js 24 和 pnpm 10，在 `website/` 下运行以下命令。

```powershell
pnpm install
pnpm dev      # http://localhost:4321/
pnpm build    # 输出到 dist/
```

## EdgeOne Makers

导入完整仓库，将项目根目录设为仓库根目录。平台会读取 [edgeone.json](../edgeone.json)，在 `website/` 安装依赖并构建，发布 `website/dist`。如果手动上传，只上传构建后的 `website/dist` 目录内容。

绑定正式域名后，可在平台环境变量中设置 `ECHO_SITE_URL`（例如 `https://echo.example.com`，不含路径）并重新构建。未设置时，canonical 使用站内路径，省略需要完整网址的 hreflang 和 og:url。

根目录部署无需设置 `ECHO_SITE_BASE`。子目录部署时可设为 `/echo`，GitHub Pages 的[工作流](../.github/workflows/site.yml)已单独配置该前缀和域名。

## 维护

- 中文在 `/`，英文在 `/en/`；文案只写在 `src/i18n/zh.ts` / `en.ts`（英文字典的类型由中文推导，缺 key 会报错）。
- 设计 token 在 `src/styles/tokens.css`，与程序的 `crates/echo-ui/ui/theme.slint` 一一对应；组件里不写字面色值。
- 真实截图和周报卡片由 `scripts/site-shots.ps1` 用演示数据生成（`src/assets/shots/`、`src/assets/reports/`）。
- 官网专用的波波插画在 `src/assets/bobo/`，prompt 在 `design/prompts/site-*.txt`；其余插画直接读 `design/illustrations-src/`。
- 页面不发任何网络请求、不接统计、不用第三方字体或 CDN。
- 下载链接、版本号和安装包大小在**构建时**从 GitHub Releases 的 latest 读取（`src/lib/site.ts`）；还没有发布或离线时退回到发布页和 `Cargo.toml` 的版本。设 `ECHO_SITE_OFFLINE=1` 可跳过请求。正式发版后 release 工作流会自动重新部署 GitHub Pages。EdgeOne 需要重新构建才能更新下载信息。
- 地址后加 `?still` 会跳过所有入场动画，方便截图检查。
