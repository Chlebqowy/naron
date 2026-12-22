//! The first page: the three ways to run AI.

use super::Choice;
use crate::fonts::{Family, TextStyle, Weight};
use crate::style::{Icon, Palette};
use crate::theme::{self, Tone};
use crate::widgets::{choice_card, col};
use crate::{NaronApp, fx, planet};
use egui::{Sense, Ui, vec2};

impl NaronApp {
    pub(super) fn welcome_page(&mut self, ui: &mut Ui, pal: &Palette, height: f32) -> Option<Choice> {
        let mut choice = None;
        // The planet gives way first on short screens: the choices matter more.
        let scene = (height - 420.0).min(height * 0.28).min(planet::LARGE);
        ui.add_space(((height - scene.max(0.0) - 420.0) * 0.4).clamp(12.0, 72.0));
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if scene >= 72.0 {
                let (r, _) = ui.allocate_exact_size(vec2(scene, scene), Sense::hover());
                // The planet swells in from a point on the first load.
                let grown = scene * (0.55 + 0.45 * super::motion::grow(ui.ctx(), "welcome-planet", 0.9));
                planet::paint(ui.painter(), r.center(), grown, scene < 130.0, self.settings.agent, pal, fx::Fx::of(ui.ctx()));
                ui.add_space(8.0);
            }
            for (text, style, colour) in [
                ("Welcome to Naron", TextStyle::web(Family::Display, Weight::W700, theme::TEXT_XL).tracking(-0.01).line_height(1.2), pal.text),
                ("Where do you want to run AI?", TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_SM).line_height(1.5), pal.text_secondary),
            ] {
                let g = style.galley_wrapped(ui, text, colour, ui.available_width());
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g.clone(), colour.gamma_multiply(super::motion::grow(ui.ctx(), text, 0.7)));
            }
        });
        col(ui, 12.0, |ui| {
            for (i, (picked, tone, icon, title, text)) in [
                (Choice::Computer, Tone::Read, Icon::Laptop, "On my computer", "Control your existing coding agents from your phone."),
                (Choice::Phone, Tone::Exec, Icon::Phone, "On this phone", "Run coding agents locally without a computer."),
                (Choice::Api, Tone::Edit, Icon::Bolt, "With an API key", "Start chatting with your own API key. Chat only."),
            ].into_iter().enumerate() {
                if super::motion::reveal(ui, "welcome", 2 + i, |ui| choice_card(ui, pal, tone, icon, title, text)).clicked() {
                    choice = Some(picked);
                }
            }
        });
        ui.vertical_centered(|ui| {
            let g = TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_XS).galley(ui, "You can change this later in Settings.", pal.text_muted);
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, pal.text_muted);
        });
        choice
    }
}
