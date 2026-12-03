use crate::cleaner::{normalize_for_compare, CleanReport, DeleteMode};
use crate::config::Config;
use crate::diagnostics::is_usb_or_removable_disk;
use crate::history::{col_to_sample_index, FolderDailyTimeline, PersistedHistoryEntry};
use crate::i18n::{
    bus_label, cache_description, category_label, media_label, partition_style_label,
    relation_label, smart_status_label, tr, Language,
};
use crate::models::{
    format_bytes_human, format_rate_human, ActivitySnapshot, AppEntry, CacheEntry, CleanMethod,
    DiagnosticsSnapshot, DiskStatus, EntryKind, FolderRelation, FullSnapshot, ProcessActivity,
    QuickBenchResult, ScanItem, WriteStats, BYTES_PER_MB,
};
use crate::tui::theme::{ease_out_cubic, ThemeMode, ThemePalette};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Apps,
    Caches,
    Explorer,
    Activity,
    Diagnostics,
    History,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Overview,
        Tab::Apps,
        Tab::Caches,
        Tab::Explorer,
        Tab::Activity,
        Tab::Diagnostics,
        Tab::History,
    ];

    pub fn label(&self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            Tab::Overview => s.tab_overview,
            Tab::Apps => s.tab_apps,
            Tab::Caches => s.tab_caches,
            Tab::Explorer => s.tab_explorer,
            Tab::Activity => s.tab_activity,
            Tab::Diagnostics => s.tab_diagnostics,
            Tab::History => s.tab_history,
        }
    }

    pub fn short_label(&self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            Tab::Overview => s.tab_overview_short,
            Tab::Apps => s.tab_apps_short,
            Tab::Caches => s.tab_caches_short,
            Tab::Explorer => s.tab_explorer_short,
            Tab::Activity => s.tab_activity_short,
            Tab::Diagnostics => s.tab_diagnostics_short,
            Tab::History => s.tab_history_short,
        }
    }

    pub fn micro_label(&self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::En, Tab::Overview) => "1.Ov",
            (Language::En, Tab::Apps) => "2.Pr",
            (Language::En, Tab::Caches) => "3.Ca",
            (Language::En, Tab::Explorer) => "4.Ex",
            (Language::En, Tab::Activity) => "5.Ac",
            (Language::En, Tab::Diagnostics) => "6.Dg",
            (Language::En, Tab::History) => "7.Hi",
            (Language::Es, Tab::Overview) => "1.Re",
            (Language::Es, Tab::Apps) => "2.Pr",
            (Language::Es, Tab::Caches) => "3.Ca",
            (Language::Es, Tab::Explorer) => "4.Ex",
            (Language::Es, Tab::Activity) => "5.Ac",
            (Language::Es, Tab::Diagnostics) => "6.Dg",
            (Language::Es, Tab::History) => "7.Hi",
        }
    }

    pub fn next(&self) -> Self {
        match self {
            Tab::Overview => Tab::Apps,
            Tab::Apps => Tab::Caches,
            Tab::Caches => Tab::Explorer,
            Tab::Explorer => Tab::Activity,
            Tab::Activity => Tab::Diagnostics,
            Tab::Diagnostics => Tab::History,
            Tab::History => Tab::Overview,
        }
    }

    pub fn prev(&self) -> Self {
        match self {
            Tab::Overview => Tab::History,
            Tab::Apps => Tab::Overview,
            Tab::Caches => Tab::Apps,
            Tab::Explorer => Tab::Caches,
            Tab::Activity => Tab::Explorer,
            Tab::Diagnostics => Tab::Activity,
            Tab::History => Tab::Diagnostics,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    All,
    Cache,
    Temp,
    Trash,
    Residual,
    Protected,
}

impl KindFilter {
    pub fn next(&self) -> Self {
        match self {
            KindFilter::All => KindFilter::Cache,
            KindFilter::Cache => KindFilter::Temp,
            KindFilter::Temp => KindFilter::Trash,
            KindFilter::Trash => KindFilter::Residual,
            KindFilter::Residual => KindFilter::Protected,
            KindFilter::Protected => KindFilter::All,
        }
    }

    pub fn label(&self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            KindFilter::All => s.filter_all,
            KindFilter::Cache => s.kind_cache,
            KindFilter::Temp => s.kind_temp,
            KindFilter::Trash => s.kind_trash,
            KindFilter::Residual => s.kind_residual,
            KindFilter::Protected => s.kind_protected,
        }
    }

    pub fn matches(&self, k: EntryKind) -> bool {
        match self {
            KindFilter::All => true,
            KindFilter::Cache => k == EntryKind::Cache,
            KindFilter::Temp => k == EntryKind::Temp,
            KindFilter::Trash => k == EntryKind::Trash,
            KindFilter::Residual => k == EntryKind::Residual,
            KindFilter::Protected => k == EntryKind::Protected || k == EntryKind::VirtualDisk,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Size,
    Name,
}

impl SortBy {
    pub fn toggle(&self) -> Self {
        match self {
            SortBy::Size => SortBy::Name,
            SortBy::Name => SortBy::Size,
        }
    }

    pub fn label(&self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            SortBy::Size => s.sort_size,
            SortBy::Name => s.sort_name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityFilter {
    All,
    Linked,
    Writing,
    Folder,
}

impl ActivityFilter {
    pub fn next(&self) -> Self {
        match self {
            ActivityFilter::All => ActivityFilter::Linked,
            ActivityFilter::Linked => ActivityFilter::Writing,
            ActivityFilter::Writing => ActivityFilter::Folder,
            ActivityFilter::Folder => ActivityFilter::All,
        }
    }

    pub fn label(&self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            ActivityFilter::All => s.act_filter_all,
            ActivityFilter::Linked => s.act_filter_linked,
            ActivityFilter::Writing => s.act_filter_writing,
            ActivityFilter::Folder => s.act_filter_folder,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivitySort {
    WriteRate,
    ReadRate,
    TotalWritten,
    Name,
}

impl ActivitySort {
    pub fn next(&self) -> Self {
        match self {
            ActivitySort::WriteRate => ActivitySort::ReadRate,
            ActivitySort::ReadRate => ActivitySort::TotalWritten,
            ActivitySort::TotalWritten => ActivitySort::Name,
            ActivitySort::Name => ActivitySort::WriteRate,
        }
    }

    pub fn label(&self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            ActivitySort::WriteRate => s.act_sort_write,
            ActivitySort::ReadRate => s.act_sort_read,
            ActivitySort::TotalWritten => s.act_sort_total,
            ActivitySort::Name => s.act_sort_name,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Modal {
    None,
    MarginSettings {
        input: String,
        error: Option<String>,
    },
    ConfirmClean {
        items: Vec<CacheEntry>,
        mode: DeleteMode,
        focus_cancel: bool,
    },
    Help,
    CleanResult {
        report: CleanReport,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitAction {
    Quit,
    Rescan,
    OpenMarginModal,
    ToggleLanguage,
    CycleTheme,
    ToggleDetailOverlay,
    OpenHelpModal,
    CloseModal,
    SelectDisk(usize),
    SelectTab(Tab),
    GoToCaches,
    ClearSelection,
    SelectRow(usize),
    ToggleCheckbox(String),
    SetMinMb(u64),
    CycleKindFilter,
    ToggleSort,
    FocusSearch,
    ClearSearch,
    OpenSelectedFolder,
    DeleteSingleSelected,
    DeleteCheckedSelection,
    SetMarginPreset(&'static str),
    SaveMarginModal,
    SetConfirmDeleteMode(DeleteMode),
    ConfirmExecuteClean,
    CycleActivityFilter,
    CycleActivitySort,
    ToggleActivityPause,
    InspectSelectedFolderTasks,
    ClearActivityFolderFocus,
    CycleDiagFilter,
    RefreshDiagnostics,
    RunQuickBench,
    ToggleHistoryMode,
    CycleHistorySeries,
    CycleHistoryZoom,
    ToggleHistoryCompareDisk,
    ScrubHistoryChart,
    ResetHistoryCursor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryMode {
    LiveIo,
    Daily30d,
}

impl HistoryMode {
    pub fn toggle(self) -> Self {
        match self {
            HistoryMode::LiveIo => HistoryMode::Daily30d,
            HistoryMode::Daily30d => HistoryMode::LiveIo,
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            HistoryMode::LiveIo => s.hist_mode_live,
            HistoryMode::Daily30d => s.hist_mode_daily,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistorySeries {
    Both,
    WriteOnly,
    ReadOnly,
}

impl HistorySeries {
    pub fn next(self) -> Self {
        match self {
            HistorySeries::Both => HistorySeries::WriteOnly,
            HistorySeries::WriteOnly => HistorySeries::ReadOnly,
            HistorySeries::ReadOnly => HistorySeries::Both,
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            HistorySeries::Both => s.hist_series_both,
            HistorySeries::WriteOnly => s.hist_series_write,
            HistorySeries::ReadOnly => s.hist_series_read,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryZoom {
    Sec30,
    Sec60,
    Sec120,
    All,
}

impl HistoryZoom {
    pub fn next(self) -> Self {
        match self {
            HistoryZoom::Sec30 => HistoryZoom::Sec60,
            HistoryZoom::Sec60 => HistoryZoom::Sec120,
            HistoryZoom::Sec120 => HistoryZoom::All,
            HistoryZoom::All => HistoryZoom::Sec30,
        }
    }

    pub fn zoom_in(self) -> Self {
        match self {
            HistoryZoom::All => HistoryZoom::Sec120,
            HistoryZoom::Sec120 => HistoryZoom::Sec60,
            HistoryZoom::Sec60 | HistoryZoom::Sec30 => HistoryZoom::Sec30,
        }
    }

    pub fn zoom_out(self) -> Self {
        match self {
            HistoryZoom::Sec30 => HistoryZoom::Sec60,
            HistoryZoom::Sec60 => HistoryZoom::Sec120,
            HistoryZoom::Sec120 | HistoryZoom::All => HistoryZoom::All,
        }
    }

    pub fn max_points(self) -> Option<usize> {
        match self {
            HistoryZoom::Sec30 => Some(30),
            HistoryZoom::Sec60 => Some(60),
            HistoryZoom::Sec120 => Some(120),
            HistoryZoom::All => None,
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            HistoryZoom::Sec30 => "30s",
            HistoryZoom::Sec60 => "60s",
            HistoryZoom::Sec120 => "120s",
            HistoryZoom::All => s.hist_zoom_all,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HistoryTarget {
    pub key: String,
    pub label: String,
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub is_total: bool,
    pub live_write_bps: u64,
    pub live_read_bps: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagFilter {
    All,
    Internal,
    Usb,
}

impl DiagFilter {
    pub fn next(&self) -> Self {
        match self {
            DiagFilter::All => DiagFilter::Internal,
            DiagFilter::Internal => DiagFilter::Usb,
            DiagFilter::Usb => DiagFilter::All,
        }
    }

    pub fn label(&self, lang: Language) -> &'static str {
        let s = tr(lang);
        match self {
            DiagFilter::All => s.diag_filter_all,
            DiagFilter::Internal => s.diag_filter_internal,
            DiagFilter::Usb => s.diag_filter_usb,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagRow {
    Disk(usize),
    Partition { disk_idx: usize, part_idx: usize },
}

#[derive(Debug, Clone)]
pub struct ItemDetail {
    #[allow(dead_code)]
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub kind: Option<EntryKind>,
    pub description: String,
    pub notes: Option<String>,
    pub write_stats: Option<WriteStats>,
    pub can_delete_directly: bool,
    pub clean_entry: Option<CacheEntry>,
    pub bench_mount: Option<String>,
}

pub enum WorkerMsg {
    Progress(String),
    SnapshotReady(Result<FullSnapshot, String>),
    CleanFinished(CleanReport, Option<FullSnapshot>),
    ActivityUpdate(ActivitySnapshot),
    DiagnosticsReady(DiagnosticsSnapshot, Vec<DiskStatus>),
    BenchFinished(Result<QuickBenchResult, String>),
    FolderTimelineReady(FolderDailyTimeline),
    PersistedHistoryLoaded(Vec<PersistedHistoryEntry>),
}

pub struct AppState {
    pub config: Config,
    pub lang: Language,
    pub theme: ThemeMode,
    pub reduce_motion: bool,
    pub disks: Vec<DiskStatus>,
    pub disk_index: usize,
    pub tab: Tab,
    pub selected_row: usize,
    pub scroll_offset: usize,
    pub list_viewport_height: usize,
    pub checked_ids: HashSet<String>,
    pub min_mb_filter: u64,
    pub kind_filter: KindFilter,
    pub sort_by: SortBy,
    pub search_query: String,
    pub search_focused: bool,
    pub detail_overlay_open: bool,
    pub modal: Modal,
    pub is_scanning: bool,
    pub is_cleaning: bool,
    pub scan_status_msg: String,
    pub status_toast: Option<String>,
    pub toast_ticks: usize,
    pub snapshot: Option<FullSnapshot>,
    pub activity: Option<ActivitySnapshot>,
    pub activity_filter: ActivityFilter,
    pub activity_sort: ActivitySort,
    pub activity_paused: bool,
    pub activity_focus_path: Option<PathBuf>,
    pub diagnostics: Option<DiagnosticsSnapshot>,
    pub diag_filter: DiagFilter,
    pub is_diag_loading: bool,
    pub is_benching: bool,
    pub bench_results: HashMap<String, QuickBenchResult>,
    pub history_mode: HistoryMode,
    pub history_series: HistorySeries,
    pub history_zoom: HistoryZoom,
    pub history_compare_disk: bool,
    pub history_cursor: Option<usize>,
    pub history_plot_rect: Option<Rect>,
    pub history_visible_len: usize,
    pub folder_timelines: HashMap<String, FolderDailyTimeline>,
    pub loading_timeline_key: Option<String>,
    pub persisted_history: Vec<PersistedHistoryEntry>,
    pub hit_map: Vec<(Rect, HitAction)>,
    pub tick: usize,
    pub anim_progress: f32,
    pub last_area: Rect,
    pub last_click: Option<(Instant, usize)>,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(config: Config, disks: Vec<DiskStatus>, initial_disk_index: usize) -> Self {
        let min_mb = config.min_scan_mb;
        let lang = config.language;
        let theme = config.theme;
        let reduce_motion = config.reduce_motion;
        let s = tr(lang);
        Self {
            config,
            lang,
            theme,
            reduce_motion,
            disks,
            disk_index: initial_disk_index,
            tab: Tab::Overview,
            selected_row: 0,
            scroll_offset: 0,
            list_viewport_height: 16,
            checked_ids: HashSet::new(),
            min_mb_filter: min_mb,
            kind_filter: KindFilter::All,
            sort_by: SortBy::Size,
            search_query: String::new(),
            search_focused: false,
            detail_overlay_open: false,
            modal: Modal::None,
            is_scanning: true,
            is_cleaning: false,
            scan_status_msg: s.scanning.to_string(),
            status_toast: None,
            toast_ticks: 0,
            snapshot: None,
            activity: None,
            activity_filter: ActivityFilter::All,
            activity_sort: ActivitySort::WriteRate,
            activity_paused: false,
            activity_focus_path: None,
            diagnostics: None,
            diag_filter: DiagFilter::All,
            is_diag_loading: true,
            is_benching: false,
            bench_results: HashMap::new(),
            history_mode: HistoryMode::LiveIo,
            history_series: HistorySeries::Both,
            history_zoom: HistoryZoom::Sec60,
            history_compare_disk: true,
            history_cursor: None,
            history_plot_rect: None,
            history_visible_len: 0,
            folder_timelines: HashMap::new(),
            loading_timeline_key: None,
            persisted_history: Vec::new(),
            hit_map: Vec::new(),
            tick: 0,
            anim_progress: if reduce_motion { 1.0 } else { 0.0 },
            last_area: Rect::default(),
            last_click: None,
            should_quit: false,
        }
    }

    pub fn palette(&self) -> ThemePalette {
        ThemePalette::from_mode(self.theme)
    }

    pub fn reset_bar_anim(&mut self) {
        self.anim_progress = if self.reduce_motion { 1.0 } else { 0.0 };
    }

    pub fn bar_anim_factor(&self) -> f32 {
        if self.reduce_motion {
            1.0
        } else {
            ease_out_cubic(self.anim_progress)
        }
    }

    pub fn shimmer_phase(&self) -> Option<f32> {
        if (self.is_scanning || self.is_cleaning) && !self.reduce_motion {
            Some(((self.tick % 24) as f32) / 23.0)
        } else {
            None
        }
    }

    pub fn set_toast(&mut self, msg: String) {
        self.status_toast = Some(msg);
        self.toast_ticks = 70;
    }

    pub fn advance_frame(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        if !self.reduce_motion && self.anim_progress < 1.0 {
            self.anim_progress = (self.anim_progress + 0.12).min(1.0);
        }
        if self.toast_ticks > 0 {
            self.toast_ticks -= 1;
            if self.toast_ticks == 0 {
                self.status_toast = None;
            }
        }
    }

    pub fn active_disk(&self) -> Option<&DiskStatus> {
        self.snapshot
            .as_ref()
            .map(|s| &s.disk)
            .or_else(|| self.disks.get(self.disk_index))
    }

    pub fn spinner_char(&self) -> &'static str {
        const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
        FRAMES[self.tick % FRAMES.len()]
    }

    pub fn filtered_apps(&self) -> Vec<&AppEntry> {
        let Some(ref snap) = self.snapshot else {
            return Vec::new();
        };
        let q = self.search_query.trim().to_ascii_lowercase();
        let mut out: Vec<&AppEntry> = snap
            .apps
            .iter()
            .filter(|a| {
                if q.is_empty() {
                    true
                } else {
                    a.name.to_ascii_lowercase().contains(&q)
                        || a.source.to_ascii_lowercase().contains(&q)
                        || a.path.to_string_lossy().to_ascii_lowercase().contains(&q)
                }
            })
            .collect();
        match self.sort_by {
            SortBy::Size => out.sort_by(|a, b| b.bytes.cmp(&a.bytes)),
            SortBy::Name => out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        }
        out
    }

    pub fn filtered_caches(&self) -> Vec<&CacheEntry> {
        let Some(ref snap) = self.snapshot else {
            return Vec::new();
        };
        let q = self.search_query.trim().to_ascii_lowercase();
        let mut out: Vec<&CacheEntry> = snap
            .caches
            .iter()
            .filter(|c| {
                if !self.kind_filter.matches(c.kind) {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    c.name.to_ascii_lowercase().contains(&q)
                        || c.path.to_string_lossy().to_ascii_lowercase().contains(&q)
                }
            })
            .collect();
        match self.sort_by {
            SortBy::Size => out.sort_by(|a, b| b.bytes.cmp(&a.bytes)),
            SortBy::Name => out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        }
        out
    }

    pub fn filtered_explorer(&self) -> Vec<&ScanItem> {
        let Some(ref snap) = self.snapshot else {
            return Vec::new();
        };
        let q = self.search_query.trim().to_ascii_lowercase();
        let min_bytes = self.min_mb_filter.saturating_mul(BYTES_PER_MB);
        let mut out: Vec<&ScanItem> = snap
            .scan_items
            .iter()
            .filter(|i| {
                if i.bytes < min_bytes {
                    return false;
                }
                if !self.kind_filter.matches(i.kind) {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    i.name.to_ascii_lowercase().contains(&q)
                        || i.bucket.to_ascii_lowercase().contains(&q)
                        || i.path.to_string_lossy().to_ascii_lowercase().contains(&q)
                }
            })
            .collect();
        match self.sort_by {
            SortBy::Size => out.sort_by(|a, b| b.bytes.cmp(&a.bytes)),
            SortBy::Name => out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        }
        out
    }

    pub fn filtered_activity(&self) -> Vec<&ProcessActivity> {
        let Some(ref act) = self.activity else {
            return Vec::new();
        };
        let q = self.search_query.trim().to_ascii_lowercase();
        let focus_norm = self
            .activity_focus_path
            .as_ref()
            .map(|p| normalize_for_compare(p));
        let snap_focus_norm = act.focus_path.as_ref().map(|p| normalize_for_compare(p));

        let mut out: Vec<&ProcessActivity> = act
            .processes
            .iter()
            .filter(|p| {
                let filter_ok = match self.activity_filter {
                    ActivityFilter::All => true,
                    ActivityFilter::Linked => p.relation.is_some(),
                    ActivityFilter::Writing => p.write_bps > 0 || p.read_bps > 0,
                    ActivityFilter::Folder => {
                        if let Some(ref fnorm) = focus_norm {
                            process_matches_folder_norm(p, fnorm, snap_focus_norm.as_deref())
                        } else {
                            p.relation.is_some()
                        }
                    }
                };
                if !filter_ok {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    p.name.to_ascii_lowercase().contains(&q)
                        || p.pid.to_string().contains(&q)
                        || p.service_name
                            .as_ref()
                            .map(|s| s.to_ascii_lowercase().contains(&q))
                            .unwrap_or(false)
                        || p.matched_folder_label
                            .as_ref()
                            .map(|l| l.to_ascii_lowercase().contains(&q))
                            .unwrap_or(false)
                        || p.matched_path
                            .as_ref()
                            .map(|mp| mp.to_string_lossy().to_ascii_lowercase().contains(&q))
                            .unwrap_or(false)
                        || p.exe_path
                            .as_ref()
                            .map(|ep| ep.to_string_lossy().to_ascii_lowercase().contains(&q))
                            .unwrap_or(false)
                }
            })
            .collect();

        match self.activity_sort {
            ActivitySort::WriteRate => out.sort_by(|a, b| {
                b.write_bps
                    .cmp(&a.write_bps)
                    .then_with(|| b.read_bps.cmp(&a.read_bps))
                    .then_with(|| b.total_written_bytes.cmp(&a.total_written_bytes))
            }),
            ActivitySort::ReadRate => out.sort_by(|a, b| {
                b.read_bps
                    .cmp(&a.read_bps)
                    .then_with(|| b.write_bps.cmp(&a.write_bps))
            }),
            ActivitySort::TotalWritten => out.sort_by(|a, b| {
                b.total_written_bytes
                    .cmp(&a.total_written_bytes)
                    .then_with(|| b.write_bps.cmp(&a.write_bps))
            }),
            ActivitySort::Name => {
                out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            }
        }
        out
    }

    pub fn processes_for_path(&self, path: &Path) -> Vec<&ProcessActivity> {
        let Some(ref act) = self.activity else {
            return Vec::new();
        };
        let target_norm = normalize_for_compare(path);
        if target_norm.is_empty() {
            return Vec::new();
        }
        let snap_focus_norm = act.focus_path.as_ref().map(|p| normalize_for_compare(p));
        let mut matched: Vec<&ProcessActivity> = act
            .processes
            .iter()
            .filter(|p| process_matches_folder_norm(p, &target_norm, snap_focus_norm.as_deref()))
            .collect();
        matched.sort_by(|a, b| {
            (b.write_bps.saturating_add(b.read_bps))
                .cmp(&(a.write_bps.saturating_add(a.read_bps)))
                .then_with(|| b.session_written_bytes.cmp(&a.session_written_bytes))
                .then_with(|| b.total_written_bytes.cmp(&a.total_written_bytes))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        matched
    }

    pub fn active_io_processes(&self) -> Vec<&ProcessActivity> {
        let Some(ref act) = self.activity else {
            return Vec::new();
        };
        let mut active: Vec<&ProcessActivity> = act
            .processes
            .iter()
            .filter(|p| p.write_bps > 0 || p.read_bps > 0)
            .collect();
        if active.is_empty() {
            active = act
                .processes
                .iter()
                .filter(|p| p.relation.is_some() || p.session_written_bytes > 0)
                .collect();
        }
        active.sort_by(|a, b| {
            (b.write_bps.saturating_add(b.read_bps))
                .cmp(&(a.write_bps.saturating_add(a.read_bps)))
                .then_with(|| b.session_written_bytes.cmp(&a.session_written_bytes))
                .then_with(|| b.total_written_bytes.cmp(&a.total_written_bytes))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        active
    }

    pub fn filtered_diag_rows(&self) -> Vec<DiagRow> {
        let Some(ref diag) = self.diagnostics else {
            return Vec::new();
        };
        let q = self.search_query.trim().to_ascii_lowercase();
        let mut rows = Vec::new();
        for (di, d) in diag.disks.iter().enumerate() {
            let is_usb = is_usb_or_removable_disk(d);
            let filter_ok = match self.diag_filter {
                DiagFilter::All => true,
                DiagFilter::Internal => !is_usb,
                DiagFilter::Usb => is_usb,
            };
            if !filter_ok {
                continue;
            }

            let disk_matches_q = q.is_empty()
                || d.model.to_ascii_lowercase().contains(&q)
                || d.device_path.to_ascii_lowercase().contains(&q)
                || d.vendor
                    .as_ref()
                    .map(|v| v.to_ascii_lowercase().contains(&q))
                    .unwrap_or(false)
                || bus_label(d.bus_type).to_ascii_lowercase().contains(&q);

            if disk_matches_q {
                rows.push(DiagRow::Disk(di));
                for pi in 0..d.partitions.len() {
                    rows.push(DiagRow::Partition {
                        disk_idx: di,
                        part_idx: pi,
                    });
                }
            } else {
                let mut matching_parts = Vec::new();
                for (pi, p) in d.partitions.iter().enumerate() {
                    let hit = p
                        .mount
                        .as_ref()
                        .map(|m| m.to_ascii_lowercase().contains(&q))
                        .unwrap_or(false)
                        || p.volume_label.to_ascii_lowercase().contains(&q)
                        || p.file_system.to_ascii_lowercase().contains(&q)
                        || p.device_path.to_ascii_lowercase().contains(&q);
                    if hit {
                        matching_parts.push(pi);
                    }
                }
                if !matching_parts.is_empty() {
                    rows.push(DiagRow::Disk(di));
                    for pi in matching_parts {
                        rows.push(DiagRow::Partition {
                            disk_idx: di,
                            part_idx: pi,
                        });
                    }
                }
            }
        }
        rows
    }

    pub fn selected_bench_target(&self) -> Option<(String, bool)> {
        if self.tab != Tab::Diagnostics {
            return None;
        }
        let diag = self.diagnostics.as_ref()?;
        let row = *self.filtered_diag_rows().get(self.selected_row)?;
        match row {
            DiagRow::Partition { disk_idx, part_idx } => {
                let d = diag.disks.get(disk_idx)?;
                let p = d.partitions.get(part_idx)?;
                if p.is_read_only {
                    return None;
                }
                p.mount
                    .clone()
                    .map(|m| (m, p.is_removable || d.is_removable))
            }
            DiagRow::Disk(disk_idx) => {
                let d = diag.disks.get(disk_idx)?;
                if d.is_read_only {
                    return None;
                }
                d.partitions
                    .iter()
                    .find(|p| !p.is_read_only && p.mount.is_some())
                    .and_then(|p| p.mount.clone().map(|m| (m, p.is_removable || d.is_removable)))
            }
        }
    }

    pub fn history_targets(&self) -> Vec<HistoryTarget> {
        let s = tr(self.lang);
        let q = self.search_query.trim().to_ascii_lowercase();
        let disk_mount = self
            .active_disk()
            .map(|d| d.mount.as_str())
            .unwrap_or("/");
        let disk_used = self.active_disk().map(|d| d.used_bytes).unwrap_or(0);
        let (tot_w, tot_r) = self
            .activity
            .as_ref()
            .map(|a| (a.total_write_bps, a.total_read_bps))
            .unwrap_or((0, 0));

        let mut out = vec![HistoryTarget {
            key: "__total__".into(),
            label: format!("{} ({})", s.hist_total_disk, disk_mount),
            path: None,
            bytes: disk_used,
            is_total: true,
            live_write_bps: tot_w,
            live_read_bps: tot_r,
        }];

        let Some(ref snap) = self.snapshot else {
            return out;
        };

        let mut folders: Vec<HistoryTarget> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        let latest_for_key = |k: &str| -> (u64, u64) {
            self.activity
                .as_ref()
                .and_then(|a| a.folder_history.get(k))
                .and_then(|v| v.last())
                .map(|sample| (sample.write_bps, sample.read_bps))
                .unwrap_or((0, 0))
        };

        let mut consider = |label: &str, path: &Path, bytes: u64| {
            let norm = normalize_for_compare(path);
            if norm.is_empty() || !seen.insert(norm.clone()) {
                return;
            }
            if !q.is_empty()
                && !label.to_ascii_lowercase().contains(&q)
                && !norm.to_ascii_lowercase().contains(&q)
            {
                return;
            }
            let (lw, lr) = latest_for_key(&norm);
            folders.push(HistoryTarget {
                key: norm,
                label: label.to_string(),
                path: Some(path.to_path_buf()),
                bytes,
                is_total: false,
                live_write_bps: lw,
                live_read_bps: lr,
            });
        };

        for c in &snap.caches {
            consider(&c.name, &c.path, c.bytes);
        }
        for a in &snap.apps {
            consider(&a.name, &a.path, a.bytes);
        }
        for it in &snap.scan_items {
            consider(&it.name, &it.path, it.bytes);
        }

        // Also include any active tracked folders from folder_history not already listed
        if let Some(ref act) = self.activity {
            for (k, samples) in &act.folder_history {
                if !seen.insert(k.clone()) {
                    continue;
                }
                let p = Path::new(k);
                let label = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.is_empty())
                    .unwrap_or(k.as_str())
                    .to_string();
                if !q.is_empty()
                    && !label.to_ascii_lowercase().contains(&q)
                    && !k.to_ascii_lowercase().contains(&q)
                {
                    continue;
                }
                let (lw, lr) = samples
                    .last()
                    .map(|sample| (sample.write_bps, sample.read_bps))
                    .unwrap_or((0, 0));
                folders.push(HistoryTarget {
                    key: k.clone(),
                    label,
                    path: Some(p.to_path_buf()),
                    bytes: 0,
                    is_total: false,
                    live_write_bps: lw,
                    live_read_bps: lr,
                });
            }
        }

        folders.sort_by(|a, b| {
            let ra = a.live_write_bps.saturating_add(a.live_read_bps);
            let rb = b.live_write_bps.saturating_add(b.live_read_bps);
            rb.cmp(&ra)
                .then_with(|| b.bytes.cmp(&a.bytes))
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
        });
        out.extend(folders);
        out
    }

    pub fn selected_history_target(&self) -> Option<HistoryTarget> {
        let list = self.history_targets();
        list.get(self.selected_row).cloned().or_else(|| list.into_iter().next())
    }

    pub fn scrub_history_by(&mut self, delta: isize) {
        let len = self.history_visible_len;
        if len == 0 {
            self.history_cursor = None;
            return;
        }
        let cur = self.history_cursor.unwrap_or(len - 1) as isize;
        let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
        self.history_cursor = Some(next);
    }

    pub fn scrub_history_at_col(&mut self, col: u16) {
        let len = self.history_visible_len;
        let Some(rect) = self.history_plot_rect else {
            return;
        };
        if len == 0 || rect.width == 0 {
            return;
        }
        let rel = col.saturating_sub(rect.x).min(rect.width - 1);
        let idx = col_to_sample_index(rel, rect.width, len);
        self.history_cursor = Some(idx.min(len - 1));
    }

    pub fn active_list_len(&self) -> usize {
        match self.tab {
            Tab::Overview => self
                .snapshot
                .as_ref()
                .map(|s| s.categories.len())
                .unwrap_or(0),
            Tab::Apps => self.filtered_apps().len(),
            Tab::Caches => self.filtered_caches().len(),
            Tab::Explorer => self.filtered_explorer().len(),
            Tab::Activity => self.filtered_activity().len(),
            Tab::Diagnostics => self.filtered_diag_rows().len(),
            Tab::History => self.history_targets().len(),
        }
    }

    pub fn clamp_selection(&mut self) {
        let len = self.active_list_len();
        if len == 0 {
            self.selected_row = 0;
            self.scroll_offset = 0;
            return;
        }
        if self.selected_row >= len {
            self.selected_row = len - 1;
        }
        let vh = self.list_viewport_height.max(1);
        if self.selected_row < self.scroll_offset {
            self.scroll_offset = self.selected_row;
        } else if self.selected_row >= self.scroll_offset + vh {
            self.scroll_offset = self.selected_row + 1 - vh;
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.active_list_len();
        if len == 0 {
            return;
        }
        let cur = self.selected_row as isize;
        let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
        self.selected_row = next;
        self.clamp_selection();
    }

    pub fn scroll_view(&mut self, delta: isize) {
        let len = self.active_list_len();
        if len == 0 {
            return;
        }
        let vh = self.list_viewport_height.max(1);
        let max_off = len.saturating_sub(vh) as isize;
        let next_off = (self.scroll_offset as isize + delta).clamp(0, max_off) as usize;
        self.scroll_offset = next_off;
        if self.selected_row < self.scroll_offset {
            self.selected_row = self.scroll_offset;
        } else if self.selected_row >= self.scroll_offset + vh {
            self.selected_row = (self.scroll_offset + vh - 1).min(len - 1);
        }
    }

    pub fn selected_cache_items(&self) -> Vec<CacheEntry> {
        let Some(ref snap) = self.snapshot else {
            return Vec::new();
        };
        snap.caches
            .iter()
            .filter(|c| self.checked_ids.contains(&c.id) && Self::is_actionable(c))
            .cloned()
            .collect()
    }

    pub fn is_actionable(c: &CacheEntry) -> bool {
        c.kind != EntryKind::Protected
            && !matches!(c.clean_method, CleanMethod::ManualOnly { .. })
            && c.bytes > 0
    }

    pub fn selected_bytes_sum(&self) -> u64 {
        self.selected_cache_items().iter().map(|c| c.bytes).sum()
    }

    pub fn projected_free_after_selection(&self) -> (u64, f64) {
        let Some(d) = self.active_disk() else {
            return (0, 0.0);
        };
        let freed = self.selected_bytes_sum();
        let proj = d.free_bytes.saturating_add(freed).min(d.total_bytes);
        let pct = if d.total_bytes > 0 {
            ((proj as f64 / d.total_bytes as f64) * 1000.0).round() / 10.0
        } else {
            0.0
        };
        (proj, pct)
    }

    pub fn toggle_check_id(&mut self, id: &str) {
        let s = tr(self.lang);
        if let Some(ref snap) = self.snapshot {
            if let Some(c) = snap.caches.iter().find(|x| x.id == id) {
                if !Self::is_actionable(c) {
                    let msg = format!("'{}' {}", c.name, s.toast_protected);
                    self.set_toast(msg);
                    return;
                }
            }
        }
        if !self.checked_ids.remove(id) {
            self.checked_ids.insert(id.to_string());
        }
    }

    pub fn current_detail(&self) -> Option<ItemDetail> {
        let lang = self.lang;
        match self.tab {
            Tab::Overview => {
                let snap = self.snapshot.as_ref()?;
                let c = snap.caches.first()?;
                Some(Self::detail_from_cache(lang, c))
            }
            Tab::Apps => {
                let list = self.filtered_apps();
                let a = *list.get(self.selected_row)?;
                let matching_unmanifested = if a.is_unmanifested {
                    self.snapshot
                        .as_ref()
                        .and_then(|s| s.caches.iter().find(|c| c.path == a.path).cloned())
                } else {
                    None
                };
                let mut meta_parts = Vec::new();
                if let Some(ref v) = a.version {
                    meta_parts.push(format!(
                        "{}: {}",
                        if lang == Language::Es { "Versión" } else { "Version" },
                        v
                    ));
                }
                if let Some(ref pub_name) = a.publisher {
                    meta_parts.push(format!(
                        "{}: {}",
                        if lang == Language::Es { "Autor" } else { "Publisher" },
                        pub_name
                    ));
                }
                if let Some(ref inst) = a.installed_at {
                    meta_parts.push(format!(
                        "{}: {}",
                        if lang == Language::Es { "Instalado" } else { "Installed" },
                        inst
                    ));
                }
                if let Some(ref upd) = a.last_modified_at {
                    meta_parts.push(format!(
                        "{}: {}",
                        if lang == Language::Es { "Modificado" } else { "Updated" },
                        upd
                    ));
                }
                let notes = (!meta_parts.is_empty()).then(|| meta_parts.join(" · "));

                Some(ItemDetail {
                    id: a.id.clone(),
                    name: a.name.clone(),
                    subtitle: format!("{} · {}", a.source, category_label(lang, a.category)),
                    path: a.path.clone(),
                    bytes: a.bytes,
                    kind: if a.is_unmanifested {
                        Some(EntryKind::Residual)
                    } else {
                        None
                    },
                    description: a
                        .note
                        .clone()
                        .unwrap_or_else(|| format!("{} ({})", a.source, category_label(lang, a.category))),
                    notes,
                    write_stats: None,
                    can_delete_directly: matching_unmanifested.is_some(),
                    clean_entry: matching_unmanifested,
                    bench_mount: None,
                })
            }
            Tab::Caches => {
                let list = self.filtered_caches();
                let c = *list.get(self.selected_row)?;
                Some(Self::detail_from_cache(lang, c))
            }
            Tab::Explorer => {
                let list = self.filtered_explorer();
                let item = *list.get(self.selected_row)?;
                let matching_cache = self
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.caches.iter().find(|c| c.path == item.path).cloned());
                Some(ItemDetail {
                    id: item.id.clone(),
                    name: item.name.clone(),
                    subtitle: format!("{} · {}", item.bucket, category_label(lang, item.category)),
                    path: item.path.clone(),
                    bytes: item.bytes,
                    kind: Some(item.kind),
                    description: matching_cache
                        .as_ref()
                        .map(|c| cache_description(lang, &c.id, &c.description).to_string())
                        .unwrap_or_else(|| item.bucket.clone()),
                    notes: matching_cache.as_ref().and_then(|c| c.notes.clone()),
                    write_stats: matching_cache.as_ref().and_then(|c| c.write_stats.clone()),
                    can_delete_directly: matching_cache
                        .as_ref()
                        .map(Self::is_actionable)
                        .unwrap_or(false),
                    clean_entry: matching_cache,
                    bench_mount: None,
                })
            }
            Tab::Activity => {
                let list = self.filtered_activity();
                let p = *list.get(self.selected_row)?;
                let rel_txt = p
                    .relation
                    .map(|r| relation_label(lang, r))
                    .unwrap_or("-");
                let subtitle = if let Some(ref svc) = p.service_name {
                    format!("PID {} · {} · {}", p.pid, svc, rel_txt)
                } else {
                    format!("PID {} · {}", p.pid, rel_txt)
                };
                let target_path = p
                    .matched_path
                    .clone()
                    .or_else(|| {
                        p.exe_path
                            .as_ref()
                            .and_then(|e| e.parent().map(|d| d.to_path_buf()))
                    })
                    .unwrap_or_default();
                let folder_desc = match (&p.matched_folder_label, &p.matched_path) {
                    (Some(lbl), Some(mp)) => format!("{} ({})", lbl, mp.display()),
                    (Some(lbl), None) => lbl.clone(),
                    (None, Some(mp)) => mp.display().to_string(),
                    (None, None) => "-".to_string(),
                };
                let s = tr(lang);
                let description = format!(
                    "{}: {} | {}: {} | Session: {} | Total R/W: {} / {}",
                    s.lbl_write_rate,
                    format_rate_human(p.write_bps),
                    s.lbl_read_rate,
                    format_rate_human(p.read_bps),
                    format_bytes_human(p.session_written_bytes),
                    format_bytes_human(p.total_read_bytes),
                    format_bytes_human(p.total_written_bytes),
                );
                let notes = Some(format!(
                    "Match: {} | Exe: {}",
                    folder_desc,
                    p.exe_path
                        .as_ref()
                        .map(|e| e.display().to_string())
                        .unwrap_or_else(|| "-".to_string())
                ));
                Some(ItemDetail {
                    id: format!("pid:{}", p.pid),
                    name: p.name.clone(),
                    subtitle,
                    path: target_path,
                    bytes: p.total_written_bytes,
                    kind: None,
                    description,
                    notes,
                    write_stats: None,
                    can_delete_directly: false,
                    clean_entry: None,
                    bench_mount: None,
                })
            }
            Tab::Diagnostics => {
                let diag = self.diagnostics.as_ref()?;
                let row = *self.filtered_diag_rows().get(self.selected_row)?;
                let s = tr(lang);
                match row {
                    DiagRow::Disk(di) => {
                        let d = diag.disks.get(di)?;
                        let trim_txt = match d.trim_supported {
                            Some(true) => format!("{}: Yes", s.lbl_trim),
                            Some(false) => format!("{}: No", s.lbl_trim),
                            None => format!("{}: -", s.lbl_trim),
                        };
                        let sectors_txt = match (d.logical_sector_bytes, d.physical_sector_bytes) {
                            (Some(l), Some(p)) => format!("{} / {} B", l, p),
                            (Some(l), None) => format!("{} B", l),
                            _ => "-".into(),
                        };
                        let temp_txt = d
                            .smart
                            .temperature_c
                            .map(|t| format!(" · {} C", t))
                            .unwrap_or_default();
                        let smart_txt = format!(
                            "{}{}",
                            smart_status_label(lang, d.smart.status),
                            temp_txt
                        );
                        let ro_txt = if d.is_read_only { " · Read-Only" } else { "" };
                        let description = format!(
                            "{}: {} {} ({}) · {}: {} · {} · {}: {} ({}){}",
                            s.lbl_bus_media,
                            bus_label(d.bus_type),
                            media_label(lang, d.media_kind),
                            partition_style_label(d.partition_style),
                            s.lbl_sectors,
                            sectors_txt,
                            trim_txt,
                            s.lbl_smart,
                            smart_txt,
                            d.smart.source,
                            ro_txt,
                        );
                        let mut note_parts = vec![format!("Dev: {}", d.device_path)];
                        if let Some(ref v) = d.vendor {
                            note_parts.push(format!("Vendor: {}", v));
                        }
                        if let Some(ref fw) = d.firmware {
                            note_parts.push(format!("FW: {}", fw));
                        }
                        if let Some(ref sn) = d.serial {
                            note_parts.push(format!("S/N: {}", sn));
                        }
                        if let Some(ref snote) = d.smart.note {
                            note_parts.push(snote.clone());
                        }
                        Some(ItemDetail {
                            id: d.id.clone(),
                            name: d.model.clone(),
                            subtitle: format!(
                                "{} · {} · {} · {} parts",
                                bus_label(d.bus_type),
                                media_label(lang, d.media_kind),
                                partition_style_label(d.partition_style),
                                d.partitions.len()
                            ),
                            path: PathBuf::new(),
                            bytes: d.size_bytes,
                            kind: None,
                            description,
                            notes: Some(note_parts.join(" | ")),
                            write_stats: None,
                            can_delete_directly: false,
                            clean_entry: None,
                            bench_mount: None,
                        })
                    }
                    DiagRow::Partition { disk_idx, part_idx } => {
                        let d = diag.disks.get(disk_idx)?;
                        let p = d.partitions.get(part_idx)?;
                        let mount_str = p.mount.clone().unwrap_or_else(|| p.device_path.clone());
                        let title = if p.volume_label.is_empty() {
                            mount_str.clone()
                        } else {
                            format!("{} ({})", mount_str, p.volume_label)
                        };
                        let align_txt = match p.aligned_4k {
                            Some(true) => "OK (4K)".to_string(),
                            Some(false) => "Misaligned!".to_string(),
                            None => "-".to_string(),
                        };
                        let cluster_txt = p
                            .cluster_bytes
                            .map(|c| format!("{} B", c))
                            .unwrap_or_else(|| "-".into());
                        let offset_txt = p
                            .offset_bytes
                            .map(|o| format!("{} B", o))
                            .unwrap_or_else(|| "-".into());
                        let mut flags = Vec::new();
                        if p.is_boot_or_system {
                            flags.push("System/Boot");
                        }
                        if p.is_removable {
                            flags.push("Removable");
                        }
                        if p.is_read_only {
                            flags.push("Read-Only");
                        }
                        let flags_txt = if flags.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", flags.join(", "))
                        };
                        let description = format!(
                            "FS: {} · {}: {} · {}: {} (Offset: {}) · Free: {}{}",
                            p.file_system,
                            s.lbl_cluster,
                            cluster_txt,
                            s.lbl_alignment,
                            align_txt,
                            offset_txt,
                            format_bytes_human(p.free_bytes),
                            flags_txt
                        );
                        let mut note_parts = vec![
                            format!("Disk: {} ({})", d.model, bus_label(d.bus_type)),
                            format!("Dev: {}", p.device_path),
                        ];
                        if let Some(ref ser) = p.volume_serial {
                            note_parts.push(format!("Vol S/N: {}", ser));
                        }
                        if let Some(ref mp) = p.mount {
                            if let Some(bench) = self.bench_results.get(mp) {
                                note_parts.push(format!(
                                    "{}: Write {:.1} MB/s ({} ms) · Read {:.1} MB/s ({} ms) [{} MB @ {}, cleaned={}]",
                                    s.lbl_bench,
                                    bench.seq_write_mb_s,
                                    bench.write_ms,
                                    bench.seq_read_mb_s,
                                    bench.read_ms,
                                    bench.test_size_mb,
                                    bench.tested_at,
                                    bench.cleaned_up
                                ));
                            }
                        }
                        let bench_mount = if !p.is_read_only {
                            p.mount.clone()
                        } else {
                            None
                        };
                        Some(ItemDetail {
                            id: p.id.clone(),
                            name: title,
                            subtitle: format!(
                                "{} · {} · Part #{}",
                                p.file_system,
                                partition_style_label(p.partition_style),
                                p.partition_number
                                    .map(|n| n.to_string())
                                    .unwrap_or_else(|| "-".into())
                            ),
                            path: p.mount.as_ref().map(PathBuf::from).unwrap_or_default(),
                            bytes: p.total_bytes,
                            kind: None,
                            description,
                            notes: Some(note_parts.join(" | ")),
                            write_stats: None,
                            can_delete_directly: false,
                            clean_entry: None,
                            bench_mount,
                        })
                    }
                }
            }
            Tab::History => None,
        }
    }

    fn detail_from_cache(lang: Language, c: &CacheEntry) -> ItemDetail {
        let mut notes = c.notes.clone();
        if let CleanMethod::ManualOnly { instructions } = &c.clean_method {
            notes = Some(instructions.clone());
        }
        ItemDetail {
            id: c.id.clone(),
            name: c.name.clone(),
            subtitle: crate::i18n::kind_label(lang, c.kind).to_string(),
            path: c.path.clone(),
            bytes: c.bytes,
            kind: Some(c.kind),
            description: cache_description(lang, &c.id, &c.description).to_string(),
            notes,
            write_stats: c.write_stats.clone(),
            can_delete_directly: Self::is_actionable(c),
            clean_entry: if Self::is_actionable(c) {
                Some(c.clone())
            } else {
                None
            },
            bench_mount: None,
        }
    }

    pub fn find_hit(&self, col: u16, row: u16) -> Option<HitAction> {
        self.hit_map.iter().rev().find_map(|(r, act)| {
            if col >= r.x && col < r.x + r.width && row >= r.y && row < r.y + r.height {
                Some(act.clone())
            } else {
                None
            }
        })
    }
}

fn norm_inside(candidate: &str, root: &str) -> bool {
    if candidate.is_empty() || root.is_empty() {
        return false;
    }
    if candidate == root {
        return true;
    }
    #[cfg(windows)]
    let sep = '\\';
    #[cfg(not(windows))]
    let sep = '/';

    if root.ends_with(sep) {
        candidate.starts_with(root)
    } else {
        candidate.starts_with(&format!("{}{}", root, sep))
    }
}

fn process_matches_folder_norm(
    p: &ProcessActivity,
    target_norm: &str,
    snap_focus_norm: Option<&str>,
) -> bool {
    if p.relation == Some(FolderRelation::OpenHandle) {
        if let Some(sf) = snap_focus_norm {
            if norm_inside(sf, target_norm) || norm_inside(target_norm, sf) {
                return true;
            }
        }
    }
    if let Some(ref mp) = p.matched_path {
        let mp_norm = normalize_for_compare(mp);
        if norm_inside(&mp_norm, target_norm) {
            return true;
        }
    }
    if let Some(ref ep) = p.exe_path {
        let ep_norm = normalize_for_compare(ep);
        if norm_inside(&ep_norm, target_norm) {
            return true;
        }
    }
    false
}
