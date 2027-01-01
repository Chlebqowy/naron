//! Settings > Car. Drive mode is live, while defaults belong to the settings draft.

use super::{SettingsSheet, checkbox_row, field, peer_pill, pills_row, section, section_head};
use crate::NaronApp;
use crate::style::{Icon, Palette};
use crate::theme::Tone;
use egui::Ui;
use naron_proto::Backend;

impl NaronApp {
    pub(super) fn car_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        ui.push_id("car-defaults", |ui| section(ui, pal, |ui| {
            section_head(ui, pal, Tone::Exec, Icon::Spark, "Car", Some("Car mode changes immediately. Changing defaults starts a fresh chat next drive."));
            let mut driving = crate::voice::car::driving();
            if checkbox_row(ui, pal, &mut driving, "Enable car mode", false, true) {
                self.drive();
            }
            let car = &mut s.car_defaults;
            field(ui, pal, &[("Car agent", false)], |ui| pills_row(ui, |ui| {
                for b in [Backend::Claude, Backend::Codex, Backend::Agy, Backend::Kimi] {
                    if peer_pill(ui, pal, crate::agent_short(b), Some(Icon::agent(b)), car.agent == b).clicked() && car.agent != b {
                        *car = crate::car_profile::Defaults { agent: b, ..Default::default() };
                    }
                }
            }));
            let available = self.conn.hello.as_ref().and_then(|h| h.models.get(&car.agent)).map_or(&[][..], Vec::as_slice);
            let choice = car.choice(available);
            field(ui, pal, &[("Car model", false)], |ui| pills_row(ui, |ui| {
                for m in choice.options().iter().filter(|m| !m.restricted) {
                    if peer_pill(ui, pal, &m.label, None, choice.selected == m.id).clicked() {
                        car.model = choice.model_of(&m.id);
                    }
                }
            }));
            let mut choice = car.choice(available);
            if !choice.efforts.is_empty() {
                field(ui, pal, &[("Car effort", false)], |ui| pills_row(ui, |ui| {
                    for e in choice.efforts.clone() {
                        if peer_pill(ui, pal, &e, None, choice.effort == e).clicked() {
                            choice.effort.clone_from(&e);
                            car.effort = e;
                            car.model = choice.model_of(&choice.selected);
                        }
                    }
                }));
            }
        }));
    }
}
