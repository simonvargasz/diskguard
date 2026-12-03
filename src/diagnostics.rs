use crate::cleaner::normalize_for_compare;
use crate::models::{
    BusType, DiagnosticsSnapshot, PhysicalDiskDiag, QuickBenchResult, BYTES_PER_MB,
};
use anyhow::{bail, Context, Result};
use chrono::Local;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use sysinfo::Disks;

pub fn is_4k_aligned(offset_bytes: u64) -> bool {
    offset_bytes % 4096 == 0
}

pub fn collect_diagnostics(disk_filter: Option<&str>, usb_only: bool) -> DiagnosticsSnapshot {
    let mut disks = collect_platform_disks();

    if let Some(filter_raw) = disk_filter.map(str::trim).filter(|s| !s.is_empty()) {
        let f_norm = normalize_for_compare(Path::new(filter_raw));
        let f_low = filter_raw.to_ascii_lowercase();
        let f_trimmed = f_low.trim_end_matches(['\\', '/']);

        disks.retain(|d| {
            let dev_match = d.device_path.to_ascii_lowercase().contains(&f_low)
                || d.model.to_ascii_lowercase().contains(&f_low);
            let part_match = d.partitions.iter().any(|p| {
                let mount_hit = p
                    .mount
                    .as_ref()
                    .map(|m| {
                        let m_norm = normalize_for_compare(Path::new(m));
                        let m_low = m.to_ascii_lowercase();
                        let m_trim = m_low.trim_end_matches(['\\', '/']);
                        (!f_norm.is_empty() && m_norm == f_norm)
                            || (!f_trimmed.is_empty() && m_trim == f_trimmed)
                    })
                    .unwrap_or(false);
                mount_hit || p.device_path.to_ascii_lowercase().contains(&f_low)
            });
            dev_match || part_match
        });
    }

    if usb_only {
        disks.retain(|d| is_usb_or_removable_disk(d));
    }

    let disk_count = disks.len();
    let partition_count: usize = disks.iter().map(|d| d.partitions.len()).sum();
    let usb_count = disks
        .iter()
        .filter(|d| is_usb_or_removable_disk(d))
        .count();

    DiagnosticsSnapshot {
        generated_at: Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        host_os: std::env::consts::OS.to_string(),
        disk_count,
        partition_count,
        usb_count,
        disks,
    }
}

pub fn is_usb_or_removable_disk(d: &PhysicalDiskDiag) -> bool {
    matches!(d.bus_type, BusType::Usb | BusType::Sd)
        || d.is_removable
        || d.partitions.iter().any(|p| p.is_removable)
}

#[cfg(windows)]
fn collect_platform_disks() -> Vec<PhysicalDiskDiag> {
    win_diag::collect()
}

#[cfg(unix)]
fn collect_platform_disks() -> Vec<PhysicalDiskDiag> {
    unix_diag::collect()
}

#[cfg(not(any(windows, unix)))]
fn collect_platform_disks() -> Vec<PhysicalDiskDiag> {
    Vec::new()
}

struct TempFileGuard {
    path: PathBuf,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn run_quick_bench(mount: &str, is_removable: bool) -> Result<QuickBenchResult> {
    let trimmed = mount.trim();
    if trimmed.is_empty() {
        bail!("Target mount path is empty.");
    }
    let mount_path = Path::new(trimmed);
    if !mount_path.exists() {
        bail!("Mount path '{}' does not exist.", trimmed);
    }

    // Prefer user temp_dir when temp_dir resides on the same mount (e.g. C:\ or /)
    // so non-elevated Windows / non-root Linux users can run safely without writing to root.
    let temp_dir = std::env::temp_dir();
    let mount_norm = normalize_for_compare(mount_path);
    let temp_norm = normalize_for_compare(&temp_dir);
    let target_dir = if !mount_norm.is_empty()
        && path_is_inside(&temp_norm, &mount_norm)
        && temp_dir.exists()
    {
        temp_dir
    } else {
        mount_path.to_path_buf()
    };

    let size_mb = if is_removable { 16 } else { 32 };
    run_quick_bench_with_size(&target_dir, trimmed, size_mb)
}

pub fn run_quick_bench_with_size(
    target_dir: &Path,
    mount_label: &str,
    size_mb: u32,
) -> Result<QuickBenchResult> {
    if !target_dir.exists() || !target_dir.is_dir() {
        bail!(
            "Target directory '{}' does not exist or is not a directory.",
            target_dir.display()
        );
    }

    let size_mb = size_mb.clamp(1, 64);

    if size_mb > 4 {
        let disks = Disks::new_with_refreshed_list();
        let mount_norm = normalize_for_compare(Path::new(mount_label));
        if let Some(disk) = disks.list().iter().find(|d| {
            let d_norm = normalize_for_compare(d.mount_point());
            !mount_norm.is_empty() && d_norm == mount_norm
        }) {
            let min_free = 256 * BYTES_PER_MB;
            if disk.available_space() < min_free {
                bail!(
                    "Insufficient free space (< 256 MB) on '{}' for safe R/W test.",
                    mount_label
                );
            }
        }
    }

    let stamp = Local::now().timestamp_nanos_opt().unwrap_or(0);
    let file_name = format!(
        ".diskguard-rw-bench-{}-{}.tmp",
        std::process::id(),
        stamp
    );
    let bench_path = target_dir.join(file_name);
    let guard = TempFileGuard {
        path: bench_path.clone(),
    };

    // Build a deterministic non-compressible 1 MB block (xorshift64).
    let chunk_size = BYTES_PER_MB as usize;
    let mut block = vec![0u8; chunk_size];
    let mut rng_state: u64 = 0x9E37_79B9_7F4A_7C15 ^ (stamp as u64);
    for chunk8 in block.chunks_exact_mut(8) {
        rng_state ^= rng_state << 13;
        rng_state ^= rng_state >> 7;
        rng_state ^= rng_state << 17;
        chunk8.copy_from_slice(&rng_state.to_le_bytes());
    }

    let total_bytes = (size_mb as u64) * BYTES_PER_MB;
    let write_start = Instant::now();
    {
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&bench_path)
            .with_context(|| format!("Failed creating temp test file '{}'", bench_path.display()))?;
        for _ in 0..size_mb {
            f.write_all(&block)?;
        }
        f.sync_data()?;
    }
    let write_elapsed = write_start.elapsed();

    let mut read_buf = vec![0u8; chunk_size];
    let read_start = Instant::now();
    {
        let mut f = OpenOptions::new()
            .read(true)
            .open(&bench_path)
            .with_context(|| format!("Failed reopening temp test file '{}'", bench_path.display()))?;
        loop {
            let n = f.read(&mut read_buf)?;
            if n == 0 {
                break;
            }
        }
    }
    let read_elapsed = read_start.elapsed();

    let _ = fs::remove_file(&bench_path);
    let cleaned_up = !bench_path.exists();
    drop(guard);

    let write_secs = write_elapsed.as_secs_f64().max(0.001);
    let read_secs = read_elapsed.as_secs_f64().max(0.001);
    let mb_total = total_bytes as f64 / BYTES_PER_MB as f64;
    let seq_write_mb_s = ((mb_total / write_secs) * 10.0).round() / 10.0;
    let seq_read_mb_s = ((mb_total / read_secs) * 10.0).round() / 10.0;

    Ok(QuickBenchResult {
        mount: mount_label.to_string(),
        test_size_mb: size_mb,
        seq_write_mb_s,
        seq_read_mb_s,
        write_ms: write_elapsed.as_millis() as u64,
        read_ms: read_elapsed.as_millis() as u64,
        cleaned_up,
        tested_at: Local::now().format("%H:%M:%S").to_string(),
    })
}

fn path_is_inside(candidate: &str, root: &str) -> bool {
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

#[cfg(windows)]
mod win_diag {
    use super::is_4k_aligned;
    use crate::models::{
        BusType, MediaKind, PartitionDiag, PartitionStyle, PhysicalDiskDiag, SmartHealth,
        SmartStatus,
    };
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    const INVALID_HANDLE_VALUE: isize = -1;
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const FILE_READ_ONLY_VOLUME: u32 = 0x0008_0000;

    const ERROR_INVALID_FUNCTION: u32 = 1;
    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_WRITE_PROTECT: u32 = 19;
    const ERROR_NOT_SUPPORTED: u32 = 50;

    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const IOCTL_STORAGE_PREDICT_FAILURE: u32 = 0x002D_1100;
    const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
    const IOCTL_DISK_GET_PARTITION_INFO_EX: u32 = 0x0007_0048;
    const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
    const IOCTL_DISK_IS_WRITABLE: u32 = 0x0007_0024;

    const STORAGE_DEVICE_PROPERTY: u32 = 0;
    const STORAGE_ACCESS_ALIGNMENT_PROPERTY: u32 = 6;
    const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: u32 = 7;
    const STORAGE_DEVICE_TRIM_PROPERTY: u32 = 8;
    const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 20;
    const PROPERTY_STANDARD_QUERY: u32 = 0;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *const c_void,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: isize,
        ) -> isize;
        fn DeviceIoControl(
            hDevice: isize,
            dwIoControlCode: u32,
            lpInBuffer: *const c_void,
            nInBufferSize: u32,
            lpOutBuffer: *mut c_void,
            nOutBufferSize: u32,
            lpBytesReturned: *mut u32,
            lpOverlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
        fn GetLastError() -> u32;
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(lpRootPathName: *const u16) -> u32;
        fn GetDiskFreeSpaceW(
            lpRootPathName: *const u16,
            lpSectorsPerCluster: *mut u32,
            lpBytesPerSector: *mut u32,
            lpNumberOfFreeClusters: *mut u32,
            lpTotalNumberOfClusters: *mut u32,
        ) -> i32;
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
        fn GetVolumeInformationW(
            lpRootPathName: *const u16,
            lpVolumeNameBuffer: *mut u16,
            nVolumeNameSize: u32,
            lpVolumeSerialNumber: *mut u32,
            lpMaximumComponentLength: *mut u32,
            lpFileSystemFlags: *mut u32,
            lpFileSystemNameBuffer: *mut u16,
            nFileSystemNameSize: u32,
        ) -> i32;
    }

    struct HandleGuard(isize);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if self.0 != 0 && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    #[repr(C)]
    struct StoragePropertyQuery {
        property_id: u32,
        query_type: u32,
        additional_parameters: [u8; 4],
    }

    #[repr(C)]
    struct StorageDeviceDescriptorHeader {
        version: u32,
        size: u32,
        device_type: u8,
        device_type_modifier: u8,
        removable_media: u8,
        command_queueing: u8,
        vendor_id_offset: u32,
        product_id_offset: u32,
        product_revision_offset: u32,
        serial_number_offset: u32,
        bus_type: u32,
        raw_properties_length: u32,
    }

    #[repr(C)]
    struct DeviceSeekPenaltyDescriptor {
        version: u32,
        size: u32,
        incurs_seek_penalty: u8,
    }

    #[repr(C)]
    struct DeviceTrimDescriptor {
        version: u32,
        size: u32,
        trim_enabled: u8,
    }

    #[repr(C)]
    struct StorageAccessAlignmentDescriptor {
        version: u32,
        size: u32,
        bytes_per_cache_line: u32,
        bytes_offset_for_cache_alignment: u32,
        bytes_per_logical_sector: u32,
        bytes_per_physical_sector: u32,
        bytes_offset_for_sector_alignment: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct StorageTemperatureInfo {
        index: u16,
        temperature: i16,
        over_threshold: i16,
        under_threshold: i16,
        over_threshold_changeable: u8,
        under_threshold_changeable: u8,
        event_generated: u8,
        reserved0: u8,
        reserved1: u32,
    }

    #[repr(C)]
    struct StorageTemperatureDataDescriptor {
        version: u32,
        size: u32,
        critical_temperature: i16,
        warning_temperature: i16,
        info_count: u16,
        reserved0: [u8; 2],
        reserved1: [u32; 2],
        temperature_info: [StorageTemperatureInfo; 4],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DiskExtent {
        disk_number: u32,
        _pad: u32,
        starting_offset: i64,
        extent_length: i64,
    }

    #[repr(C)]
    struct VolumeDiskExtents {
        number_of_disk_extents: u32,
        _pad: u32,
        extents: [DiskExtent; 8],
    }

    #[repr(C)]
    struct PartitionInformationEx {
        partition_style: u32,
        _pad0: u32,
        starting_offset: i64,
        partition_length: i64,
        partition_number: u32,
        rewrite_partition: u8,
        is_service_partition: u8,
        _pad1: [u8; 2],
        detail: [u8; 112],
    }

    #[repr(C)]
    struct DiskGeometryEx {
        cylinders: i64,
        media_type: u32,
        tracks_per_cylinder: u32,
        sectors_per_track: u32,
        bytes_per_sector: u32,
        disk_size: i64,
        extra: [u8; 224],
    }

    #[repr(C)]
    struct StoragePredictFailure {
        predict_failure: u32,
        vendor_specific: [u8; 512],
    }

    #[derive(Default)]
    struct DevicePropertySummary {
        vendor: Option<String>,
        model: Option<String>,
        firmware: Option<String>,
        serial: Option<String>,
        bus_raw: Option<u32>,
        removable: bool,
        seek_penalty: Option<bool>,
        trim_enabled: Option<bool>,
        logical_sector: Option<u32>,
        physical_sector: Option<u32>,
        temperature_c: Option<i16>,
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = Path::new(s).as_os_str().encode_wide().collect();
        v.push(0);
        v
    }

    fn utf16_buf_to_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).trim().to_string()
    }

    fn open_device(dev_path: &str, access: u32) -> std::result::Result<HandleGuard, u32> {
        let wide = to_wide_null(dev_path);
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if h == INVALID_HANDLE_VALUE || h == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(HandleGuard(h))
        }
    }

    fn read_c_string_at(buf: &[u8], offset: u32, limit: usize) -> Option<String> {
        let off = offset as usize;
        if off == 0 || off >= buf.len() || off >= limit {
            return None;
        }
        let slice = &buf[off..limit.min(buf.len())];
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        let txt = String::from_utf8_lossy(&slice[..end]).trim().to_string();
        if txt.is_empty() {
            None
        } else {
            Some(txt)
        }
    }

    fn query_storage_property<T>(handle: isize, property_id: u32, out: &mut T) -> bool {
        let query = StoragePropertyQuery {
            property_id,
            query_type: PROPERTY_STANDARD_QUERY,
            additional_parameters: [0; 4],
        };
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&query as *const StoragePropertyQuery) as *const c_void,
                size_of::<StoragePropertyQuery>() as u32,
                (out as *mut T) as *mut c_void,
                size_of::<T>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        ok != 0
    }

    fn query_device_properties(handle: isize) -> DevicePropertySummary {
        let mut summary = DevicePropertySummary::default();

        #[repr(C, align(8))]
        struct RawDesc([u8; 1024]);
        let mut raw = RawDesc([0u8; 1024]);
        let query = StoragePropertyQuery {
            property_id: STORAGE_DEVICE_PROPERTY,
            query_type: PROPERTY_STANDARD_QUERY,
            additional_parameters: [0; 4],
        };
        let mut returned: u32 = 0;
        let ok_dev = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&query as *const StoragePropertyQuery) as *const c_void,
                size_of::<StoragePropertyQuery>() as u32,
                raw.0.as_mut_ptr() as *mut c_void,
                raw.0.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok_dev != 0 && (returned as usize) >= size_of::<StorageDeviceDescriptorHeader>() {
            let hdr = unsafe { &*(raw.0.as_ptr() as *const StorageDeviceDescriptorHeader) };
            let limit = (returned as usize).min(raw.0.len());
            summary.vendor = read_c_string_at(&raw.0, hdr.vendor_id_offset, limit);
            summary.model = read_c_string_at(&raw.0, hdr.product_id_offset, limit);
            summary.firmware = read_c_string_at(&raw.0, hdr.product_revision_offset, limit);
            summary.serial = read_c_string_at(&raw.0, hdr.serial_number_offset, limit);
            summary.bus_raw = Some(hdr.bus_type);
            summary.removable = hdr.removable_media != 0;
        }

        let mut seek: DeviceSeekPenaltyDescriptor = unsafe { zeroed() };
        if query_storage_property(handle, STORAGE_DEVICE_SEEK_PENALTY_PROPERTY, &mut seek) {
            summary.seek_penalty = Some(seek.incurs_seek_penalty != 0);
        }

        let mut trim: DeviceTrimDescriptor = unsafe { zeroed() };
        if query_storage_property(handle, STORAGE_DEVICE_TRIM_PROPERTY, &mut trim) {
            summary.trim_enabled = Some(trim.trim_enabled != 0);
        }

        let mut align: StorageAccessAlignmentDescriptor = unsafe { zeroed() };
        if query_storage_property(handle, STORAGE_ACCESS_ALIGNMENT_PROPERTY, &mut align) {
            if align.bytes_per_logical_sector > 0 {
                summary.logical_sector = Some(align.bytes_per_logical_sector);
            }
            if align.bytes_per_physical_sector > 0 {
                summary.physical_sector = Some(align.bytes_per_physical_sector);
            }
        }

        let mut temp: StorageTemperatureDataDescriptor = unsafe { zeroed() };
        if query_storage_property(handle, STORAGE_DEVICE_TEMPERATURE_PROPERTY, &mut temp)
            && temp.info_count >= 1
        {
            let t = temp.temperature_info[0].temperature;
            if t != 0 && (-20..=120).contains(&t) {
                summary.temperature_c = Some(t);
            }
        }

        summary
    }

    fn query_disk_geometry_size(handle: isize) -> Option<(u64, Option<u32>)> {
        let mut geom: DiskGeometryEx = unsafe { zeroed() };
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
                std::ptr::null(),
                0,
                (&mut geom as *mut DiskGeometryEx) as *mut c_void,
                size_of::<DiskGeometryEx>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && geom.disk_size > 0 {
            let bps = if geom.bytes_per_sector > 0 {
                Some(geom.bytes_per_sector)
            } else {
                None
            };
            Some((geom.disk_size as u64, bps))
        } else {
            None
        }
    }

    fn query_is_read_only(handle: isize) -> bool {
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_DISK_IS_WRITABLE,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        ok == 0 && unsafe { GetLastError() } == ERROR_WRITE_PROTECT
    }

    fn map_bus_type(raw: Option<u32>, model: &str) -> BusType {
        match raw {
            Some(17) => BusType::Nvme,
            Some(11) | Some(3) => BusType::Sata,
            Some(7) => BusType::Usb,
            Some(12) | Some(13) => BusType::Sd,
            Some(1) | Some(8) | Some(10) => {
                if model.to_ascii_lowercase().contains("nvme") {
                    BusType::Nvme
                } else {
                    BusType::Scsi
                }
            }
            Some(14) | Some(15) | Some(16) => BusType::Virtual,
            _ => {
                let m = model.to_ascii_lowercase();
                if m.contains("nvme") {
                    BusType::Nvme
                } else if m.contains("virtual") || m.contains("vhd") || m.contains("msft") {
                    BusType::Virtual
                } else {
                    BusType::Unknown
                }
            }
        }
    }

    fn map_partition_style(raw: u32) -> PartitionStyle {
        match raw {
            0 => PartitionStyle::Mbr,
            1 => PartitionStyle::Gpt,
            2 => PartitionStyle::Raw,
            _ => PartitionStyle::Unknown,
        }
    }

    fn is_gpt_efi_system_type(detail: &[u8; 112]) -> bool {
        // EFI System Partition: C12A7328-F81F-11D2-BA4B-00A0C93EC93B
        const EFI_GUID: [u8; 16] = [
            0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
            0xC9, 0x3B,
        ];
        detail[..16] == EFI_GUID
    }

    fn registry_friendly_name(disk_idx: u32) -> Option<(String, Option<String>)> {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let enum_key = hklm
            .open_subkey("SYSTEM\\CurrentControlSet\\Services\\disk\\Enum")
            .ok()?;
        let dev_id: String = enum_key.get_value(disk_idx.to_string()).ok()?;
        let dev_key = hklm
            .open_subkey(format!("SYSTEM\\CurrentControlSet\\Enum\\{}", dev_id))
            .ok()?;
        let friendly: String = dev_key.get_value("FriendlyName").ok()?;
        let trimmed = friendly.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some((trimmed, Some(dev_id)))
        }
    }

    fn query_smart_health(
        phys_path: &str,
        fallback_temp: Option<i16>,
        bus: BusType,
    ) -> SmartHealth {
        if bus == BusType::Virtual {
            return SmartHealth {
                status: SmartStatus::Unsupported,
                temperature_c: None,
                wear_pct: None,
                power_on_hours: None,
                source: "Virtual".into(),
                note: Some("Virtual disk does not expose physical SMART".into()),
            };
        }

        match open_device(phys_path, GENERIC_READ) {
            Ok(h) => {
                let mut temp = fallback_temp;
                if temp.is_none() {
                    let mut td: StorageTemperatureDataDescriptor = unsafe { zeroed() };
                    if query_storage_property(h.0, STORAGE_DEVICE_TEMPERATURE_PROPERTY, &mut td)
                        && td.info_count >= 1
                    {
                        let t = td.temperature_info[0].temperature;
                        if t != 0 && (-20..=120).contains(&t) {
                            temp = Some(t);
                        }
                    }
                }
                let mut pred: StoragePredictFailure = unsafe { zeroed() };
                let mut returned: u32 = 0;
                let ok = unsafe {
                    DeviceIoControl(
                        h.0,
                        IOCTL_STORAGE_PREDICT_FAILURE,
                        std::ptr::null(),
                        0,
                        (&mut pred as *mut StoragePredictFailure) as *mut c_void,
                        size_of::<StoragePredictFailure>() as u32,
                        &mut returned,
                        std::ptr::null_mut(),
                    )
                };
                if ok != 0 {
                    let status = if pred.predict_failure == 0 {
                        SmartStatus::Healthy
                    } else {
                        SmartStatus::Critical
                    };
                    SmartHealth {
                        status,
                        temperature_c: temp,
                        wear_pct: None,
                        power_on_hours: None,
                        source: "IOCTL_STORAGE_PREDICT_FAILURE".into(),
                        note: None,
                    }
                } else {
                    let err = unsafe { GetLastError() };
                    if err == ERROR_NOT_SUPPORTED || err == ERROR_INVALID_FUNCTION {
                        SmartHealth {
                            status: SmartStatus::Unsupported,
                            temperature_c: temp,
                            wear_pct: None,
                            power_on_hours: None,
                            source: "Win32 Storage".into(),
                            note: None,
                        }
                    } else {
                        SmartHealth {
                            status: SmartStatus::Unknown,
                            temperature_c: temp,
                            wear_pct: None,
                            power_on_hours: None,
                            source: "Win32 Storage".into(),
                            note: Some(format!("IOCTL code {}", err)),
                        }
                    }
                }
            }
            Err(err) if err == ERROR_ACCESS_DENIED => SmartHealth {
                status: SmartStatus::RequiresElevation,
                temperature_c: fallback_temp,
                wear_pct: None,
                power_on_hours: None,
                source: "Win32 Storage".into(),
                note: Some("Run as Administrator for full SMART health status".into()),
            },
            Err(_) => SmartHealth {
                status: SmartStatus::Unsupported,
                temperature_c: fallback_temp,
                wear_pct: None,
                power_on_hours: None,
                source: "Win32 Storage".into(),
                note: None,
            },
        }
    }

    pub fn collect() -> Vec<PhysicalDiskDiag> {
        let sys_drive = std::env::var("SystemDrive")
            .unwrap_or_else(|_| "C:".into())
            .trim_end_matches(['\\', '/'])
            .to_ascii_uppercase();

        let bitmask = unsafe { GetLogicalDrives() };
        let mut by_disk: BTreeMap<u32, Vec<PartitionDiag>> = BTreeMap::new();
        let mut unlinked_parts: Vec<(PartitionDiag, Option<DevicePropertySummary>)> = Vec::new();
        let mut fallback_props_by_disk: BTreeMap<u32, DevicePropertySummary> = BTreeMap::new();

        for i in 0..26u32 {
            if (bitmask & (1 << i)) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let root = format!("{}:\\", letter);
            let root_w = to_wide_null(&root);
            let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
            if dtype != DRIVE_FIXED && dtype != DRIVE_REMOVABLE {
                continue;
            }

            let mut free_avail = 0u64;
            let mut total_bytes = 0u64;
            let mut total_free = 0u64;
            let ok_space = unsafe {
                GetDiskFreeSpaceExW(
                    root_w.as_ptr(),
                    &mut free_avail,
                    &mut total_bytes,
                    &mut total_free,
                )
            };
            if ok_space == 0 || total_bytes == 0 {
                continue;
            }

            let mut sec_per_cluster = 0u32;
            let mut bytes_per_sector = 0u32;
            let mut free_clusters = 0u32;
            let mut total_clusters = 0u32;
            let ok_cluster = unsafe {
                GetDiskFreeSpaceW(
                    root_w.as_ptr(),
                    &mut sec_per_cluster,
                    &mut bytes_per_sector,
                    &mut free_clusters,
                    &mut total_clusters,
                )
            };
            let cluster_bytes = if ok_cluster != 0 && sec_per_cluster > 0 && bytes_per_sector > 0 {
                Some(sec_per_cluster.saturating_mul(bytes_per_sector))
            } else {
                None
            };
            let sector_bytes = if ok_cluster != 0 && bytes_per_sector > 0 {
                Some(bytes_per_sector)
            } else {
                None
            };

            let mut label_buf = [0u16; 260];
            let mut fs_buf = [0u16; 64];
            let mut vol_serial: u32 = 0;
            let mut max_comp: u32 = 0;
            let mut fs_flags: u32 = 0;
            let ok_vol = unsafe {
                GetVolumeInformationW(
                    root_w.as_ptr(),
                    label_buf.as_mut_ptr(),
                    label_buf.len() as u32,
                    &mut vol_serial,
                    &mut max_comp,
                    &mut fs_flags,
                    fs_buf.as_mut_ptr(),
                    fs_buf.len() as u32,
                )
            };
            let (volume_label, file_system, serial_str, vol_ro) = if ok_vol != 0 {
                let lbl = utf16_buf_to_string(&label_buf);
                let fs_name = utf16_buf_to_string(&fs_buf);
                let ser = if vol_serial != 0 {
                    Some(format!("{:04X}-{:04X}", vol_serial >> 16, vol_serial & 0xFFFF))
                } else {
                    None
                };
                (
                    if lbl.is_empty() { format!("Drive {}", letter) } else { lbl },
                    if fs_name.is_empty() { "Unknown".into() } else { fs_name },
                    ser,
                    (fs_flags & FILE_READ_ONLY_VOLUME) != 0,
                )
            } else {
                (format!("Drive {}", letter), "Unknown".into(), None, false)
            };

            let vol_dev = format!(r"\\.\{}:", letter);
            let mut disk_num: Option<u32> = None;
            let mut offset_bytes: Option<u64> = None;
            let mut part_style = PartitionStyle::Unknown;
            let mut part_num: Option<u32> = None;
            let mut is_ro = vol_ro;
            let mut is_boot_or_sys = format!("{}:", letter) == sys_drive;
            let mut vol_props: Option<DevicePropertySummary> = None;

            if let Ok(vh) = open_device(&vol_dev, 0) {
                let mut extents: VolumeDiskExtents = unsafe { zeroed() };
                let mut returned: u32 = 0;
                let ok_ext = unsafe {
                    DeviceIoControl(
                        vh.0,
                        IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                        std::ptr::null(),
                        0,
                        (&mut extents as *mut VolumeDiskExtents) as *mut c_void,
                        size_of::<VolumeDiskExtents>() as u32,
                        &mut returned,
                        std::ptr::null_mut(),
                    )
                };
                if ok_ext != 0 && extents.number_of_disk_extents >= 1 {
                    let ext = extents.extents[0];
                    disk_num = Some(ext.disk_number);
                    if ext.starting_offset >= 0 {
                        offset_bytes = Some(ext.starting_offset as u64);
                    }
                }

                let mut pinfo: PartitionInformationEx = unsafe { zeroed() };
                let mut p_ret: u32 = 0;
                let ok_part = unsafe {
                    DeviceIoControl(
                        vh.0,
                        IOCTL_DISK_GET_PARTITION_INFO_EX,
                        std::ptr::null(),
                        0,
                        (&mut pinfo as *mut PartitionInformationEx) as *mut c_void,
                        size_of::<PartitionInformationEx>() as u32,
                        &mut p_ret,
                        std::ptr::null_mut(),
                    )
                };
                if ok_part != 0 {
                    part_style = map_partition_style(pinfo.partition_style);
                    if pinfo.partition_number > 0 {
                        part_num = Some(pinfo.partition_number);
                    }
                    if offset_bytes.is_none() && pinfo.starting_offset >= 0 {
                        offset_bytes = Some(pinfo.starting_offset as u64);
                    }
                    match part_style {
                        PartitionStyle::Mbr => {
                            if pinfo.detail[1] != 0 {
                                is_boot_or_sys = true;
                            }
                        }
                        PartitionStyle::Gpt => {
                            if pinfo.is_service_partition != 0 || is_gpt_efi_system_type(&pinfo.detail)
                            {
                                is_boot_or_sys = true;
                            }
                        }
                        _ => {}
                    }
                }

                if !is_ro && query_is_read_only(vh.0) {
                    is_ro = true;
                }

                let props = query_device_properties(vh.0);
                if let Some(dn) = disk_num {
                    fallback_props_by_disk.entry(dn).or_insert(props);
                } else {
                    vol_props = Some(props);
                }
            }

            let aligned_4k = offset_bytes.map(is_4k_aligned);
            let used_bytes = total_bytes.saturating_sub(free_avail);
            let disk_id = disk_num
                .map(|dn| format!("disk:{}", dn))
                .unwrap_or_else(|| format!("vol:{}", letter));

            let part = PartitionDiag {
                id: format!("part:{}:", letter.to_ascii_lowercase()),
                disk_id: disk_id.clone(),
                mount: Some(root),
                volume_label,
                device_path: vol_dev,
                file_system,
                total_bytes,
                free_bytes: free_avail,
                used_bytes,
                cluster_bytes,
                sector_bytes,
                offset_bytes,
                aligned_4k,
                partition_number: part_num,
                partition_style: part_style,
                is_removable: dtype == DRIVE_REMOVABLE,
                is_read_only: is_ro,
                is_boot_or_system: is_boot_or_sys,
                volume_serial: serial_str,
            };

            if let Some(dn) = disk_num {
                by_disk.entry(dn).or_default().push(part);
            } else {
                unlinked_parts.push((part, vol_props));
            }
        }

        // Also probe PhysicalDrive0..16 for any disk without mounted letters (or unformatted USB).
        let mut seen_disks: BTreeMap<u32, Vec<PartitionDiag>> = by_disk;
        for idx in 0..16u32 {
            if seen_disks.contains_key(&idx) {
                continue;
            }
            let phys = format!(r"\\.\PhysicalDrive{}", idx);
            if let Ok(h) = open_device(&phys, 0) {
                let geom = query_disk_geometry_size(h.0);
                if geom.is_some() {
                    seen_disks.entry(idx).or_default();
                }
            }
        }

        let mut disks = Vec::new();
        for (dn, mut parts) in seen_disks {
            parts.sort_by(|a, b| a.mount.cmp(&b.mount));
            let phys_path = format!(r"\\.\PhysicalDrive{}", dn);

            let mut summary = DevicePropertySummary::default();
            let mut size_bytes = 0u64;
            let mut geom_bps = None;
            let mut disk_ro = false;
            let mut probed_ok = false;

            if let Ok(h) = open_device(&phys_path, 0) {
                probed_ok = true;
                summary = query_device_properties(h.0);
                if let Some((sz, bps)) = query_disk_geometry_size(h.0) {
                    size_bytes = sz;
                    geom_bps = bps;
                }
                disk_ro = query_is_read_only(h.0);
            }
            if !probed_ok {
                if let Some(fb) = fallback_props_by_disk.remove(&dn) {
                    summary = fb;
                }
            }

            let reg_info = registry_friendly_name(dn);
            let model = summary
                .model
                .clone()
                .or_else(|| reg_info.as_ref().map(|(n, _)| n.clone()))
                .unwrap_or_else(|| format!("PhysicalDrive{}", dn));

            let mut bus_type = map_bus_type(summary.bus_raw, &model);
            if bus_type == BusType::Scsi {
                if let Some((_, Some(ref pnp))) = reg_info {
                    if pnp.to_ascii_lowercase().contains("nvme") {
                        bus_type = BusType::Nvme;
                    }
                }
            }

            let any_part_removable = parts.iter().any(|p| p.is_removable);
            let is_removable =
                summary.removable || any_part_removable || matches!(bus_type, BusType::Usb | BusType::Sd);
            let media_kind = if bus_type == BusType::Virtual {
                MediaKind::Virtual
            } else if is_removable {
                if bus_type == BusType::Usb && summary.seek_penalty == Some(false) && !summary.removable {
                    MediaKind::Ssd
                } else {
                    MediaKind::Removable
                }
            } else if summary.seek_penalty == Some(false) || bus_type == BusType::Nvme {
                MediaKind::Ssd
            } else if summary.seek_penalty == Some(true) {
                MediaKind::Hdd
            } else {
                MediaKind::Unknown
            };

            let partition_style = parts
                .iter()
                .map(|p| p.partition_style)
                .find(|s| *s != PartitionStyle::Unknown)
                .unwrap_or(PartitionStyle::Unknown);

            if size_bytes == 0 {
                size_bytes = parts.iter().map(|p| p.total_bytes).sum();
            }
            let logical_sector_bytes = summary.logical_sector.or(geom_bps).or_else(|| {
                parts.iter().find_map(|p| p.sector_bytes)
            });
            let physical_sector_bytes = summary.physical_sector.or(logical_sector_bytes);
            if !disk_ro && !parts.is_empty() && parts.iter().all(|p| p.is_read_only) {
                disk_ro = true;
            }
            let smart = query_smart_health(&phys_path, summary.temperature_c, bus_type);

            disks.push(PhysicalDiskDiag {
                id: format!("disk:{}", dn),
                device_path: phys_path,
                model,
                vendor: summary.vendor,
                serial: summary.serial,
                firmware: summary.firmware,
                bus_type,
                media_kind,
                partition_style,
                size_bytes,
                logical_sector_bytes,
                physical_sector_bytes,
                trim_supported: summary.trim_enabled,
                is_removable,
                is_read_only: disk_ro,
                smart,
                partitions: parts,
            });
        }

        for (p, props_opt) in unlinked_parts {
            let props = props_opt.unwrap_or_default();
            let model = props
                .model
                .clone()
                .unwrap_or_else(|| p.volume_label.clone());
            let bus_type = map_bus_type(props.bus_raw, &model);
            let is_removable =
                props.removable || p.is_removable || matches!(bus_type, BusType::Usb | BusType::Sd);
            let media_kind = if is_removable {
                MediaKind::Removable
            } else if bus_type == BusType::Virtual {
                MediaKind::Virtual
            } else if props.seek_penalty == Some(false) {
                MediaKind::Ssd
            } else {
                MediaKind::Unknown
            };

            disks.push(PhysicalDiskDiag {
                id: p.disk_id.clone(),
                device_path: p.device_path.clone(),
                model,
                vendor: props.vendor,
                serial: props.serial,
                firmware: props.firmware,
                bus_type,
                media_kind,
                partition_style: p.partition_style,
                size_bytes: p.total_bytes,
                logical_sector_bytes: props.logical_sector.or(p.sector_bytes),
                physical_sector_bytes: props.physical_sector.or(p.sector_bytes),
                trim_supported: props.trim_enabled,
                is_removable,
                is_read_only: p.is_read_only,
                smart: SmartHealth {
                    status: SmartStatus::Unsupported,
                    temperature_c: props.temperature_c,
                    wear_pct: None,
                    power_on_hours: None,
                    source: "Volume".into(),
                    note: None,
                },
                partitions: vec![p],
            });
        }

        disks.sort_by(|a, b| a.id.cmp(&b.id));
        disks
    }
}

#[cfg(unix)]
mod unix_diag {
    use super::is_4k_aligned;
    use crate::models::{
        BusType, MediaKind, PartitionDiag, PartitionStyle, PhysicalDiskDiag, SmartHealth,
        SmartStatus,
    };
    use std::collections::HashMap;
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use std::process::Command;
    use sysinfo::Disks;

    #[derive(Clone)]
    struct MountMeta {
        mount: String,
        fs: String,
        is_ro: bool,
    }

    fn unescape_proc_mount(s: &str) -> String {
        s.replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\012", "\n")
            .replace("\\134", "\\")
    }

    fn read_proc_mounts() -> HashMap<String, MountMeta> {
        let mut map = HashMap::new();
        let Ok(raw) = fs::read_to_string("/proc/mounts") else {
            return map;
        };
        for line in raw.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 {
                continue;
            }
            let dev = unescape_proc_mount(cols[0]);
            if !dev.starts_with("/dev/") {
                continue;
            }
            let mount = unescape_proc_mount(cols[1]);
            let fs = cols[2].to_string();
            let opts = cols[3];
            let is_ro = opts.split(',').any(|o| o == "ro");
            let meta = MountMeta { mount, fs, is_ro };
            if let Ok(canon) = fs::canonicalize(&dev) {
                map.entry(canon.to_string_lossy().into_owned())
                    .or_insert_with(|| meta.clone());
            }
            map.entry(dev).or_insert(meta);
        }
        map
    }

    fn read_trimmed(path: &Path) -> Option<String> {
        fs::read_to_string(path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    fn read_u64(path: &Path) -> Option<u64> {
        read_trimmed(path)?.parse::<u64>().ok()
    }

    fn read_u32(path: &Path) -> Option<u32> {
        read_trimmed(path)?.parse::<u32>().ok()
    }

    fn detect_bus_and_virtual(sys_block: &Path, dev_name: &str, vendor: Option<&str>, model: &str) -> BusType {
        let link_str = fs::read_link(sys_block)
            .ok()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let dev_canon = fs::canonicalize(sys_block.join("device"))
            .ok()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let combined = format!(
            "{} {} {} {} {}",
            dev_name.to_ascii_lowercase(),
            link_str,
            dev_canon,
            vendor.unwrap_or("").to_ascii_lowercase(),
            model.to_ascii_lowercase()
        );

        if combined.contains("/usb") || combined.contains("usb") {
            BusType::Usb
        } else if dev_name.starts_with("nvme") || combined.contains("nvme") {
            BusType::Nvme
        } else if dev_name.starts_with("mmcblk") || combined.contains("/mmc") {
            BusType::Sd
        } else if dev_name.starts_with("vd")
            || dev_name.starts_with("xvd")
            || combined.contains("vmbus")
            || combined.contains("virtio")
            || combined.contains("xen")
            || combined.contains("virtual")
            || combined.contains("msft")
            || combined.contains("qemu")
            || combined.contains("vmware")
        {
            BusType::Virtual
        } else if combined.contains("/ata") {
            BusType::Sata
        } else if combined.contains("/scsi") || combined.contains("/sas") {
            BusType::Scsi
        } else {
            BusType::Unknown
        }
    }

    fn query_linux_smart(dev_path: &str, bus: BusType) -> SmartHealth {
        if bus == BusType::Virtual {
            return SmartHealth {
                status: SmartStatus::Unsupported,
                temperature_c: None,
                wear_pct: None,
                power_on_hours: None,
                source: "Virtual".into(),
                note: Some("Virtual block device does not expose SMART".into()),
            };
        }

        if let Err(err) = fs::File::open(dev_path) {
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                return SmartHealth {
                    status: SmartStatus::RequiresElevation,
                    temperature_c: None,
                    wear_pct: None,
                    power_on_hours: None,
                    source: "Linux block".into(),
                    note: Some("Run with elevated privileges or smartctl access".into()),
                };
            }
            return SmartHealth {
                status: SmartStatus::Unsupported,
                temperature_c: None,
                wear_pct: None,
                power_on_hours: None,
                source: "Linux block".into(),
                note: None,
            };
        }

        if let Ok(out) = Command::new("smartctl")
            .args(["-H", "-A", "-j", dev_path])
            .output()
        {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                let passed = val
                    .get("smart_status")
                    .and_then(|s| s.get("passed"))
                    .and_then(|v| v.as_bool());
                let temp = val
                    .get("temperature")
                    .and_then(|t| t.get("current"))
                    .and_then(|v| v.as_i64())
                    .map(|t| t as i16);
                let poh = val
                    .get("power_on_time")
                    .and_then(|p| p.get("hours"))
                    .and_then(|v| v.as_u64());
                let status = match passed {
                    Some(true) => SmartStatus::Healthy,
                    Some(false) => SmartStatus::Critical,
                    None => SmartStatus::Unknown,
                };
                return SmartHealth {
                    status,
                    temperature_c: temp,
                    wear_pct: None,
                    power_on_hours: poh,
                    source: "smartctl".into(),
                    note: None,
                };
            }
        }

        SmartHealth {
            status: SmartStatus::Unknown,
            temperature_c: None,
            wear_pct: None,
            power_on_hours: None,
            source: "Linux sysfs".into(),
            note: None,
        }
    }

    pub fn collect() -> Vec<PhysicalDiskDiag> {
        let mounts = read_proc_mounts();
        let sys_disks = Disks::new_with_refreshed_list();
        let mut mount_spaces: HashMap<String, (u64, u64)> = HashMap::new();
        for d in sys_disks.list() {
            mount_spaces.insert(
                d.mount_point().to_string_lossy().into_owned(),
                (d.total_space(), d.available_space()),
            );
        }

        let mut disks = Vec::new();
        let Ok(block_rd) = fs::read_dir("/sys/block") else {
            return disks;
        };

        for entry in block_rd.flatten() {
            let dev_name = entry.file_name().to_string_lossy().into_owned();
            if dev_name.starts_with("loop")
                || dev_name.starts_with("ram")
                || dev_name.starts_with("zram")
            {
                continue;
            }
            let sys_block = entry.path();
            let size_sectors = read_u64(&sys_block.join("size")).unwrap_or(0);
            if size_sectors == 0 {
                continue;
            }
            let size_bytes = size_sectors.saturating_mul(512);
            let ro_flag = read_u64(&sys_block.join("ro")).unwrap_or(0) != 0;
            let removable_flag = read_u64(&sys_block.join("removable")).unwrap_or(0) != 0;
            let rotational = read_u64(&sys_block.join("queue/rotational"));
            let logical_sector_bytes = read_u32(&sys_block.join("queue/logical_block_size"));
            let physical_sector_bytes = read_u32(&sys_block.join("queue/physical_block_size"))
                .or(logical_sector_bytes);
            let discard_max = read_u64(&sys_block.join("queue/discard_max_bytes"));
            let trim_supported = discard_max.map(|b| b > 0);

            let vendor = read_trimmed(&sys_block.join("device/vendor"));
            let model = read_trimmed(&sys_block.join("device/model"))
                .or_else(|| read_trimmed(&sys_block.join("device/name")))
                .unwrap_or_else(|| dev_name.clone());
            let serial = read_trimmed(&sys_block.join("device/serial"));
            let firmware = read_trimmed(&sys_block.join("device/rev"))
                .or_else(|| read_trimmed(&sys_block.join("device/firmware_rev")));

            let bus_type = detect_bus_and_virtual(&sys_block, &dev_name, vendor.as_deref(), &model);
            let is_removable =
                removable_flag || matches!(bus_type, BusType::Usb | BusType::Sd);
            let media_kind = if bus_type == BusType::Virtual {
                MediaKind::Virtual
            } else if is_removable {
                MediaKind::Removable
            } else if rotational == Some(0) || bus_type == BusType::Nvme {
                MediaKind::Ssd
            } else if rotational == Some(1) {
                MediaKind::Hdd
            } else {
                MediaKind::Unknown
            };

            let disk_id = format!("disk:{}", dev_name);
            let mut partitions: Vec<PartitionDiag> = Vec::new();
            let mut part_entries: Vec<(u32, String, std::path::PathBuf)> = Vec::new();

            if let Ok(sub_rd) = fs::read_dir(&sys_block) {
                for sub in sub_rd.flatten() {
                    let spath = sub.path();
                    if let Some(pnum) = read_u32(&spath.join("partition")) {
                        let pname = sub.file_name().to_string_lossy().into_owned();
                        part_entries.push((pnum, pname, spath));
                    }
                }
            }
            part_entries.sort_by_key(|x| x.0);

            for (pnum, pname, spath) in part_entries {
                let p_dev = format!("/dev/{}", pname);
                let p_sectors = read_u64(&spath.join("size")).unwrap_or(0);
                let p_total_raw = p_sectors.saturating_mul(512);
                let offset_bytes = read_u64(&spath.join("start")).map(|s| s.saturating_mul(512));
                let aligned_4k = offset_bytes.map(is_4k_aligned);
                let p_ro_sys = read_u64(&spath.join("ro")).unwrap_or(0) != 0 || ro_flag;

                let mm = mounts.get(&p_dev);
                let mount = mm.map(|m| m.mount.clone());
                let file_system = mm.map(|m| m.fs.clone()).unwrap_or_else(|| "Unmounted".into());
                let is_ro = p_ro_sys || mm.map(|m| m.is_ro).unwrap_or(false);

                let (total_bytes, free_bytes, cluster_bytes) = if let Some(ref mp) = mount {
                    let (t, f) = mount_spaces.get(mp).copied().unwrap_or((p_total_raw, 0));
                    let blk = fs::metadata(mp)
                        .ok()
                        .map(|m| m.blksize() as u32)
                        .filter(|&b| b > 0)
                        .or(physical_sector_bytes);
                    (if t > 0 { t } else { p_total_raw }, f, blk)
                } else {
                    (p_total_raw, 0, physical_sector_bytes)
                };

                let is_boot_or_system = mount
                    .as_deref()
                    .map(|m| m == "/" || m.starts_with("/boot"))
                    .unwrap_or(false);

                partitions.push(PartitionDiag {
                    id: format!("part:{}", pname),
                    disk_id: disk_id.clone(),
                    mount,
                    volume_label: pname,
                    device_path: p_dev,
                    file_system,
                    total_bytes,
                    free_bytes,
                    used_bytes: total_bytes.saturating_sub(free_bytes),
                    cluster_bytes,
                    sector_bytes: logical_sector_bytes,
                    offset_bytes,
                    aligned_4k,
                    partition_number: Some(pnum),
                    partition_style: PartitionStyle::Unknown,
                    is_removable,
                    is_read_only: is_ro,
                    is_boot_or_system,
                    volume_serial: None,
                });
            }

            let whole_dev = format!("/dev/{}", dev_name);
            if partitions.is_empty() {
                if let Some(mm) = mounts.get(&whole_dev) {
                    let (t, f) = mount_spaces
                        .get(&mm.mount)
                        .copied()
                        .unwrap_or((size_bytes, 0));
                    let blk = fs::metadata(&mm.mount)
                        .ok()
                        .map(|m| m.blksize() as u32)
                        .filter(|&b| b > 0)
                        .or(physical_sector_bytes);
                    let is_boot_or_system = mm.mount == "/" || mm.mount.starts_with("/boot");
                    partitions.push(PartitionDiag {
                        id: format!("part:{}", dev_name),
                        disk_id: disk_id.clone(),
                        mount: Some(mm.mount.clone()),
                        volume_label: dev_name.clone(),
                        device_path: whole_dev.clone(),
                        file_system: mm.fs.clone(),
                        total_bytes: if t > 0 { t } else { size_bytes },
                        free_bytes: f,
                        used_bytes: t.saturating_sub(f),
                        cluster_bytes: blk,
                        sector_bytes: logical_sector_bytes,
                        offset_bytes: Some(0),
                        aligned_4k: Some(true),
                        partition_number: None,
                        partition_style: PartitionStyle::Raw,
                        is_removable,
                        is_read_only: ro_flag || mm.is_ro,
                        is_boot_or_system,
                        volume_serial: None,
                    });
                }
            }

            let smart = query_linux_smart(&whole_dev, bus_type);
            disks.push(PhysicalDiskDiag {
                id: disk_id,
                device_path: whole_dev,
                model,
                vendor,
                serial,
                firmware,
                bus_type,
                media_kind,
                partition_style: PartitionStyle::Unknown,
                size_bytes,
                logical_sector_bytes,
                physical_sector_bytes,
                trim_supported,
                is_removable,
                is_read_only: ro_flag,
                smart,
                partitions,
            });
        }

        disks.sort_by(|a, b| a.device_path.cmp(&b.device_path));
        disks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MediaKind, PartitionDiag, PartitionStyle, SmartHealth, SmartStatus};

    #[test]
    fn alignment_4k_math_is_exact() {
        assert!(is_4k_aligned(0));
        assert!(is_4k_aligned(4096));
        assert!(is_4k_aligned(1_048_576));
        assert!(!is_4k_aligned(32_256));
        assert!(!is_4k_aligned(512));
    }

    #[test]
    fn diagnostics_models_serialize_cleanly() {
        let snap = DiagnosticsSnapshot {
            generated_at: "2026-12-03T03:00:00".into(),
            host_os: "windows".into(),
            disk_count: 1,
            partition_count: 1,
            usb_count: 0,
            disks: vec![PhysicalDiskDiag {
                id: "disk:0".into(),
                device_path: r"\\.\PhysicalDrive0".into(),
                model: "WD Blue SN550".into(),
                vendor: Some("WDC".into()),
                serial: None,
                firmware: None,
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
                    temperature_c: Some(38),
                    wear_pct: None,
                    power_on_hours: None,
                    source: "IOCTL_STORAGE_PREDICT_FAILURE".into(),
                    note: None,
                },
                partitions: vec![PartitionDiag {
                    id: "part:c:".into(),
                    disk_id: "disk:0".into(),
                    mount: Some("C:\\".into()),
                    volume_label: "OS".into(),
                    device_path: r"\\.\C:".into(),
                    file_system: "NTFS".into(),
                    total_bytes: 1_000_000_000_000,
                    free_bytes: 200_000_000_000,
                    used_bytes: 800_000_000_000,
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
            }],
        };

        let json_str = serde_json::to_string(&snap).unwrap();
        let back: DiagnosticsSnapshot = serde_json::from_str(&json_str).unwrap();
        assert_eq!(back.disk_count, 1);
        assert_eq!(back.disks[0].bus_type, BusType::Nvme);
        assert_eq!(back.disks[0].partitions[0].aligned_4k, Some(true));
    }

    #[test]
    fn collect_diagnostics_detects_host_storage_safely() {
        let snap = collect_diagnostics(None, false);
        assert!(!snap.disks.is_empty(), "Expected at least one host disk");
        assert_eq!(snap.disk_count, snap.disks.len());
        let expected_parts: usize = snap.disks.iter().map(|d| d.partitions.len()).sum();
        assert_eq!(snap.partition_count, expected_parts);
    }

    #[test]
    fn quick_bench_runs_and_cleans_up_temp_file_immediately() {
        let temp = std::env::temp_dir();
        let res = run_quick_bench_with_size(&temp, "TEMP", 1).unwrap();
        assert!(res.cleaned_up);
        assert!(res.seq_write_mb_s > 0.0);
        assert!(res.seq_read_mb_s > 0.0);
    }
}
