//! Every design token of `web/src/theme.css`, resolved for the current theme each frame.
//!
//! The web UI animates ten tokens (`naron_core::fx::TOKENS`: `--agent-1..3`, `--agent-ink`,
//! `--fill-1..3`, `--bg-1..3`) and derives everything else from them with `color-mix()` and
//! gradients. [`Theme::resolve`] does the same from the backdrop's animated tokens
//! (`Backdrop::token`), so every derived colour follows the colour springs. `color-mix(in srgb,
//! ..)` is evaluated exactly ([`mix`]: premultiplied sRGB interpolation, CSS Color 5).
//!
//! Usage (one line per frame, already done in `lib.rs`):
//! `let pal = Theme::resolve(settings.theme, &settings.custom_palette, |i| backdrop.token(i));`
//! then read `pal.text`, `pal.glass_grad`, `pal.tone(Tone::Exec)` ... Each field names its CSS
//! variable. Gradients are data ([`Gradient`]: CSS angle + stops) painted with
//! [`gradient_rect`] / [`gradient_circle`] / [`fill_gradient`] / [`gradient_stroke`] at any
//! angle, exactly (meshes split at every stop, feathered edges).
//!
//! Elements that show a fixed agent (`.tile-*`, `.agent-*`, `.tag-*` re-declare the ramp):
//! `pal.with_agent(Agent::Claude, settings.theme, &custom)`.
//!
//! Not ported: the config-gated `chezmoi` theme (needs `--c-*` from
//! `~/.config/naron/theme.css`; native would read that file or a TOML twin at start and
//! feed the same role map into [`base_tokens`] + a `Chezmoi` arm in [`Theme::resolve`]).

use crate::backdrop::Agent;
use crate::look::{AccentPreset, CornerStyle, LookPrefs, SurfaceStyle};
use crate::settings::{CustomPalette, ThemeMode};
use egui::epaint::{Mesh, PathStroke, RectShape, Tessellator};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Vec2, pos2, vec2};

// ---------------------------------------------------------------------------------------------
// Scalar tokens (theme-independent)

/// `--space-1..7`: the only spacing values.
pub const SPACE: [f32; 7] = [4.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0];
/// `--radius-pill` (`1rem`: wrapped text keeps round-ish ends).
pub const RADIUS_PILL: f32 = 16.0;
/// `--control-h`.
pub const CONTROL_H: f32 = 44.0;
/// `--control-h-compact`.
pub const CONTROL_H_COMPACT: f32 = 36.0;
/// `--text-xs`.
pub const TEXT_XS: f32 = 12.0;
/// `--text-sm` (body size).
pub const TEXT_SM: f32 = 14.0;
/// `--text-md`.
pub const TEXT_MD: f32 = 16.0;
/// `--text-lg`.
pub const TEXT_LG: f32 = 20.0;
/// `--text-xl`.
pub const TEXT_XL: f32 = 26.0;
/// `body { line-height: 1.5 }`.
pub const LINE_HEIGHT: f32 = 1.5;
/// `--ease` duration (180 ms).
pub const EASE_SECS: f32 = 0.18;

/// `--ease` timing function, `cubic-bezier(0.2, 0.7, 0.2, 1)`: progress for time fraction `t`.
pub fn ease(t: f32) -> f32 {
    cubic_bezier(0.2, 0.7, 0.2, 1.0, t)
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` evaluated at time fraction `t` (Newton + bisection).
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let bez = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s * s * s;
    let (mut lo, mut hi, mut s) = (0.0f32, 1.0f32, t);
    for _ in 0..24 {
        let x = bez(x1, x2, s) - t;
        if x.abs() < 1e-5 {
            break;
        }
        if x > 0.0 { hi = s } else { lo = s }
        s = (lo + hi) / 2.0;
    }
    bez(y1, y2, s)
}

// ---------------------------------------------------------------------------------------------
// Colour maths

/// `#rrggbb` as a compile-time colour.
pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// CSS `rgba(r, g, b, a)`.
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, (a * 255.0 + 0.5) as u8)
}

const T: Color32 = Color32::TRANSPARENT;
const WHITE: Color32 = Color32::WHITE;
const BLACK: Color32 = Color32::BLACK;

fn unpremul(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0]
}

/// `color-mix(in srgb, a p, b)` with `p` in 0..=1 (the second colour gets `1 - p`). Exact per CSS
/// Color 5: premultiplied interpolation in sRGB, so mixing with `transparent` only lowers alpha.
pub fn mix(a: Color32, p: f32, b: Color32) -> Color32 {
    let (a, b, p) = (unpremul(a), unpremul(b), p.clamp(0.0, 1.0));
    let alpha = a[3] * p + b[3] * (1.0 - p);
    if alpha <= 0.0 {
        return T;
    }
    let ch = |i: usize| ((a[i] * a[3] * p + b[i] * b[3] * (1.0 - p)) / alpha * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(ch(0), ch(1), ch(2), (alpha * 255.0).round() as u8)
}

/// `color-mix(in srgb, c p, transparent)`: `c` at `p` opacity.
pub fn fade(c: Color32, p: f32) -> Color32 {
    mix(c, p, T)
}

/// Premultiplied linear interpolation (how CSS gradients interpolate).
pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

fn parse(s: &str, fallback: Color32) -> Color32 {
    Color32::from_hex(s.trim()).unwrap_or(fallback)
}

// ---------------------------------------------------------------------------------------------
// Gradients

/// One colour stop; `pos` 0..=1 along the gradient line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub pos: f32,
    pub color: Color32,
}

/// A CSS `linear-gradient(<angle>, stops..)` as data (up to four stops, enough for every
/// gradient in `theme.css`). Angle in CSS degrees: 0 = to top, 90 = to right, clockwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gradient {
    pub angle: f32,
    len: u8,
    stops: [Stop; 4],
}

impl Gradient {
    /// Stops with explicit positions (0..=1, ascending), like `linear-gradient(120deg, a, b 55%, c)`.
    pub fn new(angle: f32, stops: &[(f32, Color32)]) -> Self {
        assert!((1..=4).contains(&stops.len()), "1..=4 stops");
        let mut out = [Stop { pos: 0.0, color: T }; 4];
        for (o, (p, c)) in out.iter_mut().zip(stops) {
            *o = Stop { pos: *p, color: *c };
        }
        Self { angle, len: stops.len() as u8, stops: out }
    }
    /// Evenly spaced stops (CSS default positions).
    pub fn even(angle: f32, colors: &[Color32]) -> Self {
        let n = colors.len().max(2) - 1;
        let stops: Vec<(f32, Color32)> = colors.iter().enumerate().map(|(i, c)| (i as f32 / n as f32, *c)).collect();
        Self::new(angle, &stops)
    }
    /// A one-colour "gradient" (`linear-gradient(c, c)`, e.g. Slate's `--glass-grad`).
    pub fn solid(c: Color32) -> Self {
        Self::new(180.0, &[(0.0, c), (1.0, c)])
    }
    pub fn stops(&self) -> &[Stop] {
        &self.stops[..self.len as usize]
    }
    pub fn first(&self) -> Color32 {
        self.stops[0].color
    }
    pub fn last(&self) -> Color32 {
        self.stops[self.len as usize - 1].color
    }
    /// Colour at position `t` on the gradient line.
    pub fn at(&self, t: f32) -> Color32 {
        let s = self.stops();
        if t <= s[0].pos {
            return s[0].color;
        }
        for w in s.windows(2) {
            if t <= w[1].pos {
                let span = (w[1].pos - w[0].pos).max(1e-6);
                return lerp(w[0].color, w[1].color, (t - w[0].pos) / span);
            }
        }
        s[s.len() - 1].color
    }
    /// Plain average (a flat stand-in, e.g. for a 1 px line).
    pub fn average(&self) -> Color32 {
        self.at(0.5)
    }
    /// Unit direction of the gradient line in screen space (y down).
    pub fn direction(&self) -> Vec2 {
        let a = self.angle.to_radians();
        vec2(a.sin(), -a.cos())
    }
    /// Position `t` of point `p` for a gradient box `rect` (CSS gradient-line length rule).
    pub fn t_at(&self, rect: Rect, p: Pos2) -> f32 {
        let d = self.direction();
        let len = (rect.width() * d.x).abs() + (rect.height() * d.y).abs();
        (p - rect.center()).dot(d) / len.max(1e-6) + 0.5
    }
    /// Colour at point `p` for a gradient box `rect`.
    pub fn color_at(&self, rect: Rect, p: Pos2) -> Color32 {
        self.at(self.t_at(rect, p))
    }
    /// The same gradient with every stop's alpha scaled by `f` (for fades / disabled states).
    pub fn gamma_multiply(mut self, f: f32) -> Self {
        for s in &mut self.stops {
            s.color = s.color.gamma_multiply(f);
        }
        self
    }
}

/// CSS `box-shadow: 0 <y> <blur> <spread> <color>` (`--shadow-card` etc.).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color32,
}

impl BoxShadow {
    pub fn to_egui(self) -> egui::Shadow {
        let c = |v: f32| v.round().clamp(-128.0, 127.0) as i8;
        egui::Shadow { offset: [c(self.x), c(self.y)], blur: self.blur.round().clamp(0.0, 255.0) as u8, spread: self.spread.round().clamp(0.0, 255.0) as u8, color: self.color }
    }
    /// Paints the shadow of a rounded rect (paint it before the rect).
    pub fn paint(self, painter: &Painter, rect: Rect, radius: impl Into<CornerRadius>) {
        painter.add(self.to_egui().as_shape(rect, radius));
    }
}

// ---------------------------------------------------------------------------------------------
// Gradient painting

fn tessellator(painter: &Painter) -> Tessellator {
    let opts = painter.ctx().tessellation_options(|o| *o);
    Tessellator::new(painter.pixels_per_point(), opts, [1, 1], Vec::new())
}

/// Splits every triangle of `mesh` crossed by the line `f(p) = 0` (`f` affine), so colours that
/// are linear on each side interpolate exactly.
fn split_mesh(mesh: &mut Mesh, f: &dyn Fn(Pos2) -> f32) {
    let mut indices = Vec::with_capacity(mesh.indices.len() * 2);
    let old = std::mem::take(&mut mesh.indices);
    for tri in old.as_chunks::<3>().0 {
        let v = [tri[0], tri[1], tri[2]];
        let d = v.map(|i| f(mesh.vertices[i as usize].pos));
        let pos = d.iter().filter(|x| **x > 0.0).count();
        let neg = d.iter().filter(|x| **x < 0.0).count();
        if pos == 0 || neg == 0 {
            indices.extend_from_slice(&v);
            continue;
        }
        // the vertex alone on its side
        let lone = (0..3).find(|&k| if pos == 1 { d[k] > 0.0 } else { d[k] < 0.0 }).unwrap_or(0);
        let (a, b, c) = (v[lone], v[(lone + 1) % 3], v[(lone + 2) % 3]);
        let (da, db, dc) = (d[lone], d[(lone + 1) % 3], d[(lone + 2) % 3]);
        let cut = |mesh: &mut Mesh, i: u32, j: u32, di: f32, dj: f32| -> u32 {
            let s = di / (di - dj);
            let (p, q) = (mesh.vertices[i as usize], mesh.vertices[j as usize]);
            mesh.vertices.push(egui::epaint::Vertex { pos: p.pos + (q.pos - p.pos) * s, uv: p.uv + (q.uv - p.uv) * s, color: lerp(p.color, q.color, s) });
            mesh.vertices.len() as u32 - 1
        };
        let ab = if db == 0.0 { b } else { cut(mesh, a, b, da, db) };
        let ac = if dc == 0.0 { c } else { cut(mesh, a, c, da, dc) };
        indices.extend_from_slice(&[a, ab, ac, ab, b, c, ab, c, ac]);
    }
    mesh.indices = indices;
}

/// Fills `shape` (which must be filled with [`Color32::WHITE`] and have no stroke) with
/// gradient `g` laid over the box `gradient_box` (CSS: the element's border box). Uses egui's
/// tessellator (so edges are anti-aliased like every other shape), splits the mesh at every
/// stop and recolours each vertex: exact for any angle and stop count.
pub fn fill_gradient(painter: &Painter, shape: Shape, gradient_box: Rect, g: &Gradient) {
    painter.add(gradient_shape(painter, shape, gradient_box, g));
}

/// [`fill_gradient`] as a `Shape` (a mesh), for `painter.set(slot, ..)` / `Shape::Vec` layering.
/// `painter` only supplies pixels-per-point and tessellation options.
pub fn gradient_shape(painter: &Painter, shape: Shape, gradient_box: Rect, g: &Gradient) -> Shape {
    if crate::fx::flat(painter.ctx()) {
        let solid = g.average();
        return match shape {
            Shape::Rect(mut r) => {
                r.fill = solid;
                Shape::Rect(r)
            }
            Shape::Circle(mut c) => {
                c.fill = solid;
                Shape::Circle(c)
            }
            other => {
                let mut mesh = Mesh::default();
                tessellator(painter).tessellate_shape(other, &mut mesh);
                for v in &mut mesh.vertices {
                    let coverage = v.color.a() as f32 / 255.0;
                    v.color = solid.gamma_multiply(coverage);
                }
                Shape::mesh(mesh)
            }
        };
    }
    let mut mesh = Mesh::default();
    tessellator(painter).tessellate_shape(shape, &mut mesh);
    let d = g.direction();
    let len = ((gradient_box.width() * d.x).abs() + (gradient_box.height() * d.y).abs()).max(1e-6);
    let c = gradient_box.center();
    for s in g.stops() {
        if s.pos > 0.0 && s.pos < 1.0 {
            let k = s.pos;
            split_mesh(&mut mesh, &|p: Pos2| (p - c).dot(d) / len + 0.5 - k);
        }
    }
    for v in &mut mesh.vertices {
        let coverage = v.color.a() as f32 / 255.0;
        v.color = g.color_at(gradient_box, v.pos).gamma_multiply(coverage);
    }
    Shape::mesh(mesh)
}

/// A rounded rectangle filled with `g` (`background: var(--fill-grad)` + `border-radius`).
pub fn gradient_rect(painter: &Painter, rect: Rect, radius: impl Into<CornerRadius>, g: &Gradient) {
    painter.add(gradient_rect_shape(painter, rect, radius, g));
}

/// [`gradient_rect`] as a `Shape`.
pub fn gradient_rect_shape(painter: &Painter, rect: Rect, radius: impl Into<CornerRadius>, g: &Gradient) -> Shape {
    gradient_shape(painter, Shape::Rect(RectShape::filled(rect, radius, WHITE)), rect, g)
}

/// A circle filled with `g` (gradient box = the circle's bounding square).
pub fn gradient_circle(painter: &Painter, center: Pos2, radius: f32, g: &Gradient) {
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    fill_gradient(painter, Shape::circle_filled(center, radius, WHITE), rect, g);
}

/// A stroke coloured by `g` over `gradient_box` (gradient borders, rings): use with
/// `Shape::Path`/`PathShape::line` etc. Colours are sampled per tessellated vertex, so give
/// curved paths enough points.
pub fn gradient_stroke(width: f32, gradient_box: Rect, g: Gradient) -> PathStroke {
    PathStroke::new_uv(width, move |_bbox, p| g.color_at(gradient_box, p))
}

/// Points of a rounded rect outline (clockwise from the top-right corner), for gradient
/// borders: `painter.add(PathShape::closed_line(rounded_rect_points(r, 14.0), gradient_stroke(..)))`.
pub fn rounded_rect_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let mut pts = Vec::with_capacity(4 * 13);
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90.0f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    for (c, start) in corners {
        for k in 0..=12 {
            let a = (start + k as f32 * 90.0 / 12.0).to_radians();
            pts.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
    pts
}

// ---------------------------------------------------------------------------------------------
// The token set

/// Tool / category tones (`--tone-*`, also suggestion tiles, settings headers, mode pills).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Read = 0,
    Edit = 1,
    Exec = 2,
    Search = 3,
    Web = 4,
    Other = 5,
}

/// `--ve-*`: the Visual Editor surface, gutter and syntax colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorTokens {
    /// `--ve-bg`
    pub bg: Color32,
    /// `--ve-gutter-bg`
    pub gutter_bg: Color32,
    /// `--ve-gutter-text`
    pub gutter_text: Color32,
    /// `--ve-gutter-active` (= `--agent-ink`)
    pub gutter_active: Color32,
    /// `--ve-text`
    pub text: Color32,
    /// `--ve-caret`
    pub caret: Color32,
    /// `--ve-selection`
    pub selection: Color32,
    /// `--ve-tok-comment`
    pub tok_comment: Color32,
    /// `--ve-tok-const`
    pub tok_const: Color32,
    /// `--ve-tok-string`
    pub tok_string: Color32,
    /// `--ve-tok-number`
    pub tok_number: Color32,
    /// `--ve-tok-bool`
    pub tok_bool: Color32,
    /// `--ve-tok-keyword`
    pub tok_keyword: Color32,
    /// `--ve-tok-type`
    pub tok_type: Color32,
    /// `--ve-tok-fn`
    pub tok_fn: Color32,
    /// `--ve-tok-var`
    pub tok_var: Color32,
    /// `--ve-tok-special`
    pub tok_special: Color32,
    /// `--ve-tok-preproc`
    pub tok_preproc: Color32,
    /// `--ve-tok-symbol`
    pub tok_symbol: Color32,
    /// `--ve-tok-operator`
    pub tok_operator: Color32,
    /// `--ve-tok-bracket`
    pub tok_bracket: Color32,
    /// `--ve-tok-tag`
    pub tok_tag: Color32,
    /// `--ve-tok-error` (= `--danger`)
    pub tok_error: Color32,
    /// `--ve-tok-todo` (= `--warning`)
    pub tok_todo: Color32,
    /// `--ve-bracket-bg`
    pub bracket_bg: Color32,
    /// `--ve-bracket-border`
    pub bracket_border: Color32,
    /// `--ve-match-bg`
    pub match_bg: Color32,
    /// `--ve-match-active-bg`
    pub match_active_bg: Color32,
    /// `--ve-match-active-border`
    pub match_active_border: Color32,
    /// `--ve-grad` (138deg, laid over the code)
    pub grad: Gradient,
    /// `--ve-grad-blend`: `true` = `screen` (light themes), `false` = `multiply`.
    pub grad_blend_screen: bool,
    /// `--ve-grad-opacity`
    pub grad_opacity: f32,
    /// `--ve-ambient-1`
    pub ambient_1: Color32,
    /// `--ve-ambient-2`
    pub ambient_2: Color32,
}

/// Resolved corner radii in egui points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corners {
    pub card: f32,
    pub control: f32,
    pub composer: f32,
    pub sheet: f32,
    pill_roundness: f32,
}

impl Corners {
    pub fn resolve(mode: ThemeMode, style: CornerStyle) -> Self {
        let prefs = LookPrefs { corners: style, ..Default::default() };
        Self::from_surface(SurfaceStyle::resolve(mode, &prefs))
    }

    pub fn from_surface(surface: SurfaceStyle) -> Self {
        Self {
            card: surface.card_radius,
            control: surface.ctrl_radius,
            composer: surface.composer_radius,
            sheet: surface.sheet_radius,
            pill_roundness: surface.pill_roundness,
        }
    }

    pub fn pill(self, height: f32) -> f32 {
        let cap = height * 0.5;
        let base = self.control.min(cap);
        base + (cap - base) * self.pill_roundness
    }
}

/// Every `theme.css` token, resolved for one theme and one frame of the animated palette.
/// `style::Palette` is this type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// `data-theme`.
    pub mode: ThemeMode,
    pub corners: Corners,
    pub surface_style: SurfaceStyle,
    /// Starlight / Aurora Light (egui light visuals, no starfield).
    pub light: bool,

    // --- animated (fx::TOKENS) ---
    /// `--agent-1`, `--agent-2`, `--agent-3`
    pub agent: [Color32; 3],
    /// `--agent-ink` (agent-coloured text, links)
    pub ink: Color32,
    /// `--fill-1`, `--fill-2`, `--fill-3` (solid fills under white text)
    pub fill: [Color32; 3],
    /// `--bg-1`, `--bg-2`, `--bg-3` (backdrop mesh hues)
    pub bg: [Color32; 3],

    // --- derived from the agent ramp ---
    /// `--agent-grad`: 120deg, agent-1 -> agent-2
    pub agent_grad: Gradient,
    /// `--agent-ramp`: 120deg, agent-1, agent-2 55%, agent-3 (planet only)
    pub agent_ramp: Gradient,
    /// `--fill-grad`: 120deg, fill-1 -> fill-2
    pub fill_grad: Gradient,
    /// `--agent-soft-grad`: 120deg, agent-1 18% -> agent-2 18%
    pub agent_soft_grad: Gradient,
    /// `--agent-soft`: agent-2 at 16 %
    pub agent_soft: Color32,
    /// `--agent-line`: agent-2 at 45 %
    pub agent_line: Color32,
    /// `--accent` (= agent-2)
    pub accent: Color32,

    // --- backdrop + surfaces ---
    /// `--bg`
    pub bg_base: Color32,
    /// `--bg-deep`
    pub bg_deep: Color32,
    /// `--glass`
    pub glass: Color32,
    /// `--glass-strong`
    pub glass_strong: Color32,
    /// `--glass-grad` (150deg)
    pub glass_grad: Gradient,
    /// `--glass-strong-grad` (150deg)
    pub glass_strong_grad: Gradient,
    /// `--glow-1..3` (nebula glow strengths, 0..1)
    pub glow: [f32; 3],
    /// `--surface`
    pub surface: Color32,
    /// `--surface-raised`
    pub surface_raised: Color32,
    /// `--surface-hover`
    pub surface_hover: Color32,
    /// `--code-bg`
    pub code_bg: Color32,
    /// `--border`
    pub border: Color32,
    /// `--border-strong`
    pub border_strong: Color32,
    /// `--scrim`
    pub scrim: Color32,

    // --- text ---
    /// `--text`
    pub text: Color32,
    /// `--text-secondary`
    pub text_secondary: Color32,
    /// `--text-muted`
    pub text_muted: Color32,
    /// `--on-fill` (text on fills / gradients)
    pub on_fill: Color32,

    // --- semantic ---
    /// `--info`
    pub info: Color32,
    /// `--success`
    pub success: Color32,
    /// `--warning`
    pub warning: Color32,
    /// `--danger`
    pub danger: Color32,
    /// `--info-tint`
    pub info_tint: Color32,
    /// `--success-tint`
    pub success_tint: Color32,
    /// `--warning-tint`
    pub warning_tint: Color32,
    /// `--danger-tint`
    pub danger_tint: Color32,

    /// `--tone-read|edit|exec|search|web|other` (index with [`Tone`], or [`Theme::tone`])
    pub tones: [Color32; 6],
    /// `--tone-*-2`: the close-hue partner of each tone
    pub tones_2: [Color32; 6],

    /// `--user-grad` ("You" bubble, 135deg)
    pub user_grad: Gradient,
    /// `--shadow-card`
    pub shadow_card: BoxShadow,
    /// `--ve-*`
    pub editor: EditorTokens,
}

/// Like [`base_tokens`], with an optional quick [`AccentPreset`] override applied.
pub fn base_tokens_with_accent(
    mode: ThemeMode,
    agent: Agent,
    custom: &CustomPalette,
    accent: AccentPreset,
) -> [Color32; 10] {
    let mut t = base_tokens(mode, agent, custom);
    if let (Some(ramp), Some(fill), Some(ink)) = (accent.ramp(), accent.fill_ramp(), accent.ink(mode.is_light())) {
        t[0] = ramp[0];
        t[1] = ramp[1];
        t[2] = ramp[2];
        t[3] = ink;
        t[4] = fill[0];
        t[5] = fill[1];
        t[6] = fill[2];
    }
    t
}

const fn agent_ramp(agent: Agent) -> [u32; 7] {
    match agent {
        Agent::Agy => [
            0x36bdd8, 0x2887ed, 0x6b5cff, 0x7fd6ee, 0x17739f, 0x1f5fcc, 0x5240d6,
        ],
        Agent::Claude => [
            0xf0a35e, 0xed7665, 0xd179ca, 0xf6a98f, 0xad5326, 0xb63d4e, 0x943d96,
        ],
        Agent::Codex => [
            0xc084fc, 0xd946ef, 0xf43f5e, 0xe879f9, 0x7e22ce, 0xa21caf, 0xbe123c,
        ],
        Agent::Kimi => [
            0xfde047, 0xeab308, 0xf97316, 0xfef3c7, 0xa16207, 0xca8a04, 0xc2410c,
        ],
        Agent::Local => [
            0x5eead4, 0x10b981, 0x0ea5e9, 0x6ee7b7, 0x0f766e, 0x0d8a61, 0x0369a1,
        ],
    }
}

/// An agent's own two main colours (its ring/planet hues), the same in every theme.
pub fn agent_hues(agent: Agent) -> [Color32; 2] {
    let r = agent_ramp(agent);
    [hex(r[0]), hex(r[1])]
}

/// The ten animated tokens' CSS values for `agent` in `mode`, exactly as `theme.css` declares
/// them (incl. Custom's `color-mix` ramp and backdrop hues). The backdrop's springs should
/// target these. Order = `fx::TOKENS`.
pub fn base_tokens(mode: ThemeMode, agent: Agent, custom: &CustomPalette) -> [Color32; 10] {
    let ramp = agent_ramp(agent);

    let mut t = [T; 10];
    for (o, v) in t.iter_mut().zip(ramp) {
        *o = hex(v);
    }
    let bg: [u32; 3] = match (mode, agent) {
        (ThemeMode::Dark, Agent::Agy) => [0x0c1a3e, 0x07303f, 0x221358],
        (ThemeMode::Dark, Agent::Claude) => [0x2c0f33, 0x3d1024, 0x1d1346],
        (ThemeMode::Dark, Agent::Local) => [0x062c2a, 0x08263f, 0x10204a],
        (ThemeMode::Dark, Agent::Codex) => [0x261044, 0x3e0f35, 0x1b1036],
        (ThemeMode::Dark, Agent::Kimi) => [0x292005, 0x352507, 0x3b1f0a],
        (ThemeMode::BlackHole, _) => [0; 3],
        (ThemeMode::Light, Agent::Agy) => [0xddf1fb, 0xe6e7ff, 0xf1e3fb],
        (ThemeMode::Light, Agent::Claude) => [0xffeedd, 0xffe3ea, 0xf1e4fb],
        (ThemeMode::Light, Agent::Local) => [0xdcf6ec, 0xdef0fb, 0xe8e9ff],
        (ThemeMode::Light, Agent::Codex) => [0xf1e3ff, 0xffe3f2, 0xffe6e8],
        (ThemeMode::Light, Agent::Kimi) => [0xfdf3c7, 0xffedd5, 0xffe7d6],
        (ThemeMode::LightColor, Agent::Agy) => [0xb9e6ff, 0xc9d4ff, 0xe3c9ff],
        (ThemeMode::LightColor, Agent::Claude) => [0xffd8b8, 0xffc7dc, 0xe5c9ff],
        (ThemeMode::LightColor, Agent::Local) => [0xb8f2dc, 0xbde6ff, 0xcfd6ff],
        (ThemeMode::LightColor, Agent::Codex) => [0xe4c4ff, 0xffc4e4, 0xffd0d6],
        (ThemeMode::LightColor, Agent::Kimi) => [0xffe991, 0xffd391, 0xffca9a],
        (ThemeMode::Slate, Agent::Agy) => [0x1c2026, 0x20242c, 0x242832],
        (ThemeMode::Slate, Agent::Claude) => [0x261f22, 0x292125, 0x27222b],
        (ThemeMode::Slate, Agent::Local) => [0x1c2423, 0x1f2726, 0x20262b],
        (ThemeMode::Slate, Agent::Codex) => [0x231e28, 0x28202b, 0x26202a],
        (ThemeMode::Slate, Agent::Kimi) => [0x29251c, 0x2c261b, 0x2f231a],
        (ThemeMode::Laptop, _) => [0xf3e6ca, 0xf3eada, 0xeadbc0],
        (ThemeMode::Custom, _) => [0; 3], // below
    };
    for (o, v) in t[7..].iter_mut().zip(bg) {
        *o = hex(v);
    }
    match mode {
        ThemeMode::Laptop => {
            for (to, color) in t.iter_mut().zip([0xef8528, 0xb25435, 0x8a4526, 0x8a4526, 0xb25435, 0x8a4526, 0x763720]) {
                *to = hex(color);
            }
        }
        ThemeMode::Light => {
            t[3] = hex(match agent {
                Agent::Agy => 0x14639e,
                Agent::Claude => 0xa8402c,
                Agent::Local => 0x0c6e52,
                Agent::Codex => 0x86198f,
                Agent::Kimi => 0x854d0e,
            })
        }
        ThemeMode::LightColor => {
            t[3] = hex(match agent {
                Agent::Agy => 0x0c5d99,
                Agent::Claude => 0x9e3522,
                Agent::Local => 0x08684d,
                Agent::Codex => 0x7d158a,
                Agent::Kimi => 0x713f12,
            })
        }
        ThemeMode::Custom => {
            let c = Custom::from(custom);
            t[7] = c.bg;
            t[8] = mix(c.bg, 0.84, c.accent);
            t[9] = mix(c.bg, 0.76, c.surface);
            if agent == Agent::Agy {
                let a = c.accent;
                t[0] = mix(a, 0.78, WHITE);
                t[1] = a;
                t[2] = mix(a, 0.64, hex(0x6366f1));
                t[3] = mix(a, 0.68, WHITE);
                t[4] = mix(a, 0.72, hex(0x1e1b2e));
                t[5] = mix(a, 0.60, hex(0x312e81));
                t[6] = mix(a, 0.52, hex(0x4c1d95));
            }
            // the agent's own scheme wins, colour by colour
            for (o, own) in t.iter_mut().zip(custom.scheme(agent)) {
                *o = parse(own, *o);
            }
        }
        _ => {}
    }
    t
}

/// `--custom-bg|surface|accent|text` with theme.css's fallbacks.
#[derive(Clone, Copy)]
struct Custom {
    bg: Color32,
    surface: Color32,
    accent: Color32,
    text: Color32,
}

impl From<&CustomPalette> for Custom {
    fn from(p: &CustomPalette) -> Self {
        Self {
            bg: parse(&p.bg, hex(0x32303c)),
            surface: parse(&p.surface, hex(0x423f50)),
            accent: parse(&p.accent, hex(0xa855f7)),
            text: parse(&p.text, hex(0xf3effa)),
        }
    }
}

const DARK_TONES: [Color32; 6] = [hex(0x4fc8e8), hex(0xf0b54a), hex(0x5ad08a), hex(0xb08cff), hex(0x6aa5ff), hex(0x9aa6d8)];
const DARK_TONES_2: [Color32; 6] = [hex(0x5a9dff), hex(0xf08a5a), hex(0x3cc7b8), hex(0xe27ad8), hex(0x8f7dff), hex(0xb59ad8)];

impl Theme {
    /// Resolves every token for `mode` from the ten animated tokens `t(i)` (`fx::TOKENS` order,
    /// e.g. `|i| backdrop.token(i)`).
    pub fn resolve(mode: ThemeMode, custom: &CustomPalette, t: impl Fn(usize) -> Color32) -> Self {
        let tokens: [Color32; 10] = std::array::from_fn(t);
        Self::from_token_array(mode, custom, tokens)
    }

    /// The Naron (dark) theme from the ten tokens (kept for older call sites).
    pub fn from_tokens(t: impl Fn(usize) -> Color32) -> Self {
        Self::resolve(ThemeMode::Dark, &CustomPalette::default(), t)
    }

    /// Static (not animated) tokens for `agent` in `mode`: what the web shows with no springs.
    pub fn of(mode: ThemeMode, agent: Agent, custom: &CustomPalette) -> Self {
        Self::from_token_array(mode, custom, base_tokens(mode, agent, custom))
    }

    /// Applies visual customisation overrides (`LookPrefs`) onto this resolved theme.
    pub fn apply_look(&mut self, look: &LookPrefs) {
        self.surface_style = SurfaceStyle::resolve(self.mode, look);
        self.corners = Corners::from_surface(self.surface_style);
        if let Some(tint) = self.surface_style.shadow_tint {
            self.shadow_card = BoxShadow {
                x: self.surface_style.shadow_offset[0],
                y: self.surface_style.shadow_offset[1],
                blur: if self.surface_style.paper_trim { 6.0 } else { 24.0 },
                spread: 0.0,
                color: tint,
            };
        }
        if self.surface_style.paper_trim && self.mode != ThemeMode::Laptop {
            self.border_strong = self.agent[1];
        }
    }

    /// This theme with a fixed agent's ramp (`.tile-*`, `.agent-*`, `.tag-*`: they re-declare
    /// `--agent-1..3`, `--agent-ink`, `--fill-1..3` and the derived gradients; `--bg-*` and all
    /// surfaces stay the page's).
    pub fn with_agent(&self, agent: Agent, custom: &CustomPalette) -> Self {
        let mut t = base_tokens(self.mode, agent, custom);
        t[7..].copy_from_slice(&self.bg);
        let fixed = Self::from_token_array(self.mode, custom, t);
        Self { bg: self.bg, corners: self.corners, surface_style: self.surface_style, ..fixed }
    }

    fn from_token_array(mode: ThemeMode, custom: &CustomPalette, tokens: [Color32; 10]) -> Self {
        let [a1, a2, a3, ink, f1, f2, f3, b1, b2, b3] = tokens;
        let light = mode.is_light();
        let surface_style = SurfaceStyle::for_theme(mode);
        let mut th = Theme {
            mode,
            corners: Corners::from_surface(surface_style),
            surface_style,
            light,
            agent: [a1, a2, a3],
            ink,
            fill: [f1, f2, f3],
            bg: [b1, b2, b3],
            agent_grad: Gradient::even(120.0, &[a1, a2]),
            agent_ramp: Gradient::new(120.0, &[(0.0, a1), (0.55, a2), (1.0, a3)]),
            fill_grad: Gradient::even(120.0, &[f1, f2]),
            agent_soft_grad: Gradient::even(120.0, &[fade(a1, 0.18), fade(a2, 0.18)]),
            agent_soft: fade(a2, 0.16),
            agent_line: fade(a2, 0.45),
            accent: a2,
            // :root (Naron dark)
            bg_base: hex(0x0b0d1c),
            bg_deep: hex(0x070814),
            glass: fade(b1, 0.70),
            glass_strong: mix(b1, 0.90, rgba(8, 8, 20, 0.9)),
            glass_grad: Gradient::even(150.0, &[fade(b1, 0.78), fade(b3, 0.78)]),
            glass_strong_grad: Gradient::even(150.0, &[mix(b1, 0.94, BLACK), mix(b3, 0.94, BLACK)]),
            glow: [0.44, 0.34, 0.24],
            surface: rgba(150, 165, 255, 0.055),
            surface_raised: rgba(150, 165, 255, 0.1),
            surface_hover: rgba(150, 165, 255, 0.16),
            code_bg: rgba(5, 6, 16, 0.6),
            border: rgba(150, 165, 255, 0.14),
            border_strong: rgba(150, 165, 255, 0.28),
            scrim: rgba(3, 4, 12, 0.62),
            text: hex(0xe6ebff),
            text_secondary: hex(0xbcc4e4),
            text_muted: hex(0x9099c0),
            on_fill: WHITE,
            info: hex(0x36bdd8),
            success: hex(0x5ad08a),
            warning: hex(0xf0b54a),
            danger: hex(0xef7b6b),
            info_tint: rgba(54, 189, 216, 0.14),
            success_tint: rgba(90, 208, 138, 0.14),
            warning_tint: rgba(240, 181, 74, 0.14),
            danger_tint: rgba(239, 123, 107, 0.15),
            tones: DARK_TONES,
            tones_2: DARK_TONES_2,
            user_grad: Gradient::new(135.0, &[(0.0, hex(0x3b36d9)), (0.55, hex(0x5a3fd0)), (1.0, hex(0x7d3fbf))]),
            shadow_card: BoxShadow { x: 0.0, y: 8.0, blur: 24.0, spread: 0.0, color: rgba(0, 0, 0, 0.28) },
            editor: EditorTokens {
                bg: hex(0x090b14),
                gutter_bg: rgba(255, 255, 255, 0.025),
                gutter_text: rgba(180, 195, 224, 0.48),
                gutter_active: ink,
                text: hex(0xedf3ff),
                caret: a1,
                selection: fade(a2, 0.30),
                tok_comment: hex(0x8c9ec0),
                tok_const: hex(0xf8c684),
                tok_string: hex(0xb4f0b0),
                tok_number: hex(0xffc88e),
                tok_bool: hex(0xff9eb5),
                tok_keyword: hex(0xdfb8ff),
                tok_type: hex(0x8ce4ff),
                tok_fn: hex(0xa4c6ff),
                tok_var: hex(0xe6eeff),
                tok_special: hex(0xff9ed2),
                tok_preproc: hex(0xf59ae8),
                tok_symbol: hex(0xb9c7e4),
                tok_operator: hex(0x7ce2f5),
                tok_bracket: hex(0xe9d08c),
                tok_tag: hex(0xff9c8e),
                tok_error: hex(0xef7b6b),
                tok_todo: hex(0xf0b54a),
                bracket_bg: fade(a1, 0.24),
                bracket_border: fade(a1, 0.68),
                match_bg: rgba(240, 181, 74, 0.24),
                match_active_bg: rgba(240, 181, 74, 0.46),
                match_active_border: hex(0xf0b54a),
                grad: Gradient::new(138.0, &[(0.0, hex(0xeafcff)), (0.46, hex(0xf1eeff)), (0.76, hex(0xffeef6)), (1.0, hex(0xfff4e8))]),
                grad_blend_screen: false,
                grad_opacity: 0.7,
                ambient_1: fade(a1, 0.06),
                ambient_2: fade(a3, 0.06),
            },
        };
        match mode {
            ThemeMode::Dark => {}
            ThemeMode::Light => th.apply_light(b1, b3, a2),
            ThemeMode::LightColor => th.apply_light_color(b1, b2, b3, a2),
            ThemeMode::BlackHole => {
                th.bg_base = BLACK;
                th.bg_deep = BLACK;
                th.glass = rgba(0, 0, 0, 0.94);
                th.glass_strong = hex(0x050508);
                th.glass_grad = Gradient::solid(rgba(0, 0, 0, 0.94));
                th.glass_strong_grad = Gradient::solid(hex(0x050508));
                th.surface = rgba(255, 255, 255, 0.045);
                th.surface_raised = hex(0x0e0e14);
                th.surface_hover = hex(0x171721);
                th.code_bg = BLACK;
                th.border = rgba(255, 255, 255, 0.14);
                th.border_strong = rgba(255, 255, 255, 0.28);
                th.scrim = rgba(0, 0, 0, 0.78);
                th.glow = [0.0; 3];
                th.text = hex(0xf1f4fc);
                th.text_secondary = hex(0xc2c8dc);
                th.text_muted = hex(0x8d94ad);
                th.shadow_card.color = rgba(0, 0, 0, 0.72);
                th.editor.bg = BLACK;
                th.editor.gutter_bg = hex(0x050508);
                th.editor.ambient_1 = T;
                th.editor.ambient_2 = T;
            }
            ThemeMode::Slate => {
                th.bg_base = hex(0x1f2023);
                th.bg_deep = hex(0x18191c);
                th.glass = rgba(38, 40, 45, 0.88);
                th.glass_strong = hex(0x26282d);
                th.glass_grad = Gradient::solid(rgba(38, 40, 45, 0.88));
                th.glass_strong_grad = Gradient::solid(hex(0x26282d));
                th.surface = rgba(153, 158, 171, 0.08);
                th.surface_raised = rgba(153, 158, 171, 0.14);
                th.surface_hover = rgba(153, 158, 171, 0.21);
                th.code_bg = hex(0x17181b);
                th.border = rgba(145, 153, 170, 0.2);
                th.border_strong = rgba(145, 153, 170, 0.36);
                th.glow = [0.16, 0.11, 0.08];
                th.text = hex(0xe6ebf5);
                th.text_secondary = hex(0xbcc3d4);
                th.text_muted = hex(0x969eb2);
                th.user_grad = Gradient::even(135.0, &[hex(0x3246b8), hex(0x4b3fb5)]);
                th.editor.bg = hex(0x17181b);
                th.editor.gutter_bg = hex(0x1c1d22);
            }
            ThemeMode::Laptop => {
                th.apply_light(b1, b3, a2);
                th.bg_base = hex(0xf3e6ca);
                th.bg_deep = hex(0xeadbc0);
                th.glass = b1;
                th.glass_strong = b2;
                th.glass_grad = Gradient::even(150.0, &[b1, b3]);
                th.glass_strong_grad = Gradient::even(150.0, &[b2, b1]);
                th.surface = hex(0xf3eada);
                th.surface_raised = hex(0xf8f1e3);
                th.surface_hover = hex(0xeadbbc);
                th.code_bg = hex(0xf8f1e3);
                th.border = hex(0x6f6b60);
                th.border_strong = hex(0xb25435);
                th.text = hex(0x221811);
                th.text_secondary = hex(0x4d382d);
                th.text_muted = hex(0x654e3e);
                th.glow = [0.0; 3];
                th.user_grad = Gradient::even(135.0, &[hex(0x6f6b60), hex(0x5c584e)]);
                th.editor.bg = th.code_bg;
                th.editor.gutter_bg = th.surface;
                th.editor.text = th.text;
                th.editor.gutter_text = th.text_muted;
            }
            ThemeMode::Custom => {
                let c = Custom::from(custom);
                th.bg_base = c.bg;
                th.bg_deep = mix(c.bg, 0.84, BLACK);
                th.glass = fade(c.surface, 0.86);
                th.glass_strong = c.surface;
                th.glass_grad = Gradient::even(150.0, &[fade(c.surface, 0.92), fade(c.bg, 0.92)]);
                th.glass_strong_grad = Gradient::even(150.0, &[c.surface, mix(c.surface, 0.82, c.bg)]);
                th.surface = fade(c.text, 0.08);
                th.surface_raised = fade(c.text, 0.14);
                th.surface_hover = fade(c.text, 0.21);
                th.code_bg = mix(c.bg, 0.72, BLACK);
                th.border = fade(c.text, 0.18);
                th.border_strong = fade(c.text, 0.32);
                th.glow = [0.24, 0.18, 0.12];
                th.text = c.text;
                th.text_secondary = mix(c.text, 0.82, c.bg);
                th.text_muted = mix(c.text, 0.64, c.bg);
                th.user_grad = Gradient::even(135.0, &[mix(c.accent, 0.84, hex(0x4f46e5)), mix(c.accent, 0.64, hex(0x312e81))]);
                th.editor.bg = mix(c.bg, 0.84, BLACK);
                th.editor.gutter_bg = fade(c.surface, 0.58);
                th.editor.gutter_text = fade(c.text, 0.50);
                th.editor.text = c.text;
                th.editor.caret = c.accent;
            }
        }
        th.editor.tok_error = th.danger;
        th.editor.tok_todo = th.warning;
        th
    }

    fn apply_light(&mut self, b1: Color32, b3: Color32, a2: Color32) {
        self.bg_base = hex(0xeceffb);
        self.bg_deep = hex(0xe2e6f7);
        self.glass = rgba(255, 255, 255, 0.72);
        self.glass_strong = rgba(250, 251, 255, 0.94);
        self.surface = rgba(255, 255, 255, 0.62);
        self.surface_raised = rgba(255, 255, 255, 0.88);
        self.surface_hover = rgba(225, 230, 250, 0.95);
        self.code_bg = rgba(232, 236, 250, 0.9);
        self.border = rgba(40, 50, 110, 0.13);
        self.border_strong = rgba(40, 50, 110, 0.26);
        self.scrim = rgba(30, 34, 70, 0.4);
        self.glass_grad = Gradient::even(150.0, &[mix(WHITE, 0.72, b1), mix(WHITE, 0.72, b3)]);
        self.glass_strong_grad = Gradient::even(150.0, &[mix(WHITE, 0.86, b1), mix(WHITE, 0.86, b3)]);
        self.glow = [0.30, 0.22, 0.16];
        self.text = hex(0x161a33);
        self.text_secondary = hex(0x3c4366);
        self.text_muted = hex(0x5a6185);
        self.info = hex(0x0d7590);
        self.success = hex(0x1c7a45);
        self.warning = hex(0x8f6000);
        self.danger = hex(0xbd382b);
        self.info_tint = rgba(13, 117, 144, 0.11);
        self.success_tint = rgba(28, 122, 69, 0.11);
        self.warning_tint = rgba(143, 96, 0, 0.12);
        self.danger_tint = rgba(189, 56, 43, 0.11);
        self.tones = [hex(0x0f7fa0), hex(0xa26a00), hex(0x1c8048), hex(0x6d43d6), hex(0x2160c8), hex(0x4f5a8a)];
        self.tones_2 = [hex(0x2f63c8), hex(0xb0472e), hex(0x0f7f78), hex(0xa03aa0), hex(0x5a46c8), hex(0x6a4f8a)];
        self.shadow_card.color = rgba(40, 50, 110, 0.1);
        let e = &mut self.editor;
        e.bg = hex(0xfafcff);
        e.gutter_bg = hex(0xf1f4fc);
        e.gutter_text = hex(0x656e94);
        e.text = hex(0x161a33);
        e.caret = self.ink;
        e.selection = fade(a2, 0.22);
        [e.tok_comment, e.tok_const, e.tok_string, e.tok_number, e.tok_bool, e.tok_keyword, e.tok_type, e.tok_fn, e.tok_var, e.tok_special, e.tok_preproc, e.tok_symbol, e.tok_operator, e.tok_bracket, e.tok_tag] =
            [0x555f80, 0x8a4b00, 0x116b3b, 0x9e4700, 0xb02a4a, 0x6924d6, 0x0a5c88, 0x2145b2, 0x1a2140, 0xa31c6c, 0x8c1f8a, 0x444f75, 0x0b667a, 0x7d5300, 0xb52d25].map(hex);
        e.bracket_bg = fade(a2, 0.18);
        e.bracket_border = fade(a2, 0.62);
        e.match_bg = rgba(217, 119, 6, 0.18);
        e.match_active_bg = rgba(217, 119, 6, 0.36);
        e.match_active_border = hex(0xb45309);
        e.grad = Gradient::new(138.0, &[(0.0, hex(0x0284c7)), (0.46, hex(0x4f46e5)), (0.76, hex(0xc026d3)), (1.0, hex(0xd97706))]);
        e.grad_blend_screen = true;
        e.grad_opacity = 0.16;
        e.ambient_1 = T;
        e.ambient_2 = T;
    }

    fn apply_light_color(&mut self, b1: Color32, b2: Color32, b3: Color32, a2: Color32) {
        self.bg_base = hex(0xd9e9ff);
        self.bg_deep = hex(0xcce0ff);
        self.glass = mix(b1, 0.68, rgba(255, 255, 255, 0.55));
        self.glass_strong = mix(b1, 0.46, rgba(255, 255, 255, 0.88));
        self.surface = rgba(255, 255, 255, 0.56);
        self.surface_raised = rgba(255, 255, 255, 0.82);
        self.surface_hover = rgba(255, 255, 255, 0.94);
        self.code_bg = mix(b2, 0.60, WHITE);
        self.border = rgba(34, 46, 118, 0.16);
        self.border_strong = rgba(34, 46, 118, 0.3);
        self.scrim = rgba(24, 30, 72, 0.36);
        self.glass_grad = Gradient::even(150.0, &[mix(WHITE, 0.48, b1), mix(WHITE, 0.48, b3)]);
        self.glass_strong_grad = Gradient::even(150.0, &[mix(WHITE, 0.68, b1), mix(WHITE, 0.68, b3)]);
        self.glow = [0.48, 0.38, 0.28];
        self.text = hex(0x121736);
        self.text_secondary = hex(0x2c3560);
        self.text_muted = hex(0x4b5584);
        self.info = hex(0x047696);
        self.success = hex(0x117a45);
        self.warning = hex(0x945d00);
        self.danger = hex(0xbf2f2b);
        self.info_tint = rgba(4, 118, 150, 0.14);
        self.success_tint = rgba(17, 122, 69, 0.14);
        self.warning_tint = rgba(148, 93, 0, 0.14);
        self.danger_tint = rgba(191, 47, 43, 0.14);
        self.tones = [hex(0x087da6), hex(0xa86400), hex(0x147f46), hex(0x6c38d9), hex(0x1d5cd6), hex(0x4a5588)];
        self.tones_2 = [hex(0x245fd6), hex(0xb83d2e), hex(0x087c76), hex(0xa82ea8), hex(0x523ed6), hex(0x664890)];
        self.shadow_card.color = rgba(34, 48, 120, 0.14);
        let e = &mut self.editor;
        e.bg = mix(WHITE, 0.78, b1);
        e.gutter_bg = mix(b2, 0.42, rgba(255, 255, 255, 0.65));
        e.gutter_text = hex(0x56608a);
        e.text = hex(0x121736);
        e.caret = self.ink;
        e.selection = fade(a2, 0.24);
        [e.tok_comment, e.tok_const, e.tok_string, e.tok_number, e.tok_bool, e.tok_keyword, e.tok_type, e.tok_fn, e.tok_var, e.tok_special, e.tok_preproc, e.tok_symbol, e.tok_operator, e.tok_bracket, e.tok_tag] =
            [0x505982, 0x864700, 0x0f683a, 0x964500, 0xa82444, 0x6520cf, 0x095985, 0x1e40af, 0x151c3d, 0x9e1968, 0x871c85, 0x3f4a73, 0x086377, 0x784f00, 0xb02820].map(hex);
        e.bracket_bg = fade(a2, 0.20);
        e.bracket_border = fade(a2, 0.64);
        e.match_bg = rgba(217, 119, 6, 0.2);
        e.match_active_bg = rgba(217, 119, 6, 0.38);
        e.match_active_border = hex(0xb45309);
        e.grad = Gradient::new(138.0, &[(0.0, hex(0x0284c7)), (0.48, hex(0x6366f1)), (0.78, hex(0xc026d3)), (1.0, hex(0xea580c))]);
        e.grad_blend_screen = true;
        e.grad_opacity = 0.16;
        e.ambient_1 = T;
        e.ambient_2 = T;
    }

    /// `--tone-<t>`.
    pub fn tone(&self, t: Tone) -> Color32 {
        self.tones[t as usize]
    }
    /// `--tone-<t>-2`.
    pub fn tone_2(&self, t: Tone) -> Color32 {
        self.tones_2[t as usize]
    }

    // Older names (style.rs `Palette` API), kept so existing screens compile unchanged.
    /// `--agent-soft`.
    pub fn soft(&self) -> Color32 {
        self.agent_soft
    }
    /// `--agent-line`.
    pub fn line(&self) -> Color32 {
        self.agent_line
    }
}

/// Work-area background and default text, shared with the palette sent to Termux.
pub(crate) fn work_area_colors(pal: &Theme) -> (Color32, Color32) {
    if pal.mode.is_light() {
        (lerp(pal.bg[0], Color32::WHITE, 0.45), hex(0x161a33))
    } else {
        (lerp(pal.bg[0], hex(0x070910), 0.55), hex(0xe6ebff))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_mix_matches_css() {
        // color-mix(in srgb, #0c1a3e 70%, transparent) = rgba(12, 26, 62, 0.7)
        // (Color32 stores premultiplied bytes: unmultiplying back is exact to +-1)
        let f = fade(hex(0x0c1a3e), 0.7).to_srgba_unmultiplied();
        assert_eq!(f[3], 179);
        assert!(f.iter().zip([12u8, 26, 62]).all(|(a, b)| (*a as i32 - b as i32).abs() <= 1), "{f:?}");
        // color-mix(in srgb, #a855f7 78%, white) = rgb(187, 122, 249)
        assert_eq!(mix(hex(0xa855f7), 0.78, WHITE), Color32::from_rgb(187, 122, 249));
        // premultiplied: mixing with semi-transparent keeps the opaque colour's hue
        let m = mix(hex(0x0c1a3e), 0.9, rgba(8, 8, 20, 0.9)).to_srgba_unmultiplied();
        assert!((252..=253).contains(&m[3]), "{m:?}"); // 0.99 (rgba(..0.9) is 230/255)
        assert!((m[0] as i32 - 12).abs() <= 1);
    }

    #[test]
    fn every_theme_resolves_and_light_is_light() {
        for mode in ThemeMode::ALL {
            for agent in [Agent::Agy, Agent::Claude, Agent::Codex, Agent::Local] {
                let th = Theme::of(mode, agent, &CustomPalette::default());
                assert_eq!(th.light, mode.is_light());
                let luma = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
                if th.light {
                    assert!(luma(th.text) < 200, "{mode:?} text must be dark");
                } else {
                    assert!(luma(th.text) > 500, "{mode:?} text must be light");
                }
            }
        }
        let custom = Theme::of(ThemeMode::Custom, Agent::Agy, &CustomPalette::default());
        assert_eq!(custom.agent[1], hex(0xa855f7));
        assert_eq!(custom.text, hex(0xf3effa));
        assert_eq!(Theme::of(ThemeMode::BlackHole, Agent::Claude, &CustomPalette::default()).bg, [BLACK; 3]);
    }

    #[test]
    fn with_agent_keeps_page_backdrop() {
        let page = Theme::of(ThemeMode::Dark, Agent::Agy, &CustomPalette::default());
        let tile = page.with_agent(Agent::Claude, &CustomPalette::default());
        assert_eq!(tile.agent[0], hex(0xf0a35e));
        assert_eq!(tile.bg, page.bg);
        assert_eq!(tile.glass, page.glass);
    }

    #[test]
    fn custom_scheme_replaces_only_its_agents_set_colours() {
        let agents = [Agent::Agy, Agent::Claude, Agent::Codex, Agent::Local];
        let plain = CustomPalette::default();
        for agent in agents {
            let mut p = CustomPalette::default();
            p.scheme_mut(agent)[4] = "#00ff00".into();
            for other in agents {
                let mut expected = base_tokens(ThemeMode::Custom, other, &plain);
                if other == agent {
                    expected[4] = hex(0x00ff00);
                }
                assert_eq!(base_tokens(ThemeMode::Custom, other, &p), expected);
            }
            // only in the Custom theme
            assert_eq!(base_tokens(ThemeMode::Dark, agent, &p), base_tokens(ThemeMode::Dark, agent, &plain));
        }
    }

    #[test]
    fn gradient_geometry_follows_css_angles() {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 40.0));
        let g = Gradient::even(90.0, &[BLACK, WHITE]); // to right
        assert!((g.t_at(r, pos2(0.0, 20.0))).abs() < 1e-4);
        assert!((g.t_at(r, pos2(100.0, 0.0)) - 1.0).abs() < 1e-4);
        let g = Gradient::even(180.0, &[BLACK, WHITE]); // to bottom
        assert!((g.t_at(r, pos2(50.0, 40.0)) - 1.0).abs() < 1e-4);
        // 120deg: the corners are exactly 0 and 1 (CSS "magic corners")
        let g = Gradient::even(120.0, &[BLACK, WHITE]);
        let t0 = g.t_at(r, r.left_top());
        let t1 = g.t_at(r, r.right_bottom());
        assert!(t0.abs() < 1e-4 && (t1 - 1.0).abs() < 1e-4, "{t0} {t1}");
        let ramp = Gradient::new(0.0, &[(0.0, BLACK), (0.5, WHITE), (1.0, BLACK)]);
        assert_eq!(ramp.at(0.5), WHITE);
        assert_eq!(ramp.at(0.25), lerp(BLACK, WHITE, 0.5));
    }

    #[test]
    fn multi_stop_mesh_is_split_at_stops() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 60.0));
            let g = Gradient::new(90.0, &[(0.0, hex(0xff0000)), (0.5, hex(0x00ff00)), (1.0, hex(0x0000ff))]);
            let mut mesh = Mesh::default();
            tessellator(&painter).tessellate_shape(Shape::Rect(RectShape::filled(rect, 8.0, WHITE)), &mut mesh);
            let before = mesh.vertices.len();
            let d = g.direction();
            split_mesh(&mut mesh, &|p: Pos2| (p - rect.center()).dot(d) / 200.0);
            assert!(mesh.vertices.len() > before);
            // a vertex sits on the middle stop line, coloured exactly green
            let on_line = mesh.vertices.iter().any(|v| (v.pos.x - rect.center().x).abs() < 1e-3);
            assert!(on_line);
            gradient_rect(&painter, rect, 8.0, &g);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn ease_endpoints() {
        assert!(ease(0.0).abs() < 1e-4);
        assert!((ease(1.0) - 1.0).abs() < 1e-4);
        assert!(ease(0.5) > 0.5, "ease-out shape");
    }
}
