//! The Premium hero: an eclipse whose corona breathes and streams. An active plan turns it
//! into a ring of fire, and a landing gift flares it.
use super::draw::{self, hash};
use crate::{
    fx::{self, Fx},
    style::{Palette, alpha},
    theme::hex,
};
use egui::{Color32, Mesh, Painter, Pos2, Stroke, Ui, vec2};
use std::f32::consts::TAU;

pub(super) const HEIGHT: f32 = 196.;
pub(super) const MOON: f32 = 40.;

/// How the eclipse looks this frame.
#[derive(Clone, Copy)]
pub(super) struct Look {
    /// 0 for a total eclipse (no plan), 1 for the ring of fire (active plan).
    pub lit: f32,
    /// Celebration strength, negative while the corona gathers before it.
    pub flare: f32,
    /// Size relative to the Premium screen's hero.
    pub scale: f32,
}

/// Allocates the hero on the Premium screen, paints it and returns its centre.
pub(super) fn paint(ui: &mut Ui, p: &Palette, lit: f32, flare: f32) -> Pos2 {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
    let c = r.center();
    if ui.is_rect_visible(r.expand(140.)) {
        let tilt = if Fx::of(ui.ctx()).full() {
            ui.ctx().pointer_hover_pos().map_or(0., |pos| {
                ((pos.x - c.x) / r.width()).clamp(-0.5, 0.5) * 0.18
            })
        } else {
            0.
        };
        let look = Look {
            lit,
            flare,
            scale: 1.,
        };
        draw(ui.painter(), p, c, look, tilt);
    }
    c
}

/// Paints the eclipse centred on `c`, its orbits leaning by `tilt` radians.
pub(super) fn draw(painter: &Painter, p: &Palette, c: Pos2, look: Look, tilt: f32) {
    let Look {
        lit,
        flare,
        scale: k,
    } = look;
    let t = Fx::of(painter.ctx()).deco() as f32;
    let m = MOON * k;
    let glow = flare.max(0.);
    let reach = 1. + 1.8 * flare;
    let orbit = |a: f32, s: f32| {
        let (x, y) = (a.cos() * s * k, a.sin() * s * k * 0.235);
        let angle = -0.26 + tilt;
        c + vec2(
            x * angle.cos() - y * angle.sin(),
            x * angle.sin() + y * angle.cos(),
        )
    };

    let mut back = Mesh::default();
    let violet = alpha(p.agent[2], 0.2 + 0.25 * glow);
    fx::glow_circle_mesh(&mut back, c, m, 84. * k, violet, 1.);
    let core = alpha(p.agent[1], 0.28 + 0.32 * lit + 0.3 * glow);
    fx::glow_circle_mesh(
        &mut back,
        c,
        m,
        (22. + 20. * lit + 50. * glow) * k,
        core,
        1.,
    );
    for i in 0..7 {
        let a0 = i as f32 * TAU / 7. + t * 0.02 + 0.3 * (t * 0.07 + i as f32).sin();
        let bend = (hash(i, 4) - 0.5) * 0.9 + 0.15 * (t * 0.4 + i as f32).sin();
        let len = (58. + 70. * hash(i, 5)) * (0.7 + 0.3 * lit) * reach.max(0.3) * k;
        let points: Vec<_> = (0..24)
            .map(|j| {
                let u = j as f32 / 23.;
                let a = a0 + bend * u * u;
                c + vec2(a.cos(), a.sin()) * (m - 2. + len * u)
            })
            .collect();
        let width = (5. + 4. * lit) * k;
        draw::ribbon(&mut back, &points, |u| {
            let col = fx::mix(p.agent[0], p.agent[1], u);
            (
                width * (1. - u).powf(1.3) + 0.5,
                alpha(col, (0.24 + 0.14 * lit) * (1. - u).powf(1.5)),
            )
        });
    }
    let crowns = [
        (
            72,
            24. + 22. * lit,
            t,
            0.05,
            alpha(p.agent[1], 0.4 + 0.25 * lit),
        ),
        (40, 13. + 11. * lit, t * 1.3, -0.04, alpha(p.agent[0], 0.75)),
    ];
    for (n, len, time, spin, col) in crowns {
        let crown = draw::Crown {
            n,
            len: len * reach * k,
            spin,
            col,
        };
        draw::rays(&mut back, c, m - 2., time, crown);
    }
    painter.add(back);

    let satellites = |front: bool| {
        for (j, s) in [92., 128.].into_iter().enumerate() {
            let start = if front { 0. } else { TAU / 2. };
            let points: Vec<_> = (0..=72)
                .map(|i| orbit(start + i as f32 * TAU / 144., s))
                .collect();
            let strength = if j == 0 { 0.5 } else { 0.26 } * if front { 1. } else { 0.55 };
            painter.add(egui::Shape::line(
                points,
                Stroke::new(1., alpha(p.ink, strength)),
            ));
        }
        let mut mesh = Mesh::default();
        for (j, s) in [92., 128.].into_iter().enumerate() {
            for i in 0..3 {
                let a = t * (0.38 + j as f32 * 0.17) + i as f32 * TAU / 3. + j as f32;
                if (a.sin() > 0.) == front {
                    let pos = orbit(a, s);
                    let size = if i == 0 { 2.2 } else { 1.2 } * k;
                    painter.circle_filled(pos, size, Color32::WHITE);
                    fx::glow_circle_mesh(
                        &mut mesh,
                        pos,
                        size,
                        size * 5.,
                        alpha(p.agent[j], 0.7),
                        1.,
                    );
                    if i == 0 {
                        draw::flare(&mut mesh, pos, 9. * k, p.agent[0]);
                    }
                }
            }
        }
        painter.add(mesh);
    };
    satellites(false);

    // The sun behind the moon: hidden in totality, a blazing ring once lit.
    let fire = lit.max(glow);
    painter.circle_filled(c, m, fx::mix(p.agent[0], Color32::WHITE, 0.55));
    let mut rim = Mesh::default();
    draw::halo(
        &mut rim,
        c,
        m,
        (2.5 + 4. * fire) * k,
        alpha(fx::mix(p.agent[0], Color32::WHITE, 0.4), 0.9),
    );
    for (i, a) in [2.25, 3.95, 5.35].into_iter().enumerate() {
        let a = a + 0.05 * (t * 0.3 + i as f32).sin();
        let rise = (5. + 3. * hash(i, 9)) * k * (0.6 + 0.4 * fire);
        let points: Vec<_> = (0..=12)
            .map(|j| {
                let u = j as f32 / 12.;
                let b = a + (u - 0.5) * 0.16;
                c + vec2(b.cos(), b.sin()) * (m + rise * (u * std::f32::consts::PI).sin())
            })
            .collect();
        draw::ribbon(&mut rim, &points, |_| {
            (1.8 * k, alpha(hex(0xff7aa0), 0.55 + 0.35 * fire))
        });
    }
    painter.add(rim);
    let moon = m * (1. - 0.085 * fire);
    painter.circle_filled(c, moon, hex(0x0b0820));
    let mut shade = Mesh::default();
    draw::halo(
        &mut shade,
        c + vec2(-3., 4.) * k,
        moon - 6. * k,
        6. * k,
        alpha(p.agent[2], 0.16),
    );
    painter.add(shade);

    let mut shine = Mesh::default();
    let pulse = 1. + 0.12 * (t * 2.1).sin();
    let len = ((20. + 10. * lit) * pulse + 36. * glow) * k;
    draw::flare(&mut shine, glint(c, t, k), len, Color32::WHITE);
    painter.add(shine);
    satellites(true);
}

/// The diamond-ring glint on the rim of an eclipse of `scale` at time `t`.
pub(super) fn glint(c: Pos2, t: f32, scale: f32) -> Pos2 {
    let a = -0.85 + 0.18 * (t * 0.6).sin();
    c + vec2(a.cos(), a.sin()) * MOON * scale
}
