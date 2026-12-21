//! What the agents' CLIs announce, as a card over the empty chat of the matching agent, like the
//! line the CLI shows at start: the Claude Code letter (`letter.rs` shows it), the Codex Recap
//! (it plays in Codex's own TUI) and a new Gemini model. The bridge reports the first two
//! (`bridge:news`, `bridge/news.mjs`); the model shows in agy's own list. Closing a card or using
//! it keeps it away; `/letter` and `/recap` work regardless.

use crate::composer::{self, ModelOption};
use crate::keep_running::notice_card;
use crate::letter::{LetterAct, LetterText, LetterView, Motion};
use crate::style::{self, ButtonKind, Icon, Palette, button};
use crate::{Effects, NaronApp, Status, platform};
use egui::Rect;
use naron_proto::Backend;
use serde::Deserialize;

/// One announcement of `bridge:news`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub(crate) struct News {
    pub id: String,
    pub agent: String,
    pub title: String,
    pub body: String,
    pub action: String,
    /// Already opened in the CLI.
    pub seen: bool,
    pub letter: Option<Words>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub(crate) struct Words {
    pub front: String,
    pub back: String,
    pub claim: String,
}

/// The `news` list of a `bridge:news` message; malformed entries are left out.
pub(crate) fn parse(value: &serde_json::Value) -> Vec<News> {
    value["news"].as_array().into_iter().flatten().filter_map(|n| serde_json::from_value(n.clone()).ok()).collect()
}

const HELIUM: &str = "gemini-helium";

/// The Gemini Helium card, in Antigravity's words, once agy offers it and another model is on.
fn helium(models: &[ModelOption], current: Option<&str>) -> Option<News> {
    let offered = models.iter().any(|m| m.id.starts_with(HELIUM));
    let using = current.is_some_and(|m| m.starts_with(HELIUM));
    (offered && !using).then(|| News {
        id: "model:gemini-helium".into(),
        agent: "agy".into(),
        title: "Introducing Gemini Helium".into(),
        body: "The next evolution of Gemini models for efficient, fast tasks.".into(),
        action: "Switch to Helium".into(),
        ..Default::default()
    })
}

impl NaronApp {
    fn agy_models(&self) -> Vec<ModelOption> {
        let session = self.active_session.as_ref().and_then(|id| self.find_session(id));
        self.conn
            .models_for(Backend::Agy, session.as_ref())
            .into_iter()
            .map(|m| ModelOption { id: m.id, label: m.name, desc: None, efforts: Vec::new(), restricted: false })
            .collect()
    }

    /// The announcement to show for the selected agent.
    fn news_card(&self) -> Option<News> {
        let agent = self.settings.agent;
        if self.conn.status() != Status::Connected || self.settings.direct_api.is_ready(agent) {
            return None;
        }
        let from_host = self.conn.news.iter().filter(|n| !n.seen && Backend::parse(&n.agent) == Some(agent)).cloned();
        let model = (agent == Backend::Agy)
            .then(|| {
                let session = self.active_session.as_ref().and_then(|id| self.find_session(id)).and_then(|s| s.model);
                let current = session.or_else(|| self.composer.model_pref(Backend::Agy).map(str::to_owned));
                helium(&self.agy_models(), current.as_deref())
            })
            .flatten();
        from_host.chain(model).find(|n| !self.settings.dismissed_news.contains(&n.id))
    }

    fn dismiss_news(&mut self, id: &str) {
        if !self.settings.dismissed_news.iter().any(|d| d == id) {
            self.settings.dismissed_news.push(id.to_owned());
            self.mark_dirty();
        }
    }

    /// The card, above the empty chat.
    pub(crate) fn news_notice(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let Some(news) = self.news_card() else { return };
        let icon = if news.letter.is_some() { Icon::Mail } else { Icon::agent(self.settings.agent) };
        let mut open = false;
        let mut close = false;
        notice_card(ui, pal, pal.agent[0], icon, &news.title, &news.body, |ui| {
            open = button(ui, ButtonKind::Primary, None, &news.action, pal, true).clicked();
            close = button(ui, ButtonKind::Ghost, None, "Not now", pal, true).clicked();
        });
        if open {
            let ctx = ui.ctx().clone();
            if news.letter.is_some() {
                self.open_letter(&ctx);
            } else if news.id.starts_with("recap:") {
                self.open_recap();
            } else {
                self.use_helium();
            }
        }
        if open || close {
            self.dismiss_news(&news.id);
        }
    }

    fn use_helium(&mut self) {
        let grouped = composer::group_by_effort(&self.agy_models());
        let id = grouped
            .groups
            .get(HELIUM)
            .map_or(HELIUM, |group| composer::pick_variant(group, &self.composer.effort_pref))
            .to_owned();
        self.change_model(&id);
    }

    /// `/letter`.
    pub(crate) fn open_letter(&mut self, ctx: &egui::Context) {
        if let Some(words) = self.conn.news.iter().find_map(|n| n.letter.clone()) {
            platform::hide_keyboard();
            self.composer.close_popups();
            self.letter = Some(LetterView::new(LetterText { front: words.front, back: words.back, claim: words.claim }));
            ctx.request_repaint();
        } else if self.news_host_missing() {
        } else {
            self.toast("No letter right now. It needs Claude Code 2.1.352 or newer");
        }
    }

    /// `/recap`: Codex's own TUI, whose start screen offers the recap.
    pub(crate) fn open_recap(&mut self) {
        if self.news_host_missing() {
        } else if self.conn.hello.as_ref().is_some_and(|h| h.available.get(&Backend::Codex) == Some(&true)) {
            self.open_news_terminal("recap");
            self.toast("Choose Watch now, or type /usage for the recap later");
        } else {
            self.toast("Codex is not installed on this bridge");
        }
    }

    /// Says why a bridge can't announce anything; `false` when it can.
    fn news_host_missing(&mut self) -> bool {
        if self.conn.status() != Status::Connected {
            self.toast("Connect to a bridge first");
        } else if !self.conn.has_feature("news") {
            self.toast("Update the bridge to use this");
        } else {
            return false;
        }
        true
    }

    /// The open letter, over everything.
    pub(crate) fn letter_overlay(&mut self, ctx: &egui::Context, screen: Rect, safe: Rect, pal: &Palette) {
        let Some(view) = &mut self.letter else { return };
        let motion = match self.settings.effects() {
            Effects::Full => Motion::Full,
            Effects::Fast => Motion::Calm,
            Effects::None => Motion::Still,
        };
        let act = view.show(ctx, screen, safe, motion, &mut |ui, row| {
            let mut clicked = None;
            for (i, (label, main)) in row.iter().enumerate() {
                let kind = if *main { ButtonKind::Primary } else { ButtonKind::Secondary };
                if style::button(ui, kind, None, label, pal, true).clicked() {
                    clicked = Some(i);
                }
            }
            clicked
        });
        match act {
            Some(LetterAct::Close) => self.letter = None,
            Some(LetterAct::Link(url)) => platform::open_url(ctx, &url),
            Some(LetterAct::Claim) => {
                self.letter = None;
                self.open_news_terminal("letter");
                self.toast("In Claude Code: Enter turns the letter over, then s claims");
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_survives_unknown_and_broken_entries() {
        let news = parse(&serde_json::json!({"news": [
            {"id": "letter:x", "agent": "claude", "title": "T", "letter": {"front": "Dear", "back": ""}, "later": 1},
            {"id": 7},
            {"id": "recap:2026", "agent": "codex", "seen": true},
        ]}));
        assert_eq!(news.len(), 2);
        assert_eq!(news[0].letter.as_ref().map(|w| w.front.as_str()), Some("Dear"));
        assert!(news[1].seen && news[1].letter.is_none());
        assert!(parse(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn helium_is_offered_until_it_is_in_use() {
        let model = |id: &str| ModelOption { id: id.into(), label: id.into(), desc: None, efforts: vec![], restricted: false };
        let models = [model("gemini-4-neon-high"), model("gemini-helium-high")];
        assert!(helium(&models, Some("gemini-4-neon")).is_some());
        assert!(helium(&models, None).is_some());
        assert!(helium(&models, Some("gemini-helium-low")).is_none());
        assert!(helium(&models[..1], None).is_none());
    }
}
