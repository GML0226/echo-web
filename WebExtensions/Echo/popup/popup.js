/*
 * Echo Web Time — popup logic.
 *
 * Classic script (no modules, no inline handlers) shared by the Chrome and
 * Firefox builds. The background worker owns the authoritative state; the
 * popup polls it once per second while open and sends settings changes to it.
 */
(function () {
  "use strict";

  const MESSAGE = Object.freeze({
    getStatus: "echo-web-time:get-status",
    saveSettings: "echo-web-time:save-settings",
  });

  const DEFAULTS = Object.freeze({ port: 19808, token: "", idlePause: true });
  const POLL_MS = 1000;

  const els = {};
  let pollTimer = null;
  let saving = false;
  let formDirty = false;
  let disposed = false;
  let siteAccess = false;

  function byId(id) {
    return document.getElementById(id);
  }

  function setText(el, text) {
    if (el && el.textContent !== text) el.textContent = text;
  }

  function setTone(el, tone) {
    if (!el) return;
    if (tone) el.dataset.tone = tone;
    else delete el.dataset.tone;
  }

  function errorText(err) {
    return err && err.message ? err.message : String(err || "未知错误");
  }

  /** Strict port validation matching the background (1–65535 integer). */
  function parsePort(value) {
    const text = String(value == null ? "" : value).trim();
    if (!/^\d+$/.test(text)) return null;
    const n = Number(text);
    if (!Number.isSafeInteger(n) || n < 1 || n > 65535) return null;
    return n;
  }

  function fillForm(settings) {
    const s = settings && typeof settings === "object" ? settings : DEFAULTS;
    els.port.value = String(Number.isSafeInteger(s.port) ? s.port : DEFAULTS.port);
    els.token.value = typeof s.token === "string" ? s.token : "";
    els.idlePause.checked = typeof s.idlePause === "boolean" ? s.idlePause : DEFAULTS.idlePause;
    formDirty = false;
  }

  function setFormMessage(text, tone) {
    setText(els.formMessage, text);
    setTone(els.formMessage, tone || "");
  }

  function setBusy(busy) {
    els.saveButton.disabled = busy;
    els.resetButton.disabled = busy;
    setText(els.saveButton, busy ? "保存中…" : "保存并重连");
  }

  function renderStatus(status) {
    if (!status || typeof status !== "object") return;

    setText(els.statusLabel, String(status.label || "未知状态"));
    setTone(els.status, typeof status.tone === "string" ? status.tone : "wait");
    els.status.dataset.state = String(status.state || "");
    setText(els.statusDetail, String(status.detail || ""));

    const current = status.current && typeof status.current === "object" ? status.current : null;
    if (current) {
      const title =
        typeof current.title === "string" && current.title.trim().length > 0
          ? current.title
          : typeof current.domain === "string" && current.domain
            ? current.domain
            : "无标题页面";
      setText(els.pageTitle, title);
      els.pageTitle.dataset.empty = "false";
      if (typeof current.domain === "string" && current.domain.length > 0) {
        setText(els.pageDomain, current.domain);
        els.pageDomain.hidden = false;
      } else {
        setText(els.pageDomain, "");
        els.pageDomain.hidden = true;
      }
    } else {
      let emptyTitle = "当前未统计页面";
      if (status.state === "connecting") emptyTitle = "连接后开始统计焦点网页";
      else if (status.state === "connected") emptyTitle = "当前页面不在统计范围";
      setText(els.pageTitle, emptyTitle);
      els.pageTitle.dataset.empty = "true";
      setText(els.pageDomain, "");
      els.pageDomain.hidden = true;
    }

    const rawCount = Number(status.pendingCount);
    const count = Number.isFinite(rawCount) ? Math.max(0, Math.floor(rawCount)) : 0;
    setText(els.pendingCount, String(count));

    let note = "全部已确认";
    if (count > 0) {
      if (status.unauthorized) note = "已保留，等待新令牌";
      else if (status.offlinePaused) note = "已保留，等待服务恢复";
      else note = "等待服务确认";
    }
    setText(els.pendingNote, note);
  }

  function showCommError(err) {
    setText(els.statusLabel, "无法读取状态");
    setTone(els.status, "danger");
    els.status.dataset.state = "error";
    setText(els.statusDetail, "扩展后台暂时没有响应，请关闭后重新打开弹窗。" + (err ? "" : ""));
  }

  async function refreshStatus(fill) {
    if (disposed) return;
    try {
      const response = await EchoApi.sendRuntimeMessage({ type: MESSAGE.getStatus });
      if (disposed) return;
      if (!response || !response.ok || !response.status) {
        showCommError(response && response.error);
        return;
      }
      if (fill && !formDirty) fillForm(response.status.settings || DEFAULTS);
      renderStatus(response.status);
    } catch (err) {
      if (!disposed) showCommError(err);
    }
  }

  async function saveSettings(payload, successText) {
    if (saving) return;
    saving = true;
    setBusy(true);
    setFormMessage("正在保存并重新连接…", "");
    try {
      const response = await EchoApi.sendRuntimeMessage({
        type: MESSAGE.saveSettings,
        settings: payload,
      });
      if (disposed) return;
      if (!response || !response.ok) {
        if (response && response.status) renderStatus(response.status);
        setFormMessage((response && response.error) || "保存失败，请重试。", "error");
        return;
      }
      const saved = response.settings || payload;
      fillForm(saved);
      formDirty = false;
      if (response.status) renderStatus(response.status);
      setFormMessage(successText, "ok");
    } catch (err) {
      if (!disposed) setFormMessage("保存失败：" + errorText(err), "error");
    } finally {
      saving = false;
      if (!disposed) setBusy(false);
    }
  }

  function onSubmit(event) {
    event.preventDefault();
    if (saving) return;
    const port = parsePort(els.port.value);
    if (port === null) {
      setFormMessage("端口需为 1–65535 的整数。", "error");
      els.port.focus();
      return;
    }
    const payload = {
      port,
      token: els.token.value,
      idlePause: els.idlePause.checked,
    };
    saveSettings(payload, "已保存，正在重新连接本机 Echo。");
  }

  function onReset() {
    if (saving) return;
    fillForm(DEFAULTS);
    saveSettings({ port: DEFAULTS.port, token: DEFAULTS.token, idlePause: DEFAULTS.idlePause }, "已恢复默认设置并重新连接。");
  }

  function onFormEdited() {
    formDirty = true;
    if (els.formMessage.dataset.tone === "error") setFormMessage("", "");
  }

  function cleanup() {
    disposed = true;
    if (pollTimer !== null) {
      window.clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  function renderSiteAccess(enabled, detail) {
    siteAccess = enabled;
    setText(els.siteAccessButton, enabled ? "取消授权" : "授权识别");
    setText(els.siteAccessDetail, detail || (enabled
      ? "已开启，浏览网页时补全站点资料。"
      : EchoApi.detectBrowserName() === "Firefox" ? "授权后获取站名和网站图标。" : "授权后读取活动网页声明的站名。"));
    els.siteAccessButton.disabled = false;
  }

  async function toggleSiteAccess() {
    els.siteAccessButton.disabled = true;
    try {
      await EchoApi.setSiteAccess(!siteAccess);
      renderSiteAccess(await EchoApi.hasSiteAccess());
    } catch (_) {
      renderSiteAccess(siteAccess, "无法更改授权，请在浏览器扩展设置中重试。");
    }
  }

  function init() {
    els.status = byId("status");
    els.statusLabel = byId("status-label");
    els.statusDetail = byId("status-detail");
    els.pageTitle = byId("page-title");
    els.pageDomain = byId("page-domain");
    els.pendingCount = byId("pending-count");
    els.pendingNote = byId("pending-note");
    els.form = byId("settings-form");
    els.port = byId("port");
    els.token = byId("token");
    els.idlePause = byId("idle-pause");
    els.formMessage = byId("form-message");
    els.saveButton = byId("save-button");
    els.resetButton = byId("reset-button");
    els.siteAccessButton = byId("site-access-button");
    els.siteAccessDetail = byId("site-access-detail");

    if (typeof EchoApi === "undefined") {
      showCommError(new Error("EchoApi unavailable"));
      return;
    }

    els.form.addEventListener("submit", onSubmit);
    els.resetButton.addEventListener("click", onReset);
    els.form.addEventListener("input", onFormEdited);
    els.form.addEventListener("change", onFormEdited);
    els.siteAccessButton.addEventListener("click", toggleSiteAccess);
    EchoApi.hasSiteAccess().then(renderSiteAccess, () => {
      setText(els.siteAccessDetail, "无法读取浏览器授权状态。");
    });
    window.addEventListener("pagehide", cleanup, { once: true });

    refreshStatus(true);
    pollTimer = window.setInterval(() => {
      refreshStatus(false);
    }, POLL_MS);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init, { once: true });
  } else {
    init();
  }
})();
