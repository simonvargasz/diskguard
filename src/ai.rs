use serde_json::json;

pub fn render_ai_spec_json() -> String {
    let spec = json!({
        "name": "diskguard",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Cross-platform (Windows & Linux) SSD margin monitor, deduplicated program/cache inventory, and explicit user-directed deletion tool.",
        "neutrality_policy": "DiskGuard reports factual sizes, paths, entry kinds, and write statistics only. It never recommends deleting items; the user or an external AI agent evaluates targets against user-defined criteria and passes explicit IDs.",
        "safety_guarantees": {
            "dry_run_by_default": true,
            "requires_explicit_apply_flag": "--apply",
            "requires_explicit_target_ids": true,
            "protected_os_paths_hard_blocked": true,
            "audit_log": "config_dir/diskguard/audit.jsonl"
        },
        "exit_codes": {
            "0": "Within margin / success",
            "1": "Error or blocked operation",
            "2": "Disk free space is below configured SSD margin"
        },
        "cli_commands": [
            {
                "command": "diskguard status --json",
                "purpose": "Inspect disk capacity, SSD model, free space, margin target, deficit, and health."
            },
            {
                "command": "diskguard scan --min-mb 1024 --json",
                "purpose": "Deduplicated parallel disk scan listing all entries >= threshold."
            },
            {
                "command": "diskguard apps [--sort size|installed|modified|name] [--recent-days N] --json",
                "purpose": "List installed programs, games, containers, and unmanifested Steam directories with install/update dates and sizes."
            },
            {
                "command": "diskguard installed [--recent-days N] [--query TEXT] [--limit 100] --json",
                "purpose": "Fast OS software registry / dpkg / pacman / Flatpak / Steam inventory with installation dates, versions, and publishers."
            },
            {
                "command": "diskguard caches [--kind cache|temp|trash|residual|virtual-disk|protected|all] --json",
                "purpose": "List caches, temp directories, trash, residuals, and protected system entries with factual metadata and 24h/7d/30d write statistics."
            },
            {
                "command": "diskguard margin [--target 15%] --json",
                "purpose": "Report margin deficit and neutral size totals grouped by entry kind (read-only)."
            },
            {
                "command": "diskguard activity [--path <DIR>] [--linked-only] [--writing-only] [--reading-only] [--active-only] [--samples 1..5] --json",
                "purpose": "Sample live per-process disk read/write rates and processes/services holding folder handles."
            },
            {
                "command": "diskguard writes [--path <DIR>] [--hours 24] [--min-kb 0] [--limit 40] [--sort recent|size] --json",
                "purpose": "Scan recently written or modified files and aggregate top active folders within a time window."
            },
            {
                "command": "diskguard history [--path <DIR>] [--daily-30d] [--limit 60] --json",
                "purpose": "Inspect persisted scan checkpoints from history.jsonl (with used/free byte deltas), 30-day daily writes, and audit log tail."
            },
            {
                "command": "diskguard diagnostics [--disk <MOUNT>] [--usb-only] --json",
                "purpose": "Inspect physical SSD/HDD and USB/removable disks, partitions, 4K alignment, cluster size, TRIM support, and SMART health."
            },
            {
                "command": "diskguard delete --id <id>... [--mode trash|permanent] [--dry-run | --apply] --json",
                "purpose": "Simulate deletion by default (--dry-run); pass --apply only with explicit user approval."
            },
            {
                "command": "diskguard config show | set-margin <VAL> | set-lang <en|es> | set-theme <THEME> | ignore <PATH> --json",
                "purpose": "Read or update persistent configuration."
            },
            {
                "command": "diskguard guard --json",
                "purpose": "Read-only margin check for cron / Task Scheduler monitoring."
            },
            {
                "command": "diskguard mcp",
                "purpose": "Start JSON-RPC 2.0 MCP server over stdio exposing all 12 tools."
            }
        ],
        "mcp_tools": [
            "disk_status",
            "scan_disk",
            "list_apps",
            "installed_software",
            "list_caches",
            "margin_summary",
            "disk_activity",
            "recent_writes",
            "disk_history",
            "disk_diagnostics",
            "full_analysis",
            "delete_items"
        ],
        "mcp_tool_purposes": {
            "disk_status": "Disk capacity, SSD model, free space, margin target, deficit, and health.",
            "scan_disk": "Deduplicated parallel disk scan returning entries >= threshold and exact bucket total.",
            "list_apps": "Installed programs/games/containers by disk size with install date, modified date, version, and publisher.",
            "installed_software": "Fast OS software registry / package log (Windows Registry + Steam + Epic; Linux dpkg/pacman + Flatpak) with install timestamps.",
            "list_caches": "Caches, temp dirs, trash, residuals, VHDX, and protected paths with 24h/7d/30d write_stats.",
            "margin_summary": "Factual margin deficit and totals by entry kind.",
            "disk_activity": "Real-time disk reads & writes per process + open handles / linked folders (supports multi-sample bursts).",
            "recent_writes": "Recently written/modified files and top active folders within configurable hours.",
            "disk_history": "Persisted scan checkpoints (history.jsonl deltas), 30-day daily write distribution, and audit log tail.",
            "disk_diagnostics": "Physical SSD/HDD & USB partitions, bus type, 4K alignment, TRIM, and SMART status.",
            "full_analysis": "One-shot comprehensive read-only bundle across status, diagnostics, real-time R/W, recent installs, recent writes, history, and caches.",
            "delete_items": "Dry-run default (apply=false) or explicit-ID deletion with OS path protection."
        }
    });
    serde_json::to_string_pretty(&spec).unwrap_or_else(|_| "{}".to_string())
}

pub fn render_skill_md() -> String {
    r#"---
name: diskguard
description: Cross-platform Windows & Linux SSD margin monitor, real-time I/O & recent-write forensic analyzer, and storage inventory CLI/MCP for user-guided disk maintenance.
---

# DiskGuard Agent Skill (`v0.2.0`)

`diskguard` provides deterministic `--json` storage telemetry and 12 MCP tools over `stdio`.
DiskGuard is strictly neutral: it reports sizes, install dates, file writes, real-time reads/writes, paths, and hardware diagnostics without recommending deletions. The agent and user evaluate targets before passing explicit IDs.

## Complete AI Analysis Workflows (MCP & CLI)

1. **One-Shot Comprehensive Analysis (fastest starting point):**
   - MCP: `full_analysis(recent_days=30, write_window_hours=24)` (pass `include_scan=true` only when full bucket breakdown is needed).
   - Combines disk status/margin, hardware diagnostics, live per-process disk read/write rates, recently installed programs, recently written files/folders, persisted history deltas (`history.jsonl`), and cache summaries in one call.

2. **What was installed and when:**
   - MCP: `installed_software(recent_days=30, limit=100)` for fast OS registry (`HKLM`/`HKCU` Uninstall) / Steam `.acf` / Epic manifests (Windows) or `dpkg`/`pacman` logs + Flatpak + `/opt` (Linux) with install timestamps, versions, and publishers.
   - MCP: `list_apps(sort_by="installed_at", recent_days=30)` or CLI `diskguard installed --recent-days 30 --json` and `diskguard apps --sort installed --json` to correlate install dates with measured folder sizes.

3. **What has been written recently & 30-day history:**
   - MCP: `recent_writes(window_hours=24, limit=40)` (or scope to `path="..."`) or CLI `diskguard writes --hours 24 --json` to see top active folders and recently written files.
   - MCP: `disk_history(include_daily_30d=true)` or CLI `diskguard history --daily-30d --json` for persisted scan growth deltas (`history.jsonl`), 30-day daily write buckets, and recent `audit.jsonl` entries.
   - MCP: `list_caches()` includes `write_stats` (`bytes_last_24h`, `files_last_24h`, `7d`, `30d`).

4. **Real-time disk reads, writes & folder locks:**
   - MCP: `disk_activity(samples=2, sample_ms=400, reading_only=false, writing_only=false)` or CLI `diskguard activity --samples 2 --json`.
   - Pass `path="<DIR>"` to detect processes/services holding open handles or linked working directories/executables on a specific folder.

5. **Margin, full scan & hardware diagnostics (read-only):**
   - MCP: `disk_status()`, `margin_summary()`, `scan_disk(min_mb=1024)`, `disk_diagnostics(usb_only=false)`.
   - CLI: `diskguard status --json`, `diskguard margin --json`, `diskguard scan --json`, `diskguard diagnostics --json`.
   - Exit codes (`status`/`margin`/`guard`): `0` within margin, `2` below margin target (`deficit_bytes > 0`).

6. **Safe cleanup preview & execution (explicit confirmation required):**
   - Preview first (`apply=false` / `--dry-run` is always the default):
     `delete_items(ids=["<ENTRY_ID>"], mode="trash", apply=false)` or `diskguard delete --id <ENTRY_ID> --dry-run --json`.
   - Apply only after explicit user confirmation (`protected` and `manual_only` entries are hard-blocked):
     `delete_items(ids=["<ENTRY_ID>"], mode="trash", apply=true)` or `diskguard delete --id <ENTRY_ID> --mode trash --apply --json`.

## MCP Server Integration (`stdio` via `diskguard mcp`)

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
"#
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_spec_json_is_valid_and_complete() {
        let raw = render_ai_spec_json();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(val["name"], "diskguard");
        assert_eq!(val["version"], "0.2.0");
        assert_eq!(val["safety_guarantees"]["dry_run_by_default"], true);
        assert_eq!(val["safety_guarantees"]["requires_explicit_target_ids"], true);
        assert!(val["cli_commands"].as_array().unwrap().len() >= 13);
        assert_eq!(val["mcp_tools"].as_array().unwrap().len(), 12);
    }

    #[test]
    fn skill_md_has_yaml_frontmatter() {
        let md = render_skill_md();
        assert!(md.starts_with("---\nname: diskguard\n"));
        assert!(md.contains("diskguard status --json"));
        assert!(md.contains("diskguard mcp"));
    }
}
