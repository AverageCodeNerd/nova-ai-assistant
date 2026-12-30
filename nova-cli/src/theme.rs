//! Colours. The terminal's own background and text colour are kept, so NOVA
//! fits light and dark terminals.

use ratatui::style::{Color, Modifier, Style};
use std::sync::OnceLock;

fn green() -> Color {
    static GREEN: OnceLock<Color> = OnceLock::new();
    *GREEN.get_or_init(|| {
        let truecolor = std::env::var("COLORTERM")
            .is_ok_and(|v| v.contains("truecolor") || v.contains("24bit"));
        // The bright brand green is unreadable on white, so it is only used
        // for the star. Text uses the terminal's own green.
        if truecolor {
            Color::Rgb(0x7C, 0xFF, 0xA6)
        } else {
            Color::LightGreen
        }
    })
}

pub fn star() -> Color {
    green()
}

pub fn accent() -> Style {
    Style::new().fg(Color::Green)
}

pub fn code() -> Style {
    Style::new().fg(Color::Cyan)
}

pub fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

pub fn warning() -> Style {
    Style::new().fg(Color::Yellow)
}

pub fn error() -> Style {
    Style::new().fg(Color::Red)
}

pub fn selected() -> Style {
    Style::new().add_modifier(Modifier::REVERSED)
}
