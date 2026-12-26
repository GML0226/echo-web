/*
 * Echo Web Time — background service worker (Chrome/Edge MV3) and
 * persistent background script (Firefox MV2).
 *
 * Only Firefox's background page uses the DOM to convert icons to PNG. State that must survive a
 * service-worker restart (settings, pending events, clientId) lives in
 * storage.local. Pending events are persisted before they are sent.
 */
/* global EchoProtocol, EchoTracker, EchoApi, WebSocket, crypto, console, setTimeout, clearTimeout, setInterval, clearInterval */
"use strict";

// Chrome MV3 runs this file as a classic service worker, so the shared
// scripts are loaded here. Firefox MV2 lists them before background.js in
// the manifest; there the globals already exist and importScripts is never
// touched (it does not exist in a Firefox background page).
if (typeof EchoProtocol === "undefined" || typeof EchoTracker === "undefined" || typeof EchoApi === "undefined") {
  if (typeof importScripts === "function") {
    importScripts("shared/protocol.js", "shared/tracker.js", "shared/ext-api.js");
  }
}

const Protocol = EchoProtocol;
const Tracker = EchoTracker;
const Ext = EchoApi;

const STORAGE_KEYS = Object.freeze({
  settings: "echoWebTime.settings",
  pending: "echoWebTime.pending",
  clientId: "echoWebTime.clientId",
  unauthorized: "echoWebTime.unauthorized",
  settingsRevision: "echoWebTime.settingsRevision",
});

const MESSAGE = Object.freeze({
  getStatus: "echo-web-time:get-status",
  saveSettings: "echo-web-time:save-settings",
});

const TIMING = Object.freeze({
  // Keep observations below the tracker's 20 s sleep-gap threshold.
  CHECK_MS: 15000,
  PING_MS: 20000,
  RECONNECT_MS: 10000,
  OFFLINE_RECONNECT_MS: 60000,
  MAX_FAILURES: 5,
  IDLE_SECONDS: 300,
});

const BADGE_COLOR = "#F27A3E";
const WS_OPEN = 1;
const RECONNECT_ALARM = "echo-web-time:reconnect";

// ------------------------------------------------------------------ state

let settings = Protocol.defaultSettings();
let settingsRevision = "initial";
let pending = [];
let pendingWriteChain = Promise.resolve();
let clientId = "";
let browserName = "Chrome";
const sentIcons = new Set();
const sentNames = new Set();
const readingIcons = new Set();
const readingNames = new Set();
let openTabIconsScanned = false;
let metadataSocket = null;
let siteNamesSupported = false;
let siteAccess = false;
let lastMetadataTab = null;
const tracker = Tracker.createTracker();

let initialized = false;
let bootPromise = null;

/** @type {WebSocket|null} */
let ws = null;
let socketSeq = 0;
let connected = false;
let helloSent = false;
let failures = 0;
let serverPaused = false;
let idleAway = false;
let offlinePaused = false;
let unauthorized = false;

let reconnectTimer = null;
let reconnectAlarmArmed = false;
let pingTimer = null;
let checkTimer = null;
let checkSliceStart = null;

let checkInFlight = false;
let checkAgain = false;
let focusedWindowId;
let lastBadgeText = null;

// ---------------------------------------------------------------- helpers

function logWarn(message, err) {
  try {
    if (err !== undefined) console.warn("[Echo Web Time] " + message, err);
    else console.warn("[Echo Web Time] " + message);
  } catch (_) {
    /* console may be unavailable */
  }
}

function uuid() {
  if (typeof crypto !== "undefined" && crypto && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = [];
  for (let i = 0; i < 16; i += 1) hex.push(bytes[i].toString(16).padStart(2, "0"));
  return (
    hex.slice(0, 4).join("") +
    "-" +
    hex.slice(4, 6).join("") +
    "-" +
    hex.slice(6, 8).join("") +
    "-" +
    hex.slice(8, 10).join("") +
    "-" +
    hex.slice(10, 16).join("")
  );
}

function cloneWirePage(event) {
  return {
    type: "page",
    eventId: event.eventId,
    url: event.url,
    title: event.title,
    startTs: event.startTs,
    duration: event.duration,
  };
}

// ------------------------------------------------------ pending persistence

/**
 * Persist a snapshot of the in-memory pending queue. Writes are chained so
 * an older snapshot can never land in storage after a newer one. The
 * returned promise never rejects (failures are logged); callers use it as
 * a durability barrier before sending.
 */
function persistPending() {
  const snapshot = pending.map(cloneWirePage);
  pendingWriteChain = pendingWriteChain
    .catch(() => {})
    .then(() => Ext.storageSet({ [STORAGE_KEYS.pending]: snapshot }))
    .catch((err) => {
      logWarn("无法保存待发送队列", err);
    });
  return pendingWriteChain;
}

function updateBadge() {
  const text = pending.length > 0 ? (pending.length > 99 ? "99+" : String(pending.length)) : "";
  if (text === lastBadgeText) return;
  lastBadgeText = text;
  Ext.setActionBadge(text, BADGE_COLOR).catch(() => {});
}

/**
 * Turn tracker events into wire events. Each gets a UUID eventId, is added
 * to pending, persisted, and only then sent on the current socket.
 */
function handleTrackerEvents(events) {
  if (!Array.isArray(events) || events.length === 0) return;
  let changed = false;
  for (const base of events) {
    const url = Protocol.cleanUrl(base.url);
    const duration = Math.floor(base.duration);
    if (url === null || !Number.isFinite(duration) || duration <= 0) continue;
    const startTs = Math.floor(base.startTs);
    if (!Number.isFinite(startTs) || startTs < 0) continue;

    const page = {
      type: "page",
      eventId: uuid(),
      url,
      title: Protocol.normalizeTitle(base.title),
      startTs,
      duration,
    };
    pending.push(page);
    changed = true;
    while (pending.length > Protocol.MAX_PENDING) pending.shift();

    persistPending().then(() => {
      if (!isSocketReady()) return;
      // The event may have been acknowledged (via a resent batch) or
      // dropped as the oldest entry while this write was queued.
      if (!pending.some((item) => item.eventId === page.eventId)) return;
      sendJson(page);
    });
  }
  if (changed) updateBadge();
}

// ------------------------------------------------------------- 站点资料

const MAX_ICON_BYTES = 64 * 1024;
const MAX_SOURCE_ICON_BYTES = 256 * 1024;
const MAX_OPEN_TAB_ICONS = 16;
const MAX_SENT_SITES = 500;
const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

function bytesToBase64(bytes) {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

function rememberSite(set, key) {
  set.add(key);
  if (set.size > MAX_SENT_SITES) set.delete(set.values().next().value);
}

async function readChromiumIcon(pageUrl) {
  const iconUrl = new URL(chrome.runtime.getURL("/_favicon/"));
  iconUrl.searchParams.set("pageUrl", pageUrl);
  iconUrl.searchParams.set("size", "32");
  const response = await fetch(iconUrl.href);
  if (!response.ok) return null;
  const bytes = new Uint8Array(await response.arrayBuffer());
  return bytes.length <= MAX_ICON_BYTES && PNG_SIGNATURE.every((byte, i) => bytes[i] === byte)
    ? bytesToBase64(bytes)
    : null;
}

async function readFirefoxIcon(iconUrl) {
  const inlineIcon = /^data:image\//i.test(iconUrl) && iconUrl.length <= MAX_SOURCE_ICON_BYTES;
  if (!inlineIcon && !(siteAccess && Protocol.cleanUrl(iconUrl))) return null;
  const response = await fetch(iconUrl, {
    credentials: "omit",
    redirect: "error",
    referrerPolicy: "no-referrer",
    signal: AbortSignal.timeout(3000),
  });
  if (!response.ok || !response.body) return null;

  const stream = response.body.getReader();
  const chunks = [];
  let size = 0;
  for (;;) {
    const { value, done } = await stream.read();
    if (done) break;
    size += value.byteLength;
    if (size > MAX_SOURCE_ICON_BYTES) {
      await stream.cancel();
      return null;
    }
    chunks.push(value);
  }
  const imageUrl = URL.createObjectURL(new Blob(chunks, { type: response.headers.get("Content-Type") || "" }));
  try {
    const image = new Image();
    image.src = imageUrl;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 32;
    const scale = 32 / Math.max(image.naturalWidth, image.naturalHeight);
    const w = image.naturalWidth * scale;
    const h = image.naturalHeight * scale;
    canvas.getContext("2d").drawImage(image, (32 - w) / 2, (32 - h) / 2, w, h);
    return canvas.toDataURL("image/png").split(",")[1];
  } finally {
    URL.revokeObjectURL(imageUrl);
  }
}

async function readIcon(tab, domain) {
  if (sentIcons.has(domain) || readingIcons.has(domain) || !tab.favIconUrl) return null;
  if (!Protocol.cleanUrl(tab.favIconUrl) && !/^data:image\//i.test(tab.favIconUrl)) return null;
  readingIcons.add(domain);
  try {
    const png = browserName === "Firefox"
      ? await readFirefoxIcon(tab.favIconUrl)
      : await readChromiumIcon(tab.url);
    return png ? { domain, png } : null;
  } catch (_) {
    return null;
  } finally {
    readingIcons.delete(domain);
  }
}

function sendIcons(icons, socket) {
  if (socket !== ws || socket !== metadataSocket || tracker.isPaused() || icons.length === 0) return;
  const unsent = icons.filter(({ domain }) => !sentIcons.has(domain));
  if (unsent.length === 0 || !sendJson({ type: "icons", icons: unsent })) return;
  for (const { domain } of unsent) rememberSite(sentIcons, domain);
}

async function sendTabIcon(tab, domain, socket) {
  const icon = await readIcon(tab, domain);
  if (icon) sendIcons([icon], socket);
}

async function sendTabSiteName(tab, socket) {
  if (!siteNamesSupported || !siteAccess || tab.status !== "complete" || !Number.isInteger(tab.id)) return;
  const host = new URL(tab.url).hostname;
  if (sentNames.has(host) || readingNames.has(host)) return;
  readingNames.add(host);
  try {
    const site = await Ext.readSiteName(tab.id);
    if (socket === ws && siteAccess && !tracker.isPaused() && site?.host === host && site.name) {
      if (sendJson({ type: "site_name", host, name: site.name })) rememberSite(sentNames, host);
    }
  } catch (_) {
    // Even with site access, the browser reserves some origins from scripting.
  } finally {
    readingNames.delete(host);
  }
}

function observeSiteMetadata(tab) {
  if (!isSocketReady() || ws !== metadataSocket) return;
  const last = lastMetadataTab;
  lastMetadataTab = tab;
  if (!tab || tab.incognito || !Protocol.cleanUrl(tab.url)) return;
  if (last?.id === tab.id && last?.url === tab.url && last?.status === tab.status && last?.favIconUrl === tab.favIconUrl) return;
  const domain = Protocol.mainDomain(Protocol.displayHost(tab.url));
  if (!domain) return;
  sendTabIcon(tab, domain, ws).catch(() => {});
  sendTabSiteName(tab, ws).catch(() => {});
}

/**
 * 握手成功后按需补齐常见网站图标。每次后台启动最多扫描一次，
 * 读取有限数量的缓存图标，再合并发送和保存。
 */
async function sendIconsForOpenTabs() {
  if (browserName === "Firefox" || openTabIconsScanned || !isSocketReady() || ws !== metadataSocket || tracker.isPaused()) return;
  const tabsApi = typeof chrome !== "undefined" ? chrome.tabs : null;
  if (!tabsApi || typeof tabsApi.query !== "function") return;
  openTabIconsScanned = true;
  const socket = ws;
  const tabs = await new Promise((resolve) => {
    try {
      tabsApi.query({}, (list) => resolve(!chrome.runtime.lastError && Array.isArray(list) ? list : []));
    } catch (_) {
      resolve([]);
    }
  });
  const seen = new Set();
  const icons = [];
  for (const tab of tabs) {
    if (socket !== ws || tracker.isPaused() || seen.size >= MAX_OPEN_TAB_ICONS) break;
    if (!Protocol.cleanUrl(tab?.url) || !tab.favIconUrl || tab.incognito) continue;
    const domain = Protocol.mainDomain(Protocol.displayHost(tab.url));
    if (!domain || seen.has(domain) || sentIcons.has(domain)) continue;
    seen.add(domain);
    const icon = await readIcon(tab, domain);
    if (icon) icons.push(icon);
  }
  sendIcons(icons, socket);
}

// ------------------------------------------------------------- transport

function isSocketReady() {
  return !!(ws && connected && helloSent && ws.readyState === WS_OPEN);
}

function rawSend(sock, payload) {
  try {
    sock.send(typeof payload === "string" ? payload : JSON.stringify(payload));
    return true;
  } catch (_) {
    return false;
  }
}

function sendJson(payload) {
  if (!isSocketReady()) return false;
  try {
    ws.send(JSON.stringify(payload));
    return true;
  } catch (err) {
    logWarn("发送失败，稍后重发", err);
    return false;
  }
}

/** Resend every unacknowledged event in batches of at most 50. */
async function flushPending() {
  if (pending.length === 0 || !isSocketReady()) return;
  await pendingWriteChain.catch(() => {});
  if (!isSocketReady()) return;
  const snapshot = pending.map(cloneWirePage);
  for (let i = 0; i < snapshot.length; i += Protocol.MAX_BATCH) {
    if (!isSocketReady()) break;
    sendJson({ type: "events", events: snapshot.slice(i, i + Protocol.MAX_BATCH) });
  }
}

function handleAck(message) {
  if (!Array.isArray(message.eventIds)) return;
  const ids = new Set();
  for (const id of message.eventIds) {
    if (typeof id === "string") ids.add(id);
  }
  if (ids.size === 0) return;
  const before = pending.length;
  // discarded=true means the server intentionally dropped the events (for
  // example while paused); either way they leave the pending queue.
  pending = pending.filter((event) => !ids.has(event.eventId));
  if (pending.length === before) return;
  persistPending();
  updateBadge();
}

function clearReconnectTimer() {
  if (reconnectTimer !== null) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
}

function clearReconnectAlarm() {
  reconnectAlarmArmed = false;
  if (browserName !== "Firefox") Ext.clearAlarm(RECONNECT_ALARM).catch(() => {});
}

function scheduleReconnect() {
  if (unauthorized || reconnectTimer !== null) return;
  // Chrome may suspend the worker while the daemon is offline. Keep a
  // browser-managed wakeup alongside the short-lived JS retry timer.
  if (!reconnectAlarmArmed && browserName !== "Firefox") {
    reconnectAlarmArmed = true;
    Ext.createAlarm(RECONNECT_ALARM, { delayInMinutes: 1 }).catch((err) => {
      reconnectAlarmArmed = false;
      logWarn("无法设置重连闹钟", err);
    });
  }
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    connect();
  }, offlinePaused ? TIMING.OFFLINE_RECONNECT_MS : TIMING.RECONNECT_MS);
}

function stopPing() {
  if (pingTimer !== null) {
    clearInterval(pingTimer);
    pingTimer = null;
  }
}

function startPing(sock, seq) {
  stopPing();
  pingTimer = setInterval(() => {
    if (seq !== socketSeq || ws !== sock || sock.readyState !== WS_OPEN) return;
    // A missing pong is fine; pings only keep the connection/worker alive.
    rawSend(sock, Protocol.createPing(Date.now()));
    flushPending().catch((err) => logWarn("补发待发送记录失败", err));
  }, TIMING.PING_MS);
}

/** Detach and close the current socket without triggering reconnect logic. */
function dropSocket() {
  socketSeq += 1;
  const old = ws;
  ws = null;
  metadataSocket = null;
  connected = false;
  helloSent = false;
  stopPing();
  if (old) {
    old.onopen = null;
    old.onmessage = null;
    old.onerror = null;
    old.onclose = null;
    try {
      old.close();
    } catch (_) {
      /* ignore */
    }
  }
}

function registerConnectionFailure() {
  failures += 1;
  if (failures >= TIMING.MAX_FAILURES && !offlinePaused) {
    setOfflinePaused(true, Date.now());
  }
  scheduleReconnect();
}

function connect() {
  if (!initialized || unauthorized) return;
  if (ws) return; // connecting, open, or waiting for onclose to clear it
  clearReconnectTimer();
  const seq = ++socketSeq;
  let sock;
  try {
    sock = new WebSocket(Protocol.buildWebSocketUrl(settings));
  } catch (err) {
    logWarn("无法创建 WebSocket", err);
    registerConnectionFailure();
    return;
  }
  ws = sock;
  connected = false;
  helloSent = false;
  sock.onopen = () => {
    if (seq !== socketSeq || ws !== sock) return;
    onSocketOpen(sock, seq);
  };
  sock.onmessage = (event) => {
    if (seq !== socketSeq || ws !== sock) return;
    onSocketMessage(event ? event.data : null);
  };
  sock.onerror = () => {
    // Every failed WebSocket also fires onclose; failures are counted there.
  };
  sock.onclose = () => {
    if (seq !== socketSeq || ws !== sock) return;
    onSocketClose(sock);
  };
}

function onSocketOpen(sock, seq) {
  clearReconnectAlarm();
  connected = true;
  helloSent = false;
  failures = 0;
  const now = Date.now();

  // A successful open ends the offline-pause condition. serverPaused is
  // intentionally NOT cleared here: only hello_ack/wake decides that.
  if (offlinePaused) setOfflinePaused(false, now);

  const hello = Protocol.createHello({
    clientId,
    browser: browserName,
    token: settings.token,
  });
  if (!rawSend(sock, hello)) {
    try {
      sock.close();
    } catch (_) {
      /* onclose will schedule the retry */
    }
    return;
  }
  helloSent = true;
  startPing(sock, seq);
  // hello is sent first; WebSocket preserves order, so these batches follow.
  flushPending().catch((err) => logWarn("补发待发送记录失败", err));
  if (!tracker.isPaused()) checkNow();
}

function onSocketClose(sock) {
  if (ws !== sock) return;
  const wasOpen = connected;
  ws = null;
  metadataSocket = null;
  connected = false;
  helloSent = false;
  stopPing();
  if (unauthorized) return;
  if (wasOpen) {
    // The established connection dropped. Reconnect attempts start now;
    // the first failed attempt will make failures === 1.
    failures = 0;
    scheduleReconnect();
  } else {
    // A connection attempt failed before it ever opened.
    registerConnectionFailure();
  }
}

function onSocketMessage(raw) {
  const message = Protocol.decodeServerMessage(typeof raw === "string" ? raw : null);
  if (!message) return;
  const now = Date.now();
  switch (message.type) {
    case "hello_ack":
      if (message.tokenOk === false) {
        handleUnauthorized(now);
        return;
      }
      metadataSocket = ws;
      siteNamesSupported = message.siteNames === true;
      lastMetadataTab = null;
      if (message.state === "sleep") setServerPaused(true, now);
      else if (message.state === "active") setServerPaused(false, now);
      requestCheck();
      break;
    case "sleep":
      setServerPaused(true, now);
      break;
    case "wake":
      setServerPaused(false, now);
      break;
    case "ack":
      handleAck(message);
      break;
    case "pong":
      break;
    case "error":
      if (message.code === "unauthorized") handleUnauthorized(now);
      else setServerPaused(true, now);
      break;
    default:
      break;
  }
}

// --------------------------------------------------------- pause reasons

function setServerPaused(value, now) {
  const next = Boolean(value);
  if (serverPaused === next) return;
  serverPaused = next;
  handleTrackerEvents(tracker.setServerPaused(next, now));
  refreshObservation();
}

function setOfflinePaused(value, now) {
  const next = Boolean(value);
  if (offlinePaused === next) return;
  offlinePaused = next;
  handleTrackerEvents(tracker.setOfflinePaused(next, now));
  refreshObservation();
}

function applyIdleAway(away, now) {
  const next = Boolean(away) && settings.idlePause;
  if (idleAway === next) return;
  idleAway = next;
  handleTrackerEvents(tracker.setIdleAway(next, now));
  refreshObservation();
}

/** Ask the idle API for the current state (locked counts as away). */
function refreshIdleState() {
  if (!settings.idlePause) {
    applyIdleAway(false, Date.now());
    return Promise.resolve();
  }
  return Ext.setIdleDetectionInterval(TIMING.IDLE_SECONDS)
    .then(() => Ext.queryIdleState(TIMING.IDLE_SECONDS))
    .then((state) => {
      if (!settings.idlePause) return;
      applyIdleAway(state !== "active", Date.now());
    })
    .catch((err) => {
      logWarn("无法读取系统空闲状态", err);
    });
}

function handleIdleStateChanged(state) {
  if (!settings.idlePause) return; // idlePause=false ignores idle states
  applyIdleAway(state !== "active", Date.now());
}

/**
 * Unauthorized: pause, keep pending, close, and do not reconnect until the
 * user saves settings in the popup (saveSettings clears this flag).
 */
function handleUnauthorized(now) {
  if (unauthorized) return;
  unauthorized = true;
  clearReconnectTimer();
  clearReconnectAlarm();
  dropSocket();
  setServerPaused(true, now);
  Ext.storageSet({ [STORAGE_KEYS.unauthorized]: settingsRevision }).catch((err) => logWarn("无法保存授权状态", err));
}

// -------------------------------------------------------- tab observation

async function performCheck() {
  let page = null;
  let tab = null;
  let windowId = null;
  try {
    const win = await Ext.getLastFocusedWindow();
    if (win && win.focused) {
      windowId = win.id;
      const tabs = await Ext.queryActiveTab(win.id);
      tab = Array.isArray(tabs) && tabs.length > 0 ? tabs[0] : null;
      if (tab) {
        page = {
          url: typeof tab.url === "string" ? tab.url : "",
          title: typeof tab.title === "string" ? tab.title : "",
        };
      }
    }
  } catch (_) {
    // No usable window/tab snapshot: settle and stop tracking for now.
    page = null;
    tab = null;
    windowId = undefined;
  }
  if (tracker.isPaused() || checkAgain) return;
  focusedWindowId = windowId;
  handleTrackerEvents(tracker.check(page, Date.now()));
  updateCheckTimer();
  observeSiteMetadata(tab);
  if (!openTabIconsScanned && browserName !== "Firefox") sendIconsForOpenTabs().catch(() => {});
}

/**
 * Run a serialized check. Requests arriving while a check is awaiting the
 * browser APIs coalesce into one more check, so the latest tab state wins.
 */
function checkNow() {
  if (!initialized || tracker.isPaused()) return Promise.resolve();
  if (checkInFlight) {
    checkAgain = true;
    return Promise.resolve();
  }
  checkInFlight = true;
  return (async () => {
    try {
      do {
        checkAgain = false;
        await performCheck();
      } while (checkAgain && !tracker.isPaused());
    } finally {
      checkInFlight = false;
    }
  })();
}

function updateCheckTimer() {
  const sliceStart = tracker.snapshot().current?.startedAtMs ?? null;
  if (sliceStart === checkSliceStart) return;
  checkSliceStart = sliceStart;
  if (checkTimer !== null) clearInterval(checkTimer);
  checkTimer = sliceStart === null ? null : setInterval(requestCheck, TIMING.CHECK_MS);
}

function refreshObservation() {
  if (tracker.isPaused()) {
    focusedWindowId = null;
    lastMetadataTab = null;
    updateCheckTimer();
  } else {
    requestCheck();
  }
}

// ----------------------------------------------------------- settings

async function saveSettings(raw) {
  const parsed = Protocol.parseSettingsInput(raw);
  if (parsed.errors.length > 0) throw new Error(parsed.errors[0]);
  const next = parsed.settings;

  const revision = uuid();
  await Ext.storageSet({
    [STORAGE_KEYS.settings]: next,
    [STORAGE_KEYS.settingsRevision]: revision,
  });
  // Detach callbacks tied to the previous settings before updating the revision.
  clearReconnectTimer();
  clearReconnectAlarm();
  dropSocket();
  if (settings.port !== next.port) {
    sentIcons.clear();
    sentNames.clear();
    openTabIconsScanned = false;
  }
  settings = next;
  settingsRevision = revision;

  // Apply the idle preference before reconnecting so an idle user does not
  // briefly start counting. Unauthorized stays paused (serverPaused) until
  // the new hello_ack says active.
  if (settings.idlePause) await refreshIdleState();
  else applyIdleAway(false, Date.now());

  unauthorized = false;
  failures = 0;
  connect();
  return { ...settings };
}

// ------------------------------------------------------------- status

function buildStatus() {
  const snap = tracker.snapshot();
  let state;
  let label;
  let detail;
  let tone;

  if (unauthorized) {
    state = "unauthorized";
    label = "未授权";
    tone = "danger";
    detail = "访问令牌未被本机 Echo 接受。请检查令牌后保存设置重连。";
  } else if (idleAway) {
    state = "idle";
    label = "离开电脑";
    tone = "wait";
    detail = "已有 5 分钟没有键盘或鼠标输入，计时已暂停；回来后自动继续。";
  } else if (offlinePaused) {
    state = "waiting";
    label = "等待服务";
    tone = "wait";
    detail = "连续多次连不上本机 Echo，已暂停计时；记录仍保留，服务恢复后自动补发。";
  } else if (serverPaused) {
    state = "paused";
    label = "已暂停";
    tone = "wait";
    detail = connected
      ? "Echo 服务端让计时暂停了（例如电脑进入休眠），收到唤醒后自动继续。"
      : "Echo 服务端处于暂停状态，连接恢复并唤醒后自动继续。";
  } else if (connected) {
    state = "connected";
    label = "已连接";
    tone = "ok";
    detail = "正在统计焦点标签页的停留时间。";
  } else {
    state = "connecting";
    label = failures > 0 ? "重连中" : "正在连接";
    tone = "wait";
    detail =
      failures > 0
        ? "连接中断，正在自动重连；期间继续计时并缓存记录。"
        : "正在连接本机 Echo；短暂断开期间仍会继续计时并缓存记录。";
  }

  return {
    state,
    label,
    detail,
    tone,
    connected: !!connected,
    serverPaused: !!serverPaused,
    idleAway: !!idleAway,
    offlinePaused: !!offlinePaused,
    unauthorized: !!unauthorized,
    failures,
    pendingCount: pending.length,
    current: snap.current
      ? {
          url: snap.current.url,
          title: snap.current.title,
          domain: Protocol.displayHost(snap.current.url),
        }
      : null,
    settings: { port: settings.port, token: settings.token, idlePause: settings.idlePause },
    browser: browserName,
    version: Protocol.EXTENSION_VERSION,
  };
}

// ----------------------------------------------------------- lifecycle

async function handleRuntimeMessage(message) {
  if (!message || typeof message !== "object") return { ok: false, error: "无效消息" };
  await ensureInit();
  if (message.type === MESSAGE.getStatus) {
    return { ok: true, status: buildStatus() };
  }
  if (message.type === MESSAGE.saveSettings) {
    try {
      const saved = await saveSettings(message.settings);
      return { ok: true, settings: saved, status: buildStatus() };
    } catch (err) {
      return {
        ok: false,
        error: err && err.message ? err.message : String(err),
        status: buildStatus(),
      };
    }
  }
  return { ok: false, error: "未知消息" };
}

function runWhenReady(fn) {
  if (initialized) {
    fn();
    return;
  }
  ensureInit().then(fn, (err) => logWarn("初始化失败", err));
}

function requestCheck() {
  runWhenReady(() => {
    checkNow().catch((err) => logWarn("检查标签页失败", err));
  });
}

function registerListeners() {
  Ext.onTabActivated(({ windowId }) => {
    if (checkInFlight || focusedWindowId === undefined || focusedWindowId === windowId) requestCheck();
  });
  Ext.onTabUpdated((tabId, changeInfo, tab) => {
    if (!changeInfo || typeof changeInfo !== "object") return;
    // A finished load or favicon update can supply metadata after navigation.
    const relevant =
      Object.prototype.hasOwnProperty.call(changeInfo, "url") ||
      Object.prototype.hasOwnProperty.call(changeInfo, "title") ||
      Object.prototype.hasOwnProperty.call(changeInfo, "favIconUrl") || changeInfo.status === "complete";
    if (!relevant) return;
    if (tab && tab.active === false) return; // background tabs are not counted
    if (!checkInFlight && focusedWindowId !== undefined) {
      if (focusedWindowId === null || (tab?.windowId != null && tab.windowId !== focusedWindowId)) return;
    }
    requestCheck();
  });
  Ext.onTabReplaced(requestCheck);
  Ext.onWindowFocusChanged(() => {
    requestCheck();
  });
  Ext.onIdleStateChanged((state) => {
    runWhenReady(() => handleIdleStateChanged(state));
  });
  Ext.onStartup(() => runWhenReady(connect));
  Ext.onAlarm(({ name }) => {
    if (name !== RECONNECT_ALARM) return;
    reconnectAlarmArmed = false;
    runWhenReady(connect);
  });
  Ext.onPermissionsChanged(() => {
    runWhenReady(async () => {
      siteAccess = await Ext.hasSiteAccess().catch(() => false);
      lastMetadataTab = null;
      requestCheck();
    });
  });
  Ext.onMessage((message) => handleRuntimeMessage(message));
}

async function boot() {
  browserName = Ext.detectBrowserName();

  let stored = {};
  try {
    stored = (await Ext.storageGet(Object.values(STORAGE_KEYS))) || {};
  } catch (err) {
    logWarn("读取本地存储失败，将使用默认值", err);
  }

  settings = Protocol.sanitizeSettings(stored[STORAGE_KEYS.settings]);
  settingsRevision = stored[STORAGE_KEYS.settingsRevision] ?? settingsRevision;
  pending = Protocol.sanitizePending(stored[STORAGE_KEYS.pending]);
  siteAccess = await Ext.hasSiteAccess().catch(() => false);
  clientId =
    typeof stored[STORAGE_KEYS.clientId] === "string" && stored[STORAGE_KEYS.clientId].trim().length > 0
      ? stored[STORAGE_KEYS.clientId]
      : "";

  const initialWrites = {};
  if (!clientId) {
    clientId = uuid();
    initialWrites[STORAGE_KEYS.clientId] = clientId;
  }
  if (stored[STORAGE_KEYS.settings] === undefined) {
    initialWrites[STORAGE_KEYS.settings] = { ...settings };
  }
  if (Object.keys(initialWrites).length > 0) {
    try {
      await Ext.storageSet(initialWrites);
    } catch (err) {
      logWarn("写入初始配置失败", err);
    }
  }

  initialized = true;
  updateBadge();
  if (stored[STORAGE_KEYS.unauthorized] === settingsRevision) {
    unauthorized = true;
    clearReconnectAlarm();
    setServerPaused(true, Date.now());
  }

  if (settings.idlePause) await refreshIdleState();
  else applyIdleAway(false, Date.now());

  connect();
  checkNow().catch((err) => logWarn("首次检查失败", err));
}

function ensureInit() {
  if (!bootPromise) bootPromise = boot();
  return bootPromise;
}

// Listeners are registered synchronously so events arriving during the
// asynchronous boot are queued behind the same initialization promise.
registerListeners();
ensureInit().catch((err) => logWarn("启动失败", err));
