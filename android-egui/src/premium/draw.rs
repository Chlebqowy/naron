//! Mesh primitives shared by the Premium hero, celebration and comet.
use crate::{fx, style::alpha};
use egui::{Color32, Mesh, Pos2, vec2};
use std::f32::consts::TAU;

const CLEAR: Color32 = Color32::TRANSPARENT;

/// A stable pseudo-random number in 0..1 for index `i` and stream `k`.
pub(super) fn hash(i: usize, k: u32) -> f32 {
    ((i as f32 * 12.9898 + k as f32 * 78.233).sin() * 43_758.547)
        .fract()
        .abs()
}

/// Smoothstep of `x` clamped to 0..1.
pub(super) fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn tri(mesh: &mut Mesh, v: [(Pos2, Color32); 3]) {
    let i = mesh.vertices.len() as u32;
    for (pos, col) in v {
        mesh.colored_vertex(pos, col);
    }
    mesh.add_triangle(i, i + 1, i + 2);
}

/// A four-point lens flare: tapered spikes `len` long sideways and shorter upright.
pub(super) fn flare(mesh: &mut Mesh, c: Pos2, len: f32, col: Color32) {
    if len < 0.5 {
        return;
    }
    for (k, l) in [1., 0.6, 1., 0.6].into_iter().enumerate() {
        let a = k as f32 * TAU / 4.;
        let dir = vec2(a.cos(), a.sin());
        let side = vec2(-dir.y, dir.x) * (len * 0.05).clamp(0.7, 1.8);
        tri(
            mesh,
            [(c + side, col), (c - side, col), (c + dir * len * l, CLEAR)],
        );
    }
    fx::glow_circle_mesh(
        mesh,
        c,
        (len * 0.07).min(3.),
        (len * 0.3).min(24.),
        alpha(col, 0.45),
        1.,
    );
}

/// Joins the three-vertex column starting at `j` to the one before it.
fn join(mesh: &mut Mesh, j: u32) {
    for k in 0..2 {
        mesh.add_triangle(j - 3 + k, j - 2 + k, j + k + 1);
        mesh.add_triangle(j - 3 + k, j + k + 1, j + k);
    }
}

/// A soft ring: `col` at radius `r`, fading to clear `w` inside and outside.
pub(super) fn halo(mesh: &mut Mesh, c: Pos2, r: f32, w: f32, col: Color32) {
    let base = mesh.vertices.len() as u32;
    let n = 120;
    for i in 0..=n {
        let a = i as f32 * TAU / n as f32;
        let d = vec2(a.cos(), a.sin());
        for (rr, cc) in [((r - w).max(0.), CLEAR), (r, col), (r + w, CLEAR)] {
            mesh.colored_vertex(c + d * rr, cc);
        }
        if i > 0 {
            join(mesh, base + i * 3);
        }
    }
}

/// One layer of corona rays.
pub(super) struct Crown {
    /// Number of tapered spokes.
    pub n: usize,
    /// Longest spoke; each breathes between a third of this and all of it.
    pub len: f32,
    /// Radians per second the layer turns.
    pub spin: f32,
    pub col: Color32,
}

/// Paints `crown` around the circle at `c` of radius `r` at time `t`.
pub(super) fn rays(mesh: &mut Mesh, c: Pos2, r: f32, t: f32, crown: Crown) {
    let Crown { n, len, spin, col } = crown;
    let dw = TAU / n as f32 * 0.32;
    for k in 0..n {
        let (h, g) = (hash(k, 1), hash(k, 2));
        let a = k as f32 * TAU / n as f32 + t * spin + (h - 0.5) * 0.12;
        let l = len * (0.32 + 0.68 * (0.5 + 0.5 * (t * (0.5 + g) + h * TAU).sin()));
        let dir = |a: f32| vec2(a.cos(), a.sin());
        tri(
            mesh,
            [
                (c + dir(a - dw) * r, col),
                (c + dir(a + dw) * r, col),
                (c + dir(a) * (r + l), CLEAR),
            ],
        );
    }
}

/// A ribbon along `points` (head first) whose width and colour come from `style(u)`,
/// u going 0 at the head to 1 at the tail.
pub(super) fn ribbon(mesh: &mut Mesh, points: &[Pos2], style: impl Fn(f32) -> (f32, Color32)) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for (i, &p) in points.iter().enumerate() {
        let next = points[(i + 1).min(n - 1)];
        let prev = points[i.saturating_sub(1)];
        let d = (next - prev).normalized();
        let side = vec2(-d.y, d.x);
        let (w, col) = style(i as f32 / (n - 1) as f32);
        mesh.colored_vertex(p + side * w, CLEAR);
        mesh.colored_vertex(p, col);
        mesh.colored_vertex(p - side * w, CLEAR);
        if i > 0 {
            join(mesh, base + i as u32 * 3);
        }
    }
}
