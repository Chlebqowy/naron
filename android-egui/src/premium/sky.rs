use crate::{
    fx::Fx,
    style::{Palette, alpha},
    theme::hex,
};
use egui::{Mesh, Stroke, Ui, vec2};
pub(super) fn palette() -> Palette {
    let colors = [
        0xffe6a3, 0xffb557, 0xb390ff, 0xffdc98, 0x834bc2, 0x653ebb, 0x542879, 0x120e2c, 0x100b23,
        0x080714,
    ];
    Palette::from_tokens(|i| hex(colors[i]))
}
pub(super) fn paint(ui: &Ui, start: Option<f64>) {
    let ctx = ui.ctx();
    let fx = Fx::of(ctx);
    fx.animate(ctx);
    let t = fx.deco() as f32;
    let r = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::background());
    p.rect_filled(r, 0., hex(0x080718));
    let w = r.width();
    let h = r.height();
    let drift = if fx.full() {
        ctx.pointer_hover_pos()
            .map_or(egui::Vec2::ZERO, |pos| (pos - r.center()) * 0.018)
    } else {
        egui::Vec2::ZERO
    };
    for (j, (color, base, slope)) in [
        (0x633afa, 0.07, -0.23),
        (0xb14cef, 0.18, -0.32),
        (0xffab5c, 0.09, -0.27),
        (0x533eff, 0.95, 0.24),
        (0xb451ee, 1.04, 0.3),
    ]
    .into_iter()
    .enumerate()
    {
        let mut mesh = Mesh::default();
        for i in 0..=96 {
            let u = i as f32 / 96.;
            let x = u * (w + 40.) - 20.;
            let wave = (u * 5. + t * 0.24 + j as f32 * 0.7).sin();
            let y = h * (base + slope * (u - 0.5))
                + wave * 29.
                + (u * 10. - t * 0.27).cos() * 8.
                + drift.y;
            let width = (if j == 2 { 22. } else { 64. }) * (1. + wave * 0.37);
            for (k, (offset, a)) in [
                (-2., 0.),
                (-0.5, 0.13),
                (0., 0.38),
                (0.14, 0.21),
                (1., 0.06),
                (2., 0.),
            ]
            .into_iter()
            .enumerate()
            {
                mesh.colored_vertex(r.min + vec2(x, y + offset * width), alpha(hex(color), a));
                if i > 0 && k > 0 {
                    let n = i * 6 + k as u32;
                    mesh.add_triangle(n - 7, n - 6, n);
                    mesh.add_triangle(n - 7, n, n - 1);
                }
            }
        }
        p.add(mesh);
    }
    for i in 0..156 {
        let u = ((i * 769) % 997) as f32 / 997.;
        let v = ((i * i * 31 + 71 * i) % 991) as f32 / 991.;
        let pos = r.min + vec2(w * u, h * v) + drift * (u + 0.2);
        let brightness = 0.43 + 0.29 * (t * 1.1 + i as f32).sin();
        p.circle_filled(
            pos,
            if i % 9 == 0 { 1.15 } else { 0.62 },
            alpha(hex(0xffefce), brightness),
        );
    }
    let phase = (t * 0.2).fract() * 6.;
    if fx.full() && phase < 1. {
        let head = r.min + vec2(w * (1. - phase), phase * h * 0.32);
        for i in 0..20 {
            let d = vec2(4., -1.6);
            p.line_segment(
                [head + d * i as f32, head + d * (i + 1) as f32],
                Stroke::new(1., alpha(hex(0xffdc99), 0.8 - i as f32 * 0.04)),
            );
        }
    }
    if let Some(start) = start
        && fx.full()
    {
        if fx.deco() < start {
            trail(ctx, (1. - (start - fx.deco()) / FLIGHT) as f32);
        }
        let q = ((fx.deco() - start) / 2.4) as f32;
        if (0.0..1.0).contains(&q) {
            let c = r.center_top() + vec2(0., 85.);
            let fade = (1. - q).powi(2);
            let radius = h * (1. - (1. - q).powi(3));
            for i in 0..18 {
                p.circle_stroke(
                    c,
                    radius + i as f32 * 2.,
                    Stroke::new(2., alpha(hex(0xffcf77), fade * 0.5 / (i + 1) as f32)),
                );
            }
            for i in 0..115 {
                let a = i as f32 * 2.4;
                let dir = vec2(a.cos(), a.sin());
                let pos = c
                    + dir * (32. + radius * (0.1 + (i % 13) as f32 * 0.066))
                    + vec2(0., q * q * 235.);
                p.line_segment(
                    [pos, pos + dir * (2. + 10. * fade)],
                    Stroke::new(
                        1.6,
                        alpha(hex(if i % 3 == 0 { 0xd399ff } else { 0xffd989 }), 1. - q),
                    ),
                );
            }
        }
    }
}

pub(super) const FLIGHT: f64 = 0.92;
fn trail(ctx: &egui::Context, progress: f32) {
    let r = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("gift flight"),
    ));
    let from = r.center_bottom() - vec2(0., 54.);
    let to = r.center_top() + vec2(0., 85.);
    for i in (0..45).rev() {
        let u = (progress - i as f32 * 0.006).clamp(0., 1.);
        let pos = from
            + (to - from) * (u * u * (3. - 2. * u))
            + vec2((u * std::f32::consts::TAU).sin() * r.width() * 0.22, 0.);
        let f = 1. - i as f32 / 45.;
        p.circle_filled(pos, 12. * f, alpha(hex(0xffaa44), 0.065 * f));
        p.circle_filled(pos, 3.8 * f, alpha(hex(0xffe6a3), f));
        if i == 0 {
            p.circle_filled(pos, 4., hex(0xffffff));
        }
    }
}
