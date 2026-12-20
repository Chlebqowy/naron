//! The gift celebration: the corona gathers, then shockwaves, sparks and glitter leave the
//! eclipse. Chat redemption first flies a comet from the composer to the eclipse.
use super::{
    draw::{self, hash, smooth},
    eclipse::{self, MOON},
};
use crate::{
    fx::{self, Fx},
    style::{Palette, alpha},
};
use egui::{Color32, Context, Mesh, Pos2, Shape, Stroke, pos2, vec2};

/// Seconds the chat comet flies before the burst.
pub(super) const FLIGHT: f64 = 1.15;
/// Seconds the corona gathers before a burst from the form.
pub(super) const GATHER: f64 = 0.35;
const LENGTH: f32 = 3.6;

/// When a celebration runs: the burst time and whether it came from chat.
#[derive(Clone, Copy)]
pub(super) struct Burst {
    pub start: f64,
    pub chat: bool,
}

impl Burst {
    /// Seconds since the burst while the celebration runs (negative before it).
    pub fn since(self, fx: Fx) -> Option<f32> {
        let lead = if self.chat { FLIGHT } else { GATHER } as f32;
        let s = (fx.deco() - self.start) as f32;
        (fx.full() && s > -lead && s < LENGTH).then_some(s)
    }
}

/// Corona strength: dips while gathering, snaps up on arrival and eases out over 2.2 s.
pub(super) fn flare(s: Option<f32>) -> f32 {
    match s {
        Some(s) if s < 0. => -0.55 * smooth(1. + s / GATHER as f32),
        Some(s) => (1. - s / 2.2).max(0.).powi(2),
        None => 0.,
    }
}

/// Aurora surge for the sky, 0..1.
pub(super) fn surge(s: Option<f32>) -> f32 {
    s.filter(|s| *s >= 0.)
        .map_or(0., |s| smooth(s / 0.25) * (1. - smooth((s - 0.4) / 2.8)))
}

/// How far the screen has faded in under a chat comet.
pub(super) fn reveal(b: Option<Burst>, s: Option<f32>) -> f32 {
    match (b, s) {
        (Some(b), Some(s)) if b.chat && s < 0. => smooth(1.2 + s / FLIGHT as f32),
        _ => 1.,
    }
}

/// Shockwaves, sparks and glitter around the eclipse at `c`, painted under the cards.
pub(super) fn behind(ctx: &Context, p: &Palette, c: Pos2, s: f32) -> Vec<Shape> {
    let mut shapes = Vec::new();
    if s < 0. {
        return shapes;
    }
    let screen = ctx.content_rect();
    let far = screen.size().length();
    let mut glow = Mesh::default();
    for (delay, col, reach, w) in [
        (0., p.agent[1], 1., 34.),
        (0.12, p.agent[2], 0.75, 26.),
        (0.3, p.agent[0], 0.5, 14.),
    ] {
        let q = (s - delay) / 1.6;
        if (0.0..1.).contains(&q) {
            let r = MOON + far * reach * (1. - (1. - q).powi(3));
            draw::halo(
                &mut glow,
                c,
                r,
                4. + w * (1. - q),
                alpha(col, 0.55 * (1. - q).powf(1.6)),
            );
        }
    }
    for i in 0..56 {
        let life = 1.6 + 2. * hash(i, 5);
        let age = s - 0.15 - hash(i, 6) * 0.5;
        if !(0.0..life).contains(&age) {
            continue;
        }
        let a = i as f32 * 2.39996 * 1.7;
        let out = MOON + 14. + 150. * hash(i, 7) * (1. - (-1.4 * age).exp());
        let pos = c
            + vec2(a.cos(), a.sin() * 0.8) * out
            + vec2((age * 2. + i as f32).sin() * 7., 26. * age * age);
        let twinkle = 0.45 + 0.55 * (age * 13. + i as f32 * 1.3).sin().abs();
        let fade = 1. - age / life;
        draw::flare(
            &mut glow,
            pos,
            (5. + 6. * hash(i, 8)) * twinkle,
            alpha(p.agent[0], fade * twinkle),
        );
    }
    shapes.push(Shape::mesh(glow));
    for i in 0..120 {
        let life = 0.9 + 1.5 * hash(i, 3);
        if s >= life {
            continue;
        }
        let a = i as f32 * 2.39996 + hash(i, 1) * 0.4;
        let dir = vec2(a.cos(), a.sin());
        let speed = 160. + 520. * hash(i, 2);
        let drag = 2.4;
        let pos =
            c + dir * (MOON + speed / drag * (1. - (-drag * s).exp())) + vec2(0., 70. * s * s);
        let vel = dir * speed * (-drag * s).exp() + vec2(0., 140. * s);
        let col = [p.agent[1], p.agent[2], p.agent[0]][i % 3];
        let fade = 1. - s / life;
        shapes.push(Shape::line_segment(
            [pos, pos - vel * 0.035],
            Stroke::new(0.8 + 0.9 * fade, alpha(col, fade)),
        ));
    }
    shapes
}

/// The comet, the arrival flash and its lens flare, painted over everything.
pub(super) fn above(ctx: &Context, p: &Palette, c: Pos2, b: Burst, s: f32) {
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("premium burst"),
    ));
    let mut mesh = Mesh::default();
    if b.chat {
        let from = screen.center_bottom() - vec2(0., 54.);
        let (w, h) = (screen.width(), screen.height());
        let ctrl = [
            from,
            from + vec2(-w * 0.75, -h * 0.2),
            c + vec2(w * 0.7, h * 0.22),
            c,
        ];
        let path = |u: f32| {
            let v = 1. - u;
            let k = [v * v * v, 3. * v * v * u, 3. * v * u * u, u * u * u];
            pos2(
                (0..4).map(|i| ctrl[i].x * k[i]).sum(),
                (0..4).map(|i| ctrl[i].y * k[i]).sum(),
            )
        };
        let flight = FLIGHT as f32;
        let launched = s + flight;
        for i in 0..42 {
            let at = i as f32 / 42. * flight;
            let age = launched - at;
            if !(0.0..0.9).contains(&age) {
                continue;
            }
            let pos = path(smooth(at / flight))
                + vec2(hash(i, 1) - 0.5, hash(i, 2) - 0.5) * 44. * age
                + vec2(0., 18. * age * age);
            let fade = 1. - age / 0.9;
            draw::flare(
                &mut mesh,
                pos,
                3. + 5. * fade * hash(i, 3),
                alpha(p.agent[0], fade),
            );
        }
        if s < 0. {
            let head = smooth(launched / flight);
            let points: Vec<_> = (0..48)
                .map(|j| path((head - j as f32 * 0.006).max(0.)))
                .collect();
            draw::ribbon(&mut mesh, &points, |u| {
                let col = if u < 0.4 {
                    fx::mix(Color32::WHITE, p.agent[1], u / 0.4)
                } else {
                    fx::mix(p.agent[1], p.agent[2], (u - 0.4) / 0.6)
                };
                (7. * (1. - u).powf(0.8) + 1., alpha(col, (1. - u).powf(1.4)))
            });
            let pos = path(head);
            fx::glow_circle_mesh(&mut mesh, pos, 4., 26., alpha(p.agent[1], 0.6), 1.);
            draw::flare(&mut mesh, pos, 22., Color32::WHITE);
            painter.add(Shape::mesh(std::mem::take(&mut mesh)));
            painter.circle_filled(pos, 3.4, Color32::WHITE);
        }
    }
    if (0.0..0.45).contains(&s) {
        let k = 1. - s / 0.45;
        painter.rect_filled(screen, 0., alpha(p.agent[0], 0.2 * k * k));
    }
    if (0.0..0.8).contains(&s) {
        let k = 1. - s / 0.8;
        let at = eclipse::glint(c, Fx::of(ctx).deco() as f32);
        draw::flare(
            &mut mesh,
            at,
            40. + 200. * k * k,
            alpha(Color32::WHITE, 0.85 * k),
        );
    }
    painter.add(Shape::mesh(mesh));
}
