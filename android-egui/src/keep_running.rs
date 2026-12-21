//! The notice shown after the phone bridge drops on its own: which Android settings stop that.
//! Naron can't change them itself, so it explains them and opens the screens.

use crate::style::{self, ButtonKind, Icon, Palette, button};
use crate::{NaronApp, fonts, platform, theme};

/// Whether to show the notice. Planned restarts don't count, and "Got it" lasts until Naron exits.
#[derive(Debug, Default)]
pub(crate) struct DropNotice {
    planned: bool,
    show: bool,
    dismissed: bool,
}

impl DropNotice {
    /// The bridge said it is about to restart.
    pub(crate) fn restart_planned(&mut self) {
        self.planned = true;
    }

    pub(crate) fn connected(&mut self) {
        self.planned = false;
    }

    /// A working connection to the bridge in this phone's Termux was lost.
    pub(crate) fn dropped(&mut self) {
        self.show |= !self.planned && !self.dismissed;
    }

    fn dismiss(&mut self) {
        self.show = false;
        self.dismissed = true;
    }

    pub(crate) fn visible(&self) -> bool {
        self.show
    }
}

/// A notice card at the top of the view: icon and title, text, then a row of buttons.
#[allow(clippy::too_many_arguments)]
pub(crate) fn notice_card(
    ui: &mut egui::Ui,
    pal: &Palette,
    tone: egui::Color32,
    icon: Icon,
    title: &str,
    body: &str,
    buttons: impl FnOnce(&mut egui::Ui),
) {
    let width = (ui.available_width() - 24.0).clamp(180.0, 820.0);
    let side = ((ui.available_width() - width) * 0.5).max(12.0).round() as i8;
    egui::Frame::new()
        .inner_margin(egui::Margin { left: side, right: side, top: 8, bottom: 0 })
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(theme::mix(tone, 0.14, pal.glass))
                .stroke(egui::Stroke::new(1.0, theme::mix(tone, 0.40, pal.border)))
                .corner_radius(pal.corners.card as u8)
                .inner_margin(egui::Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width((width - 32.0).max(140.0));
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                        style::paint_icon(ui.painter(), icon, rect.center(), 16.0, tone);
                        ui.label(
                            fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W700, theme::TEXT_SM)
                                .rich(title)
                                .color(pal.text),
                        );
                    });
                    ui.label(
                        fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W400, theme::TEXT_XS)
                            .line_height(1.45)
                            .rich(body)
                            .color(pal.text_secondary),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                        buttons(ui);
                    });
                });
        });
}

impl NaronApp {
    pub(crate) fn keep_running_notice(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        if !self.conn.drop_notice.visible() {
            return;
        }
        let mut battery = false;
        let mut developer = false;
        let mut got_it = false;
        notice_card(
            ui,
            pal,
            pal.warning,
            Icon::Alert,
            "The phone bridge disconnected",
            "Android may be closing Termux in the background, even while Naron is open. A reply that was in progress may be lost. To stop this:\n1. In Developer options, turn on \"Disable child process restrictions\" (Android 14+). To show Developer options, tap Build number seven times in About phone.\n2. In Termux's battery usage, allow background activity or choose Unrestricted.",
            |ui| {
                developer = button(ui, ButtonKind::Secondary, None, "Developer options", pal, true).clicked();
                battery = button(ui, ButtonKind::Secondary, None, "Termux battery settings", pal, true).clicked();
                got_it = button(ui, ButtonKind::Ghost, None, "Got it", pal, true).clicked();
            },
        );
        if developer && !platform::open_developer_options() {
            self.toast("Could not open Developer options");
        }
        if battery && !platform::open_termux_settings() {
            self.toast("Could not open Termux's settings");
        }
        if got_it {
            self.conn.drop_notice.dismiss();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unplanned_drops_show_until_dismissed() {
        let mut n = DropNotice::default();
        n.restart_planned();
        n.dropped();
        assert!(!n.visible());
        n.connected();
        n.dropped();
        assert!(n.visible());
        n.connected();
        assert!(n.visible(), "stays up after the bridge comes back");
        n.dismiss();
        n.dropped();
        assert!(!n.visible());
    }
}
