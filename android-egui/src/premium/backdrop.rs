//! The Premium backdrop, shared by every Premium-only screen. It is deliberately unlike the
//! regular Naron sky (one agent's nebula, white stars, orbit arc): it combines every agent's
//! colours. Light falls from a crown above, aurora curtains flowing through all the agents'
//! hues fold across the top and bottom, and glitter and embers in their tints drift. Paint it first, on the screen's background layer:
//! `backdrop::paint(&ctx.layer_painter(LayerId::background()), rect, Mood::Calm, 0.)`,
//! then use [`palette`] for the screen's controls.
use super::{
    aurora, draw,
    spectrum::{Shade, Spectrum},
};
use crate::{
    fx::Fx,
    style::{Palette, alpha},
    theme::hex,
};
use egui::{Mesh, Painter, Rect, vec2};

/// The Premium palette: gold accents over deep violet.
pub(crate) fn palette() -> Palette {
    let colors = [
        0xffe6a3, 0xffb557, 0xb390ff, 0xffdc98, 0x834bc2, 0x653ebb, 0x542879, 0x120e2c, 0x100b23,
        0x080714,
    ];
    Palette::from_tokens(|i| hex(colors[i]))
}

/// How much the backdrop shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mood {
    /// Showcase screens with little text: full aurora, embers and shooting stars.
    Hero,
    /// Dense screens: fainter aurora and fewer embers, no shooting stars.
    Calm,
}

/// Paints the backdrop over `r`. `surge` (0..1) brightens it during a celebration.
pub(crate) fn paint(painter: &Painter, r: Rect, mood: Mood, surge: f32) {
    let ctx = painter.ctx();
    let fx = Fx::of(ctx);
    fx.animate(ctx);
    let t = fx.deco() as f32;
    let level = if mood == Mood::Hero { 1. } else { 0.4 };
    let (w, h) = (r.width(), r.height());
    let drift = if fx.full() {
        ctx.pointer_hover_pos()
            .filter(|pos| r.contains(*pos))
            .map_or(egui::Vec2::ZERO, |pos| (pos - r.center()) * 0.018)
    } else {
        egui::Vec2::ZERO
    };
    let mut sky = Mesh::default();
    for (y, col) in [(0., 0x150c30), (0.45, 0x0a0820), (1., 0x05040f)] {
        sky.colored_vertex(r.left_top() + vec2(0., h * y), hex(col));
        sky.colored_vertex(r.right_top() + vec2(0., h * y), hex(col));
    }
    for i in [0, 2] {
        sky.add_triangle(i, i + 1, i + 3);
        sky.add_triangle(i, i + 3, i + 2);
    }
    let sp = Spectrum::new();
    aurora::crown(&mut sky, r, &sp, t, level * (1. + 0.6 * surge));
    let stars = |mesh: &mut Mesh, layer: usize| {
        let (count, size, depth, speed) = [
            (110, 0.55, 0.3, 1.5),
            (50, 0.9, 0.7, 3.),
            (12, 1.3, 1.2, 5.),
        ][layer];
        for i in 0..count {
            let id = i + layer * 1000;
            let x = (w * draw::hash(id, 31) + t * speed).rem_euclid(w);
            let pos = r.min + vec2(x, h * draw::hash(id, 32)) + drift * depth;
            let twinkle = 0.5 + 0.5 * (t * (0.8 + 1.6 * draw::hash(id, 33)) + i as f32).sin();
            let tint = crate::fx::mix(sp.of(i, Shade::Ink), egui::Color32::WHITE, 0.45);
            let col = alpha(tint, 0.3 + 0.45 * twinkle);
            if layer == 2 {
                draw::flare(mesh, pos, 5. + 6. * twinkle, col);
            }
            let s = size * (0.8 + 0.4 * draw::hash(id, 34));
            let b = mesh.vertices.len() as u32;
            for d in [vec2(-s, 0.), vec2(0., -s), vec2(s, 0.), vec2(0., s)] {
                mesh.colored_vertex(pos + d, col);
            }
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b, b + 2, b + 3);
        }
    };
    stars(&mut sky, 0);
    aurora::curtains(&mut sky, r, &sp, t, level, surge, drift);
    stars(&mut sky, 1);
    stars(&mut sky, 2);
    if fx.full() {
        let count = if mood == Mood::Hero { 28 } else { 12 };
        for i in 0..count {
            let speed = 10. + 16. * draw::hash(i, 11);
            let climb = (t * speed + draw::hash(i, 12) * h) % (h + 40.);
            let x = w * draw::hash(i, 13) + (t * 0.5 + i as f32).sin() * 14.;
            let pos = r.min + vec2(x, h + 20. - climb);
            let fade = (climb / 80.).min(1.) * (1. - climb / (h + 40.)) * (0.6 + 0.4 * surge);
            let size = 0.8 + 1.2 * draw::hash(i, 14);
            let col = alpha(sp.of(i, Shade::Light), fade);
            crate::fx::glow_circle_mesh(&mut sky, pos, size, size * 4., alpha(col, 0.5), 1.);
            draw::flare(&mut sky, pos, size * 2.5, col);
        }
    }
    let phase = (t * 0.2).fract() * 6.;
    if fx.full() && mood == Mood::Hero && phase < 1. {
        let head = r.min + vec2(w * (1. - phase), phase * h * 0.32);
        let fade = (1. - phase) * phase.min(0.15) / 0.15;
        let points: Vec<_> = (0..24)
            .map(|i| head + vec2(4., -1.6) * i as f32 * 3.)
            .collect();
        draw::ribbon(&mut sky, &points, |u| {
            (2.2 * (1. - u), alpha(hex(0xffdc99), fade * (1. - u)))
        });
        draw::flare(&mut sky, head, 10., alpha(hex(0xffffff), fade));
    }
    aurora::vignette(&mut sky, r);
    painter.add(sky);
}

#[cfg(all(test, not(target_os = "android")))]
#[test]
#[ignore = "requires a graphics adapter"]
fn capture_moods() {
    let dir = std::path::PathBuf::from(std::env::var_os("NARON_CAPTURE_DIR").unwrap());
    for mood in [Mood::Hero, Mood::Calm] {
        let mut ready = false;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(360., 720.))
            .with_step_dt(1. / 24.)
            .wgpu()
            .build_ui(move |ui| {
                if !std::mem::replace(&mut ready, true) {
                    crate::style::install_fonts(ui.ctx());
                    return;
                }
                let p = palette();
                crate::style::apply_visuals(ui.ctx(), &p, false);
                let painter = ui.ctx().layer_painter(egui::LayerId::background());
                paint(&painter, ui.ctx().content_rect(), mood, 0.);
                ui.add_space(250.);
                for title in ["Usage this month", "Synced devices"] {
                    crate::style::card(ui, &p, None, |ui| {
                        crate::style::field_label(ui, title);
                        ui.label("Lorem ipsum dolor sit amet, consectetur adipiscing elit.");
                        ui.label("Sed do eiusmod tempor incididunt ut labore.");
                    });
                    ui.add_space(12.);
                }
            });
        harness.run_steps(48);
        let name = if mood == Mood::Hero { "hero" } else { "calm" };
        harness
            .render()
            .unwrap()
            .save(dir.join(format!("backdrop-{name}.png")))
            .unwrap();
    }
}
