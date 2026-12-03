use crate::models::{CacheEntry, DiskStatus, EntryKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarginSummary {
    pub disk_mount: String,
    pub total_bytes: u64,
    pub current_free_bytes: u64,
    pub target_free_bytes: u64,
    pub deficit_bytes: u64,
    pub within_margin: bool,
    pub cache_bytes: u64,
    pub temp_bytes: u64,
    pub trash_bytes: u64,
    pub residual_bytes: u64,
    pub virtual_disk_bytes: u64,
    pub protected_bytes: u64,
    pub apps_total_bytes: u64,
}

/// Computes factual disk margin status and neutral size totals grouped by entry kind.
/// Does not recommend or pre-select any entries for deletion.
pub fn build_margin_summary(
    status: &DiskStatus,
    caches: &[CacheEntry],
    apps_total_bytes: u64,
) -> MarginSummary {
    let mut cache_bytes = 0u64;
    let mut temp_bytes = 0u64;
    let mut trash_bytes = 0u64;
    let mut residual_bytes = 0u64;
    let mut virtual_disk_bytes = 0u64;
    let mut protected_bytes = 0u64;

    for c in caches {
        match c.kind {
            EntryKind::Cache => cache_bytes = cache_bytes.saturating_add(c.bytes),
            EntryKind::Temp => temp_bytes = temp_bytes.saturating_add(c.bytes),
            EntryKind::Trash => trash_bytes = trash_bytes.saturating_add(c.bytes),
            EntryKind::Residual => residual_bytes = residual_bytes.saturating_add(c.bytes),
            EntryKind::VirtualDisk => {
                virtual_disk_bytes = virtual_disk_bytes.saturating_add(c.bytes)
            }
            EntryKind::Protected => protected_bytes = protected_bytes.saturating_add(c.bytes),
        }
    }

    MarginSummary {
        disk_mount: status.mount.clone(),
        total_bytes: status.total_bytes,
        current_free_bytes: status.free_bytes,
        target_free_bytes: status.target_free_bytes,
        deficit_bytes: status.deficit_bytes,
        within_margin: status.deficit_bytes == 0,
        cache_bytes,
        temp_bytes,
        trash_bytes,
        residual_bytes,
        virtual_disk_bytes,
        protected_bytes,
        apps_total_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CleanMethod, MarginHealth, MarginTarget};
    use std::path::PathBuf;

    fn fake_status(total: u64, free: u64, target: MarginTarget) -> DiskStatus {
        let target_bytes = target.target_bytes(total);
        let deficit = target_bytes.saturating_sub(free);
        DiskStatus {
            mount: "C:\\".into(),
            name: "OS".into(),
            ssd_model: None,
            file_system: "NTFS".into(),
            is_removable: false,
            total_bytes: total,
            used_bytes: total.saturating_sub(free),
            free_bytes: free,
            used_pct: 90.0,
            free_pct: 10.0,
            margin_target: target,
            target_free_bytes: target_bytes,
            deficit_bytes: deficit,
            health: if deficit == 0 {
                MarginHealth::Healthy
            } else {
                MarginHealth::Warning
            },
        }
    }

    fn fake_entry(id: &str, bytes: u64, kind: EntryKind) -> CacheEntry {
        CacheEntry {
            id: id.into(),
            name: id.into(),
            path: PathBuf::from(format!("C:\\temp\\{}", id)),
            bytes,
            kind,
            clean_method: CleanMethod::DeleteContents,
            description: String::new(),
            notes: None,
            write_stats: None,
            exists: true,
        }
    }

    #[test]
    fn summary_reports_exact_deficit_and_neutral_totals_by_kind() {
        let st = fake_status(1000, 100, MarginTarget::Percent(20.0));
        let entries = vec![
            fake_entry("c1", 80, EntryKind::Cache),
            fake_entry("t1", 40, EntryKind::Temp),
            fake_entry("tr1", 25, EntryKind::Trash),
            fake_entry("r1", 15, EntryKind::Residual),
            fake_entry("v1", 50, EntryKind::VirtualDisk),
            fake_entry("p1", 10, EntryKind::Protected),
        ];

        let summary = build_margin_summary(&st, &entries, 300);
        assert!(!summary.within_margin);
        assert_eq!(summary.deficit_bytes, 100);
        assert_eq!(summary.cache_bytes, 80);
        assert_eq!(summary.temp_bytes, 40);
        assert_eq!(summary.trash_bytes, 25);
        assert_eq!(summary.residual_bytes, 15);
        assert_eq!(summary.virtual_disk_bytes, 50);
        assert_eq!(summary.protected_bytes, 10);
        assert_eq!(summary.apps_total_bytes, 300);
    }

    #[test]
    fn summary_reports_within_margin_when_free_exceeds_target() {
        let st = fake_status(1000, 250, MarginTarget::Percent(15.0));
        let summary = build_margin_summary(&st, &[], 0);
        assert!(summary.within_margin);
        assert_eq!(summary.deficit_bytes, 0);
    }
}
