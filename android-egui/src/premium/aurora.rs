//! Aurora curtains, the light crown and the vignette of the Premium backdrop, coloured
//! by every agent's spectrum.
use super::{
    draw::hash,
    spectrum::{Shade, Spectrum},
};
use crate::{fx, style::alpha, theme::hex};
use egui::{Color32, Mesh, Rect, Vec2, vec2};
use std::f32::consts::TAU;

/// One aurora curtain: a folding bright edge with rays rising from it.
struct Curtain {
    /// Edge height as a fraction of the screen, at the centre and its slope across.
    base: f32,
    slope: f32,
    /// Fold amplitude and ray height in points.
    fold: f32,
    height: f32,
    /// Where along the agent spectrum the curtain starts.
    shift: f32,
    strength: f32,
    phase: f32,
}

const CURTAINS: [Curtain; 4] = [
    Curtain {
        base: 0.2,
        slope: -0.2,
        fold: 40.,
        height: 200.,
        shift: 0.,
        strength: 0.75,
        phase: 2.1,
    },
    Curtain {
        base: 0.17,
        slope: -0.12,
        fold: 46.,
        height: 170.,
        shift: 2.5,
        strength: 0.85,
        phase: 0.,
    },
    Curtain {
        base: 1.0,
        slope: 0.14,
        fold: 26.,
        height: 210.,
        shift: 1.2,
        strength: 0.7,
        phase: 4.2,
    },
    Curtain {
        base: 1.04,
        slope: 0.2,
        fold: 30.,
        height: 160.,
        shift: 3.7,
        strength: 0.6,
        phase: 5.3,
    },
];

/// Aurora curtains over `r`, flowing through the agents' hues. `surge` (0..1) brightens and
/// lifts them; `level` scales them for the backdrop's mood.
pub(super) fn curtains(
    mesh: &mut Mesh,
    r: Rect,
    sp: &Spectrum,
    t: f32,
    level: f32,
    surge: f32,
    drift: Vec2,
) {
    let (w, h) = (r.width(), r.height());
    let n = 150;
    for c in &CURTAINS {
        let base = mesh.vertices.len() as u32;
        for i in 0..=n {
            let u = i as f32 / n as f32;
            let x = u * (w + 80.) - 40.;
            let ph = c.phase;
            let hue = c.shift + u * 1.8 + t * 0.04;
            let edge = fx::mix(sp.at(hue, Shade::Mid), sp.at(hue, Shade::Light), 0.35);
            let mid = sp.at(hue + 0.15, Shade::Mid);
            let top = sp.at(hue + 0.3, Shade::Deep);
            let y = h * (c.base + c.slope * (u - 0.5))
                + c.fold * (u * 6.3 + t * 0.33 + ph).sin()
                + c.fold * 0.2 * (u * 31. + t * 0.8 + ph).sin()
                + c.fold * 0.4 * (u * 15. - t * 0.55 + ph * 2.).sin()
                + drift.y;
            let ray = 0.5 + 0.5 * (u * 90. + t * 1.5 + 3. * (u * 9. - t * 0.4 + ph).sin()).sin();
            let ray2 = 0.5 + 0.5 * (u * 37. - t * 0.9 + ph).sin();
            let env = (0.5 + 0.5 * (u * 4.1 - t * 0.22 + ph).sin()).powf(1.4);
            let k = 1.25 * level * c.strength * env * (0.1 + 0.9 * ray * ray) * (1. + 1.2 * surge);
            let height = c.height * (0.55 + 0.45 * ray2) * (1. + 0.35 * surge);
            let at = |dy: f32| r.min + vec2(x + drift.x * 0.5, y + dy);
            let a = |col: Color32, s: f32| alpha(col, (k * s).min(1.));
            mesh.colored_vertex(at(70.), Color32::TRANSPARENT);
            mesh.colored_vertex(at(14.), a(fx::mix(edge, mid, 0.3), 0.4));
            mesh.colored_vertex(at(0.), a(fx::mix(edge, Color32::WHITE, 0.1), 1.));
            mesh.colored_vertex(at(-height * 0.22), a(fx::mix(edge, mid, 0.6), 0.75));
            mesh.colored_vertex(at(-height * 0.6), a(mid, 0.35));
            mesh.colored_vertex(at(-height), a(top, 0.));
            if i > 0 {
                let j = base + i * 6;
                for q in 0..5 {
                    mesh.add_triangle(j - 6 + q, j - 5 + q, j + q + 1);
                    mesh.add_triangle(j - 6 + q, j + q + 1, j + q);
                }
            }
        }
    }
}

/// Light falling from a crown above the top edge, in slowly swaying beams, one agent's
/// hue each.
pub(super) fn crown(mesh: &mut Mesh, r: Rect, sp: &Spectrum, t: f32, level: f32) {
    let top = r.center_top();
    fx::glow_circle_mesh(
        mesh,
        top - vec2(0., 60.),
        40.,
        300.,
        alpha(sp.at(t * 0.04 + 4., Shade::Deep), 0.3 * level),
        1.,
    );
    fx::glow_circle_mesh(
        mesh,
        top - vec2(0., 50.),
        30.,
        200.,
        alpha(sp.at(t * 0.04 + 2., Shade::Mid), 0.2 * level),
        1.,
    );
    let origin = top - vec2(0., 90.);
    let reach = r.height() * 0.9;
    for b in 0..9 {
        let a = TAU / 4. + (b as f32 - 4.) * 0.17 + 0.05 * (t * 0.2 + b as f32 * 1.3).sin();
        let half = 0.02 + 0.025 * hash(b, 41);
        let glow = 0.09 * level * (0.55 + 0.45 * (t * 0.45 + b as f32 * 1.7).sin());
        let len = reach * (0.55 + 0.45 * hash(b, 42));
        let col = fx::mix(sp.of(b, Shade::Light), Color32::WHITE, 0.3);
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(origin, alpha(col, glow));
        for d in [-half, half] {
            mesh.colored_vertex(
                origin + vec2((a + d).cos(), (a + d).sin()) * len,
                Color32::TRANSPARENT,
            );
        }
        mesh.add_triangle(i, i + 1, i + 2);
    }
}

/// Darkens the screen's edges and corners so the centre glows.
pub(super) fn vignette(mesh: &mut Mesh, r: Rect) {
    let dark = |a: f32| alpha(hex(0x03020a), a);
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(r.center(), Color32::TRANSPARENT);
    let ring = [
        (r.left_top(), 0.7),
        (r.center_top(), 0.35),
        (r.right_top(), 0.7),
        (r.right_center(), 0.3),
        (r.right_bottom(), 0.5),
        (r.center_bottom(), 0.2),
        (r.left_bottom(), 0.5),
        (r.left_center(), 0.3),
    ];
    for (pos, a) in ring {
        mesh.colored_vertex(pos, dark(a));
    }
    for i in 0..8 {
        mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % 8);
    }
}
