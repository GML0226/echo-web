import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { webcrypto } from "node:crypto";
import path from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const T0 = 1_700_000_000_000;
const KEYS = {
  settings: "echoWebTime.settings",
  pending: "echoWebTime.pending",
  clientId: "echoWebTime.clientId",
};
const SOURCE = {
  protocol: readFileSync(path.join(ROOT, "shared", "protocol.js"), "utf8"),
  tracker: readFileSync(path.join(ROOT, "shared", "tracker.js"), "utf8"),
  extApi: readFileSync(path.join(ROOT, "shared", "ext-api.js"), "utf8"),
  background: readFileSync(path.join(ROOT, "chrome", "background.js"), "utf8"),
};
const CHROME_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36";
const EDGE_UA = CHROME_UA + " Edg/128.0.0.0";

const nextTick = () => new Promise((resolve) => setImmediate(resolve));

async function flush(rounds = 4) {
  for (let i = 0; i < rounds; i += 1) await nextTick();
}

class FakeClock {
  constructor(start) {
    this.now = start;
    this.timers = new Map();
    this.nextId = 1;
  }
  setTimeout(fn, delay = 0, ...args) {
    const id = this.nextId++;
    this.timers.set(id, { fn, args, at: this.now + Math.max(0, Number(delay) || 0), interval: null });
    return id;
  }
  clearTimeout(id) {
    this.timers.delete(id);
  }
  setInterval(fn, delay = 0, ...args) {
    const id = this.nextId++;
    const interval = Math.max(1, Number(delay) || 0);
    this.timers.set(id, { fn, args, at: this.now + interval, interval });
    return id;
  }
  clearInterval(id) {
    this.timers.delete(id);
  }
  async advance(ms) {
    const target = this.now + ms;
    let guard = 0;
    for (;;) {
      let pickedId = null;
      let picked = null;
      for (const [id, timer] of this.timers) {
        if (timer.at > target) continue;
        if (picked === null || timer.at < picked.at || (timer.at === picked.at && id < pickedId)) {
          picked = timer;
          pickedId = id;
        }
      }
      if (picked === null) break;
      this.now = picked.at;
      if (picked.interval !== null) picked.at = this.now + picked.interval;
      else this.timers.delete(pickedId);
      picked.fn(...picked.args);
      await flush(3);
      if (++guard > 20000) throw new Error("fake clock timer loop did not converge");
    }
    this.now = target;
    await flush(5);
  }
}

class FakeWebSocket {
  static instances = [];
  constructor(url) {
    this.url = url;
    this.readyState = 0; // CONNECTING
    this.sent = [];
    this.onopen = null;
    this.onmessage = null;
    this.onerror = null;
    this.onclose = null;
    this.closedByClient = false;
    FakeWebSocket.instances.push(this);
  }
  send(data) {
    if (this.readyState !== 1) throw new Error("FakeWebSocket is not open");
    this.sent.push(String(data));
  }
  close() {
    this.closedByClient = true;
    if (this.readyState === 3) return;
    this.readyState = 3;
    const onclose = this.onclose;
    this.onopen = null;
    this.onmessage = null;
    this.onerror = null;
    this.onclose = null;
    if (onclose) onclose({ code: 1000 });
  }
  accept() {
    if (this.readyState !== 0) throw new Error("FakeWebSocket is not connecting");
    this.readyState = 1;
    if (this.onopen) this.onopen({});
  }
  fail() {
    if (this.readyState === 3) return;
    this.readyState = 3;
    const onerror = this.onerror;
    const onclose = this.onclose;
    if (onerror) onerror({});
    if (onclose) onclose({ code: 1006 });
  }
  serverClose(code = 1000) {
    if (this.readyState === 3) return;
    this.readyState = 3;
    if (this.onclose) this.onclose({ code });
  }
  serverSend(data) {
    if (this.readyState !== 1) throw new Error("FakeWebSocket is not open");
    if (this.onmessage) this.onmessage({ data: typeof data === "string" ? data : JSON.stringify(data) });
  }
  frames() {
    return this.sent.map((raw) => JSON.parse(raw));
  }
}

function makeEvent(listeners) {
  return {
    addListener(fn) {
      listeners.push(fn);
    },
    removeListener(fn) {
      const index = listeners.indexOf(fn);
      if (index >= 0) listeners.splice(index, 1);
    },
  };
}

async function startHarness(options = {}) {
  FakeWebSocket.instances = [];
  const clock = new FakeClock(options.startNow ?? T0);
  const store = options.store ?? {};
  const logs = [];
  const fakeConsole = {
    log: (...args) => logs.push(["log", ...args]),
    warn: (...args) => logs.push(["warn", ...args]),
    error: (...args) => logs.push(["error", ...args]),
  };

  const listeners = {
    message: [],
    tabActivated: [],
    tabUpdated: [],
    windowFocus: [],
    alarm: [],
    idle: [],
    storage: [],
    permissionsAdded: [],
    permissionsRemoved: [],
  };
  let windowFocused = options.focused !== false;
  let activeTab =
    options.activeTab === null
      ? null
      : { ...(options.activeTab ?? { id: 11, url: "https://example.com/read?token=abc#part", title: "  Example Article  " }) };
  let idleState = options.idleState ?? "active";
  const actionCalls = [];
  const queryCounts = { windows: 0, activeTabs: 0, allTabs: 0 };
  const alarmTimers = new Map();
  const iconRequests = [];
  const nameRequests = [];
  let siteAccess = options.siteAccess ?? false;

  const storageLocal = {
    get(keys, callback) {
      setImmediate(() => {
        const list = Array.isArray(keys) ? keys : [keys];
        const result = {};
        for (const key of list) {
          if (Object.prototype.hasOwnProperty.call(store, key)) result[key] = structuredClone(store[key]);
        }
        callback(result);
      });
    },
    set(items, callback) {
      setImmediate(() => {
        for (const [key, value] of Object.entries(items)) store[key] = structuredClone(value);
        if (callback) callback();
      });
    },
    remove(keys, callback) {
      setImmediate(() => {
        for (const key of Array.isArray(keys) ? keys : [keys]) delete store[key];
        if (callback) callback();
      });
    },
  };

  const runtime = {
    lastError: undefined,
    onMessage: makeEvent(listeners.message),
    getManifest: () => ({ version: "1.0.2" }),
    getURL: (pathname) => "chrome-extension://echo" + pathname,
  };

  const idle = {
    detectionInterval: null,
    setDetectionInterval(seconds) {
      this.detectionInterval = seconds;
    },
    queryState(seconds, callback) {
      this.detectionInterval = seconds;
      queueMicrotask(() => callback(idleState));
    },
    onStateChanged: makeEvent(listeners.idle),
  };

  const tabs = {
    onActivated: makeEvent(listeners.tabActivated),
    onUpdated: makeEvent(listeners.tabUpdated),
    query(query, callback) {
      queueMicrotask(() => {
        if (query?.active) {
          queryCounts.activeTabs += 1;
          callback(query.windowId === 1 && activeTab ? [{ ...activeTab, active: true }] : []);
        } else {
          queryCounts.allTabs += 1;
          callback(options.openTabs ?? []);
        }
      });
    },
  };

  const windows = {
    onFocusChanged: makeEvent(listeners.windowFocus),
    getLastFocused(query, callback) {
      queryCounts.windows += 1;
      queueMicrotask(() => callback({ id: 1, focused: windowFocused, type: "normal" }));
    },
  };

  const action = {
    setBadgeText(details, callback) {
      actionCalls.push(["setBadgeText", details.text]);
      queueMicrotask(() => callback && callback());
    },
    setBadgeBackgroundColor(details, callback) {
      actionCalls.push(["setBadgeBackgroundColor", details.color]);
      queueMicrotask(() => callback && callback());
    },
    setTitle(details, callback) {
      actionCalls.push(["setTitle", details.title]);
      queueMicrotask(() => callback && callback());
    },
  };

  const chrome = {
    runtime,
    storage: { local: storageLocal, onChanged: makeEvent(listeners.storage) },
    windows,
    tabs,
    idle,
    action,
    permissions: {
      contains(_permission, callback) {
        queueMicrotask(() => callback(siteAccess));
      },
      onAdded: makeEvent(listeners.permissionsAdded),
      onRemoved: makeEvent(listeners.permissionsRemoved),
    },
    scripting: {
      executeScript(details, callback) {
        nameRequests.push(details.target.tabId);
        queueMicrotask(() => callback([{ result: options.siteName }]));
      },
    },
    alarms: {
      onAlarm: makeEvent(listeners.alarm),
      create(name, { delayInMinutes }) {
        clock.clearTimeout(alarmTimers.get(name));
        alarmTimers.set(name, clock.setTimeout(() => {
          alarmTimers.delete(name);
          for (const listener of listeners.alarm) listener({ name });
        }, delayInMinutes * 60_000));
      },
      clear(name, callback) {
        clock.clearTimeout(alarmTimers.get(name));
        queueMicrotask(() => callback(alarmTimers.delete(name)));
      },
    },
  };

  const sandbox = {
    chrome,
    WebSocket: FakeWebSocket,
    console: fakeConsole,
    setTimeout: clock.setTimeout.bind(clock),
    clearTimeout: clock.clearTimeout.bind(clock),
    setInterval: clock.setInterval.bind(clock),
    clearInterval: clock.clearInterval.bind(clock),
    Date: { now: () => clock.now },
    crypto: webcrypto,
    URL,
    btoa,
    async fetch(url) {
      iconRequests.push(url);
      return { ok: true, arrayBuffer: async () => Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10).buffer };
    },
    navigator: { userAgent: options.userAgent ?? CHROME_UA },
  };
  const context = vm.createContext(sandbox);
  vm.runInContext(SOURCE.protocol, context, { filename: "shared/protocol.js" });
  vm.runInContext(SOURCE.tracker, context, { filename: "shared/tracker.js" });
  vm.runInContext(SOURCE.extApi, context, { filename: "shared/ext-api.js" });
  vm.runInContext(SOURCE.background, context, { filename: "background.js" });
  await flush(8);

  function sendMessage(message) {
    return new Promise((resolve, reject) => {
      let settled = false;
      const finish = (value) => {
        if (settled) return;
        settled = true;
        resolve(value);
      };
      let async = false;
      for (const listener of listeners.message.slice()) {
        let result;
        try {
          result = listener(message, { id: "echo-web-time@test" }, finish);
        } catch (err) {
          reject(err);
          return;
        }
        if (result === true) async = true;
        else if (result && typeof result.then === "function") {
          async = true;
          result.then(finish, reject);
        }
      }
      if (!async && !settled) resolve(undefined);
    });
  }

  const harness = {
    clock,
    store,
    logs,
    listeners,
    chrome,
    actionCalls,
    queryCounts,
    iconRequests,
    nameRequests,
    websockets: FakeWebSocket.instances,
    get activeTab() {
      return activeTab;
    },
    setActiveTab(tab) {
      activeTab = tab ? { ...tab } : null;
    },
    setFocused(value) {
      windowFocused = Boolean(value);
    },
    setIdleState(value) {
      idleState = value;
    },
    setSiteAccess(value) {
      siteAccess = value;
      this.fire(value ? "permissionsAdded" : "permissionsRemoved");
    },
    fire(name, ...args) {
      for (const listener of listeners[name].slice()) listener(...args);
    },
    async flush(rounds = 5) {
      await flush(rounds);
    },
    async advance(ms) {
      await clock.advance(ms);
    },
    async sendMessage(message) {
      return sendMessage(message);
    },
    async status() {
      const response = await sendMessage({ type: "echo-web-time:get-status" });
      assert.ok(response && response.ok, "get-status should succeed");
      return response.status;
    },
    async saveSettings(settings) {
      return sendMessage({ type: "echo-web-time:save-settings", settings });
    },
    ws(index = 0) {
      return FakeWebSocket.instances[index];
    },
    async accept(index = 0) {
      FakeWebSocket.instances[index].accept();
      await flush(5);
    },
    async serverSend(data, index = 0) {
      FakeWebSocket.instances[index].serverSend(data);
      await flush(5);
    },
    async reject(index = 0) {
      FakeWebSocket.instances[index].fail();
      await flush(5);
    },
    async serverClose(index = 0) {
      FakeWebSocket.instances[index].serverClose();
      await flush(5);
    },
  };

  assert.equal(FakeWebSocket.instances.length, options.expectedSockets ?? 1);
  return harness;
}

function pageFrames(ws) {
  return ws.frames().filter((frame) => frame.type === "page");
}

function allPageEvents(ws) {
  const events = [];
  for (const frame of ws.frames()) {
    if (frame.type === "page") events.push(frame);
    if (frame.type === "events") events.push(...frame.events);
  }
  return events;
}

test("启动握手：持久化 clientId，发送 hello，按 60 秒分片发送 page，持久化 pending 并在 ack 后移除", async () => {
  const h = await startHarness({ userAgent: EDGE_UA });

  // Boot persisted a fresh UUID clientId and the default settings.
  const clientId = h.store[KEYS.clientId];
  assert.match(clientId, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i);
  assert.deepEqual(h.store[KEYS.settings], { port: 19808, token: "", idlePause: true });
  assert.equal(h.ws().url, "ws://127.0.0.1:19808/echo-web");
  assert.equal(h.chrome.idle.detectionInterval, 300);

  await h.accept();
  const ws = h.ws();
  assert.equal(ws.frames()[0].type, "hello");
  assert.deepEqual(ws.frames()[0], {
    type: "hello",
    protocol: 1,
    version: "1.0.2",
    clientId,
    browser: "Edge",
    token: "",
  });
  assert.equal(ws.frames().length, 1, "nothing pending yet");

  await h.serverSend({ type: "hello_ack", protocol: 1, server: "EchoDaemon", state: "active", tokenOk: true });
  let status = await h.status();
  assert.equal(status.state, "connected");
  assert.equal(status.label, "已连接");
  assert.equal(status.current.domain, "example.com");
  assert.equal(status.current.title, "Example Article");
  assert.equal(status.pendingCount, 0);

  // Ten seconds in: still inside the first slice.
  await h.advance(10_000);
  assert.equal(pageFrames(ws).length, 0);

  // Title change without URL change must not reset timing.
  h.setActiveTab({ id: 11, url: "https://example.com/read?token=abc#part", title: "  新标题  " });
  h.fire("tabUpdated", 11, { title: "  新标题  " }, { id: 11, active: true });
  await h.flush();
  for (let i = 0; i < 5; i += 1) await h.advance(10_000);

  const framesAt60 = pageFrames(ws);
  assert.equal(framesAt60.length, 1);
  const page = framesAt60[0];
  assert.equal(page.type, "page");
  assert.match(page.eventId, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i);
  assert.equal(page.url, "https://example.com/read");
  assert.equal(page.title, "新标题");
  assert.equal(page.startTs, Math.floor(T0 / 1000));
  assert.equal(page.duration, 60);
  assert.deepEqual(Object.keys(page).sort(), ["duration", "eventId", "startTs", "title", "type", "url"]);

  // Event was persisted before it was sent.
  assert.equal(h.store[KEYS.pending].length, 1);
  assert.deepEqual(h.store[KEYS.pending][0], page);
  status = await h.status();
  assert.equal(status.pendingCount, 1);
  assert.ok(h.actionCalls.some(([name, value]) => name === "setBadgeText" && value === "1"));

  // Ack removes it from pending and storage; discarded=true behaves the same.
  await h.serverSend({ type: "ack", eventIds: [page.eventId], discarded: false });
  assert.equal(h.store[KEYS.pending].length, 0);
  status = await h.status();
  assert.equal(status.pendingCount, 0);
  assert.ok(h.actionCalls.some(([name, value]) => name === "setBadgeText" && value === ""));

  // Next slice continues from +60s with no lost seconds.
  await h.advance(60_000);
  const second = pageFrames(ws)[1];
  assert.ok(second, "second slice should be emitted");
  assert.equal(second.startTs, page.startTs + 60);
  assert.equal(second.duration, 60);
  assert.equal(second.title, "新标题");
  await h.serverSend({ type: "ack", eventIds: [second.eventId], discarded: true });
  assert.equal(h.store[KEYS.pending].length, 0);
});

test("焦点窗口与活动标签：失焦立即结算并停止，重新聚焦后重新开始，后台标签更新不触发检查", async () => {
  const h = await startHarness();
  await h.accept();
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true });
  const ws = h.ws();

  await h.advance(10_000);
  h.setFocused(false);
  h.fire("windowFocus", -1);
  await h.flush();
  let status = await h.status();
  assert.equal(status.current, null);
  assert.equal(status.connected, true, "browser unfocus is not a connection loss");
  let pages = pageFrames(ws);
  assert.equal(pages.length, 1);
  assert.equal(pages[0].duration, 10);
  await h.serverSend({ type: "ack", eventIds: [pages[0].eventId], discarded: false });

  await h.advance(10_000);
  assert.equal(pageFrames(ws).length, 1, "no counting while browser is unfocused");

  // Focus returns; checkNow starts a fresh slice at +20s.
  h.setFocused(true);
  h.fire("windowFocus", 1);
  await h.flush();
  status = await h.status();
  assert.equal(status.current.domain, "example.com");

  // Switching tabs at +25s settles A with 5s and starts B.
  await h.advance(5_000);
  h.setActiveTab({ id: 12, url: "https://other.example/notes?x=1#y", title: "Other Notes" });
  h.fire("tabActivated", { tabId: 12, windowId: 1 });
  await h.flush();
  pages = pageFrames(ws);
  assert.equal(pages.length, 2);
  assert.equal(pages[1].url, "https://example.com/read");
  assert.equal(pages[1].duration, 5);
  assert.equal(pages[1].startTs, Math.floor((T0 + 20_000) / 1000));
  status = await h.status();
  assert.equal(status.current.domain, "other.example");
  await h.serverSend({ type: "ack", eventIds: [pages[1].eventId], discarded: false });

  // Background-tab title updates are ignored; active-tab URL changes are applied.
  await h.advance(5_000);
  h.fire("tabUpdated", 99, { title: "Background noise" }, { id: 99, active: false });
  await h.flush();
  assert.equal((await h.status()).current.domain, "other.example");

  h.setActiveTab({ id: 12, url: "chrome://extensions/", title: "Extensions" });
  h.fire("tabUpdated", 12, { url: "chrome://extensions/" }, { id: 12, active: true });
  await h.flush();
  pages = pageFrames(ws);
  assert.equal(pages.length, 3);
  assert.equal(pages[2].url, "https://other.example/notes");
  assert.equal(pages[2].duration, 5);
  assert.equal(pages[2].startTs, Math.floor((T0 + 25_000) / 1000));
  status = await h.status();
  assert.equal(status.current, null, "internal pages are not tracked");
  assert.equal(status.state, "connected");
  await h.advance(5_000);
  assert.equal(pageFrames(ws).length, 3, "internal pages never accumulate time");
  assert.equal((await h.status()).current, null);
});

test("稳定页面每分钟只复核四次，失焦或暂停时不轮询浏览器", async () => {
  const h = await startHarness();
  await h.accept();
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true });
  const initial = { ...h.queryCounts };
  await h.advance(60_000);
  assert.equal(h.queryCounts.windows - initial.windows, 4);
  assert.equal(h.queryCounts.activeTabs - initial.activeTabs, 4);

  h.setFocused(false);
  h.fire("windowFocus", -1);
  await h.flush();
  const unfocused = { ...h.queryCounts };
  h.fire("tabUpdated", 99, { title: "Other window" }, { active: true, windowId: 2 });
  await h.advance(60_000);
  assert.deepEqual(h.queryCounts, unfocused);

  await h.serverSend("sleep");
  h.setFocused(true);
  h.fire("windowFocus", 1);
  await h.advance(60_000);
  assert.deepEqual(h.queryCounts, unfocused);
  await h.serverSend("wake");
  assert.equal((await h.status()).current.domain, "example.com");
});

test("Chrome 的重连闹钟可在 JS 定时器丢失后唤醒重试", async () => {
  const h = await startHarness({ focused: false });
  await h.reject();
  for (const [id, timer] of h.clock.timers) {
    if (timer.at === T0 + 10_000) h.clock.clearTimeout(id);
  }
  await h.advance(59_999);
  assert.equal(h.websockets.length, 1);
  await h.advance(1);
  assert.equal(h.websockets.length, 2);
  await h.accept(1);
  assert.equal((await h.status()).connected, true);
});

test("打开的标签页只在握手成功后限量补图，重连时不重复扫描", async () => {
  const openTabs = Array.from({ length: 30 }, (_, i) => ({
    url: `https://site-${i}.test/`,
    favIconUrl: `https://site-${i}.test/favicon.ico`,
  }));
  const h = await startHarness({ openTabs, activeTab: null });
  await h.accept();
  assert.equal(h.queryCounts.allTabs, 0);
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true });
  assert.equal(h.queryCounts.allTabs, 1);
  assert.equal(h.iconRequests.length, 16);
  assert.equal(new URL(h.iconRequests[0]).searchParams.get("pageUrl"), openTabs[0].url);
  const frames = h.ws().frames().filter((frame) => frame.type === "icons");
  assert.equal(frames.length, 1);
  assert.equal(frames[0].icons.length, 16);
  await h.serverClose();
  await h.advance(10_000);
  await h.accept(1);
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true }, 1);
  assert.equal(h.queryCounts.allTabs, 1);
});

test("网页加载后从活动标签采集站名和图标，站名授权独立于计时和 Chrome 图标", async () => {
  const tab = { id: 11, url: "https://example.com/article?query=1#section", title: "Article title", status: "loading" };
  const siteName = { host: "example.com", name: "Example Journal" };
  const h = await startHarness({ activeTab: tab, siteName });
  await h.accept();
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true, siteNames: true });
  assert.equal(h.iconRequests.length, 0);
  assert.equal(h.nameRequests.length, 0);

  const loaded = { ...tab, status: "complete", favIconUrl: "https://example.com/favicon.ico" };
  h.setActiveTab(loaded);
  h.fire("tabUpdated", tab.id, { status: "complete", favIconUrl: loaded.favIconUrl }, { ...loaded, active: true });
  await h.flush();
  assert.equal(h.iconRequests.length, 1);
  assert.equal(new URL(h.iconRequests[0]).searchParams.get("pageUrl"), tab.url);
  assert.equal(h.nameRequests.length, 0);

  h.setSiteAccess(true);
  await h.flush();
  assert.deepEqual(h.nameRequests, [tab.id]);
  assert.deepEqual(h.ws().frames().find((frame) => frame.type === "site_name"), { type: "site_name", ...siteName });
  h.setActiveTab({ ...loaded, title: "Updated article title" });
  h.fire("tabUpdated", tab.id, { title: "Updated article title" }, { ...loaded, active: true });
  await h.advance(15_000);
  assert.equal(h.iconRequests.length, 1);
  assert.deepEqual(h.nameRequests, [tab.id]);
  h.setSiteAccess(false);
  await h.flush();
  assert.equal((await h.status()).current.title, "Updated article title");
});

test("离线暂停：断线后重连连续失败 5 次（约 50 秒）才暂停并结算，onopen 清零并恢复", async () => {
  const h = await startHarness();
  await h.accept(0);
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true });
  const ws1 = h.ws(0);

  await h.advance(5_000);
  await h.serverClose(0);

  let status = await h.status();
  assert.equal(status.connected, false);
  assert.equal(status.offlinePaused, false);
  assert.equal(status.failures, 0);
  assert.equal(status.current.domain, "example.com", "brief disconnect keeps counting");

  // Four failed reconnect attempts: still counting, not yet offline-paused.
  for (let attempt = 1; attempt <= 4; attempt += 1) {
    await h.advance(10_000);
    assert.equal(h.websockets.length, attempt + 1, `reconnect attempt ${attempt} should create a socket`);
    await h.reject(attempt);
    status = await h.status();
    assert.equal(status.failures, attempt);
    assert.equal(status.offlinePaused, false, `attempt ${attempt} must not pause yet`);
    assert.equal(status.current.domain, "example.com");
    assert.equal(pageFrames(ws1).length, 0, "less than 60s elapsed, still in the first slice");
  }

  // Fifth failed attempt at +50s after the drop: pause and settle.
  await h.advance(10_000);
  assert.equal(h.websockets.length, 6);
  await h.reject(5);
  status = await h.status();
  assert.equal(status.failures, 5);
  assert.equal(status.offlinePaused, true);
  assert.equal(status.state, "waiting");
  assert.equal(status.label, "等待服务");
  assert.equal(status.current, null);
  assert.equal(h.clock.now, T0 + 55_000);
  assert.equal(h.store[KEYS.pending].length, 1);
  const settled = h.store[KEYS.pending][0];
  assert.equal(settled.duration, 55);
  assert.equal(settled.startTs, Math.floor(T0 / 1000));

  // Retries continue while waiting; another failure does not emit extra events.
  await h.advance(10_000);
  assert.equal(h.websockets.length, 7);
  await h.reject(6);
  status = await h.status();
  assert.equal(status.offlinePaused, true);
  assert.equal(h.store[KEYS.pending].length, 1, "no counting during offline pause");

  // After another minute the next retry opens and flushes pending.
  await h.advance(59_999);
  assert.equal(h.websockets.length, 7);
  await h.advance(1);
  assert.equal(h.websockets.length, 8);
  await h.accept(7);
  status = await h.status();
  assert.equal(status.failures, 0);
  assert.equal(status.offlinePaused, false);
  assert.equal(status.connected, true);
  const ws8 = h.ws(7);
  assert.equal(ws8.frames()[0].type, "hello");
  assert.equal(ws8.frames()[1].type, "events");
  assert.deepEqual(ws8.frames()[1].events, [settled]);
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true }, 7);
  status = await h.status();
  assert.equal(status.state, "connected");
  assert.equal(status.current.domain, "example.com");
  await h.serverSend({ type: "ack", eventIds: [settled.eventId], discarded: false }, 7);
  assert.equal(h.store[KEYS.pending].length, 0);

  // Counting resumes from the new slice start (open time +125s).
  await h.advance(60_000);
  const resumed = pageFrames(ws8);
  assert.equal(resumed.length, 1);
  assert.equal(resumed[0].startTs, Math.floor((T0 + 125_000) / 1000));
  assert.equal(resumed[0].duration, 60);
});

test("服务端 sleep/wake：hello_ack sleep 与纯文本、JSON 控制帧都生效；重连打开不擅自解除暂停", async () => {
  const h = await startHarness();
  await h.accept(0);
  const ws1 = h.ws(0);

  // hello_ack says sleep: immediately pause and settle (10s elapsed).
  await h.advance(10_000);
  await h.serverSend({ type: "hello_ack", protocol: 1, server: "EchoDaemon", state: "sleep", tokenOk: true });
  let status = await h.status();
  assert.equal(status.state, "paused");
  assert.equal(status.label, "已暂停");
  assert.equal(status.serverPaused, true);
  assert.equal(status.current, null);
  assert.equal(pageFrames(ws1).length, 1);
  assert.equal(pageFrames(ws1)[0].duration, 10);
  await h.serverSend({ type: "ack", eventIds: [pageFrames(ws1)[0].eventId], discarded: false });

  // Plain "wake" resumes and immediately re-checks; checks every 10s.
  await h.advance(20_000);
  assert.equal(pageFrames(ws1).length, 1, "nothing counted while server-paused");
  await h.serverSend("wake");
  status = await h.status();
  assert.equal(status.state, "connected");
  assert.equal(status.current.domain, "example.com");
  const wakeAt = T0 + 30_000;
  for (let i = 0; i < 6; i += 1) await h.advance(10_000);
  let pages = pageFrames(ws1);
  assert.equal(pages.length, 2);
  assert.equal(pages[1].duration, 60);
  assert.equal(pages[1].startTs, Math.floor(wakeAt / 1000));
  await h.serverSend({ type: "ack", eventIds: [pages[1].eventId], discarded: false });

  // JSON sleep frame pauses; connection drops and reconnects while paused.
  await h.serverSend({ type: "sleep" });
  status = await h.status();
  assert.equal(status.serverPaused, true);
  assert.equal(status.current, null);
  await h.serverClose(0);
  await h.advance(10_000);
  assert.equal(h.websockets.length, 2);
  await h.accept(1);
  status = await h.status();
  assert.equal(status.connected, true);
  assert.equal(status.serverPaused, true, "onopen must not assume the server is awake");
  assert.equal(status.state, "paused");
  assert.equal(status.current, null);
  const ws2 = h.ws(1);
  assert.equal(ws2.frames()[0].type, "hello");
  const beforeWake = pageFrames(ws2).length;
  await h.advance(15_000);
  assert.equal(pageFrames(ws2).length, beforeWake, "still paused after reconnect until hello_ack/wake");

  // hello_ack active on the new connection unpauses and immediately re-checks.
  const resumeAt = T0 + 30_000 + 60_000 + 10_000 + 15_000;
  await h.serverSend({ type: "hello_ack", protocol: 1, server: "EchoDaemon", state: "active", tokenOk: true }, 1);
  status = await h.status();
  assert.equal(status.state, "connected");
  assert.equal(status.current.domain, "example.com");
  for (let i = 0; i < 6; i += 1) await h.advance(10_000);
  pages = pageFrames(ws2);
  assert.equal(pages.length, 1);
  assert.equal(pages[0].startTs, Math.floor(resumeAt / 1000));
  assert.equal(pages[0].duration, 60);

  // JSON wake works too.
  await h.serverSend({ type: "sleep" }, 1);
  assert.equal((await h.status()).state, "paused");
  await h.serverSend({ type: "wake" }, 1);
  assert.equal((await h.status()).state, "connected");
});

test("unauthorized：暂停并停止重连，保留 pending；保存新设置后才重连", async () => {
  const h = await startHarness();
  await h.accept(0);
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true });
  const ws1 = h.ws(0);
  await h.advance(5_000);

  await h.serverSend({ type: "error", code: "unauthorized" });
  let status = await h.status();
  assert.equal(status.state, "unauthorized");
  assert.equal(status.label, "未授权");
  assert.equal(status.unauthorized, true);
  assert.equal(status.serverPaused, true);
  assert.equal(status.current, null);
  assert.equal(h.store[KEYS.pending].length, 1);
  assert.equal(h.store[KEYS.pending][0].duration, 5);
  assert.equal(ws1.readyState, 3, "unauthorized socket is closed by the client");

  // No reconnect attempts for a long time while unauthorized.
  await h.advance(120_000);
  assert.equal(h.websockets.length, 1, "must not reconnect while unauthorized");
  assert.equal((await h.status()).state, "unauthorized");

  // Invalid settings are rejected without touching stored settings or reconnecting.
  const bad = await h.saveSettings({ port: 0, token: "new", idlePause: true });
  assert.equal(bad.ok, false);
  assert.match(bad.error, /端口/);
  assert.deepEqual(h.store[KEYS.settings], { port: 19808, token: "", idlePause: true });
  assert.equal(h.websockets.length, 1);

  // Saving valid settings persists, clears unauthorized, and connects immediately.
  const saved = await h.saveSettings({ port: 19999, token: "s3cret", idlePause: true });
  assert.equal(saved.ok, true);
  assert.deepEqual(h.store[KEYS.settings], { port: 19999, token: "s3cret", idlePause: true });
  assert.equal(h.websockets.length, 2);
  const ws2 = h.ws(1);
  assert.equal(ws2.url, "ws://127.0.0.1:19999/echo-web");
  await h.accept(1);
  const hello = ws2.frames()[0];
  assert.equal(hello.type, "hello");
  assert.equal(hello.token, "s3cret");
  assert.equal(hello.clientId, h.store[KEYS.clientId]);
  // Still paused until the new hello_ack says active.
  status = await h.status();
  assert.equal(status.serverPaused, true);
  assert.equal(status.unauthorized, false);
  await h.serverSend({ type: "hello_ack", protocol: 1, server: "EchoDaemon", state: "active", tokenOk: true }, 1);
  status = await h.status();
  assert.equal(status.state, "connected");
  assert.equal(status.current.domain, "example.com");
  // The event buffered during the unauthorized period is flushed after hello.
  assert.equal(ws2.frames()[1].type, "events");
  assert.equal(ws2.frames()[1].events[0].eventId, h.store[KEYS.pending][0].eventId);
});

test("后台重启后保留未授权状态，保存设置即可恢复连接", async () => {
  const store = {};
  const first = await startHarness({ store });
  await first.accept();
  await first.serverSend({ type: "error", code: "unauthorized" });

  const restarted = await startHarness({ store, expectedSockets: 0 });
  assert.equal((await restarted.status()).state, "unauthorized");
  await restarted.advance(120_000);
  assert.equal(restarted.websockets.length, 0);
  assert.equal((await restarted.saveSettings({ port: 19808, token: "new", idlePause: true })).ok, true);
  assert.equal(restarted.websockets.length, 1);
});

test("空闲检测：idlePause=true 时 idle/locked 暂停、active 恢复；idlePause=false 时忽略", async () => {
  const h = await startHarness();
  await h.accept(0);
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true });
  const ws1 = h.ws(0);
  await h.advance(10_000);

  h.fire("idle", "idle");
  await h.flush();
  let status = await h.status();
  assert.equal(status.state, "idle");
  assert.equal(status.label, "离开电脑");
  assert.equal(status.idleAway, true);
  assert.equal(status.current, null);
  let pages = pageFrames(ws1);
  assert.equal(pages.length, 1);
  assert.equal(pages[0].duration, 10);
  await h.serverSend({ type: "ack", eventIds: [pages[0].eventId], discarded: false });

  await h.advance(15_000);
  assert.equal(pageFrames(ws1).length, 1);
  h.fire("idle", "locked");
  await h.flush();
  assert.equal((await h.status()).idleAway, true);

  // Back to active: resume and immediately re-check (t = T0 + 25s).
  h.fire("idle", "active");
  await h.flush();
  status = await h.status();
  assert.equal(status.idleAway, false);
  assert.equal(status.state, "connected");
  assert.equal(status.current.domain, "example.com");
  const resumedAt = T0 + 25_000;
  for (let i = 0; i < 6; i += 1) await h.advance(10_000);
  pages = pageFrames(ws1);
  assert.equal(pages.length, 2);
  assert.equal(pages[1].duration, 60);
  assert.equal(pages[1].startTs, Math.floor(resumedAt / 1000));

  // Turn idlePause off via popup save; background reconnects, idle events ignored.
  const saved = await h.saveSettings({ port: 19808, token: "", idlePause: false });
  assert.equal(saved.ok, true);
  assert.deepEqual(h.store[KEYS.settings], { port: 19808, token: "", idlePause: false });
  assert.equal(h.websockets.length, 2);
  await h.accept(1);
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true }, 1);
  const ws2 = h.ws(1);
  h.fire("idle", "idle");
  await h.flush();
  status = await h.status();
  assert.equal(status.idleAway, false);
  assert.equal(status.state, "connected");
  assert.equal(status.current.domain, "example.com");
  await h.advance(60_000);
  pages = pageFrames(ws2);
  assert.ok(pages.length >= 1);
  assert.equal(pages[0].duration, 60, "idle ignored while idlePause=false");
});

test("重启恢复：从 storage 恢复 clientId、settings、pending 并在重连后分批补发（每批 ≤ 50）", async () => {
  const pending = Array.from({ length: 120 }, (_, i) => ({
    type: "page",
    eventId: `11111111-1111-4111-8111-${String(i).padStart(12, "0")}`,
    url: `https://example.com/p${i}?secret=1#x`,
    title: `  Page ${i}  `,
    startTs: 1700000000 + i * 60,
    duration: 60,
  }));
  const store = {
    [KEYS.clientId]: "22222222-2222-4222-8222-222222222222",
    [KEYS.settings]: { port: 18888, token: "tok", idlePause: false },
    [KEYS.pending]: pending,
  };

  // First worker instance: boot restores everything and persists a sanitized queue when acked.
  const h1 = await startHarness({ store, idleState: "idle" });
  assert.equal(h1.ws().url, "ws://127.0.0.1:18888/echo-web");
  assert.equal(h1.chrome.idle.detectionInterval, null, "idlePause=false must not configure idle detection");
  await h1.accept(0);
  const ws1 = h1.ws(0);
  await h1.flush(8);
  assert.equal(ws1.frames()[0].type, "hello");
  assert.equal(ws1.frames()[0].clientId, "22222222-2222-4222-8222-222222222222");
  assert.equal(ws1.frames()[0].token, "tok");
  const frames = ws1.frames().slice(1);
  assert.deepEqual(frames.map((frame) => frame.type), ["events", "events", "events"]);
  assert.deepEqual(frames.map((frame) => frame.events.length), [50, 50, 20]);
  const sentEvents = frames.flatMap((frame) => frame.events);
  assert.equal(sentEvents.length, 120);
  assert.equal(sentEvents[0].url, "https://example.com/p0");
  assert.equal(sentEvents[0].title, "Page 0");
  assert.ok(sentEvents.every((event) => !event.url.includes("?")));
  assert.equal(new Set(sentEvents.map((event) => event.eventId)).size, 120);

  // Ack the first 70; remaining 50 stay pending and are persisted.
  await h1.serverSend({ type: "ack", eventIds: sentEvents.slice(0, 70).map((event) => event.eventId), discarded: false });
  assert.equal(h1.store[KEYS.pending].length, 50);
  assert.equal(h1.store[KEYS.pending][0].eventId, sentEvents[70].eventId);
  // The 20s heartbeat also resends only the 50 unacked events.
  await h1.advance(20_000);
  const resent = ws1.frames().filter((frame) => frame.type === "events");
  assert.equal(resent.length, 4);
  assert.equal(resent[3].events.length, 50);
  assert.equal(resent[3].events[0].eventId, sentEvents[70].eventId);

  // Simulate service-worker termination and restart with the same storage.
  // (Old timers are irrelevant because the old clock is discarded.)
  const beforeRestart = structuredClone(store);
  assert.equal(beforeRestart[KEYS.pending].length, 50);
  const h2 = await startHarness({ store, idleState: "active" });
  await h2.accept(0);
  const ws2 = h2.ws(0);
  await h2.flush(8);
  assert.equal(ws2.frames()[0].type, "hello");
  assert.equal(ws2.frames()[0].clientId, "22222222-2222-4222-8222-222222222222");
  assert.equal(ws2.frames()[0].token, "tok");
  const restoredBatches = ws2.frames().slice(1);
  assert.equal(restoredBatches.length, 1);
  assert.equal(restoredBatches[0].type, "events");
  assert.equal(restoredBatches[0].events.length, 50);
  assert.equal(restoredBatches[0].events[0].eventId, sentEvents[70].eventId);
});

test("pending 上限 2000：超限丢最旧，其余持久化并按 50 条分批重发", async () => {
  const pending = Array.from({ length: 2000 }, (_, i) => ({
    type: "page",
    eventId: `33333333-3333-4333-8333-${String(i).padStart(12, "0")}`,
    url: "https://example.com/",
    title: "t",
    startTs: 1700000000 + i,
    duration: 1,
  }));
  const store = {
    [KEYS.clientId]: "44444444-4444-4444-8444-444444444444",
    [KEYS.settings]: { port: 19808, token: "", idlePause: true },
    [KEYS.pending]: pending,
  };
  const h = await startHarness({ store });
  await h.accept(0);
  const ws = h.ws(0);
  await h.flush(8);
  const batches = ws.frames().slice(1);
  assert.equal(batches.length, 40);
  assert.ok(batches.every((frame) => frame.type === "events" && frame.events.length === 50));
  // At the 60s rollover a new event is added: oldest pending entry is dropped.
  await h.serverSend({ type: "hello_ack", state: "active", tokenOk: true });
  await h.advance(60_000);
  assert.equal(h.store[KEYS.pending].length, 2000);
  assert.equal(h.store[KEYS.pending][0].eventId, pending[1].eventId);
  assert.equal(h.store[KEYS.pending][1999].duration, 60);
  const newest = h.store[KEYS.pending][1999];
  // New event was sent as a single page frame (after persistence).
  const singles = ws.frames().filter((frame) => frame.type === "page");
  assert.equal(singles.length, 1);
  assert.equal(singles[0].eventId, newest.eventId);
  assert.equal(singles[0].url, "https://example.com/read");
  assert.equal(singles[0].duration, 60);
});
