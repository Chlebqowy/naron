use super::draw;
use crate::{
    fx::Fx,
    style::{Palette, alpha},
    theme::hex,
};
use egui::{Mesh, Ui, vec2};
pub(super) fn palette() -> Palette {
    let colors = [
        0xffe6a3, 0xffb557, 0xb390ff, 0xffdc98, 0x834bc2, 0x653ebb, 0x542879, 0x120e2c, 0x100b23,
        0x080714,
    ];
    Palette::from_tokens(|i| hex(colors[i]))
}
/// The fixed aurora sky; `surge` (0..1) brightens it during a celebration.
pub(super) fn paint(ui: &Ui, surge: f32) {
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
                mesh.colored_vertex(
                    r.min + vec2(x, y + offset * width * (1. + 0.4 * surge)),
                    alpha(hex(color), (a * (1. + 1.3 * surge)).min(1.)),
                );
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
    if fx.full() {
        let mut embers = Mesh::default();
        for i in 0..28 {
            let speed = 10. + 16. * draw::hash(i, 11);
            let climb = (t * speed + draw::hash(i, 12) * h) % (h + 40.);
            let y = h + 20. - climb;
            let x = w * draw::hash(i, 13) + (t * 0.5 + i as f32).sin() * 14.;
            let fade = (climb / 80.).min(1.) * (1. - climb / (h + 40.)) * (0.6 + 0.4 * surge);
            let size = 0.8 + 1.2 * draw::hash(i, 14);
            let col = alpha(hex(if i % 4 == 0 { 0xd2a4ff } else { 0xffc46e }), fade);
            crate::fx::glow_circle_mesh(
                &mut embers,
                r.min + vec2(x, y),
                size,
                size * 4.,
                alpha(col, 0.5),
                1.,
            );
            p.circle_filled(r.min + vec2(x, y), size * 0.7, col);
        }
        p.add(embers);
    }
    let phase = (t * 0.2).fract() * 6.;
    if fx.full() && phase < 1. {
        let head = r.min + vec2(w * (1. - phase), phase * h * 0.32);
        let fade = (1. - phase) * phase.min(0.15) / 0.15;
        let points: Vec<_> = (0..24)
            .map(|i| head + vec2(4., -1.6) * i as f32 * 3.)
            .collect();
        let mut mesh = Mesh::default();
        draw::ribbon(&mut mesh, &points, |u| {
            (2.2 * (1. - u), alpha(hex(0xffdc99), fade * (1. - u)))
        });
        draw::flare(&mut mesh, head, 10., alpha(hex(0xffffff), fade));
        p.add(mesh);
    }
}
