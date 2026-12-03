use crate::cleaner::normalize_for_compare;
use crate::models::FolderIoSample;
use crate::platform::format_system_time_iso;
use crate::scanner::is_reparse_or_symlink;
use anyhow::Result;
use chrono::{Duration, Local};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedHistoryEntry {
    pub timestamp: String,
    pub mount: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub write_bps: u64,
    pub read_bps: u64,
    pub apps_bytes: u64,
    pub caches_bytes: u64,
}

pub fn history_log_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("diskguard")
        .join("history.jsonl")
}

pub fn load_persisted_history(mount: &str, max_entries: usize) -> Vec<PersistedHistoryEntry> {
    let path = history_log_path();
    let Ok(file) = fs::File::open(path) else {
        return Vec::new();
    };
    let target_norm = normalize_for_compare(Path::new(mount));
    let reader = BufReader::new(file);
    let mut ring: VecDeque<PersistedHistoryEntry> = VecDeque::with_capacity(max_entries.max(1));

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<PersistedHistoryEntry>(trimmed) else {
            continue;
        };
        let entry_norm = normalize_for_compare(Path::new(&entry.mount));
        if !target_norm.is_empty() && entry_norm != target_norm {
            continue;
        }
        if ring.len() >= max_entries.max(1) {
            ring.pop_front();
        }
        ring.push_back(entry);
    }

    ring.into_iter().collect()
}

pub fn append_persisted_history(entry: &PersistedHistoryEntry) -> Result<()> {
    let path = history_log_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
    writeln!(f, "{}", serde_json::to_string(entry)?)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyWriteBucket {
    pub date_label: String,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderDailyTimeline {
    pub key: String,
    #[allow(dead_code)]
    pub label: String,
    pub days: Vec<DailyWriteBucket>,
    pub total_30d_bytes: u64,
    pub total_30d_files: u64,
    pub scanned_files: u64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentWrittenFile {
    pub path: PathBuf,
    pub bytes: u64,
    pub modified_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentWrittenFolder {
    pub path: PathBuf,
    pub label: String,
    pub bytes_written: u64,
    pub file_count: u64,
    pub newest_mtime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentWritesReport {
    pub generated_at: String,
    pub window_hours: u64,
    pub roots: Vec<PathBuf>,
    pub total_recent_bytes: u64,
    pub total_recent_files: u64,
    pub scanned_files: u64,
    pub truncated: bool,
    pub top_folders: Vec<RecentWrittenFolder>,
    pub recent_files: Vec<RecentWrittenFile>,
}

pub fn build_folder_daily_timeline(
    key: &str,
    path: &Path,
    label: &str,
    max_files: usize,
    time_budget_ms: u64,
) -> FolderDailyTimeline {
    build_multi_root_daily_timeline(
        key,
        label,
        &[path.to_path_buf()],
        max_files,
        time_budget_ms,
    )
}

pub fn build_total_daily_timeline(
    paths: &[(String, PathBuf)],
    max_files: usize,
    time_budget_ms: u64,
) -> FolderDailyTimeline {
    let mut seen: HashSet<String> = HashSet::new();
    let mut roots = Vec::new();
    for (_, p) in paths {
        let norm = normalize_for_compare(p);
        if !norm.is_empty() && seen.insert(norm) {
            roots.push(p.clone());
        }
    }
    build_multi_root_daily_timeline(
        "__total__",
        "TOTAL",
        &roots,
        max_files,
        time_budget_ms,
    )
}

fn build_multi_root_daily_timeline(
    key: &str,
    label: &str,
    roots: &[PathBuf],
    max_files: usize,
    time_budget_ms: u64,
) -> FolderDailyTimeline {
    let now_local = Local::now();
    let now_sys = SystemTime::now();
    let mut days: Vec<DailyWriteBucket> = (0..30)
        .map(|i| {
            let d = now_local - Duration::days((29 - i) as i64);
            DailyWriteBucket {
                date_label: d.format("%m-%d").to_string(),
                bytes: 0,
                files: 0,
            }
        })
        .collect();

    let mut stack: Vec<PathBuf> = roots
        .iter()
        .filter(|p| p.exists())
        .cloned()
        .collect();
    let mut visited_dirs: HashSet<String> = HashSet::new();
    let start = Instant::now();
    let mut scanned_files: u64 = 0;
    let mut total_30d_bytes: u64 = 0;
    let mut total_30d_files: u64 = 0;
    let mut truncated = false;

    while let Some(cur) = stack.pop() {
        if scanned_files >= max_files as u64
            || start.elapsed().as_millis() >= time_budget_ms as u128
        {
            truncated = true;
            break;
        }
        let norm = normalize_for_compare(&cur);
        if !norm.is_empty() && !visited_dirs.insert(norm) {
            continue;
        }

        if cur.is_file() {
            if let Ok(meta) = fs::symlink_metadata(&cur) {
                if !meta.file_type().is_symlink() {
                    record_file_mtime(
                        &meta,
                        now_sys,
                        &mut days,
                        &mut total_30d_bytes,
                        &mut total_30d_files,
                    );
                    scanned_files += 1;
                }
            }
            continue;
        }

        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            if scanned_files >= max_files as u64
                || start.elapsed().as_millis() >= time_budget_ms as u128
            {
                truncated = true;
                break;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let ep = entry.path();
            if ft.is_dir() {
                stack.push(ep);
            } else if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    record_file_mtime(
                        &meta,
                        now_sys,
                        &mut days,
                        &mut total_30d_bytes,
                        &mut total_30d_files,
                    );
                    scanned_files += 1;
                }
            }
        }
    }

    FolderDailyTimeline {
        key: key.to_string(),
        label: label.to_string(),
        days,
        total_30d_bytes,
        total_30d_files,
        scanned_files,
        truncated,
    }
}

fn record_file_mtime(
    meta: &fs::Metadata,
    now_sys: SystemTime,
    days: &mut [DailyWriteBucket],
    total_bytes: &mut u64,
    total_files: &mut u64,
) {
    let Ok(mtime) = meta.modified() else {
        return;
    };
    let age_secs = now_sys
        .duration_since(mtime)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if age_secs < 30 * 86_400 {
        let age_days = (age_secs / 86_400).min(29) as usize;
        let idx = 29usize.saturating_sub(age_days);
        let len = meta.len();
        days[idx].bytes = days[idx].bytes.saturating_add(len);
        days[idx].files = days[idx].files.saturating_add(1);
        *total_bytes = total_bytes.saturating_add(len);
        *total_files = total_files.saturating_add(1);
    }
}

#[derive(Clone, Copy)]
pub struct BrailleSeries<'a> {
    pub values: &'a [f64],
    pub color: Color,
    pub fill_area: bool,
}

pub fn col_to_sample_index(rel_col: u16, plot_width: u16, sample_count: usize) -> usize {
    if sample_count <= 1 || plot_width <= 1 {
        return 0;
    }
    let x = (rel_col as usize).min(plot_width as usize - 1);
    let max_col = plot_width as usize - 1;
    let max_idx = sample_count - 1;
    (x * max_idx + max_col / 2) / max_col
}

fn sample_to_col(idx: usize, sample_count: usize, plot_width: usize) -> usize {
    if sample_count <= 1 || plot_width <= 1 {
        return 0;
    }
    let idx = idx.min(sample_count - 1);
    (idx * (plot_width - 1) + (sample_count - 1) / 2) / (sample_count - 1)
}

fn set_braille_dot(cells: &mut [u8], width: usize, px: usize, py: usize, pw: usize, ph: usize) {
    if px >= pw || py >= ph {
        return;
    }
    let cx = px / 2;
    let cy = py / 4;
    let dx = px % 2;
    let dy = py % 4;
    let bit = match (dx, dy) {
        (0, 0) => 0x01,
        (0, 1) => 0x02,
        (0, 2) => 0x04,
        (0, 3) => 0x40,
        (1, 0) => 0x08,
        (1, 1) => 0x10,
        (1, 2) => 0x20,
        (1, 3) => 0x80,
        _ => 0,
    };
    cells[cy * width + cx] |= bit;
}

fn draw_bresenham(
    cells: &mut [u8],
    owners: &mut [Option<Color>],
    color: Color,
    width: usize,
    pw: usize,
    ph: usize,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
) {
    let mut x = x0 as isize;
    let mut y = y0 as isize;
    let tx = x1 as isize;
    let ty = y1 as isize;
    let dx = (tx - x).abs();
    let sx = if x < tx { 1 } else { -1 };
    let dy = -(ty - y).abs();
    let sy = if y < ty { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        if x >= 0 && y >= 0 && (x as usize) < pw && (y as usize) < ph {
            let px = x as usize;
            let py = y as usize;
            set_braille_dot(cells, width, px, py, pw, ph);
            owners[(py / 4) * width + (px / 2)] = Some(color);
        }
        if x == tx && y == ty {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_braille_chart(
    width: usize,
    height: usize,
    series: &[BrailleSeries<'_>],
    max_val: f64,
    cursor_idx: Option<usize>,
    sample_count: usize,
    grid_color: Color,
    cursor_color: Color,
) -> Vec<Line<'static>> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let pw = width * 2;
    let ph = height * 4;
    let max_v = if max_val > 0.0 { max_val } else { 1.0 };

    let mut cells = vec![0u8; width * height];
    let mut owners: Vec<Option<Color>> = vec![None; width * height];
    let mut primary_cursor_cy: Option<usize> = None;

    let value_to_py = |v: f64| -> usize {
        let ratio = (v / max_v).clamp(0.0, 1.0);
        let y_from_bottom = (ratio * (ph.saturating_sub(1)) as f64).round() as usize;
        ph.saturating_sub(1).saturating_sub(y_from_bottom)
    };

    let cursor_col = cursor_idx.map(|ci| sample_to_col(ci, sample_count.max(1), width));

    // Draw background series first and primary series last so primary owns cell colors.
    for (s_idx, ser) in series.iter().enumerate().rev() {
        let vals = ser.values;
        if vals.is_empty() {
            continue;
        }
        let pts: Vec<(usize, usize)> = if vals.len() == 1 {
            vec![(0, value_to_py(vals[0]))]
        } else {
            vals.iter()
                .enumerate()
                .map(|(i, &v)| {
                    let px = (i * (pw.saturating_sub(1))) / (vals.len() - 1);
                    let py = value_to_py(v);
                    (px, py)
                })
                .collect()
        };

        if ser.fill_area {
            for &(px, py) in &pts {
                for fill_y in (py..ph).step_by(2) {
                    set_braille_dot(&mut cells, width, px, fill_y, pw, ph);
                    let cell_idx = (fill_y / 4) * width + (px / 2);
                    if owners[cell_idx].is_none() {
                        owners[cell_idx] = Some(ser.color);
                    }
                }
            }
        }

        for pair in pts.windows(2) {
            draw_bresenham(
                &mut cells,
                &mut owners,
                ser.color,
                width,
                pw,
                ph,
                pair[0].0,
                pair[0].1,
                pair[1].0,
                pair[1].1,
            );
        }
        if pts.len() == 1 {
            let (px, py) = pts[0];
            set_braille_dot(&mut cells, width, px, py, pw, ph);
            owners[(py / 4) * width + (px / 2)] = Some(ser.color);
        }

        if s_idx == 0 {
            if let Some(ci) = cursor_idx {
                let clamped = ci.min(vals.len().saturating_sub(1));
                primary_cursor_cy = Some(value_to_py(vals[clamped]) / 4);
            }
        }
    }

    let mid_row = height / 2;
    let mut lines = Vec::with_capacity(height);
    for cy in 0..height {
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(width);
        for cx in 0..width {
            let idx = cy * width + cx;
            let mask = cells[idx];
            if cursor_col == Some(cx) {
                if primary_cursor_cy == Some(cy) {
                    spans.push(Span::styled(
                        "◆",
                        Style::default()
                            .fg(cursor_color)
                            .add_modifier(Modifier::BOLD),
                    ));
                    continue;
                } else if mask == 0 {
                    spans.push(Span::styled("│", Style::default().fg(cursor_color)));
                    continue;
                }
            }
            if mask == 0 {
                if cy == mid_row {
                    spans.push(Span::styled("╌", Style::default().fg(grid_color)));
                } else {
                    spans.push(Span::raw(" "));
                }
            } else {
                let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                let mut st = Style::default().fg(owners[idx].unwrap_or(grid_color));
                if cursor_col == Some(cx) {
                    st = st.add_modifier(Modifier::BOLD);
                }
                spans.push(Span::styled(ch.to_string(), st));
            }
        }
        lines.push(Line::from(spans));
    }

    lines
}

#[allow(dead_code)]
pub fn latest_folder_rates(samples: Option<&Vec<FolderIoSample>>) -> (u64, u64) {
    samples
        .and_then(|v| v.last())
        .map(|s| (s.write_bps, s.read_bps))
        .unwrap_or((0, 0))
}

fn should_skip_recent_write_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(
        name.as_str(),
        "$recycle.bin" | "system volume information" | "winsxs" | ".git"
    ) {
        return true;
    }
    #[cfg(unix)]
    {
        let s = path.to_string_lossy();
        if matches!(s.as_ref(), "/proc" | "/sys" | "/dev" | "/run")
            || s.starts_with("/proc/")
            || s.starts_with("/sys/")
            || s.starts_with("/dev/")
        {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub fn scan_recent_writes(
    roots: &[(String, PathBuf)],
    window_hours: u64,
    min_file_bytes: u64,
    max_results: usize,
    sort_by: &str,
    max_files: usize,
    time_budget_ms: u64,
) -> RecentWritesReport {
    let clamped_hours = window_hours.clamp(1, 720);
    let max_res = max_results.clamp(1, 200);
    let now_sys = SystemTime::now();
    let cutoff = now_sys
        .checked_sub(std::time::Duration::from_secs(clamped_hours.saturating_mul(3600)))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let start = Instant::now();
    let mut visited_dirs: HashSet<String> = HashSet::new();
    let mut visited_roots: Vec<PathBuf> = Vec::new();
    let mut folder_agg: HashMap<PathBuf, (String, u64, u64, SystemTime)> = HashMap::new();
    let mut matched_files: Vec<(SystemTime, RecentWrittenFile)> = Vec::new();
    let mut total_recent_bytes: u64 = 0;
    let mut total_recent_files: u64 = 0;
    let mut scanned_files: u64 = 0;
    let mut truncated = false;
    let single_root = roots.len() == 1;

    for (root_label, root_path) in roots {
        if !root_path.exists() {
            continue;
        }
        visited_roots.push(root_path.clone());
        let mut stack: Vec<(PathBuf, PathBuf, String)> = vec![(
            root_path.clone(),
            root_path.clone(),
            root_label.clone(),
        )];

        while let Some((cur, bucket_path, bucket_label)) = stack.pop() {
            if scanned_files >= max_files as u64
                || start.elapsed().as_millis() >= time_budget_ms as u128
            {
                truncated = true;
                break;
            }
            if should_skip_recent_write_dir(&cur) {
                continue;
            }
            let norm = normalize_for_compare(&cur);
            if !norm.is_empty() && !visited_dirs.insert(norm) {
                continue;
            }

            let Ok(meta) = fs::symlink_metadata(&cur) else {
                continue;
            };
            if is_reparse_or_symlink(&meta) {
                continue;
            }
            if meta.is_file() {
                scanned_files += 1;
                if let Ok(mtime) = meta.modified() {
                    if mtime >= cutoff {
                        let len = meta.len();
                        total_recent_bytes = total_recent_bytes.saturating_add(len);
                        total_recent_files += 1;
                        let agg = folder_agg.entry(bucket_path.clone()).or_insert_with(|| {
                            (bucket_label.clone(), 0, 0, SystemTime::UNIX_EPOCH)
                        });
                        agg.1 = agg.1.saturating_add(len);
                        agg.2 += 1;
                        if mtime > agg.3 {
                            agg.3 = mtime;
                        }
                        if len >= min_file_bytes {
                            matched_files.push((
                                mtime,
                                RecentWrittenFile {
                                    path: cur,
                                    bytes: len,
                                    modified_at: format_system_time_iso(mtime),
                                    created_at: meta.created().ok().map(format_system_time_iso),
                                },
                            ));
                        }
                    }
                }
                continue;
            }

            let Ok(rd) = fs::read_dir(&cur) else {
                continue;
            };
            let is_top = cur == *root_path;
            for entry in rd.flatten() {
                if scanned_files >= max_files as u64
                    || start.elapsed().as_millis() >= time_budget_ms as u128
                {
                    truncated = true;
                    break;
                }
                let Ok(m) = entry.metadata() else {
                    continue;
                };
                if is_reparse_or_symlink(&m) {
                    continue;
                }
                let ep = entry.path();
                if m.is_dir() {
                    if should_skip_recent_write_dir(&ep) {
                        continue;
                    }
                    let (next_bp, next_bl) = if single_root && is_top {
                        let lbl = entry.file_name().to_string_lossy().into_owned();
                        (ep.clone(), lbl)
                    } else {
                        (bucket_path.clone(), bucket_label.clone())
                    };
                    stack.push((ep, next_bp, next_bl));
                } else if m.is_file() {
                    scanned_files += 1;
                    if let Ok(mtime) = m.modified() {
                        if mtime >= cutoff {
                            let len = m.len();
                            total_recent_bytes = total_recent_bytes.saturating_add(len);
                            total_recent_files += 1;
                            let agg = folder_agg.entry(bucket_path.clone()).or_insert_with(|| {
                                (bucket_label.clone(), 0, 0, SystemTime::UNIX_EPOCH)
                            });
                            agg.1 = agg.1.saturating_add(len);
                            agg.2 += 1;
                            if mtime > agg.3 {
                                agg.3 = mtime;
                            }
                            if len >= min_file_bytes {
                                matched_files.push((
                                    mtime,
                                    RecentWrittenFile {
                                        path: ep,
                                        bytes: len,
                                        modified_at: format_system_time_iso(mtime),
                                        created_at: m.created().ok().map(format_system_time_iso),
                                    },
                                ));
                            }
                        }
                    }
                }
            }
        }
        if truncated {
            break;
        }
    }

    let mut top_folders: Vec<RecentWrittenFolder> = folder_agg
        .into_iter()
        .map(|(path, (label, bytes_written, file_count, newest))| RecentWrittenFolder {
            path,
            label,
            bytes_written,
            file_count,
            newest_mtime: format_system_time_iso(newest),
        })
        .collect();
    top_folders.sort_by(|a, b| {
        b.bytes_written
            .cmp(&a.bytes_written)
            .then_with(|| b.newest_mtime.cmp(&a.newest_mtime))
    });
    top_folders.truncate(max_res.min(40));

    if sort_by == "size" {
        matched_files.sort_by(|a, b| b.1.bytes.cmp(&a.1.bytes).then_with(|| b.0.cmp(&a.0)));
    } else {
        matched_files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.bytes.cmp(&a.1.bytes)));
    }
    let recent_files: Vec<RecentWrittenFile> = matched_files
        .into_iter()
        .take(max_res)
        .map(|(_, f)| f)
        .collect();

    RecentWritesReport {
        generated_at: Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        window_hours: clamped_hours,
        roots: visited_roots,
        total_recent_bytes,
        total_recent_files,
        scanned_files,
        truncated,
        top_folders,
        recent_files,
    }
}

pub fn checkpoint_deltas(entries: &[PersistedHistoryEntry]) -> (i64, i64) {
    match (entries.first(), entries.last()) {
        (Some(first), Some(last)) if entries.len() >= 2 => (
            last.used_bytes as i64 - first.used_bytes as i64,
            last.free_bytes as i64 - first.free_bytes as i64,
        ),
        _ => (0, 0),
    }
}

pub fn default_recent_write_roots(disk_mount: &str) -> Vec<(String, PathBuf)> {
    fn push_unique(roots: &mut Vec<(String, PathBuf)>, label: &str, p: PathBuf) {
        if p.exists() && !roots.iter().any(|(_, existing)| existing == &p) {
            roots.push((label.to_string(), p));
        }
    }

    let mut roots: Vec<(String, PathBuf)> = Vec::new();

    #[cfg(windows)]
    {
        let mount_norm = crate::platform::normalize_mount_query(disk_mount);
        if let Some(home) = dirs::home_dir() {
            let home_low = home.to_string_lossy().to_ascii_lowercase();
            if home_low.starts_with(&mount_norm) {
                push_unique(&mut roots, "Downloads", home.join("Downloads"));
                push_unique(&mut roots, "Documents", home.join("Documents"));
                push_unique(&mut roots, "Desktop", home.join("Desktop"));
                push_unique(&mut roots, "AppData\\Local", home.join("AppData").join("Local"));
                push_unique(&mut roots, "AppData\\Roaming", home.join("AppData").join("Roaming"));
            }
        }
        if mount_norm == "c:\\" {
            push_unique(&mut roots, "ProgramData", PathBuf::from(r"C:\ProgramData"));
            let steam_common = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common");
            push_unique(&mut roots, "Steam common", steam_common);
        }
        if roots.is_empty() {
            push_unique(&mut roots, disk_mount, PathBuf::from(disk_mount));
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(home) = dirs::home_dir() {
            if disk_mount == "/" || home.starts_with(disk_mount) {
                push_unique(&mut roots, "Home", home);
            }
        }
        if disk_mount == "/" {
            push_unique(&mut roots, "/tmp", PathBuf::from("/tmp"));
            push_unique(&mut roots, "/opt", PathBuf::from("/opt"));
            push_unique(&mut roots, "/var/log", PathBuf::from("/var/log"));
        } else {
            push_unique(&mut roots, disk_mount, PathBuf::from(disk_mount));
        }
    }

    roots
}

pub fn load_recent_audit_entries(max_entries: usize) -> Vec<serde_json::Value> {
    let path = crate::config::audit_log_path();
    let Ok(file) = fs::File::open(path) else {
        return Vec::new();
    };
    let reader = BufReader::new(file);
    let mut ring: VecDeque<serde_json::Value> = VecDeque::with_capacity(max_entries.max(1));
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if ring.len() >= max_entries.max(1) {
                ring.pop_front();
            }
            ring.push_back(val);
        }
    }
    ring.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braille_chart_renders_exact_dimensions_and_crosshair() {
        let w_vals = [100.0, 500.0, 200.0, 900.0, 400.0, 750.0];
        let r_vals = [50.0, 250.0, 600.0, 300.0, 150.0, 500.0];
        let series = [
            BrailleSeries {
                values: &w_vals,
                color: Color::Yellow,
                fill_area: true,
            },
            BrailleSeries {
                values: &r_vals,
                color: Color::Cyan,
                fill_area: false,
            },
        ];
        let lines = render_braille_chart(
            24,
            6,
            &series,
            1000.0,
            Some(3),
            w_vals.len(),
            Color::DarkGray,
            Color::White,
        );
        assert_eq!(lines.len(), 6);
        for line in &lines {
            let count: usize = line.spans.iter().map(|s| s.content.chars().count()).sum();
            assert_eq!(count, 24);
        }
        let has_marker = lines
            .iter()
            .any(|l| l.spans.iter().any(|s| s.content == "◆"));
        assert!(has_marker, "Expected active cursor marker on primary series");
    }

    #[test]
    fn col_to_sample_index_maps_endpoints_and_midpoint() {
        assert_eq!(col_to_sample_index(0, 40, 100), 0);
        assert_eq!(col_to_sample_index(39, 40, 100), 99);
        let mid = col_to_sample_index(20, 40, 100);
        assert!((45..=55).contains(&mid), "Expected midpoint near 50, got {}", mid);
        assert_eq!(col_to_sample_index(10, 40, 1), 0);
    }

    #[test]
    fn folder_daily_timeline_buckets_recent_files_cleanly() {
        let base = std::env::temp_dir().join(format!("dg_hist_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("sub")).unwrap();
        fs::write(base.join("a.bin"), vec![1u8; 4096]).unwrap();
        fs::write(base.join("sub").join("b.bin"), vec![2u8; 8192]).unwrap();

        let tl = build_folder_daily_timeline("test", &base, "TestFolder", 1000, 500);
        assert_eq!(tl.days.len(), 30);
        assert_eq!(tl.days[29].files, 2);
        assert_eq!(tl.days[29].bytes, 12288);
        assert_eq!(tl.total_30d_bytes, 12288);
        assert_eq!(tl.total_30d_files, 2);
        assert!(!tl.truncated);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn recent_writes_detects_newly_written_files_and_aggregates_folders() {
        let base = std::env::temp_dir().join(format!("dg_rw_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("logs")).unwrap();
        fs::write(base.join("logs").join("trace.log"), vec![9u8; 2048]).unwrap();
        fs::write(base.join("top.bin"), vec![1u8; 512]).unwrap();

        let report = scan_recent_writes(
            &[("TempRoot".to_string(), base.clone())],
            24,
            0,
            20,
            "recent",
            1000,
            500,
        );
        assert_eq!(report.total_recent_files, 2);
        assert_eq!(report.total_recent_bytes, 2560);
        assert_eq!(report.recent_files.len(), 2);
        assert!(report.top_folders.iter().any(|f| f.label == "logs" && f.bytes_written == 2048));

        let _ = fs::remove_dir_all(&base);
    }
}
