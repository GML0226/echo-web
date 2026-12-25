// @ts-check
import { defineConfig } from "astro/config";

export default defineConfig({
  site: process.env.ECHO_SITE_URL || undefined,
  base: process.env.ECHO_SITE_BASE || "/",
  trailingSlash: "ignore",
  devToolbar: { enabled: false },
  build: { inlineStylesheets: "auto" },
  vite: {
    // 图标、插画和截图来自仓库根目录（assets/、design/），允许读取上一级目录
    server: { fs: { allow: [".."] } },
  },
});
