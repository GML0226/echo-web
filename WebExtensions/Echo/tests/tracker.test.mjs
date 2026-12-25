import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { createTracker, SLICE_MS, STALL_MS } = require("../shared/tracker.js");

const T0 = 1_700_000_000_000; // arbitrary epoch milliseconds

const PAGE_A = { url: "https://example.com/read", title: "Example Article" };
const PAGE_B = { url: "https://other.example/notes", title: "Other Notes" };

function assertCleanEvent(event) {
  assert.equal(event.type, "page");
  assert.equal(typeof event.url, "string");
  assert.equal(typeof event.title, "string");
  assert.ok(Number.isInteger(event.startTs));
  assert.ok(Number.isInteger(event.duration));
  assert.ok(event.duration > 0);
}

test("同一页面每 60 秒分片：首尾相接、不丢秒，切页时结算余下整秒", () => {
  const tracker = createTracker();
  const start = T0 + 500; // deliberately starts at a fractional second
  const page = { url: "https://example.com/read?token=secret#top", title: "  长文标题  " };
  const events = [];

  events.push(...tracker.check(page, start));
  for (let second = 1; second <= 240; second += 1) {
    events.push(...tracker.check(page, start + second * 1000));
  }

  assert.equal(events.length, 4);
  assert.deepEqual(
    events.map((event) => event.duration),
    [60, 60, 60, 60]
  );
  const baseStartTs = Math.floor(start / 1000);
  assert.deepEqual(
    events.map((event) => event.startTs),
    [baseStartTs, baseStartTs + 60, baseStartTs + 120, baseStartTs + 180]
  );
  for (let i = 0; i < events.length; i += 1) {
    assertCleanEvent(events[i]);
    assert.equal(events[i].url, "https://example.com/read");
    assert.equal(events[i].title, "长文标题");
    assert.ok(!events[i].url.includes("token"));
    assert.ok(!events[i].url.includes("secret"));
    assert.ok(!events[i].url.includes("#"));
    if (i > 0) {
      const previous = events[i - 1];
      assert.equal(events[i].startTs, previous.startTs + previous.duration);
    }
  }

  // 1 more second on A, then switch to B: A settles 1s and B starts fresh.
  const switched = tracker.check(PAGE_B, start + 241_000);
  assert.equal(switched.length, 1);
  assert.equal(switched[0].url, "https://example.com/read");
  assert.equal(switched[0].duration, 1);
  assert.equal(switched[0].startTs, baseStartTs + 240);
  assert.equal(tracker.snapshot().current.url, "https://other.example/notes");
  assert.equal(tracker.snapshot().current.startTs, Math.floor((start + 241_000) / 1000));
});

test("检查时刻带小数秒：下一片从上一片起点加整数秒开始，余数不丢", () => {
  const tracker = createTracker();
  const start = T0 + 250;
  const events = [];
  let last = tracker.check(PAGE_A, start);

  // Checks every ~10s keep the stall guard quiet; the 60s rollover lands at +60.9s.
  for (let second = 10; second <= 50; second += 10) {
    events.push(...tracker.check(PAGE_A, start + second * 1000 + 900));
  }
  last = tracker.check(PAGE_A, start + 60_900);
  events.push(...last);
  assert.equal(last.length, 1);
  assert.equal(last[0].duration, 60);
  assert.equal(tracker.snapshot().current.startTs, Math.floor(start / 1000) + 60);

  // Next rollover lands at +120.95s; it is still exactly 60s after +60.0s.
  for (let second = 70; second <= 110; second += 10) {
    events.push(...tracker.check(PAGE_A, start + second * 1000 + 950));
  }
  last = tracker.check(PAGE_A, start + 120_950);
  events.push(...last);
  assert.equal(last.length, 1);
  assert.equal(last[0].duration, 60);
  assert.equal(last[0].startTs, Math.floor(start / 1000) + 60);
  assert.equal(tracker.snapshot().current.startTs, Math.floor(start / 1000) + 120);

  // Switch 1.4s into the third slice: it contributes 1 whole second.
  last = tracker.check(PAGE_B, start + 121_400);
  events.push(...last);
  assert.equal(last.length, 1);
  assert.equal(last[0].duration, 1);
  assert.equal(last[0].startTs, Math.floor(start / 1000) + 120);

  assert.equal(
    events.reduce((sum, event) => sum + event.duration, 0),
    121
  );
});

test("切换页面立即结算旧页，新页从切换时刻开始；不足 1 秒不产生事件", () => {
  const tracker = createTracker();
  const start = T0 + 300;

  assert.deepEqual(tracker.check(PAGE_A, start), []);
  assert.deepEqual(tracker.check(PAGE_A, start + 12_900), []);

  let events = tracker.check(PAGE_B, start + 25_700);
  assert.equal(events.length, 1);
  assert.deepEqual(
    { url: events[0].url, title: events[0].title, duration: events[0].duration, startTs: events[0].startTs },
    { url: "https://example.com/read", title: "Example Article", duration: 25, startTs: Math.floor(start / 1000) }
  );

  // B started at +25.7s; switching back after 3.2s settles B with 3s.
  events = tracker.check({ url: "https://example.com/read", title: "Example Article (2)" }, start + 28_900);
  assert.equal(events.length, 1);
  assert.equal(events[0].url, "https://other.example/notes");
  assert.equal(events[0].title, "Other Notes");
  assert.equal(events[0].duration, 3);
  assert.equal(events[0].startTs, Math.floor((start + 25_700) / 1000));

  // Leaving after only 0.5s produces no zero-duration event.
  events = tracker.check({ url: "https://third.example/", title: "Third" }, start + 29_400);
  assert.equal(events.length, 0);
  const current = tracker.snapshot().current;
  assert.equal(current.url, "https://third.example/");
  assert.equal(current.startTs, Math.floor((start + 29_400) / 1000));
});

test("同一原始 URL 改标题只更新标题，不重置计时", () => {
  const tracker = createTracker();
  const rawUrl = "https://example.com/article?utm_source=feed#section";

  assert.deepEqual(tracker.check({ url: rawUrl, title: "旧标题" }, T0), []);
  assert.deepEqual(tracker.check({ url: rawUrl, title: "  新标题  " }, T0 + 15_000), []);
  assert.deepEqual(tracker.check({ url: rawUrl, title: "新标题" }, T0 + 30_000), []);
  assert.deepEqual(tracker.check({ url: rawUrl, title: "新标题" }, T0 + 45_000), []);
  assert.equal(tracker.snapshot().current.startTs, Math.floor(T0 / 1000));

  const events = tracker.check({ url: rawUrl, title: "新标题 2" }, T0 + 60_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].duration, 60);
  assert.equal(events[0].startTs, Math.floor(T0 / 1000));
  assert.equal(events[0].title, "新标题 2");
  assert.equal(events[0].url, "https://example.com/article");

  // The next slice started at +60s even though the title changed mid-slice.
  assert.deepEqual(tracker.check({ url: rawUrl, title: "改名了" }, T0 + 75_000), []);
  assert.deepEqual(tracker.check({ url: rawUrl, title: "改名了" }, T0 + 90_000), []);
  assert.deepEqual(tracker.check({ url: rawUrl, title: "改名了" }, T0 + 105_000), []);
  const next = tracker.check({ url: rawUrl, title: "改名了" }, T0 + 120_000);
  assert.equal(next.length, 1);
  assert.equal(next[0].duration, 60);
  assert.equal(next[0].startTs, Math.floor(T0 / 1000) + 60);
  assert.equal(next[0].title, "改名了");
  assert.equal(next[0].url, "https://example.com/article");
});

test("非 http/https 页面：结算并停止统计，回到网页后重新开始", () => {
  const tracker = createTracker();
  const page = { url: "https://example.com/", title: "Example" };

  tracker.check(page, T0);
  tracker.check(page, T0 + 5_000);
  let events = tracker.check({ url: "chrome://settings", title: "设置" }, T0 + 10_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].url, "https://example.com/");
  assert.equal(events[0].duration, 10);
  assert.equal(tracker.snapshot().current, null);

  assert.deepEqual(tracker.check({ url: "chrome://settings", title: "设置" }, T0 + 20_000), []);
  assert.deepEqual(tracker.check({ url: "file:///C:/secret.txt", title: "file" }, T0 + 30_000), []);
  assert.deepEqual(tracker.check({ url: "about:blank", title: "blank" }, T0 + 40_000), []);
  assert.deepEqual(tracker.check({ url: "not a url", title: "bad" }, T0 + 50_000), []);
  assert.deepEqual(tracker.check(null, T0 + 60_000), []);
  assert.deepEqual(tracker.check({ url: "ftp://example.com/file", title: "ftp" }, T0 + 65_000), []);
  assert.equal(tracker.snapshot().current, null);

  // Back to HTTP: a brand-new slice starts at +70s.
  assert.deepEqual(tracker.check(page, T0 + 70_000), []);
  assert.equal(tracker.snapshot().current.startTs, Math.floor((T0 + 70_000) / 1000));
  let last = [];
  for (let second = 10; second <= 60; second += 10) {
    last = tracker.check(page, T0 + 70_000 + second * 1000);
  }
  assert.equal(last.length, 1);
  assert.equal(last[0].duration, 60);
  assert.equal(last[0].startTs, Math.floor((T0 + 70_000) / 1000));
});

test("服务端暂停：立即结算，暂停期间不累计，恢复后立即重新检查并重新开始", () => {
  const tracker = createTracker();
  const start = T0 + 200;

  tracker.check(PAGE_A, start);
  tracker.check(PAGE_A, start + 10_000);
  tracker.check(PAGE_A, start + 20_000);

  let events = tracker.setServerPaused(true, start + 27_400);
  assert.equal(events.length, 1);
  assert.equal(events[0].duration, 27);
  assert.equal(events[0].startTs, Math.floor(start / 1000));
  assert.equal(events[0].url, "https://example.com/read");
  assert.equal(tracker.isPaused(), true);
  assert.equal(tracker.snapshot().current, null);

  // While paused the active page is ignored: nothing accumulates.
  assert.deepEqual(tracker.check(PAGE_A, start + 37_400), []);
  assert.deepEqual(tracker.check(PAGE_A, start + 47_400), []);
  assert.deepEqual(tracker.check(PAGE_A, start + 57_400), []);
  assert.deepEqual(tracker.setServerPaused(true, start + 60_000), []);

  // Wake: the tracker stays idle until the caller re-checks the active tab.
  assert.deepEqual(tracker.setServerPaused(false, start + 65_000), []);
  assert.equal(tracker.isPaused(), false);
  assert.equal(tracker.snapshot().current, null);

  assert.deepEqual(tracker.check(PAGE_A, start + 65_000), []);
  assert.equal(tracker.snapshot().current.startTs, Math.floor((start + 65_000) / 1000));

  let last = [];
  for (let second = 10; second <= 60; second += 10) {
    last = tracker.check(PAGE_A, start + 65_000 + second * 1000);
  }
  assert.equal(last.length, 1);
  assert.equal(last[0].duration, 60);
  assert.equal(last[0].startTs, Math.floor((start + 65_000) / 1000));
});

test("idle 离开电脑暂停：结算并停止，active 恢复后重新检查", () => {
  const tracker = createTracker();
  const start = T0 + 100;

  tracker.check(PAGE_A, start);
  tracker.check(PAGE_A, start + 10_000);
  let events = tracker.setIdleAway(true, start + 12_250);
  assert.equal(events.length, 1);
  assert.equal(events[0].duration, 12);
  assert.equal(events[0].startTs, Math.floor(start / 1000));
  assert.equal(tracker.snapshot().reasons.idleAway, true);

  assert.deepEqual(tracker.check(PAGE_A, start + 22_250), []);
  assert.deepEqual(tracker.check(PAGE_A, start + 32_250), []);
  assert.deepEqual(tracker.setIdleAway(false, start + 40_000), []);
  assert.equal(tracker.isPaused(), false);
  assert.equal(tracker.snapshot().current, null);

  assert.deepEqual(tracker.check(PAGE_A, start + 40_000), []);
  assert.equal(tracker.snapshot().current.startTs, Math.floor((start + 40_000) / 1000));
});

test("离线暂停由调用方设置；多个暂停条件需全部解除才会恢复", () => {
  const tracker = createTracker();
  const start = T0 + 700;

  tracker.check(PAGE_A, start);
  tracker.check(PAGE_A, start + 10_000);
  let events = tracker.setOfflinePaused(true, start + 13_600);
  assert.equal(events.length, 1);
  assert.equal(events[0].duration, 13);
  assert.equal(events[0].startTs, Math.floor(start / 1000));
  assert.deepEqual(tracker.snapshot().reasons, { serverPaused: false, idleAway: false, offlinePaused: true });
  assert.equal(tracker.isPaused(), true);

  // Other reasons come and go while the offline pause remains in force.
  assert.deepEqual(tracker.setServerPaused(true, start + 14_000), []);
  assert.deepEqual(tracker.setServerPaused(false, start + 15_000), []);
  assert.deepEqual(tracker.setIdleAway(true, start + 16_000), []);
  assert.deepEqual(tracker.setIdleAway(false, start + 17_000), []);
  assert.equal(tracker.isPaused(), true);
  assert.deepEqual(tracker.check(PAGE_A, start + 30_000), []);
  assert.deepEqual(tracker.check(PAGE_A, start + 40_000), []);

  // Only clearing offlinePaused (e.g. onopen) resumes, and a re-check starts fresh.
  assert.deepEqual(tracker.setOfflinePaused(false, start + 50_000), []);
  assert.equal(tracker.isPaused(), false);
  assert.deepEqual(tracker.check(PAGE_A, start + 50_000), []);
  assert.equal(tracker.snapshot().current.startTs, Math.floor((start + 50_000) / 1000));

  let last = [];
  for (let second = 10; second <= 60; second += 10) {
    last = tracker.check(PAGE_A, start + 50_000 + second * 1000);
  }
  assert.equal(last.length, 1);
  assert.equal(last[0].duration, 60);
  assert.equal(last[0].startTs, Math.floor((start + 50_000) / 1000));
});

test("超过 20 秒的挂起缺口：只结算到上次检查时刻，丢弃挂起区间，再开始新片", () => {
  const tracker = createTracker();
  const start = T0 + 400;

  tracker.check(PAGE_A, start);
  for (let second = 1; second <= 10; second += 1) {
    assert.deepEqual(tracker.check(PAGE_A, start + second * 1000), []);
  }

  // The machine sleeps for 90s; the next observation is at +100s.
  const events = tracker.check(PAGE_A, start + 100_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].duration, 10);
  assert.equal(events[0].startTs, Math.floor(start / 1000));
  assert.equal(events[0].url, "https://example.com/read");
  assert.equal(tracker.snapshot().current.startTs, Math.floor((start + 100_000) / 1000));

  // The suspended 10s..100s interval is never counted: the next slice is 60s.
  let last = [];
  for (let second = 10; second <= 60; second += 10) {
    last = tracker.check(PAGE_A, start + 100_000 + second * 1000);
  }
  assert.equal(last.length, 1);
  assert.equal(last[0].duration, 60);
  assert.equal(last[0].startTs, Math.floor((start + 100_000) / 1000));
});

test("恰好 20 秒的间隔不算挂起；超过 1 毫秒才丢弃", () => {
  assert.equal(STALL_MS, 20_000);
  const tracker = createTracker();

  tracker.check(PAGE_A, T0);
  assert.deepEqual(tracker.check(PAGE_A, T0 + 20_000), []);
  assert.deepEqual(tracker.check(PAGE_A, T0 + 40_000), []);
  const events = tracker.check(PAGE_A, T0 + 60_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].duration, 60);
  assert.equal(events[0].startTs, Math.floor(T0 / 1000));

  // 20,001ms since the last observation is a stall. The just-started slice
  // has 0s up to the last observation, so nothing is emitted and the new
  // slice begins at "now".
  const afterGap = T0 + 60_000 + 20_001;
  assert.deepEqual(tracker.check(PAGE_A, afterGap), []);
  assert.equal(tracker.snapshot().current.startTs, Math.floor(afterGap / 1000));
});

test("挂起期间收到暂停：只结算到上次检查时刻，不把挂起区间算进去", () => {
  const tracker = createTracker();

  tracker.check(PAGE_A, T0);
  tracker.check(PAGE_A, T0 + 8_000);
  const events = tracker.setServerPaused(true, T0 + 100_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].duration, 8);
  assert.equal(events[0].startTs, Math.floor(T0 / 1000));
  assert.equal(tracker.isPaused(), true);
  assert.equal(tracker.snapshot().current, null);
});

test("原始 URL 含 query/hash/userinfo：按原始 URL 判身份，发送的 URL 已清洗", () => {
  const tracker = createTracker();
  const start = T0 + 600;
  const raw1 = "https://alice:secret@www.example.com:8443/docs/guide?token=abc&q=private#chapter-2";
  const raw2 = "https://www.example.com:8443/docs/guide?token=other#chapter-2";

  tracker.check({ url: raw1, title: "  Guide  " }, start);
  tracker.check({ url: raw1, title: "Guide" }, start + 10_000);

  // Same cleaned URL, different raw URL (query differs) => switch + settle.
  let events = tracker.check({ url: raw2, title: "Guide 2" }, start + 15_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].url, "https://www.example.com:8443/docs/guide");
  assert.equal(events[0].title, "Guide");
  assert.equal(events[0].duration, 15);
  assert.equal(events[0].startTs, Math.floor(start / 1000));
  for (const leaked of ["token", "secret", "alice", "?", "#", "chapter", "private"]) {
    assert.ok(!events[0].url.includes(leaked), `URL must not contain ${leaked}`);
  }

  // raw2 is the current page; entering about:blank settles it with the clean URL.
  events = tracker.check({ url: "about:blank", title: "" }, start + 20_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].url, "https://www.example.com:8443/docs/guide");
  assert.equal(events[0].title, "Guide 2");
  assert.equal(events[0].duration, 5);
  assert.equal(events[0].startTs, Math.floor((start + 15_000) / 1000));

  // A hash-only change is also a new raw URL for identity purposes.
  const tracker2 = createTracker();
  tracker2.check({ url: "https://example.com/page#one", title: "P" }, T0);
  tracker2.check({ url: "https://example.com/page#one", title: "P" }, T0 + 4_000);
  events = tracker2.check({ url: "https://example.com/page#two", title: "P" }, T0 + 7_000);
  assert.equal(events.length, 1);
  assert.equal(events[0].url, "https://example.com/page");
  assert.equal(events[0].duration, 7);
});

test("非法时间参数会被拒绝，空页面与无变化暂停调用是安全的", () => {
  const tracker = createTracker();
  assert.throws(() => tracker.check(PAGE_A, NaN), TypeError);
  assert.throws(() => tracker.check(PAGE_A, "1000"), TypeError);
  assert.deepEqual(tracker.setServerPaused(false, T0), []);
  assert.deepEqual(tracker.setIdleAway(false, T0), []);
  assert.deepEqual(tracker.setOfflinePaused(false, T0), []);
  assert.deepEqual(tracker.check(null, T0), []);
  assert.equal(tracker.isPaused(), false);
  assert.equal(tracker.snapshot().current, null);
  assert.equal(SLICE_MS, 60_000);
});
