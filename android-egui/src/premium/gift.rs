//! A gift redeemed in chat celebrates over the conversation: the Premium backdrop fades in,
//! a comet flies from the composer into a small eclipse that ignites, and the plan rises
//! beneath it.
use super::{
    Preview, backdrop, burst,
    draw::smooth,
    eclipse::{self, Look},
    headline, now,
};
use crate::{fx::Fx, style::alpha};
use egui::{Context, Id, LayerId, Order, Rect, vec2};

/// The eclipse's size relative to the Premium screen's.
const SCALE: f32 = 0.8;

impl Preview {
    /// Paints the chat celebration over the regular app, if one is running.
    pub fn overlay(&self, ctx: &Context) {
        let Some(b) = self.activated.filter(|b| b.chat) else {
            return;
        };
        let fx = Fx::of(ctx);
        let Some(s) = b.since(fx) else { return };
        fx.animate(ctx);
        let p = &backdrop::palette();
        let screen = ctx.content_rect();
        let flight = burst::FLIGHT as f32;
        let leave = smooth((s - b.length() + 0.9) / 0.9);
        let shown = smooth((s + flight) / 0.5) * (1. - leave);
        let mut painter =
            ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("premium gift")));
        painter.multiply_opacity(shown);
        let mood = backdrop::Mood::Calm;
        backdrop::paint(&painter, screen, mood, burst::surge(Some(s)));
        let c = screen.center() - vec2(0., screen.height() * 0.1);
        let grow = 0.55 + 0.45 * smooth((s + flight) / flight);
        let scale = SCALE * grow * (1. + 0.08 * leave);
        let mut veil = egui::Mesh::default();
        crate::fx::glow_circle_mesh(&mut veil, c, 10., 230., alpha(p.agent[2], 0.32), 1.);
        let warmth = alpha(p.agent[1], 0.16 * smooth(s / 0.4));
        crate::fx::glow_circle_mesh(&mut veil, c, 10., 120., warmth, 1.);
        painter.add(veil);
        painter.extend(burst::behind(ctx, p, c, s));
        let look = Look {
            lit: smooth(s / 0.5),
            flare: burst::flare(Some(s)),
            scale,
        };
        eclipse::draw(&painter, p, c, look, 0.);
        if s > 0.35 {
            let k = smooth((s - 0.35) / 0.5);
            let mut text = painter.clone();
            text.multiply_opacity(k);
            let mut y = c.y + 112. * SCALE + 14. * (1. - k);
            let sweep = (s < 1.75).then(|| (s - 0.35) / 1.4);
            let g = headline::title_galley(ctx, "Naron Premium", p, sweep);
            let at = egui::pos2(c.x - g.size().x / 2., y);
            y += g.size().y + 8.;
            headline::paint_title(&text, at, g, p);
            let (label, active) = self.status(now());
            let (g, size) = headline::status_layout(ctx, p, &label, active);
            let rect = Rect::from_center_size(egui::pos2(c.x, y + size.y / 2.), size);
            headline::paint_status(&text, rect, g, p, active, (s - 0.3) / 0.8);
        }
        burst::above(&painter, p, c, scale, b, s);
    }
}
