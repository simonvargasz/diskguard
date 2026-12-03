use crate::activity::render_sparkline;
use crate::cleaner::{CleanReport, DeleteMode};
use crate::history::{render_braille_chart, BrailleSeries};
use crate::i18n::{
    bus_label, category_label, health_label, kind_badge, kind_label, media_label,
    partition_style_label, relation_label, smart_status_label, tr, Language,
};
use crate::models::{
    format_bytes_human, format_rate_human, CacheEntry, CleanMethod, FolderRelation, PartitionDiag,
    PhysicalDiskDiag, ProcessActivity, SmartStatus,
};
use crate::tui::layout::{responsive_modal_rect, split_body, BodyLayout, LayoutMode};
use crate::tui::logo::logo_lines;
use crate::tui::state::{
    AppState, DiagRow, HistoryMode, HistorySeries, HistoryTarget, HitAction, Modal, Tab,
};
use crate::tui::theme::{gradient_bar_spans, gradient_text_spans, ThemePalette};
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

pub fn render(frame: &mut Frame, state: &mut AppState) {
    state.hit_map.clear();
    let area = frame.area();
    state.last_area = area;
    if area.width < 12 || area.height < 6 {
        return;
    }

    let pal = state.palette();
    frame.render_widget(Block::default().style(Style::default().bg(pal.bg_root)), area);

    let mode = LayoutMode::from_area(area);
    let banner_h: u16 = if mode == LayoutMode::Compact { 4 } else { 5 };
    let sim_h: u16 = if area.height < 16 { 1 } else { 2 };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(banner_h),
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(sim_h),
            Constraint::Length(1),
        ])
        .split(area);

    let body_layout = split_body(chunks[3], mode);
    let is_list_only =
        matches!(body_layout, BodyLayout::ListOnly { .. }) && state.tab != Tab::History;

    render_header(frame, chunks[0], state, &pal, mode);
    render_disk_banner(frame, chunks[1], state, &pal, mode);
    render_tabs(frame, chunks[2], state, &pal, mode, is_list_only);
    if state.tab == Tab::History {
        render_history_full_view(frame, chunks[3], state, &pal, mode);
    } else {
        render_body(frame, body_layout, state, &pal, mode);
    }
    render_simulator_bar(frame, chunks[4], state, &pal, mode);
    render_footer(frame, chunks[5], state, &pal, mode);

    if matches!(state.modal, Modal::None)
        && state.detail_overlay_open
        && is_list_only
        && state.tab != Tab::History
    {
        render_detail_overlay(frame, area, state, &pal);
    }

    let lang = state.lang;
    let shimmer = state.shimmer_phase();
    match &state.modal {
        Modal::None => {}
        Modal::MarginSettings { input, error } => render_margin_modal(
            frame,
            area,
            lang,
            &pal,
            input.clone(),
            error.clone(),
            &mut state.hit_map,
        ),
        Modal::ConfirmClean {
            items,
            mode: del_mode,
            focus_cancel,
        } => render_confirm_modal(
            frame,
            area,
            lang,
            &pal,
            items.clone(),
            *del_mode,
            *focus_cancel,
            &mut state.hit_map,
        ),
        Modal::Help => render_help_modal(frame, area, lang, &pal, shimmer, &mut state.hit_map),
        Modal::CleanResult { report } => {
            render_result_modal(frame, area, lang, &pal, report.clone(), &mut state.hit_map)
        }
    }
}

fn push_hit(hit_map: &mut Vec<(Rect, HitAction)>, rect: Rect, bounds: Rect, action: HitAction) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    let clipped = rect.intersection(bounds);
    if clipped.width > 0 && clipped.height > 0 {
        hit_map.push((clipped, action));
    }
}

#[allow(clippy::too_many_arguments)]
fn add_hit_button<'a>(
    spans: &mut Vec<Span<'a>>,
    hit_map: &mut Vec<(Rect, HitAction)>,
    cur_x: &mut u16,
    y: u16,
    bounds: Rect,
    label: String,
    style: Style,
    action: HitAction,
) {
    let w = label.chars().count() as u16;
    if w == 0 || *cur_x >= bounds.right() {
        return;
    }
    let avail = bounds.right().saturating_sub(*cur_x);
    let clipped_label = if w > avail {
        truncate_str(&label, avail as usize)
    } else {
        label
    };
    let cw = clipped_label.chars().count() as u16;
    if cw > 0 {
        push_hit(
            hit_map,
            Rect {
                x: *cur_x,
                y,
                width: cw,
                height: 1,
            },
            bounds,
            action,
        );
        *cur_x = cur_x.saturating_add(cw);
        spans.push(Span::styled(clipped_label, style));
    }
}

fn render_header(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let s = tr(state.lang);
    let theme_lbl = if matches!(mode, LayoutMode::Compact) {
        format!(" {} ", s.btn_theme_prefix)
    } else {
        format!(
            " {} {} ",
            s.btn_theme_prefix,
            state.theme.label(state.lang)
        )
    };
    let lang_short = if state.lang == Language::En {
        " EN "
    } else {
        " ES "
    };

    let right_buttons: Vec<(String, Style, HitAction)> = match mode {
        LayoutMode::Wide | LayoutMode::Medium => vec![
            (
                s.btn_scan.to_string(),
                pal.button_style(pal.bg_button),
                HitAction::Rescan,
            ),
            (
                s.btn_margin.to_string(),
                pal.button_style(pal.bg_button),
                HitAction::OpenMarginModal,
            ),
            (
                theme_lbl,
                pal.button_style(pal.bg_button_primary),
                HitAction::CycleTheme,
            ),
            (
                s.btn_lang.to_string(),
                pal.button_style(pal.bg_button_accent),
                HitAction::ToggleLanguage,
            ),
            (
                s.btn_help.to_string(),
                pal.button_style(pal.bg_button),
                HitAction::OpenHelpModal,
            ),
            (
                s.btn_quit.to_string(),
                pal.button_style(pal.bg_button_danger),
                HitAction::Quit,
            ),
        ],
        LayoutMode::Half => vec![
            (
                " ↻ ".to_string(),
                pal.button_style(pal.bg_button),
                HitAction::Rescan,
            ),
            (
                " ≡ ".to_string(),
                pal.button_style(pal.bg_button),
                HitAction::OpenMarginModal,
            ),
            (
                theme_lbl,
                pal.button_style(pal.bg_button_primary),
                HitAction::CycleTheme,
            ),
            (
                lang_short.to_string(),
                pal.button_style(pal.bg_button_accent),
                HitAction::ToggleLanguage,
            ),
            (
                " ? ".to_string(),
                pal.button_style(pal.bg_button),
                HitAction::OpenHelpModal,
            ),
            (
                " × ".to_string(),
                pal.button_style(pal.bg_button_danger),
                HitAction::Quit,
            ),
        ],
        LayoutMode::Compact => vec![
            (
                " ↻ ".to_string(),
                pal.button_style(pal.bg_button),
                HitAction::Rescan,
            ),
            (
                " ≡ ".to_string(),
                pal.button_style(pal.bg_button),
                HitAction::OpenMarginModal,
            ),
            (
                theme_lbl,
                pal.button_style(pal.bg_button_primary),
                HitAction::CycleTheme,
            ),
            (
                lang_short.to_string(),
                pal.button_style(pal.bg_button_accent),
                HitAction::ToggleLanguage,
            ),
            (
                " ? ".to_string(),
                pal.button_style(pal.bg_button),
                HitAction::OpenHelpModal,
            ),
            (
                " × ".to_string(),
                pal.button_style(pal.bg_button_danger),
                HitAction::Quit,
            ),
        ],
    };

    let right_width: u16 = right_buttons
        .iter()
        .map(|(lbl, _, _)| lbl.chars().count() as u16 + 1)
        .sum();

    let title_core = if mode == LayoutMode::Compact {
        " ◈ DiskGuard".to_string()
    } else if state.is_scanning {
        format!(
            " ◈ DiskGuard v0.2  {} {}",
            state.spinner_char(),
            state.scan_status_msg
        )
    } else if state.is_cleaning {
        format!(
            " ◈ DiskGuard v0.2  {} {}",
            state.spinner_char(),
            s.deleting
        )
    } else if let Some(ref snap) = state.snapshot {
        format!(
            " ◈ DiskGuard v0.2  ·  {} {:.1}s",
            s.scanned_in,
            snap.scan_duration_ms as f64 / 1000.0
        )
    } else {
        " ◈ DiskGuard v0.2".to_string()
    };

    let avail_left = area.width.saturating_sub(right_width) as usize;
    let left_trimmed = truncate_str(&title_core, avail_left);
    let left_len = left_trimmed.chars().count() as u16;
    let pad = area.width.saturating_sub(left_len + right_width) as usize;

    let mut spans = gradient_text_spans(
        &left_trimmed,
        pal.grad_logo,
        Some(pal.bg_panel),
        true,
        state.shimmer_phase(),
        pal.fg_on_accent,
    );
    if pad > 0 {
        spans.push(Span::styled(" ".repeat(pad), Style::default().bg(pal.bg_panel)));
    }

    let mut cur_x = area.x + area.width.saturating_sub(right_width);
    for (lbl, st, act) in right_buttons {
        if cur_x < area.right() {
            spans.push(Span::styled(" ", Style::default().bg(pal.bg_panel)));
            cur_x = cur_x.saturating_add(1);
        }
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            lbl,
            st,
            act,
        );
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(pal.bg_panel)),
        area,
    );
}

fn render_disk_banner(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let s = tr(state.lang);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_active))
        .style(Style::default().bg(pal.bg_root));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 2 || inner.width < 16 {
        return;
    }

    let Some(disk) = state.active_disk().cloned() else {
        frame.render_widget(
            Paragraph::new(s.detecting_disks).style(pal.muted_style()),
            inner,
        );
        return;
    };

    let mut row0_spans = vec![Span::raw(" ")];
    let mut cur_x = inner.x + 1;

    for (idx, d) in state.disks.iter().enumerate() {
        let active = d.mount == disk.mount;
        let lbl = format!(" {} ", d.mount);
        let st = if active {
            pal.button_style(pal.bg_button_primary)
        } else {
            pal.button_style(pal.bg_button)
        };
        add_hit_button(
            &mut row0_spans,
            &mut state.hit_map,
            &mut cur_x,
            inner.y,
            inner,
            lbl,
            st,
            HitAction::SelectDisk(idx),
        );
        if cur_x < inner.right() {
            row0_spans.push(Span::raw(" "));
            cur_x = cur_x.saturating_add(1);
        }
    }

    let ssd = disk.ssd_model.as_deref().unwrap_or("Disk");
    let full_summary = if mode == LayoutMode::Compact || mode == LayoutMode::Half {
        format!(
            "{} ({}) · {} / {} ({:.1}%)",
            ssd,
            disk.file_system,
            format_bytes_human(disk.free_bytes),
            format_bytes_human(disk.total_bytes),
            disk.free_pct
        )
    } else {
        format!(
            "{} ({})  │  {}: {} / {} ({:.1}%)  │  {}: {} ({:.1}%)",
            ssd,
            disk.file_system,
            s.used_lbl,
            format_bytes_human(disk.used_bytes),
            format_bytes_human(disk.total_bytes),
            disk.used_pct,
            s.free_lbl,
            format_bytes_human(disk.free_bytes),
            disk.free_pct
        )
    };
    let rem_summary = inner.right().saturating_sub(cur_x) as usize;
    row0_spans.push(Span::styled(
        truncate_str(&full_summary, rem_summary),
        Style::default().fg(pal.fg_primary),
    ));

    let meta_label = if mode == LayoutMode::Compact {
        format!(
            " {}: {} ({:.0}%)",
            s.target_lbl,
            disk.margin_target.display_label(),
            disk.free_pct
        )
    } else {
        format!(
            "  {}: {} ({})",
            s.target_lbl,
            disk.margin_target.display_label(),
            format_bytes_human(disk.target_free_bytes)
        )
    };
    let bar_width = (inner.width as usize)
        .saturating_sub(meta_label.chars().count() + 4)
        .max(8);

    let factor = state.bar_anim_factor() as f64;
    let raw_used_cells = ((disk.used_pct / 100.0) * bar_width as f64).round();
    let used_cells = (raw_used_cells * factor).round() as usize;

    let target_used_pct = if disk.total_bytes > 0 {
        100.0 - ((disk.target_free_bytes as f64 / disk.total_bytes as f64) * 100.0)
    } else {
        85.0
    };
    let marker_idx = ((target_used_pct / 100.0) * bar_width as f64)
        .round()
        .clamp(0.0, (bar_width.saturating_sub(1)) as f64) as usize;

    let mut bar_spans = vec![Span::styled(" [", pal.muted_style())];
    bar_spans.extend(gradient_bar_spans(
        bar_width,
        used_cells,
        Some(marker_idx),
        pal.health_gradient(disk.health),
        pal.border_dim,
        pal.fg_on_accent,
        state.shimmer_phase(),
        pal.fg_on_accent,
    ));
    bar_spans.push(Span::styled("]", pal.muted_style()));
    bar_spans.push(Span::styled(
        truncate_str(&meta_label, inner.width as usize),
        Style::default().fg(pal.accent_primary),
    ));

    let mut banner_lines = vec![Line::from(row0_spans), Line::from(bar_spans)];

    if inner.height >= 3 {
        let mut row2_spans = vec![Span::raw(" ")];
        let mut r2_x = inner.x + 1;
        let hc = pal.health_color(disk.health);

        let margin_msg = if disk.deficit_bytes == 0 {
            let surplus = disk.free_bytes.saturating_sub(disk.target_free_bytes);
            format!("{} (+{})  ", s.within_margin, format_bytes_human(surplus))
        } else {
            format!(
                "{} (-{})  ",
                s.below_margin,
                format_bytes_human(disk.deficit_bytes)
            )
        };
        let msg_color = if disk.deficit_bytes == 0 {
            pal.health_ok
        } else {
            hc
        };
        let avail_msg = inner.right().saturating_sub(r2_x) as usize;
        let trimmed_msg = truncate_str(&margin_msg, avail_msg);
        r2_x = r2_x.saturating_add(trimmed_msg.chars().count() as u16);
        row2_spans.push(Span::styled(
            trimmed_msg,
            Style::default().fg(msg_color).add_modifier(Modifier::BOLD),
        ));

        if let Some(ref snap) = state.snapshot {
            let btn_w = s.btn_view_caches.chars().count() as u16 + 2;
            if mode != LayoutMode::Compact && inner.right().saturating_sub(r2_x) > btn_w + 14 {
                let extra = format!(
                    "{}: {} · {}: {}",
                    s.kind_cache,
                    format_bytes_human(snap.caches_total_bytes),
                    s.kind_trash,
                    format_bytes_human(snap.trash_total_bytes)
                );
                let max_extra = inner.right().saturating_sub(r2_x + btn_w) as usize;
                let extra_trimmed = truncate_str(&extra, max_extra);
                r2_x = r2_x.saturating_add(extra_trimmed.chars().count() as u16);
                row2_spans.push(Span::styled(extra_trimmed, pal.muted_style()));
                row2_spans.push(Span::raw("  "));
                r2_x = r2_x.saturating_add(2);
            }
            if inner.right().saturating_sub(r2_x) >= s.btn_view_caches.chars().count() as u16 {
                add_hit_button(
                    &mut row2_spans,
                    &mut state.hit_map,
                    &mut r2_x,
                    inner.y + 2,
                    inner,
                    s.btn_view_caches.to_string(),
                    pal.button_style(pal.bg_button),
                    HitAction::GoToCaches,
                );
            }
        }
        banner_lines.push(Line::from(row2_spans));
    }

    frame.render_widget(Paragraph::new(banner_lines), inner);
}

fn render_tabs(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
    show_detail_btn: bool,
) {
    let lang = state.lang;
    let s = tr(lang);
    let mut spans = vec![Span::raw(" ")];
    let mut cur_x = area.x + 1;

    let detail_w = if show_detail_btn {
        s.btn_detail.chars().count() as u16 + 2
    } else {
        0
    };
    let tabs_bounds = Rect {
        width: area.width.saturating_sub(detail_w),
        ..area
    };

    for tab in Tab::ALL {
        let active = state.tab == tab;
        let lbl = if tabs_bounds.width < 66 {
            tab.micro_label(lang).to_string()
        } else if mode.is_tight() || tabs_bounds.width < 106 {
            format!(" {} ", tab.short_label(lang))
        } else {
            format!(" {} ", tab.label(lang))
        };
        let st = if active {
            Style::default()
                .bg(pal.bg_button_primary)
                .fg(pal.fg_on_accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().bg(pal.bg_panel).fg(pal.fg_muted)
        };
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            tabs_bounds,
            lbl,
            st,
            HitAction::SelectTab(tab),
        );
        if cur_x < tabs_bounds.right() {
            spans.push(Span::raw(" "));
            cur_x = cur_x.saturating_add(1);
        }
    }

    if show_detail_btn && area.width > s.btn_detail.chars().count() as u16 + 4 {
        let btn_len = s.btn_detail.chars().count() as u16;
        let target_x = area.right().saturating_sub(btn_len + 1);
        if target_x > cur_x {
            let pad = (target_x - cur_x) as usize;
            spans.push(Span::raw(" ".repeat(pad)));
            cur_x = target_x;
        }
        let st = if state.detail_overlay_open {
            pal.button_style(pal.bg_button_primary)
        } else {
            pal.button_style(pal.bg_button)
        };
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            s.btn_detail.to_string(),
            st,
            HitAction::ToggleDetailOverlay,
        );
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_body(
    frame: &mut Frame,
    body_layout: BodyLayout,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    match body_layout {
        BodyLayout::SideBySide { list, detail } | BodyLayout::Stacked { list, detail } => {
            render_left_pane(frame, list, state, pal, mode);
            render_detail_pane(frame, detail, state, pal);
        }
        BodyLayout::ListOnly { list } => {
            render_left_pane(frame, list, state, pal, mode);
        }
    }
}

fn render_left_pane(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .style(Style::default().bg(pal.bg_root))
        .title(Span::styled(
            format!(" {} ", state.tab.label(state.lang)),
            pal.title_style(),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width < 8 || inner.height < 3 {
        return;
    }

    if state.snapshot.is_none() && !matches!(state.tab, Tab::Activity | Tab::Diagnostics) {
        render_loading_splash(frame, inner, state, pal);
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(2)])
        .split(inner);

    render_toolbar(frame, chunks[0], state, pal, mode);
    state.list_viewport_height = chunks[1].height.saturating_sub(1).max(1) as usize;
    state.clamp_selection();

    match state.tab {
        Tab::Overview => render_overview_list(frame, chunks[1], state, pal, mode),
        Tab::Apps => render_apps_list(frame, chunks[1], state, pal),
        Tab::Caches => render_caches_list(frame, chunks[1], state, pal),
        Tab::Explorer => render_explorer_list(frame, chunks[1], state, pal),
        Tab::Activity => render_activity_view(frame, chunks[1], state, pal, mode),
        Tab::Diagnostics => render_diagnostics_view(frame, chunks[1], state, pal, mode),
        Tab::History => {}
    }
}

fn render_loading_splash(frame: &mut Frame, inner: Rect, state: &AppState, pal: &ThemePalette) {
    let s = tr(state.lang);
    let shimmer = state.shimmer_phase();
    let mut lines: Vec<Line> = Vec::new();

    if inner.width >= 94 && inner.height >= 12 {
        let top_pad = inner.height.saturating_sub(11) / 2;
        for _ in 0..top_pad {
            lines.push(Line::from(""));
        }
        lines.extend(logo_lines(false, pal, None, shimmer));
        lines.push(Line::from(""));
    } else if inner.width >= 27 && inner.height >= 7 {
        let top_pad = inner.height.saturating_sub(6) / 2;
        for _ in 0..top_pad {
            lines.push(Line::from(""));
        }
        lines.extend(logo_lines(true, pal, None, shimmer));
        lines.push(Line::from(""));
    } else {
        lines.push(Line::from(gradient_text_spans(
            "◈ DISKGUARD",
            pal.grad_logo,
            None,
            true,
            shimmer,
            pal.fg_on_accent,
        )));
    }

    let status_line = if state.is_scanning {
        format!("{} {}  ·  {}", state.spinner_char(), s.scanning_bg, state.scan_status_msg)
    } else {
        s.no_data_hint.to_string()
    };
    let status_max = inner.width.saturating_sub(4).max(8) as usize;
    lines.push(Line::from(Span::styled(
        truncate_str(&status_line, status_max),
        Style::default()
            .fg(pal.accent_primary)
            .add_modifier(Modifier::BOLD),
    )));

    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), inner);
}

fn render_toolbar(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let lang = state.lang;
    let s = tr(lang);
    let mut spans = vec![Span::raw(" ")];
    let mut cur_x = area.x + 1;

    match state.tab {
        Tab::Overview => {
            if let Some(ref snap) = state.snapshot {
                let text = if mode.is_tight() {
                    format!(
                        "{}: {} · {}: {}",
                        s.programs_word,
                        format_bytes_human(snap.apps_total_bytes),
                        s.caches_word,
                        format_bytes_human(snap.caches_total_bytes)
                    )
                } else {
                    format!(
                        "Buckets: {}  ·  {}: {}  ·  {}: {}",
                        format_bytes_human(snap.scan_total_bytes),
                        s.programs_word,
                        format_bytes_human(snap.apps_total_bytes),
                        s.caches_word,
                        format_bytes_human(snap.caches_total_bytes)
                    )
                };
                spans.push(Span::styled(
                    truncate_str(&text, area.width.saturating_sub(2) as usize),
                    Style::default().fg(pal.accent_primary),
                ));
            }
        }
        Tab::Apps => {
            let (apps_count, apps_sum) = {
                let apps = state.filtered_apps();
                (apps.len(), apps.iter().map(|a| a.bytes).sum::<u64>())
            };
            let search_focused = state.search_focused;
            let search_query = state.search_query.clone();
            add_hit_button(
                &mut spans,
                &mut state.hit_map,
                &mut cur_x,
                area.y,
                area,
                format!(" {} ", state.sort_by.label(lang)),
                pal.button_style(pal.bg_button),
                HitAction::ToggleSort,
            );
            if cur_x < area.right() {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
            }
            render_search_chip(
                &mut spans,
                &mut state.hit_map,
                &mut cur_x,
                area.y,
                area,
                pal,
                lang,
                search_focused,
                &search_query,
            );
            let info = format!(
                "  {} {} · {}: {}",
                apps_count,
                s.items_word,
                s.sum_word,
                format_bytes_human(apps_sum)
            );
            let rem = area.right().saturating_sub(cur_x) as usize;
            if rem >= 12 {
                spans.push(Span::styled(truncate_str(&info, rem), pal.muted_style()));
            }
        }
        Tab::Caches => {
            let search_focused = state.search_focused;
            let search_query = state.search_query.clone();
            let kind_lbl = if mode == LayoutMode::Compact {
                format!(" {} ", state.kind_filter.label(lang))
            } else {
                format!(" {}: {} ", s.filter_kind_prefix, state.kind_filter.label(lang))
            };
            add_hit_button(
                &mut spans,
                &mut state.hit_map,
                &mut cur_x,
                area.y,
                area,
                kind_lbl,
                pal.button_style(pal.bg_button),
                HitAction::CycleKindFilter,
            );
            if cur_x < area.right() {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
            }
            add_hit_button(
                &mut spans,
                &mut state.hit_map,
                &mut cur_x,
                area.y,
                area,
                format!(" {} ", state.sort_by.label(lang)),
                pal.button_style(pal.bg_button),
                HitAction::ToggleSort,
            );
            if cur_x < area.right() && mode != LayoutMode::Compact {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
                add_hit_button(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    s.btn_uncheck.to_string(),
                    pal.button_style(pal.bg_button),
                    HitAction::ClearSelection,
                );
            }
            if cur_x < area.right() {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
                render_search_chip(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    pal,
                    lang,
                    search_focused,
                    &search_query,
                );
            }
        }
        Tab::Explorer => {
            let search_focused = state.search_focused;
            let search_query = state.search_query.clone();
            let presets: &[(u64, &str)] = if mode == LayoutMode::Compact {
                &[(100, "100M"), (1024, "1G"), (5120, "5G")]
            } else {
                &[(100, "100M"), (500, "500M"), (1024, "1G"), (5120, "5G")]
            };
            for (mb, lbl) in presets {
                let active = state.min_mb_filter == *mb;
                let st = if active {
                    pal.button_style(pal.bg_button_primary)
                } else {
                    pal.button_style(pal.bg_button)
                };
                add_hit_button(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    format!(" ≥{} ", lbl),
                    st,
                    HitAction::SetMinMb(*mb),
                );
                if cur_x < area.right() {
                    spans.push(Span::raw(" "));
                    cur_x = cur_x.saturating_add(1);
                }
            }
            if mode != LayoutMode::Compact && cur_x < area.right() {
                add_hit_button(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    format!(" {} ", state.sort_by.label(lang)),
                    pal.button_style(pal.bg_button),
                    HitAction::ToggleSort,
                );
                if cur_x < area.right() {
                    spans.push(Span::raw(" "));
                    cur_x = cur_x.saturating_add(1);
                }
            }
            render_search_chip(
                &mut spans,
                &mut state.hit_map,
                &mut cur_x,
                area.y,
                area,
                pal,
                lang,
                search_focused,
                &search_query,
            );
        }
        Tab::Activity => {
            let search_focused = state.search_focused;
            let search_query = state.search_query.clone();
            let focus_chip_label = state.activity_focus_path.as_ref().map(|p| {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Folder");
                format!(" {} × ", truncate_str(name, 14))
            });
            add_hit_button(
                &mut spans,
                &mut state.hit_map,
                &mut cur_x,
                area.y,
                area,
                format!(" {}: {} ", s.filter_kind_prefix, state.activity_filter.label(lang)),
                pal.button_style(pal.bg_button),
                HitAction::CycleActivityFilter,
            );
            if cur_x < area.right() && mode != LayoutMode::Compact {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
                add_hit_button(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    format!(" {} ", state.activity_sort.label(lang)),
                    pal.button_style(pal.bg_button),
                    HitAction::CycleActivitySort,
                );
            }
            if cur_x < area.right() {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
                let pause_lbl = if state.activity_paused {
                    s.btn_resume
                } else {
                    s.btn_pause
                };
                let pause_st = if state.activity_paused {
                    pal.button_style(pal.bg_button_primary)
                } else {
                    pal.button_style(pal.bg_button)
                };
                add_hit_button(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    pause_lbl.into(),
                    pause_st,
                    HitAction::ToggleActivityPause,
                );
            }
            if let Some(flbl) = focus_chip_label {
                if cur_x < area.right() && mode != LayoutMode::Compact {
                    spans.push(Span::raw(" "));
                    cur_x = cur_x.saturating_add(1);
                    add_hit_button(
                        &mut spans,
                        &mut state.hit_map,
                        &mut cur_x,
                        area.y,
                        area,
                        flbl,
                        pal.button_style(pal.bg_button_accent),
                        HitAction::ClearActivityFolderFocus,
                    );
                }
            }
            if cur_x < area.right() {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
                render_search_chip(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    pal,
                    lang,
                    search_focused,
                    &search_query,
                );
            }
        }
        Tab::Diagnostics => {
            let search_focused = state.search_focused;
            let search_query = state.search_query.clone();
            add_hit_button(
                &mut spans,
                &mut state.hit_map,
                &mut cur_x,
                area.y,
                area,
                format!(" {}: {} ", s.filter_kind_prefix, state.diag_filter.label(lang)),
                pal.button_style(pal.bg_button),
                HitAction::CycleDiagFilter,
            );
            if cur_x < area.right() {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
                add_hit_button(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    s.btn_refresh_diag.into(),
                    if state.is_diag_loading {
                        pal.muted_style()
                    } else {
                        pal.button_style(pal.bg_button_primary)
                    },
                    HitAction::RefreshDiagnostics,
                );
            }
            if cur_x < area.right() && mode != LayoutMode::Compact {
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(1);
                render_search_chip(
                    &mut spans,
                    &mut state.hit_map,
                    &mut cur_x,
                    area.y,
                    area,
                    pal,
                    lang,
                    search_focused,
                    &search_query,
                );
            }
            if let Some(ref diag) = state.diagnostics {
                let rem = area.right().saturating_sub(cur_x);
                if rem >= 14 {
                    let counts = if rem < 28 {
                        format!(" D:{} P:{} USB:{}", diag.disk_count, diag.partition_count, diag.usb_count)
                    } else {
                        format!(
                            "  Disks: {} · Partitions: {} · USB: {}",
                            diag.disk_count, diag.partition_count, diag.usb_count
                        )
                    };
                    spans.push(Span::styled(
                        truncate_str(&counts, rem as usize),
                        pal.muted_style(),
                    ));
                }
            }
        }
        Tab::History => {}
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

#[allow(clippy::too_many_arguments)]
fn render_search_chip<'a>(
    spans: &mut Vec<Span<'a>>,
    hit_map: &mut Vec<(Rect, HitAction)>,
    cur_x: &mut u16,
    y: u16,
    bounds: Rect,
    pal: &ThemePalette,
    lang: Language,
    search_focused: bool,
    search_query: &str,
) {
    let s = tr(lang);
    let label = if search_focused {
        format!(" / {}_ ", search_query)
    } else if search_query.is_empty() {
        s.search_idle.to_string()
    } else {
        format!(" / {} ", search_query)
    };
    let st = if search_focused {
        pal.button_style(pal.bg_button_primary)
    } else {
        pal.button_style(pal.bg_button)
    };
    add_hit_button(
        spans,
        hit_map,
        cur_x,
        y,
        bounds,
        label,
        st,
        HitAction::FocusSearch,
    );
    if !search_query.is_empty() && *cur_x < bounds.right() {
        add_hit_button(
            spans,
            hit_map,
            cur_x,
            y,
            bounds,
            "×".into(),
            pal.button_style(pal.bg_button_danger),
            HitAction::ClearSearch,
        );
    }
}

fn render_overview_list(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let lang = state.lang;
    let s = tr(lang);
    let shimmer = state.shimmer_phase();
    let factor = state.bar_anim_factor() as f64;

    let mut list_area = area;
    if mode == LayoutMode::Wide && area.height >= 13 && area.width >= 60 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(4), Constraint::Min(4)])
            .split(area);
        let hero_area = split[0];
        list_area = split[1];

        let mut hero_lines: Vec<Line> = logo_lines(true, pal, Some(pal.bg_panel), shimmer)
            .into_iter()
            .map(|mut l| {
                l.spans.insert(0, Span::styled("  ", Style::default().bg(pal.bg_panel)));
                l
            })
            .collect();
        if let Some(ref snap) = state.snapshot {
            let stats = format!(
                "   {} · {:.1}s · {} {} · {} {}",
                snap.disk.mount,
                snap.scan_duration_ms as f64 / 1000.0,
                snap.apps.len(),
                s.programs_word,
                snap.caches.len(),
                s.caches_word
            );
            for (idx, line) in hero_lines.iter_mut().enumerate() {
                if idx == 1 {
                    line.spans.push(Span::styled(
                        truncate_str(&stats, hero_area.width.saturating_sub(29) as usize),
                        pal.muted_style().bg(pal.bg_panel),
                    ));
                }
            }
        }
        frame.render_widget(
            Paragraph::new(hero_lines).style(Style::default().bg(pal.bg_panel)),
            hero_area,
        );
    }

    state.list_viewport_height = list_area.height.saturating_sub(1).max(1) as usize;
    state.clamp_selection();

    let Some(ref snap) = state.snapshot else {
        return;
    };
    let cats = &snap.categories;
    let bar_w: usize = if list_area.width >= 70 {
        18
    } else if list_area.width >= 52 {
        12
    } else {
        8
    };
    let show_count = list_area.width >= 56;
    let cat_col_w: usize = if list_area.width >= 60 { 16 } else { 11 };

    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        truncate_str(s.hdr_overview, list_area.width as usize),
        pal.muted_style(),
    ))];

    let max_bytes = cats.first().map(|c| c.bytes).unwrap_or(1).max(1);
    let vh = list_area.height.saturating_sub(1) as usize;
    let start = state.scroll_offset.min(cats.len());
    let end = (start + vh).min(cats.len());

    for (rel_idx, cat) in cats[start..end].iter().enumerate() {
        let abs_idx = start + rel_idx;
        let y = list_area.y + 1 + rel_idx as u16;
        let selected = abs_idx == state.selected_row;
        let row_st = if selected {
            pal.selected_row_style()
        } else {
            Style::default().fg(pal.fg_primary)
        };

        let raw_filled = ((cat.bytes as f64 / max_bytes as f64) * bar_w as f64)
            .clamp(1.0, bar_w as f64);
        let filled = ((raw_filled * factor).round() as usize).clamp(1, bar_w);
        let col = pal.category_color(cat.category);

        push_hit(
            &mut state.hit_map,
            Rect {
                x: list_area.x,
                y,
                width: list_area.width,
                height: 1,
            },
            list_area,
            HitAction::SelectRow(abs_idx),
        );

        let mut row_spans = vec![
            Span::styled(
                format!(
                    "  {:<width$} ",
                    truncate_str(category_label(lang, cat.category), cat_col_w),
                    width = cat_col_w
                ),
                row_st,
            ),
            Span::styled(format!("{:>9} ", format_bytes_human(cat.bytes)), row_st),
            Span::styled(format!("{:>5.1}% ", cat.pct_of_disk), row_st),
        ];
        row_spans.extend(gradient_bar_spans(
            bar_w,
            filled,
            None,
            [col, pal.accent_primary, pal.accent_secondary],
            pal.border_dim,
            pal.fg_on_accent,
            shimmer,
            pal.fg_on_accent,
        ));
        if show_count {
            row_spans.push(Span::styled(
                format!(" ({} {})", cat.item_count, s.items_word),
                pal.muted_style(),
            ));
        }

        lines.push(Line::from(row_spans));
    }

    frame.render_widget(Paragraph::new(lines), list_area);
}

fn render_apps_list(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
) {
    let s = tr(state.lang);
    let shimmer = state.shimmer_phase();
    let factor = state.bar_anim_factor() as f64;
    let bar_w: usize = if area.width >= 66 {
        10
    } else if area.width >= 48 {
        6
    } else {
        0
    };
    let source_w: usize = if area.width >= 76 {
        16
    } else if area.width >= 56 {
        10
    } else {
        0
    };
    let fixed_w = 2 + 10 + (if bar_w > 0 { bar_w + 2 } else { 0 }) + (if source_w > 0 { source_w + 2 } else { 0 });
    let name_col = (area.width as usize).saturating_sub(fixed_w).max(10);

    let mut local_hits: Vec<(Rect, HitAction)> = Vec::new();
    let lines = {
        let apps = state.filtered_apps();
        let max_bytes = apps.iter().map(|a| a.bytes).max().unwrap_or(1).max(1);

        let mut lines = vec![Line::from(Span::styled(
            truncate_str(s.hdr_apps, area.width as usize),
            pal.muted_style(),
        ))];

        let vh = area.height.saturating_sub(1) as usize;
        let start = state.scroll_offset.min(apps.len());
        let end = (start + vh).min(apps.len());

        for (rel_idx, a) in apps[start..end].iter().enumerate() {
            let abs_idx = start + rel_idx;
            let y = area.y + 1 + rel_idx as u16;
            let selected = abs_idx == state.selected_row;
            let row_st = if selected {
                pal.selected_row_style()
            } else {
                Style::default().fg(pal.fg_primary)
            };

            local_hits.push((
                Rect {
                    x: area.x,
                    y,
                    width: area.width,
                    height: 1,
                },
                HitAction::SelectRow(abs_idx),
            ));

            let mut row_spans = vec![Span::styled(
                format!("  {:>9} ", format_bytes_human(a.bytes)),
                row_st,
            )];
            if bar_w > 0 {
                let raw_filled =
                    ((a.bytes as f64 / max_bytes as f64) * bar_w as f64).clamp(1.0, bar_w as f64);
                let filled = ((raw_filled * factor).round() as usize).clamp(1, bar_w);
                let col = pal.category_color(a.category);
                row_spans.extend(gradient_bar_spans(
                    bar_w,
                    filled,
                    None,
                    [col, pal.accent_primary, pal.accent_secondary],
                    pal.border_dim,
                    pal.fg_on_accent,
                    shimmer,
                    pal.fg_on_accent,
                ));
                row_spans.push(Span::raw(" "));
            }
            if source_w > 0 {
                row_spans.push(Span::styled(
                    format!(
                        " {:<w$} ",
                        truncate_str(&a.source, source_w),
                        w = source_w
                    ),
                    if selected { row_st } else { pal.muted_style() },
                ));
            }
            row_spans.push(Span::styled(
                truncate_str(&a.name, name_col),
                if a.is_unmanifested {
                    Style::default().fg(pal.warn).add_modifier(if selected {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    })
                } else {
                    row_st
                },
            ));
            lines.push(Line::from(row_spans));
        }
        lines
    };
    for (r, act) in local_hits {
        push_hit(&mut state.hit_map, r, area, act);
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_caches_list(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
) {
    let lang = state.lang;
    let s = tr(lang);
    let shimmer = state.shimmer_phase();
    let factor = state.bar_anim_factor() as f64;
    let bar_w: usize = if area.width >= 68 {
        10
    } else if area.width >= 54 {
        6
    } else {
        0
    };
    let badge_w: usize = if area.width >= 44 { 10 } else { 0 };
    let fixed_w = 6 + 10 + (if badge_w > 0 { badge_w + 1 } else { 0 }) + (if bar_w > 0 { bar_w + 2 } else { 0 });
    let name_w = (area.width as usize).saturating_sub(fixed_w).max(10);

    let mut local_hits: Vec<(Rect, HitAction)> = Vec::new();
    let lines = {
        let caches = state.filtered_caches();
        let max_bytes = caches.iter().map(|c| c.bytes).max().unwrap_or(1).max(1);

        let mut lines = vec![Line::from(Span::styled(
            truncate_str(s.hdr_caches, area.width as usize),
            pal.muted_style(),
        ))];

        let vh = area.height.saturating_sub(1) as usize;
        let start = state.scroll_offset.min(caches.len());
        let end = (start + vh).min(caches.len());

        for (rel_idx, c) in caches[start..end].iter().enumerate() {
            let abs_idx = start + rel_idx;
            let y = area.y + 1 + rel_idx as u16;
            let selected = abs_idx == state.selected_row;
            let checked = state.checked_ids.contains(&c.id);
            let actionable = AppState::is_actionable(c);

            let checkbox_str = if !actionable {
                "  [-] "
            } else if checked {
                "  [✓] "
            } else {
                "  [ ] "
            };

            local_hits.push((
                Rect {
                    x: area.x,
                    y,
                    width: 6.min(area.width),
                    height: 1,
                },
                HitAction::ToggleCheckbox(c.id.clone()),
            ));
            if area.width > 6 {
                local_hits.push((
                    Rect {
                        x: area.x + 6,
                        y,
                        width: area.width - 6,
                        height: 1,
                    },
                    HitAction::SelectRow(abs_idx),
                ));
            }

            let row_st = if selected {
                pal.selected_row_style()
            } else {
                Style::default().fg(pal.fg_primary)
            };
            let chk_st = if !actionable {
                pal.muted_style()
            } else if checked {
                Style::default()
                    .fg(pal.health_ok)
                    .add_modifier(Modifier::BOLD)
            } else {
                row_st
            };
            let kc = pal.kind_color(c.kind);

            let mut row_spans = vec![
                Span::styled(checkbox_str, chk_st),
                Span::styled(format!("{:>9} ", format_bytes_human(c.bytes)), row_st),
            ];
            if badge_w > 0 {
                row_spans.push(Span::styled(
                    format!(
                        "{:<w$} ",
                        truncate_str(kind_badge(lang, c.kind), badge_w),
                        w = badge_w
                    ),
                    Style::default().fg(kc),
                ));
            }
            if bar_w > 0 {
                let raw_filled =
                    ((c.bytes as f64 / max_bytes as f64) * bar_w as f64).clamp(0.0, bar_w as f64);
                let filled = ((raw_filled * factor).round() as usize).min(bar_w);
                row_spans.extend(gradient_bar_spans(
                    bar_w,
                    filled,
                    None,
                    [kc, pal.accent_primary, pal.accent_secondary],
                    pal.border_dim,
                    pal.fg_on_accent,
                    shimmer,
                    pal.fg_on_accent,
                ));
                row_spans.push(Span::raw(" "));
            }
            row_spans.push(Span::styled(truncate_str(&c.name, name_w), row_st));

            lines.push(Line::from(row_spans));
        }
        lines
    };
    for (r, act) in local_hits {
        push_hit(&mut state.hit_map, r, area, act);
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_explorer_list(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
) {
    let lang = state.lang;
    let s = tr(lang);
    let shimmer = state.shimmer_phase();
    let factor = state.bar_anim_factor() as f64;
    let bar_w: usize = if area.width >= 66 {
        10
    } else if area.width >= 48 {
        6
    } else {
        0
    };
    let cat_w: usize = if area.width >= 74 {
        14
    } else if area.width >= 54 {
        10
    } else {
        0
    };
    let fixed_w = 2 + 10 + (if bar_w > 0 { bar_w + 2 } else { 0 }) + (if cat_w > 0 { cat_w + 2 } else { 0 });
    let name_w = (area.width as usize).saturating_sub(fixed_w).max(10);

    let mut local_hits: Vec<(Rect, HitAction)> = Vec::new();
    let lines = {
        let items = state.filtered_explorer();
        let max_bytes = items.iter().map(|i| i.bytes).max().unwrap_or(1).max(1);

        let mut lines = vec![Line::from(Span::styled(
            truncate_str(s.hdr_explorer, area.width as usize),
            pal.muted_style(),
        ))];

        let vh = area.height.saturating_sub(1) as usize;
        let start = state.scroll_offset.min(items.len());
        let end = (start + vh).min(items.len());

        for (rel_idx, it) in items[start..end].iter().enumerate() {
            let abs_idx = start + rel_idx;
            let y = area.y + 1 + rel_idx as u16;
            let selected = abs_idx == state.selected_row;
            let row_st = if selected {
                pal.selected_row_style()
            } else {
                Style::default().fg(pal.fg_primary)
            };

            local_hits.push((
                Rect {
                    x: area.x,
                    y,
                    width: area.width,
                    height: 1,
                },
                HitAction::SelectRow(abs_idx),
            ));

            let mut row_spans = vec![Span::styled(
                format!("  {:>9} ", format_bytes_human(it.bytes)),
                row_st,
            )];
            if bar_w > 0 {
                let raw_filled = ((it.bytes as f64 / max_bytes as f64) * bar_w as f64)
                    .clamp(1.0, bar_w as f64);
                let filled = ((raw_filled * factor).round() as usize).clamp(1, bar_w);
                let col = pal.category_color(it.category);
                row_spans.extend(gradient_bar_spans(
                    bar_w,
                    filled,
                    None,
                    [col, pal.accent_primary, pal.accent_secondary],
                    pal.border_dim,
                    pal.fg_on_accent,
                    shimmer,
                    pal.fg_on_accent,
                ));
                row_spans.push(Span::raw(" "));
            }
            if cat_w > 0 {
                row_spans.push(Span::styled(
                    format!(
                        " {:<w$} ",
                        truncate_str(category_label(lang, it.category), cat_w),
                        w = cat_w
                    ),
                    if selected { row_st } else { pal.muted_style() },
                ));
            }
            row_spans.push(Span::styled(truncate_str(&it.name, name_w), row_st));

            lines.push(Line::from(row_spans));
        }
        lines
    };
    for (r, act) in local_hits {
        push_hit(&mut state.hit_map, r, area, act);
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_activity_view(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let lang = state.lang;
    let s = tr(lang);
    let shimmer = state.shimmer_phase();
    let strip_h: u16 = if mode == LayoutMode::Compact || area.height < 8 {
        2
    } else {
        3
    };
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(strip_h), Constraint::Min(3)])
        .split(area);
    let strip_area = split[0];
    let list_area = split[1];

    state.list_viewport_height = list_area.height.saturating_sub(1).max(1) as usize;
    state.clamp_selection();

    // Render live I/O summary + sparkline
    if let Some(ref act) = state.activity {
        let state_badge = if state.activity_paused {
            " [PAUSED]"
        } else {
            ""
        };
        let top_line = Line::from(vec![
            Span::styled(
                format!(" {}: ", s.lbl_write_rate),
                pal.muted_style().bg(pal.bg_panel),
            ),
            Span::styled(
                format_rate_human(act.total_write_bps),
                Style::default()
                    .fg(if act.total_write_bps > 0 {
                        pal.accent_primary
                    } else {
                        pal.fg_primary
                    })
                    .bg(pal.bg_panel)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("   {}: ", s.lbl_read_rate),
                pal.muted_style().bg(pal.bg_panel),
            ),
            Span::styled(
                format_rate_human(act.total_read_bps),
                Style::default()
                    .fg(pal.fg_primary)
                    .bg(pal.bg_panel)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("   {}: {}{}", s.lbl_writers, act.active_writers, state_badge),
                pal.muted_style().bg(pal.bg_panel),
            ),
        ]);

        let write_vals: Vec<u64> = act.history.iter().map(|h| h.write_bps).collect();
        let spark_w = (strip_area.width as usize).saturating_sub(14).max(8);
        let spark = render_sparkline(&write_vals, spark_w);
        let peak = write_vals.iter().copied().max().unwrap_or(0);
        let mut spark_spans = vec![Span::styled(
            " I/O 60s ",
            pal.muted_style().bg(pal.bg_panel),
        )];
        spark_spans.extend(gradient_text_spans(
            &spark,
            pal.grad_logo,
            Some(pal.bg_panel),
            false,
            shimmer,
            pal.fg_on_accent,
        ));
        let rem = strip_area
            .width
            .saturating_sub(9 + spark.chars().count() as u16) as usize;
        if rem >= 10 {
            spark_spans.push(Span::styled(
                truncate_str(&format!(" peak {}", format_rate_human(peak)), rem),
                pal.muted_style().bg(pal.bg_panel),
            ));
        }
        let strip_lines = vec![top_line, Line::from(spark_spans)];
        frame.render_widget(
            Paragraph::new(strip_lines).style(Style::default().bg(pal.bg_panel)),
            strip_area,
        );
    } else {
        frame.render_widget(
            Paragraph::new(s.no_activity_hint).style(pal.muted_style().bg(pal.bg_panel)),
            strip_area,
        );
    }

    if state.activity.is_none() {
        return;
    }

    let w = list_area.width as usize;
    let show_pid = w >= 54;
    let show_read = w >= 66;
    let show_rel = w >= 78;
    let proc_w: usize = if w >= 92 { 22 } else if w >= 68 { 16 } else { 14 };
    let fixed_w = 4
        + (if show_pid { 8 } else { 0 })
        + 12
        + (if show_read { 11 } else { 0 })
        + (if show_rel { 8 } else { 0 })
        + proc_w
        + 2;
    let folder_w = w.saturating_sub(fixed_w);

    let mut local_hits: Vec<(Rect, HitAction)> = Vec::new();
    let lines = {
        let procs = state.filtered_activity();
        let mut lines = vec![Line::from(Span::styled(
            truncate_str(s.hdr_activity, w),
            pal.muted_style(),
        ))];

        let vh = list_area.height.saturating_sub(1) as usize;
        let start = state.scroll_offset.min(procs.len());
        let end = (start + vh).min(procs.len());

        for (rel_idx, p) in procs[start..end].iter().enumerate() {
            let abs_idx = start + rel_idx;
            let y = list_area.y + 1 + rel_idx as u16;
            let selected = abs_idx == state.selected_row;
            let row_st = if selected {
                pal.selected_row_style()
            } else {
                Style::default().fg(pal.fg_primary)
            };

            local_hits.push((
                Rect {
                    x: list_area.x,
                    y,
                    width: list_area.width,
                    height: 1,
                },
                HitAction::SelectRow(abs_idx),
            ));

            let (dot, dot_col) = if p.write_bps > 0 {
                (" ● ", pal.accent_primary)
            } else if p.read_bps > 0 {
                (" ○ ", pal.accent_tertiary)
            } else if p.relation.is_some() {
                (" ◆ ", pal.warn)
            } else {
                (" · ", pal.fg_muted)
            };

            let mut row_spans = vec![Span::styled(dot, Style::default().fg(dot_col))];
            if show_pid {
                row_spans.push(Span::styled(format!("{:<7} ", p.pid), pal.muted_style()));
            }
            let write_col = if p.write_bps > 0 {
                pal.accent_primary
            } else if selected {
                pal.fg_primary
            } else {
                pal.fg_muted
            };
            row_spans.push(Span::styled(
                format!("{:>10}  ", format_rate_human(p.write_bps)),
                Style::default().fg(write_col),
            ));
            if show_read {
                row_spans.push(Span::styled(
                    format!("{:>10} ", format_rate_human(p.read_bps)),
                    if p.read_bps > 0 { row_st } else { pal.muted_style() },
                ));
            }
            if show_rel {
                let rel_str = p.relation.map(|r| relation_label(lang, r)).unwrap_or("-");
                row_spans.push(Span::styled(
                    format!(" {:<6} ", truncate_str(rel_str, 6)),
                    if p.relation.is_some() {
                        Style::default().fg(pal.warn)
                    } else {
                        pal.muted_style()
                    },
                ));
            }
            row_spans.push(Span::styled(
                format!("{:<pw$} ", truncate_str(&p.name, proc_w), pw = proc_w),
                row_st,
            ));
            if folder_w >= 8 {
                let ftext = p
                    .matched_folder_label
                    .as_deref()
                    .or_else(|| p.matched_path.as_ref().and_then(|mp| mp.to_str()))
                    .or_else(|| p.exe_path.as_ref().and_then(|ep| ep.to_str()))
                    .unwrap_or("-");
                row_spans.push(Span::styled(
                    format!(" {}", truncate_str(ftext, folder_w.saturating_sub(1))),
                    if selected { row_st } else { pal.muted_style() },
                ));
            }

            lines.push(Line::from(row_spans));
        }
        lines
    };

    for (r, act) in local_hits {
        push_hit(&mut state.hit_map, r, list_area, act);
    }
    frame.render_widget(Paragraph::new(lines), list_area);
}

fn render_diagnostics_view(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    _mode: LayoutMode,
) {
    let lang = state.lang;
    let s = tr(lang);
    let rows = state.filtered_diag_rows();
    if state.diagnostics.is_none() || area.height < 2 || area.width < 16 {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(Span::styled(s.no_diag_hint, pal.muted_style())),
            ]),
            area,
        );
        return;
    }

    let (list_area, cards_area) =
        if area.height >= 13 && !rows.is_empty() && area.width >= 44 {
            let desired_list_h = (rows.len() as u16 + 2).max(4);
            let list_h = desired_list_h.min((area.height * 45) / 100).max(4);
            if area.height.saturating_sub(list_h) >= 8 {
                let split = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Length(list_h), Constraint::Min(8)])
                    .split(area);
                (split[0], Some(split[1]))
            } else {
                (area, None)
            }
        } else {
            (area, None)
        };

    state.list_viewport_height = list_area.height.saturating_sub(2).max(1) as usize;
    state.clamp_selection();

    let w = list_area.width as usize;
    let max_rows = list_area.height.saturating_sub(2) as usize;
    let selected_row = state.selected_row;
    let scroll_offset = state.scroll_offset;

    let (type_w, size_w, info_w, status_w) = if w >= 92 {
        (12usize, 10usize, 18usize, 22usize)
    } else if w >= 64 {
        (11usize, 10usize, 0usize, 20usize)
    } else {
        (8usize, 9usize, 0usize, 10usize)
    };
    let fixed_extra = if info_w > 0 {
        2 + type_w + 1 + size_w + 1 + info_w + 1 + status_w
    } else {
        2 + type_w + 1 + size_w + 1 + status_w
    };
    let name_w = w.saturating_sub(fixed_extra + 1).max(if w >= 92 {
        18
    } else if w >= 64 {
        14
    } else {
        10
    });

    let mut local_hits: Vec<(Rect, HitAction)> = Vec::new();
    let lines: Vec<Line> = {
        let diag = state.diagnostics.as_ref().unwrap();
        let mut lines = Vec::with_capacity(list_area.height as usize);

        let hdr_st = pal.muted_style().add_modifier(Modifier::BOLD);
        let mut hdr_spans = vec![
            Span::raw("  "),
            Span::styled(
                format!("{:<nw$} ", truncate_str(s.diag_col_device, name_w), nw = name_w),
                hdr_st,
            ),
            Span::styled(
                format!("{:<tw$} ", truncate_str(s.diag_col_type, type_w), tw = type_w),
                hdr_st,
            ),
            Span::styled(
                format!("{:>sw$} ", truncate_str(s.diag_col_size, size_w), sw = size_w),
                hdr_st,
            ),
        ];
        if info_w > 0 {
            hdr_spans.push(Span::styled(
                format!("{:<iw$} ", truncate_str(s.diag_col_info, info_w), iw = info_w),
                hdr_st,
            ));
        }
        hdr_spans.push(Span::styled(
            format!("{:<stw$}", truncate_str(s.diag_col_status, status_w), stw = status_w),
            hdr_st,
        ));
        lines.push(Line::from(hdr_spans));
        lines.push(Line::from(Span::styled(
            "─".repeat(w),
            Style::default().fg(pal.border_dim),
        )));

        if rows.is_empty() {
            lines.push(Line::from(Span::styled("  (empty)", pal.muted_style())));
            lines
        } else {
            for (offset, row) in rows
                .iter()
                .skip(scroll_offset)
                .take(max_rows)
                .enumerate()
            {
                let idx = scroll_offset + offset;
                let y = list_area.y + 2 + offset as u16;
                if y >= list_area.bottom() {
                    break;
                }
                let selected = idx == selected_row;
                let row_st = if selected {
                    pal.selected_row_style()
                } else {
                    Style::default().fg(pal.fg_primary)
                };
                local_hits.push((
                    Rect::new(list_area.x, y, list_area.width, 1),
                    HitAction::SelectRow(idx),
                ));

                match *row {
                    DiagRow::Disk(di) => {
                        let d = &diag.disks[di];
                        let is_usb = crate::diagnostics::is_usb_or_removable_disk(d);
                        let prefix = if is_usb { "◈ " } else { "◆ " };
                        let prefix_st = if selected {
                            row_st
                        } else if is_usb {
                            Style::default().fg(pal.accent_secondary)
                        } else {
                            Style::default().fg(pal.accent_primary)
                        };
                        let bus_media = format!(
                            "{} {}",
                            bus_label(d.bus_type),
                            media_label(lang, d.media_kind)
                        );
                        let cap_str = format_bytes_human(d.size_bytes);
                        let smart_lbl = smart_status_label(lang, d.smart.status);
                        let trim_part = match d.trim_supported {
                            Some(true) => "TRIM ✓",
                            Some(false) => "TRIM ×",
                            None => "TRIM -",
                        };
                        let temp_part = d
                            .smart
                            .temperature_c
                            .map(|t| format!(" {}C", t))
                            .unwrap_or_default();
                        let status_str = if status_w <= 12 {
                            format!("{}{}", smart_lbl, temp_part)
                        } else if d.is_read_only {
                            format!("{} · {} [RO]", trim_part, smart_lbl)
                        } else {
                            format!("{} · {}{}", trim_part, smart_lbl, temp_part)
                        };
                        let status_st = if selected {
                            row_st
                        } else {
                            match d.smart.status {
                                SmartStatus::Healthy => Style::default().fg(pal.health_ok),
                                SmartStatus::Warning | SmartStatus::RequiresElevation => {
                                    Style::default().fg(pal.warn)
                                }
                                SmartStatus::Critical => Style::default().fg(pal.danger),
                                SmartStatus::Unsupported | SmartStatus::Unknown => {
                                    if d.trim_supported == Some(true) {
                                        Style::default().fg(pal.health_ok)
                                    } else {
                                        pal.muted_style()
                                    }
                                }
                            }
                        };

                        let mut spans = vec![
                            Span::styled(prefix, prefix_st),
                            Span::styled(
                                format!("{:<nw$} ", truncate_str(&d.model, name_w), nw = name_w),
                                row_st.add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                format!("{:<tw$} ", truncate_str(&bus_media, type_w), tw = type_w),
                                if selected {
                                    row_st
                                } else {
                                    Style::default().fg(pal.accent_primary)
                                },
                            ),
                            Span::styled(
                                format!("{:>sw$} ", cap_str, sw = size_w),
                                row_st,
                            ),
                        ];
                        if info_w > 0 {
                            let sec_short = match (d.logical_sector_bytes, d.physical_sector_bytes) {
                                (Some(l), Some(p)) if p >= 1024 => {
                                    format!("{} / {}K", l, p / 1024)
                                }
                                (Some(l), Some(p)) => format!("{}/{}", l, p),
                                _ => "-".into(),
                            };
                            let info_txt = format!(
                                "{} · {}",
                                partition_style_label(d.partition_style),
                                sec_short
                            );
                            spans.push(Span::styled(
                                format!("{:<iw$} ", truncate_str(&info_txt, info_w), iw = info_w),
                                if selected { row_st } else { pal.muted_style() },
                            ));
                        }
                        spans.push(Span::styled(
                            format!(
                                "{:<stw$}",
                                truncate_str(&status_str, status_w),
                                stw = status_w
                            ),
                            status_st,
                        ));
                        lines.push(Line::from(spans));
                    }
                    DiagRow::Partition { disk_idx, part_idx } => {
                        let d = &diag.disks[disk_idx];
                        let p = &d.partitions[part_idx];
                        let is_last = part_idx + 1 == d.partitions.len();
                        let prefix = if is_last { "└ " } else { "├ " };
                        let mount_disp = p.mount.as_deref().unwrap_or(&p.device_path);
                        let lbl_joined = if p.volume_label.is_empty()
                            || p.volume_label == mount_disp
                        {
                            mount_disp.to_string()
                        } else {
                            format!("{} ({})", mount_disp, p.volume_label)
                        };
                        let cap_str = format_bytes_human(p.total_bytes);

                        let bench_opt = p
                            .mount
                            .as_ref()
                            .and_then(|mp| state.bench_results.get(mp));
                        let (status_str, status_st) = if let Some(b) = bench_opt {
                            let st = if selected {
                                row_st
                            } else {
                                Style::default().fg(pal.accent_primary)
                            };
                            (
                                format!("W:{:.0} R:{:.0} MB/s", b.seq_write_mb_s, b.seq_read_mb_s),
                                st,
                            )
                        } else {
                            let align_part = match p.aligned_4k {
                                Some(true) => "4K OK",
                                Some(false) => "4K ▲ Misalign",
                                None => "4K -",
                            };
                            let mut role = Vec::new();
                            if p.is_boot_or_system {
                                role.push("System");
                            }
                            if p.is_read_only {
                                role.push("RO");
                            }
                            if p.is_removable {
                                role.push("USB");
                            }
                            let txt = if status_w <= 12 {
                                match p.aligned_4k {
                                    Some(true) => "4K OK".into(),
                                    Some(false) => "4K ▲".into(),
                                    None => "-".into(),
                                }
                            } else if role.is_empty() {
                                align_part.to_string()
                            } else {
                                format!("{} · {}", align_part, role.join(","))
                            };
                            let st = if selected {
                                row_st
                            } else {
                                match p.aligned_4k {
                                    Some(true) => Style::default().fg(pal.health_ok),
                                    Some(false) => Style::default().fg(pal.danger),
                                    None => pal.muted_style(),
                                }
                            };
                            (txt, st)
                        };

                        let mut spans = vec![
                            Span::styled(prefix, if selected { row_st } else { pal.muted_style() }),
                            Span::styled(
                                format!("{:<nw$} ", truncate_str(&lbl_joined, name_w), nw = name_w),
                                row_st,
                            ),
                            Span::styled(
                                format!(
                                    "{:<tw$} ",
                                    truncate_str(&p.file_system, type_w),
                                    tw = type_w
                                ),
                                if selected { row_st } else { pal.muted_style() },
                            ),
                            Span::styled(
                                format!("{:>sw$} ", cap_str, sw = size_w),
                                row_st,
                            ),
                        ];
                        if info_w > 0 {
                            let pct = if p.total_bytes > 0 {
                                ((p.used_bytes as f64 / p.total_bytes as f64) * 100.0)
                                    .clamp(0.0, 100.0)
                            } else {
                                0.0
                            };
                            let bar_len = 10usize;
                            let filled = ((pct / 100.0) * bar_len as f64).round() as usize;
                            let bar_stops = if pct >= 88.0 {
                                pal.grad_bar_crit
                            } else if pct >= 72.0 {
                                pal.grad_bar_warn
                            } else {
                                pal.grad_bar_ok
                            };
                            let bar_spans = gradient_bar_spans(
                                bar_len,
                                filled,
                                None,
                                bar_stops,
                                pal.border_dim,
                                pal.fg_primary,
                                None,
                                pal.fg_on_accent,
                            );
                            for mut bsp in bar_spans {
                                if selected {
                                    bsp.style = bsp.style.bg(pal.bg_selected);
                                }
                                spans.push(bsp);
                            }
                            let pct_txt = format!(" {:>3.0}%   ", pct);
                            let rem_pad = info_w.saturating_sub(bar_len);
                            spans.push(Span::styled(
                                format!("{:<rp$} ", truncate_str(&pct_txt, rem_pad), rp = rem_pad),
                                if selected { row_st } else { pal.muted_style() },
                            ));
                        }
                        spans.push(Span::styled(
                            format!(
                                "{:<stw$}",
                                truncate_str(&status_str, status_w),
                                stw = status_w
                            ),
                            status_st,
                        ));
                        lines.push(Line::from(spans));
                    }
                }
            }
            lines
        }
    };

    for (r, act) in local_hits {
        push_hit(&mut state.hit_map, r, list_area, act);
    }
    frame.render_widget(Paragraph::new(lines), list_area);

    if let Some(c_area) = cards_area {
        if let Some(sel_row) = rows.get(selected_row).copied() {
            render_diagnostics_cards(frame, c_area, state, pal, sel_row);
        }
    }
}

fn diag_kv_line<'a>(
    label: &str,
    label_w: usize,
    value: &str,
    val_style: Style,
    pal: &ThemePalette,
    max_w: usize,
) -> Line<'a> {
    let val_max = max_w.saturating_sub(label_w + 3).max(4);
    Line::from(vec![
        Span::styled(
            format!(" {:<lw$} ", truncate_str(label, label_w), lw = label_w),
            pal.muted_style(),
        ),
        Span::styled(truncate_str(value, val_max), val_style),
    ])
}

fn render_diagnostics_cards(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    sel_row: DiagRow,
) {
    let Some(ref diag) = state.diagnostics else {
        return;
    };
    let lang = state.lang;
    let s = tr(lang);

    let disk: &PhysicalDiskDiag;
    let part_opt: Option<&PartitionDiag>;
    match sel_row {
        DiagRow::Disk(di) => {
            let Some(d) = diag.disks.get(di) else {
                return;
            };
            disk = d;
            part_opt = None;
        }
        DiagRow::Partition { disk_idx, part_idx } => {
            let Some(d) = diag.disks.get(disk_idx) else {
                return;
            };
            let Some(p) = d.partitions.get(part_idx) else {
                return;
            };
            disk = d;
            part_opt = Some(p);
        }
    }

    let (left_title, right_title) = if part_opt.is_some() {
        (s.diag_card_part, s.diag_card_align)
    } else {
        (s.diag_card_hw, s.diag_card_health)
    };

    let (left_rect, right_rect_opt) = if area.width >= 74 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(area);
        (cols[0], Some(cols[1]))
    } else if area.height >= 16 {
        let rows_sp = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(area);
        (rows_sp[0], Some(rows_sp[1]))
    } else {
        (area, None)
    };

    let build_left_lines = |d: &PhysicalDiskDiag,
                            po: Option<&PartitionDiag>,
                            lw: usize,
                            mw: usize|
     -> Vec<Line<'static>> {
        let val_st = Style::default().fg(pal.fg_primary);
        let bold_st = Style::default()
            .fg(pal.fg_primary)
            .add_modifier(Modifier::BOLD);
        let accent_st = Style::default()
            .fg(pal.accent_primary)
            .add_modifier(Modifier::BOLD);

        if let Some(p) = po {
            let mount_disp = p.mount.as_deref().unwrap_or(&p.device_path);
            let title = if p.volume_label.is_empty() || p.volume_label == mount_disp {
                mount_disp.to_string()
            } else {
                format!("{} ({})", mount_disp, p.volume_label)
            };
            let pct = if p.total_bytes > 0 {
                ((p.used_bytes as f64 / p.total_bytes as f64) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let used_txt = format!(
                "{} / {} ({:.1}%)",
                format_bytes_human(p.used_bytes),
                format_bytes_human(p.total_bytes),
                pct
            );
            let bar_w = mw.saturating_sub(lw + 4).clamp(8, 22);
            let filled = ((pct / 100.0) * bar_w as f64).round() as usize;
            let mut bar_line_spans = vec![Span::styled(
                format!(" {:<lw$} ", "", lw = lw),
                pal.muted_style(),
            )];
            let bar_stops = if pct >= 88.0 {
                pal.grad_bar_crit
            } else if pct >= 72.0 {
                pal.grad_bar_warn
            } else {
                pal.grad_bar_ok
            };
            bar_line_spans.extend(gradient_bar_spans(
                bar_w,
                filled,
                None,
                bar_stops,
                pal.border_dim,
                pal.fg_primary,
                None,
                pal.fg_on_accent,
            ));

            let mut flags = Vec::new();
            if p.is_boot_or_system {
                flags.push("System/Boot");
            }
            if p.is_removable {
                flags.push("Removable/USB");
            }
            if p.is_read_only {
                flags.push("Read-Only");
            }
            let flags_str = if flags.is_empty() {
                "Standard".into()
            } else {
                flags.join(", ")
            };

            let mut out = vec![
                diag_kv_line(
                    if lang == Language::Es { "Montaje" } else { "Mount" },
                    lw,
                    &title,
                    bold_st,
                    pal,
                    mw,
                ),
                diag_kv_line(
                    if lang == Language::Es { "Archivo FS" } else { "File System" },
                    lw,
                    &format!(
                        "{}  (Vol S/N: {})",
                        p.file_system,
                        p.volume_serial.as_deref().unwrap_or("-")
                    ),
                    val_st,
                    pal,
                    mw,
                ),
                diag_kv_line(s.used_lbl, lw, &used_txt, accent_st, pal, mw),
                Line::from(bar_line_spans),
                diag_kv_line(
                    s.free_lbl,
                    lw,
                    &format_bytes_human(p.free_bytes),
                    Style::default().fg(pal.health_ok),
                    pal,
                    mw,
                ),
                diag_kv_line(
                    if lang == Language::Es { "Etiquetas" } else { "Flags" },
                    lw,
                    &flags_str,
                    if p.is_boot_or_system || p.is_read_only {
                        Style::default().fg(pal.warn)
                    } else {
                        val_st
                    },
                    pal,
                    mw,
                ),
                diag_kv_line(
                    if lang == Language::Es { "Disco padre" } else { "Parent Disk" },
                    lw,
                    &format!("{} ({})", d.model, bus_label(d.bus_type)),
                    pal.muted_style(),
                    pal,
                    mw,
                ),
            ];
            out.truncate(left_rect.height.saturating_sub(2) as usize);
            out
        } else {
            let sectors_txt = match (d.logical_sector_bytes, d.physical_sector_bytes) {
                (Some(l), Some(p)) => format!("{} B logical / {} B physical", l, p),
                (Some(l), None) => format!("{} B logical", l),
                _ => "-".into(),
            };
            let table_txt = format!(
                "{} ({} {})",
                partition_style_label(d.partition_style),
                d.partitions.len(),
                if lang == Language::Es {
                    if d.partitions.len() == 1 { "partición" } else { "particiones" }
                } else if d.partitions.len() == 1 {
                    "partition"
                } else {
                    "partitions"
                }
            );
            vec![
                diag_kv_line(
                    if lang == Language::Es { "Modelo" } else { "Model" },
                    lw,
                    &d.model,
                    bold_st,
                    pal,
                    mw,
                ),
                diag_kv_line(
                    s.lbl_bus_media,
                    lw,
                    &format!("{} · {}", bus_label(d.bus_type), media_label(lang, d.media_kind)),
                    accent_st,
                    pal,
                    mw,
                ),
                diag_kv_line(
                    s.diag_col_size,
                    lw,
                    &format_bytes_human(d.size_bytes),
                    val_st,
                    pal,
                    mw,
                ),
                diag_kv_line(
                    if lang == Language::Es { "Particiones" } else { "Table" },
                    lw,
                    &table_txt,
                    val_st,
                    pal,
                    mw,
                ),
                diag_kv_line(s.lbl_sectors, lw, &sectors_txt, val_st, pal, mw),
                diag_kv_line(
                    "Firmware / S/N",
                    lw,
                    &format!(
                        "{} · {}",
                        d.firmware.as_deref().unwrap_or("-"),
                        d.serial.as_deref().unwrap_or("-")
                    ),
                    pal.muted_style(),
                    pal,
                    mw,
                ),
                diag_kv_line(
                    if lang == Language::Es { "Dispositivo" } else { "Device Path" },
                    lw,
                    &d.device_path,
                    pal.muted_style(),
                    pal,
                    mw,
                ),
            ]
        }
    };

    let build_right_contents = |r_inner: Rect,
                                d: &PhysicalDiskDiag,
                                po: Option<&PartitionDiag>,
                                hit_map: &mut Vec<(Rect, HitAction)>|
     -> Vec<Line<'static>> {
        let mw = r_inner.width as usize;
        let lw = if mw >= 42 { 15 } else { 12 };
        let val_st = Style::default().fg(pal.fg_primary);

        if let Some(p) = po {
            let (align_val, align_st) = match p.aligned_4k {
                Some(true) => (s.diag_aligned_ok, Style::default().fg(pal.health_ok)),
                Some(false) => (s.diag_aligned_bad, Style::default().fg(pal.danger)),
                None => ("-", pal.muted_style()),
            };
            let offset_txt = p
                .offset_bytes
                .map(|o| format!("{} ({} B)", format_bytes_human(o), o))
                .unwrap_or_else(|| "-".into());
            let cluster_txt = p
                .cluster_bytes
                .map(|c| {
                    if c >= 1024 {
                        format!("{} KB ({} B)", c / 1024, c)
                    } else {
                        format!("{} B", c)
                    }
                })
                .unwrap_or_else(|| "-".into());
            let sector_txt = p
                .sector_bytes
                .map(|b| format!("{} B", b))
                .unwrap_or_else(|| "-".into());
            let (access_val, access_st) = if p.is_read_only {
                (s.diag_readonly, Style::default().fg(pal.warn))
            } else {
                (s.diag_writable, Style::default().fg(pal.health_ok))
            };

            let mut out = vec![
                diag_kv_line(s.lbl_alignment, lw, align_val, align_st, pal, mw),
                diag_kv_line(
                    if lang == Language::Es { "Desplaz. Offset" } else { "Start Offset" },
                    lw,
                    &offset_txt,
                    val_st,
                    pal,
                    mw,
                ),
                diag_kv_line(s.lbl_cluster, lw, &cluster_txt, val_st, pal, mw),
                diag_kv_line(s.lbl_sectors, lw, &sector_txt, pal.muted_style(), pal, mw),
                diag_kv_line(
                    if lang == Language::Es { "Acceso" } else { "Access Mode" },
                    lw,
                    access_val,
                    access_st,
                    pal,
                    mw,
                ),
            ];

            let bench_opt = p
                .mount
                .as_ref()
                .and_then(|mp| state.bench_results.get(mp));
            if let Some(bench) = bench_opt {
                if (out.len() as u16 + 3) <= r_inner.height {
                    out.push(Line::from(Span::styled(
                        format!(" {}", "─".repeat(mw.saturating_sub(2))),
                        Style::default().fg(pal.border_dim),
                    )));
                    let max_spd = bench
                        .seq_write_mb_s
                        .max(bench.seq_read_mb_s)
                        .max(100.0);
                    let w_ratio = (bench.seq_write_mb_s / max_spd).clamp(0.08, 1.0);
                    let r_ratio = (bench.seq_read_mb_s / max_spd).clamp(0.08, 1.0);
                    let bar_w = mw.saturating_sub(lw + 22).clamp(6, 16);
                    let w_filled = ((bar_w as f64) * w_ratio).round() as usize;
                    let r_filled = ((bar_w as f64) * r_ratio).round() as usize;

                    let mut w_spans = vec![
                        Span::styled(
                            format!(" {:<lw$} ", if lang == Language::Es { "Escritura seq." } else { "Seq Write" }, lw = lw),
                            pal.muted_style(),
                        ),
                        Span::styled(
                            format!("{:>7.1} MB/s ", bench.seq_write_mb_s),
                            Style::default().fg(pal.accent_primary).add_modifier(Modifier::BOLD),
                        ),
                    ];
                    if mw >= lw + 28 {
                        w_spans.extend(gradient_bar_spans(
                            bar_w,
                            w_filled,
                            None,
                            [pal.accent_primary, pal.accent_tertiary, pal.accent_secondary],
                            pal.border_dim,
                            pal.fg_primary,
                            None,
                            pal.fg_on_accent,
                        ));
                    }
                    out.push(Line::from(w_spans));

                    let mut r_spans = vec![
                        Span::styled(
                            format!(" {:<lw$} ", if lang == Language::Es { "Lectura seq." } else { "Seq Read" }, lw = lw),
                            pal.muted_style(),
                        ),
                        Span::styled(
                            format!("{:>7.1} MB/s ", bench.seq_read_mb_s),
                            Style::default().fg(pal.health_ok).add_modifier(Modifier::BOLD),
                        ),
                    ];
                    if mw >= lw + 28 {
                        r_spans.extend(gradient_bar_spans(
                            bar_w,
                            r_filled,
                            None,
                            pal.grad_bar_ok,
                            pal.border_dim,
                            pal.fg_primary,
                            None,
                            pal.fg_on_accent,
                        ));
                    }
                    out.push(Line::from(r_spans));
                }
            } else if !p.is_read_only && p.mount.is_some() {
                if (out.len() as u16 + 2) <= r_inner.height {
                    out.push(diag_kv_line(
                        s.lbl_bench,
                        lw,
                        s.diag_bench_hint,
                        pal.muted_style(),
                        pal,
                        mw,
                    ));
                }
                if (out.len() as u16) < r_inner.height {
                    let btn_y = r_inner.y + out.len() as u16;
                    let mut bspans = vec![Span::raw(" ")];
                    let mut bx = r_inner.x + 1;
                    let (blbl, bst) = if state.is_benching {
                        (s.btn_benching, pal.muted_style())
                    } else {
                        (s.btn_quick_bench, pal.button_style(pal.bg_button_primary))
                    };
                    add_hit_button(
                        &mut bspans,
                        hit_map,
                        &mut bx,
                        btn_y,
                        r_inner,
                        blbl.into(),
                        bst,
                        HitAction::RunQuickBench,
                    );
                    out.push(Line::from(bspans));
                }
            }
            out
        } else {
            let (trim_val, trim_st) = match d.trim_supported {
                Some(true) => (s.diag_trim_yes, Style::default().fg(pal.health_ok)),
                Some(false) => (s.diag_trim_no, Style::default().fg(pal.warn)),
                None => ("-", pal.muted_style()),
            };
            let (acc_val, acc_st) = if d.is_read_only {
                (s.diag_readonly, Style::default().fg(pal.warn))
            } else {
                (s.diag_writable, Style::default().fg(pal.health_ok))
            };
            let smart_col = match d.smart.status {
                SmartStatus::Healthy => Style::default().fg(pal.health_ok),
                SmartStatus::Warning | SmartStatus::RequiresElevation => {
                    Style::default().fg(pal.warn)
                }
                SmartStatus::Critical => Style::default().fg(pal.danger),
                SmartStatus::Unsupported | SmartStatus::Unknown => pal.muted_style(),
            };
            let temp_txt = d
                .smart
                .temperature_c
                .map(|t| format!(" · {} °C", t))
                .unwrap_or_default();
            let smart_val = format!(
                "{}{} ({})",
                smart_status_label(lang, d.smart.status),
                temp_txt,
                d.smart.source
            );

            let disk_bench = d
                .partitions
                .iter()
                .filter_map(|p| p.mount.as_ref().and_then(|m| state.bench_results.get(m)))
                .next();
            let (bench_val, bench_st) = if let Some(b) = disk_bench {
                (
                    format!(
                        "{}: W {:.1} MB/s · R {:.1} MB/s",
                        b.mount, b.seq_write_mb_s, b.seq_read_mb_s
                    ),
                    Style::default().fg(pal.accent_primary),
                )
            } else {
                (s.diag_bench_disk_hint.to_string(), pal.muted_style())
            };

            let mut out = vec![
                diag_kv_line(s.lbl_trim, lw, trim_val, trim_st, pal, mw),
                diag_kv_line(
                    if lang == Language::Es { "Escritura" } else { "Write Access" },
                    lw,
                    acc_val,
                    acc_st,
                    pal,
                    mw,
                ),
                diag_kv_line(s.lbl_smart, lw, &smart_val, smart_col, pal, mw),
                diag_kv_line(
                    if lang == Language::Es { "Detalle SMART" } else { "SMART Detail" },
                    lw,
                    d.smart.note.as_deref().unwrap_or("-"),
                    pal.muted_style(),
                    pal,
                    mw,
                ),
                diag_kv_line(s.lbl_bench, lw, &bench_val, bench_st, pal, mw),
            ];
            out.truncate(r_inner.height as usize);
            out
        }
    };

    let left_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(left_title, pal.title_style()));
    let left_inner = left_block.inner(left_rect);
    frame.render_widget(left_block, left_rect);

    let left_lw = if left_inner.width >= 42 { 14 } else { 11 };
    let left_lines = build_left_lines(disk, part_opt, left_lw, left_inner.width as usize);
    frame.render_widget(Paragraph::new(left_lines), left_inner);

    if let Some(right_rect) = right_rect_opt {
        let right_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(pal.border_active))
            .style(Style::default().bg(pal.bg_panel))
            .title(Span::styled(right_title, pal.title_style()));
        let right_inner = right_block.inner(right_rect);
        frame.render_widget(right_block, right_rect);

        let right_lines = build_right_contents(right_inner, disk, part_opt, &mut state.hit_map);
        frame.render_widget(Paragraph::new(right_lines), right_inner);
    }
}

fn render_history_full_view(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let lang = state.lang;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .style(Style::default().bg(pal.bg_root))
        .title(Span::styled(
            format!(" {} ", state.tab.label(lang)),
            pal.title_style(),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    state.history_plot_rect = None;
    state.history_visible_len = 0;

    if inner.width < 16 || inner.height < 5 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(3)])
        .split(inner);

    render_history_toolbar(frame, chunks[0], state, pal, mode);

    let targets = state.history_targets();
    if targets.is_empty() {
        return;
    }
    if state.selected_row >= targets.len() {
        state.selected_row = 0;
    }
    let selected_target = targets
        .get(state.selected_row)
        .cloned()
        .unwrap_or_else(|| targets[0].clone());

    let content = chunks[1];
    let (folders_rect_opt, chart_area) = if content.width >= 86 {
        let hsplit = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(28), Constraint::Percentage(72)])
            .split(content);
        (Some(hsplit[0]), hsplit[1])
    } else if content.height >= 14 {
        let vsplit = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(5), Constraint::Min(8)])
            .split(content);
        (Some(vsplit[0]), vsplit[1])
    } else {
        (None, content)
    };

    if let Some(frect) = folders_rect_opt {
        render_history_targets_pane(frame, frect, state, pal, &targets);
    }

    let effective_chart_area = if folders_rect_opt.is_none() && chart_area.height >= 6 {
        let top_sp = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(5)])
            .split(chart_area);
        let rate_str = if selected_target.live_write_bps > 0 || selected_target.live_read_bps > 0 {
            format!(
                " · W:{} R:{}",
                format_rate_human(selected_target.live_write_bps),
                format_rate_human(selected_target.live_read_bps)
            )
        } else {
            String::new()
        };
        let target_bar = format!(
            " ◆ {}{} ({})",
            selected_target.label,
            rate_str,
            format_bytes_human(selected_target.bytes)
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_str(&target_bar, top_sp[0].width as usize),
                Style::default()
                    .fg(pal.accent_primary)
                    .add_modifier(Modifier::BOLD),
            ))),
            top_sp[0],
        );
        top_sp[1]
    } else {
        chart_area
    };

    let metrics_h: u16 = if effective_chart_area.height >= 18 {
        6
    } else if effective_chart_area.height >= 12 {
        4
    } else {
        2
    };
    let right_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(metrics_h)])
        .split(effective_chart_area);

    match state.history_mode {
        HistoryMode::LiveIo => {
            render_history_live_chart_and_metrics(
                frame,
                right_split[0],
                right_split[1],
                state,
                pal,
                &selected_target,
            );
        }
        HistoryMode::Daily30d => {
            render_history_daily_chart_and_metrics(
                frame,
                right_split[0],
                right_split[1],
                state,
                pal,
                &selected_target,
            );
        }
    }
}

fn render_history_toolbar(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let lang = state.lang;
    let s = tr(lang);
    let mut spans = vec![Span::raw(" ")];
    let mut cur_x = area.x + 1;

    add_hit_button(
        &mut spans,
        &mut state.hit_map,
        &mut cur_x,
        area.y,
        area,
        format!(" {} ", state.history_mode.label(lang)),
        pal.button_style(pal.bg_button_primary),
        HitAction::ToggleHistoryMode,
    );

    if state.history_mode == HistoryMode::LiveIo && cur_x < area.right() {
        spans.push(Span::raw(" "));
        cur_x = cur_x.saturating_add(1);
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            format!(" {} ", state.history_series.label(lang)),
            pal.button_style(pal.bg_button),
            HitAction::CycleHistorySeries,
        );
    }

    if cur_x < area.right() {
        spans.push(Span::raw(" "));
        cur_x = cur_x.saturating_add(1);
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            format!(" {} ", state.history_zoom.label(lang)),
            pal.button_style(pal.bg_button),
            HitAction::CycleHistoryZoom,
        );
    }

    if state.history_mode == HistoryMode::LiveIo && cur_x < area.right() {
        spans.push(Span::raw(" "));
        cur_x = cur_x.saturating_add(1);
        let cmp_st = if state.history_compare_disk {
            pal.button_style(pal.bg_button_accent)
        } else {
            pal.button_style(pal.bg_button)
        };
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            format!(" {} ", s.hist_vs_disk),
            cmp_st,
            HitAction::ToggleHistoryCompareDisk,
        );
    }

    if state.history_mode == HistoryMode::LiveIo && cur_x < area.right() {
        spans.push(Span::raw(" "));
        cur_x = cur_x.saturating_add(1);
        let (plbl, pst) = if state.activity_paused {
            (s.btn_resume, pal.button_style(pal.bg_button_primary))
        } else {
            (s.btn_pause, pal.button_style(pal.bg_button))
        };
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            plbl.into(),
            pst,
            HitAction::ToggleActivityPause,
        );
    }

    if state.history_cursor.is_some() && cur_x < area.right() {
        spans.push(Span::raw(" "));
        cur_x = cur_x.saturating_add(1);
        add_hit_button(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            format!(" ▸ {} ", s.hist_cursor_live),
            pal.button_style(pal.bg_button_primary),
            HitAction::ResetHistoryCursor,
        );
    }

    if mode != LayoutMode::Compact && cur_x < area.right() {
        let search_focused = state.search_focused;
        let search_query = state.search_query.clone();
        spans.push(Span::raw(" "));
        cur_x = cur_x.saturating_add(1);
        render_search_chip(
            &mut spans,
            &mut state.hit_map,
            &mut cur_x,
            area.y,
            area,
            pal,
            lang,
            search_focused,
            &search_query,
        );
    }

    let rem = area.right().saturating_sub(cur_x) as usize;
    if rem >= 18 {
        spans.push(Span::styled(
            format!("  {}", truncate_str(s.hist_scrub_hint, rem.saturating_sub(2))),
            pal.muted_style(),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_history_targets_pane(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    targets: &[HistoryTarget],
) {
    let s = tr(state.lang);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(s.hist_folders_title, pal.title_style()));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width < 8 || inner.height == 0 {
        return;
    }

    state.list_viewport_height = inner.height as usize;
    state.clamp_selection();

    let max_rows = inner.height as usize;
    let w = inner.width as usize;
    let selected_row = state.selected_row;
    let scroll_offset = state.scroll_offset;

    let mut local_hits = Vec::new();
    let mut lines = Vec::with_capacity(max_rows);

    for (offset, t) in targets
        .iter()
        .skip(scroll_offset)
        .take(max_rows)
        .enumerate()
    {
        let idx = scroll_offset + offset;
        let y = inner.y + offset as u16;
        if y >= inner.bottom() {
            break;
        }
        let selected = idx == selected_row;
        let row_st = if selected {
            pal.selected_row_style()
        } else {
            Style::default().fg(pal.fg_primary)
        };
        local_hits.push((
            Rect::new(inner.x, y, inner.width, 1),
            HitAction::SelectRow(idx),
        ));

        let is_active = t.live_write_bps > 0 || t.live_read_bps > 0;
        let (icon, icon_st) = if t.is_total {
            ("◈ ", if selected { row_st } else { Style::default().fg(pal.accent_primary) })
        } else if is_active {
            ("● ", if selected { row_st } else { Style::default().fg(pal.warn) })
        } else {
            ("◆ ", if selected { row_st } else { pal.muted_style() })
        };

        let right_txt = if t.live_write_bps > 0 {
            format_rate_human(t.live_write_bps)
        } else if t.live_read_bps > 0 {
            format_rate_human(t.live_read_bps)
        } else if t.bytes > 0 {
            format_bytes_human(t.bytes)
        } else {
            "-".into()
        };
        let rw = right_txt.chars().count().min(10);
        let nw = w.saturating_sub(2 + rw + 1).max(6);
        let mut row_spans = vec![
            Span::styled(icon, icon_st),
            Span::styled(
                format!("{:<nw$} ", truncate_str(&t.label, nw), nw = nw),
                if t.is_total || selected {
                    row_st.add_modifier(Modifier::BOLD)
                } else {
                    row_st
                },
            ),
            Span::styled(
                format!("{:>rw$}", truncate_str(&right_txt, rw), rw = rw),
                if selected {
                    row_st
                } else if is_active {
                    Style::default().fg(pal.warn)
                } else {
                    pal.muted_style()
                },
            ),
        ];
        if selected {
            for sp in &mut row_spans {
                sp.style = sp.style.bg(pal.bg_selected);
            }
        }
        lines.push(Line::from(row_spans));
    }

    for (r, act) in local_hits {
        push_hit(&mut state.hit_map, r, inner, act);
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

#[allow(clippy::too_many_arguments)]
fn draw_chart_widget_frame(
    frame: &mut Frame,
    chart_area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    title: &str,
    legend_line: Line<'static>,
    series: &[BrailleSeries<'_>],
    max_val: f64,
    sample_count: usize,
    y_max_lbl: &str,
    y_mid_lbl: &str,
    start_ts: &str,
    cursor_ts: &str,
    end_ts: &str,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_active))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(title.to_string(), pal.title_style()));
    let inner = block.inner(chart_area);
    frame.render_widget(block, chart_area);

    if inner.width < 10 || inner.height == 0 {
        return;
    }

    if sample_count == 0 {
        let s = tr(state.lang);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(Span::styled(
                    truncate_str(s.hist_no_samples, inner.width as usize),
                    pal.muted_style(),
                )),
            ]),
            inner,
        );
        return;
    }

    let (legend_rect_opt, body_rect, x_axis_rect_opt) = if inner.height >= 4 {
        let v = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(2),
                Constraint::Length(1),
            ])
            .split(inner);
        (Some(v[0]), v[1], Some(v[2]))
    } else if inner.height == 3 {
        let v = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(2)])
            .split(inner);
        (Some(v[0]), v[1], None)
    } else {
        (None, inner, None)
    };

    if let Some(lrect) = legend_rect_opt {
        frame.render_widget(Paragraph::new(legend_line), lrect);
    }

    let y_axis_w: u16 = if body_rect.width >= 34 { 10 } else { 8 };
    let plot_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(y_axis_w), Constraint::Min(4)])
        .split(body_rect);
    let y_rect = plot_split[0];
    let plot_rect = plot_split[1];

    if y_rect.width >= 4 && y_rect.height > 0 {
        let yw = y_rect.width.saturating_sub(1) as usize;
        let mid_idx = y_rect.height as usize / 2;
        let last_idx = y_rect.height.saturating_sub(1) as usize;
        let mut ylines = Vec::with_capacity(y_rect.height as usize);
        for r in 0..y_rect.height as usize {
            let txt = if r == 0 {
                y_max_lbl
            } else if r == mid_idx && r != last_idx {
                y_mid_lbl
            } else if r == last_idx {
                "0"
            } else {
                ""
            };
            ylines.push(Line::from(vec![
                Span::styled(
                    format!("{:>yw$}", truncate_str(txt, yw), yw = yw),
                    pal.muted_style(),
                ),
                Span::styled("┤", Style::default().fg(pal.border_dim)),
            ]));
        }
        frame.render_widget(Paragraph::new(ylines), y_rect);
    }

    if plot_rect.width >= 4 && plot_rect.height > 0 {
        state.history_plot_rect = Some(plot_rect);
        state.history_visible_len = sample_count;
        push_hit(
            &mut state.hit_map,
            plot_rect,
            plot_rect,
            HitAction::ScrubHistoryChart,
        );

        let clamped_cursor = state
            .history_cursor
            .map(|c| c.min(sample_count.saturating_sub(1)));
        let chart_lines = render_braille_chart(
            plot_rect.width as usize,
            plot_rect.height as usize,
            series,
            max_val,
            clamped_cursor,
            sample_count,
            pal.border_dim,
            pal.fg_on_accent,
        );
        frame.render_widget(Paragraph::new(chart_lines), plot_rect);
    }

    if let Some(xrect) = x_axis_rect_opt {
        let pad_left = " ".repeat(y_axis_w as usize);
        let pw = xrect.width.saturating_sub(y_axis_w) as usize;
        let line = if pw >= 26 {
            let s_lbl = truncate_str(start_ts, 8);
            let c_lbl = truncate_str(cursor_ts, 8);
            let e_lbl = truncate_str(end_ts, 8);
            let used = s_lbl.chars().count() + c_lbl.chars().count() + e_lbl.chars().count();
            let rem = pw.saturating_sub(used);
            let gap1 = rem / 2;
            let gap2 = rem.saturating_sub(gap1);
            Line::from(vec![
                Span::raw(pad_left),
                Span::styled(s_lbl, pal.muted_style()),
                Span::raw(" ".repeat(gap1)),
                Span::styled(
                    c_lbl,
                    Style::default()
                        .fg(pal.accent_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(" ".repeat(gap2)),
                Span::styled(e_lbl, pal.muted_style()),
            ])
        } else {
            let s_lbl = truncate_str(start_ts, 6);
            let e_lbl = truncate_str(end_ts, 6);
            let gap = pw.saturating_sub(s_lbl.chars().count() + e_lbl.chars().count());
            Line::from(vec![
                Span::raw(pad_left),
                Span::styled(s_lbl, pal.muted_style()),
                Span::raw(" ".repeat(gap)),
                Span::styled(e_lbl, pal.muted_style()),
            ])
        };
        frame.render_widget(Paragraph::new(line), xrect);
    }
}

fn render_history_live_chart_and_metrics(
    frame: &mut Frame,
    chart_area: Rect,
    metrics_area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    target: &HistoryTarget,
) {
    let lang = state.lang;
    let s = tr(lang);
    let max_pts = state.history_zoom.max_points();

    struct Pt {
        ts: String,
        w_bps: u64,
        r_bps: u64,
        disk_w_bps: u64,
        disk_r_bps: u64,
    }

    let tot_hist: Vec<_> = state
        .activity
        .as_ref()
        .map(|a| a.history.clone())
        .unwrap_or_default();

    let mut pts: Vec<Pt> = if target.is_total {
        let take = max_pts.map(|m| tot_hist.len().min(m)).unwrap_or(tot_hist.len());
        let start = tot_hist.len().saturating_sub(take);
        tot_hist[start..]
            .iter()
            .map(|h| Pt {
                ts: h.timestamp.clone(),
                w_bps: h.write_bps,
                r_bps: h.read_bps,
                disk_w_bps: h.write_bps,
                disk_r_bps: h.read_bps,
            })
            .collect()
    } else if let Some(fhist) = state
        .activity
        .as_ref()
        .and_then(|a| a.folder_history.get(&target.key))
        .filter(|v| !v.is_empty())
    {
        let take = max_pts.map(|m| fhist.len().min(m)).unwrap_or(fhist.len());
        let start = fhist.len().saturating_sub(take);
        let disk_offset = tot_hist.len().saturating_sub(fhist.len());
        fhist[start..]
            .iter()
            .enumerate()
            .map(|(i, fh)| {
                let d_sample = tot_hist.get(disk_offset + start + i);
                Pt {
                    ts: fh.timestamp.clone(),
                    w_bps: fh.write_bps,
                    r_bps: fh.read_bps,
                    disk_w_bps: d_sample.map(|d| d.write_bps).unwrap_or(0),
                    disk_r_bps: d_sample.map(|d| d.read_bps).unwrap_or(0),
                }
            })
            .collect()
    } else {
        let take = max_pts.map(|m| tot_hist.len().min(m)).unwrap_or(tot_hist.len());
        let start = tot_hist.len().saturating_sub(take);
        tot_hist[start..]
            .iter()
            .map(|h| Pt {
                ts: h.timestamp.clone(),
                w_bps: 0,
                r_bps: 0,
                disk_w_bps: h.write_bps,
                disk_r_bps: h.read_bps,
            })
            .collect()
    };

    let n = pts.len();
    let write_vals: Vec<f64> = pts.iter().map(|p| p.w_bps as f64).collect();
    let read_vals: Vec<f64> = pts.iter().map(|p| p.r_bps as f64).collect();
    let disk_vals: Vec<f64> = pts
        .iter()
        .map(|p| match state.history_series {
            HistorySeries::Both => (p.disk_w_bps.saturating_add(p.disk_r_bps)) as f64,
            HistorySeries::WriteOnly => p.disk_w_bps as f64,
            HistorySeries::ReadOnly => p.disk_r_bps as f64,
        })
        .collect();

    let mut raw_max = 1024.0f64;
    if matches!(state.history_series, HistorySeries::Both | HistorySeries::WriteOnly) {
        for &v in &write_vals {
            raw_max = raw_max.max(v);
        }
    }
    if matches!(state.history_series, HistorySeries::Both | HistorySeries::ReadOnly) {
        for &v in &read_vals {
            raw_max = raw_max.max(v);
        }
    }
    if !target.is_total && state.history_compare_disk {
        for &v in &disk_vals {
            raw_max = raw_max.max(v);
        }
    }
    let scale_max = (raw_max * 1.1).max(1024.0);

    let mut series_vec: Vec<BrailleSeries> = Vec::new();
    match state.history_series {
        HistorySeries::Both => {
            series_vec.push(BrailleSeries {
                values: &write_vals,
                color: pal.warn,
                fill_area: true,
            });
            series_vec.push(BrailleSeries {
                values: &read_vals,
                color: pal.accent_primary,
                fill_area: false,
            });
        }
        HistorySeries::WriteOnly => {
            series_vec.push(BrailleSeries {
                values: &write_vals,
                color: pal.warn,
                fill_area: true,
            });
        }
        HistorySeries::ReadOnly => {
            series_vec.push(BrailleSeries {
                values: &read_vals,
                color: pal.accent_primary,
                fill_area: true,
            });
        }
    }
    if !target.is_total && state.history_compare_disk {
        series_vec.push(BrailleSeries {
            values: &disk_vals,
            color: pal.accent_secondary,
            fill_area: false,
        });
    }

    let c_idx = if n == 0 {
        0
    } else {
        state.history_cursor.unwrap_or(n - 1).min(n - 1)
    };
    let status_badge = if state.history_cursor.is_some() {
        s.hist_cursor_pinned
    } else if state.activity_paused {
        s.btn_pause.trim()
    } else {
        s.hist_cursor_live
    };

    let mut legend_spans = vec![Span::raw(" ")];
    if matches!(state.history_series, HistorySeries::Both | HistorySeries::WriteOnly) {
        legend_spans.push(Span::styled(
            format!("● {} ", s.hist_series_write),
            Style::default().fg(pal.warn).add_modifier(Modifier::BOLD),
        ));
    }
    if matches!(state.history_series, HistorySeries::Both | HistorySeries::ReadOnly) {
        legend_spans.push(Span::styled(
            format!("● {} ", s.hist_series_read),
            Style::default()
                .fg(pal.accent_primary)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if !target.is_total && state.history_compare_disk {
        legend_spans.push(Span::styled(
            format!("● {} ", s.hist_vs_disk),
            Style::default().fg(pal.accent_secondary),
        ));
    }
    legend_spans.push(Span::styled(
        format!(" [{} · {}/{}]", status_badge, n, state.history_zoom.label(lang)),
        if state.history_cursor.is_some() {
            Style::default().fg(pal.warn).add_modifier(Modifier::BOLD)
        } else {
            pal.muted_style()
        },
    ));

    let title = format!(" ◆ {} · {} ", truncate_str(&target.label, 32), s.hist_mode_live);
    let y_max_str = format_rate_human(scale_max.round() as u64);
    let y_mid_str = format_rate_human((scale_max / 2.0).round() as u64);
    let start_ts = pts.first().map(|p| p.ts.as_str()).unwrap_or("-");
    let cursor_ts = pts.get(c_idx).map(|p| p.ts.as_str()).unwrap_or("-");
    let end_ts = pts.last().map(|p| p.ts.as_str()).unwrap_or("-");

    draw_chart_widget_frame(
        frame,
        chart_area,
        state,
        pal,
        &title,
        Line::from(legend_spans),
        &series_vec,
        scale_max,
        n,
        &y_max_str,
        &y_mid_str,
        start_ts,
        cursor_ts,
        end_ts,
    );

    let mblock = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .style(Style::default().bg(pal.bg_panel));
    let minner = mblock.inner(metrics_area);
    frame.render_widget(mblock, metrics_area);

    if minner.width < 12 || minner.height == 0 {
        return;
    }
    let mw = minner.width as usize;

    let mut mlines = Vec::new();
    if let Some(cp) = pts.get(c_idx) {
        let peak_w = pts.iter().map(|x| x.w_bps).max().unwrap_or(0);
        let peak_r = pts.iter().map(|x| x.r_bps).max().unwrap_or(0);
        let avg_w = pts.iter().map(|x| x.w_bps).sum::<u64>() / (n.max(1) as u64);
        let avg_r = pts.iter().map(|x| x.r_bps).sum::<u64>() / (n.max(1) as u64);

        let disk_tot_io = cp.disk_w_bps.saturating_add(cp.disk_r_bps);
        let fold_tot_io = cp.w_bps.saturating_add(cp.r_bps);
        let io_share = if target.is_total {
            100.0
        } else if disk_tot_io > 0 {
            ((fold_tot_io as f64 / disk_tot_io as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let space_pct = state
            .active_disk()
            .filter(|d| d.total_bytes > 0)
            .map(|d| ((target.bytes as f64 / d.total_bytes as f64) * 100.0).clamp(0.0, 100.0))
            .unwrap_or(0.0);
        let disk_margin_str = state
            .active_disk()
            .map(|d| health_label(lang, d.health))
            .unwrap_or("-");

        let line1 = format!(
            " [{} {}]  Write: {}  ·  Read: {}  ·  {}: {} / {}",
            status_badge,
            cp.ts,
            format_rate_human(cp.w_bps),
            format_rate_human(cp.r_bps),
            s.hist_vs_disk,
            format_rate_human(cp.disk_w_bps),
            format_rate_human(cp.disk_r_bps),
        );
        mlines.push(Line::from(Span::styled(
            truncate_str(&line1, mw),
            Style::default()
                .fg(pal.fg_primary)
                .add_modifier(Modifier::BOLD),
        )));

        if minner.height >= 2 {
            let line2 = format!(
                " Peak W/R: {} / {}  ·  Avg W/R: {} / {}  ·  I/O Share: {:.1}%  ·  Disk Space: {} ({:.1}%)",
                format_rate_human(peak_w),
                format_rate_human(peak_r),
                format_rate_human(avg_w),
                format_rate_human(avg_r),
                io_share,
                format_bytes_human(target.bytes),
                space_pct
            );
            mlines.push(Line::from(Span::styled(
                truncate_str(&line2, mw),
                Style::default().fg(pal.accent_primary),
            )));
        }
        if minner.height >= 3 {
            let line3 = if let Some(last_p) = state.persisted_history.last() {
                format!(
                    " Margin: {}  ·  Saved scans: {} (last @ {} · Free: {})",
                    disk_margin_str,
                    state.persisted_history.len(),
                    last_p.timestamp,
                    format_bytes_human(last_p.free_bytes)
                )
            } else {
                format!(" Margin: {}  ·  Saved scans: 0", disk_margin_str)
            };
            mlines.push(Line::from(Span::styled(
                truncate_str(&line3, mw),
                pal.muted_style(),
            )));
        }
        if minner.height >= 4 {
            let path_info = target
                .path
                .as_ref()
                .map(|p| format!(" Path: {}", p.display()))
                .unwrap_or_else(|| format!(" Mount: {} · Window: {}", state.active_disk().map(|d| d.mount.as_str()).unwrap_or("-"), state.history_zoom.label(lang)));
            mlines.push(Line::from(Span::styled(
                truncate_str(&path_info, mw),
                pal.muted_style(),
            )));
        }
    } else {
        mlines.push(Line::from(Span::styled(
            truncate_str(s.hist_no_samples, mw),
            pal.muted_style(),
        )));
    }
    let _ = &mut pts;
    frame.render_widget(Paragraph::new(mlines), minner);
}

fn render_history_daily_chart_and_metrics(
    frame: &mut Frame,
    chart_area: Rect,
    metrics_area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    target: &HistoryTarget,
) {
    let lang = state.lang;
    let s = tr(lang);

    let Some(tl) = state.folder_timelines.get(&target.key).cloned() else {
        let blk = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(pal.border_active))
            .style(Style::default().bg(pal.bg_panel))
            .title(Span::styled(
                format!(" ◆ {} · {} ", truncate_str(&target.label, 30), s.hist_mode_daily),
                pal.title_style(),
            ));
        let ci = blk.inner(chart_area);
        frame.render_widget(blk, chart_area);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(Span::styled(
                    format!("  {} {}", state.spinner_char(), s.hist_loading_30d),
                    Style::default().fg(pal.accent_primary),
                )),
            ]),
            ci,
        );
        return;
    };

    let day_limit = match state.history_zoom {
        crate::tui::state::HistoryZoom::Sec30 => 7usize,
        crate::tui::state::HistoryZoom::Sec60 => 14usize,
        crate::tui::state::HistoryZoom::Sec120 | crate::tui::state::HistoryZoom::All => 30usize,
    };
    let take = tl.days.len().min(day_limit);
    let start = tl.days.len().saturating_sub(take);
    let visible_days = &tl.days[start..];
    let n = visible_days.len();

    let day_bytes: Vec<f64> = visible_days.iter().map(|d| d.bytes as f64).collect();
    let max_b = day_bytes.iter().copied().fold(1024.0f64, f64::max);
    let scale_max = (max_b * 1.1).max(1024.0);
    let series = [BrailleSeries {
        values: &day_bytes,
        color: pal.warn,
        fill_area: true,
    }];

    let c_idx = if n == 0 {
        0
    } else {
        state.history_cursor.unwrap_or(n - 1).min(n - 1)
    };
    let title = format!(
        " ◆ {} · {} ({}d) ",
        truncate_str(&target.label, 30),
        s.hist_mode_daily,
        n
    );
    let legend = Line::from(vec![
        Span::raw(" "),
        Span::styled(
            format!("● {} (Bytes/day) ", s.hist_series_write),
            Style::default().fg(pal.warn).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "[{} · {} {}]",
                if state.history_cursor.is_some() {
                    s.hist_cursor_pinned
                } else {
                    s.hist_cursor_live
                },
                tl.total_30d_files,
                s.items_word
            ),
            pal.muted_style(),
        ),
    ]);

    let y_max_str = format_bytes_human(scale_max.round() as u64);
    let y_mid_str = format_bytes_human((scale_max / 2.0).round() as u64);
    let start_ts = visible_days.first().map(|d| d.date_label.as_str()).unwrap_or("-");
    let cursor_ts = visible_days.get(c_idx).map(|d| d.date_label.as_str()).unwrap_or("-");
    let end_ts = visible_days.last().map(|d| d.date_label.as_str()).unwrap_or("-");

    draw_chart_widget_frame(
        frame,
        chart_area,
        state,
        pal,
        &title,
        legend,
        &series,
        scale_max,
        n,
        &y_max_str,
        &y_mid_str,
        start_ts,
        cursor_ts,
        end_ts,
    );

    let mblock = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .style(Style::default().bg(pal.bg_panel));
    let minner = mblock.inner(metrics_area);
    frame.render_widget(mblock, metrics_area);

    if minner.width < 12 || minner.height == 0 {
        return;
    }
    let mw = minner.width as usize;
    let mut mlines = Vec::new();
    if let Some(cd) = visible_days.get(c_idx) {
        let peak_day = visible_days
            .iter()
            .max_by_key(|d| d.bytes)
            .map(|d| format!("{} ({})", d.date_label, format_bytes_human(d.bytes)))
            .unwrap_or_else(|| "-".into());
        let folder_pct = if target.bytes > 0 {
            ((tl.total_30d_bytes as f64 / target.bytes as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let disk_pct = state
            .active_disk()
            .filter(|d| d.total_bytes > 0)
            .map(|d| ((tl.total_30d_bytes as f64 / d.total_bytes as f64) * 100.0).clamp(0.0, 100.0))
            .unwrap_or(0.0);

        let l1 = format!(
            " [{}]  Written: {}  ·  Files: {}  ·  30d Total: {} ({} {})",
            cd.date_label,
            format_bytes_human(cd.bytes),
            cd.files,
            format_bytes_human(tl.total_30d_bytes),
            tl.total_30d_files,
            s.items_word,
        );
        mlines.push(Line::from(Span::styled(
            truncate_str(&l1, mw),
            Style::default()
                .fg(pal.fg_primary)
                .add_modifier(Modifier::BOLD),
        )));
        if minner.height >= 2 {
            let l2 = format!(
                " Peak day: {}  ·  30d Share: {:.1}% folder · {:.1}% disk",
                peak_day, folder_pct, disk_pct
            );
            mlines.push(Line::from(Span::styled(
                truncate_str(&l2, mw),
                Style::default().fg(pal.accent_primary),
            )));
        }
        if minner.height >= 3 {
            let l3 = format!(
                " Scanned files: {}{}  ·  Saved scans: {}",
                tl.scanned_files,
                if tl.truncated { " (capped)" } else { "" },
                state.persisted_history.len()
            );
            mlines.push(Line::from(Span::styled(
                truncate_str(&l3, mw),
                pal.muted_style(),
            )));
        }
    }
    frame.render_widget(Paragraph::new(mlines), minner);
}

fn render_detail_pane(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
) {
    let s = tr(state.lang);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .style(Style::default().bg(pal.bg_root))
        .title(Span::styled(s.pane_detail_title, pal.title_style()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    render_detail_contents(frame, inner, state, pal, false);
}

fn render_detail_overlay(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
) {
    let s = tr(state.lang);
    let rect = responsive_modal_rect(88, 16, area);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(pal.accent_primary))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(s.pane_detail_title, pal.title_style()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    render_detail_contents(frame, inner, state, pal, true);
}

fn render_detail_contents(
    frame: &mut Frame,
    inner: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    is_overlay: bool,
) {
    if inner.width < 10 || inner.height < 3 {
        return;
    }
    let lang = state.lang;
    let s = tr(lang);

    let Some(detail) = state.current_detail() else {
        frame.render_widget(
            Paragraph::new(s.detail_placeholder)
                .style(pal.muted_style())
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    };

    let btn_rows: u16 = if inner.height >= 6 { 2 } else { 1 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(2), Constraint::Length(btn_rows)])
        .split(inner);

    let has_path = !detail.path.as_os_str().is_empty();
    let w = chunks[0].width as usize;
    let compact_text = chunks[0].height <= 10;
    let label_w = if w >= 42 { 12 } else { 10 };

    match state.tab {
        Tab::Activity => {
            render_activity_detail_body(
                frame,
                chunks[0],
                state,
                pal,
                &detail,
                w,
                label_w,
                compact_text,
            );
        }
        Tab::Diagnostics => {
            render_diag_detail_body(
                frame,
                chunks[0],
                state,
                pal,
                &detail,
                has_path,
                w,
                label_w,
                compact_text,
            );
        }
        Tab::Overview | Tab::Apps | Tab::Caches | Tab::Explorer | Tab::History => {
            render_storage_detail_body(
                frame,
                chunks[0],
                state,
                pal,
                &detail,
                has_path,
                w,
                label_w,
                compact_text,
            );
        }
    }

    let btn_y = chunks[1].bottom().saturating_sub(1);
    let mut btn_spans = vec![Span::raw(" ")];
    let mut bx = chunks[1].x + 1;

    if has_path {
        add_hit_button(
            &mut btn_spans,
            &mut state.hit_map,
            &mut bx,
            btn_y,
            chunks[1],
            s.btn_open.into(),
            pal.button_style(pal.bg_button),
            HitAction::OpenSelectedFolder,
        );
    }
    if !matches!(state.tab, Tab::Activity | Tab::Diagnostics) && has_path && bx < chunks[1].right() {
        btn_spans.push(Span::raw(" "));
        bx = bx.saturating_add(1);
        add_hit_button(
            &mut btn_spans,
            &mut state.hit_map,
            &mut bx,
            btn_y,
            chunks[1],
            s.btn_tasks.into(),
            pal.button_style(pal.bg_button_accent),
            HitAction::InspectSelectedFolderTasks,
        );
    }
    if detail.bench_mount.is_some() && bx < chunks[1].right() {
        if has_path {
            btn_spans.push(Span::raw(" "));
            bx = bx.saturating_add(1);
        }
        let (blbl, bst) = if state.is_benching {
            (s.btn_benching, pal.muted_style())
        } else {
            (s.btn_quick_bench, pal.button_style(pal.bg_button_primary))
        };
        add_hit_button(
            &mut btn_spans,
            &mut state.hit_map,
            &mut bx,
            btn_y,
            chunks[1],
            blbl.into(),
            bst,
            HitAction::RunQuickBench,
        );
    }
    if detail.can_delete_directly && bx < chunks[1].right() {
        btn_spans.push(Span::raw(" "));
        bx = bx.saturating_add(1);
        add_hit_button(
            &mut btn_spans,
            &mut state.hit_map,
            &mut bx,
            btn_y,
            chunks[1],
            s.btn_delete.into(),
            pal.button_style(pal.bg_button_danger),
            HitAction::DeleteSingleSelected,
        );
    }
    if is_overlay && bx < chunks[1].right() {
        btn_spans.push(Span::raw(" "));
        bx = bx.saturating_add(1);
        add_hit_button(
            &mut btn_spans,
            &mut state.hit_map,
            &mut bx,
            btn_y,
            chunks[1],
            s.btn_close.into(),
            pal.button_style(pal.bg_button_primary),
            HitAction::ToggleDetailOverlay,
        );
    }

    let btn_lines = if chunks[1].height >= 2 {
        vec![Line::from(""), Line::from(btn_spans)]
    } else {
        vec![Line::from(btn_spans)]
    };
    frame.render_widget(Paragraph::new(btn_lines), chunks[1]);
}

fn detail_section_divider(
    title: &str,
    width: usize,
    title_style: Style,
    border_col: Color,
) -> Line<'static> {
    let prefix = format!("─ {} ", title);
    let shown = truncate_str(&prefix, width.saturating_sub(2).max(4));
    let dashes = width.saturating_sub(shown.chars().count());
    Line::from(vec![
        Span::styled(shown, title_style),
        Span::styled("─".repeat(dashes), Style::default().fg(border_col)),
    ])
}

fn detail_kv_lines(
    label: &str,
    label_w: usize,
    value: &str,
    val_style: Style,
    pal: &ThemePalette,
    width: usize,
) -> Vec<Line<'static>> {
    let prefix_w = label_w + 2;
    let val_w = width.saturating_sub(prefix_w).max(8);
    let clean = label.trim().trim_end_matches(':');
    let first_prefix = format!(" {:<lw$} ", truncate_str(clean, label_w), lw = label_w);
    let cont_prefix = " ".repeat(prefix_w);

    let mut wrapped: Vec<String> = Vec::new();
    let mut remaining = value.trim();
    if remaining.is_empty() {
        wrapped.push("-".into());
    } else {
        while !remaining.is_empty() {
            let char_count = remaining.chars().count();
            if char_count <= val_w {
                wrapped.push(remaining.to_string());
                break;
            }
            let mut byte_limit = remaining
                .char_indices()
                .nth(val_w)
                .map(|(i, _)| i)
                .unwrap_or(remaining.len());
            if let Some(sp) = remaining[..byte_limit].rfind(char::is_whitespace) {
                if sp >= byte_limit / 3 {
                    byte_limit = sp;
                }
            }
            let chunk = remaining[..byte_limit].trim_end();
            wrapped.push(chunk.to_string());
            remaining = remaining[byte_limit..].trim_start();
            if wrapped.len() >= 4 {
                if !remaining.is_empty() {
                    if let Some(last) = wrapped.last_mut() {
                        *last = truncate_str(&format!("{} ...", last), val_w);
                    }
                }
                break;
            }
        }
    }

    wrapped
        .into_iter()
        .enumerate()
        .map(|(idx, line)| {
            if idx == 0 {
                Line::from(vec![
                    Span::styled(first_prefix.clone(), pal.muted_style()),
                    Span::styled(line, val_style),
                ])
            } else {
                Line::from(vec![
                    Span::raw(cont_prefix.clone()),
                    Span::styled(line, val_style),
                ])
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn detail_header_lines(
    icon: &str,
    icon_col: Color,
    title: &str,
    badge: &str,
    badge_style: Style,
    subtitle: &str,
    w: usize,
    compact: bool,
    pal: &ThemePalette,
) -> Vec<Line<'static>> {
    let badge_w = badge.chars().count();
    let icon_w = icon.chars().count() + 1;
    let max_title_w = w.saturating_sub(icon_w + badge_w + 3).max(8);
    let shown_title = truncate_str(title, max_title_w);
    let used = 1 + icon.chars().count() + shown_title.chars().count() + badge_w + 1;
    let gap = w.saturating_sub(used).max(1);

    let mut lines = vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(icon.to_string(), Style::default().fg(icon_col)),
            Span::styled(
                shown_title,
                Style::default()
                    .fg(pal.fg_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" ".repeat(gap)),
            Span::styled(badge.to_string(), badge_style),
            Span::raw(" "),
        ]),
        Line::from(Span::styled(
            format!(" {}", truncate_str(subtitle, w.saturating_sub(2))),
            pal.muted_style(),
        )),
    ];
    if !compact {
        lines.push(Line::from(Span::styled(
            "─".repeat(w),
            Style::default().fg(pal.border_dim),
        )));
    }
    lines
}

fn rate_bar_line(
    label: &str,
    label_w: usize,
    bps: u64,
    max_bps: u64,
    rate_col: Color,
    bar_stops: [Color; 3],
    pal: &ThemePalette,
    w: usize,
    show_bar: bool,
) -> Line<'static> {
    let clean = label.trim().trim_end_matches(':');
    let mut spans = vec![
        Span::styled(
            format!(" {:<lw$} ", truncate_str(clean, label_w), lw = label_w),
            pal.muted_style(),
        ),
        Span::styled(
            format!("{:<11}", format_rate_human(bps)),
            Style::default().fg(rate_col).add_modifier(Modifier::BOLD),
        ),
    ];
    if show_bar {
        let bar_w = w.saturating_sub(label_w + 15).clamp(6, 18);
        let ratio = if bps == 0 {
            0.0
        } else {
            (bps as f64 / max_bps.max(1) as f64).clamp(0.08, 1.0)
        };
        let filled = ((ratio * bar_w as f64).round() as usize).min(bar_w);
        spans.push(Span::raw(" "));
        spans.extend(gradient_bar_spans(
            bar_w,
            filled,
            None,
            bar_stops,
            pal.border_dim,
            pal.fg_primary,
            None,
            pal.fg_on_accent,
        ));
    }
    Line::from(spans)
}

#[allow(clippy::too_many_arguments)]
fn render_activity_detail_body(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    pal: &ThemePalette,
    detail: &crate::tui::state::ItemDetail,
    w: usize,
    label_w: usize,
    compact_text: bool,
) {
    let lang = state.lang;
    let s = tr(lang);
    let Some(p) = state.filtered_activity().get(state.selected_row).copied() else {
        let mut lines = detail_header_lines(
            "◆ ",
            pal.accent_primary,
            &detail.name,
            &format_bytes_human(detail.bytes),
            Style::default()
                .fg(pal.accent_primary)
                .add_modifier(Modifier::BOLD),
            &detail.subtitle,
            w,
            compact_text,
            pal,
        );
        lines.extend(detail_kv_lines(
            s.lbl_details,
            label_w,
            &detail.description,
            Style::default().fg(pal.fg_primary),
            pal,
            w,
        ));
        frame.render_widget(Paragraph::new(lines), area);
        return;
    };

    let sub = if let Some(ref svc) = p.service_name {
        format!(
            "{} · {}",
            svc,
            p.relation.map(|r| relation_label(lang, r)).unwrap_or("-")
        )
    } else {
        format!(
            "{} · PID {}",
            p.relation.map(|r| relation_label(lang, r)).unwrap_or("-"),
            p.pid
        )
    };
    let mut lines = detail_header_lines(
        "◆ ",
        if p.write_bps > 0 {
            pal.warn
        } else {
            pal.accent_primary
        },
        &p.name,
        &format!("PID {}", p.pid),
        Style::default()
            .fg(pal.accent_primary)
            .add_modifier(Modifier::BOLD),
        &sub,
        w,
        compact_text,
        pal,
    );

    if !compact_text {
        lines.push(detail_section_divider(
            s.detail_sec_io,
            w,
            Style::default()
                .fg(pal.accent_primary)
                .add_modifier(Modifier::BOLD),
            pal.border_dim,
        ));
    }

    let scale_max = p.write_bps.max(p.read_bps).max(1_048_576);
    let write_col = if p.write_bps >= 5_000_000 {
        pal.danger
    } else if p.write_bps > 0 {
        pal.warn
    } else {
        pal.fg_muted
    };
    let read_col = if p.read_bps > 0 {
        pal.accent_primary
    } else {
        pal.fg_muted
    };
    let show_bars = w >= 38 && !compact_text;
    lines.push(rate_bar_line(
        s.lbl_write_rate,
        label_w,
        p.write_bps,
        scale_max,
        write_col,
        pal.grad_bar_warn,
        pal,
        w,
        show_bars,
    ));
    lines.push(rate_bar_line(
        s.lbl_read_rate,
        label_w,
        p.read_bps,
        scale_max,
        read_col,
        [pal.accent_primary, pal.accent_tertiary, pal.accent_secondary],
        pal,
        w,
        show_bars,
    ));

    lines.extend(detail_kv_lines(
        if lang == Language::Es { "Sesión Esc." } else { "Session W" },
        label_w,
        &format_bytes_human(p.session_written_bytes),
        Style::default().fg(pal.fg_primary),
        pal,
        w,
    ));
    if compact_text {
        lines.extend(detail_kv_lines(
            "Total R / W",
            label_w,
            &format!(
                "{} / {}",
                format_bytes_human(p.total_read_bytes),
                format_bytes_human(p.total_written_bytes)
            ),
            pal.muted_style(),
            pal,
            w,
        ));
    } else {
        lines.extend(detail_kv_lines(
            if lang == Language::Es { "Total Esc." } else { "Total Write" },
            label_w,
            &format_bytes_human(p.total_written_bytes),
            Style::default().fg(pal.fg_primary),
            pal,
            w,
        ));
        lines.extend(detail_kv_lines(
            if lang == Language::Es { "Total Lect." } else { "Total Read" },
            label_w,
            &format_bytes_human(p.total_read_bytes),
            Style::default().fg(pal.fg_primary),
            pal,
            w,
        ));
    }

    if !compact_text {
        lines.push(Line::from(""));
        lines.push(detail_section_divider(
            s.detail_sec_proc,
            w,
            Style::default()
                .fg(pal.accent_secondary)
                .add_modifier(Modifier::BOLD),
            pal.border_dim,
        ));
    }

    let pid_val = if let Some(ref svc) = p.service_name {
        format!("{} ({})", p.pid, svc)
    } else {
        p.pid.to_string()
    };
    lines.extend(detail_kv_lines(
        "PID",
        label_w,
        &pid_val,
        Style::default().fg(pal.fg_primary),
        pal,
        w,
    ));
    let rel_str = p.relation.map(|r| relation_label(lang, r)).unwrap_or("-");
    let rel_st = match p.relation {
        Some(FolderRelation::OpenHandle) => {
            Style::default().fg(pal.warn).add_modifier(Modifier::BOLD)
        }
        Some(_) => Style::default().fg(pal.accent_secondary),
        None => pal.muted_style(),
    };
    lines.extend(detail_kv_lines(
        if lang == Language::Es { "Relación" } else { "Relation" },
        label_w,
        rel_str,
        rel_st,
        pal,
        w,
    ));

    if let Some(ref lbl) = p.matched_folder_label {
        lines.extend(detail_kv_lines(
            if lang == Language::Es { "Carpeta" } else { "Folder" },
            label_w,
            lbl,
            Style::default().fg(pal.accent_primary),
            pal,
            w,
        ));
    }
    if !detail.path.as_os_str().is_empty() {
        lines.extend(detail_kv_lines(
            s.lbl_path,
            label_w,
            &detail.path.display().to_string(),
            Style::default().fg(pal.fg_primary),
            pal,
            w,
        ));
    }
    if let Some(ref ep) = p.exe_path {
        if ep != &detail.path {
            lines.extend(detail_kv_lines(
                if lang == Language::Es { "Ejecutable" } else { "Executable" },
                label_w,
                &ep.display().to_string(),
                pal.muted_style(),
                pal,
                w,
            ));
        }
    }

    let meta_h = (lines.len() as u16).saturating_add(if !compact_text { 1 } else { 0 });
    if area.height >= meta_h.saturating_add(4) {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(meta_h), Constraint::Min(4)])
            .split(area);
        frame.render_widget(Paragraph::new(lines), split[0]);

        let siblings: Vec<&ProcessActivity> = if !detail.path.as_os_str().is_empty() {
            state
                .processes_for_path(&detail.path)
                .into_iter()
                .filter(|other| other.pid != p.pid)
                .collect()
        } else {
            Vec::new()
        };

        if !siblings.is_empty() {
            let hdr = format!("─ {} ({}) ", s.detail_sec_siblings, siblings.len());
            render_process_table_slice(
                frame,
                split[1],
                state,
                pal,
                &hdr,
                Style::default().fg(pal.warn).add_modifier(Modifier::BOLD),
                &siblings,
            );
        } else {
            let active = state.active_io_processes();
            let hdr = format!("─ {} ", s.detail_procs_disk_hdr);
            render_process_table_slice(
                frame,
                split[1],
                state,
                pal,
                &hdr,
                Style::default()
                    .fg(pal.accent_primary)
                    .add_modifier(Modifier::BOLD),
                &active,
            );
        }
    } else {
        frame.render_widget(Paragraph::new(lines), area);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_diag_detail_body(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    pal: &ThemePalette,
    detail: &crate::tui::state::ItemDetail,
    has_path: bool,
    w: usize,
    label_w: usize,
    compact_text: bool,
) {
    let lang = state.lang;
    let s = tr(lang);
    let diag = state.diagnostics.as_ref();
    let row = state.filtered_diag_rows().get(state.selected_row).copied();

    if let (Some(diag), Some(row)) = (diag, row) {
        match row {
            DiagRow::Partition { disk_idx, part_idx } => {
                if let (Some(d), Some(p)) = (
                    diag.disks.get(disk_idx),
                    diag.disks.get(disk_idx).and_then(|dd| dd.partitions.get(part_idx)),
                ) {
                    let mut lines = detail_header_lines(
                        "◈ ",
                        pal.accent_primary,
                        &detail.name,
                        &p.file_system,
                        Style::default()
                            .fg(pal.accent_primary)
                            .add_modifier(Modifier::BOLD),
                        &format!("{} · {}", d.model, detail.subtitle),
                        w,
                        compact_text,
                        pal,
                    );
                    let pct = if p.total_bytes > 0 {
                        ((p.used_bytes as f64 / p.total_bytes as f64) * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                    lines.extend(detail_kv_lines(
                        s.used_lbl,
                        label_w,
                        &format!(
                            "{} / {} ({:.1}%)",
                            format_bytes_human(p.used_bytes),
                            format_bytes_human(p.total_bytes),
                            pct
                        ),
                        Style::default().fg(pal.fg_primary),
                        pal,
                        w,
                    ));
                    if w >= 40 && !compact_text {
                        let bar_w = w.saturating_sub(label_w + 4).clamp(8, 22);
                        let filled = ((pct / 100.0) * bar_w as f64).round() as usize;
                        let stops = if pct >= 88.0 {
                            pal.grad_bar_crit
                        } else if pct >= 72.0 {
                            pal.grad_bar_warn
                        } else {
                            pal.grad_bar_ok
                        };
                        let mut bspans = vec![Span::raw(" ".repeat(label_w + 2))];
                        bspans.extend(gradient_bar_spans(
                            bar_w,
                            filled,
                            None,
                            stops,
                            pal.border_dim,
                            pal.fg_primary,
                            None,
                            pal.fg_on_accent,
                        ));
                        lines.push(Line::from(bspans));
                    }
                    lines.extend(detail_kv_lines(
                        s.free_lbl,
                        label_w,
                        &format_bytes_human(p.free_bytes),
                        Style::default().fg(pal.health_ok),
                        pal,
                        w,
                    ));
                    let (align_val, align_st) = match p.aligned_4k {
                        Some(true) => (s.diag_aligned_ok, Style::default().fg(pal.health_ok)),
                        Some(false) => (s.diag_aligned_bad, Style::default().fg(pal.danger)),
                        None => ("-", pal.muted_style()),
                    };
                    lines.extend(detail_kv_lines(
                        s.lbl_alignment,
                        label_w,
                        align_val,
                        align_st,
                        pal,
                        w,
                    ));
                    let clus = p
                        .cluster_bytes
                        .map(|c| {
                            if c >= 1024 {
                                format!("{} KB ({} B)", c / 1024, c)
                            } else {
                                format!("{} B", c)
                            }
                        })
                        .unwrap_or_else(|| "-".into());
                    lines.extend(detail_kv_lines(
                        s.lbl_cluster,
                        label_w,
                        &clus,
                        Style::default().fg(pal.fg_primary),
                        pal,
                        w,
                    ));
                    if let Some(ref mp) = p.mount {
                        if let Some(b) = state.bench_results.get(mp) {
                            lines.extend(detail_kv_lines(
                                s.lbl_bench,
                                label_w,
                                &format!(
                                    "W {:.1} MB/s · R {:.1} MB/s",
                                    b.seq_write_mb_s, b.seq_read_mb_s
                                ),
                                Style::default()
                                    .fg(pal.accent_primary)
                                    .add_modifier(Modifier::BOLD),
                                pal,
                                w,
                            ));
                        }
                    }

                    split_and_render_with_processes(
                        frame,
                        area,
                        lines,
                        has_path,
                        &detail.path,
                        state,
                        pal,
                        compact_text,
                    );
                    return;
                }
            }
            DiagRow::Disk(di) => {
                if let Some(d) = diag.disks.get(di) {
                    let mut lines = detail_header_lines(
                        if crate::diagnostics::is_usb_or_removable_disk(d) {
                            "◈ "
                        } else {
                            "◆ "
                        },
                        pal.accent_primary,
                        &d.model,
                        &format_bytes_human(d.size_bytes),
                        Style::default()
                            .fg(pal.accent_primary)
                            .add_modifier(Modifier::BOLD),
                        &detail.subtitle,
                        w,
                        compact_text,
                        pal,
                    );
                    lines.extend(detail_kv_lines(
                        s.lbl_bus_media,
                        label_w,
                        &format!("{} · {}", bus_label(d.bus_type), media_label(lang, d.media_kind)),
                        Style::default().fg(pal.accent_primary),
                        pal,
                        w,
                    ));
                    let sec = match (d.logical_sector_bytes, d.physical_sector_bytes) {
                        (Some(l), Some(p)) => format!("{} / {} B", l, p),
                        (Some(l), None) => format!("{} B", l),
                        _ => "-".into(),
                    };
                    lines.extend(detail_kv_lines(
                        s.lbl_sectors,
                        label_w,
                        &sec,
                        Style::default().fg(pal.fg_primary),
                        pal,
                        w,
                    ));
                    let (trim_txt, trim_st) = match d.trim_supported {
                        Some(true) => (s.diag_trim_yes, Style::default().fg(pal.health_ok)),
                        Some(false) => (s.diag_trim_no, Style::default().fg(pal.warn)),
                        None => ("-", pal.muted_style()),
                    };
                    lines.extend(detail_kv_lines(s.lbl_trim, label_w, trim_txt, trim_st, pal, w));
                    let smart_st = match d.smart.status {
                        SmartStatus::Healthy => Style::default().fg(pal.health_ok),
                        SmartStatus::Warning | SmartStatus::RequiresElevation => {
                            Style::default().fg(pal.warn)
                        }
                        SmartStatus::Critical => Style::default().fg(pal.danger),
                        SmartStatus::Unsupported | SmartStatus::Unknown => pal.muted_style(),
                    };
                    let temp = d
                        .smart
                        .temperature_c
                        .map(|t| format!(" · {} °C", t))
                        .unwrap_or_default();
                    lines.extend(detail_kv_lines(
                        s.lbl_smart,
                        label_w,
                        &format!(
                            "{}{} ({})",
                            smart_status_label(lang, d.smart.status),
                            temp,
                            d.smart.source
                        ),
                        smart_st,
                        pal,
                        w,
                    ));
                    if let Some(ref note) = d.smart.note {
                        lines.extend(detail_kv_lines(
                            s.lbl_notes,
                            label_w,
                            note,
                            pal.muted_style(),
                            pal,
                            w,
                        ));
                    }
                    lines.extend(detail_kv_lines(
                        s.lbl_path,
                        label_w,
                        &d.device_path,
                        pal.muted_style(),
                        pal,
                        w,
                    ));
                    if let Some(ref fw) = d.firmware {
                        lines.extend(detail_kv_lines(
                            "Firmware",
                            label_w,
                            fw,
                            pal.muted_style(),
                            pal,
                            w,
                        ));
                    }
                    if !d.partitions.is_empty() && !compact_text {
                        lines.push(Line::from(""));
                        lines.push(detail_section_divider(
                            s.detail_sec_parts,
                            w,
                            Style::default()
                                .fg(pal.accent_secondary)
                                .add_modifier(Modifier::BOLD),
                            pal.border_dim,
                        ));
                        for p in &d.partitions {
                            let mp = p.mount.as_deref().unwrap_or(&p.device_path);
                            let align_ok = match p.aligned_4k {
                                Some(true) => "4K:OK",
                                Some(false) => "4K:▲",
                                None => "4K:-",
                            };
                            let val = format!(
                                "{} · {} · {}",
                                p.file_system,
                                format_bytes_human(p.total_bytes),
                                align_ok
                            );
                            lines.extend(detail_kv_lines(
                                mp,
                                label_w,
                                &val,
                                Style::default().fg(pal.fg_primary),
                                pal,
                                w,
                            ));
                        }
                    }
                    frame.render_widget(Paragraph::new(lines), area);
                    return;
                }
            }
        }
    }

    render_storage_detail_body(
        frame,
        area,
        state,
        pal,
        detail,
        has_path,
        w,
        label_w,
        compact_text,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_storage_detail_body(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    pal: &ThemePalette,
    detail: &crate::tui::state::ItemDetail,
    has_path: bool,
    w: usize,
    label_w: usize,
    compact_text: bool,
) {
    let lang = state.lang;
    let s = tr(lang);
    let (icon, icon_col) = match detail.kind {
        Some(k) => (
            match k {
                crate::models::EntryKind::Cache => "● ",
                crate::models::EntryKind::Temp => "▪ ",
                crate::models::EntryKind::Trash => "○ ",
                crate::models::EntryKind::Residual => "▲ ",
                crate::models::EntryKind::VirtualDisk => "◆ ",
                crate::models::EntryKind::Protected => "× ",
            },
            pal.kind_color(k),
        ),
        None => ("◈ ", pal.accent_primary),
    };

    let mut lines = detail_header_lines(
        icon,
        icon_col,
        &detail.name,
        &format_bytes_human(detail.bytes),
        Style::default()
            .fg(pal.accent_primary)
            .add_modifier(Modifier::BOLD),
        &detail.subtitle,
        w,
        compact_text,
        pal,
    );

    let pct_of_disk = state
        .active_disk()
        .filter(|d| d.total_bytes > 0)
        .map(|d| ((detail.bytes as f64 / d.total_bytes as f64) * 100.0).clamp(0.0, 100.0));
    let size_txt = match pct_of_disk {
        Some(pct) => format!("{} ({:.1}%)", format_bytes_human(detail.bytes), pct),
        None => format_bytes_human(detail.bytes),
    };
    lines.extend(detail_kv_lines(
        s.lbl_size,
        label_w,
        &size_txt,
        Style::default()
            .fg(pal.accent_primary)
            .add_modifier(Modifier::BOLD),
        pal,
        w,
    ));
    if let Some(pct) = pct_of_disk {
        if w >= 40 && !compact_text && detail.bytes > 0 {
            let bar_w = w.saturating_sub(label_w + 4).clamp(8, 22);
            let filled = ((pct / 100.0) * bar_w as f64).round().max(1.0) as usize;
            let stops = [icon_col, pal.accent_primary, pal.accent_secondary];
            let mut bspans = vec![Span::raw(" ".repeat(label_w + 2))];
            bspans.extend(gradient_bar_spans(
                bar_w,
                filled,
                None,
                stops,
                pal.border_dim,
                pal.fg_primary,
                None,
                pal.fg_on_accent,
            ));
            lines.push(Line::from(bspans));
        }
    }

    if let Some(k) = detail.kind {
        let ktxt = if compact_text {
            kind_label(lang, k)
        } else {
            kind_badge(lang, k)
        };
        lines.extend(detail_kv_lines(
            s.lbl_kind,
            label_w,
            ktxt,
            Style::default()
                .fg(pal.kind_color(k))
                .add_modifier(Modifier::BOLD),
            pal,
            w,
        ));
    }

    if let Some(ref ce) = detail.clean_entry {
        let mode_lbl = match (&ce.clean_method, lang) {
            (CleanMethod::DeleteContents, Language::En) => "Delete contents",
            (CleanMethod::DeleteContents, Language::Es) => "Vaciar contenido",
            (CleanMethod::DeletePath, Language::En) => "Delete path",
            (CleanMethod::DeletePath, Language::Es) => "Eliminar ruta",
            (CleanMethod::EmptyTrash, Language::En) => "Empty Trash",
            (CleanMethod::EmptyTrash, Language::Es) => "Vaciar Papelera",
            (CleanMethod::Command { .. }, Language::En) => "Whitelisted command",
            (CleanMethod::Command { .. }, Language::Es) => "Comando seguro",
            (CleanMethod::ManualOnly { .. }, Language::En) => "Manual only",
            (CleanMethod::ManualOnly { .. }, Language::Es) => "Solo manual",
        };
        lines.extend(detail_kv_lines(
            if lang == Language::Es { "Limpieza" } else { "Action" },
            label_w,
            mode_lbl,
            Style::default().fg(pal.fg_primary),
            pal,
            w,
        ));
    }

    if has_path {
        lines.extend(detail_kv_lines(
            s.lbl_path,
            label_w,
            &detail.path.display().to_string(),
            Style::default().fg(pal.fg_primary),
            pal,
            w,
        ));
    }
    lines.extend(detail_kv_lines(
        s.lbl_details,
        label_w,
        &detail.description,
        Style::default().fg(pal.fg_primary),
        pal,
        w,
    ));

    if let Some(ref notes) = detail.notes {
        lines.extend(detail_kv_lines(
            s.lbl_notes,
            label_w,
            notes,
            pal.muted_style(),
            pal,
            w,
        ));
    }

    if let Some(ref ws) = detail.write_stats {
        if compact_text {
            lines.extend(detail_kv_lines(
                s.lbl_writes,
                label_w,
                &format!(
                    "{} {} · 7d {} · 30d {}",
                    ws.file_count,
                    s.items_word,
                    format_bytes_human(ws.bytes_last_7d),
                    format_bytes_human(ws.bytes_last_30d)
                ),
                Style::default().fg(pal.accent_primary),
                pal,
                w,
            ));
        } else {
            lines.push(Line::from(""));
            lines.push(detail_section_divider(
                s.detail_sec_writes,
                w,
                Style::default()
                    .fg(pal.accent_primary)
                    .add_modifier(Modifier::BOLD),
                pal.border_dim,
            ));
            lines.extend(detail_kv_lines(
                s.lbl_writes,
                label_w,
                &format!("{} {}", ws.file_count, s.items_word),
                Style::default().fg(pal.fg_primary),
                pal,
                w,
            ));
            let base = ws.bytes_last_30d.max(ws.bytes_last_7d).max(1);
            let mut l7 = vec![
                Span::styled(format!(" {:<lw$} ", "7d", lw = label_w), pal.muted_style()),
                Span::styled(
                    format!("{:<11}", format_bytes_human(ws.bytes_last_7d)),
                    Style::default().fg(pal.accent_primary),
                ),
            ];
            if w >= 38 {
                let bw = w.saturating_sub(label_w + 15).clamp(6, 16);
                let ratio = (ws.bytes_last_7d as f64 / base as f64).clamp(0.0, 1.0);
                let filled = if ws.bytes_last_7d == 0 {
                    0
                } else {
                    (ratio * bw as f64).round().max(1.0) as usize
                };
                l7.push(Span::raw(" "));
                l7.extend(gradient_bar_spans(
                    bw,
                    filled,
                    None,
                    pal.grad_bar_ok,
                    pal.border_dim,
                    pal.fg_primary,
                    None,
                    pal.fg_on_accent,
                ));
            }
            lines.push(Line::from(l7));
            lines.extend(detail_kv_lines(
                "30d",
                label_w,
                &format_bytes_human(ws.bytes_last_30d),
                Style::default().fg(pal.fg_primary),
                pal,
                w,
            ));
        }
    }

    split_and_render_with_processes(
        frame,
        area,
        lines,
        has_path,
        &detail.path,
        state,
        pal,
        compact_text,
    );
}

#[allow(clippy::too_many_arguments)]
fn split_and_render_with_processes(
    frame: &mut Frame,
    area: Rect,
    lines: Vec<Line<'static>>,
    has_path: bool,
    path: &std::path::Path,
    state: &AppState,
    pal: &ThemePalette,
    compact_text: bool,
) {
    if !has_path {
        frame.render_widget(Paragraph::new(lines), area);
        return;
    }
    let meta_raw = lines.len() as u16;
    let meta_pad = meta_raw.saturating_add(if !compact_text { 1 } else { 0 });
    if area.height >= meta_pad.saturating_add(4) {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(meta_pad), Constraint::Min(4)])
            .split(area);
        frame.render_widget(Paragraph::new(lines), split[0]);
        render_detail_process_table(frame, split[1], state, pal, path);
    } else if area.height >= meta_raw.saturating_add(2) && area.height >= 6 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(meta_raw), Constraint::Min(2)])
            .split(area);
        frame.render_widget(Paragraph::new(lines), split[0]);
        render_detail_process_table(frame, split[1], state, pal, path);
    } else if area.height >= 6 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(2)])
            .split(area);
        frame.render_widget(Paragraph::new(lines), split[0]);
        render_detail_process_table(frame, split[1], state, pal, path);
    } else {
        frame.render_widget(Paragraph::new(lines), area);
    }
}

fn render_detail_process_table(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    pal: &ThemePalette,
    target_path: &std::path::Path,
) {
    if area.height == 0 || area.width < 12 {
        return;
    }
    let lang = state.lang;
    let s = tr(lang);
    let w = area.width as usize;

    let linked = state.processes_for_path(target_path);
    let showing_folder = !linked.is_empty();
    let active_fallback: Vec<&ProcessActivity> = if showing_folder {
        Vec::new()
    } else {
        state.active_io_processes()
    };
    let list: &[&ProcessActivity] = if showing_folder {
        &linked
    } else {
        &active_fallback
    };

    if area.height < 4 {
        let mut lines = Vec::new();
        if showing_folder {
            let preview: Vec<String> = linked
                .iter()
                .take(2)
                .map(|p| {
                    format!(
                        "{} ({}/{})",
                        p.name,
                        format_rate_human(p.write_bps),
                        format_rate_human(p.read_bps)
                    )
                })
                .collect();
            lines.push(Line::from(Span::styled(
                truncate_str(&format!("{}: {}", s.detail_procs_folder_hdr, linked.len()), w),
                Style::default().fg(pal.warn).add_modifier(Modifier::BOLD),
            )));
            if area.height >= 2 {
                lines.push(Line::from(Span::styled(
                    truncate_str(&format!("  {}", preview.join(", ")), w),
                    Style::default().fg(pal.fg_primary),
                )));
            }
        } else {
            lines.push(Line::from(Span::styled(
                truncate_str(&format!("{}: 0", s.lbl_active_procs), w),
                pal.muted_style(),
            )));
            if area.height >= 2 {
                let txt = if let Some(top) = active_fallback.first() {
                    format!(
                        "  I/O: {} ({} / {})",
                        top.name,
                        format_rate_human(top.write_bps),
                        format_rate_human(top.read_bps)
                    )
                } else {
                    format!("  {}", s.detail_procs_none)
                };
                lines.push(Line::from(Span::styled(
                    truncate_str(&txt, w),
                    pal.muted_style(),
                )));
            }
        }
        frame.render_widget(Paragraph::new(lines), area);
        return;
    }

    let (title_prefix, title_style) = if showing_folder {
        (
            format!("─ {} ({}) ", s.detail_procs_folder_hdr, linked.len()),
            Style::default().fg(pal.warn).add_modifier(Modifier::BOLD),
        )
    } else {
        (
            format!("─ {}: 0 · {} ", s.lbl_active_procs, s.detail_procs_disk_hdr),
            Style::default()
                .fg(pal.accent_primary)
                .add_modifier(Modifier::BOLD),
        )
    };
    render_process_table_slice(frame, area, state, pal, &title_prefix, title_style, list);
}

fn render_process_table_slice(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    pal: &ThemePalette,
    title_prefix: &str,
    title_style: Style,
    list: &[&ProcessActivity],
) {
    if area.height == 0 || area.width < 12 {
        return;
    }
    let lang = state.lang;
    let s = tr(lang);
    let w = area.width as usize;

    let mut rows: Vec<Line> = Vec::with_capacity(area.height as usize);
    let clean_title = title_prefix.trim_start_matches('─').trim_start();
    rows.push(detail_section_divider(
        clean_title.trim_end(),
        w,
        title_style,
        pal.border_dim,
    ));

    if list.is_empty() {
        rows.push(Line::from(Span::styled(
            truncate_str(&format!("  {}", s.detail_procs_none), w),
            pal.muted_style(),
        )));
        frame.render_widget(Paragraph::new(rows), area);
        return;
    }

    let show_pid = w >= 50;
    let show_rel = w >= 50;
    let rate_w = if w >= 34 { 9 } else { 8 };
    let fixed_w = (if show_pid { 7 } else { 0 }) + (rate_w + 1) * 2 + (if show_rel { 7 } else { 0 });
    let name_w = w.saturating_sub(fixed_w + 1).max(8);

    let mut hdr_parts = Vec::new();
    if show_pid {
        hdr_parts.push(Span::styled(format!("{:>6} ", "PID"), pal.muted_style()));
    }
    let proc_hdr = if lang == Language::Es { "Proceso" } else { "Process" };
    hdr_parts.push(Span::styled(
        format!("{:<nw$} ", truncate_str(proc_hdr, name_w), nw = name_w),
        pal.muted_style().add_modifier(Modifier::BOLD),
    ));
    hdr_parts.push(Span::styled(
        format!(
            "{:>rw$} ",
            if w >= 34 { s.lbl_write_rate } else { "W/s" },
            rw = rate_w
        ),
        pal.muted_style(),
    ));
    hdr_parts.push(Span::styled(
        format!(
            "{:>rw$}",
            if w >= 34 { s.lbl_read_rate } else { "R/s" },
            rw = rate_w
        ),
        pal.muted_style(),
    ));
    if show_rel {
        hdr_parts.push(Span::styled(format!(" {:<6}", "Rel"), pal.muted_style()));
    }
    rows.push(Line::from(hdr_parts));

    let max_rows = area.height.saturating_sub(2) as usize;
    let has_more = list.len() > max_rows && max_rows >= 2;
    let show_count = if has_more { max_rows - 1 } else { max_rows.min(list.len()) };

    for p in list.iter().take(show_count) {
        let mut rspans = Vec::new();
        if show_pid {
            rspans.push(Span::styled(format!("{:>6} ", p.pid), pal.muted_style()));
        }
        rspans.push(Span::styled(
            format!("{:<nw$} ", truncate_str(&p.name, name_w), nw = name_w),
            Style::default().fg(pal.fg_primary),
        ));
        let write_col = if p.write_bps >= 5_000_000 {
            pal.danger
        } else if p.write_bps > 0 {
            pal.warn
        } else {
            pal.fg_muted
        };
        let read_col = if p.read_bps > 0 {
            pal.accent_primary
        } else {
            pal.fg_muted
        };
        rspans.push(Span::styled(
            format!(
                "{:>rw$} ",
                truncate_str(&format_rate_human(p.write_bps), rate_w),
                rw = rate_w
            ),
            Style::default().fg(write_col),
        ));
        rspans.push(Span::styled(
            format!(
                "{:>rw$}",
                truncate_str(&format_rate_human(p.read_bps), rate_w),
                rw = rate_w
            ),
            Style::default().fg(read_col),
        ));
        if show_rel {
            let rel_txt = p.relation.map(|r| relation_label(lang, r)).unwrap_or("-");
            let rel_col = match p.relation {
                Some(FolderRelation::OpenHandle) => pal.warn,
                Some(_) => pal.accent_secondary,
                None => pal.fg_muted,
            };
            rspans.push(Span::styled(
                format!(" {:<6}", truncate_str(rel_txt, 6)),
                Style::default().fg(rel_col),
            ));
        }
        rows.push(Line::from(rspans));
    }

    if has_more {
        let rem = list.len().saturating_sub(show_count);
        let more_txt = format!("  +{} {}", rem, s.detail_procs_more);
        rows.push(Line::from(Span::styled(
            truncate_str(&more_txt, w),
            pal.muted_style(),
        )));
    }

    frame.render_widget(Paragraph::new(rows), area);
}

fn render_simulator_bar(
    frame: &mut Frame,
    area: Rect,
    state: &mut AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let s = tr(state.lang);
    let selected = state.selected_cache_items();
    let count = selected.len();
    let sum = state.selected_bytes_sum();
    let (proj_free, proj_pct) = state.projected_free_after_selection();

    let btn_lbl = if count > 0 {
        if mode == LayoutMode::Compact {
            format!(" × {} ({}) ", count, format_bytes_human(sum))
        } else {
            format!(
                " × {} {} ({}) ",
                s.btn_delete_n,
                count,
                format_bytes_human(sum)
            )
        }
    } else if mode == LayoutMode::Compact {
        " × Delete ".to_string()
    } else {
        s.btn_delete_sel.to_string()
    };
    let btn_w = btn_lbl.chars().count() as u16 + 1;

    let sim_text = if mode == LayoutMode::Compact {
        format!(
            " {}: {} ({}) → {} ({:.1}%)",
            s.sim_selected,
            count,
            format_bytes_human(sum),
            format_bytes_human(proj_free),
            proj_pct
        )
    } else {
        format!(
            " {}: {} ({})  →  {}: {} ({:.1}%)",
            s.sim_selected,
            count,
            format_bytes_human(sum),
            s.sim_est_free,
            format_bytes_human(proj_free),
            proj_pct
        )
    };
    let max_sim = area.width.saturating_sub(btn_w + 1) as usize;
    let sim_trimmed = truncate_str(&sim_text, max_sim);
    let pad = area
        .width
        .saturating_sub(sim_trimmed.chars().count() as u16 + btn_w) as usize;

    let mut row2 = vec![
        Span::styled(
            sim_trimmed,
            Style::default()
                .fg(if count > 0 { pal.health_ok } else { pal.fg_primary })
                .bg(pal.bg_panel)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ".repeat(pad), Style::default().bg(pal.bg_panel)),
    ];
    let btn_y = area.bottom().saturating_sub(1);
    let mut bx = area.x + area.width.saturating_sub(btn_w);
    let btn_st = if count > 0 {
        pal.button_style(pal.bg_button_danger)
    } else {
        pal.button_style(pal.bg_button)
    };
    add_hit_button(
        &mut row2,
        &mut state.hit_map,
        &mut bx,
        btn_y,
        area,
        btn_lbl,
        btn_st,
        HitAction::DeleteCheckedSelection,
    );

    if area.height >= 2 {
        let toast_line = if let Some(ref toast) = state.status_toast {
            Line::from(Span::styled(
                truncate_str(&format!(" · {}", toast), area.width as usize),
                Style::default().fg(pal.warn),
            ))
        } else {
            Line::from(Span::styled(
                truncate_str(s.sim_hint, area.width as usize),
                pal.muted_style(),
            ))
        };
        frame.render_widget(Paragraph::new(vec![toast_line, Line::from(row2)]), area);
    } else {
        frame.render_widget(Paragraph::new(Line::from(row2)), area);
    }
}

fn render_footer(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    pal: &ThemePalette,
    mode: LayoutMode,
) {
    let s = tr(state.lang);
    let raw = if state.search_focused {
        s.footer_search
    } else if mode.is_tight() {
        s.footer_compact
    } else {
        s.footer_normal
    };
    let text = truncate_str(raw, area.width as usize);
    frame.render_widget(Paragraph::new(text).style(pal.muted_style()), area);
}

#[allow(clippy::too_many_arguments)]
fn render_margin_modal(
    frame: &mut Frame,
    area: Rect,
    lang: Language,
    pal: &ThemePalette,
    input: String,
    error: Option<String>,
    hit_map: &mut Vec<(Rect, HitAction)>,
) {
    let s = tr(lang);
    let rect = responsive_modal_rect(64, 13, area);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(pal.accent_primary))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(s.modal_margin_title, pal.title_style()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.width < 12 || inner.height < 6 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(1)])
        .split(inner);

    let mut lines = vec![
        Line::from(truncate_str(s.modal_margin_prompt, chunks[0].width as usize)),
        Line::from(""),
    ];

    let preset_y = chunks[0].y + 2;
    let mut preset_spans = vec![Span::raw(" ")];
    let mut px = chunks[0].x + 1;
    for preset in ["10%", "15%", "20%", "100GB", "150GB"] {
        add_hit_button(
            &mut preset_spans,
            hit_map,
            &mut px,
            preset_y,
            chunks[0],
            format!(" {} ", preset),
            pal.button_style(pal.bg_button),
            HitAction::SetMarginPreset(preset),
        );
        if px < chunks[0].right() {
            preset_spans.push(Span::raw(" "));
            px = px.saturating_add(1);
        }
    }
    lines.push(Line::from(preset_spans));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(s.modal_margin_value, pal.muted_style()),
        Span::styled(
            format!(" {}_ ", input),
            Style::default()
                .bg(pal.bg_selected)
                .fg(pal.fg_primary)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    if chunks[0].height >= 7 {
        lines.push(Line::from(""));
    }
    if let Some(err) = error {
        lines.push(Line::from(Span::styled(
            truncate_str(&format!(" × {}", err), chunks[0].width as usize),
            Style::default().fg(pal.danger),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            truncate_str(s.modal_margin_note, chunks[0].width as usize),
            pal.muted_style(),
        )));
    }
    frame.render_widget(Paragraph::new(lines), chunks[0]);

    let btn_y = chunks[1].y;
    let mut btns = vec![Span::raw(" ")];
    let mut bx = chunks[1].x + 1;
    add_hit_button(
        &mut btns,
        hit_map,
        &mut bx,
        btn_y,
        chunks[1],
        s.btn_save.into(),
        pal.button_style(pal.bg_button_primary),
        HitAction::SaveMarginModal,
    );
    if bx < chunks[1].right() {
        btns.push(Span::raw("  "));
        bx = bx.saturating_add(2);
    }
    add_hit_button(
        &mut btns,
        hit_map,
        &mut bx,
        btn_y,
        chunks[1],
        s.btn_cancel.into(),
        pal.button_style(pal.bg_button),
        HitAction::CloseModal,
    );
    frame.render_widget(Paragraph::new(Line::from(btns)), chunks[1]);
}

#[allow(clippy::too_many_arguments)]
fn render_confirm_modal(
    frame: &mut Frame,
    area: Rect,
    lang: Language,
    pal: &ThemePalette,
    items: Vec<CacheEntry>,
    mode: DeleteMode,
    focus_cancel: bool,
    hit_map: &mut Vec<(Rect, HitAction)>,
) {
    let s = tr(lang);
    let total: u64 = items.iter().map(|i| i.bytes).sum();
    let h = (items.len() as u16 + 10)
        .min(area.height.saturating_sub(2))
        .max(11);
    let rect = responsive_modal_rect(72, h, area);
    frame.render_widget(Clear, rect);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(pal.warn))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(
            s.modal_confirm_title,
            Style::default().fg(pal.warn).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.width < 12 || inner.height < 6 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let mut lines = vec![
        Line::from(truncate_str(
            &format!(
                " {}: {} ({}) · audit.jsonl",
                s.modal_confirm_desc,
                items.len(),
                format_bytes_human(total)
            ),
            chunks[0].width as usize,
        )),
        Line::from(""),
    ];

    let max_list = chunks[0].height.saturating_sub(3) as usize;
    for it in items.iter().take(max_list) {
        let path_budget = (chunks[0].width as usize).saturating_sub(32).max(8);
        lines.push(Line::from(vec![
            Span::styled("  · ", Style::default().fg(pal.kind_color(it.kind))),
            Span::styled(
                format!("{:>9}  ", format_bytes_human(it.bytes)),
                Style::default().fg(pal.accent_primary),
            ),
            Span::styled(
                format!("{}  ", truncate_str(&it.name, 18)),
                Style::default().fg(pal.fg_primary),
            ),
            Span::styled(
                truncate_str(&it.path.display().to_string(), path_budget),
                pal.muted_style(),
            ),
        ]));
    }
    if items.len() > max_list && max_list > 0 {
        lines.push(Line::from(Span::styled(
            format!("  +{} {}", items.len() - max_list, s.items_word),
            pal.muted_style(),
        )));
    }
    frame.render_widget(Paragraph::new(lines), chunks[0]);

    let mode_y = chunks[1].y;
    let mut mode_spans = vec![Span::styled(s.modal_confirm_mode, pal.muted_style())];
    let mut mx = chunks[1].x + s.modal_confirm_mode.chars().count() as u16;
    add_hit_button(
        &mut mode_spans,
        hit_map,
        &mut mx,
        mode_y,
        chunks[1],
        s.btn_mode_trash.into(),
        pal.button_style(if mode == DeleteMode::Trash {
            pal.bg_button_primary
        } else {
            pal.bg_button
        }),
        HitAction::SetConfirmDeleteMode(DeleteMode::Trash),
    );
    if mx < chunks[1].right() {
        mode_spans.push(Span::raw(" "));
        mx = mx.saturating_add(1);
    }
    add_hit_button(
        &mut mode_spans,
        hit_map,
        &mut mx,
        mode_y,
        chunks[1],
        s.btn_mode_perm.into(),
        pal.button_style(if mode == DeleteMode::Permanent {
            pal.bg_button_danger
        } else {
            pal.bg_button
        }),
        HitAction::SetConfirmDeleteMode(DeleteMode::Permanent),
    );
    frame.render_widget(Paragraph::new(Line::from(mode_spans)), chunks[1]);

    let act_y = chunks[2].y;
    let mut act_spans = vec![Span::raw(" ")];
    let mut ax = chunks[2].x + 1;
    let cancel_lbl = if focus_cancel {
        format!(" [{}] ", s.btn_cancel.trim())
    } else {
        format!(" {} ", s.btn_cancel.trim())
    };
    let confirm_lbl = if !focus_cancel {
        format!(" [{}] ", s.btn_confirm.trim())
    } else {
        format!(" {} ", s.btn_confirm.trim())
    };
    add_hit_button(
        &mut act_spans,
        hit_map,
        &mut ax,
        act_y,
        chunks[2],
        cancel_lbl,
        pal.button_style(if focus_cancel {
            pal.bg_button_primary
        } else {
            pal.bg_button
        }),
        HitAction::CloseModal,
    );
    if ax < chunks[2].right() {
        act_spans.push(Span::raw("   "));
        ax = ax.saturating_add(3);
    }
    add_hit_button(
        &mut act_spans,
        hit_map,
        &mut ax,
        act_y,
        chunks[2],
        confirm_lbl,
        pal.button_style(pal.bg_button_danger),
        HitAction::ConfirmExecuteClean,
    );
    frame.render_widget(Paragraph::new(Line::from(act_spans)), chunks[2]);
}

fn render_help_modal(
    frame: &mut Frame,
    area: Rect,
    lang: Language,
    pal: &ThemePalette,
    shimmer: Option<f32>,
    hit_map: &mut Vec<(Rect, HitAction)>,
) {
    let s = tr(lang);
    let rect = responsive_modal_rect(76, 18, area);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(pal.accent_secondary))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(s.modal_help_title, pal.title_style()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.width < 12 || inner.height < 6 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(1)])
        .split(inner);

    let mut lines: Vec<Line> = Vec::new();
    if chunks[0].height >= 14 && chunks[0].width >= 29 {
        for mut l in logo_lines(true, pal, Some(pal.bg_panel), shimmer) {
            l.spans.insert(0, Span::raw("  "));
            lines.push(l);
        }
        lines.push(Line::from(""));
    }

    let w = chunks[0].width as usize;
    lines.extend([
        Line::from(Span::styled(
            truncate_str(s.help_mouse_hdr, w),
            Style::default()
                .fg(pal.accent_primary)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(truncate_str(s.help_mouse_1, w)),
        Line::from(truncate_str(s.help_mouse_2, w)),
        Line::from(truncate_str(s.help_mouse_3, w)),
        Line::from(""),
        Line::from(Span::styled(
            truncate_str(s.help_keys_hdr, w),
            Style::default()
                .fg(pal.accent_primary)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(truncate_str(s.help_keys_1, w)),
        Line::from(truncate_str(s.help_keys_2, w)),
        Line::from(""),
        Line::from(Span::styled(
            truncate_str(s.help_cli_hdr, w),
            Style::default()
                .fg(pal.accent_primary)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(truncate_str(s.help_cli_1, w)),
    ]);
    frame.render_widget(Paragraph::new(lines), chunks[0]);

    let btn_y = chunks[1].y;
    let mut spans = vec![Span::raw(" ")];
    let mut bx = chunks[1].x + 1;
    add_hit_button(
        &mut spans,
        hit_map,
        &mut bx,
        btn_y,
        chunks[1],
        s.btn_close.into(),
        pal.button_style(pal.bg_button_primary),
        HitAction::CloseModal,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), chunks[1]);
}

fn render_result_modal(
    frame: &mut Frame,
    area: Rect,
    lang: Language,
    pal: &ThemePalette,
    report: CleanReport,
    hit_map: &mut Vec<(Rect, HitAction)>,
) {
    let s = tr(lang);
    let rect = responsive_modal_rect(66, 14, area);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(pal.health_ok))
        .style(Style::default().bg(pal.bg_panel))
        .title(Span::styled(
            s.modal_result_title,
            Style::default()
                .fg(pal.health_ok)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.width < 12 || inner.height < 6 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(inner);

    let w = chunks[0].width as usize;
    let mut lines = vec![
        Line::from(truncate_str(
            &format!(
                " {}: {}  ({}: {})",
                s.modal_result_freed,
                format_bytes_human(report.total_freed_bytes),
                s.modal_result_skipped,
                report.total_skipped_items
            ),
            w,
        )),
        Line::from(""),
    ];
    let max_rows = chunks[0].height.saturating_sub(4) as usize;
    for r in report.results.iter().take(max_rows) {
        lines.push(Line::from(truncate_str(
            &format!("  [{}] {} — {}", r.status, format_bytes_human(r.bytes_freed), r.name),
            w,
        )));
    }
    if let Some(ref p) = report.audit_log_path {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            truncate_str(&format!(" Audit: {}", p.display()), w),
            pal.muted_style(),
        )));
    }
    frame.render_widget(Paragraph::new(lines), chunks[0]);

    let btn_y = chunks[1].y;
    let mut spans = vec![Span::raw(" ")];
    let mut bx = chunks[1].x + 1;
    add_hit_button(
        &mut spans,
        hit_map,
        &mut bx,
        btn_y,
        chunks[1],
        s.btn_close.into(),
        pal.button_style(pal.bg_button_primary),
        HitAction::CloseModal,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), chunks[1]);
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    if max_chars <= 3 {
        return s.chars().take(max_chars).collect();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}
