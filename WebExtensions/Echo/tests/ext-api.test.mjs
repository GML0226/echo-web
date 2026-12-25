import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const EXT_API_SOURCE = readFileSync(path.join(ROOT, "shared", "ext-api.js"), "utf8");

function loadExtApi(sandboxExtras) {
  const sandbox = { navigator: { userAgent: "" }, ...sandboxExtras };
  const context = vm.createContext(sandbox);
  vm.runInContext(EXT_API_SOURCE, context, { filename: "shared/ext-api.js" });
  return context.EchoApi;
}

function makeEvent() {
  const listeners = [];
  return {
    listeners,
    addListener(fn) {
      listeners.push(fn);
    },
    removeListener(fn) {
      const index = listeners.indexOf(fn);
      if (index >= 0) listeners.splice(index, 1);
    },
  };
}

// Values returned from a vm context have that realm's Object prototype, so
// normalize them before assert.deepEqual comparisons with host literals.
function plain(value) {
  return JSON.parse(JSON.stringify(value));
}

test("ext-api：Chrome/Edge 回调式 chrome.*，使用 MV3 action", async () => {
  const calls = [];
  const storage = {};
  const tabActivated = makeEvent();
  const tabUpdated = makeEvent();
  const windowFocus = makeEvent();
  const idleChanged = makeEvent();
  const onMessageEvent = makeEvent();
  let idleInterval = null;
  let lastErrorToThrow = null;

  const chrome = {
    runtime: {
      lastError: null,
      onMessage: onMessageEvent,
      sendMessage(message, callback) {
        calls.push(["runtime.sendMessage", message]);
        setTimeout(() => callback({ echo: message }), 0);
      },
    },
    storage: {
      local: {
        get(keys, callback) {
          calls.push(["storage.get", keys]);
          const result = {};
          for (const key of keys) if (key in storage) result[key] = storage[key];
          callback(result);
        },
        set(items, callback) {
          calls.push(["storage.set", items]);
          Object.assign(storage, items);
          if (callback) callback();
        },
        remove(keys, callback) {
          calls.push(["storage.remove", keys]);
          for (const key of keys) delete storage[key];
          if (callback) callback();
        },
      },
    },
    windows: {
      onFocusChanged: windowFocus,
      getLastFocused(options, callback) {
        calls.push(["windows.getLastFocused", options]);
        if (lastErrorToThrow) {
          chrome.runtime.lastError = { message: lastErrorToThrow };
          callback(undefined);
          chrome.runtime.lastError = null;
          return;
        }
        setTimeout(() => callback({ id: 7, focused: true }), 0);
      },
    },
    tabs: {
      onActivated: tabActivated,
      onUpdated: tabUpdated,
      query(query, callback) {
        calls.push(["tabs.query", query]);
        setTimeout(() => callback([{ id: 3, url: "https://example.com/", title: "T", active: true }]), 0);
      },
    },
    idle: {
      onStateChanged: idleChanged,
      setDetectionInterval(seconds) {
        idleInterval = seconds;
        calls.push(["idle.setDetectionInterval", seconds]);
      },
      queryState(seconds, callback) {
        calls.push(["idle.queryState", seconds]);
        setTimeout(() => callback("active"), 0);
      },
    },
    action: {
      setBadgeText(details, callback) {
        calls.push(["action.setBadgeText", details]);
        setTimeout(() => callback && callback(), 0);
      },
      setBadgeBackgroundColor(details, callback) {
        calls.push(["action.setBadgeBackgroundColor", details]);
        setTimeout(() => callback && callback(), 0);
      },
      setTitle(details, callback) {
        calls.push(["action.setTitle", details]);
        setTimeout(() => callback && callback(), 0);
      },
    },
  };

  const edgeUA =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36 Edg/128.0.0.0";
  const Ext = loadExtApi({ chrome, navigator: { userAgent: edgeUA } });

  assert.equal(Ext.detectBrowserName(), "Edge");
  assert.equal(Ext.detectBrowserName("Mozilla/5.0 Chrome/128.0.0.0 Safari/537.36"), "Chrome");
  assert.equal(Ext.getActionApi(), chrome.action);

  assert.deepEqual(plain(await Ext.storageGet(["a", "b"])), {});
  await Ext.storageSet({ a: 1, b: "x" });
  assert.deepEqual(storage, { a: 1, b: "x" });
  assert.deepEqual(plain(await Ext.storageGet(["a", "b"])), { a: 1, b: "x" });
  await Ext.storageRemove(["a"]);
  assert.deepEqual(storage, { b: "x" });

  assert.deepEqual(plain(await Ext.getLastFocusedWindow()), { id: 7, focused: true });
  assert.deepEqual(plain(await Ext.queryActiveTab(7)), [{ id: 3, url: "https://example.com/", title: "T", active: true }]);
  assert.deepEqual(plain(await Ext.sendRuntimeMessage({ type: "hello" })), { echo: { type: "hello" } });

  // chrome.runtime.lastError becomes a rejected promise.
  lastErrorToThrow = "No current window";
  await assert.rejects(() => Ext.getLastFocusedWindow(), /No current window/);
  lastErrorToThrow = null;

  assert.equal(await Ext.setIdleDetectionInterval(300), undefined);
  assert.equal(idleInterval, 300);
  assert.equal(await Ext.queryIdleState(300), "active");

  await Ext.setActionTitle("Echo Web Time");
  await Ext.setActionBadge("3", "#F27A3E");
  assert.deepEqual(
    plain(calls.filter(([name]) => name.startsWith("action."))),
    [
      ["action.setTitle", { title: "Echo Web Time" }],
      ["action.setBadgeText", { text: "3" }],
      ["action.setBadgeBackgroundColor", { color: "#F27A3E" }],
    ]
  );

  // Event listener adapters add/remove the same function.
  const activated = () => {};
  const offActivated = Ext.onTabActivated(activated);
  assert.deepEqual(tabActivated.listeners, [activated]);
  offActivated();
  assert.deepEqual(tabActivated.listeners, []);
  const updated = () => {};
  Ext.onTabUpdated(updated);
  assert.deepEqual(tabUpdated.listeners, [updated]);
  const focus = () => {};
  Ext.onWindowFocusChanged(focus);
  assert.deepEqual(windowFocus.listeners, [focus]);
  const idleFn = () => {};
  Ext.onIdleStateChanged(idleFn);
  assert.deepEqual(idleChanged.listeners, [idleFn]);

  // Async onMessage handler: returns true, responds later with the resolved value.
  const offMessage = Ext.onMessage(async (message) => ({ ok: true, echoed: message.value }));
  assert.equal(onMessageEvent.listeners.length, 1);
  const listener = onMessageEvent.listeners[0];
  const response = await new Promise((resolve) => {
    const keepOpen = listener({ value: 42 }, {}, resolve);
    assert.equal(keepOpen, true);
  });
  assert.deepEqual(plain(response), { ok: true, echoed: 42 });

  // Rejected handler responds with {ok:false,error}.
  offMessage();
  const offRejecting = Ext.onMessage(async () => {
    throw new Error("boom");
  });
  const failure = await new Promise((resolve) => {
    const keepOpen = onMessageEvent.listeners[0]({}, {}, resolve);
    assert.equal(keepOpen, true);
  });
  assert.deepEqual(plain(failure), { ok: false, error: "boom" });
  offRejecting();

  // Synchronous handler responds immediately and returns false.
  const offSync = Ext.onMessage((message) => ({ ok: true, sync: message.sync }));
  const syncResponse = await new Promise((resolve) => {
    const keepOpen = onMessageEvent.listeners[0]({ sync: true }, {}, resolve);
    assert.equal(keepOpen, false);
  });
  assert.deepEqual(plain(syncResponse), { ok: true, sync: true });
  offSync();
  assert.deepEqual(onMessageEvent.listeners, []);
});

test("ext-api：Firefox Promise 式 browser.* 与 MV2 browserAction", async () => {
  const calls = [];
  const storage = {};
  const tabActivated = makeEvent();
  const tabUpdated = makeEvent();
  const windowFocus = makeEvent();
  const idleChanged = makeEvent();
  const onMessageEvent = makeEvent();
  let idleInterval = null;

  const browser = {
    runtime: {
      getBrowserInfo: async () => ({ name: "Firefox", version: "142.0" }),
      onMessage: onMessageEvent,
      async sendMessage(message) {
        calls.push(["runtime.sendMessage", message]);
        return { echo: message };
      },
    },
    storage: {
      local: {
        async get(keys) {
          calls.push(["storage.get", keys]);
          const result = {};
          for (const key of keys) if (key in storage) result[key] = storage[key];
          return result;
        },
        async set(items) {
          calls.push(["storage.set", items]);
          Object.assign(storage, items);
        },
        async remove(keys) {
          calls.push(["storage.remove", keys]);
          for (const key of keys) delete storage[key];
        },
      },
    },
    windows: {
      onFocusChanged: windowFocus,
      async getLastFocused(options) {
        calls.push(["windows.getLastFocused", options]);
        return { id: 9, focused: true };
      },
    },
    tabs: {
      onActivated: tabActivated,
      onUpdated: tabUpdated,
      async query(query) {
        calls.push(["tabs.query", query]);
        return [{ id: 4, url: "https://mozilla.org/", title: "M", active: true }];
      },
    },
    idle: {
      onStateChanged: idleChanged,
      setDetectionInterval(seconds) {
        idleInterval = seconds;
        calls.push(["idle.setDetectionInterval", seconds]);
      },
      async queryState(seconds) {
        calls.push(["idle.queryState", seconds]);
        return "locked";
      },
    },
    browserAction: {
      async setBadgeText(details) {
        calls.push(["browserAction.setBadgeText", details]);
      },
      async setBadgeBackgroundColor(details) {
        calls.push(["browserAction.setBadgeBackgroundColor", details]);
      },
      async setTitle(details) {
        calls.push(["browserAction.setTitle", details]);
      },
    },
  };
  // Firefox also exposes chrome.* for compatibility; the adapter must prefer
  // the promise-based browser.* namespace and MV2 browserAction.
  const chrome = {
    action: {
      setBadgeText() {
        throw new Error("chrome.action must not be used when browser.* is available");
      },
    },
    runtime: {
      getBrowserInfo: undefined,
    },
  };

  const Ext = loadExtApi({
    browser,
    chrome,
    navigator: { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:142.0) Gecko/20100101 Firefox/142.0" },
  });

  assert.equal(Ext.detectBrowserName(), "Firefox");
  assert.equal(Ext.getActionApi(), browser.browserAction);

  await Ext.storageSet({ token: "abc" });
  assert.deepEqual(plain(await Ext.storageGet(["token"])), { token: "abc" });
  await Ext.storageRemove(["token"]);
  assert.deepEqual(storage, {});
  assert.deepEqual(plain(await Ext.getLastFocusedWindow()), { id: 9, focused: true });
  assert.deepEqual(plain(await Ext.queryActiveTab(9)), [{ id: 4, url: "https://mozilla.org/", title: "M", active: true }]);
  assert.deepEqual(plain(await Ext.sendRuntimeMessage({ type: "ping" })), { echo: { type: "ping" } });

  assert.equal(await Ext.setIdleDetectionInterval(300), undefined);
  assert.equal(idleInterval, 300);
  assert.equal(await Ext.queryIdleState(300), "locked");

  await Ext.setActionTitle("Echo Web Time");
  await Ext.setActionBadge("7", "#F27A3E");
  assert.deepEqual(
    plain(calls.filter(([name]) => name.startsWith("browserAction."))),
    [
      ["browserAction.setTitle", { title: "Echo Web Time" }],
      ["browserAction.setBadgeText", { text: "7" }],
      ["browserAction.setBadgeBackgroundColor", { color: "#F27A3E" }],
    ]
  );

  const activated = () => {};
  const off = Ext.onTabActivated(activated);
  assert.deepEqual(tabActivated.listeners, [activated]);
  off();
  assert.deepEqual(tabActivated.listeners, []);

  // onMessage works with promise-returning browser listeners too.
  Ext.onMessage(async (message) => ({ ok: true, value: message.value * 2 }));
  const response = await new Promise((resolve) => {
    const keepOpen = onMessageEvent.listeners[0]({ value: 21 }, {}, resolve);
    assert.equal(keepOpen, true);
  });
  assert.deepEqual(plain(response), { ok: true, value: 42 });
});
