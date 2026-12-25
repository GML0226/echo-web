// 全站交互：主题、强调色、分段控件、弹出层、移动端菜单、入场动画、数字滚动、语言提示。
// 不发任何网络请求；偏好只存 localStorage。

const root = document.documentElement;
const reduce = matchMedia("(prefers-reduced-motion: reduce)");
const darkQuery = matchMedia("(prefers-color-scheme: dark)");

function store(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* 隐私模式下写不进去也没关系 */
  }
}
function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

// ---------------------------------------------------------------- 分段控件的滑块

export function syncSeg(seg: Element) {
  const thumb = seg.querySelector<HTMLElement>(":scope > .seg-thumb");
  const on = seg.querySelector<HTMLElement>(':scope > button[aria-pressed="true"]');
  if (!thumb || !on) return;
  thumb.style.width = `${on.offsetWidth}px`;
  thumb.style.transform = `translateX(${on.offsetLeft - 3}px)`;
}
function syncAllSegs() {
  document.querySelectorAll(".seg").forEach(syncSeg);
}
(window as unknown as { echoSyncSeg: typeof syncSeg }).echoSyncSeg = syncSeg;

// ---------------------------------------------------------------- 主题

let toastTimer = 0;
function applyTheme(pref: string, announce: boolean) {
  const wasDark = root.dataset.theme === "dark";
  const dark = pref === "dark" || (pref === "system" && darkQuery.matches);
  root.dataset.themePref = pref;
  root.dataset.theme = dark ? "dark" : "light";
  document.querySelectorAll<HTMLButtonElement>("[data-set-theme]").forEach((b) => {
    b.setAttribute("aria-pressed", String(b.dataset.setTheme === pref));
  });
  syncAllSegs();
  if (announce && wasDark !== dark) showThemeToast(dark);
  window.dispatchEvent(new CustomEvent("echo:theme", { detail: { dark } }));
}

function showThemeToast(dark: boolean) {
  const toast = document.querySelector<HTMLElement>("[data-theme-toast]");
  const text = toast?.querySelector<HTMLElement>(".toast-text");
  if (!toast || !text) return;
  text.textContent = (dark ? text.dataset.dark : text.dataset.light) ?? "";
  toast.hidden = true;
  void toast.offsetWidth; // 重新触发入场动画
  toast.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.hidden = true), 2400);
}

document.addEventListener("click", (e) => {
  const t = (e.target as Element).closest<HTMLElement>("[data-set-theme]");
  if (!t) return;
  const pref = t.dataset.setTheme ?? "system";
  store("echo-theme", pref);
  applyTheme(pref, true);
});
darkQuery.addEventListener("change", () => {
  if ((root.dataset.themePref ?? "system") === "system") applyTheme("system", true);
});

// ---------------------------------------------------------------- 强调色

function applyAccent(accent: string) {
  root.dataset.accent = accent;
  document.querySelectorAll<HTMLButtonElement>("[data-set-accent]").forEach((b) => {
    b.setAttribute("aria-pressed", String(b.dataset.setAccent === accent));
  });
  window.dispatchEvent(new CustomEvent("echo:accent", { detail: { accent } }));
}
document.addEventListener("click", (e) => {
  const t = (e.target as Element).closest<HTMLElement>("[data-set-accent]");
  if (!t?.dataset.setAccent) return;
  store("echo-accent", t.dataset.setAccent);
  applyAccent(t.dataset.setAccent);
});

applyTheme(root.dataset.themePref ?? read("echo-theme") ?? "system", false);
applyAccent(root.dataset.accent ?? "apricot");

// ---------------------------------------------------------------- 弹出层（强调色）

document.querySelectorAll<HTMLElement>("[data-pop]").forEach((wrap) => {
  const btn = wrap.querySelector<HTMLButtonElement>("[data-pop-toggle]");
  const panel = wrap.querySelector<HTMLElement>("[data-pop-panel]");
  if (!btn || !panel) return;
  const set = (open: boolean) => {
    panel.hidden = !open;
    btn.setAttribute("aria-expanded", String(open));
  };
  btn.addEventListener("click", () => set(panel.hidden));
  document.addEventListener("click", (e) => {
    if (!wrap.contains(e.target as Node)) set(false);
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !panel.hidden) {
      set(false);
      btn.focus();
    }
  });
});

// ---------------------------------------------------------------- 移动端菜单

const menuBtn = document.querySelector<HTMLButtonElement>("[data-menu]");
const sheet = document.querySelector<HTMLElement>("[data-sheet]");
if (menuBtn && sheet) {
  const set = (open: boolean) => {
    sheet.hidden = !open;
    menuBtn.setAttribute("aria-expanded", String(open));
    if (open) syncAllSegs();
  };
  menuBtn.addEventListener("click", () => set(sheet.hidden));
  sheet.addEventListener("click", (e) => {
    if ((e.target as Element).closest("a")) set(false);
  });
  matchMedia("(min-width: 761px)").addEventListener("change", (m) => m.matches && set(false));
}

// ---------------------------------------------------------------- 导航栏：滚动后出现下边线

const nav = document.querySelector<HTMLElement>("[data-nav]");
const onScroll = () => nav?.classList.toggle("is-scrolled", window.scrollY > 8);
window.addEventListener("scroll", onScroll, { passive: true });
onScroll();

// ---------------------------------------------------------------- 入场：淡入上移 / 波波弹跳 / 数字滚动

function formatCount(el: HTMLElement, v: number): string {
  const decimals = Number(el.dataset.decimals ?? 0);
  return v.toLocaleString(root.lang, { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
}

function countUp(el: HTMLElement) {
  const target = Number(el.dataset.count);
  if (reduce.matches || !Number.isFinite(target)) {
    el.textContent = formatCount(el, target);
    return;
  }
  const dur = Number(el.dataset.duration ?? 900);
  const start = performance.now();
  const tick = (now: number) => {
    const p = Math.min(1, (now - start) / dur);
    const eased = 1 - Math.pow(1 - p, 3);
    el.textContent = formatCount(el, target * eased);
    if (p < 1) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

// 页面上先渲染最终值（无 JS 时也正确），有动画时归零，等进入视口再滚上去
if (root.classList.contains("js") && !reduce.matches) {
  document.querySelectorAll<HTMLElement>("[data-count]").forEach((el) => (el.textContent = formatCount(el, 0)));
}

const io = new IntersectionObserver(
  (entries) => {
    for (const e of entries) {
      if (!e.isIntersecting) continue;
      const el = e.target as HTMLElement;
      el.classList.add("is-in");
      if (el.dataset.count !== undefined) countUp(el);
      el.querySelectorAll<HTMLElement>("[data-count]").forEach(countUp);
      io.unobserve(el);
    }
  },
  { rootMargin: "0px 0px -12% 0px", threshold: 0.15 },
);
document.querySelectorAll(".reveal, .bobo-hop, [data-grow], [data-count]").forEach((el) => {
  // 嵌在 .reveal / [data-grow] 里的数字由外层统一触发
  if (el.matches("[data-count]") && el.parentElement?.closest(".reveal, [data-grow]")) return;
  io.observe(el);
});

// ---------------------------------------------------------------- 语言提示：浏览器语言和页面不一致时，顶部给一条可关闭的提示（不自动跳转）

const banner = document.querySelector<HTMLElement>("[data-lang-banner]");
if (banner && read("echo-lang-dismissed") !== "1") {
  const pageZh = root.lang.startsWith("zh");
  const browserZh = (navigator.languages?.[0] ?? navigator.language ?? "").toLowerCase().startsWith("zh");
  if (pageZh !== browserZh) banner.hidden = false;
  banner.querySelector("[data-lang-close]")?.addEventListener("click", () => {
    banner.hidden = true;
    store("echo-lang-dismissed", "1");
  });
}
document.querySelectorAll("[data-lang-link]").forEach((a) =>
  a.addEventListener("click", () => store("echo-lang-dismissed", "1")),
);

window.addEventListener("resize", syncAllSegs, { passive: true });
document.fonts?.ready.then(syncAllSegs);
