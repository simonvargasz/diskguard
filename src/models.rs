use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const BYTES_PER_GB: f64 = 1024.0 * 1024.0 * 1024.0;
pub const BYTES_PER_MB: u64 = 1024 * 1024;

pub fn bytes_to_gb(bytes: u64) -> f64 {
    bytes as f64 / BYTES_PER_GB
}

#[allow(dead_code)]
pub fn round_gb(bytes: u64) -> f64 {
    (bytes_to_gb(bytes) * 100.0).round() / 100.0
}

pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn format_rate_human(bps: u64) -> String {
    if bps == 0 {
        return "0 B/s".to_string();
    }
    format!("{}/s", format_bytes_human(bps))
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum MarginTarget {
    Percent(f64),
    Gigabytes(f64),
}

impl MarginTarget {
    pub fn target_bytes(&self, total_bytes: u64) -> u64 {
        match *self {
            MarginTarget::Percent(pct) => {
                let clamped = pct.clamp(0.0, 100.0);
                ((total_bytes as f64) * (clamped / 100.0)).round() as u64
            }
            MarginTarget::Gigabytes(gb) => {
                let raw = (gb.max(0.0) * BYTES_PER_GB).round() as u64;
                raw.min(total_bytes)
            }
        }
    }

    pub fn display_label(&self) -> String {
        match *self {
            MarginTarget::Percent(p) => {
                if (p.fract()).abs() < 0.01 {
                    format!("{:.0}%", p)
                } else {
                    format!("{:.1}%", p)
                }
            }
            MarginTarget::Gigabytes(g) => {
                if (g.fract()).abs() < 0.01 {
                    format!("{:.0} GB", g)
                } else {
                    format!("{:.1} GB", g)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarginHealth {
    Healthy,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskStatus {
    pub mount: String,
    pub name: String,
    pub ssd_model: Option<String>,
    pub file_system: String,
    pub is_removable: bool,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub used_pct: f64,
    pub free_pct: f64,
    pub margin_target: MarginTarget,
    pub target_free_bytes: u64,
    pub deficit_bytes: u64,
    pub health: MarginHealth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemCategory {
    Game,
    Program,
    Container,
    Cache,
    Temp,
    Trash,
    AppData,
    Personal,
    System,
    Other,
}

/// Neutral classification of an entry by technical nature.
/// Note: `Protected` marks read-only OS/critical locations that DiskGuard itself refuses to touch;
/// all other kinds still require explicit user or agent criteria before deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Cache,
    Temp,
    Trash,
    Residual,
    VirtualDisk,
    Protected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CleanMethod {
    DeleteContents,
    DeletePath,
    EmptyTrash,
    Command { program: String, args: Vec<String> },
    ManualOnly { instructions: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteStats {
    pub file_count: u64,
    pub oldest_mtime: Option<String>,
    pub newest_mtime: Option<String>,
    #[serde(default)]
    pub bytes_last_24h: u64,
    #[serde(default)]
    pub files_last_24h: u64,
    pub bytes_last_7d: u64,
    pub bytes_last_30d: u64,
    pub files_last_7d: u64,
    pub files_last_30d: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanItem {
    pub id: String,
    pub name: String,
    pub bucket: String,
    pub category: ItemCategory,
    pub path: PathBuf,
    pub bytes: u64,
    pub is_file: bool,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub source: String,
    pub category: ItemCategory,
    pub path: PathBuf,
    pub bytes: u64,
    pub reported_bytes: Option<u64>,
    pub is_unmanifested: bool,
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledSoftwareEntry {
    pub name: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_location: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheEntry {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub kind: EntryKind,
    pub clean_method: CleanMethod,
    pub description: String,
    pub notes: Option<String>,
    pub write_stats: Option<WriteStats>,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategorySummary {
    pub category: ItemCategory,
    pub bytes: u64,
    pub pct_of_disk: f64,
    pub item_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullSnapshot {
    pub generated_at: String,
    pub scan_duration_ms: u64,
    pub disk: DiskStatus,
    pub min_scan_mb: u64,
    pub scan_items: Vec<ScanItem>,
    pub scan_total_bytes: u64,
    pub above_threshold_bytes: u64,
    pub apps: Vec<AppEntry>,
    pub apps_total_bytes: u64,
    pub caches: Vec<CacheEntry>,
    pub caches_total_bytes: u64,
    pub temp_total_bytes: u64,
    pub trash_total_bytes: u64,
    pub categories: Vec<CategorySummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderRelation {
    OpenHandle,
    Executable,
    WorkingDir,
    CommandArg,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessActivity {
    pub pid: u32,
    pub name: String,
    pub service_name: Option<String>,
    pub exe_path: Option<PathBuf>,
    pub write_bps: u64,
    pub read_bps: u64,
    pub session_written_bytes: u64,
    pub total_written_bytes: u64,
    pub total_read_bytes: u64,
    pub relation: Option<FolderRelation>,
    pub matched_folder_label: Option<String>,
    pub matched_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskIoSample {
    pub timestamp: String,
    pub write_bps: u64,
    pub read_bps: u64,
    pub active_writers: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderIoSample {
    pub timestamp: String,
    pub write_bps: u64,
    pub read_bps: u64,
    pub active_procs: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivitySnapshot {
    pub generated_at: String,
    pub sample_interval_ms: u64,
    pub focus_path: Option<PathBuf>,
    pub total_write_bps: u64,
    pub total_read_bps: u64,
    pub active_writers: usize,
    #[serde(default)]
    pub active_readers: usize,
    pub linked_count: usize,
    pub processes: Vec<ProcessActivity>,
    pub history: Vec<DiskIoSample>,
    #[serde(default)]
    pub folder_history: std::collections::HashMap<String, Vec<FolderIoSample>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BusType {
    Nvme,
    Sata,
    Usb,
    Sd,
    Scsi,
    Virtual,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Ssd,
    Hdd,
    Removable,
    Virtual,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartitionStyle {
    Gpt,
    Mbr,
    Raw,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartStatus {
    Healthy,
    Warning,
    Critical,
    Unsupported,
    RequiresElevation,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartHealth {
    pub status: SmartStatus,
    pub temperature_c: Option<i16>,
    pub wear_pct: Option<u8>,
    pub power_on_hours: Option<u64>,
    pub source: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartitionDiag {
    pub id: String,
    pub disk_id: String,
    pub mount: Option<String>,
    pub volume_label: String,
    pub device_path: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub cluster_bytes: Option<u32>,
    pub sector_bytes: Option<u32>,
    pub offset_bytes: Option<u64>,
    pub aligned_4k: Option<bool>,
    pub partition_number: Option<u32>,
    pub partition_style: PartitionStyle,
    pub is_removable: bool,
    pub is_read_only: bool,
    pub is_boot_or_system: bool,
    pub volume_serial: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicalDiskDiag {
    pub id: String,
    pub device_path: String,
    pub model: String,
    pub vendor: Option<String>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    pub bus_type: BusType,
    pub media_kind: MediaKind,
    pub partition_style: PartitionStyle,
    pub size_bytes: u64,
    pub logical_sector_bytes: Option<u32>,
    pub physical_sector_bytes: Option<u32>,
    pub trim_supported: Option<bool>,
    pub is_removable: bool,
    pub is_read_only: bool,
    pub smart: SmartHealth,
    pub partitions: Vec<PartitionDiag>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickBenchResult {
    pub mount: String,
    pub test_size_mb: u32,
    pub seq_write_mb_s: f64,
    pub seq_read_mb_s: f64,
    pub write_ms: u64,
    pub read_ms: u64,
    pub cleaned_up: bool,
    pub tested_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsSnapshot {
    pub generated_at: String,
    pub host_os: String,
    pub disk_count: usize,
    pub partition_count: usize,
    pub usb_count: usize,
    pub disks: Vec<PhysicalDiskDiag>,
}
