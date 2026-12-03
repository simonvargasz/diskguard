use ratatui::layout::{Constraint, Direction, Layout, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMode {
    /// Wide desktop terminal (>= 130x30): spacious two-pane layout + hero header card.
    Wide,
    /// Medium terminal (92..129 width, >= 22 height): side-by-side panes, standard labels.
    Medium,
    /// Half-screen snap (~66..91 width): stacked list + inspector so list gets full width.
    Half,
    /// Small/narrow terminal (< 66 width or < 18 height): single-pane list + Detail overlay.
    Compact,
}

impl LayoutMode {
    pub fn from_area(area: Rect) -> Self {
        if area.width >= 130 && area.height >= 30 {
            LayoutMode::Wide
        } else if area.width >= 92 && area.height >= 22 {
            LayoutMode::Medium
        } else if area.width >= 66 && area.height >= 18 {
            LayoutMode::Half
        } else {
            LayoutMode::Compact
        }
    }

    pub fn is_tight(self) -> bool {
        matches!(self, LayoutMode::Half | LayoutMode::Compact)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyLayout {
    SideBySide { list: Rect, detail: Rect },
    Stacked { list: Rect, detail: Rect },
    ListOnly { list: Rect },
}

pub fn split_body(area: Rect, mode: LayoutMode) -> BodyLayout {
    match mode {
        LayoutMode::Wide => {
            let split = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
                .split(area);
            BodyLayout::SideBySide {
                list: split[0],
                detail: split[1],
            }
        }
        LayoutMode::Medium => {
            let split = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
                .split(area);
            BodyLayout::SideBySide {
                list: split[0],
                detail: split[1],
            }
        }
        LayoutMode::Half => {
            if area.height >= 16 {
                let split = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
                    .split(area);
                BodyLayout::Stacked {
                    list: split[0],
                    detail: split[1],
                }
            } else {
                BodyLayout::ListOnly { list: area }
            }
        }
        LayoutMode::Compact => BodyLayout::ListOnly { list: area },
    }
}

pub fn responsive_modal_rect(preferred_pct_x: u16, preferred_h: u16, area: Rect) -> Rect {
    if area.width == 0 || area.height == 0 {
        return area;
    }
    let min_w = area.width.min(44);
    let max_w = area.width.saturating_sub(2).max(min_w).min(area.width);
    let target_w = ((area.width as u32 * preferred_pct_x as u32) / 100) as u16;
    let w = target_w.max(min_w).min(max_w);

    let min_h = area.height.min(8);
    let max_h = area.height.saturating_sub(2).max(min_h).min(area.height);
    let h = preferred_h.max(min_h).min(max_h);

    Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_all_four_breakpoints() {
        assert_eq!(
            LayoutMode::from_area(Rect::new(0, 0, 160, 45)),
            LayoutMode::Wide
        );
        assert_eq!(
            LayoutMode::from_area(Rect::new(0, 0, 100, 30)),
            LayoutMode::Medium
        );
        assert_eq!(
            LayoutMode::from_area(Rect::new(0, 0, 78, 28)),
            LayoutMode::Half
        );
        assert_eq!(
            LayoutMode::from_area(Rect::new(0, 0, 55, 18)),
            LayoutMode::Compact
        );
        assert_eq!(
            LayoutMode::from_area(Rect::new(0, 0, 120, 16)),
            LayoutMode::Compact
        );
    }

    #[test]
    fn split_body_and_modals_stay_inside_area() {
        for (w, h) in [(55u16, 18u16), (78, 28), (95, 32), (160, 45)] {
            let area = Rect::new(0, 0, w, h);
            let mode = LayoutMode::from_area(area);
            match split_body(area, mode) {
                BodyLayout::SideBySide { list, detail } | BodyLayout::Stacked { list, detail } => {
                    assert!(list.right() <= area.right() && list.bottom() <= area.bottom());
                    assert!(detail.right() <= area.right() && detail.bottom() <= area.bottom());
                }
                BodyLayout::ListOnly { list } => {
                    assert!(list.right() <= area.right() && list.bottom() <= area.bottom());
                }
            }
            let modal = responsive_modal_rect(72, 18, area);
            assert!(modal.right() <= area.right() && modal.bottom() <= area.bottom());
            assert!(modal.width > 0 && modal.height > 0);
        }
    }
}
