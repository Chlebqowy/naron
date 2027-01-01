//! Files another app asked Naron to edit: `naron-edit` run in the Termux app starts the
//! activity with a bridge path (`bridge/termux-setup.sh`), and Android Files / Share sends a
//! `content://` or `file://` document opened directly in the Editor without needing a bridge.
//! A Linux program goes to the phone's Shell tab, typed there and never started: any app can
//! send one.
//! "Prompt in Naron" shares text or selected text into the chat composer.

use crate::connection::Status;
use crate::editor::EditorMode;
use crate::platform::ExternalOpen;
use crate::{NaronApp, platform, settings};

impl NaronApp {
    /// Handles Termux `naron-edit` paths (on this phone's bridge), Android `content://`/`file://`
    /// documents opened via "Open with Naron" / Share, and text shared into the chat composer.
    pub(crate) fn poll_external_open(&mut self, ctx: &egui::Context) {
        if let Some(prompt) = platform::take_shared_prompt() {
            self.receive_shared_prompt(ctx, &prompt);
        }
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

    /// Puts text shared from another app into the chat composer and brings Chat to the front.
    /// Appends on a new line when the user already has a draft so nothing in progress is lost.
    pub(crate) fn receive_shared_prompt(&mut self, ctx: &egui::Context, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.trim().is_empty() {
            return;
        }
        self.dismiss_drawer();
        self.composer.close_popups();
        self.changes.open = false;
        self.tasks.open = false;
        self.voice.speech.open = false;
        self.analytics.open = false;
        self.auto_mode_prompt = None;
        self.workspace.close();
        if self.sheet.is_some() {
            self.close_sheet(ctx);
        }
        self.letter = None;
        if self.recap.is_some() {
            self.close_recap();
        }
        self.active_tab = crate::ViewTab::Chat;
        let draft = merge_shared_prompt(&self.composer.draft, &normalized);
        self.composer.set_draft(&draft);
        ctx.request_repaint();
    }
}

fn merge_shared_prompt(existing: &str, shared: &str) -> String {
    if existing.trim().is_empty() {
        return shared.to_owned();
    }
    let mut out = existing.to_owned();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(shared);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_shared_prompt_preserves_existing_draft() {
        assert_eq!(merge_shared_prompt("", "Explain this"), "Explain this");
        assert_eq!(merge_shared_prompt("  \n ", "Explain this"), "Explain this");
        assert_eq!(merge_shared_prompt("Summarize:", "https://example.com"), "Summarize:\nhttps://example.com");
        assert_eq!(merge_shared_prompt("Summarize:\n", "https://example.com"), "Summarize:\nhttps://example.com");
    }

    #[test]
    fn shared_prompt_switches_to_chat_closes_overlays_and_focuses_composer() {
        let ctx = egui::Context::default();
        let mut app = NaronApp::for_tests();
        app.active_tab = crate::ViewTab::Editor;
        app.drawer_open = true;
        app.changes.open = true;
        app.tasks.open = true;
        app.voice.speech.open = true;
        app.analytics.open = true;
        app.composer.show_slash = true;

        platform::set_shared_prompt_for_test("Review this error:\r\npanic at line 42".into());
        app.poll_external_open(&ctx);

        assert_eq!(app.active_tab, crate::ViewTab::Chat);
        assert!(!app.drawer_open);
        assert!(!app.changes.open);
        assert!(!app.tasks.open);
        assert!(!app.voice.speech.open);
        assert!(!app.analytics.open);
        assert!(!app.composer.show_slash);
        assert!(app.composer.focus_draft);
        assert_eq!(app.composer.draft, "Review this error:\npanic at line 42");
        assert!(platform::take_shared_prompt().is_none());
    }

    #[test]
    fn shared_prompt_appends_to_existing_draft_and_ignores_blank() {
        let ctx = egui::Context::default();
        let mut app = NaronApp::for_tests();
        app.active_tab = crate::ViewTab::Files;
        app.composer.draft = "Please explain:".into();

        app.receive_shared_prompt(&ctx, "   \r\n\t  ");
        assert_eq!(app.active_tab, crate::ViewTab::Files);
        assert_eq!(app.composer.draft, "Please explain:");

        app.receive_shared_prompt(&ctx, "fn main() {}");
        assert_eq!(app.active_tab, crate::ViewTab::Chat);
        assert_eq!(app.composer.draft, "Please explain:\nfn main() {}");
        assert!(app.composer.focus_draft);
    }
}
