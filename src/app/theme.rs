//! Colors and drawing characters.

use super::*;
use ratatui::style::Modifier;

/// Characters used to draw; `--ascii` swaps in plain ASCII ones (all one column wide).
pub struct Glyphs {
    pub col: &'static str,
    pub key: &'static str,
    pub null: &'static str,
    pub more: char,
    pub newline: char,
    pub ctrl: char,
    pub sel: &'static str,
    pub cur: &'static str,
    pub corners: [&'static str; 4],
    pub hline: &'static str,
    pub vline: &'static str,
    pub crumb: &'static str,
    pub asc: &'static str,
    pub desc: &'static str,
    pub hist: &'static str,
    pub nav: &'static str,
}

pub const UNICODE: Glyphs = Glyphs {
    col: "│",
    key: "┃",
    null: "∅",
    more: '…',
    newline: '↵',
    ctrl: '·',
    sel: "●",
    cur: "▸",
    corners: ["╭", "╮", "╰", "╯"],
    hline: "─",
    vline: "│",
    crumb: "›",
    asc: "▲",
    desc: "▼",
    hist: "█",
    nav: "←→ menu  ↑↓ command",
};

pub const ASCII: Glyphs = Glyphs {
    col: "|",
    key: "|",
    null: ".",
    more: '>',
    newline: '\\',
    ctrl: '?',
    sel: "*",
    cur: ">",
    corners: ["+", "+", "+", "+"],
    hline: "-",
    vline: "|",
    crumb: ">",
    asc: "^",
    desc: "v",
    hist: "*",
    nav: "<> menu  ^v command",
};

// Styles use only the 16 ANSI colors (plus the default), so the terminal's own theme
// (Catppuccin, Gruvbox, Solarized...) decides the actual shades.

pub fn bar() -> Style {
    Style::new().bg(Color::DarkGray).fg(Color::White)
}
pub fn accent() -> Style {
    Style::new().bg(Color::Blue).fg(Color::Black).add_modifier(Modifier::BOLD)
}
pub fn hotkey() -> Style {
    Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
}
pub fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}
pub fn header(key: bool) -> Style {
    Style::new().fg(if key { Color::Magenta } else { Color::Blue }).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
}
pub fn cell(kind: Kind, key: bool) -> Style {
    let s = Style::new();
    if key {
        return s.fg(Color::Magenta).add_modifier(Modifier::BOLD);
    }
    match kind {
        Kind::Int | Kind::Float | Kind::Currency => s.fg(Color::Cyan),
        Kind::Date => s.fg(Color::Green),
        Kind::Struct | Kind::List | Kind::Json => s.fg(Color::Blue),
        Kind::Str | Kind::Other => s,
    }
}
pub fn selected() -> Style {
    Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
}
pub fn cursor_row() -> Style {
    Style::new().bg(Color::DarkGray)
}
pub fn null() -> Style {
    Style::new().fg(Color::Gray).add_modifier(Modifier::DIM)
}
pub fn error() -> Style {
    Style::new().fg(Color::Red).add_modifier(Modifier::BOLD)
}
pub fn busy() -> Style {
    Style::new().fg(Color::Yellow)
}
pub fn prefix() -> Style {
    Style::new().bg(Color::Magenta).fg(Color::Black).add_modifier(Modifier::BOLD)
}
pub fn label() -> Style {
    Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
}
pub fn keys() -> Style {
    Style::new().fg(Color::Cyan)
}
