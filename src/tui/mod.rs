pub mod input;
pub mod layout;
pub mod logo;
pub mod state;
pub mod theme;
pub mod ui;

use crate::activity::ActivityMonitor;
use crate::cleaner::{execute_clean, DeleteMode};
use crate::config::{audit_log_path, save_config, Config};
use crate::diagnostics::{collect_diagnostics, run_quick_bench};
use crate::history::{
    append_persisted_history, build_folder_daily_timeline, build_total_daily_timeline,
    load_persisted_history, PersistedHistoryEntry,
};
use crate::i18n::tr;
use crate::models::{CacheEntry, FullSnapshot, MarginTarget};
use crate::platform::{build_full_snapshot, current_platform, select_disk};
use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use input::{handle_key_event, handle_mouse_event, handle_paste_event, TuiAction};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;
use state::{AppState, Modal, Tab, WorkerMsg};
use std::io;
use std::panic;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

struct ActivityShared {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    wake: Arc<AtomicBool>,
    focus_path: Arc<Mutex<Option<PathBuf>>>,
    watched_folders: Arc<Mutex<Vec<(String, PathBuf)>>>,
}

impl ActivityShared {
    fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            wake: Arc::new(AtomicBool::new(false)),
            focus_path: Arc::new(Mutex::new(None)),
            watched_folders: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn sync_from_state(&self, state: &AppState) {
        self.paused.store(state.activity_paused, Ordering::Relaxed);
        let desired = if state.tab == Tab::Activity {
            state.activity_focus_path.clone()
        } else {
            state
                .current_detail()
                .map(|d| d.path)
                .filter(|p| !p.as_os_str().is_empty())
        };
        if let Ok(mut guard) = self.focus_path.lock() {
            if *guard != desired {
                *guard = desired;
                self.wake.store(true, Ordering::Relaxed);
            }
        }
    }

    fn update_watches(&self, snap: &FullSnapshot) {
        let mut folders = Vec::with_capacity(
            snap.apps.len() + snap.caches.len() + snap.scan_items.len(),
        );
        for a in &snap.apps {
            folders.push((a.name.clone(), a.path.clone()));
        }
        for c in &snap.caches {
            folders.push((c.name.clone(), c.path.clone()));
        }
        for it in &snap.scan_items {
            folders.push((it.name.clone(), it.path.clone()));
        }
        if let Ok(mut guard) = self.watched_folders.lock() {
            *guard = folders;
        }
        self.wake.store(true, Ordering::Relaxed);
    }
}

impl Drop for ActivityShared {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste
        );
        let _ = crossterm::execute!(stdout, crossterm::cursor::Show);
    }
}

pub fn run_tui(config: Config, initial_disk: Option<&str>) -> Result<()> {
    let platform = current_platform();
    let disks = platform.list_disks(config.margin);
    let initial_idx = if let Ok(selected) = select_disk(&disks, initial_disk) {
        disks
            .iter()
            .position(|d| d.mount == selected.mount)
            .unwrap_or(0)
    } else {
        0
    };

    let original_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste
        );
        let _ = execute!(stdout, crossterm::cursor::Show);
        original_hook(info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let _guard = TerminalGuard;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut state = AppState::new(config, disks, initial_idx);
    let (tx, rx): (Sender<WorkerMsg>, Receiver<WorkerMsg>) = mpsc::channel();
    let act_shared = ActivityShared::new();

    spawn_scan_worker(&state, tx.clone());
    spawn_activity_worker(&act_shared, tx.clone());
    spawn_diagnostics_worker(&state, tx.clone());
    if let Some(m) = state.active_disk().map(|d| d.mount.clone()) {
        spawn_persisted_history_loader(m, tx.clone());
    }
    let tick_rate = Duration::from_millis(60);
    let mut last_tick = Instant::now();

    loop {
        while let Ok(msg) = rx.try_recv() {
            match msg {
                WorkerMsg::Progress(text) => {
                    state.scan_status_msg = text;
                }
                WorkerMsg::SnapshotReady(res) => {
                    state.is_scanning = false;
                    match res {
                        Ok(snap) => {
                            state.scan_status_msg = "Done".into();
                            act_shared.update_watches(&snap);
                            let (wb, rb) = state
                                .activity
                                .as_ref()
                                .map(|a| (a.total_write_bps, a.total_read_bps))
                                .unwrap_or((0, 0));
                            let entry = PersistedHistoryEntry {
                                timestamp: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                                mount: snap.disk.mount.clone(),
                                total_bytes: snap.disk.total_bytes,
                                used_bytes: snap.disk.used_bytes,
                                free_bytes: snap.disk.free_bytes,
                                write_bps: wb,
                                read_bps: rb,
                                apps_bytes: snap.apps_total_bytes,
                                caches_bytes: snap.caches_total_bytes,
                            };
                            if state.persisted_history.len() >= 120 {
                                state.persisted_history.remove(0);
                            }
                            state.persisted_history.push(entry.clone());
                            thread::spawn(move || {
                                let _ = append_persisted_history(&entry);
                            });

                            state.snapshot = Some(snap);
                            state.reset_bar_anim();
                            state.clamp_selection();
                            act_shared.sync_from_state(&state);
                        }
                        Err(err) => {
                            state.set_toast(format!("Scan error: {}", err));
                        }
                    }
                }
                WorkerMsg::CleanFinished(report, new_snap) => {
                    state.is_cleaning = false;
                    state.checked_ids.clear();
                    if let Some(snap) = new_snap {
                        act_shared.update_watches(&snap);
                        state.snapshot = Some(snap);
                        state.reset_bar_anim();
                        state.clamp_selection();
                        act_shared.sync_from_state(&state);
                    }
                    state.modal = Modal::CleanResult { report };
                }
                WorkerMsg::ActivityUpdate(act_snap) => {
                    if !state.activity_paused {
                        state.activity = Some(act_snap);
                        state.clamp_selection();
                    }
                }
                WorkerMsg::DiagnosticsReady(diag, new_disks) => {
                    let was_manual_refresh = state.diagnostics.is_some();
                    state.is_diag_loading = false;
                    state.diagnostics = Some(diag);
                    if !new_disks.is_empty() {
                        let current_mount = state
                            .disks
                            .get(state.disk_index)
                            .map(|d| d.mount.clone());
                        state.disk_index = current_mount
                            .and_then(|m| new_disks.iter().position(|d| d.mount == m))
                            .unwrap_or(0);
                        state.disks = new_disks;
                    }
                    if was_manual_refresh {
                        let s = tr(state.lang);
                        state.set_toast(s.toast_diag_refreshed.to_string());
                    }
                    state.clamp_selection();
                }
                WorkerMsg::BenchFinished(res) => {
                    state.is_benching = false;
                    let s = tr(state.lang);
                    match res {
                        Ok(bench) => {
                            let msg = format!(
                                "{} {}: W {:.1} MB/s · R {:.1} MB/s",
                                s.toast_bench_done,
                                bench.mount,
                                bench.seq_write_mb_s,
                                bench.seq_read_mb_s
                            );
                            state.bench_results.insert(bench.mount.clone(), bench);
                            state.set_toast(msg);
                        }
                        Err(err) => {
                            state.set_toast(format!("{} {}", s.toast_bench_err, err));
                        }
                    }
                }
                WorkerMsg::FolderTimelineReady(tl) => {
                    if state.loading_timeline_key.as_deref() == Some(tl.key.as_str()) {
                        state.loading_timeline_key = None;
                    }
                    state.folder_timelines.insert(tl.key.clone(), tl);
                }
                WorkerMsg::PersistedHistoryLoaded(entries) => {
                    state.persisted_history = entries;
                }
            }
        }

        terminal.draw(|f| ui::render(f, &mut state))?;

        if state.should_quit {
            break;
        }

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)? {
            let ev = event::read()?;
            let action = match ev {
                Event::Key(k) => handle_key_event(&mut state, k),
                Event::Paste(text) => {
                    handle_paste_event(&mut state, &text);
                    TuiAction::None
                }
                Event::Mouse(m) => handle_mouse_event(&mut state, m),
                Event::Resize(w, h) => {
                    state.last_area = Rect::new(0, 0, w, h);
                    state.clamp_selection();
                    TuiAction::None
                }
                _ => TuiAction::None,
            };
            execute_tui_action(&mut state, action, &tx, &act_shared);
            act_shared.sync_from_state(&state);
        }
        if last_tick.elapsed() >= tick_rate {
            state.advance_frame();
            last_tick = Instant::now();
        }
    }

    act_shared.stop.store(true, Ordering::Relaxed);
    Ok(())
}

fn execute_tui_action(
    state: &mut AppState,
    action: TuiAction,
    tx: &Sender<WorkerMsg>,
    act_shared: &ActivityShared,
) {
    match action {
        TuiAction::None => {}
        TuiAction::StartScan => {
            state.is_scanning = true;
            state.scan_status_msg = tr(state.lang).scanning.to_string();
            spawn_scan_worker(state, tx.clone());
        }
        TuiAction::StartClean { items, mode } => {
            spawn_clean_worker(state, items, mode, tx.clone());
        }
        TuiAction::OpenFolder(path) => {
            let p = current_platform();
            if let Err(e) = p.open_in_file_manager(&path) {
                state.set_toast(format!("Failed to open path: {}", e));
            }
        }
        TuiAction::SaveConfig => {
            if let Err(e) = save_config(&state.config) {
                state.set_toast(format!("Failed to save config: {}", e));
            }
        }
        TuiAction::SyncActivityFocus => {
            act_shared.sync_from_state(state);
        }
        TuiAction::RefreshDiagnostics => {
            spawn_diagnostics_worker(state, tx.clone());
        }
        TuiAction::StartQuickBench {
            mount,
            is_removable,
        } => {
            spawn_bench_worker(mount, is_removable, tx.clone());
        }
        TuiAction::RequestFolderTimeline {
            key,
            label,
            path,
            aggregate_paths,
        } => {
            spawn_folder_timeline_worker(key, label, path, aggregate_paths, tx.clone());
        }
    }
}

fn spawn_persisted_history_loader(mount: String, tx: Sender<WorkerMsg>) {
    thread::spawn(move || {
        let entries = load_persisted_history(&mount, 120);
        let _ = tx.send(WorkerMsg::PersistedHistoryLoaded(entries));
    });
}

fn spawn_folder_timeline_worker(
    key: String,
    label: String,
    path: Option<PathBuf>,
    aggregate_paths: Vec<(String, PathBuf)>,
    tx: Sender<WorkerMsg>,
) {
    thread::spawn(move || {
        let tl = if key == "__total__" {
            build_total_daily_timeline(&aggregate_paths, 40_000, 500)
        } else if let Some(p) = path {
            build_folder_daily_timeline(&key, &p, &label, 40_000, 500)
        } else {
            build_total_daily_timeline(&aggregate_paths, 40_000, 500)
        };
        let _ = tx.send(WorkerMsg::FolderTimelineReady(tl));
    });
}

fn spawn_diagnostics_worker(state: &AppState, tx: Sender<WorkerMsg>) {
    let margin = state.config.margin;
    thread::spawn(move || {
        let diag = collect_diagnostics(None, false);
        let disks = current_platform().list_disks(margin);
        let _ = tx.send(WorkerMsg::DiagnosticsReady(diag, disks));
    });
}

fn spawn_bench_worker(mount: String, is_removable: bool, tx: Sender<WorkerMsg>) {
    thread::spawn(move || {
        let res = run_quick_bench(&mount, is_removable).map_err(|e| format!("{:#}", e));
        let _ = tx.send(WorkerMsg::BenchFinished(res));
    });
}

fn spawn_activity_worker(shared: &ActivityShared, tx: Sender<WorkerMsg>) {
    let stop = Arc::clone(&shared.stop);
    let paused = Arc::clone(&shared.paused);
    let wake = Arc::clone(&shared.wake);
    let focus_path = Arc::clone(&shared.focus_path);
    let watched_folders = Arc::clone(&shared.watched_folders);

    thread::spawn(move || {
        let mut monitor = ActivityMonitor::new();
        let _ = monitor.sample(&[], None);
        thread::sleep(Duration::from_millis(250));

        while !stop.load(Ordering::Relaxed) {
            if !paused.load(Ordering::Relaxed) {
                let watches = watched_folders
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let focus = focus_path.lock().ok().and_then(|g| g.clone());
                let snap = monitor.sample(&watches, focus.as_deref());
                if tx.send(WorkerMsg::ActivityUpdate(snap)).is_err() {
                    break;
                }
            }
            for _ in 0..10 {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if wake.swap(false, Ordering::Relaxed) && !paused.load(Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
}

fn spawn_scan_worker(state: &AppState, tx: Sender<WorkerMsg>) {
    let disk_mount = state.disks.get(state.disk_index).map(|d| d.mount.clone());
    let margin = state.config.margin;
    let min_mb = state.config.min_scan_mb.min(100);

    thread::spawn(move || {
        let (ptx, prx) = mpsc::channel::<String>();
        let forward_tx = tx.clone();
        let fwd_handle = thread::spawn(move || {
            while let Ok(msg) = prx.recv() {
                let _ = forward_tx.send(WorkerMsg::Progress(msg));
            }
        });

        let platform = current_platform();
        let res = build_full_snapshot(
            platform.as_ref(),
            disk_mount.as_deref(),
            margin,
            min_mb,
            Some(&ptx),
        )
        .map_err(|e| format!("{:#}", e));

        drop(ptx);
        let _ = fwd_handle.join();
        let _ = tx.send(WorkerMsg::SnapshotReady(res));
    });
}

fn spawn_clean_worker(
    state: &AppState,
    items: Vec<CacheEntry>,
    mode: DeleteMode,
    tx: Sender<WorkerMsg>,
) {
    let ignored = state.config.ignored_paths.clone();
    let disk_mount = state.disks.get(state.disk_index).map(|d| d.mount.clone());
    let margin: MarginTarget = state.config.margin;
    let min_mb = state.config.min_scan_mb.min(100);

    thread::spawn(move || {
        let platform = current_platform();
        let audit_path = audit_log_path();
        let report = execute_clean(
            platform.as_ref(),
            &items,
            mode,
            false,
            &ignored,
            Some(&audit_path),
        );
        let refreshed = build_full_snapshot(
            platform.as_ref(),
            disk_mount.as_deref(),
            margin,
            min_mb,
            None,
        )
        .ok();
        let _ = tx.send(WorkerMsg::CleanFinished(report, refreshed));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use crate::history::{DailyWriteBucket, FolderDailyTimeline};
    use crate::models::{
        ActivitySnapshot, AppEntry, BusType, CategorySummary, CleanMethod, DiagnosticsSnapshot,
        DiskIoSample, DiskStatus, EntryKind, FolderIoSample, FolderRelation, FullSnapshot,
        ItemCategory, MarginHealth, MediaKind, PartitionDiag, PartitionStyle, PhysicalDiskDiag,
        ProcessActivity, ScanItem, SmartHealth, SmartStatus,
    };
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use state::{HitAction, Tab};
    use std::path::{Path, PathBuf};

    fn sample_snapshot() -> FullSnapshot {
        let disk = DiskStatus {
            mount: "C:\\".into(),
            name: "System".into(),
            ssd_model: Some("WD Blue SN550".into()),
            file_system: "NTFS".into(),
            is_removable: false,
            total_bytes: 1_000_000_000_000,
            used_bytes: 900_000_000_000,
            free_bytes: 100_000_000_000,
            used_pct: 90.0,
            free_pct: 10.0,
            margin_target: MarginTarget::Percent(15.0),
            target_free_bytes: 150_000_000_000,
            deficit_bytes: 50_000_000_000,
            health: MarginHealth::Warning,
        };
        FullSnapshot {
            generated_at: "2026-12-02T17:00:00".into(),
            scan_duration_ms: 1200,
            disk,
            min_scan_mb: 100,
            scan_items: vec![ScanItem {
                id: "scan1".into(),
                name: "War Thunder".into(),
                bucket: "Steam (games)".into(),
                category: ItemCategory::Game,
                path: PathBuf::from("C:\\Games\\WT"),
                bytes: 100_000_000_000,
                is_file: false,
                kind: EntryKind::Cache,
            }],
            scan_total_bytes: 700_000_000_000,
            above_threshold_bytes: 650_000_000_000,
            apps: vec![AppEntry {
                id: "app1".into(),
                name: "War Thunder".into(),
                source: "Steam".into(),
                category: ItemCategory::Game,
                path: PathBuf::from("C:\\Games\\WT"),
                bytes: 100_000_000_000,
                reported_bytes: None,
                is_unmanifested: false,
                note: None,
                version: Some("2.41".into()),
                publisher: Some("Gaijin Entertainment".into()),
                installed_at: Some("2026-11-15".into()),
                last_modified_at: Some("2026-12-02T14:30:00".into()),
            }],
            apps_total_bytes: 100_000_000_000,
            caches: vec![
                CacheEntry {
                    id: "c_cache".into(),
                    name: "NVIDIA DXCache".into(),
                    path: PathBuf::from("C:\\DXCache"),
                    bytes: 30_000_000_000,
                    kind: EntryKind::Cache,
                    clean_method: CleanMethod::DeleteContents,
                    description: "Compiled DirectX shader cache.".into(),
                    notes: None,
                    write_stats: None,
                    exists: true,
                },
                CacheEntry {
                    id: "c_prot".into(),
                    name: "VS Code".into(),
                    path: PathBuf::from("C:\\.vscode"),
                    bytes: 5_000_000_000,
                    kind: EntryKind::Protected,
                    clean_method: CleanMethod::ManualOnly {
                        instructions: "Protected".into(),
                    },
                    description: "Extensions".into(),
                    notes: None,
                    write_stats: None,
                    exists: true,
                },
            ],
            caches_total_bytes: 30_000_000_000,
            temp_total_bytes: 0,
            trash_total_bytes: 0,
            categories: vec![CategorySummary {
                category: ItemCategory::Game,
                bytes: 100_000_000_000,
                pct_of_disk: 10.0,
                item_count: 1,
            }],
        }
    }

    fn sample_activity() -> ActivitySnapshot {
        let mut folder_history = std::collections::HashMap::new();
        let norm_dx = crate::cleaner::normalize_for_compare(Path::new("C:\\DXCache"));
        folder_history.insert(
            norm_dx,
            vec![
                FolderIoSample { timestamp: "01:59:55".into(), write_bps: 100_000, read_bps: 20_000, active_procs: 1 },
                FolderIoSample { timestamp: "01:59:56".into(), write_bps: 500_000, read_bps: 80_000, active_procs: 1 },
                FolderIoSample { timestamp: "01:59:57".into(), write_bps: 1_200_000, read_bps: 200_000, active_procs: 1 },
                FolderIoSample { timestamp: "01:59:58".into(), write_bps: 900_000, read_bps: 400_000, active_procs: 1 },
                FolderIoSample { timestamp: "01:59:59".into(), write_bps: 2_000_000, read_bps: 500_000, active_procs: 1 },
                FolderIoSample { timestamp: "02:00:00".into(), write_bps: 4_500_000, read_bps: 1_200_000, active_procs: 1 },
            ],
        );

        ActivitySnapshot {
            generated_at: "2026-12-03T02:00:00".into(),
            sample_interval_ms: 1000,
            focus_path: Some(PathBuf::from("C:\\DXCache")),
            total_write_bps: 4_500_000,
            total_read_bps: 1_200_000,
            active_writers: 1,
            active_readers: 1,
            linked_count: 1,
            processes: vec![
                ProcessActivity {
                    pid: 4242,
                    name: "shader_worker.exe".into(),
                    service_name: Some("NvSvc".into()),
                    exe_path: Some(PathBuf::from("C:\\Program Files\\NVIDIA\\worker.exe")),
                    write_bps: 4_500_000,
                    read_bps: 1_200_000,
                    session_written_bytes: 90_000_000,
                    total_written_bytes: 500_000_000,
                    total_read_bytes: 120_000_000,
                    relation: Some(FolderRelation::OpenHandle),
                    matched_folder_label: Some("NVIDIA DXCache".into()),
                    matched_path: Some(PathBuf::from("C:\\DXCache")),
                },
            ],
            history: vec![
                DiskIoSample { timestamp: "01:59:55".into(), write_bps: 300_000, read_bps: 100_000, active_writers: 1 },
                DiskIoSample { timestamp: "01:59:56".into(), write_bps: 800_000, read_bps: 200_000, active_writers: 1 },
                DiskIoSample { timestamp: "01:59:57".into(), write_bps: 1_500_000, read_bps: 350_000, active_writers: 1 },
                DiskIoSample { timestamp: "01:59:58".into(), write_bps: 1_100_000, read_bps: 600_000, active_writers: 1 },
                DiskIoSample {
                    timestamp: "01:59:59".into(),
                    write_bps: 2_000_000,
                    read_bps: 500_000,
                    active_writers: 1,
                },
                DiskIoSample {
                    timestamp: "02:00:00".into(),
                    write_bps: 4_500_000,
                    read_bps: 1_200_000,
                    active_writers: 1,
                },
            ],
            folder_history,
        }
    }

    fn sample_diagnostics() -> DiagnosticsSnapshot {
        DiagnosticsSnapshot {
            generated_at: "2026-12-03T03:00:00".into(),
            host_os: "windows".into(),
            disk_count: 2,
            partition_count: 2,
            usb_count: 1,
            disks: vec![
                PhysicalDiskDiag {
                    id: "disk:0".into(),
                    device_path: r"\\.\PhysicalDrive0".into(),
                    model: "WD Blue SN550".into(),
                    vendor: Some("WDC".into()),
                    serial: None,
                    firmware: Some("211070WD".into()),
                    bus_type: BusType::Nvme,
                    media_kind: MediaKind::Ssd,
                    partition_style: PartitionStyle::Gpt,
                    size_bytes: 1_000_000_000_000,
                    logical_sector_bytes: Some(512),
                    physical_sector_bytes: Some(4096),
                    trim_supported: Some(true),
                    is_removable: false,
                    is_read_only: false,
                    smart: SmartHealth {
                        status: SmartStatus::Healthy,
                        temperature_c: Some(41),
                        wear_pct: None,
                        power_on_hours: None,
                        source: "IOCTL_STORAGE_PREDICT_FAILURE".into(),
                        note: None,
                    },
                    partitions: vec![PartitionDiag {
                        id: "part:c:".into(),
                        disk_id: "disk:0".into(),
                        mount: Some("C:\\".into()),
                        volume_label: "System".into(),
                        device_path: r"\\.\C:".into(),
                        file_system: "NTFS".into(),
                        total_bytes: 1_000_000_000_000,
                        free_bytes: 100_000_000_000,
                        used_bytes: 900_000_000_000,
                        cluster_bytes: Some(4096),
                        sector_bytes: Some(512),
                        offset_bytes: Some(1_048_576),
                        aligned_4k: Some(true),
                        partition_number: Some(3),
                        partition_style: PartitionStyle::Gpt,
                        is_removable: false,
                        is_read_only: false,
                        is_boot_or_system: true,
                        volume_serial: Some("ABCD-1234".into()),
                    }],
                },
                PhysicalDiskDiag {
                    id: "disk:1".into(),
                    device_path: r"\\.\PhysicalDrive1".into(),
                    model: "SanDisk Ultra USB 3.0".into(),
                    vendor: Some("SanDisk".into()),
                    serial: None,
                    firmware: None,
                    bus_type: BusType::Usb,
                    media_kind: MediaKind::Removable,
                    partition_style: PartitionStyle::Mbr,
                    size_bytes: 64_000_000_000,
                    logical_sector_bytes: Some(512),
                    physical_sector_bytes: Some(512),
                    trim_supported: Some(false),
                    is_removable: true,
                    is_read_only: false,
                    smart: SmartHealth {
                        status: SmartStatus::Unsupported,
                        temperature_c: None,
                        wear_pct: None,
                        power_on_hours: None,
                        source: "Win32 Storage".into(),
                        note: None,
                    },
                    partitions: vec![PartitionDiag {
                        id: "part:e:".into(),
                        disk_id: "disk:1".into(),
                        mount: Some("E:\\".into()),
                        volume_label: "USB_DATA".into(),
                        device_path: r"\\.\E:".into(),
                        file_system: "exFAT".into(),
                        total_bytes: 64_000_000_000,
                        free_bytes: 32_000_000_000,
                        used_bytes: 32_000_000_000,
                        cluster_bytes: Some(32768),
                        sector_bytes: Some(512),
                        offset_bytes: Some(1_048_576),
                        aligned_4k: Some(true),
                        partition_number: Some(1),
                        partition_style: PartitionStyle::Mbr,
                        is_removable: true,
                        is_read_only: false,
                        is_boot_or_system: false,
                        volume_serial: Some("1122-3344".into()),
                    }],
                },
            ],
        }
    }

    fn click_hit(state: &mut AppState, target: &HitAction) -> TuiAction {
        let rect = state
            .hit_map
            .iter()
            .rev()
            .find(|(_, a)| a == target)
            .map(|(r, _)| *r)
            .expect("Expected HitAction in hit_map");
        handle_mouse_event(
            state,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: rect.x,
                row: rect.y,
                modifiers: KeyModifiers::NONE,
            },
        )
    }

    fn assert_hitboxes_bounded(state: &AppState, w: u16, h: u16) {
        for (r, _) in &state.hit_map {
            assert!(r.width > 0 && r.height > 0, "Zero-sized hitbox: {:?}", r);
            assert!(
                r.right() <= w && r.bottom() <= h,
                "Hitbox {:?} exceeds frame {}x{}",
                r,
                w,
                h
            );
        }
    }

    #[test]
    fn tui_renders_en_and_es_tabs_modals_and_routes_mouse_clicks() {
        let snap = sample_snapshot();
        let mut state = AppState::new(Config::default(), vec![snap.disk.clone()], 0);
        assert_eq!(state.lang, Language::En);
        assert_eq!(state.theme, theme::ThemeMode::NightCold);

        // Also test loading splash across breakpoints before snapshot arrives
        for (w, h) in [(55u16, 18u16), (78, 28), (160, 45)] {
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);
        }

        state.is_scanning = false;
        state.snapshot = Some(snap);
        state.activity = Some(sample_activity());
        state.diagnostics = Some(sample_diagnostics());
        let sample_days: Vec<DailyWriteBucket> = (0..30)
            .map(|i| DailyWriteBucket {
                date_label: format!("11-{:02}", (i + 1).min(30)),
                bytes: (i as u64 + 1) * 10_000_000,
                files: i as u64 + 2,
            })
            .collect();
        state.folder_timelines.insert(
            "__total__".into(),
            FolderDailyTimeline {
                key: "__total__".into(),
                label: "TOTAL".into(),
                days: sample_days,
                total_30d_bytes: 4_650_000_000,
                total_30d_files: 495,
                scanned_files: 495,
                truncated: false,
            },
        );
        state.is_diag_loading = false;
        state.anim_progress = 1.0;

        for (w, h) in [
            (55u16, 18u16),
            (78, 28),
            (95, 32),
            (120, 38),
            (200, 55),
        ] {
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();

            for th in [
                theme::ThemeMode::NightCold,
                theme::ThemeMode::WarmCream,
                theme::ThemeMode::CrimsonDark,
            ] {
                state.theme = th;
                for tab in Tab::ALL {
                    state.tab = tab;
                    terminal.draw(|f| ui::render(f, &mut state)).unwrap();
                    assert_hitboxes_bounded(&state, w, h);
                }
            }
            state.theme = theme::ThemeMode::NightCold;

            // Theme button click cycles NightCold -> WarmCream -> CrimsonDark -> NightCold
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_eq!(
                click_hit(&mut state, &HitAction::CycleTheme),
                TuiAction::SaveConfig
            );
            assert_eq!(state.theme, theme::ThemeMode::WarmCream);
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::CycleTheme);
            assert_eq!(state.theme, theme::ThemeMode::CrimsonDark);
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::CycleTheme);
            assert_eq!(state.theme, theme::ThemeMode::NightCold);

            // Toggle language via header button click (EN -> ES -> EN)
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            let act = click_hit(&mut state, &HitAction::ToggleLanguage);
            assert_eq!(act, TuiAction::SaveConfig);
            assert_eq!(state.lang, Language::Es);
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);

            click_hit(&mut state, &HitAction::ToggleLanguage);
            assert_eq!(state.lang, Language::En);

            // Switch to Caches tab via mouse
            state.tab = Tab::Overview;
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::SelectTab(Tab::Caches));
            assert_eq!(state.tab, Tab::Caches);

            // Check c_cache and verify protected item stays uncheckable
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::ToggleCheckbox("c_cache".into()));
            assert!(state.checked_ids.contains("c_cache"));
            assert_eq!(state.selected_bytes_sum(), 30_000_000_000);

            click_hit(&mut state, &HitAction::ToggleCheckbox("c_prot".into()));
            assert!(!state.checked_ids.contains("c_prot"));

            // Clicking Tasks jumps to Activity tab with focused folder filter
            if w < 66 {
                terminal.draw(|f| ui::render(f, &mut state)).unwrap();
                click_hit(&mut state, &HitAction::ToggleDetailOverlay);
            }
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            let act = click_hit(&mut state, &HitAction::InspectSelectedFolderTasks);
            assert_eq!(act, TuiAction::SyncActivityFocus);
            assert_eq!(state.tab, Tab::Activity);
            assert!(!state.detail_overlay_open);
            assert_eq!(state.activity_filter, state::ActivityFilter::Folder);
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);

            // Toggle pause on Activity tab
            click_hit(&mut state, &HitAction::ToggleActivityPause);
            assert!(state.activity_paused);
            click_hit(&mut state, &HitAction::ToggleActivityPause);
            assert!(!state.activity_paused);

            // Switch to Diagnostics tab and test filter, refresh, and Quick R/W Test trigger
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::SelectTab(Tab::Diagnostics));
            assert_eq!(state.tab, Tab::Diagnostics);
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);

            click_hit(&mut state, &HitAction::CycleDiagFilter);
            assert_eq!(state.diag_filter, state::DiagFilter::Internal);
            click_hit(&mut state, &HitAction::CycleDiagFilter);
            assert_eq!(state.diag_filter, state::DiagFilter::Usb);
            click_hit(&mut state, &HitAction::CycleDiagFilter);
            assert_eq!(state.diag_filter, state::DiagFilter::All);

            let act = click_hit(&mut state, &HitAction::RefreshDiagnostics);
            assert_eq!(act, TuiAction::RefreshDiagnostics);
            state.is_diag_loading = false;

            state.selected_row = 1;
            if w < 66 {
                terminal.draw(|f| ui::render(f, &mut state)).unwrap();
                click_hit(&mut state, &HitAction::ToggleDetailOverlay);
            }
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            let act = click_hit(&mut state, &HitAction::RunQuickBench);
            assert!(matches!(act, TuiAction::StartQuickBench { .. }));
            assert!(state.is_benching);
            state.is_benching = false;

            // Switch to History tab (7. History) and test interactive Braille chart & controls
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::SelectTab(Tab::History));
            assert_eq!(state.tab, Tab::History);
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);

            click_hit(&mut state, &HitAction::CycleHistorySeries);
            assert_eq!(state.history_series, state::HistorySeries::WriteOnly);
            click_hit(&mut state, &HitAction::CycleHistorySeries);
            assert_eq!(state.history_series, state::HistorySeries::ReadOnly);
            click_hit(&mut state, &HitAction::CycleHistorySeries);
            assert_eq!(state.history_series, state::HistorySeries::Both);

            click_hit(&mut state, &HitAction::CycleHistoryZoom);
            assert_eq!(state.history_zoom, state::HistoryZoom::Sec120);
            click_hit(&mut state, &HitAction::CycleHistoryZoom);
            assert_eq!(state.history_zoom, state::HistoryZoom::All);
            click_hit(&mut state, &HitAction::CycleHistoryZoom);
            click_hit(&mut state, &HitAction::CycleHistoryZoom);
            assert_eq!(state.history_zoom, state::HistoryZoom::Sec60);

            click_hit(&mut state, &HitAction::ToggleHistoryCompareDisk);
            assert!(!state.history_compare_disk);
            click_hit(&mut state, &HitAction::ToggleHistoryCompareDisk);
            assert!(state.history_compare_disk);

            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            if state.history_plot_rect.is_some() {
                click_hit(&mut state, &HitAction::ScrubHistoryChart);
                assert!(state.history_cursor.is_some());
                handle_key_event(&mut state, KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
                assert!(state.history_cursor.is_some());
                handle_key_event(&mut state, KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
                assert!(state.history_cursor.is_none());
            }

            click_hit(&mut state, &HitAction::ToggleHistoryMode);
            assert_eq!(state.history_mode, state::HistoryMode::Daily30d);
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);
            if state.history_plot_rect.is_some() {
                click_hit(&mut state, &HitAction::ScrubHistoryChart);
                assert!(state.history_cursor.is_some());
            }
            click_hit(&mut state, &HitAction::ToggleHistoryMode);
            assert_eq!(state.history_mode, state::HistoryMode::LiveIo);
            assert!(state.history_cursor.is_none());

            // Switch back to Caches for selection/confirm test
            click_hit(&mut state, &HitAction::SelectTab(Tab::Caches));

            // In Compact mode (ListOnly), Detail overlay toggle works
            if w < 66 {
                terminal.draw(|f| ui::render(f, &mut state)).unwrap();
                click_hit(&mut state, &HitAction::ToggleDetailOverlay);
                assert!(state.detail_overlay_open);
                terminal.draw(|f| ui::render(f, &mut state)).unwrap();
                assert_hitboxes_bounded(&state, w, h);
                click_hit(&mut state, &HitAction::ToggleDetailOverlay);
                assert!(!state.detail_overlay_open);
            }

            // Confirm modal opens with Cancel focused by default
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::DeleteCheckedSelection);
            assert!(matches!(
                state.modal,
                Modal::ConfirmClean {
                    focus_cancel: true,
                    ..
                }
            ));

            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);
            let act = handle_key_event(
                &mut state,
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            );
            assert_eq!(act, TuiAction::None);
            assert!(matches!(state.modal, Modal::None));

            // Margin modal preset + Save
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            click_hit(&mut state, &HitAction::OpenMarginModal);
            assert!(matches!(state.modal, Modal::MarginSettings { .. }));
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);
            click_hit(&mut state, &HitAction::SetMarginPreset("20%"));
            let act = click_hit(&mut state, &HitAction::SaveMarginModal);
            assert_eq!(act, TuiAction::SaveConfig);
            assert_eq!(state.config.margin, MarginTarget::Percent(20.0));
            assert!(matches!(state.modal, Modal::None));

            state.modal = Modal::Help;
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);

            state.modal = Modal::CleanResult {
                report: crate::cleaner::CleanReport {
                    dry_run: true,
                    mode: crate::cleaner::DeleteMode::Trash,
                    total_targeted_bytes: 30_000_000_000,
                    total_freed_bytes: 30_000_000_000,
                    total_skipped_items: 0,
                    results: vec![crate::cleaner::CleanItemResult {
                        id: "c_cache".into(),
                        name: "NVIDIA DXCache".into(),
                        path: PathBuf::from("C:\\DXCache"),
                        bytes_target: 30_000_000_000,
                        bytes_freed: 30_000_000_000,
                        skipped_items: 0,
                        status: "simulated".into(),
                        error: None,
                    }],
                    audit_log_path: None,
                },
            };
            terminal.draw(|f| ui::render(f, &mut state)).unwrap();
            assert_hitboxes_bounded(&state, w, h);

            state.modal = Modal::None;
            state.checked_ids.clear();
        }
    }

    #[test]
    fn key_release_and_paste_do_not_duplicate_characters() {
        use crossterm::event::KeyEventKind;

        let snap = sample_snapshot();
        let mut state = AppState::new(Config::default(), vec![snap.disk.clone()], 0);
        state.is_scanning = false;
        state.snapshot = Some(snap);

        // Simulate '/' then typing "hola" with both Press and Release events (as Windows emits)
        handle_key_event(
            &mut state,
            KeyEvent::new_with_kind(
                KeyCode::Char('/'),
                KeyModifiers::NONE,
                KeyEventKind::Press,
            ),
        );
        handle_key_event(
            &mut state,
            KeyEvent::new_with_kind(
                KeyCode::Char('/'),
                KeyModifiers::NONE,
                KeyEventKind::Release,
            ),
        );
        assert!(state.search_focused);

        for ch in ['h', 'o', 'l', 'a'] {
            handle_key_event(
                &mut state,
                KeyEvent::new_with_kind(
                    KeyCode::Char(ch),
                    KeyModifiers::NONE,
                    KeyEventKind::Press,
                ),
            );
            handle_key_event(
                &mut state,
                KeyEvent::new_with_kind(
                    KeyCode::Char(ch),
                    KeyModifiers::NONE,
                    KeyEventKind::Release,
                ),
            );
        }
        // Ctrl+V press/release should not inject 'v' into search_query
        handle_key_event(
            &mut state,
            KeyEvent::new_with_kind(
                KeyCode::Char('v'),
                KeyModifiers::CONTROL,
                KeyEventKind::Press,
            ),
        );
        handle_key_event(
            &mut state,
            KeyEvent::new_with_kind(
                KeyCode::Char('v'),
                KeyModifiers::CONTROL,
                KeyEventKind::Release,
            ),
        );
        assert_eq!(state.search_query, "hola");

        // Bracketed paste delivers cleaned text once
        handle_paste_event(&mut state, " mundo\r\n");
        assert_eq!(state.search_query, "hola mundo");

        // MarginSettings modal also ignores Release events and accepts Paste
        state.search_focused = false;
        state.modal = Modal::MarginSettings {
            input: String::new(),
            error: None,
        };
        for ch in ['2', '0', '%'] {
            handle_key_event(
                &mut state,
                KeyEvent::new_with_kind(
                    KeyCode::Char(ch),
                    KeyModifiers::NONE,
                    KeyEventKind::Press,
                ),
            );
            handle_key_event(
                &mut state,
                KeyEvent::new_with_kind(
                    KeyCode::Char(ch),
                    KeyModifiers::NONE,
                    KeyEventKind::Release,
                ),
            );
        }
        if let Modal::MarginSettings { ref input, .. } = state.modal {
            assert_eq!(input, "20%");
        } else {
            panic!("Expected MarginSettings modal");
        }

        // Release Space on Caches tab must not toggle checkboxes
        state.modal = Modal::None;
        state.tab = Tab::Caches;
        state.selected_row = 0;
        handle_key_event(
            &mut state,
            KeyEvent::new_with_kind(
                KeyCode::Char(' '),
                KeyModifiers::NONE,
                KeyEventKind::Release,
            ),
        );
        assert!(state.checked_ids.is_empty());
    }

    #[test]
    fn no_emojis_in_source_files() {
        fn check_dir(dir: &std::path::Path) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let p = entry.path();
                if p.is_dir() {
                    check_dir(&p);
                } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                    let content = std::fs::read_to_string(&p).unwrap();
                    for ch in content.chars() {
                        let cp = ch as u32;
                        let is_emoji_block = (0x1F300..=0x1FAFF).contains(&cp)
                            || (0x2600..=0x26FF).contains(&cp);
                        let is_forbidden_misc = matches!(
                            cp,
                            0x2700..=0x2712 | 0x2714..=0x27BF
                        );
                        assert!(
                            !is_emoji_block && !is_forbidden_misc,
                            "Forbidden emoji/symbol '{}' (U+{:04X}) found in {}",
                            ch,
                            cp,
                            p.display()
                        );
                    }
                }
            }
        }
        check_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").as_path());
    }
}
