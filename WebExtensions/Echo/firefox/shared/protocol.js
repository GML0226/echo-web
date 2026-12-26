/*
 * Echo Web Time — protocol helpers.
 *
 * Pure functions shared by the background worker, the popup and the Node
 * tests. No browser APIs are touched here.
 */
(function (root, factory) {
  "use strict";

  const api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  if (root) root.EchoProtocol = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  const PROTOCOL_VERSION = 1;
  const EXTENSION_VERSION = "1.0.2";
  const DEFAULT_PORT = 19808;
  const WS_HOST = "127.0.0.1";
  const WS_PATH = "/echo-web";
  const MAX_PENDING = 2000;
  const MAX_BATCH = 50;
  const MAX_TITLE_CHARS = 300;

  /** @returns {{port:number, token:string, idlePause:boolean}} */
  function defaultSettings() {
    return { port: DEFAULT_PORT, token: "", idlePause: true };
  }

  /** Parse a port from a number or a base-10 integer string. */
  function parsePort(value) {
    let n = NaN;
    if (typeof value === "number") {
      n = value;
    } else if (typeof value === "string" && /^\d+$/.test(value.trim())) {
      n = Number(value.trim());
    }
    if (!Number.isSafeInteger(n) || n < 1 || n > 65535) return null;
    return n;
  }

  /**
   * Settings loaded from storage may be missing, old or corrupted. Every
   * field falls back to its default independently.
   */
  function sanitizeSettings(raw) {
    const src = raw && typeof raw === "object" && !Array.isArray(raw) ? raw : {};
    const port = parsePort(src.port);
    return {
      port: port === null ? DEFAULT_PORT : port,
      token: typeof src.token === "string" ? src.token : "",
      idlePause: typeof src.idlePause === "boolean" ? src.idlePause : true,
    };
  }

  /**
   * Strict validation for settings submitted by the popup. Returns the
   * normalized settings plus human-readable errors (empty when valid).
   */
  function parseSettingsInput(raw) {
    const src = raw && typeof raw === "object" && !Array.isArray(raw) ? raw : {};
    const errors = [];
    const port = parsePort(src.port);
    if (port === null) errors.push("端口需为 1–65535 的整数");

    let token = "";
    if (src.token === undefined || src.token === null) {
      token = "";
    } else if (typeof src.token === "string") {
      token = src.token;
    } else {
      errors.push("访问令牌必须是文本");
    }

    let idlePause = true;
    if (src.idlePause === undefined) {
      idlePause = true;
    } else if (typeof src.idlePause === "boolean") {
      idlePause = src.idlePause;
    } else {
      errors.push("自动暂停设置必须是布尔值");
    }

    return {
      settings: { port: port === null ? DEFAULT_PORT : port, token, idlePause },
      errors,
    };
  }

  /** Only loopback is ever contacted; the token never appears in the URL. */
  function buildWebSocketUrl(settings) {
    const s = sanitizeSettings(settings);
    return "ws://" + WS_HOST + ":" + s.port + WS_PATH;
  }

  /**
   * Privacy boundary for URLs: keep only scheme + host (+ optional port) +
   * path. Userinfo, query string and fragment are removed. Only http/https
   * URLs are accepted; everything else returns null.
   */
  function cleanUrl(rawUrl) {
    if (typeof rawUrl !== "string" || rawUrl.length === 0) return null;
    let url;
    try {
      url = new URL(rawUrl);
    } catch (_) {
      return null;
    }
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    // url.origin contains only scheme + host (+ non-default port); pathname
    // can never contain the query or fragment of the input URL.
    return url.origin + url.pathname;
  }

  /** Host shown in the popup; includes a non-default port when present. */
  function displayHost(rawUrl) {
    try {
      return new URL(rawUrl).host;
    } catch (_) {
      return "";
    }
  }

  // 常见二级公共后缀：命中时主域名取三段（example.com.cn），否则取两段。
  const MULTI_PART_SUFFIXES = [
    "com.cn", "net.cn", "org.cn", "gov.cn", "edu.cn", "ac.cn",
    "com.hk", "com.tw", "co.uk", "org.uk", "co.jp", "ne.jp", "or.jp",
    "com.au", "net.au", "co.nz", "com.sg", "com.my", "co.kr",
    "com.br", "com.mx", "co.in", "com.ru", "com.tr", "com.sa",
    "com.ae", "co.za", "com.ar", "com.co", "com.pe", "com.ve",
    "com.ua", "com.pl", "co.il", "com.es", "com.fr", "com.de",
  ];

  /**
   * 页面所属的主域名，用于把同一站点的子域名合并统计：
   * cn.bing.com → bing.com、bbs.nga.cn → nga.cn、www.example.com.cn → example.com.cn。
   * 不是完整的 Public Suffix List，只覆盖常见后缀；IP 原样返回。
   */
  function mainDomain(rawHost) {
    if (typeof rawHost !== "string") return "";
    let host = rawHost.trim().toLowerCase().replace(/\.+$/, "");
    if (!host) return "";
    host = host.replace(/:\d+$/, "");
    if (host.indexOf(":") >= 0) return host; // IPv6
    if (/^\d{1,3}(\.\d{1,3}){3}$/.test(host)) return host;
    const labels = host.split(".").filter(Boolean);
    if (labels.length <= 2) return labels.join(".");
    const lastTwo = labels.slice(-2).join(".");
    if (MULTI_PART_SUFFIXES.indexOf(lastTwo) >= 0 && labels.length >= 3) {
      return labels.slice(-3).join(".");
    }
    return lastTwo;
  }

  /** Trim the title and truncate to 300 Unicode code points. */
  function normalizeTitle(rawTitle) {
    if (typeof rawTitle !== "string") return "";
    const trimmed = rawTitle.trim();
    if (trimmed.length <= MAX_TITLE_CHARS) return trimmed;
    return Array.from(trimmed).slice(0, MAX_TITLE_CHARS).join("");
  }

  function createHello(options) {
    const opts = options && typeof options === "object" ? options : {};
    return {
      type: "hello",
      protocol: PROTOCOL_VERSION,
      version: EXTENSION_VERSION,
      clientId: String(opts.clientId || ""),
      browser: opts.browser === "Edge" || opts.browser === "Firefox" ? opts.browser : "Chrome",
      // Always a string. An empty string means "no token configured".
      token: typeof opts.token === "string" ? opts.token : "",
    };
  }

  function createPing(ts) {
    return { type: "ping", ts: Number.isFinite(ts) ? Math.floor(ts) : Date.now() };
  }

  /** Split an array into chunks of at most 50 events. */
  function batchEvents(events, size) {
    if (!Array.isArray(events) || events.length === 0) return [];
    let limit = MAX_BATCH;
    if (Number.isFinite(size)) limit = Math.min(MAX_BATCH, Math.max(1, Math.floor(size)));
    const batches = [];
    for (let i = 0; i < events.length; i += limit) {
      batches.push(events.slice(i, i + limit));
    }
    return batches;
  }

  /**
   * Decode a server text frame. Supports plain "sleep"/"wake" strings
   * (Tai Sentry compatible) as well as JSON control frames. Returns the
   * parsed JSON object (with a string `type`) or null for anything else.
   */
  function decodeServerMessage(raw) {
    if (typeof raw !== "string") return null;
    const text = raw.trim();
    if (!text) return null;
    if (text === "sleep") return { type: "sleep" };
    if (text === "wake") return { type: "wake" };
    let parsed;
    try {
      parsed = JSON.parse(text);
    } catch (_) {
      return null;
    }
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;
    if (typeof parsed.type !== "string") return null;
    return parsed;
  }

  /**
   * Validate and normalize the persisted pending queue. Anything that is
   * not a sendable http/https page event is dropped; the newest 2000
   * events are kept and duplicate eventIds are collapsed.
   */
  function sanitizePending(raw) {
    if (!Array.isArray(raw)) return [];
    const seen = new Set();
    const cleaned = [];
    for (const item of raw) {
      if (!item || typeof item !== "object") continue;
      if (typeof item.eventId !== "string" || item.eventId.length === 0) continue;
      if (seen.has(item.eventId)) continue;
      const url = cleanUrl(item.url);
      if (!url) continue;
      const startTs = Math.floor(Number(item.startTs));
      const duration = Math.floor(Number(item.duration));
      if (!Number.isFinite(startTs) || startTs < 0) continue;
      if (!Number.isFinite(duration) || duration <= 0) continue;
      seen.add(item.eventId);
      cleaned.push({
        type: "page",
        eventId: item.eventId,
        url,
        title: normalizeTitle(item.title),
        startTs,
        duration,
      });
    }
    return cleaned.length > MAX_PENDING ? cleaned.slice(cleaned.length - MAX_PENDING) : cleaned;
  }

  return {
    PROTOCOL_VERSION,
    EXTENSION_VERSION,
    DEFAULT_PORT,
    WS_HOST,
    WS_PATH,
    MAX_PENDING,
    MAX_BATCH,
    MAX_TITLE_CHARS,
    defaultSettings,
    parsePort,
    sanitizeSettings,
    parseSettingsInput,
    buildWebSocketUrl,
    cleanUrl,
    displayHost,
    mainDomain,
    normalizeTitle,
    createHello,
    createPing,
    batchEvents,
    decodeServerMessage,
    sanitizePending,
  };
});
