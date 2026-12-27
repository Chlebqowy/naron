//! What the agents' CLIs announce, as a card over the empty chat of the matching agent, like the
//! line the CLI shows at start: the Claude Code letter (`letter.rs` shows it), the Codex Recap
//! (`recap.rs` plays it), a newer version of the CLI itself (`update:<agent>:<version>`, opening
//! Settings → Accounts, where each agent has Update) and a new Gemini model. The bridge reports the
//! first three (`bridge:news`, `bridge/news.mjs`); the model shows in agy's own list. Closing a card or using
//! it keeps it away (an update's id has its version, so it returns for the next one); `/letter` and
//! `/recap` work regardless. What is new in Naron itself comes after those (`own.rs`).

mod own;

use crate::composer::{self, ModelOption};
use crate::keep_running::notice_card;
use crate::settings_ui::SettingsTab;
use crate::letter::{LetterAct, LetterText, LetterView, Motion};
use crate::recap::{self, RecapView, Stats};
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
    /// External link a card's button opens (agy's NUX announcements), if it has one.
    pub url: Option<String>,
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

/// The totals in a `bridge:recap` answer, or why there are none.
pub(crate) fn parse_recap(value: &serde_json::Value) -> Result<Stats, String> {
    if let Some(error) = value["error"].as_str() {
        return Err(error.to_owned());
    }
    match serde_json::from_value::<Option<Stats>>(value["recap"].clone()) {
        Ok(Some(stats)) => Ok(stats),
        Ok(None) => Err("Your recap needs 5 prompts in 3 conversations on 2 days with Codex on this computer.".into()),
        Err(_) => Err("This recap can't be read. Update the app and the bridge.".into()),
    }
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

    /// The announcement to show: the selected agent's, else Naron's own.
    fn news_card(&self) -> Option<News> {
        let connected = self.conn.status() == Status::Connected;
        let direct = self.settings.direct_api.is_ready(self.settings.agent);
        if !connected && !direct {
            return None;
        }
        let agents = if direct { None } else { self.agent_news() };
        // The bridge's news follows its greeting: wait for it, or the card would change at once.
        if agents.is_some() || !(direct || self.conn.news_known || !self.conn.has_feature("news")) {
            return agents;
        }
        own::cards(env!("CARGO_PKG_VERSION"), connected).find(|n| !self.settings.dismissed_news.contains(&n.id))
    }

    /// The selected agent's announcement.
    fn agent_news(&self) -> Option<News> {
        let agent = self.settings.agent;
        let from_host = self.conn.news.iter().filter(|n| !n.seen && Backend::parse(&n.agent) == Some(agent)).cloned();
        // Bridges with `agyNux` send agy's own NUX cards (including Helium); only older bridges
        // fall back to the card guessed from the model list.
        let model = (agent == Backend::Agy && !self.conn.has_feature("agyNux"))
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
        let own = own::find(&news.id);
        let icon = if let Some((icon, _)) = own {
            icon
        } else if news.letter.is_some() {
            Icon::Mail
        } else if news.id.starts_with("update:") {
            Icon::Refresh
        } else {
            Icon::agent(self.settings.agent)
        };
        let mut open = false;
        let mut close = false;
        notice_card(ui, pal, pal.agent[0], icon, &news.title, &news.body, |ui| {
            open = button(ui, ButtonKind::Primary, None, &news.action, pal, true).clicked();
            close = button(ui, ButtonKind::Ghost, None, "Not now", pal, true).clicked();
        });
        if open {
            let ctx = ui.ctx().clone();
            if let Some((_, command)) = own {
                self.execute_command(command, &ctx);
            } else if news.letter.is_some() {
                self.open_letter(&ctx);
            } else if news.id.starts_with("recap:") {
                self.open_recap(&ctx);
            } else if news.id.starts_with("update:") {
                self.open_settings(SettingsTab::Accounts);
            } else if news.id.starts_with("nux:") {
                if let Some(url) = &news.url {
                    platform::open_url(&ctx, url);
                }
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

    /// `/recap`: the year in Codex, counted by the bridge and played here.
    pub(crate) fn open_recap(&mut self, ctx: &egui::Context) {
        if self.news_host_missing() {
            return;
        }
        self.conn.recap = None;
        self.conn.send(serde_json::json!({"type": "bridge:recap"}));
        platform::hide_keyboard();
        platform::set_immersive(true);
        self.composer.close_popups();
        self.recap = Some(RecapView::default());
        ctx.request_repaint();
    }

    pub(crate) fn close_recap(&mut self) {
        self.recap = None;
        platform::set_immersive(false);
    }

    /// The playing recap, over everything.
    pub(crate) fn recap_overlay(&mut self, ctx: &egui::Context, screen: Rect, safe: Rect) {
        let Some(view) = &mut self.recap else { return };
        if view.is_waiting() {
            if let Some(stats) = self.conn.recap.take() {
                view.set(stats);
            } else if self.conn.status() != Status::Connected {
                view.set(Err("The connection to the bridge was lost. Try again with /recap.".into()));
            }
        }
        let motion = match self.settings.effects() {
            Effects::Full => recap::Motion::Full,
            Effects::Fast => recap::Motion::Calm,
            Effects::None => recap::Motion::Still,
        };
        if !view.show(ctx, screen, safe, motion) {
            self.close_recap();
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
            {"id": "update:claude:2.1.360", "agent": "claude", "title": "Claude Code 2.1.360 is out", "action": "Open Accounts"},
        ]}));
        assert_eq!(news.len(), 3);
        assert_eq!(news[2].id, "update:claude:2.1.360");
        assert_eq!(news[0].letter.as_ref().map(|w| w.front.as_str()), Some("Dear"));
        assert!(news[1].seen && news[1].letter.is_none());
        assert!(parse(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn a_recap_answer_has_totals_or_a_reason() {
        let answer = serde_json::json!({"year": 2026, "recap": {"year": 2026, "prompts": 42, "longestDays": 3, "models": [{"name": "m", "prompts": 2}], "later": 1}});
        let stats = parse_recap(&answer).unwrap();
        assert_eq!((stats.prompts, stats.longest_days, stats.models.len()), (42, 3, 1));
        assert!(parse_recap(&serde_json::json!({"recap": null})).unwrap_err().contains("5 prompts"));
        assert_eq!(parse_recap(&serde_json::json!({"recap": null, "error": "no"})).unwrap_err(), "no");
        assert!(parse_recap(&serde_json::json!({"recap": {"prompts": "x"}})).is_err());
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
