import type { ImageMetadata } from "astro";

// 波波插画：程序里已有的（design/illustrations-src，1254px 透明底）+ 官网专门生成的（src/assets/bobo）。
const appBobo = import.meta.glob<ImageMetadata>("../../../design/illustrations-src/bobo-*.png", {
  import: "default",
  eager: true,
});
const siteBobo = import.meta.glob<ImageMetadata>("../assets/bobo/site-*.png", { import: "default", eager: true });

export function bobo(pose: string): ImageMetadata {
  const img =
    siteBobo[`../assets/bobo/site-${pose}.png`] ?? appBobo[`../../../design/illustrations-src/bobo-${pose}.png`];
  if (!img) throw new Error(`未知的波波插画：${pose}`);
  return img;
}

// 真实截图（scripts/site-shots.ps1 生成，2 倍分辨率）
const shots = import.meta.glob<ImageMetadata>("../assets/shots/*/*.png", { import: "default", eager: true });
export function shot(mode: "light" | "dark", page: string): ImageMetadata {
  const img = shots[`../assets/shots/${mode}/${page}.png`];
  if (!img) throw new Error(`缺少截图：${mode}/${page}`);
  return img;
}

const reports = import.meta.glob<ImageMetadata>("../assets/reports/*/*.png", { import: "default", eager: true });
export function reportCard(mode: "light" | "dark", i: number): ImageMetadata {
  const img = reports[`../assets/reports/${mode}/week-${i}.png`];
  if (!img) throw new Error(`缺少报告卡片：${mode}/${i}`);
  return img;
}
