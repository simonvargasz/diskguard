use crate::models::{EntryKind, ItemCategory, ScanItem, WriteStats};
use chrono::{DateTime, Local};
use rayon::prelude::*;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone)]
pub struct ScanBucket {
    pub label: String,
    pub path: PathBuf,
    pub skip_children: Vec<String>,
    pub default_category: ItemCategory,
}

#[inline]
pub fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT = 0x0400
        if (meta.file_attributes() & 0x0400) != 0 {
            return true;
        }
    }
    false
}

#[inline]
pub fn device_id(meta: &fs::Metadata) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(meta.dev())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

#[inline]
fn is_linux_pseudo_path(path: &Path) -> bool {
    #[cfg(unix)]
    {
        let s = path.to_string_lossy();
        matches!(
            s.as_ref(),
            "/proc" | "/sys" | "/dev" | "/run" | "/lost+found"
        ) || s.starts_with("/proc/")
            || s.starts_with("/sys/")
            || s.starts_with("/dev/")
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

#[inline]
fn matches_skip(name: &str, skip: &[String]) -> bool {
    #[cfg(windows)]
    {
        skip.iter().any(|s| s.eq_ignore_ascii_case(name))
    }
    #[cfg(not(windows))]
    {
        skip.iter().any(|s| s == name)
    }
}

/// Computes the size in bytes of `path`, using `DirEntry::metadata()` (zero extra syscalls on Windows)
/// and parallelizing 2 directory levels with Rayon.
pub fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if is_reparse_or_symlink(&meta) {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() || is_linux_pseudo_path(path) {
        return 0;
    }
    let root_dev = device_id(&meta);
    dir_size_depth(path, root_dev, 0)
}

fn dir_size_depth(path: &Path, root_dev: Option<u64>, depth: usize) -> u64 {
    if is_linux_pseudo_path(path) {
        return 0;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };

    let mut files_bytes: u64 = 0;
    let mut subdirs: Vec<PathBuf> = Vec::new();

    for entry in entries.flatten() {
        let Ok(m) = entry.metadata() else {
            continue;
        };
        if is_reparse_or_symlink(&m) {
            continue;
        }
        if let (Some(rd), Some(cd)) = (root_dev, device_id(&m)) {
            if rd != cd {
                continue;
            }
        }
        if m.is_file() {
            files_bytes = files_bytes.saturating_add(m.len());
        } else if m.is_dir() {
            let p = entry.path();
            if !is_linux_pseudo_path(&p) {
                subdirs.push(p);
            }
        }
    }

    let sub_sum: u64 = if depth < 2 && subdirs.len() > 1 {
        subdirs
            .par_iter()
            .map(|sub| dir_size_depth(sub, root_dev, depth + 1))
            .sum()
    } else {
        subdirs
            .iter()
            .map(|sub| dir_size_seq(sub, root_dev))
            .sum()
    };

    files_bytes.saturating_add(sub_sum)
}

fn dir_size_seq(root: &Path, root_dev: Option<u64>) -> u64 {
    let mut total: u64 = 0;
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if is_linux_pseudo_path(&dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(m) = entry.metadata() else {
                continue;
            };
            if is_reparse_or_symlink(&m) {
                continue;
            }
            if let (Some(rd), Some(cd)) = (root_dev, device_id(&m)) {
                if rd != cd {
                    continue;
                }
            }
            if m.is_file() {
                total = total.saturating_add(m.len());
            } else if m.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

/// Collects file count and recent write activity statistics for a directory (e.g. shader caches).
pub fn dir_write_stats(path: &Path) -> WriteStats {
    let now = SystemTime::now();
    let d24 = now.checked_sub(Duration::from_secs(86_400));
    let d7 = now.checked_sub(Duration::from_secs(7 * 86_400));
    let d30 = now.checked_sub(Duration::from_secs(30 * 86_400));

    let mut file_count: u64 = 0;
    let mut oldest: Option<SystemTime> = None;
    let mut newest: Option<SystemTime> = None;
    let mut bytes_24h: u64 = 0;
    let mut files_24h: u64 = 0;
    let mut bytes_7d: u64 = 0;
    let mut bytes_30d: u64 = 0;
    let mut files_7d: u64 = 0;
    let mut files_30d: u64 = 0;

    let Ok(meta) = fs::symlink_metadata(path) else {
        return WriteStats {
            file_count: 0,
            oldest_mtime: None,
            newest_mtime: None,
            bytes_last_24h: 0,
            files_last_24h: 0,
            bytes_last_7d: 0,
            bytes_last_30d: 0,
            files_last_7d: 0,
            files_last_30d: 0,
        };
    };
    if is_reparse_or_symlink(&meta) || !meta.is_dir() {
        return WriteStats {
            file_count: 0,
            oldest_mtime: None,
            newest_mtime: None,
            bytes_last_24h: 0,
            files_last_24h: 0,
            bytes_last_7d: 0,
            bytes_last_30d: 0,
            files_last_7d: 0,
            files_last_30d: 0,
        };
    }

    let root_dev = device_id(&meta);
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(m) = entry.metadata() else {
                continue;
            };
            if is_reparse_or_symlink(&m) {
                continue;
            }
            if let (Some(rd), Some(cd)) = (root_dev, device_id(&m)) {
                if rd != cd {
                    continue;
                }
            }
            if m.is_dir() {
                stack.push(entry.path());
                continue;
            }
            if !m.is_file() {
                continue;
            }
            let len = m.len();
            file_count += 1;
            if let Ok(mtime) = m.modified() {
                oldest = Some(match oldest {
                    Some(cur) if cur <= mtime => cur,
                    _ => mtime,
                });
                newest = Some(match newest {
                    Some(cur) if cur >= mtime => cur,
                    _ => mtime,
                });
                if let Some(t24) = d24 {
                    if mtime >= t24 {
                        bytes_24h = bytes_24h.saturating_add(len);
                        files_24h += 1;
                    }
                }
                if let Some(t7) = d7 {
                    if mtime >= t7 {
                        bytes_7d = bytes_7d.saturating_add(len);
                        files_7d += 1;
                    }
                }
                if let Some(t30) = d30 {
                    if mtime >= t30 {
                        bytes_30d = bytes_30d.saturating_add(len);
                        files_30d += 1;
                    }
                }
            }
        }
    }

    let fmt = |t: SystemTime| -> String {
        let dt: DateTime<Local> = t.into();
        dt.format("%Y-%m-%d %H:%M").to_string()
    };

    WriteStats {
        file_count,
        oldest_mtime: oldest.map(fmt),
        newest_mtime: newest.map(fmt),
        bytes_last_24h: bytes_24h,
        files_last_24h: files_24h,
        bytes_last_7d: bytes_7d,
        bytes_last_30d: bytes_30d,
        files_last_7d: files_7d,
        files_last_30d: files_30d,
    }
}

/// Scans immediate children of a bucket in parallel, returning `(total_bucket_bytes, items_ge_min_bytes)`.
pub fn scan_bucket_children<F>(
    bucket: &ScanBucket,
    min_bytes: u64,
    root_dev: Option<u64>,
    visited_paths: &mut HashSet<PathBuf>,
    classify: &F,
) -> (u64, Vec<ScanItem>)
where
    F: Fn(&ScanBucket, &str, &Path, bool) -> (ItemCategory, EntryKind) + Sync,
{
    let Ok(meta) = fs::symlink_metadata(&bucket.path) else {
        return (0, Vec::new());
    };
    if is_reparse_or_symlink(&meta) || !meta.is_dir() || is_linux_pseudo_path(&bucket.path) {
        return (0, Vec::new());
    }
    let effective_dev = root_dev.or_else(|| device_id(&meta));

    let Ok(entries) = fs::read_dir(&bucket.path) else {
        return (0, Vec::new());
    };

    let mut children: Vec<(String, PathBuf, bool, u64)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if is_linux_pseudo_path(&p) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches_skip(&name, &bucket.skip_children) {
            continue;
        }
        let Ok(m) = entry.metadata() else {
            continue;
        };
        if is_reparse_or_symlink(&m) {
            continue;
        }
        if let (Some(rd), Some(cd)) = (effective_dev, device_id(&m)) {
            if rd != cd {
                continue;
            }
        }
        let norm = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if !visited_paths.insert(norm) {
            continue;
        }
        if m.is_file() {
            children.push((name, p, true, m.len()));
        } else if m.is_dir() {
            children.push((name, p, false, 0));
        }
    }

    let measured: Vec<(String, PathBuf, bool, u64)> = children
        .into_par_iter()
        .map(|(name, p, is_file, file_len)| {
            let sz = if is_file {
                file_len
            } else {
                dir_size_depth(&p, effective_dev, 1)
            };
            (name, p, is_file, sz)
        })
        .collect();

    let mut total: u64 = 0;
    let mut items: Vec<ScanItem> = Vec::new();

    for (name, p, is_file, sz) in measured {
        total = total.saturating_add(sz);
        if sz >= min_bytes {
            let (category, kind) = classify(bucket, &name, &p, is_file);
            let id = format!(
                "scan:{}",
                p.to_string_lossy()
                    .to_ascii_lowercase()
                    .replace(['\\', '/', ':', ' '], "_")
            );
            items.push(ScanItem {
                id,
                name,
                bucket: bucket.label.clone(),
                category,
                path: p,
                bytes: sz,
                is_file,
                kind,
            });
        }
    }

    (total, items)
}

pub fn scan_buckets_dedup<F>(
    buckets: &[ScanBucket],
    min_bytes: u64,
    root_dev: Option<u64>,
    progress_tx: Option<&Sender<String>>,
    classify: &F,
) -> (u64, Vec<ScanItem>)
where
    F: Fn(&ScanBucket, &str, &Path, bool) -> (ItemCategory, EntryKind) + Sync,
{
    let mut total_bytes: u64 = 0;
    let mut all_items: Vec<ScanItem> = Vec::new();
    let mut visited: HashSet<PathBuf> = HashSet::new();

    // Mark explicit bucket paths as visited so if a parent bucket lists them without skip_children, they won't be scanned twice.
    for b in buckets {
        if let Ok(c) = fs::canonicalize(&b.path) {
            visited.insert(c);
        }
    }

    for b in buckets {
        if let Some(tx) = progress_tx {
            let _ = tx.send(format!("Scanning {}...", b.label));
        }
        let (b_total, mut b_items) =
            scan_bucket_children(b, min_bytes, root_dev, &mut visited, classify);
        total_bytes = total_bytes.saturating_add(b_total);
        all_items.append(&mut b_items);
    }

    all_items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    (total_bytes, all_items)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "diskguard_scanner_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn dir_size_and_dedup_skip_children_are_exact() {
        let root = mk_temp_root("dedup");
        let pf = root.join("ProgramFiles");
        let steam = pf.join("Steam");
        let common = steam.join("common");
        let game_a = common.join("GameA");
        let other_app = pf.join("OtherApp");

        fs::create_dir_all(&game_a).unwrap();
        fs::create_dir_all(&other_app).unwrap();

        fs::write(game_a.join("pak.bin"), vec![1u8; 4000]).unwrap();
        fs::write(steam.join("steam.bin"), vec![2u8; 1500]).unwrap();
        fs::write(other_app.join("app.bin"), vec![3u8; 2500]).unwrap();
        fs::write(root.join("root.bin"), vec![4u8; 500]).unwrap();

        assert_eq!(dir_size_bytes(&root), 8500);

        let buckets = vec![
            ScanBucket {
                label: "Steam Games".into(),
                path: common.clone(),
                skip_children: vec![],
                default_category: ItemCategory::Game,
            },
            ScanBucket {
                label: "Steam Client".into(),
                path: steam.clone(),
                skip_children: vec!["common".into()],
                default_category: ItemCategory::Program,
            },
            ScanBucket {
                label: "ProgramFiles".into(),
                path: pf.clone(),
                skip_children: vec!["Steam".into()],
                default_category: ItemCategory::Program,
            },
            ScanBucket {
                label: "Root".into(),
                path: root.clone(),
                skip_children: vec!["ProgramFiles".into()],
                default_category: ItemCategory::Other,
            },
        ];

        let (total, items) = scan_buckets_dedup(&buckets, 1000, None, None, &|b, _, _, _| {
            (b.default_category, EntryKind::Cache)
        });

        assert_eq!(total, 8500);
        // Items >= 1000: GameA (4000), OtherApp (2500), steam.bin (1500). root.bin is 500 < 1000.
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].name, "GameA");
        assert_eq!(items[0].bytes, 4000);
        assert_eq!(items[1].name, "OtherApp");
        assert_eq!(items[1].bytes, 2500);
        assert_eq!(items[2].bytes, 1500);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn write_stats_counts_files_and_recent_bytes() {
        let root = mk_temp_root("wstats");
        fs::write(root.join("a.bin"), vec![0u8; 128]).unwrap();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/b.bin"), vec![0u8; 256]).unwrap();

        let stats = dir_write_stats(&root);
        assert_eq!(stats.file_count, 2);
        assert_eq!(stats.files_last_24h, 2);
        assert_eq!(stats.bytes_last_24h, 384);
        assert_eq!(stats.files_last_7d, 2);
        assert_eq!(stats.bytes_last_7d, 384);
        assert!(stats.newest_mtime.is_some());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed_or_double_counted() {
        use std::os::unix::fs::symlink;
        let root = mk_temp_root("symlink");
        let real_dir = root.join("real");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(real_dir.join("data.bin"), vec![7u8; 1234]).unwrap();

        let link_dir = root.join("link_to_real");
        symlink(&real_dir, &link_dir).unwrap();
        let self_loop = real_dir.join("loop");
        symlink(&root, &self_loop).unwrap();

        assert_eq!(dir_size_bytes(&root), 1234);
        let _ = fs::remove_dir_all(&root);
    }
}
