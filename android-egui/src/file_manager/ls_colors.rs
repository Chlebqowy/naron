//! `LS_COLORS` colouring of the Files list, ported from Acrux (`ui/file_manager/ls_colors.rs`).
//! The bridge sends the string with each listing; styles are resolved once per listing.

use crate::style::Palette;
use crate::terminal::xterm_256;
use egui::Color32;
use lscolors::{Color, Indicator, LsColors, Style};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LsColor {
    Ansi(u8),
    Rgb(u8, u8, u8),
}

/// Palette-independent attributes of one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntryStyle {
    fg: Option<LsColor>,
    bg: Option<LsColor>,
    pub bold: bool,
    pub dimmed: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

/// What an entry is, as far as the listing says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    Dir,
    Link,
    Executable,
    File,
}

impl EntryStyle {
    fn from_ls(style: &Style) -> Option<Self> {
        let font = &style.font_style;
        let out = Self {
            fg: style.foreground.map(LsColor::from_ls),
            bg: style.background.map(LsColor::from_ls),
            bold: font.bold,
            dimmed: font.dimmed,
            italic: font.italic,
            underline: font.underline,
            strikethrough: font.strikethrough,
        };
        let plain = out.fg.is_none() && out.bg.is_none() && !(out.bold || out.dimmed || out.italic || out.underline || out.strikethrough);
        (!plain).then_some(out)
    }

    pub(crate) fn background(self, pal: &Palette) -> Option<Color32> {
        self.bg.map(|c| c.color(pal, false))
    }

    /// The text colour, kept readable on the row's background.
    pub(crate) fn foreground(self, pal: &Palette) -> Option<Color32> {
        let surface = self.background(pal).unwrap_or(pal.bg[1]);
        let fg = ensure_readable(self.fg?.color(pal, self.bold), surface);
        Some(if self.dimmed { fg.gamma_multiply(0.68) } else { fg })
    }
}

impl LsColor {
    fn from_ls(color: Color) -> Self {
        Self::Ansi(match color {
            Color::Black => 0,
            Color::Red => 1,
            Color::Green => 2,
            Color::Yellow => 3,
            Color::Blue => 4,
            Color::Magenta => 5,
            Color::Cyan => 6,
            Color::White => 7,
            Color::BrightBlack => 8,
            Color::BrightRed => 9,
            Color::BrightGreen => 10,
            Color::BrightYellow => 11,
            Color::BrightBlue => 12,
            Color::BrightMagenta => 13,
            Color::BrightCyan => 14,
            Color::BrightWhite => 15,
            Color::Fixed(index) => index,
            Color::RGB(r, g, b) => return Self::Rgb(r, g, b),
        })
    }

    fn color(self, pal: &Palette, bold: bool) -> Color32 {
        match self {
            // Bold ANSI 0..7 is bright, as in the terminal view.
            Self::Ansi(i) if bold && i < 8 => xterm_256(i + 8, pal),
            Self::Ansi(i) => xterm_256(i, pal),
            Self::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        }
    }
}

fn luminance(c: Color32) -> f32 {
    let channel = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Mixes a colour below 4.5:1 towards white or ink until it reads.
fn ensure_readable(fg: Color32, on: Color32) -> Color32 {
    if contrast(fg, on) >= 4.5 {
        return fg;
    }
    let goal = if luminance(on) > 0.4 { Color32::from_rgb(10, 14, 28) } else { Color32::from_rgb(245, 248, 255) };
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..10 {
        let mid = (low + high) * 0.5;
        if contrast(crate::theme::mix(goal, mid, fg), on) >= 4.5 {
            high = mid;
        } else {
            low = mid;
        }
    }
    crate::theme::mix(goal, high, fg)
}

use crate::filename_colors::Rules;

// Naron displays one connection at a time on the UI thread.
thread_local! {
    static HOST: std::cell::RefCell<Rules> = std::cell::RefCell::default();
}

pub(crate) fn set_host(value: &serde_json::Value) {
    HOST.with(|host| host.replace(Rules::from_reply(value)));
}

pub(crate) fn entry(name: &str, kind: EntryKind) -> Option<EntryStyle> {
    let code = match kind {
        EntryKind::Dir => "di",
        EntryKind::Link => "ln",
        EntryKind::Executable => "ex",
        EntryKind::File => "fi",
    };
    HOST.with_borrow(|rules| {
        rules.eza(name, code).and_then(EntryStyle::from_ls)
            .or_else(|| style_for(rules.ls.as_ref()?, name, kind))
    })
}

pub(crate) fn filename(name: &str, pal: &Palette) -> Option<Color32> {
    entry(name, EntryKind::File)?.foreground(pal)
}

/// The listing's `LS_COLORS`; `None` when the host has none.
#[cfg(test)]
fn parse(raw: &str) -> Option<LsColors> {
    (!raw.trim().is_empty()).then(|| LsColors::from_string(raw))
}

pub(crate) fn style_for(ls: &LsColors, name: &str, kind: EntryKind) -> Option<EntryStyle> {
    let by_name = || ls.style_for_path_with_metadata(Path::new(name), None);
    let style = match kind {
        EntryKind::Dir => ls.style_for_indicator(Indicator::Directory),
        EntryKind::Link => ls.style_for_indicator(Indicator::SymbolicLink),
        EntryKind::Executable => ls.style_for_indicator(Indicator::ExecutableFile).or_else(by_name),
        EntryKind::File => by_name(),
    };
    style.and_then(EntryStyle::from_ls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_follow_type_and_extension() {
        let ls = parse("di=01;34:ln=01;36:ex=01;32:*.rs=38;2;240;163;94:*.md=3;38;5;114").unwrap();
        let fg = |name, kind| style_for(&ls, name, kind).and_then(|s| s.fg);
        assert_eq!(fg("src", EntryKind::Dir), Some(LsColor::Ansi(4)));
        assert_eq!(fg("a.rs", EntryKind::Link), Some(LsColor::Ansi(6)));
        assert_eq!(fg("run.sh", EntryKind::Executable), Some(LsColor::Ansi(2)));
        assert_eq!(fg("main.rs", EntryKind::File), Some(LsColor::Rgb(240, 163, 94)));
        assert!(style_for(&ls, "README.md", EntryKind::File).unwrap().italic);
        assert!(style_for(&ls, "plain", EntryKind::File).is_none());
        assert!(parse("  ").is_none());
    }

    #[test]
    fn changing_hosts_replaces_the_whole_palette() {
        let fg = |name| entry(name, EntryKind::File).and_then(|s| s.fg);
        set_host(&serde_json::json!({"ezaColors":"*.rs=33", "lsColors":"*.rs=34:*.md=35"}));
        assert_eq!(fg("lib.rs"), Some(LsColor::Ansi(3)));
        assert_eq!(fg("notes.md"), Some(LsColor::Ansi(5)));
        set_host(&serde_json::json!({"lsColors":"*.rs=34"}));
        assert_eq!(fg("lib.rs"), Some(LsColor::Ansi(4)));
        set_host(&serde_json::Value::Null);
        assert!(fg("lib.rs").is_none());
    }

    #[test]
    fn unreadable_colours_are_lifted() {
        for (fg, on) in [(Color32::from_rgb(20, 20, 60), Color32::BLACK), (Color32::YELLOW, Color32::WHITE)] {
            assert!(contrast(ensure_readable(fg, on), on) >= 4.4);
        }
    }
}
