use crate::i18n::Language;
use crate::models::{EntryKind, ItemCategory, MarginHealth};
use anyhow::{bail, Result};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    NightCold,
    WarmCream,
    CrimsonDark,
}

impl ThemeMode {
    pub fn next(self) -> Self {
        match self {
            ThemeMode::NightCold => ThemeMode::WarmCream,
            ThemeMode::WarmCream => ThemeMode::CrimsonDark,
            ThemeMode::CrimsonDark => ThemeMode::NightCold,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            ThemeMode::NightCold => "night_cold",
            ThemeMode::WarmCream => "warm_cream",
            ThemeMode::CrimsonDark => "crimson_dark",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::En, ThemeMode::NightCold) => "Night",
            (Language::En, ThemeMode::WarmCream) => "Cream",
            (Language::En, ThemeMode::CrimsonDark) => "Crimson",
            (Language::Es, ThemeMode::NightCold) => "Noche",
            (Language::Es, ThemeMode::WarmCream) => "Crema",
            (Language::Es, ThemeMode::CrimsonDark) => "Carmesí",
        }
    }
}

pub fn parse_theme(input: &str) -> Result<ThemeMode> {
    match input.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "night" | "night_cold" | "cold" | "noche" | "frio" | "dark" => Ok(ThemeMode::NightCold),
        "cream" | "warm" | "warm_cream" | "crema" | "calido" | "cálido" => {
            Ok(ThemeMode::WarmCream)
        }
        "crimson" | "crimson_dark" | "red" | "rojo" | "carmesi" | "carmesí" => {
            Ok(ThemeMode::CrimsonDark)
        }
        other => bail!(
            "Invalid theme '{}'. Use 'night_cold', 'warm_cream', or 'crimson_dark'.",
            other
        ),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub bg_root: Color,
    pub bg_panel: Color,
    pub bg_selected: Color,
    pub bg_button: Color,
    pub bg_button_primary: Color,
    pub bg_button_danger: Color,
    pub bg_button_accent: Color,

    pub fg_primary: Color,
    pub fg_muted: Color,
    pub fg_on_accent: Color,
    pub border_dim: Color,
    pub border_active: Color,

    pub accent_primary: Color,
    pub accent_secondary: Color,
    pub accent_tertiary: Color,

    pub health_ok: Color,
    pub warn: Color,
    pub danger: Color,

    pub grad_logo: [Color; 3],
    pub grad_bar_ok: [Color; 3],
    pub grad_bar_warn: [Color; 3],
    pub grad_bar_crit: [Color; 3],
}

impl ThemePalette {
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::NightCold => Self {
                bg_root: Color::Rgb(12, 17, 29),
                bg_panel: Color::Rgb(20, 27, 42),
                bg_selected: Color::Rgb(36, 52, 82),
                bg_button: Color::Rgb(45, 58, 86),
                bg_button_primary: Color::Rgb(37, 99, 235),
                bg_button_danger: Color::Rgb(185, 28, 28),
                bg_button_accent: Color::Rgb(15, 118, 110),
                fg_primary: Color::Rgb(236, 242, 248),
                fg_muted: Color::Rgb(148, 163, 184),
                fg_on_accent: Color::Rgb(255, 255, 255),
                border_dim: Color::Rgb(58, 71, 96),
                border_active: Color::Rgb(99, 179, 237),
                accent_primary: Color::Rgb(56, 189, 248),
                accent_secondary: Color::Rgb(129, 140, 248),
                accent_tertiary: Color::Rgb(45, 212, 191),
                health_ok: Color::Rgb(52, 211, 153),
                warn: Color::Rgb(251, 191, 36),
                danger: Color::Rgb(248, 113, 113),
                grad_logo: [
                    Color::Rgb(125, 211, 252),
                    Color::Rgb(56, 189, 248),
                    Color::Rgb(129, 140, 248),
                ],
                grad_bar_ok: [
                    Color::Rgb(45, 212, 191),
                    Color::Rgb(56, 189, 248),
                    Color::Rgb(99, 102, 241),
                ],
                grad_bar_warn: [
                    Color::Rgb(253, 224, 71),
                    Color::Rgb(251, 191, 36),
                    Color::Rgb(249, 115, 22),
                ],
                grad_bar_crit: [
                    Color::Rgb(251, 146, 60),
                    Color::Rgb(248, 113, 113),
                    Color::Rgb(225, 29, 72),
                ],
            },
            ThemeMode::WarmCream => Self {
                bg_root: Color::Rgb(24, 20, 17),
                bg_panel: Color::Rgb(36, 30, 25),
                bg_selected: Color::Rgb(64, 51, 39),
                bg_button: Color::Rgb(72, 57, 44),
                bg_button_primary: Color::Rgb(194, 109, 45),
                bg_button_danger: Color::Rgb(178, 48, 42),
                bg_button_accent: Color::Rgb(148, 107, 56),
                fg_primary: Color::Rgb(247, 239, 226),
                fg_muted: Color::Rgb(184, 165, 144),
                fg_on_accent: Color::Rgb(255, 250, 242),
                border_dim: Color::Rgb(86, 70, 56),
                border_active: Color::Rgb(234, 179, 114),
                accent_primary: Color::Rgb(245, 208, 148),
                accent_secondary: Color::Rgb(232, 145, 86),
                accent_tertiary: Color::Rgb(214, 180, 116),
                health_ok: Color::Rgb(163, 211, 130),
                warn: Color::Rgb(245, 186, 86),
                danger: Color::Rgb(239, 104, 88),
                grad_logo: [
                    Color::Rgb(252, 236, 206),
                    Color::Rgb(242, 186, 116),
                    Color::Rgb(214, 118, 66),
                ],
                grad_bar_ok: [
                    Color::Rgb(245, 219, 173),
                    Color::Rgb(235, 168, 98),
                    Color::Rgb(204, 113, 62),
                ],
                grad_bar_warn: [
                    Color::Rgb(252, 217, 138),
                    Color::Rgb(242, 158, 72),
                    Color::Rgb(217, 95, 48),
                ],
                grad_bar_crit: [
                    Color::Rgb(245, 158, 92),
                    Color::Rgb(229, 98, 72),
                    Color::Rgb(178, 48, 42),
                ],
            },
            ThemeMode::CrimsonDark => Self {
                bg_root: Color::Rgb(18, 8, 11),
                bg_panel: Color::Rgb(32, 13, 18),
                bg_selected: Color::Rgb(68, 22, 32),
                bg_button: Color::Rgb(76, 24, 34),
                bg_button_primary: Color::Rgb(210, 32, 48),
                bg_button_danger: Color::Rgb(168, 16, 36),
                bg_button_accent: Color::Rgb(148, 24, 44),
                fg_primary: Color::Rgb(253, 236, 238),
                fg_muted: Color::Rgb(196, 146, 154),
                fg_on_accent: Color::Rgb(255, 245, 246),
                border_dim: Color::Rgb(92, 34, 46),
                border_active: Color::Rgb(248, 84, 102),
                accent_primary: Color::Rgb(255, 86, 102),
                accent_secondary: Color::Rgb(220, 38, 56),
                accent_tertiary: Color::Rgb(253, 164, 175),
                health_ok: Color::Rgb(134, 239, 172),
                warn: Color::Rgb(253, 186, 116),
                danger: Color::Rgb(255, 92, 108),
                grad_logo: [
                    Color::Rgb(255, 107, 122),
                    Color::Rgb(225, 29, 56),
                    Color::Rgb(127, 23, 38),
                ],
                grad_bar_ok: [
                    Color::Rgb(255, 92, 108),
                    Color::Rgb(212, 30, 52),
                    Color::Rgb(120, 18, 34),
                ],
                grad_bar_warn: [
                    Color::Rgb(253, 186, 116),
                    Color::Rgb(244, 63, 94),
                    Color::Rgb(159, 18, 57),
                ],
                grad_bar_crit: [
                    Color::Rgb(255, 138, 148),
                    Color::Rgb(239, 35, 60),
                    Color::Rgb(128, 15, 47),
                ],
            },
        }
    }

    pub fn kind_color(&self, k: EntryKind) -> Color {
        match k {
            EntryKind::Cache => self.accent_primary,
            EntryKind::Temp => self.accent_tertiary,
            EntryKind::Trash => self.fg_muted,
            EntryKind::Residual => self.warn,
            EntryKind::VirtualDisk => self.accent_secondary,
            EntryKind::Protected => self.danger,
        }
    }

    pub fn health_color(&self, h: MarginHealth) -> Color {
        match h {
            MarginHealth::Healthy => self.health_ok,
            MarginHealth::Warning => self.warn,
            MarginHealth::Critical => self.danger,
        }
    }

    pub fn health_gradient(&self, h: MarginHealth) -> [Color; 3] {
        match h {
            MarginHealth::Healthy => self.grad_bar_ok,
            MarginHealth::Warning => self.grad_bar_warn,
            MarginHealth::Critical => self.grad_bar_crit,
        }
    }

    pub fn category_color(&self, c: ItemCategory) -> Color {
        match c {
            ItemCategory::Game => self.accent_secondary,
            ItemCategory::Program => self.accent_primary,
            ItemCategory::Container => self.accent_tertiary,
            ItemCategory::Cache => sample_gradient3(self.grad_logo, 0.35),
            ItemCategory::Temp => sample_gradient3(self.grad_bar_ok, 0.2),
            ItemCategory::Trash => self.fg_muted,
            ItemCategory::AppData => sample_gradient3(self.grad_logo, 0.75),
            ItemCategory::Personal => sample_gradient3(self.grad_logo, 0.15),
            ItemCategory::System => self.danger,
            ItemCategory::Other => self.fg_muted,
        }
    }

    pub fn title_style(&self) -> Style {
        Style::default()
            .fg(self.accent_primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn selected_row_style(&self) -> Style {
        Style::default()
            .bg(self.bg_selected)
            .fg(self.fg_primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn button_style(&self, bg: Color) -> Style {
        Style::default()
            .bg(bg)
            .fg(self.fg_on_accent)
            .add_modifier(Modifier::BOLD)
    }

    pub fn muted_style(&self) -> Style {
        Style::default().fg(self.fg_muted)
    }
}

pub fn lerp_rgb(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let r = (r1 as f32 + (r2 as f32 - r1 as f32) * t).round() as u8;
            let g = (g1 as f32 + (g2 as f32 - g1 as f32) * t).round() as u8;
            let bl = (b1 as f32 + (b2 as f32 - b1 as f32) * t).round() as u8;
            Color::Rgb(r, g, bl)
        }
        _ => {
            if t < 0.5 {
                a
            } else {
                b
            }
        }
    }
}

pub fn sample_gradient3(stops: [Color; 3], t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.5 {
        lerp_rgb(stops[0], stops[1], t * 2.0)
    } else {
        lerp_rgb(stops[1], stops[2], (t - 0.5) * 2.0)
    }
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn gradient_text_spans(
    text: &str,
    stops: [Color; 3],
    bg: Option<Color>,
    bold: bool,
    shimmer_phase: Option<f32>,
    highlight: Color,
) -> Vec<Span<'static>> {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    if len == 0 {
        return Vec::new();
    }
    let denom = (len.saturating_sub(1)).max(1) as f32;
    let mut out = Vec::with_capacity(len);
    for (idx, ch) in chars.into_iter().enumerate() {
        let t = idx as f32 / denom;
        let mut fg = sample_gradient3(stops, t);
        if let Some(phase) = shimmer_phase {
            let dist = (t - phase).abs();
            if dist < 0.18 {
                let boost = (1.0 - dist / 0.18) * 0.65;
                fg = lerp_rgb(fg, highlight, boost);
            }
        }
        let mut st = Style::default().fg(fg);
        if let Some(b) = bg {
            st = st.bg(b);
        }
        if bold {
            st = st.add_modifier(Modifier::BOLD);
        }
        out.push(Span::styled(ch.to_string(), st));
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn gradient_bar_spans(
    width: usize,
    filled: usize,
    marker_idx: Option<usize>,
    stops: [Color; 3],
    empty_color: Color,
    marker_color: Color,
    shimmer_phase: Option<f32>,
    highlight: Color,
) -> Vec<Span<'static>> {
    let w = width.max(1);
    let filled = filled.min(w);
    let denom = (w.saturating_sub(1)).max(1) as f32;
    let mut out = Vec::with_capacity(w);

    for i in 0..w {
        if marker_idx == Some(i) {
            out.push(Span::styled(
                "│",
                Style::default()
                    .fg(marker_color)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if i < filled {
            let t = i as f32 / denom;
            let mut fg = sample_gradient3(stops, t);
            if let Some(phase) = shimmer_phase {
                let dist = (t - phase).abs();
                if dist < 0.14 {
                    let boost = (1.0 - dist / 0.14) * 0.7;
                    fg = lerp_rgb(fg, highlight, boost);
                }
            }
            out.push(Span::styled("█", Style::default().fg(fg)));
        } else {
            out.push(Span::styled("░", Style::default().fg(empty_color)));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_mode_cycles_and_parses() {
        assert_eq!(ThemeMode::default(), ThemeMode::NightCold);
        assert_eq!(ThemeMode::NightCold.next(), ThemeMode::WarmCream);
        assert_eq!(ThemeMode::WarmCream.next(), ThemeMode::CrimsonDark);
        assert_eq!(ThemeMode::CrimsonDark.next(), ThemeMode::NightCold);

        assert_eq!(parse_theme("night_cold").unwrap(), ThemeMode::NightCold);
        assert_eq!(parse_theme("warm-cream").unwrap(), ThemeMode::WarmCream);
        assert_eq!(parse_theme("crema").unwrap(), ThemeMode::WarmCream);
        assert_eq!(parse_theme("crimson").unwrap(), ThemeMode::CrimsonDark);
        assert_eq!(parse_theme("rojo").unwrap(), ThemeMode::CrimsonDark);
        assert!(parse_theme("neon_green").is_err());
    }

    #[test]
    fn gradient_interpolation_and_easing_bounds() {
        let a = Color::Rgb(0, 100, 200);
        let b = Color::Rgb(200, 100, 0);
        assert_eq!(lerp_rgb(a, b, 0.0), a);
        assert_eq!(lerp_rgb(a, b, 1.0), b);
        assert_eq!(lerp_rgb(a, b, 0.5), Color::Rgb(100, 100, 100));

        let stops = [
            Color::Rgb(255, 0, 0),
            Color::Rgb(0, 255, 0),
            Color::Rgb(0, 0, 255),
        ];
        assert_eq!(sample_gradient3(stops, 0.0), stops[0]);
        assert_eq!(sample_gradient3(stops, 0.5), stops[1]);
        assert_eq!(sample_gradient3(stops, 1.0), stops[2]);

        assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-6);
        assert!(ease_out_cubic(0.5) > 0.8);
    }
}
