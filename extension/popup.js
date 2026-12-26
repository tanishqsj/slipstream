const api = globalThis.browser ?? globalThis.chrome;

async function load() {
  const cfg = await api.storage.local.get({ enabled: true, port: 0, token: "" });
  document.getElementById("enabled").checked = cfg.enabled;
  document.getElementById("port").value = cfg.port || "";
  document.getElementById("token").value = cfg.token || "";
}

document.getElementById("save").addEventListener("click", async () => {
  const enabled = document.getElementById("enabled").checked;
  const port = Number(document.getElementById("port").value) || 0;
  const token = document.getElementById("token").value.trim();
  await api.storage.local.set({ enabled, port, token });
  const el = document.getElementById("status");
  el.textContent = "Saved.";
  setTimeout(() => { el.textContent = ""; }, 1500);
});

load();
