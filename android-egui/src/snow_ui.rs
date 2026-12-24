//! Host glue for the snow overlay and seasonal popup (`snow.rs` holds the shared parts).

use crate::consent::notice_modal;
use crate::fx;
use crate::snow::{self, SnowPrompt};
use crate::style::{Icon, Palette};
use crate::theme::Tone;
use crate::widgets::{Kind, Size, actions, btn, hint, section_head};
use crate::{NaronApp, platform};
use egui::{Id, Rect};

impl NaronApp {
    pub(crate) fn snow_prompt_kind(&self) -> Option<SnowPrompt> {
        if self.demo_clock.is_some() {
            return None;
        }
        snow::due_prompt(
            snow::in_season(snow::today_ymd()),
            self.settings.snow,
            self.settings.snow_season_offered,
            self.settings.snow_offseason_offered,
        )
    }

    /// Paints snowfall into the background layer, behind all UI elements.
    pub(crate) fn snow_background(&self, ctx: &egui::Context, screen: Rect, clip: Rect) {
        if !self.settings.snow || !clip.is_positive() {
            return;
        }
        let motion = !platform::reduced_motion();
        let layer = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(clip);
        snow::paint(&layer, screen, self.clock(), motion);
        if motion {
            ctx.request_repaint();
        }
    }

    /// Shows the seasonal snow prompt modal when due.
    pub(crate) fn snow_modal(&mut self, ctx: &egui::Context, safe: Rect, pal: &Palette) {
        let Some(prompt) = self.snow_prompt_kind() else { return };

        let fx_clock = fx::Fx::of(ctx);
        let fx_tokens = fx::Tokens::resolve(self.settings.theme, pal, None);
        let env = fx::Env {
            t: &fx_tokens,
            frost: self.backdrop.frost(),
            busy: false,
            launching: false,
            fx: fx_clock,
        };
        let mut primary = false;
        let mut secondary = false;
        let (title, sub, body, secondary_label, primary_label) = match prompt {
            SnowPrompt::Enable => (
                "A little Christmas snow?",
                "Seasonal touch until 6 January",
                "Want gentle snowflakes drifting over Naron while the Christmas decorations are up? You can change this anytime in Settings → Look.",
                "Not now",
                "Let it snow",
            ),
            SnowPrompt::Disable => (
                "Time to pack away the snow?",
                "Decorations usually come down by 6 January",
                "The Christmas season is over. Turn off the falling snow, or keep it going a little longer?",
                "Keep snow",
                "Turn off snow",
            ),
        };
        let dismissed = notice_modal(ctx, Id::unique("snow-season-modal"), safe, &env, pal, |ui| {
            section_head(ui, pal, Tone::Other, Icon::Spark, title, Some(sub));
            hint(ui, pal, body);
            actions(ui, |ui| {
                if btn(ui, pal, Kind::Ghost, Size::Sm, None, secondary_label, true).clicked() {
                    secondary = true;
                }
                if btn(ui, pal, Kind::Primary, Size::Sm, None, primary_label, true).clicked() {
                    primary = true;
                }
            });
        });
        if !(primary || secondary || dismissed) {
            return;
        }
        match (prompt, primary) {
            (SnowPrompt::Enable, true) => {
                self.settings.snow = true;
                self.settings.snow_season_offered = true;
                self.settings.snow_offseason_offered = false;
            }
            (SnowPrompt::Enable, false) => {
                self.settings.snow_season_offered = true;
            }
            (SnowPrompt::Disable, true) => {
                self.settings.snow = false;
                self.settings.snow_offseason_offered = true;
            }
            (SnowPrompt::Disable, false) => {
                self.settings.snow_offseason_offered = true;
            }
        }
        self.mark_dirty();
    }
}
