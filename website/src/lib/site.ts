import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const REPO = "https://github.com/Mystic-Stars/echo";
export const RELEASES = `${REPO}/releases`;
export const ISSUES = `${REPO}/issues`;

/** 最新正式版的安装包。只在构建时请求一次 GitHub API，页面本身不发任何请求。 */
interface Latest {
  version: string;
  url: string;
  size: number;
}

async function fetchLatest(): Promise<Latest | null> {
  if (process.env.ECHO_SITE_OFFLINE) return null;
  const token = process.env.GITHUB_TOKEN;
  try {
    const res = await fetch("https://api.github.com/repos/Mystic-Stars/echo/releases/latest", {
      headers: {
        Accept: "application/vnd.github+json",
        "User-Agent": "echo-website-build",
        ...(token ? { Authorization: `Bearer ${token}` } : {}),
      },
      signal: AbortSignal.timeout(8000),
    });
    if (!res.ok) return null;
    const json = (await res.json()) as {
      tag_name?: string;
      assets?: { name: string; browser_download_url: string; size: number }[];
    };
    const asset = json.assets?.find((a) => /^echo-setup-.+\.exe$/i.test(a.name));
    if (!json.tag_name || !asset) return null;
    return { version: json.tag_name.replace(/^v/i, ""), url: asset.browser_download_url, size: asset.size };
  } catch {
    return null;
  }
}

export const LATEST = await fetchLatest();

/** 下载按钮：直接指向最新安装包；还没有发布（或构建时离线）时退回到发布页。 */
export const DOWNLOAD = LATEST?.url ?? `${REPO}/releases/latest`;

/** 安装包大小，例如 "8.4 MB"；未知时为空串。 */
export const DOWNLOAD_SIZE = LATEST ? `${(LATEST.size / 1048576).toFixed(1)} MB` : "";

/** 版本号：优先取最新发布，否则取根目录 Cargo.toml 的 [workspace.package] version。 */
export const VERSION = LATEST?.version ?? (() => {
  try {
    const toml = readFileSync(fileURLToPath(new URL("../../../Cargo.toml", import.meta.url)), "utf8");
    return toml.match(/^version\s*=\s*"([^"]+)"/m)?.[1] ?? "0.1.0";
  } catch {
    return "0.1.0";
  }
})();

/** 为站内链接添加部署路径前缀。 */
export function url(path: string): string {
  const base = import.meta.env.BASE_URL.replace(/\/$/, "");
  return `${base}${path.startsWith("/") ? path : `/${path}`}`;
}

export const ACCENTS = ["apricot", "mint", "sky", "berry", "amber", "graphite"] as const;
export type Accent = (typeof ACCENTS)[number];
