import { en } from "./en";
import { zh, type Dict } from "./zh";

export type Lang = "zh" | "en";
export const dicts: Record<Lang, Dict> = { zh, en };
export type { Dict };

/** 简单的模板替换：fmt("{a} 和 {b}", { a: 1, b: 2 }) */
export function fmt(s: string, vars: Record<string, string | number>): string {
  return s.replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? `{${k}}`));
}
