use crate::tui::theme::{gradient_text_spans, ThemePalette};
use ratatui::style::Color;
use ratatui::text::Line;

pub const ASCII_LOGO_FULL: [&str; 8] = [
    " ██████████    ███          █████        █████████                                     █████",
    "░░███░░░░███  ░░░          ░░███        ███░░░░░███                                   ░░███ ",
    " ░███   ░░███ ████   █████  ░███ █████ ███     ░░░  █████ ████  ██████   ████████   ███████ ",
    " ░███    ░███░░███  ███░░   ░███░░███ ░███         ░░███ ░███  ░░░░░███ ░░███░░███ ███░░███ ",
    " ░███    ░███ ░███ ░░█████  ░██████░  ░███    █████ ░███ ░███   ███████  ░███ ░░░ ░███ ░███ ",
    " ░███    ███  ░███  ░░░░███ ░███░░███ ░░███  ░░███  ░███ ░███  ███░░███  ░███     ░███ ░███ ",
    " ██████████   █████ ██████  ████ █████ ░░█████████  ░░████████░░████████ █████    ░░████████",
    "░░░░░░░░░░   ░░░░░ ░░░░░░  ░░░░ ░░░░░   ░░░░░░░░░    ░░░░░░░░  ░░░░░░░░ ░░░░░      ░░░░░░░░ ",
];

pub const ASCII_LOGO_COMPACT: [&str; 3] = [
    "╔╦╗╦╔═╗╦╔═╔═╗╦ ╦╔═╗╦═╗╔╦╗",
    " ║║║╚═╗╠╩╗║ ╦║ ║╠═╣╠╦╝ ║║",
    "═╩╝╩╚═╝╩ ╩╚═╝╚═╝╩ ╩╩╚══╩╝",
];

pub fn logo_lines(
    compact: bool,
    palette: &ThemePalette,
    bg: Option<Color>,
    shimmer_phase: Option<f32>,
) -> Vec<Line<'static>> {
    let raw: &[&str] = if compact {
        &ASCII_LOGO_COMPACT
    } else {
        &ASCII_LOGO_FULL
    };

    raw.iter()
        .enumerate()
        .map(|(idx, line)| {
            let phase = shimmer_phase.map(|p| (p + idx as f32 * 0.08).fract());
            Line::from(gradient_text_spans(
                line,
                palette.grad_logo,
                bg,
                true,
                phase,
                palette.fg_on_accent,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::theme::ThemeMode;

    #[test]
    fn renders_full_and_compact_ascii_logos() {
        for line in ASCII_LOGO_FULL {
            assert_eq!(
                line.chars().count(),
                92,
                "Unexpected width in ASCII_LOGO_FULL line: {}",
                line
            );
        }
        for line in ASCII_LOGO_COMPACT {
            assert_eq!(
                line.chars().count(),
                25,
                "Unexpected width in ASCII_LOGO_COMPACT line: {}",
                line
            );
        }
        let palette = ThemePalette::from_mode(ThemeMode::NightCold);
        let full = logo_lines(false, &palette, Some(palette.bg_panel), Some(0.5));
        let compact = logo_lines(true, &palette, None, None);
        assert_eq!(full.len(), 8);
        assert_eq!(compact.len(), 3);
    }
}
