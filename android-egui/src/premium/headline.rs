//! The Premium title with its gold shimmer and the plan status pill.
use super::draw::{self, smooth};
use crate::{
    fonts::{Weight, display},
    fx::{self, Fx},
    style::{self, Palette, alpha},
};
use egui::{Color32, Mesh, Ui, text::LayoutJob, vec2};

/// The title in a gradient from text to gold. A light band sweeps across it every
/// seven seconds, or at `sweep` (0..1) while a celebration runs.
pub(super) fn title(ui: &mut Ui, text: &str, p: &Palette, sweep: Option<f32>) {
    let t = Fx::of(ui.ctx()).deco() as f32;
    let idle = (t / 7.).fract() * 7. / 1.6;
    let band = sweep.or((Fx::of(ui.ctx()).full() && idle < 1.).then_some(idle));
    let n = text.chars().count().max(1) as f32;
    let mut job = LayoutJob::default();
    for (i, ch) in text.chars().enumerate() {
        let u = (i as f32 + 0.5) / n;
        let base = fx::mix(p.text, p.ink, 0.2 + 0.6 * u);
        let light = band.map_or(0., |b| (-((u - (b * 1.5 - 0.25)) / 0.12).powi(2)).exp());
        job.append(
            &ch.to_string(),
            0.,
            egui::TextFormat {
                font_id: display(Weight::W700, 30.),
                color: fx::mix(base, Color32::WHITE, light),
                ..Default::default()
            },
        );
    }
    ui.label(job);
}

/// The plan status as a pill; an active plan gets a turning gold border and a star.
pub(super) fn status(ui: &mut Ui, p: &Palette, text: &str, active: bool) {
    let t = Fx::of(ui.ctx()).deco() as f32;
    let col = if active { p.ink } else { p.text_secondary };
    let g = style::galley(ui, text, 11., col);
    let lead = if active { 16. } else { 0. };
    let (rect, _) =
        ui.allocate_exact_size(vec2(g.size().x + 28. + lead, 26.), egui::Sense::hover());
    let painter = ui.painter();
    let radius = rect.height() / 2.;
    painter.rect_filled(rect, radius, alpha(col, 0.08));
    if active {
        fx::gradient_border(
            painter,
            rect,
            radius,
            1.,
            t * 50.,
            &[
                (0., p.agent[1]),
                (0.5, alpha(p.agent[2], 0.5)),
                (1., p.agent[0]),
            ],
        );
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
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(1., p.border),
            egui::StrokeKind::Inside,
        );
    }
    let pos = rect.left_center() + vec2(14. + lead, -g.size().y / 2.);
    style::paint_text(painter, pos, g, col, true);
}
