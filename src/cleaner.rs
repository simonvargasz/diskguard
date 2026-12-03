use crate::models::{CacheEntry, CleanMethod, EntryKind};
use crate::platform::PlatformAdapter;
use crate::scanner::dir_size_bytes;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    Trash,
    Permanent,
}

#[derive(Debug, Error)]
pub enum CleanError {
    #[error("Protected OS/system path cannot be deleted: {0}")]
    ProtectedTarget(String),

    #[error("Path is excluded via ignored_paths: {0}")]
    IgnoredPath(String),

    #[error("This entry supports manual actions only: {0}")]
    ManualOnlyItem(String),

    #[error("External command not allowed or failed: {0}")]
    CommandFailed(String),

    #[error("I/O error at '{path}': {msg}")]
    Io { path: String, msg: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanItemResult {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub bytes_target: u64,
    pub bytes_freed: u64,
    pub skipped_items: u64,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanReport {
    pub dry_run: bool,
    pub mode: DeleteMode,
    pub total_targeted_bytes: u64,
    pub total_freed_bytes: u64,
    pub total_skipped_items: u64,
    pub results: Vec<CleanItemResult>,
    pub audit_log_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub timestamp: String,
    pub item_id: String,
    pub name: String,
    pub path: PathBuf,
    pub mode: DeleteMode,
    pub bytes_freed: u64,
    pub skipped_items: u64,
    pub status: String,
}

/// Normalizes a path for prefix comparison without requiring it to exist.
pub fn normalize_for_compare(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut s = resolved.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            s = stripped.to_string();
        }
        s = s.replace('/', "\\");
        if s.len() > 3 {
            s = s.trim_end_matches('\\').to_string();
        }
        s.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        if s.len() > 1 {
            s = s.trim_end_matches('/').to_string();
        }
        s
    }
}

fn is_exact_container_root(norm: &str) -> bool {
    #[cfg(windows)]
    {
        if norm.len() == 3 && norm.ends_with(":\\") {
            return true;
        }
        matches!(
            norm,
            "c:\\program files"
                | "c:\\program files (x86)"
                | "c:\\programdata"
                | "c:\\users"
        )
    }
    #[cfg(not(windows))]
    {
        matches!(norm, "/" | "/home" | "/var" | "/opt" | "/tmp")
    }
}

fn path_is_same_or_inside(candidate: &str, root: &str) -> bool {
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

/// Validates that a deletion target does not intersect protected OS paths or `ignored_paths`.
pub fn validate_clean_target(
    path: &Path,
    kind: EntryKind,
    clean_method: &CleanMethod,
    protected_prefixes: &[PathBuf],
    ignored_paths: &[PathBuf],
) -> Result<(), CleanError> {
    if kind == EntryKind::Protected {
        return Err(CleanError::ProtectedTarget(path.display().to_string()));
    }

    if let CleanMethod::ManualOnly { instructions } = clean_method {
        return Err(CleanError::ManualOnlyItem(instructions.clone()));
    }

    let norm_target = normalize_for_compare(path);

    for ig in ignored_paths {
        let norm_ig = normalize_for_compare(ig);
        if !norm_ig.is_empty() && path_is_same_or_inside(&norm_target, &norm_ig) {
            return Err(CleanError::IgnoredPath(path.display().to_string()));
        }
    }

    if matches!(clean_method, CleanMethod::EmptyTrash) {
        return Ok(());
    }

    if is_exact_container_root(&norm_target) {
        return Err(CleanError::ProtectedTarget(path.display().to_string()));
    }
    if let Some(home) = dirs::home_dir() {
        if norm_target == normalize_for_compare(&home) {
            return Err(CleanError::ProtectedTarget(path.display().to_string()));
        }
    }

    for prot in protected_prefixes {
        let norm_prot = normalize_for_compare(prot);
        if norm_prot.is_empty() {
            continue;
        }
        if is_exact_container_root(&norm_prot) {
            if path_is_same_or_inside(&norm_prot, &norm_target) {
                return Err(CleanError::ProtectedTarget(path.display().to_string()));
            }
        } else if path_is_same_or_inside(&norm_target, &norm_prot)
            || path_is_same_or_inside(&norm_prot, &norm_target)
        {
            return Err(CleanError::ProtectedTarget(path.display().to_string()));
        }
    }

    Ok(())
}

pub fn execute_clean(
    platform: &dyn PlatformAdapter,
    targets: &[CacheEntry],
    mode: DeleteMode,
    dry_run: bool,
    ignored_paths: &[PathBuf],
    audit_path: Option<&Path>,
) -> CleanReport {
    let protected = platform.protected_prefixes();
    let mut results = Vec::new();
    let mut total_targeted_bytes: u64 = 0;
    let mut total_freed_bytes: u64 = 0;
    let mut total_skipped_items: u64 = 0;

    for target in targets {
        total_targeted_bytes = total_targeted_bytes.saturating_add(target.bytes);

        if let Err(err) = validate_clean_target(
            &target.path,
            target.kind,
            &target.clean_method,
            &protected,
            ignored_paths,
        ) {
            results.push(CleanItemResult {
                id: target.id.clone(),
                name: target.name.clone(),
                path: target.path.clone(),
                bytes_target: target.bytes,
                bytes_freed: 0,
                skipped_items: 0,
                status: "blocked".into(),
                error: Some(err.to_string()),
            });
            continue;
        }

        if dry_run {
            results.push(CleanItemResult {
                id: target.id.clone(),
                name: target.name.clone(),
                path: target.path.clone(),
                bytes_target: target.bytes,
                bytes_freed: target.bytes,
                skipped_items: 0,
                status: "dry_run".into(),
                error: None,
            });
            total_freed_bytes = total_freed_bytes.saturating_add(target.bytes);
            continue;
        }

        let res = apply_single_target(platform, target, mode);
        total_freed_bytes = total_freed_bytes.saturating_add(res.bytes_freed);
        total_skipped_items = total_skipped_items.saturating_add(res.skipped_items);

        if let Some(ap) = audit_path {
            let rec = AuditRecord {
                timestamp: Local::now().to_rfc3339(),
                item_id: res.id.clone(),
                name: res.name.clone(),
                path: res.path.clone(),
                mode,
                bytes_freed: res.bytes_freed,
                skipped_items: res.skipped_items,
                status: res.status.clone(),
            };
            let _ = append_audit_record(ap, &rec);
        }

        results.push(res);
    }

    CleanReport {
        dry_run,
        mode,
        total_targeted_bytes,
        total_freed_bytes,
        total_skipped_items,
        results,
        audit_log_path: if dry_run {
            None
        } else {
            audit_path.map(|p| p.to_path_buf())
        },
    }
}

fn apply_single_target(
    platform: &dyn PlatformAdapter,
    target: &CacheEntry,
    mode: DeleteMode,
) -> CleanItemResult {
    match &target.clean_method {
        CleanMethod::EmptyTrash => match platform.empty_trash() {
            Ok(freed) => CleanItemResult {
                id: target.id.clone(),
                name: target.name.clone(),
                path: target.path.clone(),
                bytes_target: target.bytes,
                bytes_freed: freed.max(target.bytes),
                skipped_items: 0,
                status: "deleted".into(),
                error: None,
            },
            Err(e) => CleanItemResult {
                id: target.id.clone(),
                name: target.name.clone(),
                path: target.path.clone(),
                bytes_target: target.bytes,
                bytes_freed: 0,
                skipped_items: 0,
                status: "error".into(),
                error: Some(e.to_string()),
            },
        },
        CleanMethod::DeleteContents => {
            if !target.path.exists() {
                return CleanItemResult {
                    id: target.id.clone(),
                    name: target.name.clone(),
                    path: target.path.clone(),
                    bytes_target: target.bytes,
                    bytes_freed: 0,
                    skipped_items: 0,
                    status: "not_found".into(),
                    error: None,
                };
            }
            let before = dir_size_bytes(&target.path);
            let mut skipped: u64 = 0;
            if let Ok(rd) = fs::read_dir(&target.path) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if remove_entry(platform, &p, mode).is_err() {
                        skipped += 1;
                    }
                }
            }
            let after = dir_size_bytes(&target.path);
            let freed = before.saturating_sub(after);
            CleanItemResult {
                id: target.id.clone(),
                name: target.name.clone(),
                path: target.path.clone(),
                bytes_target: before,
                bytes_freed: freed,
                skipped_items: skipped,
                status: if skipped > 0 {
                    "partial".into()
                } else {
                    "deleted".into()
                },
                error: None,
            }
        }
        CleanMethod::DeletePath => {
            if !target.path.exists() {
                return CleanItemResult {
                    id: target.id.clone(),
                    name: target.name.clone(),
                    path: target.path.clone(),
                    bytes_target: target.bytes,
                    bytes_freed: 0,
                    skipped_items: 0,
                    status: "not_found".into(),
                    error: None,
                };
            }
            let before = dir_size_bytes(&target.path);
            match remove_entry(platform, &target.path, mode) {
                Ok(()) => CleanItemResult {
                    id: target.id.clone(),
                    name: target.name.clone(),
                    path: target.path.clone(),
                    bytes_target: before,
                    bytes_freed: before,
                    skipped_items: 0,
                    status: "deleted".into(),
                    error: None,
                },
                Err(e) => {
                    let after = dir_size_bytes(&target.path);
                    CleanItemResult {
                        id: target.id.clone(),
                        name: target.name.clone(),
                        path: target.path.clone(),
                        bytes_target: before,
                        bytes_freed: before.saturating_sub(after),
                        skipped_items: 1,
                        status: "error".into(),
                        error: Some(e.to_string()),
                    }
                }
            }
        }
        CleanMethod::Command { program, args } => {
            if !matches!(program.as_str(), "pnpm" | "pip" | "npm") {
                return CleanItemResult {
                    id: target.id.clone(),
                    name: target.name.clone(),
                    path: target.path.clone(),
                    bytes_target: target.bytes,
                    bytes_freed: 0,
                    skipped_items: 0,
                    status: "blocked".into(),
                    error: Some(CleanError::CommandFailed(program.clone()).to_string()),
                };
            }
            let before = dir_size_bytes(&target.path);
            match run_whitelisted_command(program, args) {
                Ok(()) => {
                    let after = dir_size_bytes(&target.path);
                    CleanItemResult {
                        id: target.id.clone(),
                        name: target.name.clone(),
                        path: target.path.clone(),
                        bytes_target: before,
                        bytes_freed: before.saturating_sub(after),
                        skipped_items: 0,
                        status: "deleted".into(),
                        error: None,
                    }
                }
                Err(msg) => CleanItemResult {
                    id: target.id.clone(),
                    name: target.name.clone(),
                    path: target.path.clone(),
                    bytes_target: before,
                    bytes_freed: 0,
                    skipped_items: 0,
                    status: "error".into(),
                    error: Some(msg),
                },
            }
        }
        CleanMethod::ManualOnly { instructions } => CleanItemResult {
            id: target.id.clone(),
            name: target.name.clone(),
            path: target.path.clone(),
            bytes_target: target.bytes,
            bytes_freed: 0,
            skipped_items: 0,
            status: "manual_only".into(),
            error: Some(instructions.clone()),
        },
    }
}

fn run_whitelisted_command(program: &str, args: &[String]) -> Result<(), String> {
    #[cfg(windows)]
    let out = Command::new("cmd")
        .arg("/C")
        .arg(program)
        .args(args)
        .output();
    #[cfg(not(windows))]
    let out = Command::new(program).args(args).output();

    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            Err(format!("{} failed: {}", program, err.trim()))
        }
        Err(e) => Err(format!("Failed to execute {}: {}", program, e)),
    }
}

fn remove_entry(
    platform: &dyn PlatformAdapter,
    path: &Path,
    mode: DeleteMode,
) -> Result<(), CleanError> {
    match mode {
        DeleteMode::Trash => platform.send_to_trash(path).map_err(|e| CleanError::Io {
            path: path.display().to_string(),
            msg: e.to_string(),
        }),
        DeleteMode::Permanent => {
            let Ok(meta) = fs::symlink_metadata(path) else {
                return Ok(());
            };
            if meta.is_dir() {
                fs::remove_dir_all(path).map_err(|e| CleanError::Io {
                    path: path.display().to_string(),
                    msg: e.to_string(),
                })
            } else {
                fs::remove_file(path).map_err(|e| CleanError::Io {
                    path: path.display().to_string(),
                    msg: e.to_string(),
                })
            }
        }
    }
}

fn append_audit_record(audit_path: &Path, record: &AuditRecord) -> std::io::Result<()> {
    if let Some(parent) = audit_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(audit_path)?;
    let line = serde_json::to_string(record).unwrap_or_default();
    writeln!(file, "{}", line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::current_platform;

    #[test]
    fn protected_os_paths_and_ignored_paths_are_rejected() {
        let platform = current_platform();
        let protected = platform.protected_prefixes();

        #[cfg(windows)]
        {
            assert!(validate_clean_target(
                Path::new(r"C:\Windows"),
                EntryKind::Residual,
                &CleanMethod::DeletePath,
                &protected,
                &[]
            )
            .is_err());
            assert!(validate_clean_target(
                Path::new(r"C:\Windows\Temp"),
                EntryKind::Temp,
                &CleanMethod::DeleteContents,
                &protected,
                &[]
            )
            .is_err());
            assert!(validate_clean_target(
                Path::new(r"C:\pagefile.sys"),
                EntryKind::Cache,
                &CleanMethod::DeletePath,
                &protected,
                &[]
            )
            .is_err());
            assert!(validate_clean_target(
                Path::new(r"C:\Program Files (x86)"),
                EntryKind::Residual,
                &CleanMethod::DeletePath,
                &protected,
                &[]
            )
            .is_err());
            assert!(validate_clean_target(
                Path::new(r"C:\Program Files (x86)\Steam\steamapps\common\FakeUnmanifested"),
                EntryKind::Residual,
                &CleanMethod::DeletePath,
                &protected,
                &[]
            )
            .is_ok());
        }

        #[cfg(unix)]
        {
            assert!(validate_clean_target(
                Path::new("/etc"),
                EntryKind::Residual,
                &CleanMethod::DeletePath,
                &protected,
                &[]
            )
            .is_err());
            assert!(validate_clean_target(
                Path::new("/usr/bin"),
                EntryKind::Cache,
                &CleanMethod::DeletePath,
                &protected,
                &[]
            )
            .is_err());
            assert!(validate_clean_target(
                Path::new("/"),
                EntryKind::Cache,
                &CleanMethod::DeleteContents,
                &protected,
                &[]
            )
            .is_err());
        }

        assert!(validate_clean_target(
            Path::new("anything"),
            EntryKind::Protected,
            &CleanMethod::DeleteContents,
            &protected,
            &[]
        )
        .is_err());

        let tmp = std::env::temp_dir().join("diskguard_ignored_dir");
        assert!(validate_clean_target(
            &tmp.join("sub"),
            EntryKind::Cache,
            &CleanMethod::DeleteContents,
            &protected,
            &[tmp]
        )
        .is_err());
    }

    #[test]
    fn dry_run_leaves_files_intact_and_apply_cleans_temp_fixture_with_audit_log() {
        let root = std::env::temp_dir().join(format!("diskguard_clean_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let cache_dir = root.join("fake_cache");
        let nested = cache_dir.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(cache_dir.join("a.bin"), vec![1u8; 2048]).unwrap();
        fs::write(nested.join("b.bin"), vec![2u8; 1024]).unwrap();
        let audit_path = root.join("audit.jsonl");

        let entry = CacheEntry {
            id: "test_cache".into(),
            name: "Test Cache".into(),
            path: cache_dir.clone(),
            bytes: 3072,
            kind: EntryKind::Cache,
            clean_method: CleanMethod::DeleteContents,
            description: "Synthetic test cache".into(),
            notes: None,
            write_stats: None,
            exists: true,
        };

        let platform = current_platform();

        let dry_report = execute_clean(
            platform.as_ref(),
            &[entry.clone()],
            DeleteMode::Permanent,
            true,
            &[],
            Some(&audit_path),
        );
        assert!(dry_report.dry_run);
        assert_eq!(dry_report.total_freed_bytes, 3072);
        assert!(cache_dir.join("a.bin").exists());
        assert!(nested.join("b.bin").exists());
        assert!(!audit_path.exists());

        let apply_report = execute_clean(
            platform.as_ref(),
            &[entry],
            DeleteMode::Permanent,
            false,
            &[],
            Some(&audit_path),
        );
        assert!(!apply_report.dry_run);
        assert_eq!(apply_report.total_freed_bytes, 3072);
        assert_eq!(apply_report.total_skipped_items, 0);
        assert!(cache_dir.exists());
        assert!(!cache_dir.join("a.bin").exists());
        assert!(!nested.exists());
        assert!(audit_path.exists());

        let audit_raw = fs::read_to_string(&audit_path).unwrap();
        let rec: AuditRecord = serde_json::from_str(audit_raw.lines().next().unwrap()).unwrap();
        assert_eq!(rec.item_id, "test_cache");
        assert_eq!(rec.bytes_freed, 3072);
        assert_eq!(rec.status, "deleted");

        let _ = fs::remove_dir_all(&root);
    }
}
