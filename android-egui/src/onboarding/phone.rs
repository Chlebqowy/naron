//! The phone path: the Termux steps, before anything is started or asked for.

use super::page_head;
use crate::style::{ButtonKind, Icon, Palette, button};
use crate::{NaronApp, TERMUX_ALLOW_CMD, guide, platform};
use crate::widgets::actions;
use egui::Ui;
use std::time::Duration;

impl NaronApp {
    pub(super) fn phone_page(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        page_head(ui, pal, "Set up this phone", "The agents run in Termux, a free terminal app. You set it up once; Naron does the rest.");
        let width = ui.available_width();
        if guide::termux_setup_steps(ui, pal, width, true) {
            platform::copy_to_clipboard(ctx, TERMUX_ALLOW_CMD);
            self.toast("Copied Termux command");
        }
        // The permission is asked for here, when the user goes ahead, and not at launch.
        let allowed = self.termux_permission();
        if !allowed {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        actions(ui, |ui| {
            if allowed {
                if button(ui, ButtonKind::Primary, None, "Set up Termux", pal, true).clicked() {
                    let ok = self.conn.bootstrap_termux();
                    self.toast(if ok { "Setting up Termux: watch it there, then come back" } else { "Could not start the Termux setup" });
                }
            } else if button(ui, ButtonKind::Primary, Some(Icon::Shield), "Allow Termux access", pal, true).clicked()
                && !platform::request_termux_permission(false)
            {
                self.toast("Install Termux first (step 1), then try again");
            }
            if button(ui, ButtonKind::Ghost, Some(Icon::External), "Open Termux", pal, true).clicked() && !platform::open_termux() {
                self.toast("Termux is not installed yet");
            }
        });
    }
}
