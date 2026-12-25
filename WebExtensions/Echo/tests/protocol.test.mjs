import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const P = require("../shared/protocol.js");

test("cleanUrl 只保留 scheme + host(+port) + path，去掉 userinfo/query/fragment", () => {
  assert.equal(P.cleanUrl("https://example.com/path?q=1&token=secret#frag"), "https://example.com/path");
  assert.equal(P.cleanUrl("http://alice:secret@example.com:8080/a/b?x=1#y"), "http://example.com:8080/a/b");
  assert.equal(P.cleanUrl("https://www.example.com"), "https://www.example.com/");
  assert.equal(P.cleanUrl("https://www.example.com?q=1#top"), "https://www.example.com/");
  assert.equal(P.cleanUrl("http://[::1]:8080/a?b#c"), "http://[::1]:8080/a");
  assert.equal(P.cleanUrl("HTTPS://Example.COM/Path?A=1#x"), "https://example.com/Path");
  assert.equal(P.cleanUrl("  https://example.com/trim  "), "https://example.com/trim");
  // An encoded question mark belongs to the path; a literal query still goes.
  assert.equal(P.cleanUrl("https://example.com/a%3Fb?real=query"), "https://example.com/a%3Fb");
  // The leading www. is intentionally kept as-is.
  assert.equal(P.cleanUrl("https://www.example.com/a"), "https://www.example.com/a");
});

test("cleanUrl 拒绝非 http/https、空值与畸形 URL", () => {
  const rejected = [
    "chrome://settings",
    "edge://settings",
    "about:blank",
    "file:///C:/secret.txt",
    "ftp://example.com/file",
    "ws://127.0.0.1:19808/echo-web",
    "wss://example.com/",
    "data:text/html,hi",
    "javascript:alert(1)",
    "view-source:https://example.com/",
    "not a url",
    "",
    "   ",
    null,
    undefined,
    42,
    {},
  ];
  for (const input of rejected) {
    assert.equal(P.cleanUrl(input), null, `should reject ${String(input)}`);
  }
});

test("mainDomain 把同一站点的子域名归并到主域名", () => {
  assert.equal(P.mainDomain("cn.bing.com"), "bing.com");
  assert.equal(P.mainDomain("mail.google.com"), "google.com");
  assert.equal(P.mainDomain("bbs.nga.cn"), "nga.cn");
  assert.equal(P.mainDomain("www.example.com.cn"), "example.com.cn");
  assert.equal(P.mainDomain("a.b.example.co.uk"), "example.co.uk");
  assert.equal(P.mainDomain("example.com"), "example.com");
  assert.equal(P.mainDomain("localhost"), "localhost");
  assert.equal(P.mainDomain("127.0.0.1"), "127.0.0.1");
  assert.equal(P.mainDomain("example.com:8080"), "example.com");
  assert.equal(P.mainDomain(""), "");
});

test("normalizeTitle 去首尾空白并截断到 300 个 Unicode 码点", () => {
  assert.equal(P.normalizeTitle("  Hello  World \n"), "Hello  World");
  assert.equal(P.normalizeTitle(undefined), "");
  assert.equal(P.normalizeTitle(123), "");
  assert.equal(P.normalizeTitle("a".repeat(300)), "a".repeat(300));
  assert.equal(P.normalizeTitle("a".repeat(301)), "a".repeat(300));
  assert.equal(P.normalizeTitle("  " + "字".repeat(305) + "  "), "字".repeat(300));

  const emoji = "😀".repeat(305);
  const cut = P.normalizeTitle(emoji);
  assert.equal(Array.from(cut).length, 300);
  assert.equal(cut.length, 600); // surrogate pairs stay intact
  assert.ok(!cut.includes("\uFFFD"));
  assert.equal(cut, "😀".repeat(300));
});

test("设置：默认值、宽松读取与严格保存校验", () => {
  assert.deepEqual(P.defaultSettings(), { port: 19808, token: "", idlePause: true });
  const a = P.defaultSettings();
  a.port = 1;
  assert.equal(P.defaultSettings().port, 19808, "defaults must be a fresh object");

  assert.deepEqual(P.sanitizeSettings(undefined), { port: 19808, token: "", idlePause: true });
  assert.deepEqual(P.sanitizeSettings(null), { port: 19808, token: "", idlePause: true });
  assert.deepEqual(P.sanitizeSettings([]), { port: 19808, token: "", idlePause: true });
  assert.deepEqual(P.sanitizeSettings({ port: 19999, token: "abc", idlePause: false }), {
    port: 19999,
    token: "abc",
    idlePause: false,
  });
  assert.deepEqual(P.sanitizeSettings({ port: "18080", token: 5, idlePause: "no" }), {
    port: 18080,
    token: "",
    idlePause: true,
  });
  for (const badPort of [0, -1, 65536, 1.5, "abc", "1e3", "", null]) {
    assert.equal(P.sanitizeSettings({ port: badPort }).port, 19808, `bad port ${String(badPort)} falls back`);
  }

  const good = P.parseSettingsInput({ port: "19808", token: "t", idlePause: false });
  assert.deepEqual(good.errors, []);
  assert.deepEqual(good.settings, { port: 19808, token: "t", idlePause: false });
  assert.deepEqual(P.parseSettingsInput({ port: 1 }).errors, []);
  assert.deepEqual(P.parseSettingsInput({ port: 65535 }).settings, { port: 65535, token: "", idlePause: true });

  for (const bad of [{ port: 0 }, { port: 65536 }, { port: 19808.5 }, { port: "abc" }, { port: "1e3" }, { port: "" }, {}]) {
    assert.ok(P.parseSettingsInput(bad).errors.length > 0, `port input ${JSON.stringify(bad)} must fail`);
  }
  assert.ok(P.parseSettingsInput({ port: 19808, token: 7 }).errors.length > 0);
  assert.ok(P.parseSettingsInput({ port: 19808, idlePause: "yes" }).errors.length > 0);
});

test("WebSocket 地址固定为本机回环地址，token 不进入 URL", () => {
  assert.equal(P.buildWebSocketUrl({ port: 19808, token: "", idlePause: true }), "ws://127.0.0.1:19808/echo-web");
  assert.equal(P.buildWebSocketUrl({ port: 23456, token: "super-secret", idlePause: false }), "ws://127.0.0.1:23456/echo-web");
  assert.equal(P.buildWebSocketUrl({ port: 0, token: "x", idlePause: true }), "ws://127.0.0.1:19808/echo-web");
  assert.equal(P.WS_HOST, "127.0.0.1");
});

test("hello / ping 消息字段符合协议", () => {
  assert.deepEqual(P.createHello({ clientId: "11111111-1111-4111-8111-111111111111", browser: "Edge", token: "secret" }), {
    type: "hello",
    protocol: 1,
    version: "1.0.0",
    clientId: "11111111-1111-4111-8111-111111111111",
    browser: "Edge",
    token: "secret",
  });
  assert.equal(P.createHello({ clientId: "x", browser: "Firefox" }).browser, "Firefox");
  assert.equal(P.createHello({ clientId: "x", browser: "Safari" }).browser, "Chrome");
  assert.equal(P.createHello({ clientId: "x", browser: "Chrome", token: 123 }).token, "");
  assert.equal(P.createHello({}).token, "");
  assert.equal(P.PROTOCOL_VERSION, 1);
  assert.equal(P.EXTENSION_VERSION, "1.0.0");

  assert.deepEqual(P.createPing(1700000000123.9), { type: "ping", ts: 1700000000123 });
  assert.ok(Number.isInteger(P.createPing().ts));
  assert.equal(P.createPing().type, "ping");
});

test("batchEvents 每批最多 50 条", () => {
  const make = (n) => Array.from({ length: n }, (_, i) => ({ eventId: `e${i}` }));
  assert.deepEqual(P.batchEvents([]), []);
  assert.deepEqual(P.batchEvents(null), []);
  assert.equal(P.batchEvents(make(50)).length, 1);
  assert.equal(P.batchEvents(make(50))[0].length, 50);
  assert.deepEqual(P.batchEvents(make(51)).map((batch) => batch.length), [50, 1]);
  assert.deepEqual(P.batchEvents(make(125)).map((batch) => batch.length), [50, 50, 25]);
  assert.deepEqual(P.batchEvents(make(120), 1000).map((batch) => batch.length), [50, 50, 20]);
  assert.equal(P.MAX_BATCH, 50);
  assert.equal(P.MAX_PENDING, 2000);
});

test("decodeServerMessage 兼容纯文本 sleep/wake 与 JSON 控制帧", () => {
  assert.deepEqual(P.decodeServerMessage("sleep"), { type: "sleep" });
  assert.deepEqual(P.decodeServerMessage("wake"), { type: "wake" });
  assert.deepEqual(P.decodeServerMessage("  sleep\n"), { type: "sleep" });
  assert.deepEqual(P.decodeServerMessage('{"type":"sleep"}'), { type: "sleep" });
  assert.deepEqual(P.decodeServerMessage('{"type":"wake"}'), { type: "wake" });
  assert.deepEqual(P.decodeServerMessage('{"type":"hello_ack","protocol":1,"server":"EchoDaemon","state":"active","tokenOk":true}'), {
    type: "hello_ack",
    protocol: 1,
    server: "EchoDaemon",
    state: "active",
    tokenOk: true,
  });
  assert.deepEqual(P.decodeServerMessage('{"type":"ack","eventIds":["a","b"],"discarded":false}'), {
    type: "ack",
    eventIds: ["a", "b"],
    discarded: false,
  });
  assert.deepEqual(P.decodeServerMessage('{"type":"pong","ts":123}'), { type: "pong", ts: 123 });
  assert.deepEqual(P.decodeServerMessage('{"type":"error","code":"unauthorized"}'), { type: "error", code: "unauthorized" });

  for (const bad of ["", "   ", "hello", "{bad json", "null", "[]", "42", '"sleep"', '{"noType":1}', '{"type":5}', null, undefined, {}, 42]) {
    assert.equal(P.decodeServerMessage(bad), null, `should ignore ${String(bad)}`);
  }
});

test("sanitizePending 重新清洗并限制为最新 2000 条，去重", () => {
  assert.deepEqual(P.sanitizePending(undefined), []);
  assert.deepEqual(P.sanitizePending({}), []);
  const raw = [
    { type: "page", eventId: "ok1", url: "https://example.com/a?secret=1#x", title: "  T  ", startTs: 1000.9, duration: 12.8, extra: "drop" },
    { type: "page", eventId: "ok1", url: "https://example.com/dup", title: "dup", startTs: 1000, duration: 1 },
    { type: "page", eventId: "badUrl", url: "chrome://settings", title: "x", startTs: 1, duration: 1 },
    { type: "page", eventId: "badDuration", url: "https://example.com/", title: "x", startTs: 1, duration: 0 },
    { type: "page", eventId: "negative", url: "https://example.com/", title: "x", startTs: 1, duration: -5 },
    { type: "page", url: "https://example.com/", title: "x", startTs: 1, duration: 1 },
    { type: "page", eventId: "", url: "https://example.com/", title: "x", startTs: 1, duration: 1 },
    { type: "page", eventId: "badTs", url: "https://example.com/", title: "x", startTs: "nope", duration: 1 },
    null,
    "garbage",
  ];
  assert.deepEqual(P.sanitizePending(raw), [
    { type: "page", eventId: "ok1", url: "https://example.com/a", title: "T", startTs: 1000, duration: 12 },
  ]);

  const many = Array.from({ length: 2005 }, (_, i) => ({
    type: "page",
    eventId: `e${i}`,
    url: "https://example.com/",
    title: "t",
    startTs: 100 + i,
    duration: 1,
  }));
  const capped = P.sanitizePending(many);
  assert.equal(capped.length, 2000);
  assert.equal(capped[0].eventId, "e5");
  assert.equal(capped[1999].eventId, "e2004");
});
