use crate::cleaner::normalize_for_compare;
use crate::models::{
    ActivitySnapshot, DiskIoSample, FolderIoSample, FolderRelation, ProcessActivity,
};
use chrono::Local;
use std::collections::{HashMap, VecDeque};
#[cfg(any(unix, test))]
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const MAX_HISTORY_SAMPLES: usize = 240;
const MAX_TRACKED_FOLDERS: usize = 80;
const MAX_REPORTED_PROCESSES: usize = 120;

#[derive(Debug, Clone)]
struct NormalizedWatch {
    label: String,
    path: PathBuf,
    norm: String,
}

#[derive(Debug, Clone)]
struct OpenHandleMatch {
    relation: FolderRelation,
    matched_path: PathBuf,
    service_name: Option<String>,
}

pub struct ActivityMonitor {
    sys: System,
    last_refresh: Instant,
    initialized: bool,
    history: VecDeque<DiskIoSample>,
    folder_histories: HashMap<String, VecDeque<FolderIoSample>>,
    session_written: HashMap<u32, u64>,
    #[cfg(unix)]
    prev_diskstats: Option<(u64, u64)>,
}

impl ActivityMonitor {
    pub fn new() -> Self {
        Self {
            sys: System::new(),
            last_refresh: Instant::now(),
            initialized: false,
            history: VecDeque::with_capacity(MAX_HISTORY_SAMPLES),
            folder_histories: HashMap::new(),
            session_written: HashMap::new(),
            #[cfg(unix)]
            prev_diskstats: None,
        }
    }

    pub fn sample(
        &mut self,
        watched_folders: &[(String, PathBuf)],
        focus_path: Option<&Path>,
    ) -> ActivitySnapshot {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refresh);
        let interval_ms = elapsed.as_millis().max(1) as u64;
        let dt_secs = elapsed.as_secs_f64().max(0.05);

        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_disk_usage()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_cwd(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );

        let mut watches: Vec<NormalizedWatch> = Vec::with_capacity(watched_folders.len() + 1);
        if let Some(fp) = focus_path {
            let norm = normalize_for_compare(fp);
            if !norm.is_empty() {
                let label = fp
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(String::from)
                    .unwrap_or_else(|| fp.display().to_string());
                watches.push(NormalizedWatch {
                    label,
                    path: fp.to_path_buf(),
                    norm,
                });
            }
        }
        for (label, path) in watched_folders {
            let norm = normalize_for_compare(path);
            if !norm.is_empty() {
                watches.push(NormalizedWatch {
                    label: label.clone(),
                    path: path.clone(),
                    norm,
                });
            }
        }
        // Sort longest prefix first so specific sub-entries win over broad containers.
        watches.sort_by(|a, b| b.norm.len().cmp(&a.norm.len()));

        let open_handles = match focus_path {
            Some(fp) => inspect_open_handles(fp),
            None => HashMap::new(),
        };

        let mut processes = Vec::new();
        let mut proc_write_sum: u64 = 0;
        let mut proc_read_sum: u64 = 0;
        let mut active_writers: usize = 0;
        let mut active_readers: usize = 0;
        let mut linked_count: usize = 0;

        for (pid, proc_ref) in self.sys.processes() {
            let pid_u32 = pid.as_u32();
            let du = proc_ref.disk_usage();

            let (write_bps, read_bps) = if self.initialized {
                let w = ((du.written_bytes as f64) / dt_secs).round() as u64;
                let r = ((du.read_bytes as f64) / dt_secs).round() as u64;
                (w, r)
            } else {
                (0, 0)
            };

            let sess_entry = self.session_written.entry(pid_u32).or_insert(0);
            if self.initialized {
                *sess_entry = sess_entry.saturating_add(du.written_bytes);
            }

            if write_bps > 0 {
                active_writers += 1;
            }
            if read_bps > 0 {
                active_readers += 1;
            }
            proc_write_sum = proc_write_sum.saturating_add(write_bps);
            proc_read_sum = proc_read_sum.saturating_add(read_bps);

            let exe_path = proc_ref.exe().map(|p| p.to_path_buf());
            let cwd_path = proc_ref.cwd().map(|p| p.to_path_buf());
            let mut relation: Option<FolderRelation> = None;
            let mut matched_folder_label: Option<String> = None;
            let mut matched_path: Option<PathBuf> = None;
            let mut service_name: Option<String> = None;

            if let Some(hm) = open_handles.get(&pid_u32) {
                relation = Some(hm.relation);
                matched_path = Some(hm.matched_path.clone());
                service_name = hm.service_name.clone();
                if let Some(fp) = focus_path {
                    matched_folder_label = Some(
                        fp.file_name()
                            .and_then(|s| s.to_str())
                            .map(String::from)
                            .unwrap_or_else(|| fp.display().to_string()),
                    );
                }
            }

            if relation.is_none() && !watches.is_empty() {
                if let Some(ref exe) = exe_path {
                    let exe_norm = normalize_for_compare(exe);
                    if let Some(w) = best_prefix_match(&exe_norm, &watches) {
                        relation = Some(FolderRelation::Executable);
                        matched_folder_label = Some(w.label.clone());
                        matched_path = Some(w.path.clone());
                    }
                }
            }

            if relation.is_none() && !watches.is_empty() {
                if let Some(ref cwd) = cwd_path {
                    let cwd_norm = normalize_for_compare(cwd);
                    if let Some(w) = best_prefix_match(&cwd_norm, &watches) {
                        relation = Some(FolderRelation::WorkingDir);
                        matched_folder_label = Some(w.label.clone());
                        matched_path = Some(w.path.clone());
                    }
                }
            }

            if relation.is_none() && !watches.is_empty() {
                for arg in proc_ref.cmd() {
                    let arg_str = arg.to_string_lossy();
                    if arg_str.contains('\\') || arg_str.contains('/') {
                        let arg_norm = normalize_for_compare(Path::new(arg_str.as_ref()));
                        if let Some(w) = best_prefix_match(&arg_norm, &watches) {
                            relation = Some(FolderRelation::CommandArg);
                            matched_folder_label = Some(w.label.clone());
                            matched_path = Some(w.path.clone());
                            break;
                        }
                    }
                }
            }

            if relation.is_some() {
                linked_count += 1;
            }

            let is_interesting = relation.is_some()
                || write_bps > 0
                || read_bps > 0
                || du.total_written_bytes > 0
                || *sess_entry > 0;
            if !is_interesting {
                continue;
            }

            processes.push(ProcessActivity {
                pid: pid_u32,
                name: proc_ref.name().to_string_lossy().into_owned(),
                service_name,
                exe_path,
                write_bps,
                read_bps,
                session_written_bytes: *sess_entry,
                total_written_bytes: du.total_written_bytes,
                total_read_bytes: du.total_read_bytes,
                relation,
                matched_folder_label,
                matched_path,
            });
        }

        // Prune dead PIDs from session_written map.
        let alive: std::collections::HashSet<u32> =
            self.sys.processes().keys().map(|p| p.as_u32()).collect();
        self.session_written.retain(|pid, _| alive.contains(pid));

        let (total_write_bps, total_read_bps) = self.compute_system_totals(
            proc_write_sum,
            proc_read_sum,
            dt_secs,
        );

        processes.sort_by(|a, b| {
            let a_linked = a.relation.is_some();
            let b_linked = b.relation.is_some();
            b_linked
                .cmp(&a_linked)
                .then_with(|| (b.write_bps > 0).cmp(&(a.write_bps > 0)))
                .then_with(|| {
                    (b.write_bps.saturating_add(b.read_bps))
                        .cmp(&(a.write_bps.saturating_add(a.read_bps)))
                })
                .then_with(|| b.total_written_bytes.cmp(&a.total_written_bytes))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        processes.truncate(MAX_REPORTED_PROCESSES);

        let now_str = Local::now().format("%H:%M:%S").to_string();
        if self.initialized {
            let mut tick_folder_stats: HashMap<String, (u64, u64, usize)> = HashMap::new();
            for p in &processes {
                let Some(ref mp) = p.matched_path else {
                    continue;
                };
                let mp_norm = normalize_for_compare(mp);
                if mp_norm.is_empty() {
                    continue;
                }
                let mut hit_watch = false;
                for w in &watches {
                    if path_matches_prefix(&mp_norm, &w.norm) {
                        hit_watch = true;
                        let entry = tick_folder_stats.entry(w.norm.clone()).or_insert((0, 0, 0));
                        entry.0 = entry.0.saturating_add(p.write_bps);
                        entry.1 = entry.1.saturating_add(p.read_bps);
                        entry.2 = entry.2.saturating_add(1);
                    }
                }
                if !hit_watch {
                    let entry = tick_folder_stats.entry(mp_norm).or_insert((0, 0, 0));
                    entry.0 = entry.0.saturating_add(p.write_bps);
                    entry.1 = entry.1.saturating_add(p.read_bps);
                    entry.2 = entry.2.saturating_add(1);
                }
            }

            for (key, &(wb, rb, cnt)) in &tick_folder_stats {
                if !self.folder_histories.contains_key(key) && (wb > 0 || rb > 0 || cnt > 0) {
                    let mut backfilled: VecDeque<FolderIoSample> = self
                        .history
                        .iter()
                        .map(|h| FolderIoSample {
                            timestamp: h.timestamp.clone(),
                            write_bps: 0,
                            read_bps: 0,
                            active_procs: 0,
                        })
                        .collect();
                    if backfilled.len() >= MAX_HISTORY_SAMPLES {
                        let excess = backfilled.len() + 1 - MAX_HISTORY_SAMPLES;
                        backfilled.drain(..excess);
                    }
                    self.folder_histories.insert(key.clone(), backfilled);
                }
            }

            for (key, buf) in &mut self.folder_histories {
                let (wb, rb, cnt) = tick_folder_stats.get(key).copied().unwrap_or((0, 0, 0));
                if buf.len() >= MAX_HISTORY_SAMPLES {
                    buf.pop_front();
                }
                buf.push_back(FolderIoSample {
                    timestamp: now_str.clone(),
                    write_bps: wb,
                    read_bps: rb,
                    active_procs: cnt,
                });
            }

            if self.folder_histories.len() > MAX_TRACKED_FOLDERS {
                let mut idle_keys: Vec<String> = self
                    .folder_histories
                    .iter()
                    .filter(|(_, buf)| {
                        buf.iter()
                            .all(|s| s.write_bps == 0 && s.read_bps == 0 && s.active_procs == 0)
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in idle_keys.drain(..) {
                    if self.folder_histories.len() <= MAX_TRACKED_FOLDERS {
                        break;
                    }
                    self.folder_histories.remove(&k);
                }
            }

            if self.history.len() >= MAX_HISTORY_SAMPLES {
                self.history.pop_front();
            }
            self.history.push_back(DiskIoSample {
                timestamp: now_str,
                write_bps: total_write_bps,
                read_bps: total_read_bps,
                active_writers,
            });
        }

        self.last_refresh = now;
        self.initialized = true;

        let folder_history: HashMap<String, Vec<FolderIoSample>> = self
            .folder_histories
            .iter()
            .map(|(k, v)| (k.clone(), v.iter().cloned().collect()))
            .collect();

        ActivitySnapshot {
            generated_at: Local::now().to_rfc3339(),
            sample_interval_ms: interval_ms,
            focus_path: focus_path.map(|p| p.to_path_buf()),
            total_write_bps,
            total_read_bps,
            active_writers,
            active_readers,
            linked_count,
            processes,
            history: self.history.iter().cloned().collect(),
            folder_history,
        }
    }

    #[cfg(unix)]
    fn compute_system_totals(
        &mut self,
        proc_write_sum: u64,
        proc_read_sum: u64,
        dt_secs: f64,
    ) -> (u64, u64) {
        let cur = read_linux_diskstats_sectors();
        let (disk_r_bps, disk_w_bps) = match (self.prev_diskstats, cur) {
            (Some((pr, pw)), Some((cr, cw))) if self.initialized => {
                let dr = cr.saturating_sub(pr).saturating_mul(512);
                let dw = cw.saturating_sub(pw).saturating_mul(512);
                (
                    ((dr as f64) / dt_secs).round() as u64,
                    ((dw as f64) / dt_secs).round() as u64,
                )
            }
            _ => (0, 0),
        };
        self.prev_diskstats = cur;
        (proc_write_sum.max(disk_w_bps), proc_read_sum.max(disk_r_bps))
    }

    #[cfg(not(unix))]
    fn compute_system_totals(
        &mut self,
        proc_write_sum: u64,
        proc_read_sum: u64,
        _dt_secs: f64,
    ) -> (u64, u64) {
        (proc_write_sum, proc_read_sum)
    }
}

impl Default for ActivityMonitor {
    fn default() -> Self {
        Self::new()
    }
}

pub fn collect_activity_burst(
    watched_folders: &[(String, PathBuf)],
    focus_path: Option<&Path>,
    sample_ms: u64,
    samples: usize,
) -> ActivitySnapshot {
    let mut monitor = ActivityMonitor::new();
    let _ = monitor.sample(watched_folders, focus_path);
    let count = samples.clamp(1, 5);
    let interval = Duration::from_millis(sample_ms.clamp(100, 3000));
    let mut latest = None;
    for _ in 0..count {
        thread::sleep(interval);
        latest = Some(monitor.sample(watched_folders, focus_path));
    }
    latest.expect("count >= 1 guarantees a sample")
}

#[allow(dead_code)]
pub fn collect_activity_once(
    watched_folders: &[(String, PathBuf)],
    focus_path: Option<&Path>,
    sample_ms: u64,
) -> ActivitySnapshot {
    collect_activity_burst(watched_folders, focus_path, sample_ms, 1)
}

pub fn filter_and_sort_activity(
    snap: &mut ActivitySnapshot,
    linked_only: bool,
    writing_only: bool,
    reading_only: bool,
    active_only: bool,
    sort_by: &str,
) {
    snap.processes.retain(|p| {
        if linked_only && p.relation.is_none() {
            return false;
        }
        if writing_only && p.write_bps == 0 {
            return false;
        }
        if reading_only && p.read_bps == 0 {
            return false;
        }
        if active_only && p.write_bps == 0 && p.read_bps == 0 {
            return false;
        }
        true
    });

    match sort_by {
        "write" => snap.processes.sort_by(|a, b| {
            b.write_bps
                .cmp(&a.write_bps)
                .then_with(|| b.read_bps.cmp(&a.read_bps))
                .then_with(|| b.session_written_bytes.cmp(&a.session_written_bytes))
        }),
        "read" => snap.processes.sort_by(|a, b| {
            b.read_bps
                .cmp(&a.read_bps)
                .then_with(|| b.write_bps.cmp(&a.write_bps))
                .then_with(|| b.total_read_bytes.cmp(&a.total_read_bytes))
        }),
        "session" => snap.processes.sort_by(|a, b| {
            b.session_written_bytes
                .cmp(&a.session_written_bytes)
                .then_with(|| b.write_bps.cmp(&a.write_bps))
        }),
        _ => snap.processes.sort_by(|a, b| {
            (b.write_bps.saturating_add(b.read_bps))
                .cmp(&(a.write_bps.saturating_add(a.read_bps)))
                .then_with(|| b.relation.is_some().cmp(&a.relation.is_some()))
                .then_with(|| b.session_written_bytes.cmp(&a.session_written_bytes))
        }),
    }
}

pub fn render_sparkline(values: &[u64], width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let tail: Vec<u64> = if values.len() > width {
        values[values.len() - width..].to_vec()
    } else {
        values.to_vec()
    };
    let max_val = tail.iter().copied().max().unwrap_or(0).max(1);
    let pad = width.saturating_sub(tail.len());
    let mut out = String::with_capacity(width * 3);
    for _ in 0..pad {
        out.push('▁');
    }
    for v in tail {
        if v == 0 {
            out.push('▁');
        } else {
            let idx = ((v as f64 / max_val as f64) * 7.0).round() as usize;
            out.push(BARS[idx.min(7)]);
        }
    }
    out
}

fn best_prefix_match<'a>(candidate_norm: &str, watches: &'a [NormalizedWatch]) -> Option<&'a NormalizedWatch> {
    if candidate_norm.is_empty() {
        return None;
    }
    #[cfg(windows)]
    let sep = '\\';
    #[cfg(not(windows))]
    let sep = '/';

    watches.iter().find(|w| {
        if candidate_norm == w.norm {
            return true;
        }
        if w.norm.ends_with(sep) {
            candidate_norm.starts_with(&w.norm)
        } else {
            candidate_norm.starts_with(&format!("{}{}", w.norm, sep))
        }
    })
}

#[cfg(unix)]
fn read_linux_diskstats_sectors() -> Option<(u64, u64)> {
    let raw = fs::read_to_string("/proc/diskstats").ok()?;
    let mut sectors_read: u64 = 0;
    let mut sectors_written: u64 = 0;
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let dev = cols[2];
        if dev.starts_with("loop") || dev.starts_with("ram") || dev.starts_with("zram") {
            continue;
        }
        if !Path::new("/sys/block").join(dev).exists() {
            continue;
        }
        let r: u64 = cols[5].parse().unwrap_or(0);
        let w: u64 = cols[9].parse().unwrap_or(0);
        sectors_read = sectors_read.saturating_add(r);
        sectors_written = sectors_written.saturating_add(w);
    }
    Some((sectors_read, sectors_written))
}

#[cfg(unix)]
fn inspect_open_handles(focus_path: &Path) -> HashMap<u32, OpenHandleMatch> {
    let mut out = HashMap::new();
    let focus_norm = normalize_for_compare(focus_path);
    if focus_norm.is_empty() || !focus_path.exists() {
        return out;
    }

    let Ok(proc_rd) = fs::read_dir("/proc") else {
        return out;
    };

    for entry in proc_rd.flatten() {
        let name = entry.file_name();
        let Ok(pid) = name.to_string_lossy().parse::<u32>() else {
            continue;
        };
        let proc_dir = entry.path();

        // Check /proc/<pid>/fd/*
        if let Ok(fds) = fs::read_dir(proc_dir.join("fd")) {
            let mut matched_fd: Option<PathBuf> = None;
            for fd in fds.flatten() {
                if let Ok(target) = fs::read_link(fd.path()) {
                    let tnorm = normalize_for_compare(&target);
                    if path_matches_prefix(&tnorm, &focus_norm) {
                        matched_fd = Some(target);
                        break;
                    }
                }
            }
            if let Some(m) = matched_fd {
                out.insert(
                    pid,
                    OpenHandleMatch {
                        relation: FolderRelation::OpenHandle,
                        matched_path: m,
                        service_name: None,
                    },
                );
                continue;
            }
        }

        // Check /proc/<pid>/maps for memory-mapped binaries/libraries in focus_path
        if let Ok(maps) = fs::read_to_string(proc_dir.join("maps")) {
            for line in maps.lines() {
                if let Some(idx) = line.find('/') {
                    let mpath = Path::new(line[idx..].trim());
                    let mnorm = normalize_for_compare(mpath);
                    if path_matches_prefix(&mnorm, &focus_norm) {
                        out.insert(
                            pid,
                            OpenHandleMatch {
                                relation: FolderRelation::OpenHandle,
                                matched_path: mpath.to_path_buf(),
                                service_name: None,
                            },
                        );
                        break;
                    }
                }
            }
        }
    }

    out
}

#[cfg(windows)]
fn inspect_open_handles(focus_path: &Path) -> HashMap<u32, OpenHandleMatch> {
    win_rm::query_open_handles(focus_path)
}

#[cfg(not(any(unix, windows)))]
fn inspect_open_handles(_focus_path: &Path) -> HashMap<u32, OpenHandleMatch> {
    HashMap::new()
}

fn path_matches_prefix(candidate_norm: &str, root_norm: &str) -> bool {
    if candidate_norm == root_norm {
        return true;
    }
    #[cfg(windows)]
    let sep = '\\';
    #[cfg(not(windows))]
    let sep = '/';

    if root_norm.ends_with(sep) {
        candidate_norm.starts_with(root_norm)
    } else {
        candidate_norm.starts_with(&format!("{}{}", root_norm, sep))
    }
}

#[cfg(windows)]
mod win_rm {
    use super::OpenHandleMatch;
    use crate::models::FolderRelation;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::fs;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    const ERROR_MORE_DATA: u32 = 234;
    const MAX_FILES_TO_REGISTER: usize = 48;
    const MAX_AFFECTED_APPS: usize = 128;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmFileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmUniqueProcess {
        dw_process_id: u32,
        process_start_time: RmFileTime,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmProcessInfo {
        process: RmUniqueProcess,
        str_app_name: [u16; 256],
        str_service_short_name: [u16; 64],
        application_type: i32,
        app_status: u32,
        ts_session_id: u32,
        b_restartable: i32,
    }

    impl Default for RmProcessInfo {
        fn default() -> Self {
            Self {
                process: RmUniqueProcess {
                    dw_process_id: 0,
                    process_start_time: RmFileTime {
                        dw_low_date_time: 0,
                        dw_high_date_time: 0,
                    },
                },
                str_app_name: [0u16; 256],
                str_service_short_name: [0u16; 64],
                application_type: 0,
                app_status: 0,
                ts_session_id: 0,
                b_restartable: 0,
            }
        }
    }

    type FnRmStartSession = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
    type FnRmRegisterResources = unsafe extern "system" fn(
        u32,
        u32,
        *const *const u16,
        u32,
        *const c_void,
        u32,
        *const *const u16,
    ) -> u32;
    type FnRmGetList = unsafe extern "system" fn(
        u32,
        *mut u32,
        *mut u32,
        *mut RmProcessInfo,
        *mut u32,
    ) -> u32;
    type FnRmEndSession = unsafe extern "system" fn(u32) -> u32;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> isize;
        fn GetProcAddress(h_module: isize, lp_proc_name: *const u8) -> *const c_void;
        fn FreeLibrary(h_lib_module: isize) -> i32;
    }

    struct LibGuard(isize);
    impl Drop for LibGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    FreeLibrary(self.0);
                }
            }
        }
    }

    struct SessionGuard {
        handle: u32,
        active: bool,
        end_fn: FnRmEndSession,
    }
    impl Drop for SessionGuard {
        fn drop(&mut self) {
            if self.active {
                unsafe {
                    (self.end_fn)(self.handle);
                }
            }
        }
    }

    pub fn query_open_handles(focus_path: &Path) -> HashMap<u32, OpenHandleMatch> {
        let mut out = HashMap::new();
        let files = collect_candidate_files(focus_path);
        if files.is_empty() {
            return out;
        }

        let dll_wide: Vec<u16> = "rstrtmgr.dll\0".encode_utf16().collect();
        let hmod = unsafe { LoadLibraryW(dll_wide.as_ptr()) };
        if hmod == 0 {
            return out;
        }
        let _lib_guard = LibGuard(hmod);

        unsafe {
            let p_start = GetProcAddress(hmod, b"RmStartSession\0".as_ptr());
            let p_reg = GetProcAddress(hmod, b"RmRegisterResources\0".as_ptr());
            let p_list = GetProcAddress(hmod, b"RmGetList\0".as_ptr());
            let p_end = GetProcAddress(hmod, b"RmEndSession\0".as_ptr());
            if p_start.is_null() || p_reg.is_null() || p_list.is_null() || p_end.is_null() {
                return out;
            }

            let rm_start: FnRmStartSession = std::mem::transmute(p_start);
            let rm_reg: FnRmRegisterResources = std::mem::transmute(p_reg);
            let rm_list: FnRmGetList = std::mem::transmute(p_list);
            let rm_end: FnRmEndSession = std::mem::transmute(p_end);

            let mut session: u32 = 0;
            let mut key_buf = [0u16; 33];
            if rm_start(&mut session, 0, key_buf.as_mut_ptr()) != 0 {
                return out;
            }
            let _sess_guard = SessionGuard {
                handle: session,
                active: true,
                end_fn: rm_end,
            };

            let wide_files: Vec<Vec<u16>> = files
                .iter()
                .map(|p| {
                    let mut w: Vec<u16> = p.as_os_str().encode_wide().collect();
                    w.push(0);
                    w
                })
                .collect();
            let ptrs: Vec<*const u16> = wide_files.iter().map(|w| w.as_ptr()).collect();

            if rm_reg(
                session,
                ptrs.len() as u32,
                ptrs.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
            ) != 0
            {
                return out;
            }

            let mut needed: u32 = 0;
            let mut count: u32 = 0;
            let mut reboot_reasons: u32 = 0;
            let status = rm_list(
                session,
                &mut needed,
                &mut count,
                std::ptr::null_mut(),
                &mut reboot_reasons,
            );
            if status != ERROR_MORE_DATA || needed == 0 {
                return out;
            }

            let cap = (needed as usize).min(MAX_AFFECTED_APPS);
            let mut infos = vec![RmProcessInfo::default(); cap];
            count = cap as u32;
            let status2 = rm_list(
                session,
                &mut needed,
                &mut count,
                infos.as_mut_ptr(),
                &mut reboot_reasons,
            );
            if status2 != 0 && status2 != ERROR_MORE_DATA {
                return out;
            }

            let actual = (count as usize).min(infos.len());
            for info in &infos[..actual] {
                let svc = utf16_cstr_to_string(&info.str_service_short_name);
                out.entry(info.process.dw_process_id)
                    .or_insert_with(|| OpenHandleMatch {
                        relation: FolderRelation::OpenHandle,
                        matched_path: focus_path.to_path_buf(),
                        service_name: if svc.is_empty() { None } else { Some(svc) },
                    });
            }
        }

        out
    }

    fn utf16_cstr_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    fn collect_candidate_files(focus_path: &Path) -> Vec<PathBuf> {
        let Ok(meta) = fs::symlink_metadata(focus_path) else {
            return Vec::new();
        };
        if meta.is_file() {
            return vec![focus_path.to_path_buf()];
        }
        if !meta.is_dir() {
            return Vec::new();
        }

        let mut scored: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
        let Ok(rd) = fs::read_dir(focus_path) else {
            return Vec::new();
        };
        for entry in rd.flatten().take(200) {
            let Ok(m) = entry.metadata() else {
                continue;
            };
            let p = entry.path();
            if m.is_file() {
                let t = m.modified().unwrap_or(std::time::UNIX_EPOCH);
                scored.push((t, p));
            } else if m.is_dir() && scored.len() < 120 {
                if let Ok(sub) = fs::read_dir(&p) {
                    for s_entry in sub.flatten().take(60) {
                        if let Ok(sm) = s_entry.metadata() {
                            if sm.is_file() {
                                let t = sm.modified().unwrap_or(std::time::UNIX_EPOCH);
                                scored.push((t, s_entry.path()));
                            }
                        }
                    }
                }
            }
        }

        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored
            .into_iter()
            .take(MAX_FILES_TO_REGISTER)
            .map(|(_, p)| p)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sparkline_scales_values_cleanly() {
        let empty = render_sparkline(&[], 6);
        assert_eq!(empty.chars().count(), 6);
        assert_eq!(empty, "▁▁▁▁▁▁");

        let line = render_sparkline(&[0, 50, 100], 5);
        assert_eq!(line.chars().count(), 5);
        assert!(line.starts_with("▁▁"));
        assert!(line.ends_with('█'));
    }

    #[test]
    fn activity_monitor_detects_process_and_open_file_safely() {
        let dir = std::env::temp_dir().join(format!("diskguard_act_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("locked_sample.tmp");
        let mut f = fs::File::create(&file_path).unwrap();
        f.write_all(b"diskguard activity check").unwrap();
        f.flush().unwrap();

        let self_pid = std::process::id();
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        let mut monitor = ActivityMonitor::new();
        let watches = if let Some(ref d) = exe_dir {
            vec![("TestBin".to_string(), d.clone())]
        } else {
            Vec::new()
        };

        let _baseline = monitor.sample(&watches, Some(&dir));
        let snap = monitor.sample(&watches, Some(&dir));

        assert!(snap.history.len() <= 1);
        #[cfg(unix)]
        {
            let found_self = snap
                .processes
                .iter()
                .any(|p| p.pid == self_pid && p.relation == Some(FolderRelation::OpenHandle));
            assert!(found_self, "Expected Linux /proc fd scan to detect current PID");
        }
        #[cfg(windows)]
        {
            // Ensure Windows RestartManager + sysinfo path match works without errors.
            if let Some(ref d) = exe_dir {
                let snap_exe = monitor.sample(&watches, Some(d));
                let matched_self = snap_exe
                    .processes
                    .iter()
                    .any(|p| p.pid == self_pid && p.relation.is_some());
                assert!(matched_self, "Expected Windows process match on exe folder");
            }
        }

        drop(f);
        let _ = fs::remove_dir_all(&dir);
    }
}
