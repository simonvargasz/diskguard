use crate::activity::{collect_activity_burst, filter_and_sort_activity};
use crate::cleaner::{execute_clean, DeleteMode};
use crate::config::{audit_log_path, load_config, parse_margin};
use crate::diagnostics::collect_diagnostics;
use crate::history::{
    build_folder_daily_timeline, build_total_daily_timeline, checkpoint_deltas,
    default_recent_write_roots, load_persisted_history, load_recent_audit_entries,
    scan_recent_writes,
};
use crate::margin::build_margin_summary;
use crate::models::{bytes_to_gb, CacheEntry, EntryKind, BYTES_PER_MB};
use crate::platform::{
    current_platform, filter_and_sort_apps, filter_installed_software, select_disk,
};
use crate::scanner::{device_id, scan_buckets_dedup};
use anyhow::Result;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
struct JsonRpcReq {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResp {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

pub fn serve_mcp_stdio() -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let reader = BufReader::new(stdin.lock());
    let writer = stdout.lock();
    run_mcp_loop(reader, writer)
}

pub fn run_mcp_loop<R: BufRead, W: Write>(reader: R, mut writer: W) -> Result<()> {
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: JsonRpcReq = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = JsonRpcResp {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32700,
                        message: format!("Parse error: {}", e),
                    }),
                };
                writeln!(writer, "{}", serde_json::to_string(&err_resp)?)?;
                writer.flush()?;
                continue;
            }
        };

        let Some(req_id) = req.id.clone() else {
            continue;
        };

        let resp = handle_request(req_id, &req.method, &req.params);
        writeln!(writer, "{}", serde_json::to_string(&resp)?)?;
        writer.flush()?;
    }
    Ok(())
}

fn handle_request(id: Value, method: &str, params: &Value) -> JsonRpcResp {
    match method {
        "initialize" => {
            let requested_version = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2024-11-05");
            let protocol_version = match requested_version {
                "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" => requested_version,
                _ => "2024-11-05",
            };
            JsonRpcResp {
                jsonrpc: "2.0",
                id,
                result: Some(json!({
                    "protocolVersion": protocol_version,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "diskguard",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                })),
                error: None,
            }
        }
        "ping" => JsonRpcResp {
            jsonrpc: "2.0",
            id,
            result: Some(json!({})),
            error: None,
        },
        "resources/list" => JsonRpcResp {
            jsonrpc: "2.0",
            id,
            result: Some(json!({ "resources": [] })),
            error: None,
        },
        "resources/templates/list" => JsonRpcResp {
            jsonrpc: "2.0",
            id,
            result: Some(json!({ "resourceTemplates": [] })),
            error: None,
        },
        "prompts/list" => JsonRpcResp {
            jsonrpc: "2.0",
            id,
            result: Some(json!({ "prompts": [] })),
            error: None,
        },
        "tools/list" => JsonRpcResp {
            jsonrpc: "2.0",
            id,
            result: Some(json!({ "tools": tool_definitions() })),
            error: None,
        },
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(name, &args) {
                Ok(payload) => {
                    let txt = serde_json::to_string_pretty(&payload).unwrap_or_default();
                    JsonRpcResp {
                        jsonrpc: "2.0",
                        id,
                        result: Some(json!({
                            "content": [{ "type": "text", "text": txt }],
                            "isError": false
                        })),
                        error: None,
                    }
                }
                Err(msg) => JsonRpcResp {
                    jsonrpc: "2.0",
                    id,
                    result: Some(json!({
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    })),
                    error: None,
                },
            }
        }
        _ => JsonRpcResp {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code: -32601,
                message: format!("Method not found: {}", method),
            }),
        },
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "disk_status",
            "description": "Returns disk capacity, SSD model, free space, margin target, deficit, and status.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string", "description": "Optional mount point or drive letter (e.g. C:, /)." }
                }
            }
        },
        {
            "name": "scan_disk",
            "description": "Deduplicated parallel disk scan returning entries >= threshold and exact bucket total.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "min_mb": { "type": "integer", "default": 1024 }
                }
            }
        },
        {
            "name": "list_apps",
            "description": "Lists installed programs, games, containers, and unmanifested Steam directories with disk size, version, publisher, install date, and last modification timestamp.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "sort_by": {
                        "type": "string",
                        "enum": ["size", "installed_at", "modified_at", "name"],
                        "default": "size"
                    },
                    "recent_days": { "type": "integer", "description": "Optional filter returning only entries installed or modified within the last N days." },
                    "limit": { "type": "integer", "description": "Optional max entries to return." }
                }
            }
        },
        {
            "name": "installed_software",
            "description": "Fast OS software registry & package log inventory (Windows Uninstall Registry + Steam .acf + Epic; Linux dpkg/pacman logs + Flatpak + /opt) with installation timestamps, versions, and publishers.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "recent_days": { "type": "integer", "description": "Optional filter: installed within last N days." },
                    "query": { "type": "string", "description": "Optional case-insensitive filter on name, publisher, or source." },
                    "limit": { "type": "integer", "default": 100 }
                }
            }
        },
        {
            "name": "list_caches",
            "description": "Lists caches, temp directories, trash, residuals, virtual disks, and protected system paths with factual metadata and 24h/7d/30d write statistics.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "kind": {
                        "type": "string",
                        "enum": ["cache", "temp", "trash", "residual", "virtual_disk", "protected", "all"],
                        "default": "all"
                    }
                }
            }
        },
        {
            "name": "margin_summary",
            "description": "Returns factual margin deficit and size totals grouped by entry kind without deletion recommendations.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "target": { "type": "string", "description": "Optional target e.g. '15%' or '120GB'." }
                }
            }
        },
        {
            "name": "disk_activity",
            "description": "Real-time per-process disk read and write monitor with open-handle/service matching against folders (supports multi-sample bursts and read/write filters, read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "path": { "type": "string", "description": "Optional folder or file path to inspect for open handles and linked processes." },
                    "linked_only": { "type": "boolean", "default": false },
                    "writing_only": { "type": "boolean", "default": false },
                    "reading_only": { "type": "boolean", "default": false },
                    "active_only": { "type": "boolean", "default": false },
                    "sample_ms": { "type": "integer", "default": 400 },
                    "samples": { "type": "integer", "default": 1, "description": "Number of consecutive intervals (1..5) to build a short real-time time-series." },
                    "sort_by": { "type": "string", "enum": ["total", "write", "read", "session"], "default": "total" }
                }
            }
        },
        {
            "name": "recent_writes",
            "description": "Scans recently written/modified files and aggregates top active folders within a configurable time window (e.g. last 24h or 7d), read-only and time-bounded.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "path": { "type": "string", "description": "Optional specific directory to inspect; defaults to active user/app/cache roots." },
                    "window_hours": { "type": "integer", "default": 24, "description": "Lookback window in hours (1..720)." },
                    "min_kb": { "type": "integer", "default": 0, "description": "Minimum file size in KB to list in recent_files." },
                    "limit": { "type": "integer", "default": 40, "description": "Maximum files/folders returned (1..200)." },
                    "sort_by": { "type": "string", "enum": ["recent", "size"], "default": "recent" }
                }
            }
        },
        {
            "name": "disk_history",
            "description": "Returns persisted scan checkpoints from history.jsonl (with used/free byte deltas), 30-day daily write distribution per folder or total, and recent audit.jsonl events.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "path": { "type": "string", "description": "Optional folder path for 30-day daily write breakdown." },
                    "limit": { "type": "integer", "default": 60 },
                    "include_daily_30d": { "type": "boolean", "default": true },
                    "include_audit_log": { "type": "boolean", "default": true }
                }
            }
        },
        {
            "name": "disk_diagnostics",
            "description": "Inspects physical SSD/HDD and USB/removable disks, partitions, bus type (NVMe/SATA/USB/Virtual), 4K alignment, cluster size, TRIM support, and SMART health (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string", "description": "Optional mount point, device path, or model filter." },
                    "usb_only": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "full_analysis",
            "description": "One-shot read-only comprehensive analysis bundle combining disk status & margin, hardware diagnostics, real-time disk reads/writes, recent software installs, recent file writes, persisted history, and cache summaries.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "disk": { "type": "string" },
                    "path": { "type": "string", "description": "Optional folder path to focus live activity and recent writes." },
                    "recent_days": { "type": "integer", "default": 30 },
                    "write_window_hours": { "type": "integer", "default": 24 },
                    "sample_ms": { "type": "integer", "default": 300 },
                    "include_scan": { "type": "boolean", "default": false, "description": "Set true to also include full deduplicated scan_disk buckets (slower)." }
                }
            }
        },
        {
            "name": "delete_items",
            "description": "Simulates (apply=false default) or executes deletion of explicit entry IDs. Hard-blocks protected OS paths.",
            "inputSchema": {
                "type": "object",
                "required": ["ids"],
                "properties": {
                    "disk": { "type": "string" },
                    "ids": { "type": "array", "items": { "type": "string" }, "description": "Explicit entry IDs from list_caches." },
                    "mode": { "type": "string", "enum": ["trash", "permanent"], "default": "trash" },
                    "apply": { "type": "boolean", "default": false, "description": "Set true only after explicit user confirmation; false runs dry-run." }
                }
            }
        }
    ])
}

fn call_tool(name: &str, args: &Value) -> std::result::Result<Value, String> {
    let cfg = load_config().map_err(|e| format!("{:#}", e))?;
    let platform = current_platform();
    let disk_arg = args.get("disk").and_then(|v| v.as_str());

    match name {
        "disk_status" => {
            let disks = platform.list_disks(cfg.margin);
            let active = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            Ok(json!({ "disks": disks, "active_disk": active }))
        }
        "scan_disk" => {
            let min_mb = args
                .get("min_mb")
                .and_then(|v| v.as_u64())
                .unwrap_or(cfg.min_scan_mb);
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let buckets = platform.scan_buckets(&disk.mount);
            let root_dev = fs::symlink_metadata(&disk.mount)
                .ok()
                .and_then(|m| device_id(&m));
            let (total_bytes, items) = scan_buckets_dedup(
                &buckets,
                min_mb.saturating_mul(BYTES_PER_MB),
                root_dev,
                None,
                &|b, n, p, f| platform.classify_scan_item(b, n, p, f),
            );
            let above_bytes: u64 = items.iter().map(|i| i.bytes).sum();
            Ok(json!({
                "disk": disk,
                "min_scan_mb": min_mb,
                "item_count": items.len(),
                "above_threshold_gb": (bytes_to_gb(above_bytes) * 100.0).round() / 100.0,
                "total_scanned_gb": (bytes_to_gb(total_bytes) * 100.0).round() / 100.0,
                "items": items,
            }))
        }
        "list_apps" => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let mut apps = platform.discover_apps(&disk.mount);
            let sort_by = args.get("sort_by").and_then(|v| v.as_str()).unwrap_or("size");
            let recent_days = args.get("recent_days").and_then(|v| v.as_u64());
            let limit = args.get("limit").and_then(|v| v.as_u64()).map(|n| n as usize);
            filter_and_sort_apps(&mut apps, sort_by, recent_days, limit);
            let total: u64 = apps.iter().map(|a| a.bytes).sum();
            Ok(json!({
                "disk": disk,
                "sort_by": sort_by,
                "recent_days": recent_days,
                "count": apps.len(),
                "total_bytes": total,
                "total_gb": (bytes_to_gb(total) * 100.0).round() / 100.0,
                "apps": apps,
            }))
        }
        "installed_software" => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let all = platform.discover_installed_software(&disk.mount);
            let total_detected = all.len();
            let recent_days = args.get("recent_days").and_then(|v| v.as_u64());
            let query = args.get("query").and_then(|v| v.as_str());
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(100) as usize;
            let filtered = filter_installed_software(all, recent_days, query, limit);
            Ok(json!({
                "disk": disk,
                "total_detected": total_detected,
                "returned_count": filtered.len(),
                "recent_days": recent_days,
                "query": query,
                "software": filtered,
            }))
        }
        "list_caches" => {
            let kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("all");
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let mut caches = platform.discover_caches(&disk.mount);
            caches.sort_by(|a, b| b.bytes.cmp(&a.bytes));
            let filtered: Vec<CacheEntry> = caches
                .into_iter()
                .filter(|c| match kind {
                    "cache" => c.kind == EntryKind::Cache,
                    "temp" => c.kind == EntryKind::Temp,
                    "trash" => c.kind == EntryKind::Trash,
                    "residual" => c.kind == EntryKind::Residual,
                    "virtual_disk" => c.kind == EntryKind::VirtualDisk,
                    "protected" => c.kind == EntryKind::Protected,
                    _ => true,
                })
                .collect();
            let total: u64 = filtered.iter().map(|c| c.bytes).sum();
            Ok(json!({
                "disk": disk,
                "kind": kind,
                "count": filtered.len(),
                "total_gb": (bytes_to_gb(total) * 100.0).round() / 100.0,
                "caches": filtered,
            }))
        }
        "margin_summary" => {
            let target = match args.get("target").and_then(|v| v.as_str()) {
                Some(m) => parse_margin(m).map_err(|e| format!("{:#}", e))?,
                None => cfg.margin,
            };
            let disks = platform.list_disks(target);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let caches = platform.discover_caches(&disk.mount);
            let apps_total: u64 = platform
                .discover_apps(&disk.mount)
                .iter()
                .map(|a| a.bytes)
                .sum();
            let summary = build_margin_summary(&disk, &caches, apps_total);
            Ok(serde_json::to_value(summary).map_err(|e| e.to_string())?)
        }
        "disk_activity" => {
            let focus_path = args.get("path").and_then(|v| v.as_str()).map(PathBuf::from);
            let linked_only = args
                .get("linked_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let writing_only = args
                .get("writing_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reading_only = args
                .get("reading_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let active_only = args
                .get("active_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let sample_ms = args
                .get("sample_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(400);
            let samples = args
                .get("samples")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as usize;
            let sort_by = args
                .get("sort_by")
                .and_then(|v| v.as_str())
                .unwrap_or("total");

            let disks = platform.list_disks(cfg.margin);
            let watched: Vec<(String, PathBuf)> = match select_disk(&disks, disk_arg) {
                Ok(d) => platform.quick_watch_paths(&d.mount),
                Err(e) if focus_path.is_none() => return Err(format!("{:#}", e)),
                Err(_) => Vec::new(),
            };

            let mut snap = collect_activity_burst(&watched, focus_path.as_deref(), sample_ms, samples);
            filter_and_sort_activity(
                &mut snap,
                linked_only,
                writing_only,
                reading_only,
                active_only,
                sort_by,
            );
            Ok(serde_json::to_value(snap).map_err(|e| e.to_string())?)
        }
        "recent_writes" => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let window_hours = args
                .get("window_hours")
                .and_then(|v| v.as_u64())
                .unwrap_or(24);
            let min_bytes = args
                .get("min_kb")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .saturating_mul(1024);
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(40) as usize;
            let sort_by = args
                .get("sort_by")
                .and_then(|v| v.as_str())
                .unwrap_or("recent");
            let roots: Vec<(String, PathBuf)> = match args.get("path").and_then(|v| v.as_str()) {
                Some(p) => {
                    let pb = PathBuf::from(p);
                    let lbl = pb
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(p)
                        .to_string();
                    vec![(lbl, pb)]
                }
                None => default_recent_write_roots(&disk.mount),
            };
            let report = scan_recent_writes(&roots, window_hours, min_bytes, limit, sort_by, 60_000, 2_500);
            Ok(json!({
                "disk": disk,
                "report": report,
            }))
        }
        "disk_history" => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(60)
                .clamp(1, 300) as usize;
            let include_daily_30d = args
                .get("include_daily_30d")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let include_audit_log = args
                .get("include_audit_log")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);

            let checkpoints = load_persisted_history(&disk.mount, limit);
            let (delta_used_bytes, delta_free_bytes) = checkpoint_deltas(&checkpoints);
            let daily_timeline = if include_daily_30d {
                if let Some(p) = args.get("path").and_then(|v| v.as_str()) {
                    let pb = PathBuf::from(p);
                    let lbl = pb
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(p)
                        .to_string();
                    Some(build_folder_daily_timeline(p, &pb, &lbl, 40_000, 1_200))
                } else {
                    let watch = platform.quick_watch_paths(&disk.mount);
                    Some(build_total_daily_timeline(&watch, 40_000, 1_200))
                }
            } else {
                None
            };
            let audit_entries = if include_audit_log {
                load_recent_audit_entries(25)
            } else {
                Vec::new()
            };

            Ok(json!({
                "disk": disk,
                "checkpoint_count": checkpoints.len(),
                "delta_used_bytes": delta_used_bytes,
                "delta_free_bytes": delta_free_bytes,
                "checkpoints": checkpoints,
                "daily_30d": daily_timeline,
                "recent_audit_entries": audit_entries,
            }))
        }
        "disk_diagnostics" => {
            let usb_only = args
                .get("usb_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let snap = collect_diagnostics(disk_arg, usb_only);
            Ok(serde_json::to_value(snap).map_err(|e| e.to_string())?)
        }
        "full_analysis" => {
            let recent_days = args
                .get("recent_days")
                .and_then(|v| v.as_u64())
                .unwrap_or(30);
            let write_window_hours = args
                .get("write_window_hours")
                .and_then(|v| v.as_u64())
                .unwrap_or(24);
            let sample_ms = args
                .get("sample_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(300);
            let include_scan = args
                .get("include_scan")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let focus_path = args.get("path").and_then(|v| v.as_str()).map(PathBuf::from);

            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();

            let diagnostics = collect_diagnostics(disk_arg, false);
            let watch = platform.quick_watch_paths(&disk.mount);
            let mut live_activity =
                collect_activity_burst(&watch, focus_path.as_deref(), sample_ms, 1);
            filter_and_sort_activity(&mut live_activity, false, false, false, false, "total");
            live_activity.processes.truncate(30);

            let all_software = platform.discover_installed_software(&disk.mount);
            let total_software_count = all_software.len();
            let recent_installs =
                filter_installed_software(all_software, Some(recent_days), None, 30);

            let write_roots = match focus_path {
                Some(ref fp) => {
                    let lbl = fp
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(String::from)
                        .unwrap_or_else(|| fp.display().to_string());
                    vec![(lbl, fp.clone())]
                }
                None => default_recent_write_roots(&disk.mount),
            };
            let recent_writes =
                scan_recent_writes(&write_roots, write_window_hours, 0, 30, "recent", 40_000, 1_200);

            let checkpoints = load_persisted_history(&disk.mount, 30);
            let (delta_used_bytes, delta_free_bytes) = checkpoint_deltas(&checkpoints);
            let audit_entries = load_recent_audit_entries(10);

            let mut caches = platform.discover_caches(&disk.mount);
            caches.sort_by(|a, b| b.bytes.cmp(&a.bytes));
            let margin_sum = build_margin_summary(&disk, &caches, 0);
            caches.truncate(20);

            let optional_scan = if include_scan {
                let buckets = platform.scan_buckets(&disk.mount);
                let root_dev = fs::symlink_metadata(&disk.mount)
                    .ok()
                    .and_then(|m| device_id(&m));
                let (total_bytes, items) = scan_buckets_dedup(
                    &buckets,
                    cfg.min_scan_mb.saturating_mul(BYTES_PER_MB),
                    root_dev,
                    None,
                    &|b, n, p, f| platform.classify_scan_item(b, n, p, f),
                );
                let above_bytes: u64 = items.iter().map(|i| i.bytes).sum();
                json!({
                    "min_scan_mb": cfg.min_scan_mb,
                    "item_count": items.len(),
                    "above_threshold_gb": (bytes_to_gb(above_bytes) * 100.0).round() / 100.0,
                    "total_scanned_gb": (bytes_to_gb(total_bytes) * 100.0).round() / 100.0,
                    "items": items,
                })
            } else {
                Value::Null
            };

            Ok(json!({
                "generated_at": Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
                "host_os": std::env::consts::OS,
                "version": env!("CARGO_PKG_VERSION"),
                "disk_status": {
                    "disks": disks,
                    "active_disk": disk,
                    "margin_summary": margin_sum,
                },
                "diagnostics": diagnostics,
                "live_activity": live_activity,
                "recent_installs": {
                    "window_days": recent_days,
                    "total_software_count": total_software_count,
                    "items": recent_installs,
                },
                "recent_writes": recent_writes,
                "persisted_history": {
                    "checkpoint_count": checkpoints.len(),
                    "delta_used_bytes": delta_used_bytes,
                    "delta_free_bytes": delta_free_bytes,
                    "checkpoints": checkpoints,
                    "recent_audit_entries": audit_entries,
                },
                "caches_summary": {
                    "top_entries": caches,
                },
                "optional_scan": optional_scan,
            }))
        }
        "delete_items" => {
            let ids: Vec<String> = args
                .get("ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            if ids.is_empty() {
                return Err("Specify explicit entry IDs in 'ids' array.".into());
            }

            let apply = args.get("apply").and_then(|v| v.as_bool()).unwrap_or(false);
            let mode = match args.get("mode").and_then(|v| v.as_str()) {
                Some("permanent") => DeleteMode::Permanent,
                _ => DeleteMode::from(cfg.default_delete_mode),
            };

            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, disk_arg)
                .map_err(|e| format!("{:#}", e))?
                .clone();
            let caches = platform.discover_caches(&disk.mount);

            let mut selected: Vec<CacheEntry> = Vec::new();
            for id in ids {
                if let Some(found) = caches.iter().find(|c| c.id == id) {
                    if !selected.iter().any(|x| x.id == found.id) {
                        selected.push(found.clone());
                    }
                } else {
                    return Err(format!("Entry ID '{}' not found", id));
                }
            }

            let audit_path = audit_log_path();
            let report = execute_clean(
                platform.as_ref(),
                &selected,
                mode,
                !apply,
                &cfg.ignored_paths,
                Some(&audit_path),
            );
            Ok(serde_json::to_value(report).map_err(|e| e.to_string())?)
        }
        _ => Err(format!("Unknown tool: {}", name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn mcp_round_trip_initialize_list_and_call() {
        let list_only = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"0.1"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"disk_status","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_caches","arguments":{"kind":"all"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"resources/list","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"prompts/list","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"disk_activity","arguments":{"path":".","sample_ms":100,"samples":1}}}"#,
            r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"disk_diagnostics","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"installed_software","arguments":{"limit":5}}}"#,
            r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"recent_writes","arguments":{"path":".","window_hours":24,"limit":5}}}"#,
            r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"disk_history","arguments":{"path":".","include_daily_30d":true}}}"#,
            r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"full_analysis","arguments":{"path":".","sample_ms":100,"write_window_hours":24,"recent_days":7,"include_scan":false}}}"#,
        ]
        .join("\n");

        let mut output = Vec::new();
        run_mcp_loop(Cursor::new(list_only.as_bytes()), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 12);

        let r1: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(r1["id"], 1);
        assert_eq!(r1["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r1["result"]["serverInfo"]["name"], "diskguard");
        assert_eq!(r1["result"]["serverInfo"]["version"], "0.2.0");

        let r2: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(r2["id"], 2);
        let tools = r2["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 12);
        for expected in [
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
            "delete_items",
        ] {
            assert!(
                tools.iter().any(|t| t["name"] == expected),
                "Missing MCP tool: {}",
                expected
            );
        }

        let r3: Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(r3["result"]["isError"], false);

        let r4: Value = serde_json::from_str(lines[3]).unwrap();
        assert_eq!(r4["result"]["isError"], false);
        let caches_txt = r4["result"]["content"][0]["text"].as_str().unwrap();
        let caches_val: Value = serde_json::from_str(caches_txt).unwrap();
        if let Some(first_id) = caches_val["caches"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|c| c.get("id"))
            .and_then(|v| v.as_str())
        {
            let dry_req = format!(
                r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"delete_items","arguments":{{"ids":["{}"],"apply":false}}}}}}"#,
                first_id
            );
            let mut out2 = Vec::new();
            run_mcp_loop(Cursor::new(dry_req.as_bytes()), &mut out2).unwrap();
            let r7: Value = serde_json::from_str(String::from_utf8(out2).unwrap().trim()).unwrap();
            assert_eq!(r7["result"]["isError"], false);
            let del_txt = r7["result"]["content"][0]["text"].as_str().unwrap();
            let del_val: Value = serde_json::from_str(del_txt).unwrap();
            assert_eq!(del_val["dry_run"], true);
        }

        let r5: Value = serde_json::from_str(lines[4]).unwrap();
        assert_eq!(r5["id"], 5);
        assert_eq!(r5["result"]["resources"], json!([]));

        let r6: Value = serde_json::from_str(lines[5]).unwrap();
        assert_eq!(r6["id"], 6);
        assert_eq!(r6["result"]["prompts"], json!([]));

        let r7_act: Value = serde_json::from_str(lines[6]).unwrap();
        assert_eq!(r7_act["id"], 7);
        assert_eq!(r7_act["result"]["isError"], false);
        let act_txt = r7_act["result"]["content"][0]["text"].as_str().unwrap();
        let act_val: Value = serde_json::from_str(act_txt).unwrap();
        assert!(act_val["processes"].is_array());

        let r8_diag: Value = serde_json::from_str(lines[7]).unwrap();
        assert_eq!(r8_diag["id"], 8);
        assert_eq!(r8_diag["result"]["isError"], false);
        let diag_txt = r8_diag["result"]["content"][0]["text"].as_str().unwrap();
        let diag_val: Value = serde_json::from_str(diag_txt).unwrap();
        assert!(diag_val["disks"].is_array());

        let r9_inst: Value = serde_json::from_str(lines[8]).unwrap();
        assert_eq!(r9_inst["id"], 9);
        assert_eq!(r9_inst["result"]["isError"], false);
        let inst_val: Value =
            serde_json::from_str(r9_inst["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert!(inst_val["software"].is_array());

        let r10_rw: Value = serde_json::from_str(lines[9]).unwrap();
        assert_eq!(r10_rw["id"], 10);
        assert_eq!(r10_rw["result"]["isError"], false);
        let rw_val: Value =
            serde_json::from_str(r10_rw["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert!(rw_val["report"]["recent_files"].is_array());

        let r11_hist: Value = serde_json::from_str(lines[10]).unwrap();
        assert_eq!(r11_hist["id"], 11);
        assert_eq!(r11_hist["result"]["isError"], false);
        let hist_val: Value =
            serde_json::from_str(r11_hist["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert!(hist_val["checkpoints"].is_array());
        assert!(hist_val["daily_30d"]["days"].is_array());

        let r12_full: Value = serde_json::from_str(lines[11]).unwrap();
        assert_eq!(r12_full["id"], 12);
        assert_eq!(r12_full["result"]["isError"], false);
        let full_val: Value =
            serde_json::from_str(r12_full["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(full_val["version"], "0.2.0");
        assert!(full_val["live_activity"]["processes"].is_array());
        assert!(full_val["recent_writes"]["recent_files"].is_array());
        assert!(full_val["recent_installs"]["items"].is_array());
    }
}
