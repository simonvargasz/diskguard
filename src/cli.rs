use crate::activity::{collect_activity_burst, filter_and_sort_activity};
use crate::cleaner::{execute_clean, normalize_for_compare, CleanReport, DeleteMode};
use crate::config::{
    audit_log_path, default_config_path, load_config, parse_margin, save_config, Config,
    DeleteModePref,
};
use crate::diagnostics::collect_diagnostics;
use crate::history::{
    build_folder_daily_timeline, build_total_daily_timeline, checkpoint_deltas,
    default_recent_write_roots, load_persisted_history, load_recent_audit_entries,
    scan_recent_writes, FolderDailyTimeline, PersistedHistoryEntry, RecentWritesReport,
};
use crate::i18n::{
    bus_label, category_label, health_label, kind_label, media_label, parse_lang,
    partition_style_label, relation_label, smart_status_label, Language,
};
use crate::margin::{build_margin_summary, MarginSummary};
use crate::models::{
    bytes_to_gb, format_bytes_human, format_rate_human, ActivitySnapshot, AppEntry, CacheEntry,
    DiagnosticsSnapshot, DiskStatus, EntryKind, InstalledSoftwareEntry, ScanItem, BYTES_PER_MB,
};
use crate::platform::{
    current_platform, filter_and_sort_apps, filter_installed_software, select_disk,
};
use crate::scanner::{device_id, scan_buckets_dedup};
use crate::tui::theme::{parse_theme, ThemeMode};
use anyhow::{bail, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "diskguard",
    version,
    about = "Cross-platform (Windows & Linux) SSD margin monitor, deduplicated disk analyzer, mouse-first TUI, and neutral AI/MCP CLI."
)]
pub struct Cli {
    /// Target disk or mount point (e.g. C:, D:, /)
    #[arg(long, global = true)]
    pub disk: Option<String>,

    /// UI/CLI language override (en or es)
    #[arg(long, global = true, value_enum)]
    pub lang: Option<CliLang>,

    /// TUI color theme override (night-cold, warm-cream, crimson-dark)
    #[arg(long, global = true, value_enum)]
    pub theme: Option<CliTheme>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliLang {
    En,
    Es,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliTheme {
    NightCold,
    WarmCream,
    CrimsonDark,
}

impl From<CliTheme> for ThemeMode {
    fn from(v: CliTheme) -> Self {
        match v {
            CliTheme::NightCold => ThemeMode::NightCold,
            CliTheme::WarmCream => ThemeMode::WarmCream,
            CliTheme::CrimsonDark => ThemeMode::CrimsonDark,
        }
    }
}

impl From<CliLang> for Language {
    fn from(v: CliLang) -> Self {
        match v {
            CliLang::En => Language::En,
            CliLang::Es => Language::Es,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CacheKindFilter {
    Cache,
    Temp,
    Trash,
    Residual,
    VirtualDisk,
    Protected,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AiSpecFormat {
    Json,
    Skill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliDeleteMode {
    Trash,
    Permanent,
}

impl From<CliDeleteMode> for DeleteMode {
    fn from(v: CliDeleteMode) -> Self {
        match v {
            CliDeleteMode::Trash => DeleteMode::Trash,
            CliDeleteMode::Permanent => DeleteMode::Permanent,
        }
    }
}

impl From<DeleteModePref> for DeleteMode {
    fn from(v: DeleteModePref) -> Self {
        match v {
            DeleteModePref::Trash => DeleteMode::Trash,
            DeleteModePref::Permanent => DeleteMode::Permanent,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Show disk capacity, SSD model, configured margin target, and deficit
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Deduplicated parallel disk scan listing entries >= threshold
    Scan {
        /// Minimum entry size in MB (default from config.toml: 1024)
        #[arg(long)]
        min_mb: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// List installed programs, games, containers, and unmanifested Steam directories
    Apps {
        /// Sort order: size, installed, modified, name
        #[arg(long, default_value = "size")]
        sort: String,
        /// Optional filter for programs installed or updated within last N days
        #[arg(long)]
        recent_days: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// List installed software from OS registry / package logs with install dates
    Installed {
        /// Optional filter for entries installed within the last N days
        #[arg(long)]
        recent_days: Option<u64>,
        /// Optional case-insensitive filter on name, publisher, or source
        #[arg(long)]
        query: Option<String>,
        /// Maximum entries to return (1..500)
        #[arg(long, default_value_t = 100)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// List caches, temp dirs, trash, residuals, and protected system paths
    Caches {
        #[arg(long, value_enum, default_value_t = CacheKindFilter::All)]
        kind: CacheKindFilter,
        #[arg(long)]
        json: bool,
    },
    /// Report margin deficit and factual byte totals grouped by entry kind (read-only)
    Margin {
        /// Temporary target to evaluate (e.g. 15% or 150GB)
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect live disk I/O writes/reads and processes linked to folders
    Activity {
        /// Optional folder/file path to check open handles and linked processes
        #[arg(long)]
        path: Option<PathBuf>,
        /// Show only processes linked to a known app, cache, or focused path
        #[arg(long)]
        linked_only: bool,
        /// Show only processes with active non-zero write I/O rate
        #[arg(long)]
        writing_only: bool,
        /// Show only processes with active non-zero read I/O rate
        #[arg(long)]
        reading_only: bool,
        /// Show only processes with non-zero read or write rate
        #[arg(long)]
        active_only: bool,
        /// Sampling interval in milliseconds (100..3000)
        #[arg(long, default_value_t = 400)]
        sample_ms: u64,
        /// Number of samples in real-time burst (1..5)
        #[arg(long, default_value_t = 1)]
        samples: usize,
        /// Sort order: total, write, read, session
        #[arg(long, default_value = "total")]
        sort: String,
        #[arg(long)]
        json: bool,
    },
    /// Scan recently written or modified files and top active folders within a time window
    Writes {
        /// Optional folder to inspect; defaults to active user/app/cache roots
        #[arg(long)]
        path: Option<PathBuf>,
        /// Lookback window in hours (1..720)
        #[arg(long, default_value_t = 24)]
        hours: u64,
        /// Minimum file size in KB to list
        #[arg(long, default_value_t = 0)]
        min_kb: u64,
        /// Maximum entries to display (1..200)
        #[arg(long, default_value_t = 40)]
        limit: usize,
        /// Sort order: recent or size
        #[arg(long, default_value = "recent")]
        sort: String,
        #[arg(long)]
        json: bool,
    },
    /// Inspect persisted disk scan checkpoints and optional 30-day daily write timeline
    History {
        /// Optional folder path for 30-day daily write distribution
        #[arg(long)]
        path: Option<PathBuf>,
        /// Include 30-day daily write distribution breakdown
        #[arg(long)]
        daily_30d: bool,
        /// Maximum persisted checkpoints to return (1..300)
        #[arg(long, default_value_t = 60)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Inspect physical disks, partitions, USB drives, TRIM, 4K alignment, and SMART status
    Diagnostics {
        /// Show only USB, SD, or removable storage
        #[arg(long)]
        usb_only: bool,
        #[arg(long)]
        json: bool,
    },
    /// Delete explicitly specified entry IDs (dry-run by default; requires --apply)
    #[command(alias = "clean")]
    Delete {
        /// Explicit entry ID(s) to target (see `diskguard caches --json`)
        #[arg(long = "id", required = true)]
        ids: Vec<String>,
        /// Deletion mode: trash or permanent
        #[arg(long, value_enum)]
        mode: Option<CliDeleteMode>,
        /// Simulate without modifying files (default)
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        /// Apply deletion and record to audit.jsonl
        #[arg(long, conflicts_with = "dry_run")]
        apply: bool,
        #[arg(long)]
        json: bool,
    },
    /// Inspect or update persistent configuration (config.toml)
    Config {
        #[command(subcommand)]
        action: ConfigSubcommand,
    },
    /// Check SSD free margin status (for cron / Task Scheduler monitoring)
    Guard(GuardArgs),
    /// Output machine-readable JSON CLI spec or SKILL.md for AI agents
    AiSpec {
        #[arg(long, value_enum, default_value_t = AiSpecFormat::Json)]
        format: AiSpecFormat,
    },
    /// Start JSON-RPC 2.0 MCP server over stdio
    Mcp,
}

#[derive(Debug, Subcommand)]
pub enum ConfigSubcommand {
    /// Show current configuration and config.toml path
    Show {
        #[arg(long)]
        json: bool,
    },
    /// Set minimum free margin target (e.g. 15% or 120GB)
    SetMargin {
        value: String,
        #[arg(long)]
        json: bool,
    },
    /// Set default language (en or es)
    SetLang {
        value: String,
        #[arg(long)]
        json: bool,
    },
    /// Set default TUI theme (night_cold, warm_cream, crimson_dark)
    SetTheme {
        value: String,
        #[arg(long)]
        json: bool,
    },
    /// Add path to ignored_paths
    Ignore {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Remove path from ignored_paths
    Unignore {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct GuardArgs {
    #[command(subcommand)]
    pub action: Option<GuardSubcommand>,

    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum GuardSubcommand {
    /// Install scheduled read-only margin check (Task Scheduler / systemd --user)
    Install {
        #[arg(long, default_value_t = 6)]
        every_hours: u32,
        #[arg(long)]
        json: bool,
    },
    /// Remove scheduled margin check
    Uninstall {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Serialize)]
struct StatusOutput {
    disks: Vec<DiskStatus>,
    active_disk: DiskStatus,
}

#[derive(Serialize)]
struct ScanOutput {
    disk: DiskStatus,
    min_scan_mb: u64,
    item_count: usize,
    above_threshold_bytes: u64,
    above_threshold_gb: f64,
    total_scanned_bytes: u64,
    total_scanned_gb: f64,
    items: Vec<ScanItem>,
}

#[derive(Serialize)]
struct AppsOutput {
    disk: DiskStatus,
    count: usize,
    unmanifested_count: usize,
    total_bytes: u64,
    total_gb: f64,
    apps: Vec<AppEntry>,
}

#[derive(Serialize)]
struct CachesOutput {
    disk: DiskStatus,
    filter: String,
    count: usize,
    total_bytes: u64,
    total_gb: f64,
    caches: Vec<CacheEntry>,
}

#[derive(Serialize)]
struct InstalledOutput {
    disk: DiskStatus,
    total_detected: usize,
    returned_count: usize,
    recent_days: Option<u64>,
    software: Vec<InstalledSoftwareEntry>,
}

#[derive(Serialize)]
struct WritesOutput {
    disk: DiskStatus,
    report: RecentWritesReport,
}

#[derive(Serialize)]
struct HistoryOutput {
    disk: DiskStatus,
    checkpoint_count: usize,
    delta_used_bytes: i64,
    delta_free_bytes: i64,
    checkpoints: Vec<PersistedHistoryEntry>,
    daily_30d: Option<FolderDailyTimeline>,
    recent_audit_entries: Vec<serde_json::Value>,
}

#[derive(Serialize)]
struct ConfigOutput {
    config_path: PathBuf,
    audit_log_path: PathBuf,
    config: Config,
}

#[derive(Serialize)]
struct GuardOutput {
    disk: DiskStatus,
    summary: MarginSummary,
}

#[derive(Serialize)]
struct SchedulerOutput {
    ok: bool,
    message: String,
}

pub fn run_cli(cli: Cli) -> Result<ExitCode> {
    let mut cfg = load_config()?;
    let active_lang = cli.lang.map(Language::from).unwrap_or(cfg.language);
    let platform = current_platform();

    match cli.command {
        None => {
            cfg.language = active_lang;
            if let Some(t) = cli.theme {
                cfg.theme = ThemeMode::from(t);
            }
            crate::tui::run_tui(cfg, cli.disk.as_deref())?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Status { json }) => {
            let disks = platform.list_disks(cfg.margin);
            let active = select_disk(&disks, cli.disk.as_deref())?.clone();
            let exit_code = if active.deficit_bytes > 0 {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            };
            if json {
                let payload = StatusOutput {
                    disks,
                    active_disk: active,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_status_table(active_lang, &active, &disks);
            }
            Ok(exit_code)
        }
        Some(Commands::Scan { min_mb, json }) => {
            let min_scan_mb = min_mb.unwrap_or(cfg.min_scan_mb);
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let buckets = platform.scan_buckets(&disk.mount);
            let root_dev = fs::symlink_metadata(&disk.mount)
                .ok()
                .and_then(|m| device_id(&m));
            let (total_bytes, items) = scan_buckets_dedup(
                &buckets,
                min_scan_mb.saturating_mul(BYTES_PER_MB),
                root_dev,
                None,
                &|b, n, p, f| platform.classify_scan_item(b, n, p, f),
            );
            let above_bytes: u64 = items.iter().map(|i| i.bytes).sum();

            if json {
                let payload = ScanOutput {
                    disk,
                    min_scan_mb,
                    item_count: items.len(),
                    above_threshold_bytes: above_bytes,
                    above_threshold_gb: (bytes_to_gb(above_bytes) * 100.0).round() / 100.0,
                    total_scanned_bytes: total_bytes,
                    total_scanned_gb: (bytes_to_gb(total_bytes) * 100.0).round() / 100.0,
                    items,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_scan_table(active_lang, &disk, min_scan_mb, total_bytes, above_bytes, &items);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Apps {
            sort,
            recent_days,
            json,
        }) => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let mut apps = platform.discover_apps(&disk.mount);
            filter_and_sort_apps(&mut apps, &sort, recent_days, None);
            let total_bytes: u64 = apps.iter().map(|a| a.bytes).sum();
            let unmanifested_count = apps.iter().filter(|a| a.is_unmanifested).count();
            if json {
                let payload = AppsOutput {
                    disk,
                    count: apps.len(),
                    unmanifested_count,
                    total_bytes,
                    total_gb: (bytes_to_gb(total_bytes) * 100.0).round() / 100.0,
                    apps,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_apps_table(active_lang, &disk, total_bytes, &apps);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Installed {
            recent_days,
            query,
            limit,
            json,
        }) => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let all = platform.discover_installed_software(&disk.mount);
            let total_detected = all.len();
            let software = filter_installed_software(all, recent_days, query.as_deref(), limit);
            if json {
                let payload = InstalledOutput {
                    disk,
                    total_detected,
                    returned_count: software.len(),
                    recent_days,
                    software,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_installed_table(active_lang, &disk, total_detected, &software);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Caches { kind, json }) => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let mut caches = platform.discover_caches(&disk.mount);
            caches.sort_by(|a, b| b.bytes.cmp(&a.bytes));

            let filtered: Vec<CacheEntry> = caches
                .into_iter()
                .filter(|c| match kind {
                    CacheKindFilter::Cache => c.kind == EntryKind::Cache,
                    CacheKindFilter::Temp => c.kind == EntryKind::Temp,
                    CacheKindFilter::Trash => c.kind == EntryKind::Trash,
                    CacheKindFilter::Residual => c.kind == EntryKind::Residual,
                    CacheKindFilter::VirtualDisk => c.kind == EntryKind::VirtualDisk,
                    CacheKindFilter::Protected => c.kind == EntryKind::Protected,
                    CacheKindFilter::All => true,
                })
                .collect();
            let total_filtered: u64 = filtered.iter().map(|c| c.bytes).sum();

            if json {
                let payload = CachesOutput {
                    disk,
                    filter: format!("{:?}", kind).to_ascii_lowercase(),
                    count: filtered.len(),
                    total_bytes: total_filtered,
                    total_gb: (bytes_to_gb(total_filtered) * 100.0).round() / 100.0,
                    caches: filtered,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_caches_table(active_lang, &disk, total_filtered, &filtered);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Margin { target, json }) => {
            let m_target = match target {
                Some(t) => parse_margin(&t)?,
                None => cfg.margin,
            };
            let disks = platform.list_disks(m_target);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let caches = platform.discover_caches(&disk.mount);
            let apps_total: u64 = platform
                .discover_apps(&disk.mount)
                .iter()
                .map(|a| a.bytes)
                .sum();
            let summary = build_margin_summary(&disk, &caches, apps_total);
            let exit_code = if summary.within_margin {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                print_margin_table(active_lang, &disk, &summary);
            }
            Ok(exit_code)
        }
        Some(Commands::Activity {
            path,
            linked_only,
            writing_only,
            reading_only,
            active_only,
            sample_ms,
            samples,
            sort,
            json,
        }) => {
            let disks = platform.list_disks(cfg.margin);
            let watched: Vec<(String, PathBuf)> = match select_disk(&disks, cli.disk.as_deref()) {
                Ok(d) => platform.quick_watch_paths(&d.mount),
                Err(e) if path.is_none() => return Err(e),
                Err(_) => Vec::new(),
            };

            let mut snap = collect_activity_burst(&watched, path.as_deref(), sample_ms, samples);
            filter_and_sort_activity(
                &mut snap,
                linked_only,
                writing_only,
                reading_only,
                active_only,
                &sort,
            );

            if json {
                println!("{}", serde_json::to_string_pretty(&snap)?);
            } else {
                print_activity_table(active_lang, &snap);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Writes {
            path,
            hours,
            min_kb,
            limit,
            sort,
            json,
        }) => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let roots: Vec<(String, PathBuf)> = match path {
                Some(p) => {
                    let lbl = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(String::from)
                        .unwrap_or_else(|| p.display().to_string());
                    vec![(lbl, p)]
                }
                None => default_recent_write_roots(&disk.mount),
            };
            let report = scan_recent_writes(
                &roots,
                hours,
                min_kb.saturating_mul(1024),
                limit,
                &sort,
                60_000,
                2_500,
            );
            if json {
                let payload = WritesOutput { disk, report };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_writes_table(active_lang, &disk, &report);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::History {
            path,
            daily_30d,
            limit,
            json,
        }) => {
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let checkpoints = load_persisted_history(&disk.mount, limit.clamp(1, 300));
            let (delta_used_bytes, delta_free_bytes) = checkpoint_deltas(&checkpoints);
            let daily = if daily_30d {
                if let Some(ref p) = path {
                    let lbl = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(String::from)
                        .unwrap_or_else(|| p.display().to_string());
                    Some(build_folder_daily_timeline(
                        &p.to_string_lossy(),
                        p,
                        &lbl,
                        40_000,
                        1_200,
                    ))
                } else {
                    let watch = platform.quick_watch_paths(&disk.mount);
                    Some(build_total_daily_timeline(&watch, 40_000, 1_200))
                }
            } else {
                None
            };
            let recent_audit_entries = load_recent_audit_entries(25);
            if json {
                let payload = HistoryOutput {
                    disk,
                    checkpoint_count: checkpoints.len(),
                    delta_used_bytes,
                    delta_free_bytes,
                    checkpoints,
                    daily_30d: daily,
                    recent_audit_entries,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_history_table(
                    active_lang,
                    &disk,
                    &checkpoints,
                    delta_used_bytes,
                    delta_free_bytes,
                    daily.as_ref(),
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Diagnostics { usb_only, json }) => {
            let snap = collect_diagnostics(cli.disk.as_deref(), usb_only);
            if json {
                println!("{}", serde_json::to_string_pretty(&snap)?);
            } else {
                print_diagnostics_table(active_lang, &snap);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Delete {
            ids,
            mode,
            dry_run: _,
            apply,
            json,
        }) => {
            if ids.is_empty() {
                bail!("Specify at least one --id <ID>. Run `diskguard caches --json` to list IDs.");
            }
            let disks = platform.list_disks(cfg.margin);
            let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
            let caches = platform.discover_caches(&disk.mount);

            let mut selected: Vec<CacheEntry> = Vec::new();
            for id in ids {
                if let Some(found) = caches.iter().find(|c| c.id == id) {
                    if !selected.iter().any(|x| x.id == found.id) {
                        selected.push(found.clone());
                    }
                } else {
                    bail!(
                        "Entry ID '{}' not found. Run `diskguard caches --json` for valid IDs.",
                        id
                    );
                }
            }

            let del_mode: DeleteMode = mode
                .map(DeleteMode::from)
                .unwrap_or_else(|| DeleteMode::from(cfg.default_delete_mode));
            let is_dry_run = !apply;
            let audit_path = audit_log_path();
            let report = execute_clean(
                platform.as_ref(),
                &selected,
                del_mode,
                is_dry_run,
                &cfg.ignored_paths,
                Some(&audit_path),
            );

            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print_clean_report(active_lang, &report);
            }

            let had_error = report
                .results
                .iter()
                .any(|r| r.status == "error" || r.status == "blocked");
            Ok(if had_error {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
        Some(Commands::Config { action }) => {
            match action {
                ConfigSubcommand::Show { json } => {
                    print_config_output(active_lang, &cfg, json)?;
                }
                ConfigSubcommand::SetMargin { value, json } => {
                    cfg.margin = parse_margin(&value)?;
                    save_config(&cfg)?;
                    print_config_output(active_lang, &cfg, json)?;
                }
                ConfigSubcommand::SetLang { value, json } => {
                    cfg.language = parse_lang(&value)?;
                    save_config(&cfg)?;
                    print_config_output(cfg.language, &cfg, json)?;
                }
                ConfigSubcommand::SetTheme { value, json } => {
                    cfg.theme = parse_theme(&value)?;
                    save_config(&cfg)?;
                    print_config_output(active_lang, &cfg, json)?;
                }
                ConfigSubcommand::Ignore { path, json } => {
                    let norm = normalize_for_compare(&path);
                    if !cfg
                        .ignored_paths
                        .iter()
                        .any(|p| normalize_for_compare(p) == norm)
                    {
                        cfg.ignored_paths.push(path);
                        save_config(&cfg)?;
                    }
                    print_config_output(active_lang, &cfg, json)?;
                }
                ConfigSubcommand::Unignore { path, json } => {
                    let norm = normalize_for_compare(&path);
                    cfg.ignored_paths
                        .retain(|p| normalize_for_compare(p) != norm);
                    save_config(&cfg)?;
                    print_config_output(active_lang, &cfg, json)?;
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Guard(g)) => match g.action {
            Some(GuardSubcommand::Install { every_hours, json }) => {
                let msg = platform.install_scheduler(every_hours)?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&SchedulerOutput {
                            ok: true,
                            message: msg
                        })?
                    );
                } else {
                    println!("{}", msg);
                }
                Ok(ExitCode::SUCCESS)
            }
            Some(GuardSubcommand::Uninstall { json }) => {
                let msg = platform.uninstall_scheduler()?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&SchedulerOutput {
                            ok: true,
                            message: msg
                        })?
                    );
                } else {
                    println!("{}", msg);
                }
                Ok(ExitCode::SUCCESS)
            }
            None => {
                let disks = platform.list_disks(cfg.margin);
                let disk = select_disk(&disks, cli.disk.as_deref())?.clone();
                let caches = platform.discover_caches(&disk.mount);
                let summary = build_margin_summary(&disk, &caches, 0);
                let exit_code = if disk.deficit_bytes > 0 {
                    ExitCode::from(2)
                } else {
                    ExitCode::SUCCESS
                };

                if g.json {
                    let payload = GuardOutput { disk, summary };
                    println!("{}", serde_json::to_string_pretty(&payload)?);
                } else {
                    print_status_table(active_lang, &disk, &disks);
                    if disk.deficit_bytes > 0 {
                        println!();
                        print_margin_table(active_lang, &disk, &summary);
                    }
                }
                Ok(exit_code)
            }
        },
        Some(Commands::AiSpec { format }) => {
            match format {
                AiSpecFormat::Json => println!("{}", crate::ai::render_ai_spec_json()),
                AiSpecFormat::Skill => println!("{}", crate::ai::render_skill_md()),
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Commands::Mcp) => {
            crate::mcp::serve_mcp_stdio()?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn print_config_output(lang: Language, cfg: &Config, json: bool) -> Result<()> {
    let cfg_path = default_config_path();
    let aud_path = audit_log_path();
    if json {
        let payload = ConfigOutput {
            config_path: cfg_path,
            audit_log_path: aud_path,
            config: cfg.clone(),
        };
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else if lang == Language::Es {
        println!("Configuración ({}):", cfg_path.display());
        println!("  Idioma:          {}", cfg.language.code());
        println!("  Tema TUI:        {}", cfg.theme.code());
        println!("  Reducir anim.:   {}", cfg.reduce_motion);
        println!("  Margen objetivo: {}", cfg.margin.display_label());
        println!("  Umbral escaneo:  {} MB", cfg.min_scan_mb);
        println!("  Modo borrado:    {:?}", cfg.default_delete_mode);
        println!("  Audit log:       {}", aud_path.display());
        if cfg.ignored_paths.is_empty() {
            println!("  Rutas ignoradas: (ninguna)");
        } else {
            println!("  Rutas ignoradas:");
            for p in &cfg.ignored_paths {
                println!("    - {}", p.display());
            }
        }
    } else {
        println!("Configuration ({}):", cfg_path.display());
        println!("  Language:       {}", cfg.language.code());
        println!("  TUI theme:      {}", cfg.theme.code());
        println!("  Reduce motion:  {}", cfg.reduce_motion);
        println!("  Margin target:  {}", cfg.margin.display_label());
        println!("  Scan threshold: {} MB", cfg.min_scan_mb);
        println!("  Delete mode:    {:?}", cfg.default_delete_mode);
        println!("  Audit log:      {}", aud_path.display());
        if cfg.ignored_paths.is_empty() {
            println!("  Ignored paths:  (none)");
        } else {
            println!("  Ignored paths:");
            for p in &cfg.ignored_paths {
                println!("    - {}", p.display());
            }
        }
    }
    Ok(())
}

fn print_status_table(lang: Language, active: &DiskStatus, all: &[DiskStatus]) {
    let model = active.ssd_model.as_deref().unwrap_or("Unknown");
    let badge = health_label(lang, active.health);
    if lang == Language::Es {
        println!(
            "Disco {} ({}) | FS: {} | Modelo: {}",
            active.mount, active.name, active.file_system, model
        );
        println!(
            "  Total: {} | Usado: {} ({:.1}%) | Libre: {} ({:.1}%)",
            format_bytes_human(active.total_bytes),
            format_bytes_human(active.used_bytes),
            active.used_pct,
            format_bytes_human(active.free_bytes),
            active.free_pct
        );
        println!(
            "  Margen objetivo: {} ({}) | Estado: {} | Déficit: {}",
            active.margin_target.display_label(),
            format_bytes_human(active.target_free_bytes),
            badge,
            format_bytes_human(active.deficit_bytes)
        );
    } else {
        println!(
            "Disk {} ({}) | FS: {} | Model: {}",
            active.mount, active.name, active.file_system, model
        );
        println!(
            "  Total: {} | Used: {} ({:.1}%) | Free: {} ({:.1}%)",
            format_bytes_human(active.total_bytes),
            format_bytes_human(active.used_bytes),
            active.used_pct,
            format_bytes_human(active.free_bytes),
            active.free_pct
        );
        println!(
            "  Margin target: {} ({}) | Status: {} | Deficit: {}",
            active.margin_target.display_label(),
            format_bytes_human(active.target_free_bytes),
            badge,
            format_bytes_human(active.deficit_bytes)
        );
    }
    if all.len() > 1 {
        println!(
            "\n{}",
            if lang == Language::Es {
                "Otros discos:"
            } else {
                "Other disks:"
            }
        );
        for d in all {
            println!(
                "  - {} ({}) : {} / {}",
                d.mount,
                d.file_system,
                format_bytes_human(d.free_bytes),
                format_bytes_human(d.total_bytes)
            );
        }
    }
}

fn print_scan_table(
    lang: Language,
    disk: &DiskStatus,
    min_mb: u64,
    total_bytes: u64,
    above_bytes: u64,
    items: &[ScanItem],
) {
    if lang == Language::Es {
        println!(
            "Escaneo {} (>= {} MB): {} entradas | Suma >= umbral: {} | Total buckets: {}",
            disk.mount,
            min_mb,
            items.len(),
            format_bytes_human(above_bytes),
            format_bytes_human(total_bytes)
        );
        println!(
            "{:>10}  {:<14}  {:<34}  {}",
            "Tamaño", "Categoría", "Nombre", "Ruta"
        );
    } else {
        println!(
            "Scan {} (>= {} MB): {} entries | Sum >= threshold: {} | Bucket total: {}",
            disk.mount,
            min_mb,
            items.len(),
            format_bytes_human(above_bytes),
            format_bytes_human(total_bytes)
        );
        println!(
            "{:>10}  {:<14}  {:<34}  {}",
            "Size", "Category", "Name", "Path"
        );
    }
    println!("{}", "-".repeat(96));
    for it in items {
        println!(
            "{:>10}  {:<14}  {:<34}  {}",
            format_bytes_human(it.bytes),
            category_label(lang, it.category),
            truncate(&it.name, 34),
            it.path.display()
        );
    }
}

fn print_apps_table(lang: Language, disk: &DiskStatus, total_bytes: u64, apps: &[AppEntry]) {
    if lang == Language::Es {
        println!(
            "Programas en {}: {} detectados | Suma total: {}",
            disk.mount,
            apps.len(),
            format_bytes_human(total_bytes)
        );
        println!(
            "{:>10}  {:<12}  {:<18}  {:<30}  {}",
            "Tamaño", "Instalado", "Origen", "Nombre", "Ruta"
        );
    } else {
        println!(
            "Programs on {}: {} entries | Total sum: {}",
            disk.mount,
            apps.len(),
            format_bytes_human(total_bytes)
        );
        println!(
            "{:>10}  {:<12}  {:<18}  {:<30}  {}",
            "Size", "Installed", "Source", "Name", "Path"
        );
    }
    println!("{}", "-".repeat(104));
    for a in apps {
        let inst = a
            .installed_at
            .as_deref()
            .and_then(|s| s.get(0..10))
            .unwrap_or("-");
        println!(
            "{:>10}  {:<12}  {:<18}  {:<30}  {}",
            format_bytes_human(a.bytes),
            inst,
            truncate(&a.source, 18),
            truncate(&a.name, 30),
            a.path.display()
        );
    }
}

fn print_installed_table(
    lang: Language,
    disk: &DiskStatus,
    total_detected: usize,
    items: &[InstalledSoftwareEntry],
) {
    if lang == Language::Es {
        println!(
            "Software instalado ({}): {} total | Mostrando: {}",
            disk.mount,
            total_detected,
            items.len()
        );
        println!(
            "{:<19}  {:<18}  {:<14}  {:<32}  {}",
            "Fecha inst.", "Origen", "Versión", "Nombre", "Ubicación"
        );
    } else {
        println!(
            "Installed software ({}): {} total | Showing: {}",
            disk.mount,
            total_detected,
            items.len()
        );
        println!(
            "{:<19}  {:<18}  {:<14}  {:<32}  {}",
            "Installed", "Source", "Version", "Name", "Location"
        );
    }
    println!("{}", "-".repeat(108));
    for s in items {
        let loc = s
            .install_location
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<19}  {:<18}  {:<14}  {:<32}  {}",
            truncate(s.installed_at.as_deref().unwrap_or("-"), 19),
            truncate(&s.source, 18),
            truncate(s.version.as_deref().unwrap_or("-"), 14),
            truncate(&s.name, 32),
            loc
        );
    }
}

fn print_caches_table(
    lang: Language,
    disk: &DiskStatus,
    total_filtered: u64,
    caches: &[CacheEntry],
) {
    if lang == Language::Es {
        println!(
            "Entradas en {}: {} elementos | Suma total: {}",
            disk.mount,
            caches.len(),
            format_bytes_human(total_filtered)
        );
        println!(
            "{:>10}  {:<10}  {:<28}  {}",
            "Tamaño", "Tipo", "Nombre", "ID / Ruta"
        );
    } else {
        println!(
            "Entries on {}: {} items | Total sum: {}",
            disk.mount,
            caches.len(),
            format_bytes_human(total_filtered)
        );
        println!(
            "{:>10}  {:<10}  {:<28}  {}",
            "Size", "Kind", "Name", "ID / Path"
        );
    }
    println!("{}", "-".repeat(96));
    for c in caches {
        println!(
            "{:>10}  {:<10}  {:<28}  {} ({})",
            format_bytes_human(c.bytes),
            kind_label(lang, c.kind),
            truncate(&c.name, 28),
            c.id,
            c.path.display()
        );
    }
}

fn print_margin_table(lang: Language, disk: &DiskStatus, s: &MarginSummary) {
    if lang == Language::Es {
        println!(
            "Margen en {}: Libre {} / Meta {} | Déficit: {}",
            disk.mount,
            format_bytes_human(s.current_free_bytes),
            format_bytes_human(s.target_free_bytes),
            format_bytes_human(s.deficit_bytes)
        );
        println!("  Cachés:         {}", format_bytes_human(s.cache_bytes));
        println!("  Temporales:     {}", format_bytes_human(s.temp_bytes));
        println!("  Papelera:       {}", format_bytes_human(s.trash_bytes));
        println!("  Residuales:     {}", format_bytes_human(s.residual_bytes));
        println!("  Discos VHDX:    {}", format_bytes_human(s.virtual_disk_bytes));
        println!("  Sistema (prot): {}", format_bytes_human(s.protected_bytes));
        println!("  Programas:      {}", format_bytes_human(s.apps_total_bytes));
    } else {
        println!(
            "Margin on {}: Free {} / Target {} | Deficit: {}",
            disk.mount,
            format_bytes_human(s.current_free_bytes),
            format_bytes_human(s.target_free_bytes),
            format_bytes_human(s.deficit_bytes)
        );
        println!("  Caches:       {}", format_bytes_human(s.cache_bytes));
        println!("  Temp:         {}", format_bytes_human(s.temp_bytes));
        println!("  Trash:        {}", format_bytes_human(s.trash_bytes));
        println!("  Residual:     {}", format_bytes_human(s.residual_bytes));
        println!("  VirtualDisk:  {}", format_bytes_human(s.virtual_disk_bytes));
        println!("  System:       {}", format_bytes_human(s.protected_bytes));
        println!("  Programs:     {}", format_bytes_human(s.apps_total_bytes));
    }
}

fn print_clean_report(lang: Language, rep: &CleanReport) {
    let label = match (lang, rep.dry_run) {
        (Language::Es, true) => "SIMULACIÓN (--dry-run)",
        (Language::Es, false) => "ELIMINACIÓN APLICADA (--apply)",
        (Language::En, true) => "DRY-RUN (--dry-run)",
        (Language::En, false) => "DELETION APPLIED (--apply)",
    };
    println!(
        "{} | Mode: {:?} | Target: {} | Freed: {} | Skipped: {}",
        label,
        rep.mode,
        format_bytes_human(rep.total_targeted_bytes),
        format_bytes_human(rep.total_freed_bytes),
        rep.total_skipped_items
    );
    for r in &rep.results {
        let err = r
            .error
            .as_deref()
            .map(|e| format!(" ({})", e))
            .unwrap_or_default();
        println!(
            "  [{:<10}] {:>10}  {}{}",
            r.status,
            format_bytes_human(r.bytes_freed),
            r.name,
            err
        );
    }
    if let Some(ref p) = rep.audit_log_path {
        println!("  Audit log: {}", p.display());
    }
}

fn print_activity_table(lang: Language, snap: &ActivitySnapshot) {
    if lang == Language::Es {
        println!(
            "Actividad de disco ({} ms) | Escritura: {} ({} proc) | Lectura: {} ({} proc) | Vinculados: {}",
            snap.sample_interval_ms,
            format_rate_human(snap.total_write_bps),
            snap.active_writers,
            format_rate_human(snap.total_read_bps),
            snap.active_readers,
            snap.linked_count
        );
        println!(
            "{:<7}  {:>10}  {:>10}  {:<7}  {:<24}  {}",
            "PID", "Escrit./s", "Lect./s", "Rel", "Proceso", "Carpeta / Ruta"
        );
    } else {
        println!(
            "Disk activity ({} ms) | Write: {} ({} proc) | Read: {} ({} proc) | Linked: {}",
            snap.sample_interval_ms,
            format_rate_human(snap.total_write_bps),
            snap.active_writers,
            format_rate_human(snap.total_read_bps),
            snap.active_readers,
            snap.linked_count
        );
        println!(
            "{:<7}  {:>10}  {:>10}  {:<7}  {:<24}  {}",
            "PID", "Write/s", "Read/s", "Rel", "Process", "Folder / Path"
        );
    }
    println!("{}", "-".repeat(96));
    for p in &snap.processes {
        let rel = p.relation.map(|r| relation_label(lang, r)).unwrap_or("-");
        let folder = p
            .matched_folder_label
            .as_deref()
            .or_else(|| p.matched_path.as_ref().and_then(|mp| mp.to_str()))
            .or_else(|| p.exe_path.as_ref().and_then(|ep| ep.to_str()))
            .unwrap_or("-");
        println!(
            "{:<7}  {:>10}  {:>10}  {:<7}  {:<24}  {}",
            p.pid,
            format_rate_human(p.write_bps),
            format_rate_human(p.read_bps),
            rel,
            truncate(&p.name, 24),
            folder
        );
    }
}

fn print_writes_table(lang: Language, disk: &DiskStatus, rep: &RecentWritesReport) {
    if lang == Language::Es {
        println!(
            "Escrituras recientes ({}, últimas {}h) | {} archivos | Total: {}{}",
            disk.mount,
            rep.window_hours,
            rep.total_recent_files,
            format_bytes_human(rep.total_recent_bytes),
            if rep.truncated { " (acotado)" } else { "" }
        );
        println!("\nPrincipales carpetas escritas:");
    } else {
        println!(
            "Recent writes ({}, last {}h) | {} files | Total: {}{}",
            disk.mount,
            rep.window_hours,
            rep.total_recent_files,
            format_bytes_human(rep.total_recent_bytes),
            if rep.truncated { " (capped)" } else { "" }
        );
        println!("\nTop written folders:");
    }
    println!("{}", "-".repeat(96));
    for f in &rep.top_folders {
        println!(
            "  {:>10}  {:>6} files  {}  {}",
            format_bytes_human(f.bytes_written),
            f.file_count,
            f.newest_mtime,
            f.path.display()
        );
    }
    println!(
        "\n{}:",
        if lang == Language::Es {
            "Archivos recientes"
        } else {
            "Recent files"
        }
    );
    println!("{}", "-".repeat(96));
    for f in &rep.recent_files {
        println!(
            "  {:>10}  {}  {}",
            format_bytes_human(f.bytes),
            f.modified_at,
            f.path.display()
        );
    }
}

fn print_history_table(
    lang: Language,
    disk: &DiskStatus,
    checkpoints: &[PersistedHistoryEntry],
    delta_used: i64,
    delta_free: i64,
    daily: Option<&FolderDailyTimeline>,
) {
    let sign = |v: i64| -> String {
        if v >= 0 {
            format!("+{}", format_bytes_human(v as u64))
        } else {
            format!("-{}", format_bytes_human((-v) as u64))
        }
    };
    if lang == Language::Es {
        println!(
            "Historial persistido ({}): {} checkpoints | Delta usado: {} | Delta libre: {}",
            disk.mount,
            checkpoints.len(),
            sign(delta_used),
            sign(delta_free)
        );
    } else {
        println!(
            "Persisted history ({}): {} checkpoints | Used delta: {} | Free delta: {}",
            disk.mount,
            checkpoints.len(),
            sign(delta_used),
            sign(delta_free)
        );
    }
    println!("{}", "-".repeat(96));
    for c in checkpoints {
        println!(
            "  {}  Used: {:>10}  Free: {:>10}  Apps: {:>10}  Caches: {:>10}",
            truncate(&c.timestamp, 19),
            format_bytes_human(c.used_bytes),
            format_bytes_human(c.free_bytes),
            format_bytes_human(c.apps_bytes),
            format_bytes_human(c.caches_bytes)
        );
    }
    if let Some(tl) = daily {
        println!(
            "\n30d ({}): {} files | {}",
            tl.key,
            tl.total_30d_files,
            format_bytes_human(tl.total_30d_bytes)
        );
        for d in tl.days.iter().filter(|b| b.files > 0) {
            println!(
                "  {}  {:>10}  ({} files)",
                d.date_label,
                format_bytes_human(d.bytes),
                d.files
            );
        }
    }
}

fn print_diagnostics_table(lang: Language, snap: &DiagnosticsSnapshot) {
    if lang == Language::Es {
        println!(
            "Diagnóstico ({}) | Discos: {} | Particiones: {} | USB/Extraíbles: {}",
            snap.host_os, snap.disk_count, snap.partition_count, snap.usb_count
        );
    } else {
        println!(
            "Diagnostics ({}) | Disks: {} | Partitions: {} | USB/Removable: {}",
            snap.host_os, snap.disk_count, snap.partition_count, snap.usb_count
        );
    }
    println!("{}", "-".repeat(96));
    for d in &snap.disks {
        let trim = match d.trim_supported {
            Some(true) => "TRIM:Yes",
            Some(false) => "TRIM:No",
            None => "TRIM:-",
        };
        let sectors = match (d.logical_sector_bytes, d.physical_sector_bytes) {
            (Some(l), Some(p)) => format!("{}/{}B", l, p),
            (Some(l), None) => format!("{}B", l),
            _ => "-".into(),
        };
        let temp = d
            .smart
            .temperature_c
            .map(|t| format!(" {}C", t))
            .unwrap_or_default();
        println!(
            "[{} {}] {} ({}) | {} | {} | Sectors:{} | {} | SMART:{}{}",
            bus_label(d.bus_type),
            media_label(lang, d.media_kind),
            d.model,
            d.device_path,
            format_bytes_human(d.size_bytes),
            partition_style_label(d.partition_style),
            sectors,
            trim,
            smart_status_label(lang, d.smart.status),
            temp
        );
        for p in &d.partitions {
            let align = match p.aligned_4k {
                Some(true) => "4K:OK",
                Some(false) => "4K:MISALIGNED",
                None => "4K:-",
            };
            let cluster = p
                .cluster_bytes
                .map(|c| format!("{}B", c))
                .unwrap_or_else(|| "-".into());
            let mut flags = Vec::new();
            if p.is_boot_or_system {
                flags.push("SYS");
            }
            if p.is_removable {
                flags.push("USB");
            }
            if p.is_read_only {
                flags.push("RO");
            }
            let flag_str = if flags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", flags.join(","))
            };
            println!(
                "  -> {:<8} {:<8} {:>9} total ({:>9} free) | Cluster:{:<7} | {} | {}{}",
                p.mount.as_deref().unwrap_or(&p.device_path),
                p.file_system,
                format_bytes_human(p.total_bytes),
                format_bytes_human(p.free_bytes),
                cluster,
                align,
                p.volume_label,
                flag_str
            );
        }
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars && max_chars > 3 {
        out.truncate(
            out.char_indices()
                .nth(max_chars - 3)
                .map(|(i, _)| i)
                .unwrap_or(0),
        );
        out.push_str("...");
    }
    out
}
