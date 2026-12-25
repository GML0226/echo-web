// 复刻组件用的演示数据（静态）。数据分布参照 crates/echo-core/examples/demo_data，
// 每个应用按 id 稳定分配数据色（与程序的 Theme.data-color 同一规则：id mod 8）。

import type { Lang } from "../i18n";

export interface App {
  id: number;
  name: Record<Lang, string>;
  letter: string;
}

export const APPS: App[] = [
  { id: 1, name: { zh: "Visual Studio Code", en: "Visual Studio Code" }, letter: "V" },
  { id: 3, name: { zh: "Google Chrome", en: "Google Chrome" }, letter: "G" },
  { id: 5, name: { zh: "Figma", en: "Figma" }, letter: "F" },
  { id: 6, name: { zh: "微信", en: "WeChat" }, letter: "微" },
  { id: 2, name: { zh: "网易云音乐", en: "Spotify" }, letter: "S" },
  { id: 7, name: { zh: "Windows Terminal", en: "Windows Terminal" }, letter: "W" },
];
export const app = (id: number) => APPS.find((a) => a.id === id)!;
export const dataColor = (id: number) => `var(--d${((id % 8) + 8) % 8})`;

/** 逻辑日从 4:00 开始；时间用「几点几分」表示，换算成 0–1 的位置 */
const pos = (h: number, m = 0) => (h + m / 60 - 4) / 24;

/** 一天的时间色带：[应用 id, 开始, 结束]；中间的空档就是「离开」 */
export const DAY: [number, number, number][] = [
  [1, pos(9, 5), pos(10, 20)],
  [3, pos(10, 20), pos(10, 48)],
  [1, pos(10, 48), pos(12, 6)],
  [6, pos(13, 18), pos(13, 46)],
  [5, pos(13, 46), pos(15, 32)],
  [3, pos(15, 32), pos(16, 4)],
  [1, pos(16, 4), pos(18, 14)],
  [2, pos(19, 36), pos(20, 30)],
  [3, pos(20, 30), pos(21, 26)],
  [7, pos(22, 8), pos(22, 52)],
];

export function clock(p: number): string {
  const mins = Math.round(p * 24 * 60) + 4 * 60;
  const h = Math.floor(mins / 60) % 24;
  const m = mins % 60;
  return `${h}:${String(m).padStart(2, "0")}`;
}

/** 屏幕使用：日 / 周 / 月三个视图的汇总和应用排行（分钟） */
export const RANGES = {
  day: {
    total: 402,
    avg: 402,
    apps: [
      [1, 223],
      [5, 106],
      [3, 89],
      [2, 54],
      [7, 44],
    ] as [number, number][],
  },
  week: {
    total: 2809,
    avg: 401,
    apps: [
      [1, 1124],
      [3, 714],
      [5, 452],
      [6, 298],
      [2, 221],
    ] as [number, number][],
  },
  month: {
    total: 11526,
    avg: 384,
    apps: [
      [1, 4410],
      [3, 3021],
      [5, 1688],
      [6, 1302],
      [2, 1105],
    ] as [number, number][],
  },
};

/** 周视图：7 天 × 各应用分钟数（堆叠柱） */
export const WEEK: [number, number][][] = [
  [[1, 200], [3, 110], [5, 60], [6, 40]],
  [[1, 240], [3, 90], [5, 80], [6, 30], [2, 30]],
  [[1, 180], [3, 130], [5, 70], [6, 50]],
  [[1, 210], [3, 100], [5, 90], [2, 40]],
  [[1, 160], [3, 120], [5, 82], [6, 60], [2, 50]],
  [[3, 104], [6, 88], [2, 61]],
  [[1, 134], [3, 60], [5, 70], [6, 30], [2, 40]],
];

/** 月视图：31 天的热力档位（0–4），按星期对齐（第一天是周二） */
export const MONTH_OFFSET = 1;
export const MONTH: number[] = [
  3, 4, 3, 2, 1, 2, 3, 4, 4, 3, 2, 1, 0, 3, 4, 4, 3, 3, 1, 1, 2, 4, 3, 4, 3, 2, 0, 1, 3, 4, 2,
];

/** 「一天的敲击」24 根柱子（相对值） */
export const HOURS = [0, 0, 0, 0, 0, 2, 6, 18, 42, 70, 82, 64, 26, 38, 76, 88, 72, 54, 30, 22, 40, 34, 14, 4];

/**
 * ANSI 键盘主键区 + 导航区（与 crates/echo-ui/src/pages/keyboard/layout.rs 一致，不含小键盘）。
 * [x, y, w, 键帽文字, KeyboardEvent.code, 初始热度（相对）]
 */
export type KeyDef = [number, number, number, string, string, number];
const R1 = 1.25,
  R2 = 2.25,
  R3 = 3.25,
  R4 = 4.25,
  R5 = 5.25,
  NAV = 15.25;
export const KEY_W = 18.25;
export const KEY_H = 6.25;

const row = (y: number, x0: number, keys: [string, string, number][]): KeyDef[] =>
  keys.map(([label, code, heat], i) => [x0 + i, y, 1, label, code, heat]);

export const KEYS: KeyDef[] = [
  [0, 0, 1, "Esc", "Escape", 16],
  ...row(0, 2, [
    ["F1", "F1", 1],
    ["F2", "F2", 2],
    ["F3", "F3", 1],
    ["F4", "F4", 1],
  ]),
  ...row(0, 6.5, [
    ["F5", "F5", 8],
    ["F6", "F6", 1],
    ["F7", "F7", 1],
    ["F8", "F8", 1],
  ]),
  ...row(0, 11, [
    ["F9", "F9", 1],
    ["F10", "F10", 1],
    ["F11", "F11", 2],
    ["F12", "F12", 6],
  ]),
  ...row(0, NAV, [
    ["PrtSc", "PrintScreen", 2],
    ["ScrLk", "ScrollLock", 0],
    ["Pause", "Pause", 0],
  ]),
  ...row(R1, 0, [
    ["`", "Backquote", 2],
    ["1", "Digit1", 22],
    ["2", "Digit2", 20],
    ["3", "Digit3", 14],
    ["4", "Digit4", 10],
    ["5", "Digit5", 9],
    ["6", "Digit6", 8],
    ["7", "Digit7", 6],
    ["8", "Digit8", 7],
    ["9", "Digit9", 8],
    ["0", "Digit0", 12],
    ["-", "Minus", 9],
    ["=", "Equal", 6],
  ]),
  [13, R1, 2, "Backspace", "Backspace", 70],
  ...row(R1, NAV, [
    ["Ins", "Insert", 0],
    ["Home", "Home", 6],
    ["PgUp", "PageUp", 4],
  ]),
  [0, R2, 1.5, "Tab", "Tab", 18],
  ...row(R2, 1.5, [
    ["Q", "KeyQ", 6],
    ["W", "KeyW", 22],
    ["E", "KeyE", 62],
    ["R", "KeyR", 38],
    ["T", "KeyT", 44],
    ["Y", "KeyY", 26],
    ["U", "KeyU", 34],
    ["I", "KeyI", 52],
    ["O", "KeyO", 40],
    ["P", "KeyP", 18],
    ["[", "BracketLeft", 8],
    ["]", "BracketRight", 8],
  ]),
  [13.5, R2, 1.5, "\\", "Backslash", 3],
  ...row(R2, NAV, [
    ["Del", "Delete", 10],
    ["End", "End", 6],
    ["PgDn", "PageDown", 4],
  ]),
  [0, R3, 1.75, "Caps", "CapsLock", 1],
  ...row(R3, 1.75, [
    ["A", "KeyA", 48],
    ["S", "KeyS", 40],
    ["D", "KeyD", 32],
    ["F", "KeyF", 18],
    ["G", "KeyG", 22],
    ["H", "KeyH", 36],
    ["J", "KeyJ", 16],
    ["K", "KeyK", 12],
    ["L", "KeyL", 28],
    [";", "Semicolon", 10],
    ["'", "Quote", 9],
  ]),
  [12.75, R3, 2.25, "Enter", "Enter", 46],
  [0, R4, 2.25, "Shift", "ShiftLeft", 30],
  ...row(R4, 2.25, [
    ["Z", "KeyZ", 12],
    ["X", "KeyX", 8],
    ["C", "KeyC", 24],
    ["V", "KeyV", 14],
    ["B", "KeyB", 10],
    ["N", "KeyN", 44],
    ["M", "KeyM", 16],
    [",", "Comma", 14],
    [".", "Period", 16],
    ["/", "Slash", 6],
  ]),
  [12.25, R4, 2.75, "Shift", "ShiftRight", 8],
  [NAV + 1, R4, 1, "↑", "ArrowUp", 12],
  [0, R5, 1.25, "Ctrl", "ControlLeft", 42],
  [1.25, R5, 1.25, "Win", "MetaLeft", 6],
  [2.5, R5, 1.25, "Alt", "AltLeft", 10],
  [3.75, R5, 6.25, "", "Space", 96],
  [10, R5, 1.25, "Alt", "AltRight", 1],
  [11.25, R5, 1.25, "Win", "MetaRight", 0],
  [12.5, R5, 1.25, "Menu", "ContextMenu", 0],
  [13.75, R5, 1.25, "Ctrl", "ControlRight", 3],
  ...row(R5, NAV, [
    ["←", "ArrowLeft", 14],
    ["↓", "ArrowDown", 12],
    ["→", "ArrowRight", 14],
  ]),
];

export const SPACE_LABEL: Record<Lang, string> = { zh: "空格", en: "Space" };

/** 分钟 → 「6 小时 42 分」/「6 h 42 min」 */
export function duration(mins: number, lang: Lang): string {
  const h = Math.floor(mins / 60);
  const m = Math.round(mins % 60);
  if (lang === "zh") return h ? (m ? `${h} 小时 ${m} 分` : `${h} 小时`) : `${m} 分钟`;
  return h ? (m ? `${h} h ${m} min` : `${h} h`) : `${m} min`;
}
