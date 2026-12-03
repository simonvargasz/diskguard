use crate::cleaner::DeleteMode;
use crate::config::parse_margin;
use crate::i18n::tr;
use crate::models::{CacheEntry, MarginTarget};
use crate::tui::state::{ActivityFilter, AppState, HistoryMode, HitAction, Modal, Tab};
use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub enum TuiAction {
    None,
    StartScan,
    StartClean {
        items: Vec<CacheEntry>,
        mode: DeleteMode,
    },
    OpenFolder(PathBuf),
    SaveConfig,
    SyncActivityFocus,
    RefreshDiagnostics,
    StartQuickBench {
        mount: String,
        is_removable: bool,
    },
    RequestFolderTimeline {
        key: String,
        label: String,
        path: Option<PathBuf>,
        aggregate_paths: Vec<(String, PathBuf)>,
    },
}

pub fn handle_key_event(state: &mut AppState, key: KeyEvent) -> TuiAction {
    if key.kind == KeyEventKind::Release {
        return TuiAction::None;
    }

    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return TuiAction::None;
    }

    match &mut state.modal {
        Modal::None => {}
        Modal::MarginSettings { input, error } => match key.code {
            KeyCode::Esc => {
                state.modal = Modal::None;
                return TuiAction::None;
            }
            KeyCode::Backspace => {
                input.pop();
                *error = None;
                return TuiAction::None;
            }
            KeyCode::Enter => return save_margin_from_modal(state),
            KeyCode::Char(c)
                if !(key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT)) =>
            {
                input.push(c);
                *error = None;
                return TuiAction::None;
            }
            _ => return TuiAction::None,
        },
        Modal::ConfirmClean { focus_cancel, .. } => match key.code {
            KeyCode::Esc => {
                state.modal = Modal::None;
                return TuiAction::None;
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Tab => {
                *focus_cancel = !*focus_cancel;
                return TuiAction::None;
            }
            KeyCode::Enter => {
                if *focus_cancel {
                    state.modal = Modal::None;
                    return TuiAction::None;
                } else {
                    return confirm_execute_clean(state);
                }
            }
            _ => return TuiAction::None,
        },
        Modal::Help | Modal::CleanResult { .. } => {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char(' ')
            ) {
                state.modal = Modal::None;
            }
            return TuiAction::None;
        }
    }

    if state.search_focused {
        match key.code {
            KeyCode::Esc | KeyCode::Enter => {
                state.search_focused = false;
            }
            KeyCode::Backspace => {
                state.search_query.pop();
                state.selected_row = 0;
                state.clamp_selection();
            }
            KeyCode::Char(c)
                if !(key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT)) =>
            {
                state.search_query.push(c);
                state.selected_row = 0;
                state.clamp_selection();
            }
            _ => {}
        }
        return TuiAction::None;
    }

    match key.code {
        KeyCode::Esc => {
            if state.detail_overlay_open {
                state.detail_overlay_open = false;
            } else if state.tab == Tab::History && state.history_cursor.is_some() {
                state.history_cursor = None;
            } else {
                state.should_quit = true;
            }
            TuiAction::None
        }
        KeyCode::Char('q') => {
            state.should_quit = true;
            TuiAction::None
        }
        KeyCode::Char('1') => {
            switch_tab(state, Tab::Overview);
            TuiAction::None
        }
        KeyCode::Char('2') => {
            switch_tab(state, Tab::Apps);
            TuiAction::None
        }
        KeyCode::Char('3') => {
            switch_tab(state, Tab::Caches);
            TuiAction::None
        }
        KeyCode::Char('4') => {
            switch_tab(state, Tab::Explorer);
            TuiAction::None
        }
        KeyCode::Char('5') => {
            switch_tab(state, Tab::Activity);
            TuiAction::SyncActivityFocus
        }
        KeyCode::Char('6') => {
            switch_tab(state, Tab::Diagnostics);
            TuiAction::SyncActivityFocus
        }
        KeyCode::Char('7') => {
            switch_tab(state, Tab::History);
            maybe_request_timeline_or_sync(state)
        }
        KeyCode::Tab => {
            let next = state.tab.next();
            switch_tab(state, next);
            maybe_request_timeline_or_sync(state)
        }
        KeyCode::BackTab => {
            let prev = state.tab.prev();
            switch_tab(state, prev);
            maybe_request_timeline_or_sync(state)
        }
        KeyCode::Down | KeyCode::Char('j') => {
            state.move_selection(1);
            if state.tab == Tab::History {
                state.history_cursor = None;
                maybe_request_timeline(state)
            } else {
                TuiAction::None
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            state.move_selection(-1);
            if state.tab == Tab::History {
                state.history_cursor = None;
                maybe_request_timeline(state)
            } else {
                TuiAction::None
            }
        }
        KeyCode::Left if state.tab == Tab::History => {
            state.scrub_history_by(-1);
            TuiAction::None
        }
        KeyCode::Right if state.tab == Tab::History => {
            state.scrub_history_by(1);
            TuiAction::None
        }
        KeyCode::Home if state.tab == Tab::History => {
            if state.history_visible_len > 0 {
                state.history_cursor = Some(0);
            }
            TuiAction::None
        }
        KeyCode::End if state.tab == Tab::History => {
            state.history_cursor = None;
            TuiAction::None
        }
        KeyCode::PageDown => {
            state.move_selection(10);
            if state.tab == Tab::History {
                state.history_cursor = None;
                maybe_request_timeline(state)
            } else {
                TuiAction::None
            }
        }
        KeyCode::PageUp => {
            state.move_selection(-10);
            if state.tab == Tab::History {
                state.history_cursor = None;
                maybe_request_timeline(state)
            } else {
                TuiAction::None
            }
        }
        KeyCode::Char(' ') => {
            if state.tab == Tab::Caches {
                let id = state
                    .filtered_caches()
                    .get(state.selected_row)
                    .map(|c| c.id.clone());
                if let Some(id) = id {
                    state.toggle_check_id(&id);
                }
                TuiAction::None
            } else if matches!(state.tab, Tab::Activity | Tab::History) {
                state.activity_paused = !state.activity_paused;
                TuiAction::SyncActivityFocus
            } else {
                TuiAction::None
            }
        }
        KeyCode::Char('v') if state.tab == Tab::History => {
            state.history_mode = state.history_mode.toggle();
            state.history_cursor = None;
            maybe_request_timeline(state)
        }
        KeyCode::Char('s') if state.tab == Tab::History => {
            state.history_series = state.history_series.next();
            TuiAction::None
        }
        KeyCode::Char('z') if state.tab == Tab::History => {
            state.history_zoom = state.history_zoom.next();
            state.history_cursor = None;
            TuiAction::None
        }
        KeyCode::Char('+') | KeyCode::Char('=') if state.tab == Tab::History => {
            state.history_zoom = state.history_zoom.zoom_in();
            state.history_cursor = None;
            TuiAction::None
        }
        KeyCode::Char('-') if state.tab == Tab::History => {
            state.history_zoom = state.history_zoom.zoom_out();
            state.history_cursor = None;
            TuiAction::None
        }
        KeyCode::Char('g') if state.tab == Tab::History => {
            state.history_compare_disk = !state.history_compare_disk;
            TuiAction::None
        }
        KeyCode::Char('/') => {
            state.search_focused = true;
            TuiAction::None
        }
        KeyCode::Char('r') => {
            if state.tab == Tab::Diagnostics {
                if !state.is_diag_loading {
                    state.is_diag_loading = true;
                    TuiAction::RefreshDiagnostics
                } else {
                    TuiAction::None
                }
            } else if !state.is_scanning {
                TuiAction::StartScan
            } else {
                TuiAction::None
            }
        }
        KeyCode::Char('b') => start_quick_bench(state),
        KeyCode::Char('m') => {
            state.modal = Modal::MarginSettings {
                input: state.config.margin.display_label().replace(' ', ""),
                error: None,
            };
            TuiAction::None
        }
        KeyCode::Char('l') => toggle_language(state),
        KeyCode::Char('t') => cycle_theme(state),
        KeyCode::Char('p') => inspect_selected_folder_tasks(state),
        KeyCode::Char('d') => {
            state.detail_overlay_open = !state.detail_overlay_open;
            TuiAction::None
        }
        KeyCode::Char('?') => {
            state.modal = Modal::Help;
            TuiAction::None
        }
        KeyCode::Char('c') => open_confirm_for_checked(state),
        KeyCode::Char('o') => {
            if let Some(d) = state.current_detail() {
                if !d.path.as_os_str().is_empty() {
                    TuiAction::OpenFolder(d.path)
                } else {
                    TuiAction::None
                }
            } else {
                TuiAction::None
            }
        }
        _ => TuiAction::None,
    }
}

pub fn handle_paste_event(state: &mut AppState, text: &str) {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control() && *c != '\r' && *c != '\n')
        .collect();
    if cleaned.is_empty() {
        return;
    }
    if let Modal::MarginSettings { input, error } = &mut state.modal {
        input.push_str(&cleaned);
        *error = None;
    } else if state.search_focused && matches!(state.modal, Modal::None) {
        state.search_query.push_str(&cleaned);
        state.selected_row = 0;
        state.clamp_selection();
    }
}

pub fn handle_mouse_event(state: &mut AppState, mouse: MouseEvent) -> TuiAction {
    match mouse.kind {
        MouseEventKind::ScrollUp => {
            if matches!(state.modal, Modal::None) {
                state.scroll_view(-3);
            }
            TuiAction::None
        }
        MouseEventKind::ScrollDown => {
            if matches!(state.modal, Modal::None) {
                state.scroll_view(3);
            }
            TuiAction::None
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            if state.tab == Tab::History && matches!(state.modal, Modal::None) {
                if let Some(pr) = state.history_plot_rect {
                    if mouse.column >= pr.x
                        && mouse.column < pr.x + pr.width
                        && mouse.row >= pr.y
                        && mouse.row < pr.y + pr.height
                    {
                        state.scrub_history_at_col(mouse.column);
                    }
                }
            }
            TuiAction::None
        }
        MouseEventKind::Down(MouseButton::Left) => {
            let Some(action) = state.find_hit(mouse.column, mouse.row) else {
                state.search_focused = false;
                return TuiAction::None;
            };
            if action == HitAction::ScrubHistoryChart {
                state.search_focused = false;
                state.scrub_history_at_col(mouse.column);
                return TuiAction::None;
            }
            dispatch_hit_action(state, action)
        }
        _ => TuiAction::None,
    }
}

fn dispatch_hit_action(state: &mut AppState, action: HitAction) -> TuiAction {
    if !matches!(state.modal, Modal::None) {
        return match action {
            HitAction::CloseModal => {
                state.modal = Modal::None;
                TuiAction::None
            }
            HitAction::SetMarginPreset(val) => {
                if let Modal::MarginSettings { input, error } = &mut state.modal {
                    *input = val.to_string();
                    *error = None;
                }
                TuiAction::None
            }
            HitAction::SaveMarginModal => save_margin_from_modal(state),
            HitAction::SetConfirmDeleteMode(new_mode) => {
                if let Modal::ConfirmClean { mode, .. } = &mut state.modal {
                    *mode = new_mode;
                }
                TuiAction::None
            }
            HitAction::ConfirmExecuteClean => confirm_execute_clean(state),
            _ => TuiAction::None,
        };
    }

    if state.detail_overlay_open {
        return match action {
            HitAction::ToggleDetailOverlay | HitAction::CloseModal => {
                state.detail_overlay_open = false;
                TuiAction::None
            }
            HitAction::InspectSelectedFolderTasks => {
                state.detail_overlay_open = false;
                inspect_selected_folder_tasks(state)
            }
            HitAction::RunQuickBench => {
                state.detail_overlay_open = false;
                start_quick_bench(state)
            }
            HitAction::OpenSelectedFolder => {
                if let Some(d) = state.current_detail() {
                    if !d.path.as_os_str().is_empty() {
                        TuiAction::OpenFolder(d.path)
                    } else {
                        TuiAction::None
                    }
                } else {
                    TuiAction::None
                }
            }
            HitAction::DeleteSingleSelected => {
                state.detail_overlay_open = false;
                if let Some(d) = state.current_detail() {
                    if let Some(entry) = d.clean_entry {
                        state.modal = Modal::ConfirmClean {
                            items: vec![entry],
                            mode: DeleteMode::from(state.config.default_delete_mode),
                            focus_cancel: true,
                        };
                    }
                }
                TuiAction::None
            }
            _ => TuiAction::None,
        };
    }

    state.search_focused = false;

    match action {
        HitAction::Quit => {
            state.should_quit = true;
            TuiAction::None
        }
        HitAction::Rescan => {
            if !state.is_scanning {
                TuiAction::StartScan
            } else {
                TuiAction::None
            }
        }
        HitAction::OpenMarginModal => {
            state.modal = Modal::MarginSettings {
                input: state.config.margin.display_label().replace(' ', ""),
                error: None,
            };
            TuiAction::None
        }
        HitAction::ToggleLanguage => toggle_language(state),
        HitAction::CycleTheme => cycle_theme(state),
        HitAction::ToggleDetailOverlay => {
            state.detail_overlay_open = !state.detail_overlay_open;
            TuiAction::None
        }
        HitAction::OpenHelpModal => {
            state.modal = Modal::Help;
            TuiAction::None
        }
        HitAction::CloseModal => {
            state.modal = Modal::None;
            state.detail_overlay_open = false;
            TuiAction::None
        }
        HitAction::SelectDisk(idx) => {
            if idx < state.disks.len() && idx != state.disk_index && !state.is_scanning {
                state.disk_index = idx;
                state.selected_row = 0;
                state.scroll_offset = 0;
                state.checked_ids.clear();
                state.detail_overlay_open = false;
                state.reset_bar_anim();
                return TuiAction::StartScan;
            }
            TuiAction::None
        }
        HitAction::SelectTab(t) => {
            switch_tab(state, t);
            maybe_request_timeline_or_sync(state)
        }
        HitAction::GoToCaches => {
            switch_tab(state, Tab::Caches);
            TuiAction::SyncActivityFocus
        }
        HitAction::ClearSelection => {
            state.checked_ids.clear();
            TuiAction::None
        }
        HitAction::SelectRow(row) => {
            let now = Instant::now();
            let is_double = state
                .last_click
                .map(|(t, prev)| prev == row && now.duration_since(t).as_millis() <= 400)
                .unwrap_or(false);
            state.selected_row = row;
            state.clamp_selection();
            state.last_click = Some((now, row));
            if is_double && state.tab == Tab::Caches {
                let id = state.filtered_caches().get(row).map(|c| c.id.clone());
                if let Some(id) = id {
                    state.toggle_check_id(&id);
                }
            }
            if state.tab == Tab::History {
                state.history_cursor = None;
                return maybe_request_timeline(state);
            }
            TuiAction::None
        }
        HitAction::ToggleCheckbox(id) => {
            state.toggle_check_id(&id);
            TuiAction::None
        }
        HitAction::SetMinMb(mb) => {
            state.min_mb_filter = mb;
            state.selected_row = 0;
            state.scroll_offset = 0;
            state.clamp_selection();
            TuiAction::None
        }
        HitAction::CycleKindFilter => {
            state.kind_filter = state.kind_filter.next();
            state.selected_row = 0;
            state.scroll_offset = 0;
            state.clamp_selection();
            TuiAction::None
        }
        HitAction::ToggleSort => {
            state.sort_by = state.sort_by.toggle();
            state.selected_row = 0;
            state.scroll_offset = 0;
            TuiAction::None
        }
        HitAction::FocusSearch => {
            state.search_focused = true;
            TuiAction::None
        }
        HitAction::ClearSearch => {
            state.search_query.clear();
            state.search_focused = false;
            state.selected_row = 0;
            state.clamp_selection();
            TuiAction::None
        }
        HitAction::OpenSelectedFolder => {
            if let Some(d) = state.current_detail() {
                if !d.path.as_os_str().is_empty() {
                    TuiAction::OpenFolder(d.path)
                } else {
                    TuiAction::None
                }
            } else {
                TuiAction::None
            }
        }
        HitAction::DeleteSingleSelected => {
            if let Some(d) = state.current_detail() {
                if let Some(entry) = d.clean_entry {
                    state.modal = Modal::ConfirmClean {
                        items: vec![entry],
                        mode: DeleteMode::from(state.config.default_delete_mode),
                        focus_cancel: true,
                    };
                }
            }
            TuiAction::None
        }
        HitAction::DeleteCheckedSelection => open_confirm_for_checked(state),
        HitAction::CycleActivityFilter => {
            state.activity_filter = state.activity_filter.next();
            state.selected_row = 0;
            state.scroll_offset = 0;
            state.clamp_selection();
            TuiAction::None
        }
        HitAction::CycleActivitySort => {
            state.activity_sort = state.activity_sort.next();
            state.selected_row = 0;
            state.scroll_offset = 0;
            state.clamp_selection();
            TuiAction::None
        }
        HitAction::ToggleActivityPause => {
            state.activity_paused = !state.activity_paused;
            TuiAction::SyncActivityFocus
        }
        HitAction::InspectSelectedFolderTasks => inspect_selected_folder_tasks(state),
        HitAction::ClearActivityFolderFocus => {
            state.activity_focus_path = None;
            if state.activity_filter == ActivityFilter::Folder {
                state.activity_filter = ActivityFilter::All;
            }
            state.selected_row = 0;
            state.clamp_selection();
            TuiAction::SyncActivityFocus
        }
        HitAction::CycleDiagFilter => {
            state.diag_filter = state.diag_filter.next();
            state.selected_row = 0;
            state.scroll_offset = 0;
            state.clamp_selection();
            TuiAction::None
        }
        HitAction::RefreshDiagnostics => {
            if !state.is_diag_loading {
                state.is_diag_loading = true;
                TuiAction::RefreshDiagnostics
            } else {
                TuiAction::None
            }
        }
        HitAction::RunQuickBench => start_quick_bench(state),
        HitAction::ToggleHistoryMode => {
            state.history_mode = state.history_mode.toggle();
            state.history_cursor = None;
            maybe_request_timeline(state)
        }
        HitAction::CycleHistorySeries => {
            state.history_series = state.history_series.next();
            TuiAction::None
        }
        HitAction::CycleHistoryZoom => {
            state.history_zoom = state.history_zoom.next();
            state.history_cursor = None;
            TuiAction::None
        }
        HitAction::ToggleHistoryCompareDisk => {
            state.history_compare_disk = !state.history_compare_disk;
            TuiAction::None
        }
        HitAction::ResetHistoryCursor => {
            state.history_cursor = None;
            TuiAction::None
        }
        HitAction::ScrubHistoryChart
        | HitAction::SetMarginPreset(_)
        | HitAction::SaveMarginModal
        | HitAction::SetConfirmDeleteMode(_)
        | HitAction::ConfirmExecuteClean => TuiAction::None,
    }
}

fn maybe_request_timeline_or_sync(state: &mut AppState) -> TuiAction {
    if state.tab == Tab::History && state.history_mode == HistoryMode::Daily30d {
        let act = maybe_request_timeline(state);
        if act != TuiAction::None {
            return act;
        }
    }
    TuiAction::SyncActivityFocus
}

fn maybe_request_timeline(state: &mut AppState) -> TuiAction {
    if state.tab != Tab::History || state.history_mode != HistoryMode::Daily30d {
        return TuiAction::None;
    }
    let Some(target) = state.selected_history_target() else {
        return TuiAction::None;
    };
    if state.folder_timelines.contains_key(&target.key)
        || state.loading_timeline_key.as_deref() == Some(target.key.as_str())
    {
        return TuiAction::None;
    }
    state.loading_timeline_key = Some(target.key.clone());
    let aggregate_paths = if target.is_total {
        state
            .history_targets()
            .into_iter()
            .filter(|t| !t.is_total)
            .take(12)
            .filter_map(|t| t.path.map(|p| (t.label, p)))
            .collect()
    } else {
        Vec::new()
    };
    TuiAction::RequestFolderTimeline {
        key: target.key,
        label: target.label,
        path: target.path,
        aggregate_paths,
    }
}

fn start_quick_bench(state: &mut AppState) -> TuiAction {
    if state.tab != Tab::Diagnostics || state.is_benching {
        return TuiAction::None;
    }
    let Some((mount, is_removable)) = state.selected_bench_target() else {
        return TuiAction::None;
    };
    state.is_benching = true;
    let s = tr(state.lang);
    state.set_toast(format!("{} {}...", s.toast_bench_started, mount));
    TuiAction::StartQuickBench {
        mount,
        is_removable,
    }
}

fn inspect_selected_folder_tasks(state: &mut AppState) -> TuiAction {
    if state.tab != Tab::Activity {
        if let Some(d) = state.current_detail() {
            if !d.path.as_os_str().is_empty() {
                state.activity_focus_path = Some(d.path);
                state.activity_filter = ActivityFilter::Folder;
            }
        }
    }
    switch_tab(state, Tab::Activity);
    TuiAction::SyncActivityFocus
}

fn switch_tab(state: &mut AppState, tab: Tab) {
    if state.tab != tab {
        state.tab = tab;
        state.selected_row = 0;
        state.scroll_offset = 0;
        state.detail_overlay_open = false;
        state.history_cursor = None;
        state.reset_bar_anim();
        state.clamp_selection();
    }
}

fn cycle_theme(state: &mut AppState) -> TuiAction {
    state.theme = state.theme.next();
    state.config.theme = state.theme;
    state.reset_bar_anim();
    let s = tr(state.lang);
    state.set_toast(format!(
        "{} {}.",
        s.toast_theme_changed,
        state.theme.label(state.lang)
    ));
    TuiAction::SaveConfig
}

fn toggle_language(state: &mut AppState) -> TuiAction {
    state.lang = state.lang.toggle();
    state.config.language = state.lang;
    let s = tr(state.lang);
    state.set_toast(s.toast_lang_changed.to_string());
    TuiAction::SaveConfig
}

fn open_confirm_for_checked(state: &mut AppState) -> TuiAction {
    let items = state.selected_cache_items();
    if items.is_empty() {
        let s = tr(state.lang);
        state.set_toast(s.toast_none_checked.to_string());
        return TuiAction::None;
    }
    state.modal = Modal::ConfirmClean {
        items,
        mode: DeleteMode::from(state.config.default_delete_mode),
        focus_cancel: true,
    };
    TuiAction::None
}

fn save_margin_from_modal(state: &mut AppState) -> TuiAction {
    let raw = match &state.modal {
        Modal::MarginSettings { input, .. } => input.clone(),
        _ => return TuiAction::None,
    };
    match parse_margin(&raw) {
        Ok(target) => {
            apply_margin_update(state, target);
            state.modal = Modal::None;
            let s = tr(state.lang);
            state.set_toast(format!(
                "{} {}.",
                s.toast_margin_saved,
                target.display_label()
            ));
            TuiAction::SaveConfig
        }
        Err(e) => {
            if let Modal::MarginSettings { error, .. } = &mut state.modal {
                *error = Some(e.to_string());
            }
            TuiAction::None
        }
    }
}

fn apply_margin_update(state: &mut AppState, target: MarginTarget) {
    state.config.margin = target;
    if let Some(ref mut snap) = state.snapshot {
        let target_bytes = target.target_bytes(snap.disk.total_bytes);
        snap.disk.margin_target = target;
        snap.disk.target_free_bytes = target_bytes;
        snap.disk.deficit_bytes = target_bytes.saturating_sub(snap.disk.free_bytes);
        snap.disk.health = if snap.disk.deficit_bytes == 0 {
            crate::models::MarginHealth::Healthy
        } else if snap.disk.free_bytes >= target_bytes / 2 && snap.disk.free_pct >= 5.0 {
            crate::models::MarginHealth::Warning
        } else {
            crate::models::MarginHealth::Critical
        };
    }
}

fn confirm_execute_clean(state: &mut AppState) -> TuiAction {
    let (items, mode) = match &state.modal {
        Modal::ConfirmClean { items, mode, .. } => (items.clone(), *mode),
        _ => return TuiAction::None,
    };
    state.modal = Modal::None;
    if items.is_empty() || state.is_cleaning {
        return TuiAction::None;
    }
    state.is_cleaning = true;
    TuiAction::StartClean { items, mode }
}
