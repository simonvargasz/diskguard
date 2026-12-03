use crate::models::{
    BusType, EntryKind, FolderRelation, ItemCategory, MarginHealth, MediaKind, PartitionStyle,
    SmartStatus,
};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Es,
}

impl Language {
    pub fn toggle(self) -> Self {
        match self {
            Language::En => Language::Es,
            Language::Es => Language::En,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Es => "es",
        }
    }
}

pub fn parse_lang(input: &str) -> Result<Language> {
    match input.trim().to_ascii_lowercase().as_str() {
        "en" | "english" | "ingles" | "inglés" => Ok(Language::En),
        "es" | "spanish" | "espanol" | "español" => Ok(Language::Es),
        other => bail!("Invalid language '{}'. Use 'en' or 'es'.", other),
    }
}

pub struct Strs {
    // Header buttons (standardized)
    pub btn_scan: &'static str,
    pub btn_margin: &'static str,
    pub btn_theme_prefix: &'static str,
    pub btn_lang: &'static str,
    pub btn_help: &'static str,
    pub btn_quit: &'static str,
    pub btn_detail: &'static str,

    // Tabs (standardized)
    pub tab_overview: &'static str,
    pub tab_apps: &'static str,
    pub tab_caches: &'static str,
    pub tab_explorer: &'static str,
    pub tab_activity: &'static str,
    pub tab_diagnostics: &'static str,
    pub tab_history: &'static str,
    pub tab_overview_short: &'static str,
    pub tab_apps_short: &'static str,
    pub tab_caches_short: &'static str,
    pub tab_explorer_short: &'static str,
    pub tab_activity_short: &'static str,
    pub tab_diagnostics_short: &'static str,
    pub tab_history_short: &'static str,
    pub programs_word: &'static str,
    pub caches_word: &'static str,

    // Banner / Margin
    pub detecting_disks: &'static str,
    pub used_lbl: &'static str,
    pub free_lbl: &'static str,
    pub target_lbl: &'static str,
    pub within_margin: &'static str,
    pub below_margin: &'static str,
    pub btn_view_caches: &'static str,
    pub scanned_in: &'static str,
    pub scanning: &'static str,
    pub deleting: &'static str,
    pub scanning_bg: &'static str,
    pub no_data_hint: &'static str,

    // Toolbar buttons (standardized)
    pub sort_size: &'static str,
    pub sort_name: &'static str,
    pub btn_uncheck: &'static str,
    pub filter_kind_prefix: &'static str,
    pub search_idle: &'static str,

    // Kind filter labels
    pub filter_all: &'static str,
    pub kind_cache: &'static str,
    pub kind_temp: &'static str,
    pub kind_trash: &'static str,
    pub kind_residual: &'static str,
    pub kind_vhdx: &'static str,
    pub kind_protected: &'static str,

    // Table headers
    pub hdr_overview: &'static str,
    pub hdr_apps: &'static str,
    pub hdr_caches: &'static str,
    pub hdr_explorer: &'static str,
    pub items_word: &'static str,
    pub sum_word: &'static str,

    // Detail inspector
    pub pane_detail_title: &'static str,
    pub detail_placeholder: &'static str,
    pub lbl_size: &'static str,
    pub lbl_kind: &'static str,
    pub lbl_path: &'static str,
    pub lbl_details: &'static str,
    pub lbl_notes: &'static str,
    pub lbl_writes: &'static str,
    pub lbl_active_procs: &'static str,
    pub detail_procs_folder_hdr: &'static str,
    pub detail_procs_disk_hdr: &'static str,
    pub detail_procs_none: &'static str,
    pub detail_procs_more: &'static str,
    pub detail_sec_io: &'static str,
    pub detail_sec_proc: &'static str,
    pub detail_sec_siblings: &'static str,
    pub detail_sec_writes: &'static str,
    pub detail_sec_parts: &'static str,
    pub btn_open: &'static str,
    pub btn_tasks: &'static str,
    pub btn_delete: &'static str,

    // Activity tab
    pub btn_pause: &'static str,
    pub btn_resume: &'static str,
    pub lbl_write_rate: &'static str,
    pub lbl_read_rate: &'static str,
    pub lbl_writers: &'static str,
    pub act_filter_all: &'static str,
    pub act_filter_linked: &'static str,
    pub act_filter_writing: &'static str,
    pub act_filter_folder: &'static str,
    pub act_sort_write: &'static str,
    pub act_sort_read: &'static str,
    pub act_sort_total: &'static str,
    pub act_sort_name: &'static str,
    pub hdr_activity: &'static str,
    pub no_activity_hint: &'static str,

    // Diagnostics tab
    pub btn_refresh_diag: &'static str,
    pub btn_quick_bench: &'static str,
    pub btn_benching: &'static str,
    pub diag_filter_all: &'static str,
    pub diag_filter_internal: &'static str,
    pub diag_filter_usb: &'static str,
    pub diag_col_device: &'static str,
    pub diag_col_type: &'static str,
    pub diag_col_size: &'static str,
    pub diag_col_info: &'static str,
    pub diag_col_status: &'static str,
    pub diag_card_hw: &'static str,
    pub diag_card_health: &'static str,
    pub diag_card_part: &'static str,
    pub diag_card_align: &'static str,
    pub diag_aligned_ok: &'static str,
    pub diag_aligned_bad: &'static str,
    pub diag_trim_yes: &'static str,
    pub diag_trim_no: &'static str,
    pub diag_writable: &'static str,
    pub diag_readonly: &'static str,
    pub diag_bench_hint: &'static str,
    pub diag_bench_disk_hint: &'static str,
    pub no_diag_hint: &'static str,
    pub lbl_bus_media: &'static str,
    pub lbl_sectors: &'static str,
    pub lbl_trim: &'static str,
    pub lbl_smart: &'static str,
    pub lbl_cluster: &'static str,
    pub lbl_alignment: &'static str,
    pub lbl_bench: &'static str,
    pub toast_diag_refreshed: &'static str,
    pub toast_bench_started: &'static str,
    pub toast_bench_done: &'static str,
    pub toast_bench_err: &'static str,

    // History tab
    pub hist_mode_live: &'static str,
    pub hist_mode_daily: &'static str,
    pub hist_series_both: &'static str,
    pub hist_series_write: &'static str,
    pub hist_series_read: &'static str,
    pub hist_zoom_all: &'static str,
    pub hist_vs_disk: &'static str,
    pub hist_total_disk: &'static str,
    pub hist_cursor_live: &'static str,
    pub hist_cursor_pinned: &'static str,
    pub hist_no_samples: &'static str,
    pub hist_loading_30d: &'static str,
    pub hist_folders_title: &'static str,
    pub hist_scrub_hint: &'static str,

    // Simulator bar
    pub sim_hint: &'static str,
    pub sim_selected: &'static str,
    pub sim_est_free: &'static str,
    pub btn_delete_n: &'static str,
    pub btn_delete_sel: &'static str,
    pub toast_protected: &'static str,
    pub toast_none_checked: &'static str,
    pub toast_margin_saved: &'static str,
    pub toast_lang_changed: &'static str,
    pub toast_theme_changed: &'static str,

    // Footer
    pub footer_search: &'static str,
    pub footer_normal: &'static str,
    pub footer_compact: &'static str,

    // Modals
    pub modal_margin_title: &'static str,
    pub modal_margin_prompt: &'static str,
    pub modal_margin_value: &'static str,
    pub modal_margin_note: &'static str,
    pub btn_save: &'static str,
    pub btn_cancel: &'static str,

    pub modal_confirm_title: &'static str,
    pub modal_confirm_desc: &'static str,
    pub modal_confirm_mode: &'static str,
    pub btn_mode_trash: &'static str,
    pub btn_mode_perm: &'static str,
    pub btn_confirm: &'static str,

    pub modal_help_title: &'static str,
    pub help_mouse_hdr: &'static str,
    pub help_mouse_1: &'static str,
    pub help_mouse_2: &'static str,
    pub help_mouse_3: &'static str,
    pub help_keys_hdr: &'static str,
    pub help_keys_1: &'static str,
    pub help_keys_2: &'static str,
    pub help_cli_hdr: &'static str,
    pub help_cli_1: &'static str,
    pub btn_close: &'static str,

    pub modal_result_title: &'static str,
    pub modal_result_freed: &'static str,
    pub modal_result_skipped: &'static str,
}

static EN: Strs = Strs {
    btn_scan: " ↻ Scan ",
    btn_margin: " ≡ Margin ",
    btn_theme_prefix: "◐",
    btn_lang: " Lang: EN ",
    btn_help: " ? Help ",
    btn_quit: " × Quit ",
    btn_detail: " ≡ Detail ",

    tab_overview: "1. Overview",
    tab_apps: "2. Programs",
    tab_caches: "3. Caches",
    tab_explorer: "4. Explorer",
    tab_activity: "5. Activity",
    tab_diagnostics: "6. Diagnostics",
    tab_history: "7. History",
    tab_overview_short: "1.Over",
    tab_apps_short: "2.Prog",
    tab_caches_short: "3.Cache",
    tab_explorer_short: "4.Expl",
    tab_activity_short: "5.Act",
    tab_diagnostics_short: "6.Diag",
    tab_history_short: "7.Hist",
    programs_word: "Programs",
    caches_word: "Caches",

    detecting_disks: " Detecting disks...",
    used_lbl: "Used",
    free_lbl: "Free",
    target_lbl: "Target",
    within_margin: "✓ Within margin",
    below_margin: "▲ Below margin",
    btn_view_caches: " 3. Caches ",
    scanned_in: "Scanned in",
    scanning: "Scanning...",
    deleting: "Deleting...",
    scanning_bg: "Scanning disk in background...",
    no_data_hint: "No data yet. Click [ ↻ Scan ].",

    sort_size: "Sort: Size ↓",
    sort_name: "Sort: Name",
    btn_uncheck: " Uncheck ",
    filter_kind_prefix: "Kind",
    search_idle: " / Search ",

    filter_all: "All",
    kind_cache: "Cache",
    kind_temp: "Temp",
    kind_trash: "Trash",
    kind_residual: "Residual",
    kind_vhdx: "VHDX",
    kind_protected: "System",

    hdr_overview: "  Category            Size        % Disk    Share",
    hdr_apps: "  Size        Bar         Source              Name",
    hdr_caches: "  Sel   Size       Kind        Bar         Entry",
    hdr_explorer: "  Size        Bar         Category          Entry",
    items_word: "items",
    sum_word: "Sum",

    pane_detail_title: " Details ",
    detail_placeholder: " Select an entry to inspect path and details.",
    lbl_size: "Size:   ",
    lbl_kind: "Kind:   ",
    lbl_path: "Path:",
    lbl_details: "Details:",
    lbl_notes: "Notes:",
    lbl_writes: "Disk writes",
    lbl_active_procs: "Processes",
    detail_procs_folder_hdr: "Processes in folder",
    detail_procs_disk_hdr: "Live disk I/O (top active)",
    detail_procs_none: "No active disk read/write detected.",
    detail_procs_more: "more · [ ▸ Tasks ]",
    detail_sec_io: "I/O Telemetry",
    detail_sec_proc: "Process & Folder",
    detail_sec_siblings: "Same-Folder Processes",
    detail_sec_writes: "Recent Write Activity",
    detail_sec_parts: "Partitions on Disk",
    btn_open: " ↗ Open ",
    btn_tasks: " ▸ Tasks ",
    btn_delete: " × Delete ",

    btn_pause: " || Pause ",
    btn_resume: " ▸ Resume ",
    lbl_write_rate: "Write/s",
    lbl_read_rate: "Read/s",
    lbl_writers: "Writers",
    act_filter_all: "All",
    act_filter_linked: "Linked",
    act_filter_writing: "Writing",
    act_filter_folder: "Folder",
    act_sort_write: "Sort: Write ↓",
    act_sort_read: "Sort: Read ↓",
    act_sort_total: "Sort: Total ↓",
    act_sort_name: "Sort: Name",
    hdr_activity: "    PID     Write/s     Read/s     Rel     Process               Folder / Path",
    no_activity_hint: " Sampling live disk I/O and folder handles...",

    btn_refresh_diag: " ↻ Refresh ",
    btn_quick_bench: " ▸ Quick R/W Test ",
    btn_benching: " Testing... ",
    diag_filter_all: "All",
    diag_filter_internal: "Internal",
    diag_filter_usb: "USB/Removable",
    diag_col_device: "Device / Mount",
    diag_col_type: "Type / FS",
    diag_col_size: "Capacity",
    diag_col_info: "Usage / Table",
    diag_col_status: "Status",
    diag_card_hw: " ◆ Hardware & Interface ",
    diag_card_health: " ◈ Health & Capabilities ",
    diag_card_part: " ◈ Partition & Filesystem ",
    diag_card_align: " ✓ Geometry & R/W Speed ",
    diag_aligned_ok: "✓ Aligned (optimal SSD)",
    diag_aligned_bad: "▲ Misaligned (lowers IOPS)",
    diag_trim_yes: "✓ Supported",
    diag_trim_no: "× Not supported",
    diag_writable: "✓ Read / Write",
    diag_readonly: "▲ Read-Only",
    diag_bench_hint: "Press [b] or click below to measure",
    diag_bench_disk_hint: "Select a partition above to benchmark",
    no_diag_hint: " Probing physical disks, partitions, and USB storage...",
    lbl_bus_media: "Bus / Media",
    lbl_sectors: "Sectors",
    lbl_trim: "TRIM",
    lbl_smart: "SMART",
    lbl_cluster: "Cluster",
    lbl_alignment: "4K Align",
    lbl_bench: "R/W Test",
    toast_diag_refreshed: "Disk & USB diagnostics refreshed.",
    toast_bench_started: "Running non-destructive Quick R/W Test on",
    toast_bench_done: "Quick R/W Test finished on",
    toast_bench_err: "Quick R/W Test failed:",

    hist_mode_live: "Live R/W",
    hist_mode_daily: "30d Writes",
    hist_series_both: "R+W",
    hist_series_write: "Write",
    hist_series_read: "Read",
    hist_zoom_all: "All",
    hist_vs_disk: "vs Disk",
    hist_total_disk: "TOTAL Disk",
    hist_cursor_live: "LIVE",
    hist_cursor_pinned: "PINNED",
    hist_no_samples: "Collecting live I/O samples (1s interval)...",
    hist_loading_30d: "Analyzing 30-day file write timeline...",
    hist_folders_title: " Targets & Folders ",
    hist_scrub_hint: "Click/Drag chart or ←→ to inspect · End: live",

    sim_hint: " Selection simulator (mark [ ] in Caches to preview free space):",
    sim_selected: "Selected",
    sim_est_free: "Est. free",
    btn_delete_n: "Delete",
    btn_delete_sel: " × Delete selected ",
    toast_protected: "is marked as System/Manual and cannot be deleted here.",
    toast_none_checked: "Select at least one entry in Caches first.",
    toast_margin_saved: "Margin target updated to",
    toast_lang_changed: "Language switched to English (saved to config.toml).",
    toast_theme_changed: "Theme switched to",

    footer_search: " Type to filter · Enter: keep · Esc: exit search",
    footer_normal: " Click: select/check · Wheel: scroll · Space: check/pause · ↑↓: move · 1-7/Tab: tabs · p: tasks · b: R/W test · /: search · t: theme · d: detail · l: EN/ES · q: quit",
    footer_compact: " ↑↓: move · 1-7/Tab: tab · p: tasks · b: bench · t: theme · d: detail · l: EN/ES · q: quit",

    modal_margin_title: " ≡ Margin Target ",
    modal_margin_prompt: " Click a preset or type a target (e.g. 15% or 120GB):",
    modal_margin_value: " Target: ",
    modal_margin_note: " Saved to config.toml for TUI, CLI and guard.",
    btn_save: " Save ",
    btn_cancel: " Cancel ",

    modal_confirm_title: " Confirm Deletion ",
    modal_confirm_desc: "Selected items",
    modal_confirm_mode: " Mode: ",
    btn_mode_trash: " Trash (reversible) ",
    btn_mode_perm: " Permanent ",
    btn_confirm: " Confirm ",

    modal_help_title: " ? DiskGuard Help ",
    help_mouse_hdr: "  Mouse:",
    help_mouse_1: "    · Click tabs, disk chips, toolbar filters and [ ] checkboxes",
    help_mouse_2: "    · Double-click a row in Caches to toggle selection",
    help_mouse_3: "    · Scroll wheel moves lists up and down",
    help_keys_hdr: "  Keyboard:",
    help_keys_1: "    · 1-7 / Tab: tabs  · ↑↓ / j k: move  · Space: check/pause  · /: search",
    help_keys_2: "    · p: tasks  · b: R/W test  · t: theme  · d: detail  · r: scan/refresh  · m: margin  · l: EN/ES  · q: quit",
    help_cli_hdr: "  CLI / AI (MCP):",
    help_cli_1: "    · diskguard status --json  ·  diskguard caches --json  ·  diskguard mcp",
    btn_close: " Close (Esc) ",

    modal_result_title: " Deletion Summary ",
    modal_result_freed: "Freed",
    modal_result_skipped: "Skipped (in use)",
};

static ES: Strs = Strs {
    btn_scan: " ↻ Escanear ",
    btn_margin: " ≡ Margen ",
    btn_theme_prefix: "◐",
    btn_lang: " Idioma: ES ",
    btn_help: " ? Ayuda ",
    btn_quit: " × Salir ",
    btn_detail: " ≡ Detalle ",

    tab_overview: "1. Resumen",
    tab_apps: "2. Programas",
    tab_caches: "3. Cachés",
    tab_explorer: "4. Explorador",
    tab_activity: "5. Actividad",
    tab_diagnostics: "6. Diagnóstico",
    tab_history: "7. Historial",
    tab_overview_short: "1.Res",
    tab_apps_short: "2.Prog",
    tab_caches_short: "3.Caché",
    tab_explorer_short: "4.Expl",
    tab_activity_short: "5.Act",
    tab_diagnostics_short: "6.Diag",
    tab_history_short: "7.Hist",
    programs_word: "Programas",
    caches_word: "Cachés",

    detecting_disks: " Detectando discos...",
    used_lbl: "Usado",
    free_lbl: "Libre",
    target_lbl: "Meta",
    within_margin: "✓ Dentro del margen",
    below_margin: "▲ Bajo el margen",
    btn_view_caches: " 3. Cachés ",
    scanned_in: "Escaneado en",
    scanning: "Escaneando...",
    deleting: "Eliminando...",
    scanning_bg: "Escaneando disco en segundo plano...",
    no_data_hint: "Sin datos. Haz clic en [ ↻ Escanear ].",

    sort_size: "Orden: Tamaño ↓",
    sort_name: "Orden: Nombre",
    btn_uncheck: " Desmarcar ",
    filter_kind_prefix: "Tipo",
    search_idle: " / Buscar ",

    filter_all: "Todos",
    kind_cache: "Caché",
    kind_temp: "Temporal",
    kind_trash: "Papelera",
    kind_residual: "Residuo",
    kind_vhdx: "VHDX",
    kind_protected: "Sistema",

    hdr_overview: "  Categoría           Tamaño      % Disco   Proporción",
    hdr_apps: "  Tamaño      Barra       Origen              Nombre",
    hdr_caches: "  Sel   Tamaño     Tipo        Barra       Entrada",
    hdr_explorer: "  Tamaño      Barra       Categoría         Entrada",
    items_word: "elementos",
    sum_word: "Suma",

    pane_detail_title: " Detalle ",
    detail_placeholder: " Selecciona un elemento para ver su ruta y detalles.",
    lbl_size: "Tamaño: ",
    lbl_kind: "Tipo:   ",
    lbl_path: "Ruta:",
    lbl_details: "Descripción:",
    lbl_notes: "Notas:",
    lbl_writes: "Escrituras",
    lbl_active_procs: "Procesos",
    detail_procs_folder_hdr: "Procesos en carpeta",
    detail_procs_disk_hdr: "I/O de disco en vivo (activos)",
    detail_procs_none: "Sin lecturas ni escrituras activas.",
    detail_procs_more: "más · [ ▸ Procesos ]",
    detail_sec_io: "Telemetría I/O",
    detail_sec_proc: "Proceso y Carpeta",
    detail_sec_siblings: "Procesos en misma carpeta",
    detail_sec_writes: "Escrituras recientes",
    detail_sec_parts: "Particiones del disco",
    btn_open: " ↗ Abrir ",
    btn_tasks: " ▸ Procesos ",
    btn_delete: " × Eliminar ",

    btn_pause: " || Pausa ",
    btn_resume: " ▸ Seguir ",
    lbl_write_rate: "Escrit./s",
    lbl_read_rate: "Lect./s",
    lbl_writers: "Escribiendo",
    act_filter_all: "Todos",
    act_filter_linked: "Vinculados",
    act_filter_writing: "Activos",
    act_filter_folder: "Carpeta",
    act_sort_write: "Orden: Escrit. ↓",
    act_sort_read: "Orden: Lect. ↓",
    act_sort_total: "Orden: Total ↓",
    act_sort_name: "Orden: Nombre",
    hdr_activity: "    PID     Escrit./s   Lect./s    Rel     Proceso               Carpeta / Ruta",
    no_activity_hint: " Muestreando escrituras e I/O en tiempo real...",

    btn_refresh_diag: " ↻ Actualizar ",
    btn_quick_bench: " ▸ Test R/W Rápido ",
    btn_benching: " Probando... ",
    diag_filter_all: "Todos",
    diag_filter_internal: "Internos",
    diag_filter_usb: "USB/Extraíbles",
    diag_col_device: "Disco / Montaje",
    diag_col_type: "Tipo / FS",
    diag_col_size: "Capacidad",
    diag_col_info: "Uso / Tabla",
    diag_col_status: "Estado",
    diag_card_hw: " ◆ Hardware e Interfaz ",
    diag_card_health: " ◈ Salud y Capacidades ",
    diag_card_part: " ◈ Partición y Sistema de Archivos ",
    diag_card_align: " ✓ Geometría y Velocidad R/W ",
    diag_aligned_ok: "✓ Alineada (óptimo SSD)",
    diag_aligned_bad: "▲ Desalineada (baja IOPS)",
    diag_trim_yes: "✓ Soportado",
    diag_trim_no: "× No soportado",
    diag_writable: "✓ Lectura / Escritura",
    diag_readonly: "▲ Solo lectura",
    diag_bench_hint: "Pulsa [b] o clic abajo para medir",
    diag_bench_disk_hint: "Selecciona una partición para medir",
    no_diag_hint: " Inspeccionando discos físicos, particiones y unidades USB...",
    lbl_bus_media: "Bus / Tipo",
    lbl_sectors: "Sectores",
    lbl_trim: "TRIM",
    lbl_smart: "SMART",
    lbl_cluster: "Clúster",
    lbl_alignment: "Alineación 4K",
    lbl_bench: "Test R/W",
    toast_diag_refreshed: "Diagnóstico de discos y USB actualizado.",
    toast_bench_started: "Ejecutando Test R/W no destructivo en",
    toast_bench_done: "Test R/W completado en",
    toast_bench_err: "Error en Test R/W:",

    hist_mode_live: "I/O Vivo",
    hist_mode_daily: "Escrit. 30d",
    hist_series_both: "L+E",
    hist_series_write: "Escrit.",
    hist_series_read: "Lect.",
    hist_zoom_all: "Todo",
    hist_vs_disk: "vs Disco",
    hist_total_disk: "TOTAL Disco",
    hist_cursor_live: "EN VIVO",
    hist_cursor_pinned: "FIJADO",
    hist_no_samples: "Recolectando muestras de I/O en vivo (1s)...",
    hist_loading_30d: "Analizando historial de escrituras (30d)...",
    hist_folders_title: " Objetivos y Carpetas ",
    hist_scrub_hint: "Clic/Arrastra o ←→ para inspeccionar · Fin: vivo",

    sim_hint: " Simulador de espacio (marca [ ] en Cachés para previsualizar):",
    sim_selected: "Seleccionados",
    sim_est_free: "Libre est.",
    btn_delete_n: "Eliminar",
    btn_delete_sel: " × Eliminar selección ",
    toast_protected: "está protegido o requiere acción manual y no puede borrarse aquí.",
    toast_none_checked: "Marca al menos una entrada en Cachés primero.",
    toast_margin_saved: "Margen objetivo actualizado a",
    toast_lang_changed: "Idioma cambiado a Español (guardado en config.toml).",
    toast_theme_changed: "Tema cambiado a",

    footer_search: " Escribe para filtrar · Enter: fijar · Esc: salir",
    footer_normal: " Click: elegir/marcar · Rueda: scroll · Espacio: marcar/pausa · ↑↓: mover · 1-7/Tab: pest. · p: procesos · b: test R/W · /: buscar · t: tema · d: detalle · l: EN/ES · q: salir",
    footer_compact: " ↑↓: mover · 1-7/Tab: pest. · p: procesos · b: test · t: tema · d: detalle · l: EN/ES · q: salir",

    modal_margin_title: " ≡ Margen Objetivo ",
    modal_margin_prompt: " Elige un preset o escribe un valor (ej. 15% o 120GB):",
    modal_margin_value: " Meta: ",
    modal_margin_note: " Se guarda en config.toml para TUI, CLI y guard.",
    btn_save: " Guardar ",
    btn_cancel: " Cancelar ",

    modal_confirm_title: " Confirmar Eliminación ",
    modal_confirm_desc: "Elementos seleccionados",
    modal_confirm_mode: " Modo: ",
    btn_mode_trash: " Papelera (reversible) ",
    btn_mode_perm: " Permanente ",
    btn_confirm: " Confirmar ",

    modal_help_title: " ? Ayuda de DiskGuard ",
    help_mouse_hdr: "  Mouse:",
    help_mouse_1: "    · Clic en pestañas, discos, filtros y casillas [ ]",
    help_mouse_2: "    · Doble clic en una fila de Cachés para marcar/desmarcar",
    help_mouse_3: "    · Rueda del mouse para desplazar listas",
    help_keys_hdr: "  Teclado:",
    help_keys_1: "    · 1-7 / Tab: pestañas  · ↑↓ / j k: mover  · Espacio: marcar/pausa  · /: buscar",
    help_keys_2: "    · p: procesos  · b: test R/W  · t: tema  · d: detalle  · r: escanear/act.  · m: margen  · l: EN/ES  · q: salir",
    help_cli_hdr: "  CLI / IA (MCP):",
    help_cli_1: "    · diskguard status --json  ·  diskguard caches --json  ·  diskguard mcp",
    btn_close: " Cerrar (Esc) ",

    modal_result_title: " Resumen de Eliminación ",
    modal_result_freed: "Liberado",
    modal_result_skipped: "Omitidos (en uso)",
};

pub fn tr(lang: Language) -> &'static Strs {
    match lang {
        Language::En => &EN,
        Language::Es => &ES,
    }
}

pub fn category_label(lang: Language, cat: ItemCategory) -> &'static str {
    match (lang, cat) {
        (Language::En, ItemCategory::Game) => "Game",
        (Language::En, ItemCategory::Program) => "Program",
        (Language::En, ItemCategory::Container) => "Container",
        (Language::En, ItemCategory::Cache) => "Cache",
        (Language::En, ItemCategory::Temp) => "Temp",
        (Language::En, ItemCategory::Trash) => "Trash",
        (Language::En, ItemCategory::AppData) => "App data",
        (Language::En, ItemCategory::Personal) => "Personal",
        (Language::En, ItemCategory::System) => "System",
        (Language::En, ItemCategory::Other) => "Other",

        (Language::Es, ItemCategory::Game) => "Juego",
        (Language::Es, ItemCategory::Program) => "Programa",
        (Language::Es, ItemCategory::Container) => "Contenedor",
        (Language::Es, ItemCategory::Cache) => "Caché",
        (Language::Es, ItemCategory::Temp) => "Temporal",
        (Language::Es, ItemCategory::Trash) => "Papelera",
        (Language::Es, ItemCategory::AppData) => "Datos app",
        (Language::Es, ItemCategory::Personal) => "Personal",
        (Language::Es, ItemCategory::System) => "Sistema",
        (Language::Es, ItemCategory::Other) => "Otros",
    }
}

pub fn kind_label(lang: Language, kind: EntryKind) -> &'static str {
    let s = tr(lang);
    match kind {
        EntryKind::Cache => s.kind_cache,
        EntryKind::Temp => s.kind_temp,
        EntryKind::Trash => s.kind_trash,
        EntryKind::Residual => s.kind_residual,
        EntryKind::VirtualDisk => s.kind_vhdx,
        EntryKind::Protected => s.kind_protected,
    }
}

pub fn kind_badge(lang: Language, kind: EntryKind) -> &'static str {
    match (lang, kind) {
        (Language::En, EntryKind::Cache) => "● Cache",
        (Language::En, EntryKind::Temp) => "▪ Temp",
        (Language::En, EntryKind::Trash) => "○ Trash",
        (Language::En, EntryKind::Residual) => "▲ Residual",
        (Language::En, EntryKind::VirtualDisk) => "◆ VHDX",
        (Language::En, EntryKind::Protected) => "× System",

        (Language::Es, EntryKind::Cache) => "● Caché",
        (Language::Es, EntryKind::Temp) => "▪ Temporal",
        (Language::Es, EntryKind::Trash) => "○ Papelera",
        (Language::Es, EntryKind::Residual) => "▲ Residuo",
        (Language::Es, EntryKind::VirtualDisk) => "◆ VHDX",
        (Language::Es, EntryKind::Protected) => "× Sistema",
    }
}

pub fn health_label(lang: Language, h: MarginHealth) -> &'static str {
    match (lang, h) {
        (Language::En, MarginHealth::Healthy) => "OK",
        (Language::En, MarginHealth::Warning) => "BELOW",
        (Language::En, MarginHealth::Critical) => "LOW",
        (Language::Es, MarginHealth::Healthy) => "OK",
        (Language::Es, MarginHealth::Warning) => "BAJO",
        (Language::Es, MarginHealth::Critical) => "CRITICO",
    }
}

pub fn relation_label(lang: Language, rel: FolderRelation) -> &'static str {
    match (lang, rel) {
        (Language::En, FolderRelation::OpenHandle) => "Handle",
        (Language::En, FolderRelation::Executable) => "Exe",
        (Language::En, FolderRelation::WorkingDir) => "Cwd",
        (Language::En, FolderRelation::CommandArg) => "Arg",
        (Language::Es, FolderRelation::OpenHandle) => "Archivo",
        (Language::Es, FolderRelation::Executable) => "Exe",
        (Language::Es, FolderRelation::WorkingDir) => "Cwd",
        (Language::Es, FolderRelation::CommandArg) => "Arg",
    }
}

pub fn bus_label(bus: BusType) -> &'static str {
    match bus {
        BusType::Nvme => "NVMe",
        BusType::Sata => "SATA",
        BusType::Usb => "USB",
        BusType::Sd => "SD/MMC",
        BusType::Scsi => "SCSI",
        BusType::Virtual => "Virtual",
        BusType::Unknown => "Unknown",
    }
}

pub fn media_label(lang: Language, kind: MediaKind) -> &'static str {
    match (lang, kind) {
        (Language::En, MediaKind::Ssd) => "SSD",
        (Language::En, MediaKind::Hdd) => "HDD",
        (Language::En, MediaKind::Removable) => "Removable",
        (Language::En, MediaKind::Virtual) => "Virtual",
        (Language::En, MediaKind::Unknown) => "Unknown",

        (Language::Es, MediaKind::Ssd) => "SSD",
        (Language::Es, MediaKind::Hdd) => "HDD",
        (Language::Es, MediaKind::Removable) => "Extraíble",
        (Language::Es, MediaKind::Virtual) => "Virtual",
        (Language::Es, MediaKind::Unknown) => "Desconocido",
    }
}

pub fn partition_style_label(style: PartitionStyle) -> &'static str {
    match style {
        PartitionStyle::Gpt => "GPT",
        PartitionStyle::Mbr => "MBR",
        PartitionStyle::Raw => "RAW",
        PartitionStyle::Unknown => "-",
    }
}

pub fn smart_status_label(lang: Language, st: SmartStatus) -> &'static str {
    match (lang, st) {
        (Language::En, SmartStatus::Healthy) => "Healthy",
        (Language::En, SmartStatus::Warning) => "Warning",
        (Language::En, SmartStatus::Critical) => "Critical",
        (Language::En, SmartStatus::Unsupported) => "N/A",
        (Language::En, SmartStatus::RequiresElevation) => "Admin Req",
        (Language::En, SmartStatus::Unknown) => "Unknown",

        (Language::Es, SmartStatus::Healthy) => "Saludable",
        (Language::Es, SmartStatus::Warning) => "Alerta",
        (Language::Es, SmartStatus::Critical) => "Crítico",
        (Language::Es, SmartStatus::Unsupported) => "N/D",
        (Language::Es, SmartStatus::RequiresElevation) => "Req. Admin",
        (Language::Es, SmartStatus::Unknown) => "Desconocido",
    }
}

/// Returns neutral, factual description for known cache IDs in the requested language.
pub fn cache_description<'a>(lang: Language, id: &str, fallback: &'a str) -> &'a str {
    if lang == Language::En {
        return fallback;
    }
    match id {
        "win_recycle_bin" | "lin_xdg_trash" => "Archivos en la Papelera del sistema.",
        "win_bsg_temp" => "Archivos temporales de descarga del launcher de Tarkov.",
        "win_nvidia_dxcache" | "lin_nvidia_shaders" => "Caché de shaders compilados por el driver NVIDIA.",
        "lin_mesa_shaders" => "Caché de shaders compilados por Mesa.",
        "win_ckan_downloads" => "Archivos descargados en la carpeta de descargas de CKAN.",
        "win_pip_cache" | "lin_pip_cache" => "Caché local de paquetes descargados por pip.",
        "win_user_temp" => "Directorio temporal del usuario.",
        "win_crash_dumps" => "Archivos de volcado generados tras cierres de aplicaciones.",
        "win_unity_cache" => "Caché de paquetes del editor Unity.",
        "win_npm_cache" | "lin_npm_cache" => "Caché local de paquetes Node/npm.",
        "win_pnpm_store" | "lin_pnpm_store" => "Almacén global de paquetes pnpm.",
        "win_huggingface_hub" | "lin_huggingface_hub" => "Archivos de modelos descargados en la caché de Hugging Face.",
        "win_gradle_caches" | "lin_gradle_caches" => "Caché de dependencias y artefactos de Gradle.",
        "lin_cargo_registry" => "Archivos de crates descargados por Cargo.",
        "lin_thumbnails" => "Caché de miniaturas de escritorio.",
        "lin_apt_archives" => "Paquetes .deb almacenados en caché por apt.",
        "win_prot_vscode_ext" => "Extensiones instaladas de Visual Studio Code.",
        "win_prot_vscode_data" => "Configuración y datos de usuario de Visual Studio Code.",
        "win_prot_nvidia_ngx" => "Datos del módulo NVIDIA NGX/DLSS en ProgramData.",
        "win_prot_nvidia_app" => "Archivos de NVIDIA App en ProgramData.",
        _ if id.contains("wsl_vhdx") => "Archivo de disco virtual ext4.vhdx de WSL.",
        _ if id.contains("steam_orphan") => "Directorio en steamapps/common sin manifiesto .acf asociado.",
        _ => fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_en_and_es_languages() {
        assert_eq!(Language::default(), Language::En);
        assert_eq!(parse_lang("en").unwrap(), Language::En);
        assert_eq!(parse_lang("ES").unwrap(), Language::Es);
        assert!(parse_lang("fr").is_err());
    }
}
