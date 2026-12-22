//! The motion of first-time setup: items that settle in one after another when a page first
//! shows, a progress rail with a travelling glow, and a burst of sparks when everything is ready.
//! All of it stands still with animations off ([`Fx::none`], reduced motion).

use crate::fx::Fx;
use crate::style::Palette;
use crate::theme::{self, Gradient, fade};
use egui::{Context, Id, LayerId, Order, Rect, Sense, Ui, pos2, vec2};

/// Seconds between one item and the next starting to appear.
const STAGGER: f64 = 0.075;
/// Seconds one item takes to settle.
const SETTLE: f64 = 0.5;

fn still(ctx: &Context) -> bool {
    let fx = Fx::of(ctx);
    fx.none() || fx.still
}

/// When this item was first drawn in this run; remembered, so it plays once.
fn first_seen(ctx: &Context, id: Id) -> f64 {
    let now = Fx::of(ctx).time;
    ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now))
}

/// `add` fades in and slides up into place, `index` places after the ones before it.
pub(super) fn reveal<R>(ui: &mut Ui, key: &str, index: usize, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    if still(&ctx) {
        return add(ui);
    }
    let id = Id::unique(("setup-reveal", key, index));
    let t = ((Fx::of(&ctx).time - first_seen(&ctx, id) - index as f64 * STAGGER) / SETTLE).clamp(0.0, 1.0) as f32;
    if t >= 1.0 {
        return add(ui);
    }
    ctx.request_repaint();
    let eased = 1.0 - (1.0 - t).powi(3);
    ui.scope(|ui| {
        ui.set_opacity(eased);
        ui.add_space((1.0 - eased) * 18.0);
        add(ui)
    })
    .inner
}

/// 0 → 1 over `secs` from the first time `key` is asked for, eased out; 1 with motion off.
pub(super) fn grow(ctx: &Context, key: &str, secs: f64) -> f32 {
    if still(ctx) {
        return 1.0;
    }
    let t = ((Fx::of(ctx).time - first_seen(ctx, Id::unique(("setup-grow", key)))) / secs).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    1.0 - (1.0 - t).powi(3)
}

/// The steps as a rail: done ones filled, the current one glowing, a light running along the filled part.
pub(super) fn rail(ui: &mut Ui, pal: &Palette, step: usize, total: usize) {
    let ctx = ui.ctx().clone();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let gap = 4.0;
    let w = (rect.width() - gap * (total as f32 - 1.0)) / total as f32;
    // The fill follows the step smoothly instead of jumping.
    let shown = if still(&ctx) { step as f32 } else { ctx.animate_value_with_time(Id::unique("setup-rail"), step as f32, 0.6) };
    let fx = Fx::of(&ctx);
    let p = ui.painter();
    for i in 0..total {
        let seg = Rect::from_min_size(pos2(rect.left() + i as f32 * (w + gap), rect.top()), vec2(w, rect.height()));
        p.rect_filled(seg, 3.0, fade(pal.text_muted, 0.22));
        let fill = (shown + 1.0 - i as f32).clamp(0.0, 1.0);
        if fill > 0.0 {
            // One gradient spans the whole bar; each segment shows its own slice of it.
            let part = Rect::from_min_size(seg.min, vec2(w * fill, seg.height()));
            let at = |x: f32| mix_c(pal.agent[0], pal.agent[1], ((x - rect.left()) / rect.width()).clamp(0.0, 1.0));
            let g = Gradient::new(90.0, &[(0.0, at(part.left())), (1.0, at(part.right()))]);
            theme::gradient_rect(p, part, 3.0, &g);
        }
    }
    if fx.full() && step < total {
        // A soft light sweeping over everything that is done, then pausing.
        let reach = rect.left() + (w + gap) * (shown + 1.0).min(total as f32) - gap;
        let cycle = (fx.time % 2.8) as f32 / 1.6;
        if cycle < 1.0 {
            let x = rect.left() + (reach - rect.left()) * cycle;
            let glow = Rect::from_min_max(pos2((x - 26.0).max(rect.left()), rect.top()), pos2((x + 26.0).min(reach), rect.bottom()));
            theme::gradient_rect(p, glow, 3.0, &Gradient::new(90.0, &[(0.0, egui::Color32::TRANSPARENT), (0.5, fade(egui::Color32::WHITE, 0.5)), (1.0, egui::Color32::TRANSPARENT)]));
        }
        fx.animate(&ctx);
    }
}

/// Sparks thrown up once, where the cursor is, when the last step is reached.
pub(super) fn burst(ui: &mut Ui, ctx: &Context, pal: &Palette) {
    if still(ctx) {
        return;
    }
    let age = (Fx::of(ctx).time - first_seen(ctx, Id::unique("setup-burst"))) as f32;
    const LIFE: f32 = 1.9;
    if age >= LIFE {
        return;
    }
    ctx.request_repaint();
    let origin = pos2(ui.max_rect().center().x, ui.cursor().top() + 24.0);
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("setup-burst-layer")));
    let colours = [pal.agent[0], pal.agent[1], pal.success, pal.warning];
    for i in 0..36 {
        // A golden-angle fan: even, with no two sparks alike.
        let angle = i as f32 * 2.399_963 - std::f32::consts::FRAC_PI_2;
        let speed = 120.0 + (i % 7) as f32 * 38.0;
        let spread = 0.55 + 0.45 * ((i * 13 % 10) as f32 / 10.0);
        let at = pos2(origin.x + angle.cos() * speed * age * spread, origin.y + angle.sin() * speed * age * spread + 260.0 * age * age);
        let life = (1.0 - age / LIFE).clamp(0.0, 1.0);
        painter.circle_filled(at, 1.5 + (i % 3) as f32 * 0.9, fade(colours[i % colours.len()], life));
    }
}

/// Setup's own sky shape: five thin orbits, one per agent and one for the local model, nested round a point above the top
/// right corner. Each is a single clean line in its own colour, spaced apart, so none blend; a
/// small moon travels each one. Still with motion off.
pub(super) fn orbits(ui: &Ui, rect: Rect) {
    use egui::{Pos2, Shape, Stroke};
    let ctx = ui.ctx();
    let time = if still(ctx) { 0.0 } else { Fx::of(ctx).time as f32 };
    if !still(ctx) {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    let painter = ui.painter().with_clip_rect(rect);
    let vmax = rect.width().max(rect.height()) / 100.0;
    let centre = pos2(rect.right() + 6.0 * vmax, rect.top() - 8.0 * vmax);
    use crate::backdrop::Agent as A;
    let agents = [A::Agy, A::Claude, A::Codex, A::Kimi, A::Local];
    for (i, agent) in agents.into_iter().enumerate() {
        let hue = theme::agent_hues(agent)[0];
        let k = i as f32;
        let (rx, ry) = ((46.0 + 17.0 * k) * vmax, (27.0 + 10.0 * k) * vmax);
        let tilt = (-24.0 + 3.0 * k + 0.6 * (time * 0.05 + k).sin()).to_radians();
        let (s, c) = tilt.sin_cos();
        let at = |t: f32| -> Pos2 {
            let (x, y) = (rx * t.cos(), ry * t.sin());
            centre + vec2(x * c - y * s, x * s + y * c)
        };
        let pts: Vec<Pos2> = (0..=120).map(|n| at(n as f32 / 120.0 * std::f32::consts::TAU)).collect();
        painter.add(Shape::line(pts, Stroke::new(1.0, fade(hue, 0.32))));
        let moon = at(std::f32::consts::PI * 0.55 + time * (0.06 - 0.01 * k) + k * 1.7);
        painter.circle_filled(moon, 7.0, fade(hue, 0.07));
        painter.circle_filled(moon, 2.6, fade(hue, 0.75));
    }
    // Below the lines: the limb of a planet rising from the bottom edge, in the local model's green.
    let green = theme::agent_hues(A::Local)[1];
    let r = rect.width().max(rect.height() * 0.6) * 1.05;
    let limb = pos2(rect.center().x - 0.12 * rect.width(), rect.bottom() - 15.0 * vmax + r);
    painter.circle_filled(limb, r, fade(green, 0.07));
    for (n, grow) in [0.0, 3.0, 7.0, 13.0].into_iter().enumerate() {
        painter.circle_stroke(limb, r + grow, Stroke::new(if n == 0 { 1.2 } else { 1.0 }, fade(green, [0.55, 0.22, 0.10, 0.04][n])));
    }
}

fn mix_c(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    egui::Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
    )
}
