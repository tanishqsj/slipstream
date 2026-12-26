const HOST_NAME = "com.tanishqsj.slipstream";
const api = globalThis.browser ?? globalThis.chrome;

async function getConfig() {
  const defaults = { enabled: true, port: 0, token: "" };
  try {
    const stored = await api.storage.local.get(defaults);
    return stored;
  } catch {
    return defaults;
  }
}

async function collectCookieHeader(url) {
  try {
    const cookies = await api.cookies.getAll({ url });
    return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

async function forwardDownload(payload, cfg) {
  if (cfg.port > 0 && cfg.token) {
    try {
      const resp = await fetch(`http://127.0.0.1:${cfg.port}/v1/downloads`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-Slipstream-Token": cfg.token,
        },
        body: JSON.stringify(payload),
      });
      if (resp.ok) return true;
    } catch {
      // Fall back to native messaging host when local bridge port isn't configured/reachable.
    }
  }
  try {
    await api.runtime.sendNativeMessage(HOST_NAME, payload);
    return true;
  } catch {
    return false;
  }
}

api.downloads.onCreated.addListener(async (item) => {
  const cfg = await getConfig();
  if (!cfg.enabled) return;
  const url = item.finalUrl || item.url;
  if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) return;

  const cookies = await collectCookieHeader(url);
  const payload = {
    url,
    filename: item.filename || undefined,
    referer: item.referrer || undefined,
    user_agent: navigator.userAgent,
    cookies: cookies || undefined,
    max_connections: 16,
  };

  const sent = await forwardDownload(payload, cfg);
  if (sent) {
    try {
      await api.downloads.cancel(item.id);
      await api.downloads.erase({ id: item.id });
    } catch {
      // Browser may have already completed or removed tiny responses.
    }
  }
});
