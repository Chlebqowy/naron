//! Files another app asked Naron to edit: `naron-edit` run in the Termux app starts the
//! activity with a bridge path (`bridge/termux-setup.sh`), and Android Files / Share sends a
//! `content://` or `file://` document opened directly in the Editor without needing a bridge.
//! A Linux program goes to the phone's Shell tab, typed there and never started: any app can
//! send one.

use crate::connection::Status;
use crate::editor::EditorMode;
use crate::platform::ExternalOpen;
use crate::{NaronApp, platform, settings};

impl NaronApp {
    /// Handles Termux `naron-edit` paths (on this phone's bridge) and Android `content://`/`file://`
    /// documents opened via "Open with Naron" / Share.
    pub(crate) fn poll_external_open(&mut self, ctx: &egui::Context) {
        if let Some(file) = platform::take_device_file() {
            self.open_device_file(file);
        }
        if let Some(file) = platform::take_external_open() {
            let phone = self.settings.target(settings::PHONE_ID).filter(|t| t.is_this_phone()).cloned();
            if self.conn.held() {
                self.toast("Set up this phone first to open Termux files");
            } else if self.editor.protected() && (matches!(file, ExternalOpen::Edit(_)) || self.settings.active_target != settings::PHONE_ID) {
                self.toast("Save the current file before opening another one");
            } else if let Some(phone) = phone {
                if self.settings.active_target != phone.id {
                    self.editor.close_file();
                    self.switch_target(phone, ctx);
                }
                self.active_tab = match file {
                    ExternalOpen::Edit(_) => crate::ViewTab::Editor,
                    ExternalOpen::Program(_) => crate::ViewTab::Shell,
                };
                self.external_open = Some(file);
            } else {
                self.toast("Set the Phone bridge back to this phone to open Termux files");
            }
        }
        if self.settings.active_target != settings::PHONE_ID {
            self.external_open = None; // the user moved on to another bridge
        } else if self.conn.status() == Status::Connected
            && let Some(file) = self.external_open.take()
        {
            match file {
                ExternalOpen::Edit(path) => self.open_editor_tab(&path, EditorMode::Visual),
                ExternalOpen::Program(path) => self.run_program(&path, false),
            }
        }
    }
}
