pub mod linux;
pub mod windows;

use crate::models::{
    AppEntry, CacheEntry, CategorySummary, DiskStatus, EntryKind, FullSnapshot,
    InstalledSoftwareEntry, ItemCategory, MarginHealth, MarginTarget, ScanItem, BYTES_PER_MB,
};
use crate::scanner::{dir_size_bytes, scan_buckets_dedup, ScanBucket};
use anyhow::{anyhow, Result};
use chrono::{DateTime, Local, NaiveDate};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Instant;

pub trait PlatformAdapter: Send + Sync {
    fn list_disks(&self, margin_target: MarginTarget) -> Vec<DiskStatus>;
    fn scan_buckets(&self, disk_mount: &str) -> Vec<ScanBucket>;
    fn classify_scan_item(
        &self,
        bucket: &ScanBucket,
        name: &str,
        path: &Path,
        is_file: bool,
    ) -> (ItemCategory, EntryKind);
    fn discover_apps(&self, disk_mount: &str) -> Vec<AppEntry>;
    fn discover_installed_software(&self, disk_mount: &str) -> Vec<InstalledSoftwareEntry>;
    fn quick_watch_paths(&self, disk_mount: &str) -> Vec<(String, PathBuf)>;
    fn discover_caches(&self, disk_mount: &str) -> Vec<CacheEntry>;
    fn protected_prefixes(&self) -> Vec<PathBuf>;
    fn open_in_file_manager(&self, path: &Path) -> Result<()>;
    fn empty_trash(&self) -> Result<u64>;
    fn send_to_trash(&self, path: &Path) -> Result<()>;
    fn install_scheduler(&self, interval_hours: u32) -> Result<String>;
    fn uninstall_scheduler(&self) -> Result<String>;
}

pub fn current_platform() -> Box<dyn PlatformAdapter> {
    #[cfg(windows)]
    {
        Box::new(windows::WindowsPlatform)
    }
    #[cfg(not(windows))]
    {
        Box::new(linux::LinuxPlatform)
    }
}

pub fn evaluate_disk_fields(
    mount: String,
    name: String,
    ssd_model: Option<String>,
    file_system: String,
    is_removable: bool,
    total_bytes: u64,
    free_bytes: u64,
    margin_target: MarginTarget,
) -> DiskStatus {
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    let used_pct = if total_bytes > 0 {
        ((used_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let free_pct = if total_bytes > 0 {
        ((free_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let target_free_bytes = margin_target.target_bytes(total_bytes);
    let deficit_bytes = target_free_bytes.saturating_sub(free_bytes);

    let health = if deficit_bytes == 0 {
        MarginHealth::Healthy
    } else if free_bytes >= target_free_bytes / 2 && free_pct >= 5.0 {
        MarginHealth::Warning
    } else {
        MarginHealth::Critical
    };

    DiskStatus {
        mount,
        name,
        ssd_model,
        file_system,
        is_removable,
        total_bytes,
        used_bytes,
        free_bytes,
        used_pct,
        free_pct,
        margin_target,
        target_free_bytes,
        deficit_bytes,
        health,
    }
}

pub fn select_disk<'a>(disks: &'a [DiskStatus], requested: Option<&str>) -> Result<&'a DiskStatus> {
    if disks.is_empty() {
        return Err(anyhow!("No disks detected"));
    }
    let Some(req) = requested else {
        return Ok(&disks[0]);
    };
    let req_norm = normalize_mount_query(req);
    disks
        .iter()
        .find(|d| {
            let m = normalize_mount_query(&d.mount);
            m == req_norm || m.starts_with(&req_norm)
        })
        .ok_or_else(|| {
            let available: Vec<&str> = disks.iter().map(|d| d.mount.as_str()).collect();
            anyhow!("Disk '{}' not found. Available: {}", req, available.join(", "))
        })
}

pub fn normalize_mount_query(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    #[cfg(windows)]
    {
        let s = s.trim_end_matches(['\\', '/']).trim_end_matches(':');
        format!("{}:\\", s)
    }
    #[cfg(not(windows))]
    {
        if s == "/" {
            "/".to_string()
        } else {
            s.trim_end_matches('/').to_string()
        }
    }
}

pub fn build_full_snapshot(
    adapter: &dyn PlatformAdapter,
    disk_mount: Option<&str>,
    margin_target: MarginTarget,
    min_scan_mb: u64,
    progress_tx: Option<&Sender<String>>,
) -> Result<FullSnapshot> {
    let started = Instant::now();
    let disks = adapter.list_disks(margin_target);
    let disk = select_disk(&disks, disk_mount)?.clone();

    if let Some(tx) = progress_tx {
        let _ = tx.send("Preparing directory scan...".to_string());
    }

    let buckets = adapter.scan_buckets(&disk.mount);
    let min_bytes = min_scan_mb.saturating_mul(BYTES_PER_MB);
    let root_dev = fs::symlink_metadata(&disk.mount)
        .ok()
        .and_then(|m| crate::scanner::device_id(&m));

    let (scan_total_bytes, scan_items) = scan_buckets_dedup(
        &buckets,
        min_bytes,
        root_dev,
        progress_tx,
        &|bucket, name, path, is_file| adapter.classify_scan_item(bucket, name, path, is_file),
    );
    let above_threshold_bytes: u64 = scan_items.iter().map(|i| i.bytes).sum();

    if let Some(tx) = progress_tx {
        let _ = tx.send("Scanning installed programs and games...".to_string());
    }
    let mut apps = adapter.discover_apps(&disk.mount);
    apps.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let apps_total_bytes: u64 = apps.iter().map(|a| a.bytes).sum();

    if let Some(tx) = progress_tx {
        let _ = tx.send("Scanning caches and system paths...".to_string());
    }
    let mut caches = adapter.discover_caches(&disk.mount);
    caches.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));

    let caches_total_bytes: u64 = caches
        .iter()
        .filter(|c| c.kind == EntryKind::Cache)
        .map(|c| c.bytes)
        .sum();
    let temp_total_bytes: u64 = caches
        .iter()
        .filter(|c| c.kind == EntryKind::Temp)
        .map(|c| c.bytes)
        .sum();
    let trash_total_bytes: u64 = caches
        .iter()
        .filter(|c| c.kind == EntryKind::Trash)
        .map(|c| c.bytes)
        .sum();

    let categories = build_category_summaries(disk.total_bytes, &scan_items);

    Ok(FullSnapshot {
        generated_at: Local::now().to_rfc3339(),
        scan_duration_ms: started.elapsed().as_millis() as u64,
        disk,
        min_scan_mb,
        scan_items,
        scan_total_bytes,
        above_threshold_bytes,
        apps,
        apps_total_bytes,
        caches,
        caches_total_bytes,
        temp_total_bytes,
        trash_total_bytes,
        categories,
    })
}

pub fn build_category_summaries(total_disk_bytes: u64, items: &[ScanItem]) -> Vec<CategorySummary> {
    let mut map: HashMap<ItemCategory, (u64, usize)> = HashMap::new();
    for item in items {
        let entry = map.entry(item.category).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(item.bytes);
        entry.1 += 1;
    }

    let mut out: Vec<CategorySummary> = map
        .into_iter()
        .map(|(cat, (bytes, count))| {
            let pct = if total_disk_bytes > 0 {
                ((bytes as f64 / total_disk_bytes as f64) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            CategorySummary {
                category: cat,
                bytes,
                pct_of_disk: pct,
                item_count: count,
            }
        })
        .collect();

    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out
}

/// Shared Steam VDF/ACF discovery for both Windows and Linux.
pub fn parse_steam_library_folders(vdf_path: &Path) -> Vec<PathBuf> {
    let Ok(content) = fs::read_to_string(vdf_path) else {
        return Vec::new();
    };
    let mut libs = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("\"path\"") {
            if let Some(val) = extract_quoted_value(rest) {
                let unescaped = val.replace("\\\\", "\\");
                let p = PathBuf::from(unescaped);
                if p.exists() && !libs.contains(&p) {
                    libs.push(p);
                }
            }
        }
    }
    libs
}

fn extract_quoted_value(s: &str) -> Option<String> {
    let start = s.find('"')?;
    let rest = &s[start + 1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

pub fn format_system_time_iso(t: std::time::SystemTime) -> String {
    let dt: DateTime<Local> = t.into();
    dt.format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn format_unix_epoch_iso(secs: i64) -> Option<String> {
    if secs <= 0 {
        return None;
    }
    let dt = chrono::DateTime::from_timestamp(secs, 0)?.with_timezone(&Local);
    Some(dt.format("%Y-%m-%dT%H:%M:%S").to_string())
}

pub fn path_timestamps(path: &Path) -> (Option<String>, Option<String>) {
    let Ok(meta) = fs::metadata(path) else {
        return (None, None);
    };
    let created = meta.created().ok().map(format_system_time_iso);
    let modified = meta.modified().ok().map(format_system_time_iso);
    (created, modified)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_yyyymmdd_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let formatted = format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8]);
    NaiveDate::parse_from_str(&formatted, "%Y-%m-%d").ok()?;
    Some(formatted)
}

pub fn is_timestamp_within_days(ts: &str, days: u64) -> bool {
    let Some(date_part) = ts.get(0..10) else {
        return false;
    };
    let Ok(date) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") else {
        return false;
    };
    let cutoff = Local::now().date_naive() - chrono::Duration::days(days as i64);
    date >= cutoff
}

#[derive(Debug)]
pub struct SteamManifest {
    pub appid: String,
    pub name: String,
    pub installdir: String,
    pub size_on_disk: u64,
    pub last_updated: Option<String>,
    pub acf_created: Option<String>,
}

pub fn parse_steam_acf(acf_path: &Path) -> Option<SteamManifest> {
    let content = fs::read_to_string(acf_path).ok()?;
    let mut appid = String::new();
    let mut name = String::new();
    let mut installdir = String::new();
    let mut size_on_disk = 0u64;
    let mut last_updated: Option<String> = None;

    for line in content.lines() {
        let t = line.trim();
        if let Some(r) = t.strip_prefix("\"appid\"") {
            if let Some(v) = extract_quoted_value(r) {
                appid = v;
            }
        } else if let Some(r) = t.strip_prefix("\"name\"") {
            if let Some(v) = extract_quoted_value(r) {
                name = v;
            }
        } else if let Some(r) = t.strip_prefix("\"installdir\"") {
            if let Some(v) = extract_quoted_value(r) {
                installdir = v;
            }
        } else if let Some(r) = t.strip_prefix("\"SizeOnDisk\"") {
            if let Some(v) = extract_quoted_value(r) {
                size_on_disk = v.parse().unwrap_or(0);
            }
        } else if let Some(r) = t.strip_prefix("\"LastUpdated\"") {
            if let Some(v) = extract_quoted_value(r) {
                if let Ok(secs) = v.parse::<i64>() {
                    last_updated = format_unix_epoch_iso(secs);
                }
            }
        }
    }

    if installdir.is_empty() {
        return None;
    }
    let (acf_created, _) = path_timestamps(acf_path);
    Some(SteamManifest {
        appid,
        name: if name.is_empty() {
            installdir.clone()
        } else {
            name
        },
        installdir,
        size_on_disk,
        last_updated,
        acf_created,
    })
}

pub fn discover_steam_apps_in_libraries(
    steam_libs: &[PathBuf],
    disk_mount_filter: &str,
) -> Vec<AppEntry> {
    let mut apps = Vec::new();
    let filter_norm = normalize_mount_query(disk_mount_filter);

    for lib in steam_libs {
        let lib_str = lib.to_string_lossy().to_ascii_lowercase();
        #[cfg(windows)]
        if !lib_str.starts_with(&filter_norm) {
            continue;
        }
        #[cfg(not(windows))]
        let _ = (&lib_str, &filter_norm);

        let steamapps = lib.join("steamapps");
        if !steamapps.exists() {
            continue;
        }

        let mut manifests_by_dir: HashMap<String, SteamManifest> = HashMap::new();
        if let Ok(rd) = fs::read_dir(&steamapps) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                    if let Some(m) = parse_steam_acf(&entry.path()) {
                        manifests_by_dir.insert(m.installdir.to_ascii_lowercase(), m);
                    }
                }
            }
        }

        let common = steamapps.join("common");
        if let Ok(rd) = fs::read_dir(&common) {
            let candidates: Vec<(String, PathBuf)> = rd
                .flatten()
                .filter_map(|entry| {
                    let p = entry.path();
                    if p.is_dir() {
                        Some((entry.file_name().to_string_lossy().into_owned(), p))
                    } else {
                        None
                    }
                })
                .collect();

            let found: Vec<AppEntry> = candidates
                .into_par_iter()
                .filter_map(|(dir_name, p)| {
                    let key = dir_name.to_ascii_lowercase();
                    let bytes = dir_size_bytes(&p);
                    let (dir_created, dir_modified) = path_timestamps(&p);
                    if let Some(m) = manifests_by_dir.get(&key) {
                        Some(AppEntry {
                            id: format!("steam:{}", m.appid),
                            name: m.name.clone(),
                            source: "Steam".to_string(),
                            category: ItemCategory::Game,
                            path: p,
                            bytes,
                            reported_bytes: Some(m.size_on_disk),
                            is_unmanifested: false,
                            note: None,
                            version: None,
                            publisher: None,
                            installed_at: dir_created
                                .or_else(|| m.acf_created.clone())
                                .or_else(|| m.last_updated.clone()),
                            last_modified_at: m.last_updated.clone().or(dir_modified),
                        })
                    } else {
                        let is_shared =
                            key.contains("steamworks") || key.contains("redistributables");
                        if !is_shared && bytes >= 25 * BYTES_PER_MB {
                            Some(AppEntry {
                                id: format!("steam_unmanifested:{}", key.replace(' ', "_")),
                                name: format!("{} (unmanifested)", dir_name),
                                source: "Steam".to_string(),
                                category: ItemCategory::Game,
                                path: p,
                                bytes,
                                reported_bytes: None,
                                is_unmanifested: true,
                                note: Some(
                                    "Directory in steamapps/common without an active .acf manifest.".to_string(),
                                ),
                                version: None,
                                publisher: None,
                                installed_at: dir_created,
                                last_modified_at: dir_modified,
                            })
                        } else {
                            None
                        }
                    }
                })
                .collect();

            apps.extend(found);
        }
    }

    apps
}

/// Fast scanner for Steam `common` directories without an active `.acf` manifest.
pub fn discover_steam_unmanifested_in_libraries(
    steam_libs: &[PathBuf],
    disk_mount_filter: &str,
) -> Vec<AppEntry> {
    let mut unmanifested = Vec::new();
    let filter_norm = normalize_mount_query(disk_mount_filter);

    for lib in steam_libs {
        let lib_str = lib.to_string_lossy().to_ascii_lowercase();
        #[cfg(windows)]
        if !lib_str.starts_with(&filter_norm) {
            continue;
        }
        #[cfg(not(windows))]
        let _ = (&lib_str, &filter_norm);

        let steamapps = lib.join("steamapps");
        if !steamapps.exists() {
            continue;
        }

        let mut known_dirs: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Ok(rd) = fs::read_dir(&steamapps) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                    if let Some(m) = parse_steam_acf(&entry.path()) {
                        known_dirs.insert(m.installdir.to_ascii_lowercase());
                    }
                }
            }
        }

        let common = steamapps.join("common");
        if let Ok(rd) = fs::read_dir(&common) {
            let candidates: Vec<(String, PathBuf)> = rd
                .flatten()
                .filter_map(|entry| {
                    let p = entry.path();
                    if !p.is_dir() {
                        return None;
                    }
                    let dir_name = entry.file_name().to_string_lossy().into_owned();
                    let key = dir_name.to_ascii_lowercase();
                    let is_shared = key.contains("steamworks") || key.contains("redistributables");
                    if !is_shared && !known_dirs.contains(&key) {
                        Some((dir_name, p))
                    } else {
                        None
                    }
                })
                .collect();

            let found: Vec<AppEntry> = candidates
                .into_par_iter()
                .filter_map(|(dir_name, p)| {
                    let key = dir_name.to_ascii_lowercase();
                    let bytes = dir_size_bytes(&p);
                    if bytes >= 25 * BYTES_PER_MB {
                        let (dir_created, dir_modified) = path_timestamps(&p);
                        Some(AppEntry {
                            id: format!("steam_unmanifested:{}", key.replace(' ', "_")),
                            name: format!("{} (unmanifested)", dir_name),
                            source: "Steam".to_string(),
                            category: ItemCategory::Game,
                            path: p,
                            bytes,
                            reported_bytes: None,
                            is_unmanifested: true,
                            note: Some(
                                "Directory in steamapps/common without an active .acf manifest.".to_string(),
                            ),
                            version: None,
                            publisher: None,
                            installed_at: dir_created,
                            last_modified_at: dir_modified,
                        })
                    } else {
                        None
                    }
                })
                .collect();

            unmanifested.extend(found);
        }
    }

    unmanifested
}

/// Fast metadata-only reader for Steam `.acf` manifests (zero directory traversal).
pub fn discover_steam_installed_software(steam_libs: &[PathBuf]) -> Vec<InstalledSoftwareEntry> {
    let mut out = Vec::new();
    for lib in steam_libs {
        let steamapps = lib.join("steamapps");
        let Ok(rd) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            if let Some(m) = parse_steam_acf(&entry.path()) {
                let install_dir = steamapps.join("common").join(&m.installdir);
                let (dir_created, _) = path_timestamps(&install_dir);
                out.push(InstalledSoftwareEntry {
                    name: m.name,
                    source: "Steam".into(),
                    version: None,
                    publisher: None,
                    installed_at: dir_created.or(m.acf_created).or(m.last_updated),
                    install_location: install_dir.exists().then_some(install_dir),
                    estimated_bytes: (m.size_on_disk > 0).then_some(m.size_on_disk),
                });
            }
        }
    }
    out
}

pub fn filter_and_sort_apps(
    apps: &mut Vec<AppEntry>,
    sort_by: &str,
    recent_days: Option<u64>,
    limit: Option<usize>,
) {
    if let Some(days) = recent_days {
        apps.retain(|a| {
            a.installed_at
                .as_deref()
                .map(|ts| is_timestamp_within_days(ts, days))
                .unwrap_or(false)
                || a.last_modified_at
                    .as_deref()
                    .map(|ts| is_timestamp_within_days(ts, days))
                    .unwrap_or(false)
        });
    }
    match sort_by {
        "installed_at" | "installed" => {
            apps.sort_by(|a, b| {
                b.installed_at
                    .as_deref()
                    .unwrap_or("")
                    .cmp(a.installed_at.as_deref().unwrap_or(""))
                    .then_with(|| b.bytes.cmp(&a.bytes))
            });
        }
        "modified_at" | "modified" => {
            apps.sort_by(|a, b| {
                b.last_modified_at
                    .as_deref()
                    .unwrap_or("")
                    .cmp(a.last_modified_at.as_deref().unwrap_or(""))
                    .then_with(|| b.bytes.cmp(&a.bytes))
            });
        }
        "name" => {
            apps.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        }
        _ => {
            apps.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        }
    }
    if let Some(lim) = limit {
        apps.truncate(lim.max(1));
    }
}

pub fn filter_installed_software(
    mut items: Vec<InstalledSoftwareEntry>,
    recent_days: Option<u64>,
    query: Option<&str>,
    limit: usize,
) -> Vec<InstalledSoftwareEntry> {
    if let Some(days) = recent_days {
        items.retain(|s| {
            s.installed_at
                .as_deref()
                .map(|ts| is_timestamp_within_days(ts, days))
                .unwrap_or(false)
        });
    }
    if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
        let ql = q.to_ascii_lowercase();
        items.retain(|s| {
            s.name.to_ascii_lowercase().contains(&ql)
                || s.source.to_ascii_lowercase().contains(&ql)
                || s.publisher
                    .as_deref()
                    .map(|p| p.to_ascii_lowercase().contains(&ql))
                    .unwrap_or(false)
        });
    }
    items.truncate(limit.clamp(1, 500));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_acf_parser_reads_manifest_fields() {
        let dir = std::env::temp_dir().join(format!("diskguard_acf_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let acf = dir.join("appmanifest_236390.acf");
        fs::write(
            &acf,
            r#"
"AppState"
{
	"appid"		"236390"
	"name"		"War Thunder"
	"installdir"		"War Thunder"
	"SizeOnDisk"		"96253756258"
	"LastUpdated"		"1733000000"
}
"#,
        )
        .unwrap();

        let parsed = parse_steam_acf(&acf).unwrap();
        assert_eq!(parsed.appid, "236390");
        assert_eq!(parsed.name, "War Thunder");
        assert_eq!(parsed.installdir, "War Thunder");
        assert_eq!(parsed.size_on_disk, 96253756258);
        assert!(parsed.last_updated.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_yyyymmdd_and_within_days_work() {
        assert_eq!(parse_yyyymmdd_date("20261203").as_deref(), Some("2026-12-03"));
        assert_eq!(parse_yyyymmdd_date("20261301"), None);
        assert_eq!(parse_yyyymmdd_date("bad"), None);

        let today = Local::now().format("%Y-%m-%dT12:00:00").to_string();
        assert!(is_timestamp_within_days(&today, 1));
        assert!(!is_timestamp_within_days("1999-01-01", 30));
    }
}
