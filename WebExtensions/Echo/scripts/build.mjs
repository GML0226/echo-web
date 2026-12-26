#!/usr/bin/env node
/*
 * Echo Web Time — build & validation script (Node built-ins only).
 *
 *   node scripts/build.mjs          sync shared/, popup/, icons/ and background.js
 *                                   into chrome/ and firefox/, then validate both
 *   node scripts/build.mjs --check  validate the existing loadable directories
 *                                   without writing anything
 *
 * chrome/ and firefox/ are the loadable unpacked-extension directories.
 * chrome/manifest.json, firefox/manifest.json and chrome/background.js are
 * the hand-written sources; everything else in those two directories is a
 * generated copy kept in sync by this script.
 */
import { createHash } from "node:crypto";
import { copyFile, mkdir, readFile, readdir, rm, stat } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const CHECK_ONLY = process.argv.includes("--check");

const TARGETS = ["chrome", "firefox"];
const SHARED_FILES = ["protocol.js", "tracker.js", "ext-api.js", "site-name.js"];
const POPUP_FILES = ["popup.html", "popup.css", "popup.js"];
const ICON_SIZES = [16, 32, 48, 128];
const EXPECTED_NAME = "Echo Web Time";
const EXPECTED_VERSION = "1.0.2";
// Chrome/Edge 用 favicon 权限读取浏览器缓存的网站图标；Firefox 没有该接口。
const EXPECTED_PERMISSIONS = {
  chrome: ["tabs", "storage", "idle", "favicon", "alarms", "scripting"],
  firefox: ["tabs", "storage", "idle"],
};
const FIREFOX_BACKGROUND_SCRIPTS = ["shared/protocol.js", "shared/tracker.js", "shared/ext-api.js", "background.js"];
const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

const failures = [];
let checksPassed = 0;

function fail(message) {
  failures.push(message);
}

function ok() {
  checksPassed += 1;
}

function rel(absPath) {
  return path.relative(ROOT, absPath).split(path.sep).join("/");
}

async function exists(absPath) {
  try {
    await stat(absPath);
    return true;
  } catch (_) {
    return false;
  }
}

async function sha256(absPath) {
  return createHash("sha256").update(await readFile(absPath)).digest("hex");
}

async function copyFileEnsured(source, destination) {
  await mkdir(path.dirname(destination), { recursive: true });
  await copyFile(source, destination);
}

function sameStringSet(actual, expected) {
  return (
    Array.isArray(actual) &&
    actual.length === expected.length &&
    expected.every((value) => actual.includes(value)) &&
    new Set(actual).size === actual.length
  );
}

function check(condition, message) {
  if (condition) ok();
  else fail(message);
  return condition;
}

// --------------------------------------------------------------- build sync

async function buildTarget(target) {
  const outDir = path.join(ROOT, target);

  // Generated directories are rebuilt from scratch so stale files cannot linger.
  await rm(path.join(outDir, "shared"), { recursive: true, force: true });
  await rm(path.join(outDir, "icons"), { recursive: true, force: true });
  for (const file of POPUP_FILES) {
    await rm(path.join(outDir, file), { force: true });
  }
  if (target === "firefox") {
    await rm(path.join(outDir, "background.js"), { force: true });
  }

  for (const file of SHARED_FILES) {
    await copyFileEnsured(path.join(ROOT, "shared", file), path.join(outDir, "shared", file));
  }
  for (const file of POPUP_FILES) {
    await copyFileEnsured(path.join(ROOT, "popup", file), path.join(outDir, file));
  }
  for (const size of ICON_SIZES) {
    await copyFileEnsured(path.join(ROOT, "icons", `icon${size}.png`), path.join(outDir, "icons", `icon${size}.png`));
  }
  if (target === "firefox") {
    await copyFileEnsured(path.join(ROOT, "chrome", "background.js"), path.join(outDir, "background.js"));
  }
}

// -------------------------------------------------------------- validation

async function readManifest(target) {
  const manifestPath = path.join(ROOT, target, "manifest.json");
  if (!(await exists(manifestPath))) {
    fail(`${target}/manifest.json 不存在`);
    return null;
  }
  let text;
  try {
    text = await readFile(manifestPath, "utf8");
  } catch (err) {
    fail(`${target}/manifest.json 无法读取：${err.message}`);
    return null;
  }
  try {
    const parsed = JSON.parse(text);
    ok();
    return parsed;
  } catch (err) {
    fail(`${target}/manifest.json 不是合法 JSON：${err.message}`);
    return null;
  }
}

function validateCommonManifest(target, manifest) {
  check(manifest.name === EXPECTED_NAME, `${target}/manifest.json name 应为 "${EXPECTED_NAME}"`);
  check(manifest.version === EXPECTED_VERSION, `${target}/manifest.json version 应为 "${EXPECTED_VERSION}"`);
  check(typeof manifest.description === "string" && manifest.description.trim().length > 0, `${target}/manifest.json 缺少 description`);
  const expectedPermissions = EXPECTED_PERMISSIONS[target];
  check(
    sameStringSet(manifest.permissions, expectedPermissions),
    `${target}/manifest.json permissions 应恰为 ${JSON.stringify(expectedPermissions)}`
  );
  const optionalKey = target === "chrome" ? "optional_host_permissions" : "optional_permissions";
  const otherKey = target === "chrome" ? "optional_permissions" : "optional_host_permissions";
  check(sameStringSet(manifest[optionalKey], ["*://*/*"]), `${target}/manifest.json 应允许用户单独授权识别站点资料`);
  check(!manifest.host_permissions && !manifest[otherKey] && !manifest.content_scripts,
    `${target}/manifest.json 不应包含必需的主机权限或常驻内容脚本`);
}

function validateIconMap(target, label, iconMap) {
  if (!iconMap || typeof iconMap !== "object") {
    fail(`${target}/manifest.json 缺少 ${label}`);
    return;
  }
  for (const size of ICON_SIZES) {
    check(iconMap[String(size)] === `icons/icon${size}.png`, `${target}/manifest.json ${label}.${size} 应指向 icons/icon${size}.png`);
  }
  check(
    Object.keys(iconMap).length === ICON_SIZES.length,
    `${target}/manifest.json ${label} 只应包含 16/32/48/128`
  );
}

async function validateChrome(manifest) {
  check(manifest.manifest_version === 3, "chrome/manifest.json 必须为 Manifest V3");
  check(manifest.minimum_chrome_version === "116", 'chrome/manifest.json minimum_chrome_version 应为 "116"');
  validateCommonManifest("chrome", manifest);

  const bg = manifest.background;
  check(!!bg && bg.service_worker === "background.js", 'chrome/manifest.json background.service_worker 应为 "background.js"');
  check(!!bg && bg.type !== "module", "chrome/background.js 应为非 module 的经典 service worker");
  check(!!bg && bg.scripts === undefined && bg.page === undefined, "chrome/manifest.json background 不应包含 scripts/page");

  check(!!manifest.action && manifest.action.default_popup === "popup.html", 'chrome/manifest.json action.default_popup 应为 "popup.html"');
  check(manifest.browser_action === undefined, "chrome/manifest.json 不应包含 MV2 browser_action");
  validateIconMap("chrome", "icons", manifest.icons);
  validateIconMap("chrome", "action.default_icon", manifest.action && manifest.action.default_icon);
}

async function validateFirefox(manifest) {
  check(manifest.manifest_version === 2, "firefox/manifest.json 必须为 Manifest V2");
  validateCommonManifest("firefox", manifest);

  const gecko = manifest.browser_specific_settings && manifest.browser_specific_settings.gecko;
  check(!!gecko, "firefox/manifest.json 缺少 browser_specific_settings.gecko");
  if (gecko) {
    check(gecko.id === "echo-web-time@echo.local", 'firefox gecko.id 应为 "echo-web-time@echo.local"');
    check(gecko.strict_min_version === "142.0", 'firefox gecko.strict_min_version 应为 "142.0"');
    const dcp = gecko.data_collection_permissions;
    check(
      !!dcp && Array.isArray(dcp.required) && dcp.required.includes("browsingActivity"),
      'firefox gecko.data_collection_permissions.required 应包含 "browsingActivity"'
    );
  }

  const bg = manifest.background;
  check(
    !!bg &&
      Array.isArray(bg.scripts) &&
      bg.scripts.length === FIREFOX_BACKGROUND_SCRIPTS.length &&
      bg.scripts.every((value, index) => value === FIREFOX_BACKGROUND_SCRIPTS[index]),
    `firefox/manifest.json background.scripts 应依次为 ${JSON.stringify(FIREFOX_BACKGROUND_SCRIPTS)}`
  );
  check(!!bg && bg.persistent === true, "firefox/manifest.json background.persistent 应为 true");
  check(manifest.action === undefined, "firefox/manifest.json 不应包含 MV3 action");

  check(
    !!manifest.browser_action && manifest.browser_action.default_popup === "popup.html",
    'firefox/manifest.json browser_action.default_popup 应为 "popup.html"'
  );
  validateIconMap("firefox", "icons", manifest.icons);
  validateIconMap("firefox", "browser_action.default_icon", manifest.browser_action && manifest.browser_action.default_icon);
}

async function validateRequiredFiles(target) {
  const required = [
    "manifest.json",
    "background.js",
    "popup.html",
    "popup.css",
    "popup.js",
    ...SHARED_FILES.map((file) => `shared/${file}`),
    ...ICON_SIZES.map((size) => `icons/icon${size}.png`),
  ];
  for (const file of required) {
    check(await exists(path.join(ROOT, target, file)), `${target}/${file} 缺失`);
  }
}

async function validateCopies(target) {
  for (const file of SHARED_FILES) {
    const source = path.join(ROOT, "shared", file);
    const copy = path.join(ROOT, target, "shared", file);
    if ((await exists(copy)) && (await exists(source))) {
      check((await sha256(source)) === (await sha256(copy)), `${target}/shared/${file} 与 shared/${file} 不一致，请运行构建`);
    }
  }
  for (const file of POPUP_FILES) {
    const source = path.join(ROOT, "popup", file);
    const copy = path.join(ROOT, target, file);
    if ((await exists(copy)) && (await exists(source))) {
      check((await sha256(source)) === (await sha256(copy)), `${target}/${file} 与 popup/${file} 不一致，请运行构建`);
    }
  }
  if (target === "firefox") {
    const source = path.join(ROOT, "chrome", "background.js");
    const copy = path.join(ROOT, "firefox", "background.js");
    if ((await exists(copy)) && (await exists(source))) {
      check((await sha256(source)) === (await sha256(copy)), "firefox/background.js 与 chrome/background.js 不一致，请运行构建");
    }
  }
}

async function validatePngs(target) {
  for (const size of ICON_SIZES) {
    const file = path.join(ROOT, target, "icons", `icon${size}.png`);
    if (!(await exists(file))) continue;
    const buf = await readFile(file);
    const signatureOk = buf.length >= 33 && buf.subarray(0, 8).equals(PNG_SIGNATURE);
    if (!check(signatureOk, `${target}/icons/icon${size}.png 不是合法 PNG`)) continue;
    const isIhdr = buf.toString("ascii", 12, 16) === "IHDR";
    const width = buf.readUInt32BE(16);
    const height = buf.readUInt32BE(20);
    check(isIhdr && width === size && height === size, `${target}/icons/icon${size}.png 尺寸应为 ${size}×${size}（实际 ${width}×${height}）`);
    check(buf[24] === 8 && buf[25] === 6, `${target}/icons/icon${size}.png 应为 8-bit RGBA PNG`);
  }
}

async function validatePopupHtml(target) {
  const htmlPath = path.join(ROOT, target, "popup.html");
  if (!(await exists(htmlPath))) return;
  const html = await readFile(htmlPath, "utf8");

  const scriptRe = /<script\b([^>]*)>([\s\S]*?)<\/script>/gi;
  let scripts = 0;
  let match;
  while ((match = scriptRe.exec(html)) !== null) {
    scripts += 1;
    const attrs = match[1];
    const body = match[2];
    const srcMatch = attrs.match(/\bsrc\s*=\s*["']([^"']+)["']/i);
    check(!!srcMatch, `${target}/popup.html 存在没有 src 的内联 <script>（违反 MV3 CSP）`);
    check(body.trim().length === 0, `${target}/popup.html 的 <script> 不能包含内联脚本（违反 MV3 CSP）`);
    if (srcMatch) {
      const ref = srcMatch[1];
      check(!/^(?:[a-z]+:)?\/\//i.test(ref), `${target}/popup.html 不应加载外部脚本：${ref}`);
      check(await exists(path.join(ROOT, target, ref)), `${target}/popup.html 引用的脚本不存在：${ref}`);
    }
  }
  check(scripts >= 2, `${target}/popup.html 应加载 shared/ext-api.js 与 popup.js`);
  check(!/\son[a-z]+\s*=\s*["']/i.test(html), `${target}/popup.html 不应包含内联事件处理器（on*="..."）`);

  const refRe = /\b(?:src|href)\s*=\s*["']([^"']+)["']/gi;
  let refMatch;
  while ((refMatch = refRe.exec(html)) !== null) {
    const ref = refMatch[1].trim();
    if (!ref || ref.startsWith("#") || /^data:/i.test(ref)) continue;
    check(!/^(?:[a-z]+:)?\/\//i.test(ref), `${target}/popup.html 不应引用外部资源：${ref}`);
    const cleanRef = ref.split(/[?#]/)[0];
    if (cleanRef) {
      check(await exists(path.join(ROOT, target, cleanRef)), `${target}/popup.html 引用的资源不存在：${ref}`);
    }
  }
}

async function validateTarget(target) {
  const manifest = await readManifest(target);
  if (manifest) {
    if (target === "chrome") await validateChrome(manifest);
    else await validateFirefox(manifest);
  }
  await validateRequiredFiles(target);
  await validateCopies(target);
  await validatePngs(target);
  await validatePopupHtml(target);
}

async function listTargetFiles(target) {
  const out = [];
  async function walk(dir) {
    for (const entry of await readdir(dir, { withFileTypes: true })) {
      const abs = path.join(dir, entry.name);
      if (entry.isDirectory()) await walk(abs);
      else out.push(rel(abs));
    }
  }
  await walk(path.join(ROOT, target));
  return out.sort();
}

// -------------------------------------------------------------------- main

async function main() {
  if (!CHECK_ONLY) {
    for (const target of TARGETS) await buildTarget(target);
    console.log("已同步 shared/、popup/、icons/ 到 chrome/ 与 firefox/（firefox/background.js 来自 chrome/background.js）。");
  } else {
    console.log("仅校验现有 chrome/ 与 firefox/（--check，不写入文件）。");
  }

  for (const target of TARGETS) await validateTarget(target);

  if (failures.length > 0) {
    console.error(`\n校验失败（${failures.length} 项）：`);
    for (const message of failures) console.error("  ✗ " + message);
    process.exitCode = 1;
    return;
  }

  console.log(`校验通过：${checksPassed} 项检查。`);
  for (const target of TARGETS) {
    const files = await listTargetFiles(target);
    console.log(`  ${target}/ 可直接加载（${files.length} 个文件）：${files.join(", ")}`);
  }
}

main().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
