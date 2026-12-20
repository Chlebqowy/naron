use crate::{
    fx::Fx,
    style::{Palette, alpha},
};
use egui::{Color32, Stroke, Ui, vec2};
use std::f32::consts::TAU;

pub(super) fn paint(ui: &mut Ui, p: &Palette, activated: Option<f64>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 138.), egui::Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let fx = Fx::of(ui.ctx());
    let t = fx.deco() as f32;
    let painter = ui.painter_at(r);
    let c = r.center();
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
    let shine = |pos: egui::Pos2, size: f32, col: Color32| {
        for i in (1..=8).rev() {
            painter.circle_filled(pos, size * i as f32, alpha(col, 0.07));
        }
        painter.circle_filled(pos, size, Color32::WHITE);
    };
    for i in 0..52 {
        let x = ((i * 73) % 107) as f32 / 107. - 0.5;
        let y = ((i * 31) % 53) as f32 / 53. - 0.5;
        painter.circle_filled(
            c + vec2(x * r.width(), y * 121.),
            if i % 5 == 0 { 1.15 } else { 0.65 },
            alpha(p.ink, 0.48 + 0.32 * (i as f32 + t).sin()),
        );
    }
    for i in (1..=36).rev() {
        painter.circle_filled(
            c,
            34. + i as f32,
            alpha(p.agent[1], 0.064 * (1. - i as f32 / 37.)),
        );
    }
    let burst = activated.map_or(0., |start| ((fx.deco() - start) as f32 / 1.6).clamp(0., 1.));
    if fx.full() && burst > 0. && burst < 1. {
        for i in 0..32 {
            let a = i as f32 * 2.4;
            painter.circle_filled(
                c + vec2(a.cos(), a.sin()) * (36. + burst * (25. + (i % 5) as f32 * 14.)),
                2. * (1. - burst),
                p.ink,
            );
        }
    }
    for front in [false, true] {
        for (j, s) in [84., 115.].into_iter().enumerate() {
            let start = if front { 0. } else { TAU / 2. };
            let points = (0..=72)
                .map(|i| orbit(start + i as f32 * TAU / 144., s))
                .collect();
            painter.add(egui::Shape::line(
                points,
                Stroke::new(1., alpha(p.ink, if j == 0 { 0.55 } else { 0.28 })),
            ));
            for i in 0..3 {
                let a = t * (0.38 + j as f32 * 0.17) + i as f32 * TAU / 3. + j as f32;
                if (a.sin() > 0.) == front {
                    shine(orbit(a, s), if i == 0 { 2.1 } else { 1.1 }, p.agent[j]);
                }
            }
        }
        if !front {
            painter.circle_filled(c, 36., p.agent[0]);
            painter.circle_filled(c + vec2(1., 1.), 35., Color32::from_rgb(15, 10, 31));
            painter.circle_stroke(c, 36., Stroke::new(1., Color32::WHITE));
            let a = -0.85 + 0.18 * (t * 0.6).sin();
            let glint = c + vec2(a.cos(), a.sin()) * 36.;
            shine(glint, 3.8, p.agent[0]);
            for v in [vec2(19., 0.), vec2(0., 12.)] {
                painter.line_segment([glint - v, glint + v], Stroke::new(1., Color32::WHITE));
            }
        }
    }
}
