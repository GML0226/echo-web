/*
 * Echo Web Time — small cross-browser extension API adapter.
 *
 * Firefox exposes promise-based `browser.*`; Chrome and Edge expose
 * callback-based `chrome.*` (MV3). Both the background script and the popup
 * use only the functions below, so neither has to care which style is
 * available. Also abstracts MV3 `action` vs MV2 `browserAction`.
 */
(function (root, factory) {
  "use strict";

  const api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  if (root) root.EchoApi = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  const g = typeof globalThis !== "undefined" ? globalThis : {};
  const browserNs = typeof g.browser !== "undefined" && g.browser && g.browser.runtime ? g.browser : null;
  const chromeNs = typeof g.chrome !== "undefined" && g.chrome && g.chrome.runtime ? g.chrome : null;
  const hasBrowserPromiseApi = !!(browserNs && typeof browserNs.runtime.getBrowserInfo === "function");
  const ns = hasBrowserPromiseApi ? browserNs : chromeNs || browserNs;

  function errorMessage(err) {
    if (!err) return "Unknown error";
    return err.message ? String(err.message) : String(err);
  }

  /**
   * Call an extension API method. Promise-based namespaces are called
   * directly; callback-based namespaces get a trailing callback and are
   * checked for chrome.runtime.lastError. If a Chrome method happens to
   * return a Promise anyway (newer versions), that is accepted too.
   */
  function invoke(target, method, args) {
    if (!target || typeof target[method] !== "function") {
      return Promise.reject(new Error("Extension API unavailable: " + method));
    }
    if (hasBrowserPromiseApi) {
      try {
        return Promise.resolve(target[method].apply(target, args));
      } catch (err) {
        return Promise.reject(err);
      }
    }
    return new Promise((resolve, reject) => {
      let settled = false;
      const callback = (result) => {
        if (settled) return;
        settled = true;
        let lastError = null;
        try {
          lastError = ns && ns.runtime ? ns.runtime.lastError : null;
        } catch (_) {
          lastError = null;
        }
        if (lastError) reject(new Error(errorMessage(lastError)));
        else resolve(result);
      };
      let maybe;
      try {
        maybe = target[method].apply(target, args.concat([callback]));
      } catch (err) {
        settled = true;
        reject(err);
        return;
      }
      if (maybe && typeof maybe.then === "function") {
        maybe.then(
          (value) => {
            if (!settled) {
              settled = true;
              resolve(value);
            }
          },
          (err) => {
            if (!settled) {
              settled = true;
              reject(err);
            }
          }
        );
      }
    });
  }

  function requireNs() {
    if (!ns) throw new Error("Extension APIs are not available in this context");
    return ns;
  }

  function addListener(event, handler) {
    if (!event || typeof event.addListener !== "function") return () => {};
    event.addListener(handler);
    return () => {
      try {
        if (typeof event.removeListener === "function") event.removeListener(handler);
      } catch (_) {
        /* ignore */
      }
    };
  }

  // ---------------------------------------------------------------- browser

  function detectBrowserName(userAgent) {
    const ua =
      typeof userAgent === "string"
        ? userAgent
        : typeof g.navigator !== "undefined" && g.navigator
          ? String(g.navigator.userAgent || "")
          : "";
    if (/Firefox\//i.test(ua) || /FxiOS\//i.test(ua) || hasBrowserPromiseApi) return "Firefox";
    if (/\bEdg(?:A|iOS)?\//i.test(ua)) return "Edge";
    return "Chrome";
  }

  // ----------------------------------------------------------------- storage

  function storageGet(keys) {
    return invoke(requireNs().storage.local, "get", [keys]);
  }

  function storageSet(items) {
    return invoke(requireNs().storage.local, "set", [items]).then(() => undefined);
  }

  function storageRemove(keys) {
    return invoke(requireNs().storage.local, "remove", [keys]).then(() => undefined);
  }

  // --------------------------------------------------------- tabs & windows

  function getLastFocusedWindow() {
    return invoke(requireNs().windows, "getLastFocused", [{}]);
  }

  function queryActiveTab(windowId) {
    return invoke(requireNs().tabs, "query", [{ active: true, windowId }]);
  }

  function onTabActivated(handler) {
    return addListener(requireNs().tabs.onActivated, handler);
  }

  function onTabUpdated(handler) {
    return addListener(requireNs().tabs.onUpdated, handler);
  }

  function onTabReplaced(handler) {
    return addListener(requireNs().tabs.onReplaced, handler);
  }

  function onWindowFocusChanged(handler) {
    return addListener(requireNs().windows.onFocusChanged, handler);
  }

  // Optional HTTP(S) access is used only for reading declared site metadata.
  const sitePermission = { origins: ["*://*/*"] };

  function hasSiteAccess() {
    return invoke(requireNs().permissions, "contains", [sitePermission]);
  }

  function setSiteAccess(enabled) {
    return invoke(requireNs().permissions, enabled ? "request" : "remove", [sitePermission]);
  }

  function onPermissionsChanged(handler) {
    const permissions = requireNs().permissions;
    addListener(permissions?.onAdded, handler);
    addListener(permissions?.onRemoved, handler);
  }

  async function readSiteName(tabId) {
    const ext = requireNs();
    if (ext.scripting) {
      const results = await invoke(ext.scripting, "executeScript", [{
        target: { tabId },
        files: ["shared/site-name.js"],
      }]);
      return results[0]?.result;
    }
    const results = await invoke(ext.tabs, "executeScript", [tabId, { file: "/shared/site-name.js" }]);
    return results[0];
  }

  // -------------------------------------------------------------------- idle

  /** Void in Chrome, promise in Firefox; never rejects. */
  function setIdleDetectionInterval(seconds) {
    try {
      const idle = requireNs().idle;
      if (!idle || typeof idle.setDetectionInterval !== "function") return Promise.resolve();
      const maybe = idle.setDetectionInterval(seconds);
      if (maybe && typeof maybe.then === "function") return maybe.then(() => undefined, () => undefined);
    } catch (_) {
      /* ignore */
    }
    return Promise.resolve();
  }

  function queryIdleState(detectionIntervalSeconds) {
    return invoke(requireNs().idle, "queryState", [detectionIntervalSeconds]);
  }

  function onIdleStateChanged(handler) {
    return addListener(requireNs().idle.onStateChanged, handler);
  }

  // Chrome MV3 can suspend the worker while its reconnect timer is pending.
  async function createAlarm(name, options) {
    await requireNs().alarms.create(name, options);
  }

  function clearAlarm(name) {
    return invoke(requireNs().alarms, "clear", [name]);
  }

  function onAlarm(handler) {
    return addListener(requireNs().alarms?.onAlarm, handler);
  }

  // ------------------------------------------------------------ runtime msgs

  function onStartup(handler) {
    return addListener(requireNs().runtime.onStartup, handler);
  }

  function sendRuntimeMessage(message) {
    return invoke(requireNs().runtime, "sendMessage", [message]);
  }

  /**
   * Register a runtime message handler. `handler(message, sender)` may
   * return a value or a Promise; the result is delivered via sendResponse
   * using the callback protocol supported by both Chrome MV3 and Firefox.
   */
  function onMessage(handler) {
    const runtime = requireNs().runtime;
    if (!runtime.onMessage || typeof runtime.onMessage.addListener !== "function") return () => {};
    const listener = (message, sender, sendResponse) => {
      let result;
      try {
        result = handler(message, sender);
      } catch (err) {
        try {
          sendResponse({ ok: false, error: errorMessage(err) });
        } catch (_) {
          /* channel closed */
        }
        return false;
      }
      if (result && typeof result.then === "function") {
        result.then(
          (value) => {
            try {
              sendResponse(value);
            } catch (_) {
              /* channel closed */
            }
          },
          (err) => {
            try {
              sendResponse({ ok: false, error: errorMessage(err) });
            } catch (_) {
              /* channel closed */
            }
          }
        );
        return true;
      }
      try {
        sendResponse(result);
      } catch (_) {
        /* channel closed */
      }
      return false;
    };
    runtime.onMessage.addListener(listener);
    return () => {
      try {
        if (typeof runtime.onMessage.removeListener === "function") runtime.onMessage.removeListener(listener);
      } catch (_) {
        /* ignore */
      }
    };
  }

  function onStorageChanged(handler) {
    return addListener(requireNs().storage.onChanged, handler);
  }

  // ---------------------------------------------- action / browserAction

  function getActionApi() {
    if (!ns) return null;
    return ns.action || ns.browserAction || null;
  }

  function setActionTitle(title) {
    const action = getActionApi();
    if (!action || typeof action.setTitle !== "function") return Promise.resolve();
    return invoke(action, "setTitle", [{ title: String(title == null ? "" : title) }]).then(() => undefined);
  }

  function setActionBadge(text, backgroundColor) {
    const action = getActionApi();
    if (!action) return Promise.resolve();
    const jobs = [];
    if (typeof action.setBadgeText === "function") {
      jobs.push(invoke(action, "setBadgeText", [{ text: String(text == null ? "" : text) }]));
    }
    if (backgroundColor && typeof action.setBadgeBackgroundColor === "function") {
      jobs.push(invoke(action, "setBadgeBackgroundColor", [{ color: backgroundColor }]));
    }
    return Promise.all(jobs).then(() => undefined);
  }

  return {
    detectBrowserName,
    storageGet,
    storageSet,
    storageRemove,
    getLastFocusedWindow,
    queryActiveTab,
    onTabActivated,
    onTabUpdated,
    onTabReplaced,
    onWindowFocusChanged,
    hasSiteAccess,
    setSiteAccess,
    onPermissionsChanged,
    readSiteName,
    setIdleDetectionInterval,
    queryIdleState,
    onIdleStateChanged,
    createAlarm,
    clearAlarm,
    onAlarm,
    onStartup,
    sendRuntimeMessage,
    onMessage,
    onStorageChanged,
    getActionApi,
    setActionTitle,
    setActionBadge,
  };
});
