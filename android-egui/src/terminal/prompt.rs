//! Bash prompt detection in the VT100 grid.

use egui::{Color32, Rect, Stroke, pos2};

// SGR foreground tags from the bridge's Bash startup. The terminal grid retains them with the
// text through redraws, wrapping and scrollback, and the bridge's raw replay restores both.
pub(super) const PROMPT_BODY: vt100::Color = vt100::Color::Rgb(222, 231, 248);
pub(super) const PROMPT_CONTEXT: vt100::Color = vt100::Color::Rgb(180, 198, 235);
pub(super) const PROMPT_CHEVRON: vt100::Color = vt100::Color::Rgb(111, 214, 244);
/// Extra left inset for shell prompt rows so text clears the left orbital accent rail.
pub(super) const PROMPT_PAD_X: f32 = 6.0;

/// A segment separator (`·`) of the bridge's tagged Bash prompt. Every one of them is drawn as
/// [`paint_prompt_separator`] instead of the font's dot.
pub(super) fn is_prompt_separator(shell_prompt: bool, fg: vt100::Color, contents: &str) -> bool {
    shell_prompt && fg == PROMPT_CONTEXT && contents == "·"
}

/// A tiny orbit in the separator's cell: a tilted ring (`ring`) with a moon (`moon`) on it.
/// It stays inside the cell, so the grid's column positions don't change.
pub(super) fn paint_prompt_separator(painter: &egui::Painter, cell: Rect, ring: Color32, moon: Color32) {
    let c = pos2(cell.center().x, cell.top() + cell.height() * 0.54);
    let (rx, ry) = ((cell.width() * 0.5).max(3.0), (cell.height() * 0.09).max(1.2));
    let (sin, cos) = (-0.4f32).sin_cos();
    let at = |t: f32| {
        let (x, y) = (rx * t.cos(), ry * t.sin());
        pos2(c.x + x * cos - y * sin, c.y + x * sin + y * cos)
    };
    let points = (0..=24).map(|i| at(i as f32 / 24.0 * std::f32::consts::TAU)).collect();
    painter.add(egui::Shape::closed_line(points, Stroke::new(0.9, ring.gamma_multiply(0.75))));
    painter.circle_filled(c, (cell.height() * 0.06).clamp(1.0, 1.8), ring);
    painter.circle_filled(at(-0.9), (cell.height() * 0.075).clamp(1.2, 2.2), moon);
}

fn has_naron_prompt_tag(screen: &vt100::Screen, (first, last): (u16, u16)) -> bool {
    (first..=last).any(|row| {
        (0..screen.size().1).any(|col| {
            screen.cell(row, col).is_some_and(|cell| {
                cell.has_contents() && matches!(cell.fgcolor(), PROMPT_BODY | PROMPT_CONTEXT | PROMPT_CHEVRON)
            })
        })
    })
}

pub(super) fn legacy_prompt_input(screen: &vt100::Screen, row: u16) -> bool {
    let at = |col, glyph| screen.cell(row, col).is_some_and(|cell| cell.contents() == glyph);
    at(0, "╰") && at(1, "─") && at(2, "❯")
}

fn logical_line_end(screen: &vt100::Screen, mut row: u16) -> u16 {
    while row + 1 < screen.size().0 && screen.row_wrapped(row) {
        row += 1;
    }
    row
}

pub(super) fn get_prompt_line(screen: &vt100::Screen, row: u16, shell: bool) -> (u16, u16) {
    let mut start = row;
    while start > 0 && screen.row_wrapped(start - 1) {
        start -= 1;
    }
    if shell && start > 0 && legacy_prompt_input(screen, start)
        && screen.cell(start - 1, 0).is_some_and(|cell| cell.contents() == "╭")
    {
        start -= 1;
    }
    (start, logical_line_end(screen, row))
}

/// The prompt line holding the cursor, in visible rows. Scrolling back moves it down the view;
/// `None` once it has left the bottom.
pub(super) fn active_prompt_line(screen: &vt100::Screen, shell: bool) -> Option<(u16, u16)> {
    let row = usize::from(screen.cursor_position().0) + screen.scrollback();
    (row < usize::from(screen.size().0)).then(|| get_prompt_line(screen, row as u16, shell))
}

pub(super) fn prompt_band_rect(host: Rect, win: Rect, (start, end): (u16, u16), cell_h: f32) -> Rect {
    Rect::from_min_max(
        pos2(host.left() - 4.0, host.top() + f32::from(start) * cell_h - 2.0),
        pos2(host.right() + 4.0, host.top() + f32::from(end + 1) * cell_h + 2.0),
    ).intersect(win.shrink(2.0))
}

/// Find prompt lines in the visible grid, including legacy Naron prompts from older bridges.
pub(super) fn past_prompt_lines(screen: &vt100::Screen) -> impl Iterator<Item = (u16, u16)> + '_ {
    let rows = screen.size().0;
    let mut start = 0;
    std::iter::from_fn(move || {
        while start < rows {
            let end = logical_line_end(screen, start);
            let line = start..=end;
            start = end + 1;
            if legacy_prompt_input(screen, *line.start()) {
                return Some(get_prompt_line(screen, *line.start(), true));
            }
            if has_naron_prompt_tag(screen, (*line.start(), end)) || screen.cell(*line.start(), 0).is_some_and(|cell| {
                // The previous in-app Bash prompt was a bold cyan chevron.
                cell.contents() == "❯" && cell.bold() && cell.fgcolor() == vt100::Color::Idx(6)
            }) {
                return Some((*line.start(), end));
            }
        }
        None
    })
}

/// Whether `contents` is a single Powerline separator/cap glyph that should be drawn as a
/// cell-filling vector shape so it meets adjacent background rects seamlessly at any line height.
pub(super) fn is_powerline_glyph(contents: &str) -> bool {
    let mut chars = contents.chars();
    matches!(
        (chars.next(), chars.next()),
        (Some('\u{E0B0}'..='\u{E0B7}'), None)
    )
}

/// Paints Powerline triangle and rounded capsule glyphs (`U+E0B0`..=`U+E0B7`) to the exact
/// `cell` bounds so Starship/Termux rice capsules align with the full cell height.
pub(super) fn paint_powerline_glyph(painter: &egui::Painter, cell: Rect, contents: &str, color: Color32) {
    let Some(ch) = contents.chars().next() else { return };
    let (l, r, t, b, cy) = (cell.left(), cell.right(), cell.top(), cell.bottom(), cell.center().y);
    let rx = cell.width();
    let ry = cell.height() * 0.5;
    let stroke = Stroke::new((cell.width() * 0.14).clamp(1.0, 1.8), color);
    let arc_points = |cx: f32, start: f32, end: f32| -> Vec<egui::Pos2> {
        const STEPS: usize = 16;
        (0..=STEPS)
            .map(|i| {
                let a = start + (end - start) * (i as f32 / STEPS as f32);
                pos2(cx + rx * a.cos(), cy + ry * a.sin())
            })
            .collect()
    };
    match ch {
        // Right-pointing filled triangle ()
        '\u{E0B0}' => {
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(l, t), pos2(r, cy), pos2(l, b)],
                color,
                Stroke::NONE,
            ));
        }
        // Right-pointing thin chevron ()
        '\u{E0B1}' => {
            painter.add(egui::Shape::line(vec![pos2(l, t), pos2(r, cy), pos2(l, b)], stroke));
        }
        // Left-pointing filled triangle ()
        '\u{E0B2}' => {
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(r, t), pos2(r, b), pos2(l, cy)],
                color,
                Stroke::NONE,
            ));
        }
        // Left-pointing thin chevron ()
        '\u{E0B3}' => {
            painter.add(egui::Shape::line(vec![pos2(r, t), pos2(l, cy), pos2(r, b)], stroke));
        }
        // Right half-circle capsule cap ()
        '\u{E0B4}' => {
            painter.add(egui::Shape::convex_polygon(
                arc_points(l, -std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2),
                color,
                Stroke::NONE,
            ));
        }
        // Right thin half-circle arc ()
        '\u{E0B5}' => {
            painter.add(egui::Shape::line(
                arc_points(l, -std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2),
                stroke,
            ));
        }
        // Left half-circle capsule cap ()
        '\u{E0B6}' => {
            painter.add(egui::Shape::convex_polygon(
                arc_points(r, std::f32::consts::FRAC_PI_2, 3.0 * std::f32::consts::FRAC_PI_2),
                color,
                Stroke::NONE,
            ));
        }
        // Left thin half-circle arc ()
        '\u{E0B7}' => {
            painter.add(egui::Shape::line(
                arc_points(r, std::f32::consts::FRAC_PI_2, 3.0 * std::f32::consts::FRAC_PI_2),
                stroke,
            ));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_powerline_capsule_and_triangle_glyphs() {
        for ch in ['\u{E0B0}', '\u{E0B1}', '\u{E0B2}', '\u{E0B3}', '\u{E0B4}', '\u{E0B5}', '\u{E0B6}', '\u{E0B7}'] {
            assert!(is_powerline_glyph(&ch.to_string()));
        }
        assert!(!is_powerline_glyph("a"));
        assert!(!is_powerline_glyph("\u{E0B4}\u{E0B6}"));
    }
}
