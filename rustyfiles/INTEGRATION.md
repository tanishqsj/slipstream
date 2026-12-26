# Integrating Slipstream with `rustyfiles`

This document maps every requirement in `rustyfiles` (`docs/addons.md`, `crates/rf-app/src/addons.rs`, `crates/rf-app/src/addon_look.rs`, `crates/rf-app/src/hyperdownload.rs`, and `crates/rf-glass`) to Slipstream's implementation.

## Corrections vs. the Initial Blueprint

After auditing the `rustyfiles` reference repository (`v1.3.5-beta.1`), three key architectural adjustments were made so Slipstream matches `rustyfiles` accurately:

1. **GPUI stack (`rf-gpui`, not `gpui-component`)** — `rustyfiles` does not use `gpui-component`. It uses Rust edition `2024`, Cargo `resolver = "3"`, `windows = "0.62"`, and its own GPUI `0.3.0` fork (`gelenmedya/rf-gpui`, rev `daa1368912dd9d7d5db97aeeb258a6f3fcca5f16`). Slipstream pins the exact same `rf-gpui` revision and `windows = "0.62"`.
2. **Standalone add-on model (never loaded in-process)** — `rustyfiles` installs add-ons as standalone executables named `<id>.exe` at the top of per-architecture release zips (`x64` and `arm64`), unpacked under `%LOCALAPPDATA%\rustyfiles-addons\slipstream\<version>\` (or `<data>\addons\slipstream\<version>\` for portable or `RUSTYFILES_CONFIG_DIR` copies).
3. **HyperGlass (`rf-glass`) + `look.json` v1 compliance (mandatory since 2026-12-24)** — `rustyfiles` writes `look.json` atomically beside the add-ons folder and passes `RUSTYFILES_LOOK` plus `--theme` and `--lang`. Slipstream parses and live-watches `look.json` for theme, palette colors, accent, font family, `text_percent`, language, and window material (`mica`, `mica_alt`, `acrylic`, `solid`, `glass` via `rf-glass` with automatic Acrylic fallback).

## Add-on Contract Checklist

| `docs/addons.md` Rule | Slipstream Implementation |
| --- | --- |
| `<id>.exe` at zip root | `crates/dm-app` builds `[[bin]] name = "slipstream"` (`slipstream.exe`) |
| External data folder | Stores config/SQLite/session in `%APPDATA%\slipstream` & `%LOCALAPPDATA%\slipstream` (never inside `<id>\<version>\`) |
| Launch CLI flags | Supports `--theme <system\|light\|dark\|black>`, `--lang <code>`, `--settings`, `--add <url>`, `--watch <gid> <file>`, and silently ignores unknown flags |
| `RUSTYFILES_LOOK` & fallback | Reads `RUSTYFILES_LOOK`, falls back to `<exe_dir>/../../look.json`, falls back to system theme when absent |
| Live `look.json` watching | `dm-win32::look_watch` polls atomic replacements and re-applies palette, font, scale, language, and material without restart |
| HyperGlass (`material: "glass"`) | Optional default-on `hyperglass` feature in `dm-win32` calls `rf_glass::attach` / `rf_glass::set_look`, falling back to Acrylic on failure |
| Clean uninstall | `--uninstall` unregisters Chromium native messaging hosts, clears any optional `HKCU\...\Run` entry, and signals any running headless daemon to stop |
| No auto-update or silent autostart | Never self-updates; autostart is off by default |
| Public CI from `vX.Y.Z` tag | `.github/workflows/release.yml` builds the Windows `x64` zip (plus extension zip) on `main` pushes and `vX.Y.Z` tags, attaching SHA-256 checksums via GitHub Actions |

## Optional Deep Integration (`hyperdownload`-compatible mode)

In addition to running as a standalone community add-on listed in `addons.json`, `slipstream.exe` also exposes `hyperdownload`-compatible daemon primitives so `rustyfiles` can optionally talk to it over the same local RPC contract:

- `slipstream.exe serve --data <dir> --downloads <dir>` starts the headless `aria2c` supervisor, writes `<dir>\rpc.json` (`{ "port": <u16>, "token": "<secret>" }`), and serves JSON-RPC 2.0 on `127.0.0.1:<port>/jsonrpc`.
- `dm-aria2::rpc::decorate_hd_status` attaches `hdKind`, `hdSegments`, `hdMap`, and `hdEta` fields matching `crates/rf-app/src/downloads_view.rs`.
- `dm-storage::rf_history` reads/writes `hyperdownload-history.json` (`Entry { name, path, size, source, torrent, finished_ms }`, atomic rename, newest-first, capped at 500 entries).

## Testing Slipstream Inside a Test Copy of `rustyfiles`

1. Tag a release (e.g. `v0.1.0`) so GitHub Actions builds `slipstream-0.1.0-x64.zip`, and add `assets/slipstream-256.png`.
2. Copy the real SHA-256 digests and byte sizes from `dist/checksums-*.txt` into `rustyfiles/addons.entry.json` (or a local test manifest `{ "addons": [ ... ] }`).
3. Validate against `rustyfiles`'s own tests and run an isolated `rustyfiles` instance (never touching your real settings):

```powershell
# From the rustyfiles repository root:
cargo test -p rf-app --lib addons_page

$env:RUSTYFILES_ADDONS_MANIFEST = "C:\path\to\test-addons.json"
$env:RUSTYFILES_CONFIG_DIR = "C:\temp\rf-slipstream-test"
$env:RUSTYFILES_MULTI_INSTANCE = "1"
cargo run -p rf-app --bin rustyfiles
```

4. In `rustyfiles`, open **Settings › Add-ons**, install **Slipstream**, click **Open**, switch themes/materials/accent/language in **Settings › Appearance** to verify live `look.json` updates, then test **Remove** to confirm `--uninstall` cleans up cleanly.
5. Note on `addons.json` PR: append the verified entry to the end of `addons.json` (changing nothing else) with title `"Slipstream joins the add-on list"`.
