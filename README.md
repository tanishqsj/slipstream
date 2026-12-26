<div align="center">

<h1>Slipstream</h1>

<p><strong>A native, GPU-accelerated Windows 11 download manager built in pure Rust on <code>rustyfiles</code>'s <code>rf-gpui</code> stack.</strong></p>

<p>Zero WebView &bull; Zero Electron &bull; Mica / Acrylic / HyperGlass &bull; 120 FPS virtualized lists &bull; Live chunk heatmap</p>

<p>
  <a href="https://github.com/tanishqsj/slipstream/releases">
    <img src="https://img.shields.io/github/v/release/tanishqsj/slipstream?style=for-the-badge&label=Download%20x64&color=7CC4B8&labelColor=202226" alt="Download Latest Release" />
  </a>
  <a href="https://github.com/tanishqsj/slipstream/actions/workflows/release.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/tanishqsj/slipstream/release.yml?branch=main&style=for-the-badge&label=Windows%20x64%20CI&labelColor=202226" alt="CI Status" />
  </a>
  <a href="#-rustyfiles-integration">
    <img src="https://img.shields.io/badge/rustyfiles-Add--on%20Ready-7CC4B8?style=for-the-badge&labelColor=202226" alt="rustyfiles Add-on Ready" />
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-ADB2B8?style=for-the-badge&labelColor=202226" alt="MIT License" />
  </a>
</p>

<p>
  <img src="https://img.shields.io/badge/Platform-Windows%2011%20x64-0078D4?style=flat-square&logo=windows11&logoColor=white" alt="Windows 11 x64" />
  <img src="https://img.shields.io/badge/Rust-Edition%202024-DEA584?style=flat-square&logo=rust&logoColor=white" alt="Rust Edition 2024" />
  <img src="https://img.shields.io/badge/UI-rf--gpui%200.3.0-2A2C31?style=flat-square" alt="rf-gpui 0.3.0" />
  <img src="https://img.shields.io/badge/Engine-aria2c%201.37.0-2A2C31?style=flat-square" alt="aria2c 1.37.0" />
  <img src="https://img.shields.io/badge/DB-SQLite%20WAL-2A2C31?style=flat-square" alt="SQLite WAL" />
</p>

<p>
  <a href="#-quick-start"><strong>Quick Start</strong></a> &bull;
  <a href="#-features"><strong>Features</strong></a> &bull;
  <a href="#-rustyfiles-integration"><strong>rustyfiles Integration</strong></a> &bull;
  <a href="#-cli-reference"><strong>CLI Reference</strong></a> &bull;
  <a href="#-browser-extension"><strong>Browser Extension</strong></a> &bull;
  <a href="#-building-from-source"><strong>Build</strong></a>
</p>

</div>

---

## Preview

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ [●] Slipstream  [rustyfiles look]  |  Search / Paste URL (Ctrl+K)    — □ ×  │  <- Custom Titlebar
├──────────────┬─────────────────────────────────────────┬─────────────────────┤
│  QUEUES      │ RDR2_Full.zip                  11.8MiB/s│ INSPECTOR (Space)   │
│  All      14 │ ████████████████░░░░░░░░░░░░░░░ 42%     │ RDR2_Full.zip       │
│  Active    1 │ D:\rdr2 • 16/16 CN • ETA 1h 32m         │ 115.2 GiB • 16 CN   │
│  Paused    2 │─────────────────────────────────────────│                     │
│  Done     11 │ dataset_v4.tar  [Link Expired]  0 B/s   │ LIVE SPEED GRAPH    │
│  Failed    0 │ █████░░░░░░░░░░░░░░░░░░░░░░░░░░ 18%     │ ▄▅▆▇▇▆▇█▇▇▆▇█▇      │
│              │ E:\ml • 0/16 CN • ETA —                 │                     │
│  TYPES       │─────────────────────────────────────────│ 64-BUCKET HEATMAP   │
│  Archives    │ weights.safetensors             0 B/s   │ ████░███░████░██░█  │
│  Media       │ ███████████████████████████████ 100%    │                     │
│  Software    │ D:\models • 0/16 CN • ETA —             │ POST-DOWNLOAD       │
│              │                                         │ ☑ Shrink-in-place   │
│  DRIVES      │                                         │ ☐ Verify SHA-256    │
│  C: 48 GiB   │                                         │                     │
│  D: 132 GiB  │                                         │ [Pause] [Hot-Swap]  │
├──────────────┴─────────────────────────────────────────┴─────────────────────┤
│ ⚡ 11.8 MiB/s | CN: 16 | Sleep Blocked | Limit: ∞   Material: Mica | Healthy │  <- Status Center
└──────────────────────────────────────────────────────────────────────────────┘
```

---

## ✨ Features

| Feature | What It Does |
| --- | --- |
| **Native GPU UI (`rf-gpui`)** | Renders directly via DirectX using `rustyfiles`'s exact [`gelenmedya/rf-gpui`](https://github.com/gelenmedya/rf-gpui) fork (`0.3.0`)—zero WebView or Electron overhead. |
| **Virtualized Lists** | Uses GPUI's `uniform_list` so large download histories scroll smoothly without stalling the UI thread. |
| **Strict Off-Thread Engine** | SQLite, filesystem checks, disk space scans, hashing, extraction, and `aria2c` RPC/WebSocket loops run off the UI thread. A 350 ms background poller pushes compact `EngineSnapshot` frames over a bounded channel. |
| **Bulletproof `aria2c` Supervision** | Launches `aria2c.exe` with `CREATE_NO_WINDOW` (`0x08000000`), an ephemeral loopback port, a 32-byte CSPRNG RPC secret, `session.aria2` recovery, and a Win32 **Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) so no zombie process ever survives exit or crashes. |
| **64-Bucket Chunk Heatmap** | Decodes `aria2`'s MSB-first hex `bitfield` into 64 normalized buckets rendered live inside the Inspector drawer alongside a 60-sample speed sparkline. |
| **Expired-Link Hot-Swap** | Flags HTTP `403` / `410` expired signed CDN links as `LinkExpired` while keeping the partial file and `.aria2` control file untouched. Swap in a fresh URL to resume from the exact byte stopped at. |
| **Shrink-in-Place ZIP Extraction** | Extracts entries in reverse `header_start` order using `zip` `9.3` + `File::set_len`, progressively shrinking the archive after each flushed entry so large archives do not require 2× free disk space. Rejects zip-slip paths up front. |
| **SHA-256 & Space Guard** | Preflights drive capacity via `GetDiskFreeSpaceExW` and supports cancellable streaming SHA-256 verification. |
| **Windows 11 Shell Integration** | Supports **Mica**, **Mica Alt**, **Acrylic**, **Solid**, and optional **HyperGlass** (`rf-glass`), plus `SetThreadExecutionState` sleep blocking, `ITaskbarList3` taskbar progress, WinRT Action Center toasts, and system tray support. |
| **Live `rustyfiles` Theming** | Watches `look.json` v1 live for theme, all 15 palette colors, accent, font family, text scaling (`75%–125%`), language (`en`, `tr`, `de`), and backdrop material changes with zero restart. |
| **Browser Capture Bridge** | Local authenticated `axum` HTTP server (`127.0.0.1`) + Chrome/Edge Native Messaging host paired with a Manifest V3 extension in [`extension/`](extension/). |

---

## 🏗️ Architecture

```mermaid
flowchart LR
    UI["dm-app (slipstream.exe)<br/>rf-gpui 0.3.0 UI Thread"]
    CORE["dm-core<br/>Models · Bitfield · RingBuffer · look.json"]
    WIN["dm-win32<br/>JobObject · Mica/HyperGlass · Taskbar · SleepLock"]
    ARIA["dm-aria2<br/>Supervisor · JSON-RPC 2.0 · WS Poller (350ms)"]
    DB["dm-storage<br/>SQLite WAL · hyperdownload-history.json"]
    POST["dm-postprocess<br/>Space Guard · SHA-256 · Shrink-in-Place ZIP"]
    BR["dm-bridge<br/>axum Loopback HTTP · Native Messaging"]
    EXE["aria2c.exe<br/>(Sidecar Process)"]
    EXT["Chrome / Edge<br/>MV3 Extension"]
    RF["rustyfiles<br/>look.json · addons.json · Optional RPC"]

    EXT --> BR
    BR --> UI
    RF -. "look.json & CLI" .-> UI
    RF -. "Optional /jsonrpc" .-> ARIA
    UI <-->|"Bounded Snapshot & Command Channels"| ARIA
    ARIA -->|"Loopback JSON-RPC + WS"| EXE
    ARIA --> DB
    ARIA --> POST
    UI --> WIN
    ARIA --> WIN
    UI --> CORE
    ARIA --> CORE
```

### Workspace Crates

| Crate | Purpose |
| --- | --- |
| [`crates/dm-core`](crates/dm-core) | Shared domain models, URL/category/format helpers, 64-bucket bitfield heatmap decoder, 60-sample speed ring buffer, `rustyfiles` `look.json` v1 parser, tolerant CLI parser, and `en`/`tr`/`de` strings. |
| [`crates/dm-win32`](crates/dm-win32) | Win32 platform layer (`windows` `0.62`): `JobObject`, `BackdropController` (Mica/Mica Alt/Acrylic/Solid + optional `rf-glass`), `SleepLock`, `ITaskbarList3`, drive enumeration, MTA WinRT toast notifications, `look.json` watcher, and off-by-default autostart helper. |
| [`crates/dm-aria2`](crates/dm-aria2) | `aria2c.exe` sidecar supervisor with auto-restart watchdog, ephemeral port + 32-byte CSPRNG secret, JSON-RPC 2.0 client with Hot-Swap & HyperDownload status decorator, WebSocket event listener, and 350 ms poller. |
| [`crates/dm-storage`](crates/dm-storage) | `sqlx` SQLite repository in WAL mode (embedded migrations) plus `rustyfiles` `hyperdownload-history.json` compatibility helper. |
| [`crates/dm-postprocess`](crates/dm-postprocess) | Drive-space preflight guard, streaming SHA-256 verifier, zip-slip sanitizer, and reverse-truncation shrink-in-place ZIP extractor (`zip` `9.3`). |
| [`crates/dm-bridge`](crates/dm-bridge) | Constant-time-token-authenticated `axum` HTTP bridge (`/v1/health`, `/v1/downloads`, `/v1/hotswap`) and Chrome/Edge Native Messaging stdio framing + HKCU registry helpers. |
| [`crates/dm-app`](crates/dm-app) | `slipstream.exe` binary (`windows_subsystem = "windows"` in release), GPUI window & views, tray icon, background runtime orchestration, and headless `serve` proxy. |

---

## 🚀 Quick Start

### Option A — Download the Prebuilt Windows x64 Build

> **Current build target:** Windows 11 **x64** (`x86_64-pc-windows-msvc`). Each build zip bundles both `slipstream.exe` and `aria2c.exe` (`1.37.0`) at the root of the archive.

<p>
  <a href="https://github.com/tanishqsj/slipstream/releases">
    <img src="https://img.shields.io/badge/Releases-Download%20slipstream--x64.zip-7CC4B8?style=for-the-badge&logo=github&logoColor=0B2621&labelColor=202226" alt="Download from Releases" />
  </a>
  <a href="https://github.com/tanishqsj/slipstream/actions/workflows/release.yml">
    <img src="https://img.shields.io/badge/Actions-Latest%20CI%20Artifacts-ADB2B8?style=for-the-badge&logo=githubactions&logoColor=white&labelColor=202226" alt="Download from Actions" />
  </a>
</p>

1. Grab `slipstream-<version>-x64.zip` from **Releases** (for tagged `v*.*.*` versions) or **Actions → Build & Release (Windows x64) → Artifacts → `slipstream-x64`** (for `main` branch builds).
2. Extract to any folder (e.g. `C:\Tools\Slipstream\`).
3. Run `slipstream.exe`.

> **Data storage:** Slipstream stores all user data **outside** its install folder so updates never wipe your history:
> - Config: `%APPDATA%\slipstream`
> - SQLite DB, `session.aria2`, `rpc.json`, `bridge.json`, `hyperdownload-history.json`: `%LOCALAPPDATA%\slipstream`

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` | Open **Add Download** (prefilled if clipboard holds an `http://`, `https://`, or `magnet:?` link) or open the Command Palette |
| `Space` | Toggle the right-hand **Inspector** drawer (sparkline, 64-bucket heatmap, post-download options, Hot-Swap) |
| `Esc` | Close active modal or settings panel |

---

## 🧩 `rustyfiles` Integration

Slipstream is designed from day one to comply with **`rustyfiles`'s add-on contract** (`docs/addons.md`):

- Standalone executable named `slipstream.exe` at the zip root (never loaded in-process).
- Matches `rustyfiles`'s `rf-gpui` `0.3.0` fork, `windows` `0.62`, and `rf-glass` HyperGlass crate.
- Reads `RUSTYFILES_LOOK` (fallback: `<exe_dir>/../../look.json`) and live-updates palette, accent, font, `text_percent`, language (`en`, `tr`, `de`), and backdrop material (`mica`, `mica_alt`, `acrylic`, `solid`, `glass` → Acrylic fallback).
- Never self-updates and never enables Windows autostart silently.
- Implements `--uninstall` to clean up browser native messaging registry keys, any optional `HKCU\...\Run` entry, and any headless daemon.
- Skips touching browser registry keys when `RUSTYFILES_CONFIG_DIR` is set (safe for isolated `rustyfiles` test copies).
- Includes ready-to-submit [`rustyfiles/addons.entry.json`](rustyfiles/addons.entry.json) and step-by-step guide in [`rustyfiles/INTEGRATION.md`](rustyfiles/INTEGRATION.md).

### Optional Headless `hyperdownload`-Compatible Mode

Run Slipstream headlessly so `rustyfiles` can control it over the exact same JSON-RPC contract (`rpc.json`, `hdKind`, `hdSegments`, `hdMap`, `hdEta`):

```powershell
.\slipstream.exe serve --data C:\path\to\data --downloads C:\path\to\downloads
```

### Testing Inside an Isolated `rustyfiles` Copy

```powershell
$env:RUSTYFILES_ADDONS_MANIFEST = "C:\path\to\test-addons.json"
$env:RUSTYFILES_CONFIG_DIR = "C:\temp\rf-slipstream-test"
$env:RUSTYFILES_MULTI_INSTANCE = "1"
cargo run -p rf-app --bin rustyfiles
```

---

## 🛠️ CLI Reference

Unknown flags are silently ignored for forward compatibility with future `rustyfiles` versions.

| Command / Flag | Description |
| --- | --- |
| `slipstream.exe` | Launch the native GPUI desktop application |
| `--theme <system\|light\|dark\|black>` | Override initial theme mode (when no `look.json` overrides it) |
| `--lang <code>` | Set UI language (`en`, `tr`, `de`; falls back to English) |
| `--settings` | Launch directly into Settings state |
| `--add <url>` | Open the Add Download modal prefilled with `<url>` |
| `--watch <gid> <file>` | Accepted for `rustyfiles` compatibility |
| `--downloads <dir>` | Override the default download directory |
| `serve --data <dir> --downloads <dir>` | Run headless `aria2c` supervisor + decorated `/jsonrpc` proxy and write `rpc.json` |
| `--register` | Register Chrome/Edge/Brave/Chromium native messaging host (`HKCU` only) |
| `--unregister` | Remove native messaging host registry keys and `native-host.json` |
| `--uninstall` | Clean uninstall: unregister native host, remove optional autostart entry, stop headless daemon |
| `--native-host` | Run in Chrome/Edge stdio Native Messaging trampoline mode |

### Local HTTP Bridge API (`dm-bridge`)

When running, Slipstream binds an authenticated loopback server and writes its port and token to `%LOCALAPPDATA%\slipstream\bridge.json`.

| Endpoint | Auth | Purpose |
| --- | --- | --- |
| `GET /v1/health` | None | Returns `{ "ok": true, "app": "slipstream" }` |
| `POST /v1/downloads` | `X-Slipstream-Token` or `Bearer` | Enqueue an `AddDownloadRequest` (`url`, `filename`, `dir`, `referer`, `user_agent`, `cookies`, `headers`, `max_connections`, `post_process`) |
| `POST /v1/hotswap` | `X-Slipstream-Token` or `Bearer` | Replace an expired signed URL (`id`, `new_url`, `headers`, `cookies`, `referer`) |

---

## 🌐 Browser Extension

A companion **Manifest V3** extension lives in [`extension/`](extension/):

- Hooks `chrome.downloads.onCreated`, captures `url`, `filename`, `Referer`, `User-Agent`, and `Cookie` header (`chrome.cookies.getAll`), cancels the browser download, and forwards it to Slipstream via the local HTTP bridge (falling back to Native Messaging).
- Load unpacked via **Chrome / Edge → Extensions → Developer mode → Load unpacked → `extension/`**, or download `slipstream-<version>-extension.zip` from Releases/Actions.

---

## 🔧 Building from Source

### Prerequisites (Windows 11 x64)

- **Rust stable** (`x86_64-pc-windows-msvc`) via [rustup](https://rustup.rs/)
- **Visual Studio Build Tools** with the *Desktop development with C++* workload (Windows SDK + MSVC linker)
- **`aria2c.exe`** on `PATH`, beside `slipstream.exe`, or at `assets/bin/aria2c.exe`

### Commands

```powershell
# Run unit tests (domain, post-processing, SQLite WAL, bridge & native host)
cargo test -p dm-core -p dm-postprocess -p dm-storage -p dm-bridge

# Optimized dev-iteration build -> target/fast/slipstream.exe
cargo build --profile fast -p dm-app

# Full release build (thin LTO, stripped, panic=abort) -> target/release/slipstream.exe
cargo build --release -p dm-app

# Optional: build without HyperGlass (rf-glass)
cargo build --release -p dm-app --no-default-features
```

---

## 🗺️ Roadmap & Status

- [x] Workspace architecture matching `rustyfiles`'s `rf-gpui` `0.3.0` + `windows` `0.62` stack
- [x] `aria2c` Job Object supervisor, JSON-RPC 2.0 client, WebSocket listener & 350 ms poller
- [x] SQLite WAL persistence + `hyperdownload-history.json` compatibility helper
- [x] 64-bucket chunk heatmap, 60-sample sparkline, expired-link Hot-Swap, shrink-in-place ZIP extractor
- [x] Live `look.json` v1 watcher, Mica/Acrylic/Solid/HyperGlass backdrops, `--uninstall` & `serve` mode
- [x] Windows `x64` GitHub Actions CI + MV3 browser extension
- [ ] First tagged CI release (`v0.1.0`) & real SHA-256 / icon in `rustyfiles/addons.entry.json`
- [ ] Interactive text inputs inside Add URL / Hot-Swap / Command Palette modals
- [ ] Windows ARM64 (`aarch64-pc-windows-msvc`) cross-compiled release builds

---

## ❓ Troubleshooting

- **`aria2c` shows Unavailable:** Ensure `aria2c.exe` sits beside `slipstream.exe`, inside `assets/bin/`, or on your `PATH`.
- **HyperGlass falls back to Acrylic:** HyperGlass requires Windows 11 with compatible GPU capture support; automatic Acrylic fallback is expected otherwise.
- **No toast notifications when running straight from `target/`:** Windows only displays WinRT toasts for processes whose AppUserModelID is registered by a shortcut/installer.

---

## 📄 License

Released under the [MIT License](LICENSE) &copy; 2026 tanishqsj.

Slipstream uses `gelenmedya/rf-gpui` and optionally `rf-glass` from [`gelenmedya/rustyfiles`](https://github.com/gelenmedya/rustyfiles) (MIT), and supervises [`aria2`](https://github.com/aria2/aria2) (`aria2c.exe`) as an external sidecar process.
