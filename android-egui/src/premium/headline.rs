//! The Premium title with its glow and gold shimmer, and the plan status pill. Each has a
//! painter form for the chat celebration, which has no layout.
use super::draw::{self, smooth};
use crate::{
    fonts::{Weight, display},
    fx::{self, Fx},
    style::{self, Palette, alpha},
};
use egui::{
    Color32, Context, FontId, Galley, Mesh, Painter, Pos2, Rect, Ui, text::LayoutJob, vec2,
};
use std::sync::Arc;

/// The title in a gradient from text to gold. A light band sweeps across it every
/// seven seconds, or at `sweep` (0..1) while a celebration runs.
pub(super) fn title_galley(
    ctx: &Context,
    text: &str,
    p: &Palette,
    sweep: Option<f32>,
) -> Arc<Galley> {
    let fx = Fx::of(ctx);
    let idle = (fx.deco() as f32 / 7.).fract() * 7. / 1.6;
    let band = sweep.or((fx.full() && idle < 1.).then_some(idle));
    let n = text.chars().count().max(1) as f32;
    let mut job = LayoutJob::default();
    for (i, ch) in text.chars().enumerate() {
        let u = (i as f32 + 0.5) / n;
        let base = fx::mix(p.text, p.ink, 0.2 + 0.6 * u);
        let light = band.map_or(0., |b| (-((u - (b * 1.5 - 0.25)) / 0.12).powi(2)).exp());
        let format = egui::TextFormat {
            font_id: display(Weight::W700, 30.),
            color: fx::mix(base, Color32::WHITE, light),
            ..Default::default()
        };
        job.append(&ch.to_string(), 0., format);
    }
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// Paints a title galley at `pos` over a soft gold bloom.
pub(super) fn paint_title(painter: &Painter, pos: Pos2, g: Arc<Galley>, p: &Palette) {
    if Fx::of(painter.ctx()).full() {
        for (r, a) in [(3.5, 0.035), (1.8, 0.06)] {
            for i in 0..8 {
                let d = i as f32 * std::f32::consts::TAU / 8.;
                let at = pos + vec2(d.cos(), d.sin()) * r;
                painter.galley_with_override_text_color(at, g.clone(), alpha(p.agent[1], a));
            }
        }
    }
    painter.galley(pos, g, p.text);
}

pub(super) fn title(ui: &mut Ui, text: &str, p: &Palette, sweep: Option<f32>) {
    let g = title_galley(ui.ctx(), text, p, sweep);
    let (rect, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
    paint_title(ui.painter(), rect.min, g, p);
}

/// The status pill's text and size.
pub(super) fn status_layout(
    ctx: &Context,
    p: &Palette,
    text: &str,
    active: bool,
) -> (Arc<Galley>, egui::Vec2) {
    let col = if active { p.ink } else { p.text_secondary };
    let job = LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: FontId::proportional(11.),
            color: col,
            ..Default::default()
        },
    );
    let g = ctx.fonts_mut(|f| f.layout_job(job));
    let size = vec2(g.size().x + 28. + if active { 16. } else { 0. }, 26.);
    (g, size)
}

/// Paints the status pill into `rect`; an active plan gets a turning gold border and a star.
/// `pop` (0..1) sends a ring out from the pill as a gift lands.
pub(super) fn paint_status(
    painter: &Painter,
    rect: Rect,
    g: Arc<Galley>,
    p: &Palette,
    active: bool,
    pop: f32,
) {
    let t = Fx::of(painter.ctx()).deco() as f32;
    let col = if active { p.ink } else { p.text_secondary };
    let radius = rect.height() / 2.;
    if pop > 0. && pop < 1. {
        let ring = rect.expand(14. * smooth(pop));
        let stroke = egui::Stroke::new(1.5, alpha(p.agent[0], (1. - pop).powi(2)));
        painter.rect_stroke(ring, ring.height() / 2., stroke, egui::StrokeKind::Middle);
    }
    painter.rect_filled(rect, radius, alpha(col, 0.08));
    if active {
        let stops = [
            (0., p.agent[1]),
            (0.5, alpha(p.agent[2], 0.5)),
            (1., p.agent[0]),
        ];
        fx::gradient_border(painter, rect, radius, 1., t * 50., &stops);
        let mut star = Mesh::default();
        let pulse = 0.8 + 0.2 * smooth(0.5 + 0.5 * (t * 2.).sin());
        draw::flare(
            &mut star,
            rect.left_center() + vec2(18., 0.),
            12. * pulse,
            p.agent[0],
        );
        painter.add(star);
    } else {
        let stroke = egui::Stroke::new(1., p.border);
        painter.rect_stroke(rect, radius, stroke, egui::StrokeKind::Inside);
    }
    let lead = if active { 16. } else { 0. };
    let pos = rect.left_center() + vec2(14. + lead, -g.size().y / 2.);
    style::paint_text(painter, pos, g, col, true);
}

pub(super) fn status(ui: &mut Ui, p: &Palette, text: &str, active: bool, pop: f32) {
    let (g, size) = status_layout(ui.ctx(), p, text, active);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    paint_status(ui.painter(), rect, g, p, active, pop);
}
