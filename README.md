<div align="center">

<img src="assets/hero-banner.svg" alt="DiskGuard v0.2.0 Banner" width="100%" />

<br/><br/>

[![Version](https://img.shields.io/badge/version-v0.2.0-38BDF8?style=for-the-badge)](CHANGELOG.md)
[![Rust](https://img.shields.io/badge/Rust-100%25%20Native-EA580C?style=for-the-badge&logo=rust&logoColor=white)](Cargo.toml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-2563EB?style=for-the-badge)](#architecture)
[![Zero DotNet](https://img.shields.io/badge/.NET-0%25%20No%20PowerShell-059669?style=for-the-badge)](#architecture)
[![MCP Server](https://img.shields.io/badge/MCP-12%20Neutral%20Tools-D97706?style=for-the-badge)](#ai-agent-integration--12-tool-mcp-server)
[![CI](https://img.shields.io/github/actions/workflow/status/simonvargasz/diskguard/ci.yml?branch=main&style=for-the-badge&label=CI)](https://github.com/simonvargasz/diskguard/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/License-All%20Rights%20Reserved-E11D48?style=for-the-badge)](LICENSE)

<h3>
Cross-platform SSD margin guardian, deduplicated storage analyzer, real-time disk I/O &amp; folder task viewer,<br/>
hardware diagnostics suite, interactive Braille timeline, mouse-first TUI, and 12-tool AI MCP server.
</h3>

[Promo](#-diskguard-promo) ·
[Installation](#-installation--portable-release) ·
[Highlights](#-highlights) ·
[7 TUI Tabs](#-7-interactive-tui-tabs) ·
[Themes](#-adaptive-rgb-gradient-themes) ·
[Architecture](#-architecture) ·
[MCP (12 Tools)](#-ai-agent-integration--12-tool-mcp-server) ·
[CLI Reference](#-cli-reference) ·
[License](#-license--proprietary-notice)

</div>

---

> [!CAUTION]
> **PROPRIETARY SOFTWARE — ALL RIGHTS RESERVED.**
> Unauthorized copying, modification, redistribution, independent reuse, or AI/ML training of this code, architecture, or concept is strictly prohibited. Execution of unmodified official release binaries is permitted solely for personal use, and GitHub **forks & Pull Requests** are allowed exclusively to propose upstream improvements for owner review; see [`LICENSE`](LICENSE).

---

<div align="center">

### ◈ DiskGuard Promo

[![DiskGuard Promo — Watch on YouTube](assets/diskguard-promo-cover.png)](https://www.youtube.com/watch?v=LweQURiZ9bg)

<br/>

[![Watch on YouTube](https://img.shields.io/badge/YouTube-Watch%20Full%20HD%20Promo%20with%20Audio-FF0000?style=for-the-badge&logo=youtube&logoColor=white)](https://www.youtube.com/watch?v=LweQURiZ9bg)
&nbsp;
[![Download MP4](https://img.shields.io/badge/Release%20v0.2.0-DiskGuard--Promo.mp4-38BDF8?style=for-the-badge&logo=github&logoColor=white)](https://github.com/simonvargasz/diskguard/releases/download/v0.2.0/DiskGuard-Promo.mp4)

<sub>Click the cover above to watch the <b>Full HD 1080p Promo with audio (59.5s)</b> on <a href="https://www.youtube.com/watch?v=LweQURiZ9bg"><b>YouTube</b></a> or download <a href="https://github.com/simonvargasz/diskguard/releases/download/v0.2.0/DiskGuard-Promo.mp4"><code>DiskGuard-Promo.mp4</code></a></sub>

</div>

---

<details>
<summary>◈ View Authentic Terminal Splash ASCII Logo (DOS Rebel — rendered with theme gradient)</summary>

```text
 ██████████    ███          █████        █████████                                     █████
░░███░░░░███  ░░░          ░░███        ███░░░░░███                                   ░░███ 
 ░███   ░░███ ████   █████  ░███ █████ ███     ░░░  █████ ████  ██████   ████████   ███████ 
 ░███    ░███░░███  ███░░   ░███░░███ ░███         ░░███ ░███  ░░░░░███ ░░███░░███ ███░░███ 
 ░███    ░███ ░███ ░░█████  ░██████░  ░███    █████ ░███ ░███   ███████  ░███ ░░░ ░███ ░███ 
 ░███    ███  ░███  ░░░░███ ░███░░███ ░░███  ░░███  ░███ ░███  ███░░███  ░███     ░███ ░███ 
 ██████████   █████ ██████  ████ █████ ░░█████████  ░░████████░░████████ █████    ░░████████
░░░░░░░░░░   ░░░░░ ░░░░░░  ░░░░ ░░░░░   ░░░░░░░░░    ░░░░░░░░  ░░░░░░░░ ░░░░░      ░░░░░░░░ 
```

</details>

---

## ◈ Installation & Portable Release

No Git clone or Rust toolchain needed — install the latest official release with a single command (SHA-256 verified) or download the standalone portable archive.

### One-Command Install

**Windows (PowerShell — no Admin required):**
```powershell
irm https://raw.githubusercontent.com/simonvargasz/diskguard/main/scripts/install.ps1 | iex
```
*Installs `diskguard.exe` into `%LOCALAPPDATA%\Programs\DiskGuard` and adds it to your User `PATH`.*

**Linux / WSL (x86_64):**
```bash
curl -fsSL https://raw.githubusercontent.com/simonvargasz/diskguard/main/scripts/install.sh | bash
```
*Installs `diskguard` into `~/.local/bin`.*

### Portable Release (Zero Installation — Unzip & Run)

Download directly from [**GitHub Releases (`v0.2.0`)**](https://github.com/simonvargasz/diskguard/releases/latest):

| Platform | Portable Archive | Contents |
|---|---|---|
| **Windows (`x86_64`)** | [`diskguard-v0.2.0-windows-x86_64-portable.zip`](https://github.com/simonvargasz/diskguard/releases/latest/download/diskguard-v0.2.0-windows-x86_64-portable.zip) | Single static `diskguard.exe`, `README.md`, `LICENSE`, `CHANGELOG.md` |
| **Linux (`x86_64`)** | [`diskguard-v0.2.0-linux-x86_64-portable.tar.gz`](https://github.com/simonvargasz/diskguard/releases/latest/download/diskguard-v0.2.0-linux-x86_64-portable.tar.gz) | Standalone `diskguard` binary, `README.md`, `LICENSE`, `CHANGELOG.md` |
| **Checksums** | [`SHA256SUMS.txt`](https://github.com/simonvargasz/diskguard/releases/latest/download/SHA256SUMS.txt) | SHA-256 verification digests for all portable packages |

```powershell
# Launch interactive TUI
diskguard

# Optional language / disk / theme overrides
diskguard --lang es --theme crimson-dark
```

## ◈ Highlights

- **Pure Native Rust (`0% .NET`, Zero PowerShell):** Direct OS introspection via Win32 (`DeviceIoControl`, `rstrtmgr.dll`, `SHQueryRecycleBinW`, `winreg`) on Windows and `/proc`, `/sys/block`, `/var/log/dpkg.log*`, `/var/log/pacman.log` on Linux.
- **Deduplicated Parallel Disk Scanner:** `rayon`-powered directory walker with `DirEntry::metadata()`, same-device boundaries, and symlink/reparse guards so storage totals match reality without double-counting.
- **SSD Free Margin Guardian:** Configurable free-space targets (`15%`, `120GB`), live deficit tracking, and optional Task Scheduler / `systemd --user` read-only margin checks (`diskguard guard`).
- **Live Disk I/O & Folder Task Viewer:** Real-time per-process read/write telemetry paired with open file handles, executables, and working directories linked to specific folders (`rstrtmgr.dll` on Windows, `/proc/<pid>/fd` & `maps` on Linux).
- **Hardware & USB Diagnostics:** Physical SSD/HDD and removable USB inspection covering bus type (`NVMe`, `SATA`, `USB`, `SD`, `Virtual`), GPT/MBR partition style, 4K alignment, cluster size, TRIM capability, SMART health, and an optional user-triggered Quick R/W test.
- **Strictly Neutral AI & CLI Telemetry:** Reports factual sizes, installation timestamps, 24h/7d/30d file writes, live read/write rates, and diagnostics — **never recommends what to delete**.
- **Bilingual Live EN / ES:** Switchable live in the TUI (`l`), via `--lang en|es`, or persisted in `config.toml`.

---

## ◈ 7 Interactive TUI Tabs

DiskGuard adapts cleanly across **4 layout breakpoints** (`Wide >=130x30`, `Medium 92..129`, `Half 66..91`, `Compact <66`) with live `Event::Resize` recalculation, mouse hitboxes, scroll wheel, and `60ms` eased gradient animations (`reduce_motion` supported).

| # | Tab | Capabilities |
|---|---|---|
| `1` | **`1. Overview`** | Compact ASCII header, proportional SSD capacity gauge with `│` margin target marker, category distribution bar, and live top consumers |
| `2` | **`2. Programs`** | Discovered Windows/Steam/Epic/WSL/Flatpak/Snap/Docker apps with real on-disk footprint, publisher, version, and install/update timestamps in `Details` |
| `3` | **`3. Caches`** | Checkable caches, temp dirs, Recycle Bin/Trash, unmanifested Steam residuals, WSL `ext4.vhdx`, and protected paths with live space-saving preview |
| `4` | **`4. Explorer`** | Deduplicated storage buckets (`Program Files`, `AppData`, `Steam`, `Home`, `/opt`, Docker) sorted & filterable by size |
| `5` | **`5. Activity`** | Real-time disk write/read telemetry, 60s gradient sparkline (`▁▂▃▄▅▆▇█`), process table, folder lock handles, and `Pause/Live` toggle (`Space`) |
| `6` | **`6. Diagnostics`** | Physical disk & USB tree (`NVMe/SATA/USB`), 4K alignment, TRIM, SMART badges, `[ ↻ Refresh ]`, and manual `[ ▸ Quick R/W Test ]` |
| `7` | **`7. History`** | Full-width interactive high-resolution Braille chart (`Total Disk` `vs Disk` + per-folder R/W ring buffers, persisted `history.jsonl`, 30-day daily write timeline) |

<details>
<summary>◈ Keyboard &amp; Mouse Controls Reference</summary>

| Input | Action |
|---|---|
| `1` – `7` / `Tab` / `Click Tab` | Switch directly between tabs `1. Overview` through `7. History` |
| `↑` `↓` / `j` `k` / `Wheel` / `Click` | Navigate rows or scroll tables cleanly across breakpoints |
| `Space` (on `3. Caches`) | Toggle item selection to preview projected free disk space |
| `Click` / `Drag` / `←` `→` / `Home` `End` (on `7. History`) | Scrub the interactive Braille crosshair across live or 30-day history samples (`Esc` unpins) |
| `s` / `v` / `z` `+` `-` / `g` (on `7. History`) | Cycle series (`R+W` / `Write` / `Read`), toggle `vs Disk`, zoom (`30s`/`60s`/`120s`/`All`), or toggle `30d Daily` |
| `/` | Live search/filter across the active list (`Esc` or empty clears) |
| `t` / `l` | Cycle the 3 RGB gradient themes (`NightCold` / `WarmCream` / `CrimsonDark`) / toggle `EN` ↔ `ES` |
| `m` / `r` / `p` / `b` | Margin Settings modal / Rescan disk / Jump to Activity tasks / Diagnostics tab |
| `o` / `c` | Open selected folder in file manager / Open `ConfirmClean` modal (`Cancel` focused by default) |

</details>

---

## ◈ Adaptive RGB Gradient Themes

<img src="assets/themes-preview.svg" alt="DiskGuard Themes: NightCold, WarmCream, CrimsonDark" width="100%" />

Switch themes live inside the UI with **`[ Theme ]`** (`t`), at startup via `--theme night-cold | warm-cream | crimson-dark`, or permanently with `diskguard config set-theme <THEME>`.

---

## ◈ Architecture

```mermaid
flowchart LR
    subgraph OS["Native OS Introspection (0% .NET / Zero PowerShell)"]
        WIN["Windows: Win32 DeviceIoControl · HKLM/HKCU Registry · rstrtmgr.dll · Steam ACF · Epic JSON"]
        LIN["Linux: /proc/diskstats · /proc/pid/fd · /sys/block · dpkg/pacman logs · Flatpak · Steam ACF"]
    end

    subgraph CORE["DiskGuard Core Engine (100% Rust)"]
        SCAN["Parallel Scanner (rayon, dedup, symlink-safe)"]
        HIST["History & Forensics (240s R/W rings · history.jsonl · recent_writes)"]
        DIAG["Physical & Partition Diagnostics (4K · TRIM · SMART · Quick Bench)"]
        SAFE["Safety & Audit (Dry-Run default · OS Hard-Block · audit.jsonl)"]
    end

    subgraph SURFACE["Interfaces"]
        TUI["7-Tab Responsive Mouse TUI (ratatui + crossterm)"]
        CLI["Deterministic JSON CLI (15 subcommands)"]
        MCP["JSON-RPC 2.0 MCP Server (stdio · 12 tools)"]
    end

    WIN --> SCAN & HIST & DIAG
    LIN --> SCAN & HIST & DIAG
    SCAN & HIST & DIAG --> SAFE
    SAFE --> TUI & CLI & MCP
```

---

## ◈ AI Agent Integration — 12-Tool MCP Server

Run DiskGuard as a `stdio` JSON-RPC 2.0 MCP server via `diskguard mcp` (compatible with Antigravity, Claude Code, and any MCP client):

```json
{
  "mcpServers": {
    "diskguard": {
      "command": "diskguard",
      "args": ["mcp"]
    }
  }
}
```

| MCP Tool | Category | Description |
|---|---|---|
| `full_analysis` | **One-Shot Bundle** | Combines status/margin, hardware diagnostics, live per-process R/W, recent installs, recent writes, `history.jsonl` deltas, and cache summaries |
| `installed_software` | **Install Forensics** | Fast OS software registry (`HKLM`/`HKCU`, Steam `.acf`, Epic `.item`, `dpkg`/`pacman`, Flatpak, `/opt`) with install dates, versions, and publishers |
| `list_apps` | **Measured Apps** | Installed apps, games, and WSL containers by real on-disk bytes (`sort_by`: `size`, `installed_at`, `modified_at`, `name`; `recent_days`, `limit`) |
| `recent_writes` | **Write Forensics** | Recently modified/written files and top active folders within configurable hours (`1..720h`, time- and count-bounded) |
| `disk_history` | **Time-Series & Audit** | Persisted scan checkpoints from `history.jsonl` (used/free deltas), 30-day daily write distribution, and `audit.jsonl` tail |
| `disk_activity` | **Real-Time I/O** | Live per-process disk read/write rates + open folder handles/services (`reading_only`, `writing_only`, `active_only`, multi-sample `samples`) |
| `disk_diagnostics` | **Hardware Health** | Physical SSD/HDD and USB/removable drives, bus types, partitions, 4K alignment, cluster size, TRIM, and SMART status |
| `disk_status` | **Margin Health** | Disk capacity, SSD model, free space, margin target, deficit, and health badge |
| `scan_disk` | **Storage Tree** | Deduplicated parallel bucket scan returning entries above threshold (`min_mb`) and exact totals |
| `list_caches` | **Targets & Stats** | Caches, temp dirs, Trash, residuals, VHDX, and protected OS entries with `24h` / `7d` / `30d` write stats |
| `margin_summary` | **Margin Breakdown** | Factual margin deficit and byte totals grouped by `EntryKind` without recommendations |
| `delete_items` | **Safe Cleanup** | Dry-run preview by default (`apply: false`); deletes explicit entry IDs only when `apply: true` (`protected` entries hard-blocked) |

Export the agent skill or machine schema anytime:
```bash
diskguard ai-spec --format skill > SKILL.md
diskguard ai-spec --format json
```

---

## ◈ CLI Reference

```bash
# Margin & health status (exits with code 2 when below configured SSD margin)
diskguard status --json
diskguard margin --target 15% --json

# Installed software & timestamps vs measured folders
diskguard installed --recent-days 30 --json
diskguard apps --sort installed --recent-days 30 --json

# Real-time disk reads/writes, recent file writes & persisted history
diskguard activity --samples 2 --sample-ms 400 --json
diskguard writes --hours 24 --limit 40 --json
diskguard history --daily-30d --json

# Parallel storage scan, caches (with 24h/7d/30d stats) & hardware diagnostics
diskguard scan --min-mb 1024 --json
diskguard caches --kind all --json
diskguard diagnostics --usb-only --json

# Explicit cleanup by ID (dry-run by default; --apply required to modify files)
diskguard delete --id win_nvidia_dxcache --dry-run --json
diskguard delete --id win_nvidia_dxcache --mode trash --apply --json

# Configuration & scheduled read-only monitoring
diskguard config show
diskguard config set-margin 15%
diskguard config set-lang es
diskguard config set-theme warm-cream
diskguard guard --json
```

---

## ◈ Safety & Strict Neutrality

> [!IMPORTANT]
> - **`--dry-run` / `apply: false` by default:** No file or folder is modified without explicit confirmation and exact target IDs.
> - **Hard-blocked OS & critical paths:** Core locations (`C:\Windows`, `pagefile.sys`, `hiberfil.sys`, `ProgramData\NVIDIA\NGX`, `.vscode`, `Roaming\Code`, `/usr`, `/etc`, `/boot`, `~/.ssh`, plus user `ignored_paths`) are blocked at engine level across TUI, CLI, and MCP.
> - **Audit trail:** Executed deletions record structured JSON lines to `audit.jsonl`.
> - See [`SECURITY.md`](SECURITY.md) for reporting security issues.

---

## ◈ Changelog

- Release summary: [`CHANGELOG.md`](CHANGELOG.md) *(A public roadmap may be published separately in a future update.)*

---

## ◈ License & Proprietary Notice

**Copyright (c) 2026 Simon Vargas (`simonvargasz`). All Rights Reserved.**

This repository, its source code, architecture, and underlying design/concept are **proprietary and closed-source copyright**:
- You may **not** copy, clone for independent use, redistribute, sell, create standalone derivatives, or reuse any part of this repository, release binary, or idea without express written permission signed by the Copyright Holder.
- Scraping, indexing, or using any part of this repository for **AI or machine learning training** is strictly prohibited.
- **Official Binaries (Personal Use):** Unmodified official binaries downloaded from [GitHub Releases](https://github.com/simonvargasz/diskguard/releases) may be executed solely for personal, non-commercial use on your own devices.
- **Supervised Contributions (Forks & PRs):** Forking on GitHub and running local builds/tests is allowed **strictly** to prepare and submit Pull Requests back to `simonvargasz/diskguard` under the Copyright Holder's review, subject to the contribution terms in [`LICENSE`](LICENSE).

See the full binding license in [`LICENSE`](LICENSE). Licensing inquiries: `simon.vargas@usm.cl`.
