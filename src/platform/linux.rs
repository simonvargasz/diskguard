#[cfg(unix)]
mod inner {
    use crate::models::{
        AppEntry, CacheEntry, CleanMethod, DiskStatus, EntryKind, InstalledSoftwareEntry,
        ItemCategory, MarginTarget, BYTES_PER_MB,
    };
    use crate::platform::{
        discover_steam_apps_in_libraries, discover_steam_installed_software,
        discover_steam_unmanifested_in_libraries, evaluate_disk_fields, format_system_time_iso,
        parse_steam_library_folders, path_timestamps, PlatformAdapter,
    };
    use crate::scanner::{dir_size_bytes, dir_write_stats, ScanBucket};
    use anyhow::{anyhow, Context, Result};
    use rayon::prelude::*;
    use std::collections::{HashMap, HashSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use sysinfo::Disks;

    pub struct LinuxPlatform;

    fn read_linux_disk_model() -> Option<String> {
        let block_dir = Path::new("/sys/block");
        let entries = fs::read_dir(block_dir).ok()?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("zram") {
                continue;
            }
            let model_path = entry.path().join("device").join("model");
            if let Ok(m) = fs::read_to_string(&model_path) {
                let trimmed = m.trim().to_string();
                if !trimmed.is_empty() {
                    return Some(trimmed);
                }
            }
        }
        None
    }

    fn steam_libraries_for_linux(home: &Path) -> Vec<PathBuf> {
        let mut libs = Vec::new();
        for candidate in [
            home.join(".local/share/Steam"),
            home.join(".steam/steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ] {
            if candidate.exists() {
                let vdf = candidate.join("steamapps/libraryfolders.vdf");
                for p in parse_steam_library_folders(&vdf) {
                    if !libs.contains(&p) {
                        libs.push(p);
                    }
                }
                if !libs.contains(&candidate) {
                    libs.push(candidate);
                }
            }
        }
        libs
    }

    impl PlatformAdapter for LinuxPlatform {
        fn list_disks(&self, margin_target: MarginTarget) -> Vec<DiskStatus> {
            let disks = Disks::new_with_refreshed_list();
            let ssd = read_linux_disk_model();
            let mut seen_mounts: HashSet<String> = HashSet::new();
            let mut out = Vec::new();

            for d in disks.list() {
                let fs_name = d.file_system().to_string_lossy().into_owned();
                let fs_lower = fs_name.to_ascii_lowercase();
                if matches!(
                    fs_lower.as_str(),
                    "tmpfs" | "devtmpfs" | "squashfs" | "overlay" | "proc" | "sysfs" | "9p"
                ) {
                    continue;
                }
                let mount = d.mount_point().to_string_lossy().into_owned();
                if mount.starts_with("/snap/") || mount.starts_with("/mnt/wsl") {
                    continue;
                }
                if !seen_mounts.insert(mount.clone()) {
                    continue;
                }
                let total = d.total_space();
                let free = d.available_space();
                if total == 0 {
                    continue;
                }
                out.push(evaluate_disk_fields(
                    mount,
                    d.name().to_string_lossy().into_owned(),
                    if !d.is_removable() { ssd.clone() } else { None },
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
            let mut buckets = Vec::new();
            let home = dirs::home_dir();

            if let Some(ref h) = home {
                for lib in steam_libraries_for_linux(h) {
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
                        path: lib,
                        skip_children: vec!["steamapps".into()],
                        default_category: ItemCategory::Program,
                    });
                }

                buckets.push(ScanBucket {
                    label: "Flatpak (~/.var/app)".into(),
                    path: h.join(".var/app"),
                    skip_children: vec![],
                    default_category: ItemCategory::Program,
                });
                buckets.push(ScanBucket {
                    label: "XDG Trash".into(),
                    path: h.join(".local/share/Trash"),
                    skip_children: vec![],
                    default_category: ItemCategory::Trash,
                });
                buckets.push(ScanBucket {
                    label: "~/.local/share".into(),
                    path: h.join(".local/share"),
                    skip_children: vec!["Steam".into(), "Trash".into()],
                    default_category: ItemCategory::AppData,
                });
                buckets.push(ScanBucket {
                    label: "~/.cache".into(),
                    path: h.join(".cache"),
                    skip_children: vec![],
                    default_category: ItemCategory::Cache,
                });
                buckets.push(ScanBucket {
                    label: "Home (~)".into(),
                    path: h.clone(),
                    skip_children: vec![".cache".into(), ".local".into(), ".var".into()],
                    default_category: ItemCategory::Personal,
                });
            }

            for (label, path_str, cat) in [
                ("Programs /opt", "/opt", ItemCategory::Program),
                ("Flatpak system", "/var/lib/flatpak", ItemCategory::Program),
                ("Snap packages", "/var/lib/snapd/snaps", ItemCategory::Program),
                ("Docker /var/lib/docker", "/var/lib/docker", ItemCategory::Container),
                ("System cache /var/cache", "/var/cache", ItemCategory::Cache),
            ] {
                let p = PathBuf::from(path_str);
                if p.exists() {
                    buckets.push(ScanBucket {
                        label: label.into(),
                        path: p,
                        skip_children: vec![],
                        default_category: cat,
                    });
                }
            }

            if disk_mount == "/" {
                buckets.push(ScanBucket {
                    label: "Root /".into(),
                    path: PathBuf::from("/"),
                    skip_children: vec![
                        "proc".into(),
                        "sys".into(),
                        "dev".into(),
                        "run".into(),
                        "mnt".into(),
                        "media".into(),
                        "opt".into(),
                        "home".into(),
                        "var".into(),
                    ],
                    default_category: ItemCategory::System,
                });
            } else {
                buckets.push(ScanBucket {
                    label: format!("Root {}", disk_mount),
                    path: PathBuf::from(disk_mount),
                    skip_children: vec![],
                    default_category: ItemCategory::Other,
                });
            }

            buckets
        }

        fn classify_scan_item(
            &self,
            bucket: &ScanBucket,
            name: &str,
            path: &Path,
            _is_file: bool,
        ) -> (ItemCategory, EntryKind) {
            let p_str = path.to_string_lossy();
            if p_str.contains("/Trash") {
                return (ItemCategory::Trash, EntryKind::Trash);
            }
            if matches!(
                name,
                "pip" | "thumbnails" | "mesa_shader_cache" | "nvidia" | "yarn" | "pnpm"
                    | "huggingface" | ".gradle" | ".cargo"
            ) {
                return (ItemCategory::Cache, EntryKind::Cache);
            }
            if matches!(
                name,
                "usr" | "etc" | "bin" | "sbin" | "lib" | "lib64" | "boot" | ".ssh" | ".gnupg"
            ) {
                return (ItemCategory::System, EntryKind::Protected);
            }
            if matches!(
                name,
                "Downloads" | "Descargas" | "Documents" | "Documentos" | "Desktop" | "Videos"
            ) {
                return (ItemCategory::Personal, EntryKind::Protected);
            }
            (bucket.default_category, EntryKind::Cache)
        }

        fn discover_apps(&self, disk_mount: &str) -> Vec<AppEntry> {
            let mut apps = Vec::new();
            let mut seen = HashSet::new();
            let mut candidates: Vec<(String, String, String, ItemCategory, PathBuf, u64, Option<String>)> =
                Vec::new();

            if let Some(home) = dirs::home_dir() {
                let libs = steam_libraries_for_linux(&home);
                for app in discover_steam_apps_in_libraries(&libs, disk_mount) {
                    seen.insert(app.path.clone());
                    apps.push(app);
                }

                let flatpak_user = home.join(".var/app");
                if let Ok(rd) = fs::read_dir(&flatpak_user) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if p.is_dir() && seen.insert(p.clone()) {
                            let name = entry.file_name().to_string_lossy().into_owned();
                            candidates.push((
                                format!("flatpak_user:{}", name),
                                name,
                                "Flatpak (User)".into(),
                                ItemCategory::Program,
                                p,
                                20 * BYTES_PER_MB,
                                None,
                            ));
                        }
                    }
                }

                let app_dir = home.join("Applications");
                if let Ok(rd) = fs::read_dir(&app_dir) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        let name = entry.file_name().to_string_lossy().into_owned();
                        candidates.push((
                            format!("appimage:{}", name),
                            name,
                            "~/Applications".into(),
                            ItemCategory::Program,
                            p,
                            10 * BYTES_PER_MB,
                            None,
                        ));
                    }
                }
            }

            if let Ok(rd) = fs::read_dir("/opt") {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_dir() && seen.insert(p.clone()) {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        candidates.push((
                            format!("opt:{}", name),
                            name,
                            "/opt".into(),
                            ItemCategory::Program,
                            p,
                            20 * BYTES_PER_MB,
                            None,
                        ));
                    }
                }
            }

            let docker = PathBuf::from("/var/lib/docker");
            if docker.exists() {
                candidates.push((
                    "docker:var_lib".into(),
                    "Docker".into(),
                    "Docker".into(),
                    ItemCategory::Container,
                    docker,
                    100 * BYTES_PER_MB,
                    Some("Docker images and volumes directory.".into()),
                ));
            }

            let measured: Vec<AppEntry> = candidates
                .into_par_iter()
                .filter_map(|(id, name, source, cat, path, min_bytes, note)| {
                    let bytes = dir_size_bytes(&path);
                    if bytes >= min_bytes {
                        let (created, modified) = path_timestamps(&path);
                        Some(AppEntry {
                            id,
                            name,
                            source,
                            category: cat,
                            path,
                            bytes,
                            reported_bytes: None,
                            is_unmanifested: false,
                            note,
                            version: None,
                            publisher: None,
                            installed_at: created.or_else(|| modified.clone()),
                            last_modified_at: modified,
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
            let mut entries: Vec<InstalledSoftwareEntry> = Vec::new();
            let mut saw_dpkg_log = false;

            for log_path in ["/var/log/dpkg.log", "/var/log/dpkg.log.1"] {
                let Ok(raw) = fs::read_to_string(log_path) else {
                    continue;
                };
                for line in raw.lines() {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() < 6 {
                        continue;
                    }
                    let action = parts[2];
                    if action != "install" && action != "upgrade" {
                        continue;
                    }
                    let date = parts[0];
                    let time = parts[1];
                    if date.len() != 10 || time.len() != 8 {
                        continue;
                    }
                    let pkg = parts[3].split(':').next().unwrap_or(parts[3]).to_string();
                    let ver = parts[5];
                    let version = (!ver.is_empty() && ver != "<none>").then(|| ver.to_string());
                    saw_dpkg_log = true;
                    entries.push(InstalledSoftwareEntry {
                        name: pkg,
                        source: "dpkg".into(),
                        version,
                        publisher: None,
                        installed_at: Some(format!("{}T{}", date, time)),
                        install_location: None,
                        estimated_bytes: None,
                    });
                }
            }

            if let Ok(raw) = fs::read_to_string("/var/log/pacman.log") {
                for line in raw.lines() {
                    if !line.starts_with('[') {
                        continue;
                    }
                    let Some(end_br) = line.find(']') else {
                        continue;
                    };
                    let ts_raw = &line[1..end_br];
                    let rest = line[end_br + 1..].trim();
                    let after_alpm = rest.strip_prefix("[ALPM]").map(str::trim).unwrap_or("");
                    let payload = if let Some(s) = after_alpm.strip_prefix("installed ") {
                        Some(s)
                    } else {
                        after_alpm.strip_prefix("upgraded ")
                    };
                    let Some(pkg_part) = payload else {
                        continue;
                    };
                    let mut it = pkg_part.split_whitespace();
                    let Some(pkg) = it.next() else {
                        continue;
                    };
                    let ver = it
                        .next()
                        .map(|v| v.trim_matches(|c| c == '(' || c == ')').to_string());
                    let ts = ts_raw.get(0..19).map(String::from);
                    entries.push(InstalledSoftwareEntry {
                        name: pkg.to_string(),
                        source: "pacman".into(),
                        version: ver,
                        publisher: None,
                        installed_at: ts,
                        install_location: None,
                        estimated_bytes: None,
                    });
                }
            }

            if !saw_dpkg_log {
                if let Ok(rd) = fs::read_dir("/var/lib/dpkg/info") {
                    let mut list_files: Vec<(std::time::SystemTime, String)> = Vec::new();
                    for entry in rd.flatten() {
                        let fname = entry.file_name().to_string_lossy().into_owned();
                        if !fname.ends_with(".list") {
                            continue;
                        }
                        if let Ok(m) = entry.metadata() {
                            if let Ok(mt) = m.modified() {
                                let pkg = fname
                                    .trim_end_matches(".list")
                                    .split(':')
                                    .next()
                                    .unwrap_or(&fname)
                                    .to_string();
                                list_files.push((mt, pkg));
                            }
                        }
                    }
                    list_files.sort_by(|a, b| b.0.cmp(&a.0));
                    for (mt, pkg) in list_files.into_iter().take(400) {
                        entries.push(InstalledSoftwareEntry {
                            name: pkg,
                            source: "dpkg".into(),
                            version: None,
                            publisher: None,
                            installed_at: Some(format_system_time_iso(mt)),
                            install_location: None,
                            estimated_bytes: None,
                        });
                    }
                }
            }

            if let Some(home) = dirs::home_dir() {
                entries.extend(discover_steam_installed_software(&steam_libraries_for_linux(&home)));
                let flatpak_user = home.join(".var/app");
                if let Ok(rd) = fs::read_dir(&flatpak_user) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if p.is_dir() {
                            let name = entry.file_name().to_string_lossy().into_owned();
                            let (c, m) = path_timestamps(&p);
                            entries.push(InstalledSoftwareEntry {
                                name,
                                source: "Flatpak (User)".into(),
                                version: None,
                                publisher: None,
                                installed_at: c.or(m),
                                install_location: Some(p),
                                estimated_bytes: None,
                            });
                        }
                    }
                }
            }

            if let Ok(rd) = fs::read_dir("/opt") {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let (c, m) = path_timestamps(&p);
                        entries.push(InstalledSoftwareEntry {
                            name,
                            source: "/opt".into(),
                            version: None,
                            publisher: None,
                            installed_at: c.or(m),
                            install_location: Some(p),
                            estimated_bytes: None,
                        });
                    }
                }
            }

            let mut dedup: HashMap<(String, String), InstalledSoftwareEntry> = HashMap::new();
            for item in entries {
                let key = (item.name.to_ascii_lowercase(), item.source.clone());
                let replace = match dedup.get(&key) {
                    None => true,
                    Some(existing) => {
                        item.installed_at.as_deref().unwrap_or("")
                            >= existing.installed_at.as_deref().unwrap_or("")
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

        fn quick_watch_paths(&self, _disk_mount: &str) -> Vec<(String, PathBuf)> {
            let mut out: Vec<(String, PathBuf)> = Vec::new();
            let mut seen: HashSet<PathBuf> = HashSet::new();
            let mut push_path = |label: String, p: PathBuf| {
                if out.len() >= 250 || !p.exists() {
                    return;
                }
                if seen.insert(p.clone()) {
                    out.push((label, p));
                }
            };

            if let Some(home) = dirs::home_dir() {
                for lib in steam_libraries_for_linux(&home) {
                    let common = lib.join("steamapps/common");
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
                for dir in [home.join(".var/app"), home.join("Applications"), home.join(".cache")] {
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
                push_path("Downloads".into(), home.join("Downloads"));
                push_path("Documents".into(), home.join("Documents"));
            }

            if let Ok(rd) = fs::read_dir("/opt") {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        push_path(name, p);
                    }
                }
            }
            push_path("/tmp".into(), PathBuf::from("/tmp"));
            push_path("/var/cache".into(), PathBuf::from("/var/cache"));

            out
        }

        fn discover_caches(&self, disk_mount: &str) -> Vec<CacheEntry> {
            let mut caches = Vec::new();
            if let Some(home) = dirs::home_dir() {
                let cache_dir = home.join(".cache");
                let trash_dir = home.join(".local/share/Trash");

                if trash_dir.exists() {
                    let sz = dir_size_bytes(&trash_dir);
                    caches.push(CacheEntry {
                        id: "lin_xdg_trash".into(),
                        name: "XDG Trash".into(),
                        path: trash_dir,
                        bytes: sz,
                        kind: EntryKind::Trash,
                        clean_method: CleanMethod::EmptyTrash,
                        description: "Files in the user XDG Trash directory.".into(),
                        notes: None,
                        write_stats: None,
                        exists: true,
                    });
                }

                for (id, name, path, kind, method, desc, notes) in [
                    (
                        "lin_pip_cache",
                        "pip cache",
                        cache_dir.join("pip"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Local wheel/source package cache created by Python pip.",
                        None,
                    ),
                    (
                        "lin_npm_cache",
                        "npm cache",
                        home.join(".npm/_cacache"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Local Node/npm download cache.",
                        None,
                    ),
                    (
                        "lin_pnpm_store",
                        "pnpm store",
                        home.join(".local/share/pnpm/store"),
                        EntryKind::Cache,
                        CleanMethod::Command {
                            program: "pnpm".into(),
                            args: vec!["store".into(), "prune".into()],
                        },
                        "Global content-addressable pnpm package store.",
                        Some("Executes 'pnpm store prune'."),
                    ),
                    (
                        "lin_mesa_shaders",
                        "Mesa Shader Cache",
                        cache_dir.join("mesa_shader_cache"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Compiled Mesa shader cache.",
                        None,
                    ),
                    (
                        "lin_nvidia_shaders",
                        "NVIDIA Shader Cache",
                        cache_dir.join("nvidia"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Compiled NVIDIA shader cache.",
                        None,
                    ),
                    (
                        "lin_thumbnails",
                        "Thumbnails",
                        cache_dir.join("thumbnails"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Desktop thumbnail image cache.",
                        None,
                    ),
                    (
                        "lin_huggingface_hub",
                        "Hugging Face hub",
                        cache_dir.join("huggingface/hub"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Locally cached Hugging Face model files.",
                        None,
                    ),
                    (
                        "lin_gradle_caches",
                        "Gradle caches",
                        home.join(".gradle/caches"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Downloaded dependency and build artifact caches for Gradle.",
                        None,
                    ),
                    (
                        "lin_cargo_registry",
                        "Cargo registry cache",
                        home.join(".cargo/registry/cache"),
                        EntryKind::Cache,
                        CleanMethod::DeleteContents,
                        "Downloaded Rust crate archives cached by Cargo.",
                        None,
                    ),
                ] {
                    if path.exists() {
                        let sz = dir_size_bytes(&path);
                        let stats = if id.contains("shaders") {
                            Some(dir_write_stats(&path))
                        } else {
                            None
                        };
                        caches.push(CacheEntry {
                            id: id.into(),
                            name: name.into(),
                            path,
                            bytes: sz,
                            kind,
                            clean_method: method,
                            description: desc.into(),
                            notes: notes.map(String::from),
                            write_stats: stats,
                            exists: true,
                        });
                    }
                }

                let libs = steam_libraries_for_linux(&home);
                for app in discover_steam_unmanifested_in_libraries(&libs, disk_mount) {
                    caches.push(CacheEntry {
                        id: format!("lin_{}", app.id),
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
            }

            let apt_archives = PathBuf::from("/var/cache/apt/archives");
            if apt_archives.exists() {
                let sz = dir_size_bytes(&apt_archives);
                if sz >= 10 * BYTES_PER_MB {
                    caches.push(CacheEntry {
                        id: "lin_apt_archives".into(),
                        name: "APT archives".into(),
                        path: apt_archives,
                        bytes: sz,
                        kind: EntryKind::Cache,
                        clean_method: CleanMethod::ManualOnly {
                            instructions: "Requires root privileges (e.g. 'sudo apt-get clean').".into(),
                        },
                        description: "Cached .deb package files downloaded by apt.".into(),
                        notes: Some("Managed by apt; requires root privileges.".into()),
                        write_stats: None,
                        exists: true,
                    });
                }
            }

            caches
        }

        fn protected_prefixes(&self) -> Vec<PathBuf> {
            let mut list = vec![
                PathBuf::from("/usr"),
                PathBuf::from("/etc"),
                PathBuf::from("/bin"),
                PathBuf::from("/sbin"),
                PathBuf::from("/lib"),
                PathBuf::from("/lib64"),
                PathBuf::from("/boot"),
                PathBuf::from("/proc"),
                PathBuf::from("/sys"),
                PathBuf::from("/dev"),
            ];
            if let Some(home) = dirs::home_dir() {
                list.push(home.join(".ssh"));
                list.push(home.join(".gnupg"));
                list.push(home.join(".config"));
            }
            list
        }

        fn open_in_file_manager(&self, path: &Path) -> Result<()> {
            let target = if path.exists() {
                path.to_path_buf()
            } else {
                path.parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("/"))
            };
            Command::new("xdg-open")
                .arg(target)
                .spawn()
                .context("Failed to execute xdg-open")?;
            Ok(())
        }

        fn empty_trash(&self) -> Result<u64> {
            let home = dirs::home_dir().ok_or_else(|| anyhow!("HOME not found"))?;
            let trash = home.join(".local/share/Trash");
            let before = dir_size_bytes(&trash);
            for sub in ["files", "info"] {
                let dir = trash.join(sub);
                if let Ok(rd) = fs::read_dir(&dir) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if p.is_dir() {
                            let _ = fs::remove_dir_all(&p);
                        } else {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
            Ok(before)
        }

        fn send_to_trash(&self, path: &Path) -> Result<()> {
            trash::delete(path)
                .with_context(|| format!("Failed to move {} to XDG Trash", path.display()))
        }

        fn install_scheduler(&self, interval_hours: u32) -> Result<String> {
            let exe = std::env::current_exe().context("Failed to resolve executable path")?;
            let config_dir = dirs::config_dir()
                .ok_or_else(|| anyhow!("Could not determine ~/.config"))?
                .join("systemd/user");
            fs::create_dir_all(&config_dir)?;

            let service = format!(
                "[Unit]\nDescription=DiskGuard SSD Margin Check\n\n[Service]\nType=oneshot\nExecStart=\"{}\" guard --json\n",
                exe.display()
            );
            let timer = format!(
                "[Unit]\nDescription=Run DiskGuard margin check every {} hours\n\n[Timer]\nOnBootSec=10m\nOnUnitActiveSec={}h\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n",
                interval_hours.max(1),
                interval_hours.max(1)
            );
            let svc_path = config_dir.join("diskguard-guard.service");
            let tmr_path = config_dir.join("diskguard-guard.timer");
            fs::write(&svc_path, service)?;
            fs::write(&tmr_path, timer)?;

            let reload = Command::new("systemctl")
                .args(["--user", "daemon-reload"])
                .status();
            let enable = Command::new("systemctl")
                .args(["--user", "enable", "--now", "diskguard-guard.timer"])
                .output();
            match (reload, enable) {
                (Ok(_), Ok(out)) if out.status.success() => Ok(format!(
                    "systemd --user timer installed and enabled every {}h ({})",
                    interval_hours.max(1),
                    tmr_path.display()
                )),
                _ => Ok(format!(
                    "systemd unit files created at {}. If systemd --user is unavailable (e.g. WSL), add to crontab: 0 */{} * * * \"{}\" guard --json",
                    config_dir.display(),
                    interval_hours.max(1),
                    exe.display()
                )),
            }
        }

        fn uninstall_scheduler(&self) -> Result<String> {
            let _ = Command::new("systemctl")
                .args(["--user", "disable", "--now", "diskguard-guard.timer"])
                .output();
            if let Some(cfg) = dirs::config_dir() {
                let sd = cfg.join("systemd/user");
                let _ = fs::remove_file(sd.join("diskguard-guard.service"));
                let _ = fs::remove_file(sd.join("diskguard-guard.timer"));
            }
            let _ = Command::new("systemctl")
                .args(["--user", "daemon-reload"])
                .output();
            Ok("diskguard-guard timer removed.".into())
        }
    }
}

#[cfg(unix)]
pub use inner::LinuxPlatform;
