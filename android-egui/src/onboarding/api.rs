//! The API-key path: provider, key, a real test that lists the models, then straight into a chat.
//! Nothing here starts or needs a bridge.

use super::{hint, page_head};
use crate::chat_fold::show_fold_pill;
use crate::settings::{CachedModel, DirectApiEntry, Settings};
use crate::settings_ui::direct_api_ui::{short_name, validate_api_url};
use crate::style::{Icon, Palette};
use crate::text_field::FieldKind;
use crate::tos::{TosAction, TosSubject};
use crate::widgets::*;
use crate::{NaronApp, fx, platform};
use egui::Ui;
use naron_proto::direct_api::{ApiProvider, DirectApiProbe, ProbeError, ProbeFailure};

/// The page's drafts. The key lives only here until the chat starts, so it is never half-saved.
pub(crate) struct ApiSetup {
    provider: ApiProvider,
    draft: DirectApiEntry,
    test: Test,
    models_open: bool,
    details_open: bool,
}

enum Test {
    None,
    Running(DirectApiProbe),
    Passed,
    Failed { text: String, details: String },
}

impl ApiSetup {
    pub fn new(settings: &Settings, provider: ApiProvider) -> Self {
        Self {
            provider,
            draft: settings.direct_api.entry(provider).clone(),
            test: Test::None,
            models_open: false,
            details_open: false,
        }
    }

    /// demo: the page in `state`, without a network (`demo.rs`).
    pub(crate) fn demo_state(&mut self, state: &str) {
        match state {
            "setup-api-testing" => self.demo(Test::Running(DirectApiProbe::demo())),
            "setup-api-ready" => self.demo(Test::Passed),
            "setup-api-failed" => {
                let error = ProbeError { kind: ProbeFailure::KeyRejected, message: "API error (401): invalid x-api-key".into() };
                self.demo(Test::Failed { text: explain(self.provider, &error), details: error.message });
                self.details_open = true;
            }
            _ => {}
        }
    }

    fn demo(&mut self, test: Test) {
        self.draft.api_key = "demo-key".into();
        if matches!(test, Test::Passed) {
            self.take_models(self.provider.preset_models().into_iter().map(|m| CachedModel { id: m.id, name: m.name }).collect());
        }
        self.test = test;
    }

    /// A changed key or address: what the last test said no longer holds.
    fn edited(&mut self) {
        self.test = Test::None;
        self.draft.cached_models.clear();
    }

    fn can_test(&self) -> bool {
        match self.provider {
            ApiProvider::Custom => !self.draft.base_url.trim().is_empty(),
            _ => !self.draft.api_key.trim().is_empty(),
        }
    }

    /// The fetched models with the well-known chat models first, and one of them chosen: providers
    /// also list models that can't chat (speech, embeddings).
    fn take_models(&mut self, mut models: Vec<CachedModel>) {
        let known = self.provider.preset_models();
        let rank = |m: &CachedModel| known.iter().position(|k| k.id == m.id).unwrap_or(known.len());
        models.sort_by_key(rank);
        if !models.iter().any(|m| m.id == self.draft.model) {
            let default = self.provider.default_model();
            let pick = models.iter().find(|m| m.id == default).or(models.first());
            self.draft.model = pick.map(|m| m.id.clone()).unwrap_or_default();
        }
        self.draft.cached_models = models;
    }

    fn start_test(&mut self, ctx: &egui::Context) {
        self.details_open = false;
        let url = self.draft.effective_base_url(self.provider);
        if let Err(error) = validate_api_url(&url) {
            self.test = Test::Failed { text: error, details: String::new() };
            return;
        }
        let wake = ctx.clone();
        let key = self.draft.api_key.trim().to_owned();
        self.test = Test::Running(DirectApiProbe::start(self.provider, key, url, move || wake.request_repaint()));
    }

    fn poll(&mut self) {
        let Test::Running(probe) = &self.test else { return };
        let Some(result) = probe.poll() else { return };
        self.test = match result {
            Ok(models) if models.is_empty() && self.provider != ApiProvider::Custom => Test::Failed {
                text: "The key works, but it has no models to chat with. Check the key's permissions or your plan with the provider.".into(),
                details: String::new(),
            },
            Ok(models) => {
                self.take_models(models.into_iter().map(|m| CachedModel { id: m.id, name: m.name }).collect());
                Test::Passed
            }
            Err(error) => Test::Failed { text: explain(self.provider, &error), details: error.message },
        };
    }
}

/// What to do about a failed test, in plain words.
fn explain(provider: ApiProvider, error: &ProbeError) -> String {
    let name = short_name(provider);
    match error.kind {
        ProbeFailure::KeyRejected => format!("{name} didn't accept this key. Check that you copied all of it and that it is still active."),
        ProbeFailure::Unreachable if provider == ApiProvider::Custom => "Nothing answered at that address. Check the address and that the server is running.".into(),
        ProbeFailure::Unreachable => format!("Couldn't reach {name}. Check your internet connection, then try again."),
        ProbeFailure::TimedOut => format!("{name} took too long to answer. Try again in a moment."),
        ProbeFailure::Other => format!("{name} answered with an error. Try again, or open the details."),
    }
}

/// Where the provider hands out keys.
fn key_page(provider: ApiProvider) -> Option<&'static str> {
    match provider {
        ApiProvider::Gemini => Some("https://aistudio.google.com/apikey"),
        ApiProvider::Anthropic => Some("https://console.anthropic.com/settings/keys"),
        ApiProvider::OpenAi => Some("https://platform.openai.com/api-keys"),
        ApiProvider::Kimi => Some("https://platform.moonshot.ai/console/api-keys"),
        ApiProvider::Custom => None,
    }
}

impl NaronApp {
    pub(super) fn api_page(&mut self, ui: &mut Ui, pal: &Palette, live: bool) {
        page_head(
            ui,
            pal,
            "Chat with an API key",
            "Chat only: the AI answers questions, but can't open your files or run commands. The provider bills you for use.",
        );
        let ctx = ui.ctx().clone();
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.api) else { return };
        setup.poll();
        let mut picked = None;
        let mut start = false;

        col(ui, 8.0, |ui| {
            field_label(ui, pal, "Provider");
            pills_row(ui, |ui| {
                for provider in ApiProvider::ALL {
                    let icon = Some(Icon::agent(provider.backend()));
                    if peer_pill(ui, pal, short_name(provider), icon, provider == setup.provider).clicked() && provider != setup.provider {
                        picked = Some(provider);
                    }
                }
            });
        });

        let provider = setup.provider;
        let custom = provider == ApiProvider::Custom;
        let mut submitted = false;
        if custom {
            col(ui, 4.0, |ui| {
                field_label(ui, pal, "Server address (OpenAI-compatible)");
                let out = input(ui, pal, live, "setup-api-url", &mut setup.draft.base_url, "https://openrouter.ai/api/v1", FieldKind::Url, true);
                if out.changed {
                    setup.edited();
                }
                submitted |= out.submitted;
            });
        }
        col(ui, 4.0, |ui| {
            field_label(ui, pal, if custom { "API key (if the server needs one)" } else { "API key" });
            // One native field per provider, so a key never shows up under another one.
            let id = format!("setup-api-key-{}", provider.id());
            let out = input(ui, pal, live, id, &mut setup.draft.api_key, "Paste your API key…", FieldKind::Secret, true);
            if out.changed {
                setup.edited();
            }
            submitted |= out.submitted;
            hint(ui, pal, "Kept encrypted on this phone and sent only to the provider.");
        });

        let testing = matches!(setup.test, Test::Running(_));
        let passed = matches!(setup.test, Test::Passed);
        let can_test = setup.can_test() && !testing;
        actions(ui, |ui| {
            let (kind, label) = match setup.test {
                Test::None => (Kind::Primary, "Test connection"),
                Test::Running(_) => (Kind::Primary, "Testing…"),
                Test::Passed => (Kind::Secondary, "Test again"),
                Test::Failed { .. } => (Kind::Primary, "Try again"),
            };
            if btn(ui, pal, kind, Size::Md, None, label, can_test).clicked() || (submitted && can_test) {
                platform::hide_keyboard();
                setup.start_test(&ctx);
            }
            if let Some(url) = key_page(provider).filter(|_| !passed)
                && btn(ui, pal, Kind::Ghost, Size::Md, Some(Icon::External), "Get a key", true).clicked()
            {
                platform::open_url(&ctx, url);
            }
        });

        match &setup.test {
            Test::Failed { text, details } => {
                notice_box(ui, pal, pal.danger, Icon::Alert, text);
                if !details.is_empty() {
                    if show_fold_pill(ui, setup.details_open, Icon::File, pal.text_muted, "Details", &[], None) {
                        setup.details_open = !setup.details_open;
                    }
                    if setup.details_open {
                        pre(ui, pal, "setup-api-details", details, 160.0, 11.0);
                    }
                }
            }
            Test::Passed => {
                notice_box(ui, pal, pal.success, Icon::Check, "Connected. Choose a model and start chatting.");
                col(ui, 4.0, |ui| {
                    field_label(ui, pal, "Model");
                    if setup.draft.cached_models.is_empty() {
                        input(ui, pal, live, "setup-api-model", &mut setup.draft.model, "The model's name on that server", FieldKind::Text, true);
                        return;
                    }
                    let options: Vec<(usize, &str)> = setup.draft.cached_models.iter().enumerate().map(|(i, m)| (i, m.name.as_str())).collect();
                    let current = setup.draft.cached_models.iter().position(|m| m.id == setup.draft.model).unwrap_or(0);
                    if let Some(i) = select(ui, pal, "setup-api-models", &options, current, &mut setup.models_open) {
                        setup.draft.model = setup.draft.cached_models[i].id.clone();
                    }
                });
                start = btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::Chat), "Start chatting", !setup.draft.model.trim().is_empty()).clicked();
            }
            Test::Running(_) => {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    fx::spinner(ui.painter(), r.center(), 16.0, pal.border_strong, pal.agent[0], fx::Fx::of(&ctx));
                    ctx.request_repaint();
                    ui.add_space(8.0);
                    hint(ui, pal, &format!("Asking {} which models this key can use…", short_name(provider)));
                });
            }
            Test::None => {}
        }

        if let Some(provider) = picked {
            platform::hide_keyboard();
            self.pick_provider(provider);
        } else if start {
            self.start_api_chat();
        }
    }

    fn pick_provider(&mut self, provider: ApiProvider) {
        let fresh = ApiSetup::new(&self.settings, provider);
        let Some(setup) = self.onboarding.as_mut() else { return };
        setup.api = fresh;
        if !setup.revisit {
            // The colours follow the choice, and it is still there after a restart.
            self.settings.agent = provider.backend();
            self.mark_dirty();
        }
    }

    /// Saves the tested key (after the provider's terms) and opens the chat.
    fn start_api_chat(&mut self) {
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.api) else { return };
        if platform::encrypt_secret(&setup.draft.api_key).is_none() {
            setup.test = Test::Failed {
                text: "This phone's secure storage isn't working, so Naron can't keep your key safely. Restart the phone, then try again.".into(),
                details: String::new(),
            };
            return;
        }
        let provider = setup.provider;
        self.api_draft = Some(setup.draft.clone());
        self.request_tos(TosSubject::Api(provider), TosAction::EnableApi { provider, open_chat: true });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models(ids: &[&str]) -> Vec<CachedModel> {
        ids.iter().map(|id| CachedModel { id: (*id).into(), name: (*id).into() }).collect()
    }

    #[test]
    fn a_chat_model_is_chosen_from_the_fetched_list() {
        let provider = ApiProvider::Anthropic;
        let mut setup = ApiSetup::new(&Settings::default(), provider);
        setup.take_models(models(&["a-speech-model", provider.default_model()]));
        assert_eq!(setup.draft.model, provider.default_model());
        assert_eq!(setup.draft.cached_models[0].id, provider.default_model(), "chat models first");
        // A model the user already chose stays, one the key can't use doesn't.
        setup.draft.model = "a-speech-model".into();
        setup.take_models(models(&["a-speech-model", provider.default_model()]));
        assert_eq!(setup.draft.model, "a-speech-model");
        setup.take_models(models(&["other"]));
        assert_eq!(setup.draft.model, "other");
    }

    #[test]
    fn editing_the_key_discards_the_last_test() {
        let mut setup = ApiSetup::new(&Settings::default(), ApiProvider::OpenAi);
        assert!(!setup.can_test());
        setup.demo(Test::Passed);
        assert!(setup.can_test() && !setup.draft.cached_models.is_empty());
        setup.edited();
        assert!(matches!(setup.test, Test::None) && setup.draft.cached_models.is_empty());
    }
}
