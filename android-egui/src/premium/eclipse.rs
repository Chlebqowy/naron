//! The Premium hero: an eclipsed sun whose corona breathes, brightens with an active plan
//! and flares when a gift lands.
use super::draw;
use crate::{
    fx::{self, Fx},
    style::{Palette, alpha},
    theme::hex,
};
use egui::{Color32, Mesh, Pos2, Stroke, Ui, vec2};
use std::f32::consts::TAU;

pub(super) const HEIGHT: f32 = 196.;
pub(super) const MOON: f32 = 40.;

/// Paints the hero and returns its centre. `lit` is 0 without a plan and 1 with one;
/// `flare` is the celebration strength (negative while the corona gathers before it).
pub(super) fn paint(ui: &mut Ui, p: &Palette, lit: f32, flare: f32) -> Pos2 {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
    let c = r.center();
    if !ui.is_rect_visible(r.expand(120.)) {
        return c;
    }
    let fx = Fx::of(ui.ctx());
    let t = fx.deco() as f32;
    let painter = ui.painter();
    let tilt = if fx.full() {
        ui.ctx().pointer_hover_pos().map_or(0., |pos| {
            ((pos.x - c.x) / r.width()).clamp(-0.5, 0.5) * 0.18
        })
    } else {
        0.
    };
    let orbit = |a: f32, s: f32| {
        let x = a.cos() * s;
        let y = a.sin() * s * 0.235;
        let angle = -0.26 + tilt;
        c + vec2(
            x * angle.cos() - y * angle.sin(),
            x * angle.sin() + y * angle.cos(),
        )
    };
    let glow = flare.max(0.);
    let reach = 1. + 1.8 * flare;
    let mut back = Mesh::default();
    fx::glow_circle_mesh(
        &mut back,
        c,
        MOON,
        80.,
        alpha(p.agent[2], 0.2 + 0.25 * glow),
        1.,
    );
    fx::glow_circle_mesh(
        &mut back,
        c,
        MOON,
        22. + 18. * lit + 50. * glow,
        alpha(p.agent[1], 0.3 + 0.3 * lit + 0.3 * glow),
        1.,
    );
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
            len: len * reach,
            spin,
            col,
        };
        draw::rays(&mut back, c, MOON - 2., time, crown);
    }
    painter.add(back);

    let satellites = |front: bool, painter: &egui::Painter| {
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
                    let size = if i == 0 { 2.2 } else { 1.2 };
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
                        draw::flare(&mut mesh, pos, 9., p.agent[0]);
                    }
                }
            }
        }
        painter.add(mesh);
    };
    satellites(false, painter);

    painter.circle_filled(c, MOON, hex(0x0b0820));
    let mut rim = Mesh::default();
    draw::halo(
        &mut rim,
        c + vec2(-3., 4.),
        MOON - 6.,
        6.,
        alpha(p.agent[2], 0.16),
    );
    draw::halo(&mut rim, c, MOON, 2.5 + 3. * glow, alpha(p.agent[0], 0.8));
    painter.add(rim);
    painter.circle_stroke(
        c,
        MOON,
        Stroke::new(1.2, fx::mix(p.agent[0], Color32::WHITE, 0.6)),
    );

    let glint = glint(c, t);
    let mut shine = Mesh::default();
    let pulse = 1. + 0.12 * (t * 2.1).sin();
    draw::flare(
        &mut shine,
        glint,
        (20. + 10. * lit) * pulse + 36. * glow,
        Color32::WHITE,
    );
    painter.add(shine);
    satellites(true, painter);
    c
}

/// The diamond-ring glint on the moon's rim at time `t`.
pub(super) fn glint(c: Pos2, t: f32) -> Pos2 {
    let a = -0.85 + 0.18 * (t * 0.6).sin();
    c + vec2(a.cos(), a.sin()) * MOON
}
