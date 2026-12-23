//! Vector painter for `naron_core::git_graph` commit lanes, merge curves, nodes and ref badges.

use std::f32::consts::{FRAC_PI_2, PI};

use egui::epaint::PathShape;
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use naron_core::git_graph::{Commit, Edge, EdgeType, GitRef, RefKind};

use crate::fonts::{Family, TextStyle, Weight};
use crate::style::Palette;
use crate::theme::{Tone, fade};

pub const LANE_W: f32 = 16.0;
pub const NODE_R: f32 = 3.8;
const STROKE_W: f32 = 2.0;

/// Cohesive lane palette derived from the active theme & agent accent.
pub fn lane_color(lane: usize, pal: &Palette) -> Color32 {
    let colors = [
        pal.agent[0],
        pal.tone(Tone::Read),
        pal.success,
        pal.warning,
        pal.tone(Tone::Edit),
        pal.danger,
        pal.tone(Tone::Search),
        pal.agent[1],
    ];
    colors[lane % colors.len()]
}

/// Paints all edge segments and the commit dot for one row inside `graph_rect`.
pub fn paint_graph_cell(
    painter: &Painter,
    graph_rect: Rect,
    pos_x: usize,
    edges: &[Edge],
    commit: &Commit,
    is_head: bool,
    pal: &Palette,
) {
    let left = graph_rect.left();
    let top = graph_rect.top();
    let bottom = graph_rect.bottom();
    let cy = graph_rect.center().y;
    let half_w = LANE_W * 0.5;
    let half_h = graph_rect.height() * 0.5;
    let r = half_w.min(half_h).min(7.0);

    let cx = |col: usize| left + (col as f32 + 0.5) * LANE_W;

    for edge in edges {
        let x = cx(edge.pos_x);
        if x - half_w > graph_rect.right() {
            continue;
        }
        let stroke = Stroke::new(STROKE_W, lane_color(edge.associated_line_pos_x, pal));
        match edge.edge_type {
            EdgeType::Vertical => {
                painter.line_segment([pos2(x, top), pos2(x, bottom)], stroke);
            }
            EdgeType::Horizontal => {
                painter.line_segment([pos2(x - half_w, cy), pos2(x + half_w, cy)], stroke);
            }
            EdgeType::Up => {
                painter.line_segment([pos2(x, top), pos2(x, cy)], stroke);
            }
            EdgeType::Down => {
                painter.line_segment([pos2(x, cy), pos2(x, bottom)], stroke);
            }
            EdgeType::Left => {
                painter.line_segment([pos2(x - half_w, cy), pos2(x, cy)], stroke);
            }
            EdgeType::Right => {
                painter.line_segment([pos2(x, cy), pos2(x + half_w, cy)], stroke);
            }
            EdgeType::RightTop => {
                // ╮: enters from left (x - half_w, cy), curves down to (x, bottom)
                paint_corner(
                    painter,
                    pos2(x - half_w, cy),
                    pos2(x - r, cy),
                    pos2(x - r, cy + r),
                    -FRAC_PI_2,
                    0.0,
                    r,
                    pos2(x, cy + r),
                    pos2(x, bottom),
                    stroke,
                );
            }
            EdgeType::RightBottom => {
                // ╯: enters from top (x, top), curves left to (x - half_w, cy)
                paint_corner(
                    painter,
                    pos2(x, top),
                    pos2(x, cy - r),
                    pos2(x - r, cy - r),
                    0.0,
                    FRAC_PI_2,
                    r,
                    pos2(x - r, cy),
                    pos2(x - half_w, cy),
                    stroke,
                );
            }
            EdgeType::LeftTop => {
                // ╭: enters from right (x + half_w, cy), curves down to (x, bottom)
                paint_corner(
                    painter,
                    pos2(x + half_w, cy),
                    pos2(x + r, cy),
                    pos2(x + r, cy + r),
                    -FRAC_PI_2,
                    -PI,
                    r,
                    pos2(x, cy + r),
                    pos2(x, bottom),
                    stroke,
                );
            }
            EdgeType::LeftBottom => {
                // ╰: enters from top (x, top), curves right to (x + half_w, cy)
                paint_corner(
                    painter,
                    pos2(x, top),
                    pos2(x, cy - r),
                    pos2(x + r, cy - r),
                    PI,
                    FRAC_PI_2,
                    r,
                    pos2(x + r, cy),
                    pos2(x + half_w, cy),
                    stroke,
                );
            }
        }
    }

    let center = pos2(cx(pos_x), cy);
    if center.x <= graph_rect.right() {
        let color = lane_color(pos_x, pal);
        if is_head {
            painter.circle_filled(center, NODE_R + 3.0, fade(color, 0.24));
        }
        if commit.is_merge() {
            painter.circle(center, NODE_R + 0.4, pal.surface_raised, Stroke::new(2.0, color));
        } else {
            painter.circle_filled(center, NODE_R, color);
            if is_head {
                painter.circle_stroke(center, NODE_R + 1.5, Stroke::new(1.2, pal.text));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_corner(
    painter: &Painter,
    start: Pos2,
    arc_start: Pos2,
    center: Pos2,
    a0: f32,
    a1: f32,
    radius: f32,
    arc_end: Pos2,
    end: Pos2,
    stroke: Stroke,
) {
    const STEPS: usize = 6;
    let mut pts = Vec::with_capacity(STEPS + 3);
    if (start - arc_start).length_sq() > 0.25 {
        pts.push(start);
    }
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let a = a0 + (a1 - a0) * t;
        pts.push(pos2(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
    if (end - arc_end).length_sq() > 0.25 {
        pts.push(end);
    }
    painter.add(Shape::Path(PathShape::line(pts, stroke)));
}

/// Paints a compact branch/remote/tag badge and returns its width.
pub fn paint_ref_badge(
    ui: &Ui,
    x: f32,
    cy: f32,
    max_right: f32,
    git_ref: &GitRef,
    is_head_branch: bool,
    pal: &Palette,
) -> f32 {
    let (bg, fg, border) = match git_ref.kind {
        RefKind::Branch if is_head_branch => (fade(pal.agent[0], 0.24), pal.ink, fade(pal.agent[0], 0.55)),
        RefKind::Branch => (fade(pal.success, 0.16), pal.success, fade(pal.success, 0.42)),
        RefKind::RemoteBranch => (fade(pal.tone(Tone::Read), 0.14), pal.tone(Tone::Read), fade(pal.tone(Tone::Read), 0.36)),
        RefKind::Tag => (fade(pal.warning, 0.16), pal.warning, fade(pal.warning, 0.42)),
        RefKind::Stash => (fade(pal.surface, 0.72), pal.text_secondary, pal.border),
    };
    let text = if is_head_branch {
        format!("HEAD · {}", git_ref.name)
    } else {
        git_ref.name.clone()
    };
    let galley = TextStyle::web(Family::Mono, Weight::W600, 10.5).galley(ui, &text, fg);
    let w = (galley.size().x + 10.0).min((max_right - x).max(0.0));
    if w < 22.0 {
        return 0.0;
    }
    let h = 17.0;
    let rect = Rect::from_min_size(pos2(x, cy - h * 0.5), vec2(w, h));
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(6), bg, Stroke::new(1.0, border), StrokeKind::Inside);
    p.with_clip_rect(rect.shrink2(vec2(4.0, 0.0))).galley(
        pos2(rect.left() + 5.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    w + 5.0
}
