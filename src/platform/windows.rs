#[cfg(windows)]
mod inner {
    use crate::models::{
        AppEntry, CacheEntry, CleanMethod, DiskStatus, EntryKind, InstalledSoftwareEntry,
        ItemCategory, MarginTarget, BYTES_PER_MB,
    };
    use crate::platform::{
        discover_steam_apps_in_libraries, discover_steam_installed_software,
        discover_steam_unmanifested_in_libraries, evaluate_disk_fields, normalize_mount_query,
        parse_steam_library_folders, parse_yyyymmdd_date, path_timestamps, PlatformAdapter,
    };
    use crate::scanner::{dir_size_bytes, dir_write_stats, ScanBucket};
    use anyhow::{anyhow, Context, Result};
    use rayon::prelude::*;
    use std::collections::{HashMap, HashSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use sysinfo::Disks;
    use windows_sys::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHFileOperationW, SHQueryRecycleBinW, FOF_ALLOWUNDO,
        FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHERB_NOCONFIRMATION,
        SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHFILEOPSTRUCTW, SHQUERYRBINFO,
    };
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    pub struct WindowsPlatform;

    fn get_primary_ssd_model() -> Option<String> {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let enum_key = hklm
            .open_subkey("SYSTEM\\CurrentControlSet\\Services\\disk\\Enum")
            .ok()?;
        let dev_id: String = enum_key.get_value("0").ok()?;
        let dev_key = hklm
            .open_subkey(format!("SYSTEM\\CurrentControlSet\\Enum\\{}", dev_id))
            .ok()?;
        let friendly: String = dev_key.get_value("FriendlyName").ok()?;
        let trimmed = friendly.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    fn query_recycle_bin_bytes() -> u64 {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        let hr = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
        if hr == 0 {
            info.i64Size.max(0) as u64
        } else {
            0
        }
    }

    fn steam_libraries_for_windows() -> Vec<PathBuf> {
        let default_steam = PathBuf::from(r"C:\Program Files (x86)\Steam");
        let vdf = default_steam.join("steamapps").join("libraryfolders.vdf");
        let mut libs = parse_steam_library_folders(&vdf);
        if default_steam.exists() && !libs.iter().any(|p| p == &default_steam) {
            libs.insert(0, default_steam);
        }
        libs
    }

    fn drive_root_prefix(disk_mount: &str) -> String {
        let norm = normalize_mount_query(disk_mount);
        norm.trim_end_matches('\\').to_ascii_uppercase() + "\\"
    }

    fn is_user_profile_on_drive(disk_mount: &str) -> Option<PathBuf> {
        let home = dirs::home_dir()?;
        let home_lower = home.to_string_lossy().to_ascii_lowercase();
        let mount_lower = normalize_mount_query(disk_mount);
        if home_lower.starts_with(&mount_lower) {
            Some(home)
        } else {
            None
        }
    }

    #[derive(Clone)]
    struct RegAppMeta {
        display_name: String,
        version: Option<String>,
        publisher: Option<String>,
        installed_at: Option<String>,
        install_location: Option<PathBuf>,
        reported_bytes: Option<u64>,
        source: String,
    }

    fn read_nonempty_reg_string(key: &RegKey, name: &str) -> Option<String> {
        let val: String = key.get_value(name).ok()?;
        let trimmed = val.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    fn read_all_registry_entries() -> Vec<RegAppMeta> {
        let mut list = Vec::new();
        let roots = [
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
                "Windows Registry (HKLM)",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
                "Windows Registry (WOW64)",
            ),
            (
                HKEY_CURRENT_USER,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
                "Windows Registry (HKCU)",
            ),
        ];

        for (hive, sub, source_label) in roots {
            let root = RegKey::predef(hive);
            let Ok(uninst) = root.open_subkey(sub) else {
                continue;
            };
            for key_name in uninst.enum_keys().flatten() {
                let Ok(app_key) = uninst.open_subkey(&key_name) else {
                    continue;
                };
                let sys_comp: u32 = app_key.get_value("SystemComponent").unwrap_or(0);
                if sys_comp == 1 {
                    continue;
                }
                let Some(display_name) = read_nonempty_reg_string(&app_key, "DisplayName") else {
                    continue;
                };
                let version = read_nonempty_reg_string(&app_key, "DisplayVersion");
                let publisher = read_nonempty_reg_string(&app_key, "Publisher");
                let loc_raw = read_nonempty_reg_string(&app_key, "InstallLocation")
                    .map(|s| s.trim_matches('"').replace('/', "\\"));
                let install_location = loc_raw.as_deref().map(PathBuf::from);
                let install_date_reg = read_nonempty_reg_string(&app_key, "InstallDate")
                    .and_then(|s| parse_yyyymmdd_date(&s));
                let installed_at = install_date_reg.or_else(|| {
                    install_location
                        .as_deref()
                        .filter(|p| p.exists())
                        .and_then(|p| path_timestamps(p).0)
                });
                let est_kb: u32 = app_key.get_value("EstimatedSize").unwrap_or(0);
                let reported_bytes = if est_kb > 0 {
                    Some((est_kb as u64) * 1024)
                } else {
                    None
                };
                list.push(RegAppMeta {
                    display_name,
                    version,
                    publisher,
                    installed_at,
                    install_location,
                    reported_bytes,
                    source: source_label.to_string(),
                });
            }
        }
        list
    }

    fn to_wide_double_null(s: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        let mut wide: Vec<u16> = s.as_os_str().encode_wide().collect();
        wide.push(0);
        wide.push(0);
        wide
    }

    impl PlatformAdapter for WindowsPlatform {
        fn list_disks(&self, margin_target: MarginTarget) -> Vec<DiskStatus> {
            let disks = Disks::new_with_refreshed_list();
            let ssd = get_primary_ssd_model();
            let mut out = Vec::new();
            for d in disks.list() {
                let mount = d.mount_point().to_string_lossy().into_owned();
                let name = d.name().to_string_lossy().into_owned();
                let fs_name = d.file_system().to_string_lossy().into_owned();
                let total = d.total_space();
                let free = d.available_space();
                if total == 0 {
                    continue;
                }
                let model = if !d.is_removable() {
                    ssd.clone()
                } else {
                    None
                };
                out.push(evaluate_disk_fields(
                    mount,
                    name,
                    model,
                    fs_name,
                    d.is_removable(),
                    total,
                    free,
                    margin_target,
                ));
            }
            out.sort_by(|a, b| a.mount.cmp(&b.mount));
            out
        }

        fn scan_buckets(&self, disk_mount: &str) -> Vec<ScanBucket> {
            let root_str = drive_root_prefix(disk_mount);
            let root = PathBuf::from(&root_str);
            let mut buckets = Vec::new();
            let mut root_skips: Vec<String> = vec![
                "Windows".into(),
                "System Volume Information".into(),
                "Recovery".into(),
                "Boot".into(),
                "$WinREAgent".into(),
            ];

            let mount_lower = normalize_mount_query(disk_mount);
            for lib in steam_libraries_for_windows() {
                let lib_lower = lib.to_string_lossy().to_ascii_lowercase();
                if lib_lower.starts_with(&mount_lower) {
                    let steamapps = lib.join("steamapps");
                    buckets.push(ScanBucket {
                        label: "Steam (games)".into(),
                        path: steamapps.join("common"),
                        skip_children: vec![],
                        default_category: ItemCategory::Game,
                    });
                    buckets.push(ScanBucket {
                        label: "Steam (workshop/other)".into(),
                        path: steamapps,
                        skip_children: vec!["common".into()],
                        default_category: ItemCategory::Game,
                    });
                    buckets.push(ScanBucket {
                        label: "Steam (client)".into(),
                        path: lib.clone(),
                        skip_children: vec!["steamapps".into()],
                        default_category: ItemCategory::Program,
                    });
                    if lib.parent() == Some(root.as_path()) {
                        if let Some(name) = lib.file_name().and_then(|n| n.to_str()) {
                            root_skips.push(name.to_string());
                        }
                    }
                }
            }

            if root_str.eq_ignore_ascii_case("C:\\") {
                for (label, path, cat) in [
                    (
                        "Epic Games",
                        r"C:\Program Files\Epic Games",
                        ItemCategory::Game,
                    ),
                    (
                        "Battlestate Games",
                        r"C:\Battlestate Games",
                        ItemCategory::Game,
                    ),
                    ("Riot Games", r"C:\Riot Games", ItemCategory::Game),
                    ("XboxGames", r"C:\XboxGames", ItemCategory::Game),
                ] {
                    buckets.push(ScanBucket {
                        label: label.into(),
                        path: PathBuf::from(path),
                        skip_children: vec![],
                        default_category: cat,
                    });
                }

                buckets.push(ScanBucket {
                    label: "Program Files".into(),
                    path: PathBuf::from(r"C:\Program Files"),
                    skip_children: vec!["Epic Games".into(), "WindowsApps".into()],
                    default_category: ItemCategory::Program,
                });
                buckets.push(ScanBucket {
                    label: "Program Files (x86)".into(),
                    path: PathBuf::from(r"C:\Program Files (x86)"),
                    skip_children: vec!["Steam".into()],
                    default_category: ItemCategory::Program,
                });
                buckets.push(ScanBucket {
                    label: "ProgramData".into(),
                    path: PathBuf::from(r"C:\ProgramData"),
                    skip_children: vec![],
                    default_category: ItemCategory::AppData,
                });
                buckets.push(ScanBucket {
                    label: "Users\\Public".into(),
                    path: PathBuf::from(r"C:\Users\Public"),
                    skip_children: vec![],
                    default_category: ItemCategory::Personal,
                });

                root_skips.extend(
                    [
                        "Program Files",
                        "Program Files (x86)",
                        "ProgramData",
                        "Users",
                        "Battlestate Games",
                        "Riot Games",
                        "XboxGames",
                    ]
                    .into_iter()
                    .map(String::from),
                );
            }

            if let Some(home) = is_user_profile_on_drive(disk_mount) {
                let local_appdata = home.join("AppData").join("Local");
                let roaming_appdata = home.join("AppData").join("Roaming");
                let locallow_appdata = home.join("AppData").join("LocalLow");

                buckets.push(ScanBucket {
                    label: "Local\\Programs".into(),
                    path: local_appdata.join("Programs"),
                    skip_children: vec![],
                    default_category: ItemCategory::Program,
                });
                buckets.push(ScanBucket {
                    label: "Store/WSL (Packages)".into(),
                    path: local_appdata.join("Packages"),
                    skip_children: vec![],
                    default_category: ItemCategory::Container,
                });
                buckets.push(ScanBucket {
                    label: "AppData\\Local".into(),
                    path: local_appdata,
                    skip_children: vec!["Programs".into(), "Packages".into()],
                    default_category: ItemCategory::AppData,
                });
                buckets.push(ScanBucket {
                    label: "AppData\\Roaming".into(),
                    path: roaming_appdata,
                    skip_children: vec![],
                    default_category: ItemCategory::AppData,
                });
                buckets.push(ScanBucket {
                    label: "AppData\\LocalLow".into(),
                    path: locallow_appdata,
                    skip_children: vec![],
                    default_category: ItemCategory::AppData,
                });
                buckets.push(ScanBucket {
                    label: "User .cache".into(),
                    path: home.join(".cache"),
                    skip_children: vec![],
                    default_category: ItemCategory::Cache,
                });
                buckets.push(ScanBucket {
                    label: "User Profile".into(),
                    path: home,
                    skip_children: vec!["AppData".into(), ".cache".into()],
                    default_category: ItemCategory::Personal,
                });
            }

            buckets.push(ScanBucket {
                label: format!("Root {}", root_str),
                path: root,
                skip_children: root_skips,
                default_category: ItemCategory::Other,
            });

            buckets
        }

        fn classify_scan_item(
            &self,
            bucket: &ScanBucket,
            name: &str,
            path: &Path,
            _is_file: bool,
        ) -> (ItemCategory, EntryKind) {
            let lower_name = name.to_ascii_lowercase();
            let lower_path = path.to_string_lossy().to_ascii_lowercase();

            if lower_name == "$recycle.bin" {
                return (ItemCategory::Trash, EntryKind::Trash);
            }
            if matches!(
                lower_name.as_str(),
                "pagefile.sys" | "hiberfil.sys" | "swapfile.sys"
            ) {
                return (ItemCategory::System, EntryKind::Protected);
            }
            if lower_name.contains("canonicalgrouplimited.ubuntu") || lower_name.contains("wsl") {
                return (ItemCategory::Container, EntryKind::VirtualDisk);
            }
            if lower_name == "temp" || lower_name == "crashdumps" {
                return (ItemCategory::Temp, EntryKind::Temp);
            }
            if lower_path.contains("\\nvidia\\dxcache")
                || lower_name == "pip"
                || lower_name == "ckan"
                || lower_name == "npm-cache"
                || lower_name == "huggingface"
                || lower_name == ".gradle"
                || lower_path.contains("\\local\\nvidia")
            {
                return (ItemCategory::Cache, EntryKind::Cache);
            }
            if lower_name == ".vscode"
                || lower_path.ends_with("\\roaming\\code")
                || lower_path.contains("\\programdata\\nvidia")
            {
                return (ItemCategory::AppData, EntryKind::Protected);
            }
            if matches!(
                lower_name.as_str(),
                "roblox" | "android" | "python" | "wisprflow" | "discord" | "pd launcher"
            ) {
                return (ItemCategory::Program, EntryKind::Cache);
            }
            if matches!(
                lower_name.as_str(),
                "downloads" | "documents" | "desktop" | "videos" | "music" | "pictures"
            ) {
                return (ItemCategory::Personal, EntryKind::Protected);
            }

            (bucket.default_category, EntryKind::Cache)
        }

        fn discover_apps(&self, disk_mount: &str) -> Vec<AppEntry> {
            let mut apps = Vec::new();
            let mut seen_paths: HashSet<String> = HashSet::new();
            let reg_entries = read_all_registry_entries();
            let mut reg_by_loc: HashMap<String, &RegAppMeta> = HashMap::new();
            let mut reg_by_name: HashMap<String, &RegAppMeta> = HashMap::new();
            for r in &reg_entries {
                if let Some(ref loc) = r.install_location {
                    let norm = loc
                        .to_string_lossy()
                        .replace('/', "\\")
                        .trim_end_matches('\\')
                        .to_ascii_lowercase();
                    if !norm.is_empty() {
                        reg_by_loc.entry(norm).or_insert(r);
                    }
                }
                reg_by_name
                    .entry(r.display_name.to_ascii_lowercase())
                    .or_insert(r);
            }
            let libs = steam_libraries_for_windows();
            let mount_lower = normalize_mount_query(disk_mount);

            for app in discover_steam_apps_in_libraries(&libs, disk_mount) {
                seen_paths.insert(
                    app.path
                        .to_string_lossy()
                        .trim_end_matches('\\')
                        .to_ascii_lowercase(),
                );
                apps.push(app);
            }

            struct AppCandidate {
                id: String,
                name: String,
                source: String,
                category: ItemCategory,
                path: PathBuf,
                reported_bytes: Option<u64>,
                min_bytes: u64,
                note: Option<String>,
                version: Option<String>,
                publisher: Option<String>,
                installed_at: Option<String>,
            }
            let mut candidates: Vec<AppCandidate> = Vec::new();

            if mount_lower == "c:\\" {
                let epic_manifests =
                    PathBuf::from(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
                if let Ok(rd) = fs::read_dir(&epic_manifests) {
                    for entry in rd.flatten() {
                        if entry.path().extension().and_then(|e| e.to_str()) != Some("item") {
                            continue;
                        }
                        let Ok(raw) = fs::read_to_string(entry.path()) else {
                            continue;
                        };
                        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
                            continue;
                        };
                        let name = val
                            .get("DisplayName")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Epic Game")
                            .to_string();
                        let loc = val
                            .get("InstallLocation")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .replace('/', "\\");
                        if loc.is_empty() {
                            continue;
                        }
                        let key = loc.trim_end_matches('\\').to_ascii_lowercase();
                        if !seen_paths.insert(key) {
                            continue;
                        }
                        let reported = val.get("InstallSize").and_then(|v| v.as_u64());
                        let version = val
                            .get("AppVersionString")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from);
                        let loc_path = PathBuf::from(&loc);
                        let (dir_created, _) = path_timestamps(&loc_path);
                        let (man_created, _) = path_timestamps(&entry.path());
                        candidates.push(AppCandidate {
                            id: format!("epic:{}", name.to_ascii_lowercase().replace(' ', "_")),
                            name,
                            source: "Epic Games".into(),
                            category: ItemCategory::Game,
                            path: loc_path,
                            reported_bytes: reported,
                            min_bytes: 1,
                            note: None,
                            version,
                            publisher: Some("Epic Games".into()),
                            installed_at: dir_created.or(man_created),
                        });
                    }
                }

                for (source, root_str, cat) in [
                    ("Epic Games", r"C:\Program Files\Epic Games", ItemCategory::Game),
                    ("Battlestate Games", r"C:\Battlestate Games", ItemCategory::Game),
                    ("Riot Games", r"C:\Riot Games", ItemCategory::Game),
                    ("XboxGames", r"C:\XboxGames", ItemCategory::Game),
                ] {
                    let root = PathBuf::from(root_str);
                    if let Ok(rd) = fs::read_dir(&root) {
                        for entry in rd.flatten() {
                            let p = entry.path();
                            if !p.is_dir() {
                                continue;
                            }
                            let key = p
                                .to_string_lossy()
                                .trim_end_matches('\\')
                                .to_ascii_lowercase();
                            if !seen_paths.insert(key.clone()) {
                                continue;
                            }
                            let name = entry.file_name().to_string_lossy().into_owned();
                            let reg = reg_by_loc
                                .get(&key)
                                .copied()
                                .or_else(|| reg_by_name.get(&name.to_ascii_lowercase()).copied());
                            candidates.push(AppCandidate {
                                id: format!("app:{}", name.to_ascii_lowercase().replace(' ', "_")),
                                name: reg.map(|r| r.display_name.clone()).unwrap_or(name),
                                source: source.into(),
                                category: cat,
                                path: p,
                                reported_bytes: reg.and_then(|r| r.reported_bytes),
                                min_bytes: 20 * BYTES_PER_MB,
                                note: None,
                                version: reg.and_then(|r| r.version.clone()),
                                publisher: reg.and_then(|r| r.publisher.clone()),
                                installed_at: reg.and_then(|r| r.installed_at.clone()),
                            });
                        }
                    }
                }

                for (dir_str, skip) in [
                    (
                        r"C:\Program Files",
                        vec!["Epic Games", "WindowsApps", "Common Files"],
                    ),
                    (r"C:\Program Files (x86)", vec!["Steam", "Common Files"]),
                ] {
                    let root = PathBuf::from(dir_str);
                    if let Ok(rd) = fs::read_dir(&root) {
                        for entry in rd.flatten() {
                            let p = entry.path();
                            if !p.is_dir() {
                                continue;
                            }
                            let dir_name = entry.file_name().to_string_lossy().into_owned();
                            if skip.iter().any(|s| s.eq_ignore_ascii_case(&dir_name)) {
                                continue;
                            }
                            let key = p
                                .to_string_lossy()
                                .trim_end_matches('\\')
                                .to_ascii_lowercase();
                            if !seen_paths.insert(key.clone()) {
                                continue;
                            }
                            let reg = reg_by_loc
                                .get(&key)
                                .copied()
                                .or_else(|| reg_by_name.get(&dir_name.to_ascii_lowercase()).copied());
                            candidates.push(AppCandidate {
                                id: format!(
                                    "pf:{}",
                                    dir_name.to_ascii_lowercase().replace(' ', "_")
                                ),
                                name: reg.map(|r| r.display_name.clone()).unwrap_or(dir_name),
                                source: if dir_str.contains("(x86)") {
                                    "Program Files (x86)".into()
                                } else {
                                    "Program Files".into()
                                },
                                category: ItemCategory::Program,
                                path: p,
                                reported_bytes: reg.and_then(|r| r.reported_bytes),
                                min_bytes: 50 * BYTES_PER_MB,
                                note: None,
                                version: reg.and_then(|r| r.version.clone()),
                                publisher: reg.and_then(|r| r.publisher.clone()),
                                installed_at: reg.and_then(|r| r.installed_at.clone()),
                            });
                        }
                    }
                }
            }

            if let Some(home) = is_user_profile_on_drive(disk_mount) {
                let local_progs = home.join("AppData").join("Local").join("Programs");
                if let Ok(rd) = fs::read_dir(&local_progs) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if !p.is_dir() {
                            continue;
                        }
                        let key = p
                            .to_string_lossy()
                            .trim_end_matches('\\')
                            .to_ascii_lowercase();
                        if !seen_paths.insert(key.clone()) {
                            continue;
                        }
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let reg = reg_by_loc
                            .get(&key)
                            .copied()
                            .or_else(|| reg_by_name.get(&name.to_ascii_lowercase()).copied());
                        candidates.push(AppCandidate {
                            id: format!(
                                "local_prog:{}",
                                name.to_ascii_lowercase().replace(' ', "_")
                            ),
                            name: reg.map(|r| r.display_name.clone()).unwrap_or(name),
                            source: "Local\\Programs".into(),
                            category: ItemCategory::Program,
                            path: p,
                            reported_bytes: reg.and_then(|r| r.reported_bytes),
                            min_bytes: 30 * BYTES_PER_MB,
                            note: None,
                            version: reg.and_then(|r| r.version.clone()),
                            publisher: reg.and_then(|r| r.publisher.clone()),
                            installed_at: reg.and_then(|r| r.installed_at.clone()),
                        });
                    }
                }

                let packages = home.join("AppData").join("Local").join("Packages");
                if let Ok(rd) = fs::read_dir(&packages) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        let vhdx = p.join("LocalState").join("ext4.vhdx");
                        if vhdx.exists() {
                            let pkg_name = entry.file_name().to_string_lossy().into_owned();
                            let short_name = pkg_name
                                .split('_')
                                .next()
                                .unwrap_or(&pkg_name)
                                .replace("CanonicalGroupLimited.", "");
                            candidates.push(AppCandidate {
                                id: format!("wsl:{}", short_name.to_ascii_lowercase()),
                                name: format!("{} (WSL)", short_name),
                                source: "WSL / Store".into(),
                                category: ItemCategory::Container,
                                path: p,
                                reported_bytes: None,
                                min_bytes: 1,
                                note: Some("WSL virtual disk (ext4.vhdx).".into()),
                                version: None,
                                publisher: Some("Microsoft / WSL".into()),
                                installed_at: None,
                            });
                        }
                    }
                }

                for (sub, label, cat) in [
                    ("AppData\\Local\\Roblox", "Roblox", ItemCategory::Game),
                    ("AppData\\Local\\Android", "Android SDK", ItemCategory::Program),
                    ("AppData\\Local\\Python", "Python (Local)", ItemCategory::Program),
                    ("AppData\\Local\\ROMarr", "ROMarr", ItemCategory::Program),
                    ("AppData\\Local\\WisprFlow", "WisprFlow", ItemCategory::Program),
                    ("AppData\\Local\\Discord", "Discord", ItemCategory::Program),
                    ("AppData\\Local\\PD Launcher", "PD Launcher", ItemCategory::Game),
                ] {
                    let p = home.join(sub);
                    if p.exists() {
                        let reg = reg_by_name.get(&label.to_ascii_lowercase()).copied();
                        candidates.push(AppCandidate {
                            id: format!("user_app:{}", label.to_ascii_lowercase().replace(' ', "_")),
                            name: label.into(),
                            source: "AppData\\Local".into(),
                            category: cat,
                            path: p,
                            reported_bytes: reg.and_then(|r| r.reported_bytes),
                            min_bytes: 50 * BYTES_PER_MB,
                            note: None,
                            version: reg.and_then(|r| r.version.clone()),
                            publisher: reg.and_then(|r| r.publisher.clone()),
                            installed_at: reg.and_then(|r| r.installed_at.clone()),
                        });
                    }
                }
            }

            let measured: Vec<AppEntry> = candidates
                .into_par_iter()
                .filter_map(|c| {
                    let bytes = dir_size_bytes(&c.path);
                    if bytes >= c.min_bytes {
                        let (dir_created, dir_modified) = path_timestamps(&c.path);
                        Some(AppEntry {
                            id: c.id,
                            name: c.name,
                            source: c.source,
                            category: c.category,
                            path: c.path,
                            bytes,
                            reported_bytes: c.reported_bytes,
                            is_unmanifested: false,
                            note: c.note,
                            version: c.version,
                            publisher: c.publisher,
                            installed_at: c.installed_at.or(dir_created),
                            last_modified_at: dir_modified,
                        })
                    } else {
                        None
                    }
                })
                .collect();

            apps.extend(measured);
            apps
        }

        fn discover_installed_software(&self, _disk_mount: &str) -> Vec<InstalledSoftwareEntry> {
            let mut entries: Vec<InstalledSoftwareEntry> = read_all_registry_entries()
                .into_iter()
                .map(|r| InstalledSoftwareEntry {
                    name: r.display_name,
                    source: r.source,
                    version: r.version,
                    publisher: r.publisher,
                    installed_at: r.installed_at,
                    install_location: r.install_location,
                    estimated_bytes: r.reported_bytes,
                })
                .collect();

            entries.extend(discover_steam_installed_software(&steam_libraries_for_windows()));

            let epic_manifests =
                PathBuf::from(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
            if let Ok(rd) = fs::read_dir(&epic_manifests) {
                for entry in rd.flatten() {
                    if entry.path().extension().and_then(|e| e.to_str()) != Some("item") {
                        continue;
                    }
                    let Ok(raw) = fs::read_to_string(entry.path()) else {
                        continue;
                    };
                    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
                        continue;
                    };
                    let name = val
                        .get("DisplayName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Epic Game")
                        .trim()
                        .to_string();
                    let loc = val
                        .get("InstallLocation")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .replace('/', "\\");
                    let loc_path = (!loc.is_empty()).then(|| PathBuf::from(&loc));
                    let dir_ts = loc_path.as_deref().and_then(|p| path_timestamps(p).0);
                    let man_ts = path_timestamps(&entry.path()).0;
                    entries.push(InstalledSoftwareEntry {
                        name,
                        source: "Epic Games".into(),
                        version: val
                            .get("AppVersionString")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from),
                        publisher: Some("Epic Games".into()),
                        installed_at: dir_ts.or(man_ts),
                        install_location: loc_path,
                        estimated_bytes: val.get("InstallSize").and_then(|v| v.as_u64()),
                    });
                }
            }

            let mut dedup: HashMap<(String, Option<String>), InstalledSoftwareEntry> = HashMap::new();
            for item in entries {
                let key = (
                    item.name.to_ascii_lowercase(),
                    item.version.as_ref().map(|v| v.to_ascii_lowercase()),
                );
                let replace = match dedup.get(&key) {
                    None => true,
                    Some(existing) => {
                        let new_score = item.installed_at.is_some() as u8
                            + item.install_location.is_some() as u8
                            + item.estimated_bytes.is_some() as u8;
                        let old_score = existing.installed_at.is_some() as u8
                            + existing.install_location.is_some() as u8
                            + existing.estimated_bytes.is_some() as u8;
                        new_score > old_score
                    }
                };
                if replace {
                    dedup.insert(key, item);
                }
            }

            let mut out: Vec<InstalledSoftwareEntry> = dedup.into_values().collect();
            out.sort_by(|a, b| {
                b.installed_at
                    .as_deref()
                    .unwrap_or("")
                    .cmp(a.installed_at.as_deref().unwrap_or(""))
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            });
            out
        }

        fn quick_watch_paths(&self, disk_mount: &str) -> Vec<(String, PathBuf)> {
            let mut out: Vec<(String, PathBuf)> = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            let mut push_path = |label: String, p: PathBuf| {
                if out.len() >= 250 || !p.exists() {
                    return;
                }
                let norm = p
                    .to_string_lossy()
                    .replace('/', "\\")
                    .trim_end_matches('\\')
                    .to_ascii_lowercase();
                if !norm.is_empty() && seen.insert(norm) {
                    out.push((label, p));
                }
            };

            let mount_lower = normalize_mount_query(disk_mount);
            for lib in steam_libraries_for_windows() {
                let lib_lower = lib.to_string_lossy().to_ascii_lowercase();
                if lib_lower.starts_with(&mount_lower) {
                    let common = lib.join("steamapps").join("common");
                    if let Ok(rd) = fs::read_dir(&common) {
                        for entry in rd.flatten() {
                            let p = entry.path();
                            if p.is_dir() {
                                let name = entry.file_name().to_string_lossy().into_owned();
                                push_path(name, p);
                            }
                        }
                    }
                }
            }

            if mount_lower == "c:\\" {
                for parent in [
                    r"C:\Program Files\Epic Games",
                    r"C:\Battlestate Games",
                    r"C:\Riot Games",
                    r"C:\XboxGames",
                    r"C:\Program Files",
                    r"C:\Program Files (x86)",
                ] {
                    if let Ok(rd) = fs::read_dir(parent) {
                        for entry in rd.flatten() {
                            let p = entry.path();
                            if p.is_dir() {
                                let name = entry.file_name().to_string_lossy().into_owned();
                                push_path(name, p);
                            }
                        }
                    }
                }
            }

            if let Some(home) = is_user_profile_on_drive(disk_mount) {
                let local = home.join("AppData").join("Local");
                let roaming = home.join("AppData").join("Roaming");
                for dir in [local.join("Programs"), local.join("Packages")] {
                    if let Ok(rd) = fs::read_dir(&dir) {
                        for entry in rd.flatten() {
                            let p = entry.path();
                            if p.is_dir() {
                                let name = entry.file_name().to_string_lossy().into_owned();
                                push_path(name, p);
                            }
                        }
                    }
                }
                for (label, p) in [
                    ("NVIDIA DXCache", local.join("NVIDIA").join("DXCache")),
                    ("User Temp", local.join("Temp")),
                    ("pip cache", local.join("pip").join("cache")),
                    ("npm-cache", local.join("npm-cache")),
                    ("CrashDumps", local.join("CrashDumps")),
                    ("Discord", roaming.join("Discord")),
                    ("Downloads", home.join("Downloads")),
                    ("Documents", home.join("Documents")),
                ] {
                    push_path(label.into(), p);
                }
            }

            out
        }

        fn discover_caches(&self, disk_mount: &str) -> Vec<CacheEntry> {
            let mut caches = Vec::new();
            let mount_lower = normalize_mount_query(disk_mount);
            let is_c = mount_lower == "c:\\";

            if is_c {
                let rb_bytes = query_recycle_bin_bytes();
                caches.push(CacheEntry {
                    id: "win_recycle_bin".into(),
                    name: "Recycle Bin".into(),
                    path: PathBuf::from(r"C:\$RECYCLE.BIN"),
                    bytes: rb_bytes,
                    kind: EntryKind::Trash,
                    clean_method: CleanMethod::EmptyTrash,
                    description: "Items previously moved to the Windows Recycle Bin.".into(),
                    notes: Some("Uses Windows Recycle Bin empty API.".into()),
                    write_stats: None,
                    exists: true,
                });

                let bsg_temp = PathBuf::from(r"C:\Battlestate Games\BsgLauncher\Temp");
                if bsg_temp.exists() {
                    let sz = dir_size_bytes(&bsg_temp);
                    caches.push(CacheEntry {
                        id: "win_bsg_temp".into(),
                        name: "BsgLauncher Temp".into(),
                        path: bsg_temp,
                        bytes: sz,
                        kind: EntryKind::Temp,
                        clean_method: CleanMethod::DeleteContents,
                        description: "Temporary download/patch directory for Battlestate Games Launcher.".into(),
                        notes: None,
                        write_stats: None,
                        exists: true,
                    });
                }
            }

            if let Some(home) = is_user_profile_on_drive(disk_mount) {
                let local = home.join("AppData").join("Local");
                let roaming = home.join("AppData").join("Roaming");

                let dxcache = local.join("NVIDIA").join("DXCache");
                if dxcache.exists() {
                    let sz = dir_size_bytes(&dxcache);
                    let stats = dir_write_stats(&dxcache);
                    caches.push(CacheEntry {
                        id: "win_nvidia_dxcache".into(),
                        name: "NVIDIA DXCache".into(),
                        path: dxcache,
                        bytes: sz,
                        kind: EntryKind::Cache,
                        clean_method: CleanMethod::DeleteContents,
                        description: "Compiled DirectX shader cache managed by the NVIDIA driver.".into(),
                        notes: Some("Shaders recompile on demand when games run.".into()),
                        write_stats: Some(stats),
                        exists: true,
                    });
                }

                let specs: Vec<(&str, &str, PathBuf, EntryKind, CleanMethod, &str, Option<&str>)> = vec![
                    (
                        "win_ckan_downloads",
                        "CKAN downloads",
                        local.join("CKAN").join("downloads"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Downloaded mod archives stored in CKAN's download cache.",
                        None,
                    ),
                    (
                        "win_pip_cache",
                        "pip cache",
                        local.join("pip").join("cache"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Local wheel/source package cache created by Python pip.",
                        None,
                    ),
                    (
                        "win_user_temp",
                        "User Temp",
                        local.join("Temp"),
                        EntryKind::Temp,
                        CleanMethod::DeleteContents,
                        "Per-user temporary files directory.",
                        Some("Files locked by running processes are skipped."),
                    ),
                    (
                        "win_crash_dumps",
                        "CrashDumps",
                        local.join("CrashDumps"),
                        EntryKind::Temp,
                        CleanMethod::DeleteContents,
                        "Application crash dump files written by Windows.",
                        None,
                    ),
                    (
                        "win_unity_cache",
                        "Unity cache",
                        local.join("Unity").join("cache"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Local package cache used by the Unity Editor.",
                        None,
                    ),
                    (
                        "win_npm_cache",
                        "npm-cache",
                        local.join("npm-cache"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Local Node/npm download cache.",
                        None,
                    ),
                    (
                        "win_pnpm_store",
                        "pnpm store",
                        local.join("pnpm").join("store"),
                        EntryKind::Cache,
                        CleanMethod::Command {
                            program: "pnpm".into(),
                            args: vec!["store".into(), "prune".into()],
                        },
                        "Global content-addressable pnpm package store.",
                        Some("Executes 'pnpm store prune'."),
                    ),
                    (
                        "win_huggingface_hub",
                        "Hugging Face hub",
                        home.join(".cache").join("huggingface").join("hub"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Locally cached Hugging Face model files.",
                        None,
                    ),
                    (
                        "win_gradle_caches",
                        "Gradle caches",
                        home.join(".gradle").join("caches"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Downloaded dependency and build artifact caches for Gradle.",
                        None,
                    ),
                ];

                for (id, name, path, kind, method, desc, notes) in specs {
                    if path.exists() {
                        let sz = dir_size_bytes(&path);
                        caches.push(CacheEntry {
                            id: id.into(),
                            name: name.into(),
                            path,
                            bytes: sz,
                            kind,
                            clean_method: method,
                            description: desc.into(),
                            notes: notes.map(String::from),
                            write_stats: None,
                            exists: true,
                        });
                    }
                }

                let packages = local.join("Packages");
                if let Ok(rd) = fs::read_dir(&packages) {
                    for entry in rd.flatten() {
                        let vhdx = entry.path().join("LocalState").join("ext4.vhdx");
                        if vhdx.exists() {
                            let sz = dir_size_bytes(&vhdx);
                            if sz >= 512 * BYTES_PER_MB {
                                let pkg_name = entry.file_name().to_string_lossy().into_owned();
                                let short = pkg_name
                                    .split('_')
                                    .next()
                                    .unwrap_or(&pkg_name)
                                    .replace("CanonicalGroupLimited.", "");
                                caches.push(CacheEntry {
                                    id: format!("win_wsl_vhdx_{}", short.to_ascii_lowercase()),
                                    name: format!("WSL {} (ext4.vhdx)", short),
                                    path: vhdx.clone(),
                                    bytes: sz,
                                    kind: EntryKind::VirtualDisk,
                                    clean_method: CleanMethod::ManualOnly {
                                        instructions: format!(
                                            "Manual compaction only: run 'wsl --shutdown' then compact '{}'.",
                                            vhdx.display()
                                        ),
                                    },
                                    description: "WSL virtual disk image (ext4.vhdx).".into(),
                                    notes: Some("Contains the Linux filesystem. Deletion disabled.".into()),
                                    write_stats: None,
                                    exists: true,
                                });
                            }
                        }
                    }
                }

                for (id, name, path, desc) in [
                    (
                        "win_prot_vscode_ext",
                        "VS Code Extensions (.vscode)",
                        home.join(".vscode"),
                        "Installed Visual Studio Code extensions.",
                    ),
                    (
                        "win_prot_vscode_data",
                        "VS Code Data (Roaming\\Code)",
                        roaming.join("Code"),
                        "Visual Studio Code settings and workspace state.",
                    ),
                ] {
                    if path.exists() {
                        let sz = dir_size_bytes(&path);
                        caches.push(CacheEntry {
                            id: id.into(),
                            name: name.into(),
                            path,
                            bytes: sz,
                            kind: EntryKind::Protected,
                            clean_method: CleanMethod::ManualOnly {
                                instructions: "Protected path. Manage extensions inside VS Code.".into(),
                            },
                            description: desc.into(),
                            notes: Some("Protected by DiskGuard.".into()),
                            write_stats: None,
                            exists: true,
                        });
                    }
                }
            }

            if is_c {
                for (id, name, path_str, desc) in [
                    (
                        "win_prot_nvidia_ngx",
                        "NVIDIA NGX",
                        r"C:\ProgramData\NVIDIA\NGX",
                        "NVIDIA driver DLSS/NGX components.",
                    ),
                    (
                        "win_prot_nvidia_app",
                        "NVIDIA App (ProgramData)",
                        r"C:\ProgramData\NVIDIA Corporation\NVIDIA app",
                        "NVIDIA App program data directory.",
                    ),
                ] {
                    let p = PathBuf::from(path_str);
                    if p.exists() {
                        let sz = dir_size_bytes(&p);
                        caches.push(CacheEntry {
                            id: id.into(),
                            name: name.into(),
                            path: p,
                            bytes: sz,
                            kind: EntryKind::Protected,
                            clean_method: CleanMethod::ManualOnly {
                                instructions: "Protected system driver directory.".into(),
                            },
                            description: desc.into(),
                            notes: Some("Protected by DiskGuard.".into()),
                            write_stats: None,
                            exists: true,
                        });
                    }
                }
            }

            let libs = steam_libraries_for_windows();
            for app in discover_steam_unmanifested_in_libraries(&libs, disk_mount) {
                caches.push(CacheEntry {
                    id: format!("win_{}", app.id),
                    name: app.name,
                    path: app.path,
                    bytes: app.bytes,
                    kind: EntryKind::Residual,
                    clean_method: CleanMethod::DeletePath,
                    description: "Directory in steamapps/common without an active .acf manifest.".into(),
                    notes: Some("Inspect folder contents before deciding whether to remove.".into()),
                    write_stats: None,
                    exists: true,
                });
            }

            caches
        }

        fn protected_prefixes(&self) -> Vec<PathBuf> {
            let mut list = vec![
                PathBuf::from(r"C:\Windows"),
                PathBuf::from(r"C:\Program Files"),
                PathBuf::from(r"C:\Program Files (x86)"),
                PathBuf::from(r"C:\ProgramData\NVIDIA\NGX"),
                PathBuf::from(r"C:\ProgramData\NVIDIA Corporation\NVIDIA app"),
                PathBuf::from(r"C:\pagefile.sys"),
                PathBuf::from(r"C:\hiberfil.sys"),
                PathBuf::from(r"C:\swapfile.sys"),
                PathBuf::from(r"C:\System Volume Information"),
                PathBuf::from(r"C:\Recovery"),
                PathBuf::from(r"C:\Boot"),
            ];
            if let Some(home) = dirs::home_dir() {
                list.push(home.join(".vscode"));
                list.push(home.join("AppData").join("Roaming").join("Code"));
                list.push(home.join("Documents"));
                list.push(home.join("Desktop"));
            }
            list
        }

        fn open_in_file_manager(&self, path: &Path) -> Result<()> {
            let target = if path.exists() {
                path.to_path_buf()
            } else {
                path.parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from(r"C:\"))
            };
            Command::new("explorer.exe")
                .arg(target)
                .spawn()
                .context("Failed to launch explorer.exe")?;
            Ok(())
        }

        fn empty_trash(&self) -> Result<u64> {
            let before = query_recycle_bin_bytes();
            let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
            let hr = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags) };
            if hr != 0 && before > 0 {
                return Err(anyhow!(
                    "SHEmptyRecycleBinW returned HRESULT 0x{:08X}",
                    hr as u32
                ));
            }
            Ok(before)
        }

        fn send_to_trash(&self, path: &Path) -> Result<()> {
            let wide = to_wide_double_null(path);
            let mut op = SHFILEOPSTRUCTW {
                hwnd: std::ptr::null_mut(),
                wFunc: FO_DELETE,
                pFrom: wide.as_ptr(),
                pTo: std::ptr::null(),
                fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16,
                fAnyOperationsAborted: 0,
                hNameMappings: std::ptr::null_mut(),
                lpszProgressTitle: std::ptr::null(),
            };
            let res = unsafe { SHFileOperationW(&mut op) };
            if res != 0 {
                return Err(anyhow!(
                    "SHFileOperationW failed with code {} for {}",
                    res,
                    path.display()
                ));
            }
            Ok(())
        }

        fn install_scheduler(&self, interval_hours: u32) -> Result<String> {
            let exe = std::env::current_exe().context("Failed to resolve executable path")?;
            let tr = format!("\"{}\" guard --json", exe.display());
            let mo = interval_hours.max(1).to_string();
            let out = Command::new("schtasks")
                .args([
                    "/Create",
                    "/SC",
                    "HOURLY",
                    "/MO",
                    &mo,
                    "/TN",
                    "DiskGuardMarginCheck",
                    "/TR",
                    &tr,
                    "/F",
                ])
                .output()
                .context("Failed to run schtasks")?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(anyhow!("schtasks failed: {}", err.trim()));
            }
            Ok(format!(
                "Scheduled task 'DiskGuardMarginCheck' created (every {}h: {})",
                interval_hours.max(1),
                tr
            ))
        }

        fn uninstall_scheduler(&self) -> Result<String> {
            let out = Command::new("schtasks")
                .args(["/Delete", "/TN", "DiskGuardMarginCheck", "/F"])
                .output()
                .context("Failed to run schtasks")?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(anyhow!("schtasks /Delete failed: {}", err.trim()));
            }
            Ok("Scheduled task 'DiskGuardMarginCheck' removed.".into())
        }
    }
}

#[cfg(windows)]
pub use inner::WindowsPlatform;
