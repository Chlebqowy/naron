//! Every agent's colours as one flowing spectrum: the Premium backdrop's hues. Read from the
//! agents' own theme ramps, so a retuned agent colour shows here too.
use crate::{
    backdrop::Agent,
    fx,
    settings::{CustomPalette, ThemeMode},
    theme::base_tokens,
};
use egui::Color32;

/// The agents in hue order, so neighbours blend smoothly: blue, teal, amber, coral, violet.
const AGENTS: [Agent; 5] = [
    Agent::Agy,
    Agent::Local,
    Agent::Kimi,
    Agent::Claude,
    Agent::Codex,
];

/// Shades in each agent's ramp.
#[derive(Clone, Copy)]
pub(super) enum Shade {
    Light = 0,
    Mid = 1,
    Deep = 2,
    Ink = 3,
}

pub(super) struct Spectrum([[Color32; 4]; AGENTS.len()]);

impl Spectrum {
    pub fn new() -> Self {
        let custom = CustomPalette::default();
        Self(AGENTS.map(|agent| {
            let t = base_tokens(ThemeMode::Dark, agent, &custom);
            [t[0], t[1], t[2], t[3]]
        }))
    }
    /// `shade` at position `u` around the cycle, one agent per unit, blending between them.
    pub fn at(&self, u: f32, shade: Shade) -> Color32 {
        let n = self.0.len();
        let x = u.rem_euclid(n as f32);
        let i = x as usize % n;
        let f = x.fract();
        let f = f * f * (3. - 2. * f);
        fx::mix(
            self.0[i][shade as usize],
            self.0[(i + 1) % n][shade as usize],
            f,
        )
    }
    /// Agent `i`'s `shade`, cycling through all of them.
    pub fn of(&self, i: usize, shade: Shade) -> Color32 {
        self.0[i % self.0.len()][shade as usize]
    }
}
