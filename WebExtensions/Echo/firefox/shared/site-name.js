// The result is returned to the background by the browser's scripting API.
(() => {
  "use strict";

  const head = document.head;
  if (!head) return null;

  function result(raw) {
    if (typeof raw !== "string" || raw.length > 256) return null;
    const name = raw.trim().replace(/\s+/gu, " ");
    if (!name || Array.from(name).length > 80) return null;
    return { host: location.hostname, name };
  }

  for (const selector of [
    'meta[property="og:site_name"]',
    'meta[name="application-name"]',
    'meta[name="apple-mobile-web-app-title"]',
  ]) {
    const site = result(head.querySelector(selector)?.content);
    if (site) return site;
  }

  // Only WebSite entries describe the site as a whole. Bound parsing work on
  // pages with large sets of structured data.
  const scripts = head.querySelectorAll('script[type="application/ld+json"]');
  for (const script of Array.from(scripts).slice(0, 4)) {
    const raw = script.textContent;
    if (raw.length > 16_384) continue;
    let data;
    try {
      data = JSON.parse(raw);
    } catch (_) {
      continue;
    }
    const entries = Array.isArray(data) ? data : [data];
    for (const entry of entries.slice(0, 8)) {
      const graph = Array.isArray(entry?.["@graph"]) ? entry["@graph"].slice(0, 16) : [];
      for (const node of [entry, ...graph]) {
        const types = Array.isArray(node?.["@type"]) ? node["@type"] : [node?.["@type"]];
        if (!types.includes("WebSite")) continue;
        const site = result(node.name);
        if (site) return site;
      }
    }
  }
  return null;
})();
