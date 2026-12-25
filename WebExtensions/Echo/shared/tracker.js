/*
 * Echo Web Time — pure page-time state machine.
 *
 * The tracker knows nothing about chrome.*, WebSocket or storage. Callers
 * feed it the active page snapshot (or null) and explicit millisecond
 * timestamps, then persist/send whatever page events it returns.
 *
 * Time model:
 *   - A page is identified by its RAW url (including query/hash).
 *   - Emitted events carry the cleaned url (protocol.cleanUrl) only.
 *   - Staying on a page rolls over every 60s. The next slice starts at
 *     previousStart + duration*1000 so sub-second remainders are kept.
 *   - A gap longer than STALL_MS between observations means the machine
 *     probably slept: the active slice is settled at the last observation
 *     and the unobserved gap is discarded.
 */
(function (root, factory) {
  "use strict";

  if (typeof module === "object" && module.exports) {
    module.exports = factory(require("./protocol.js"));
  } else {
    root.EchoTracker = factory(root.EchoProtocol);
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function (Protocol) {
  "use strict";

  if (!Protocol) throw new Error("EchoTracker requires EchoProtocol to be loaded first");

  const SLICE_MS = 60 * 1000;
  const STALL_MS = 20 * 1000;

  function createTracker() {
    /** @type {{serverPaused:boolean, idleAway:boolean, offlinePaused:boolean}} */
    const reasons = { serverPaused: false, idleAway: false, offlinePaused: false };
    /** @type {{rawUrl:string, url:string, title:string, startMs:number}|null} */
    let current = null;
    /** @type {number|null} */
    let lastSeenMs = null;

    function isPaused() {
      return reasons.serverPaused || reasons.idleAway || reasons.offlinePaused;
    }

    function requireTime(nowMs) {
      if (typeof nowMs !== "number" || !Number.isFinite(nowMs)) {
        throw new TypeError("nowMs must be a finite number of milliseconds");
      }
      return nowMs;
    }

    function makeEvent(page, startMs, duration) {
      return {
        type: "page",
        url: page.url,
        title: page.title,
        startTs: Math.floor(startMs / 1000),
        duration,
      };
    }

    /** Settle the active slice at `atMs` and stop tracking the page. */
    function settleAt(atMs, events) {
      if (!current) return;
      const elapsed = atMs - current.startMs;
      const duration = elapsed > 0 ? Math.floor(elapsed / 1000) : 0;
      if (duration > 0) events.push(makeEvent(current, current.startMs, duration));
      current = null;
    }

    /**
     * 60-second rollover for the page that is still active. The next slice
     * begins at the previous start + whole seconds emitted, never at the
     * (possibly fractional) observation time, so no seconds are lost.
     */
    function rolloverAt(nowMs, events) {
      if (!current) return;
      const elapsed = nowMs - current.startMs;
      if (elapsed < SLICE_MS) return;
      const duration = Math.floor(elapsed / 1000);
      if (duration <= 0) return;
      events.push(makeEvent(current, current.startMs, duration));
      current.startMs += duration * 1000;
    }

    /**
     * If more than 20s passed since the last observation/event, settle the
     * active slice at that last observation and drop the suspended gap.
     * The caller is responsible for processing the new state at `nowMs`.
     */
    function absorbStall(nowMs, events) {
      if (lastSeenMs === null) return false;
      if (nowMs - lastSeenMs <= STALL_MS) return false;
      if (current) settleAt(lastSeenMs, events);
      return true;
    }

    /**
     * Observe the currently focused browser page.
     * @param {{url?:string, title?:string}|null} page active page or null when
     *        the browser is unfocused, no window/tab exists, or the page is
     *        not an http/https page.
     * @param {number} nowMs current epoch milliseconds.
     * @returns {Array<{type:"page",url:string,title:string,startTs:number,duration:number}>}
     */
    function check(page, nowMs) {
      const now = requireTime(nowMs);
      const events = [];

      // 1. Handle a suspend/sleep gap before looking at the new snapshot.
      absorbStall(now, events);
      lastSeenMs = now;

      // 2. Validate the new snapshot. Only http/https pages are tracked.
      const rawUrl = page && typeof page.url === "string" ? page.url : null;
      const cleanUrl = rawUrl === null ? null : Protocol.cleanUrl(rawUrl);
      if (isPaused() || cleanUrl === null) {
        // Entering a non-web page (or being paused) settles and stops.
        settleAt(now, events);
        return events;
      }

      const title = Protocol.normalizeTitle(page.title);

      // 3. No active page yet: start a fresh slice at `now`.
      if (!current) {
        current = { rawUrl, url: cleanUrl, title, startMs: now };
        return events;
      }

      // 4. Same raw URL (even if only the title changed): keep timing.
      if (current.rawUrl === rawUrl) {
        current.title = title;
        rolloverAt(now, events);
        return events;
      }

      // 5. Different raw URL: settle the old page, start the new one.
      settleAt(now, events);
      current = { rawUrl, url: cleanUrl, title, startMs: now };
      return events;
    }

    /**
     * Change one pause reason. Entering the paused state settles the current
     * page immediately; leaving it (when no other reason is active) leaves
     * the tracker idle until the caller checks the active tab again.
     */
    function setReason(reason, value, nowMs) {
      const now = requireTime(nowMs);
      const next = Boolean(value);
      if (reasons[reason] === next) return [];

      const events = [];
      const wasPaused = isPaused();
      absorbStall(now, events);
      reasons[reason] = next;

      if (!wasPaused && isPaused()) {
        // If a stall was absorbed above, current is already null and this
        // is a harmless no-op; otherwise settle at `now`.
        settleAt(now, events);
      }
      lastSeenMs = now;
      return events;
    }

    /** Server asked us to pause (sleep / hello_ack sleep / error). */
    function setServerPaused(paused, nowMs) {
      return setReason("serverPaused", paused, nowMs);
    }

    /** Idle detection says the user is away (only when idlePause is on). */
    function setIdleAway(away, nowMs) {
      return setReason("idleAway", away, nowMs);
    }

    /** Connection manager gave up after consecutive reconnect failures. */
    function setOfflinePaused(paused, nowMs) {
      return setReason("offlinePaused", paused, nowMs);
    }

    function snapshot() {
      return {
        paused: isPaused(),
        reasons: {
          serverPaused: reasons.serverPaused,
          idleAway: reasons.idleAway,
          offlinePaused: reasons.offlinePaused,
        },
        current: current
          ? {
              url: current.url,
              title: current.title,
              startTs: Math.floor(current.startMs / 1000),
              startedAtMs: current.startMs,
            }
          : null,
        lastSeenMs,
      };
    }

    return {
      check,
      setServerPaused,
      setIdleAway,
      setOfflinePaused,
      isPaused,
      snapshot,
    };
  }

  return {
    SLICE_MS,
    STALL_MS,
    createTracker,
  };
});
