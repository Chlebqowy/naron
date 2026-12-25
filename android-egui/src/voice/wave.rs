//! The voice wave: three ribbons in the agent's colours that carry the loudness of the voice
//! outwards from the planet in the middle, so you see what you just said travel away.
//! App-independent; Acrux keeps the same file (`src/ui/voice/wave.rs`): change both.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, pos2};
use std::collections::VecDeque;

/// Seconds the voice takes from the middle to an edge.
const TRAVEL: f32 = 0.9;

/// The loudness of the last moments.
#[derive(Debug, Clone, Default)]
pub struct Wave {
    /// (time, level), oldest first.
    levels: VecDeque<(f64, f32)>,
}

impl Wave {
    pub fn push(&mut self, time: f64, level: f32) {
        let level = level.clamp(0.0, 1.0);
        // Recognisers report in jumps: rise at once, fall softly.
        let last = self.levels.back().map_or(0.0, |&(_, l)| l);
        self.levels.push_back((time, if level > last { level } else { last + (level - last) * 0.35 }));
        while self.levels.front().is_some_and(|&(t, _)| time - t > f64::from(TRAVEL) * 1.5) {
            self.levels.pop_front();
        }
    }

    /// The level at `time`, 0 when nothing was heard for a moment.
    pub fn at(&self, time: f64) -> f32 {
        let next = self.levels.partition_point(|&(t, _)| t <= time);
        let Some(&(t0, l0)) = next.checked_sub(1).and_then(|i| self.levels.get(i)) else { return 0.0 };
        match self.levels.get(next) {
            Some(&(t1, l1)) if t1 > t0 => l0 + (l1 - l0) * ((time - t0) / (t1 - t0)) as f32,
            _ => l0 * (1.0 - ((time - t0) as f32 / 0.6).clamp(0.0, 1.0)),
        }
    }

    /// A calm made-up voice, while a reply is read aloud (engines don't report loudness).
    pub fn speaking(time: f64) -> Self {
        let level = |t: f64| (0.45 + 0.3 * (t * 7.3).sin() + 0.2 * (t * 12.7 + 1.0).sin()).clamp(0.05, 1.0) as f32;
        let steps = 24;
        let levels = (0..=steps).rev().map(|i| time - f64::from(TRAVEL) * f64::from(i) / f64::from(steps)).map(|t| (t, level(t)));
        Self { levels: levels.collect() }
    }
}

pub struct Look {
    pub colours: [Color32; 3],
    /// Light themes: plain blending instead of glow.
    pub light: bool,
    /// Overall opacity.
    pub strength: f32,
    /// The clock of the slow drift; keep it fixed for reduced motion (the voice still shows).
    pub drift: f64,
}

/// Paints the ribbons over `rect`, spreading from `centre`.
pub fn paint(painter: &Painter, rect: Rect, centre: Pos2, wave: &Wave, time: f64, look: &Look) {
    if !rect.is_positive() || look.strength <= 0.0 {
        return;
    }
    let steps = (rect.width() / 5.0).ceil().clamp(16.0, 160.0) as usize;
    let room = (centre.y - rect.top()).min(rect.bottom() - centre.y).max(1.0);
    let mut mesh = Mesh::default();
    for (i, colour) in look.colours.into_iter().enumerate() {
        let k = i as f32;
        let other = look.colours[(i + 1) % 3];
        let phase = |x: f32, speed: f32| x - (look.drift * f64::from(speed)).rem_euclid(std::f64::consts::TAU) as f32;
        let mut previous: Option<u32> = None;
        for step in 0..=steps {
            let x = rect.left() + rect.width() * step as f32 / steps as f32;
            let side = x - centre.x;
            let reach = if side < 0.0 { centre.x - rect.left() } else { rect.right() - centre.x }.max(1.0);
            let far = (side / reach).abs().min(1.0);
            let level = wave.at(time - f64::from(far * TRAVEL));
            let envelope = (1.0 - far * far).max(0.0).powf(1.2);
            let amp = room * envelope * (0.10 + 0.62 * level);
            // Outward on both sides: the phase falls with the distance.
            let bend = phase(side.hypot(20.0) / (26.0 + 9.0 * k) + k * 2.1, 3.2 + 0.7 * k).sin();
            let y = centre.y + bend * amp * (1.0 - 0.18 * k);
            let swell = 0.65 + 0.35 * phase(side / 41.0 + k * 1.3, 1.1).cos();
            let half = 1.6 + room * envelope * (0.05 + 0.26 * level) * swell;
            let blend = 0.5 + 0.5 * (side / reach);
            let mut c = crate::voice::mix(colour, other, blend);
            c = c.gamma_multiply(look.strength * envelope * if look.light { 0.62 } else { 0.55 + 0.25 * level });
            if !look.light {
                c = Color32::from_rgba_premultiplied(c.r(), c.g(), c.b(), c.a() / 3);
            }
            let base = mesh.vertices.len() as u32;
            // A soft body around a bright spine.
            let faint = c.gamma_multiply(0.35);
            for (dy, col) in [(-half * 1.9, Color32::TRANSPARENT), (-half * 0.5, faint), (0.0, c), (half * 0.5, faint), (half * 1.9, Color32::TRANSPARENT)] {
                mesh.colored_vertex(pos2(x, y + dy), col);
            }
            if let Some(p) = previous {
                for row in 0..4 {
                    mesh.add_triangle(p + row, p + row + 1, base + row);
                    mesh.add_triangle(p + row + 1, base + row + 1, base + row);
                }
            }
            previous = Some(base);
        }
    }
    painter.with_clip_rect(rect.intersect(painter.clip_rect())).add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_rise_at_once_fall_softly_and_fade_out() {
        let mut w = Wave::default();
        assert_eq!(w.at(1.0), 0.0);
        w.push(1.0, 0.2);
        w.push(1.1, 0.9);
        assert!((w.at(1.05) - 0.55).abs() < 0.01);
        w.push(1.2, 0.0);
        assert!(w.at(1.2) > 0.5, "falls softly");
        assert_eq!(w.at(2.5), 0.0, "silence");
        w.push(9.0, 0.5);
        assert_eq!(w.levels.len(), 1, "old levels go");
        assert!(Wave::speaking(5.0).at(4.7) > 0.0);
    }
}
