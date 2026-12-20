//! Settings > Accounts > Direct APIs: configure API keys and endpoints for standalone HTTPS chat
//! without Termux, a PC bridge, or vendor CLIs.

use super::*;
use crate::settings::CachedModel;
use crate::tos::{TosAction, TosSubject};
use naron_proto::direct_api::{ApiProvider, DirectApiProbe};

impl NaronApp {
    pub(super) fn direct_api_section(
        &mut self,
        ui: &mut Ui,
        s: &mut SettingsSheet,
        pal: &Palette,
    ) {
        ui.add_space(12.0);
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Bolt,
                "Direct APIs (no CLI or bridge)",
                Some("Chat directly over HTTPS with your own API keys"),
            );
            hint(
                ui,
                pal,
                "Keys stay on this device and are never sent to a bridge. Enabling an API routes that agent's chat directly to the provider without needing Termux or installed CLIs.",
            );

            // 4-provider pill row
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for provider in ApiProvider::ALL {
                    let active = s.direct_api_tab == provider;
                    let enabled = self.settings.direct_api.entry(provider).is_ready(provider);
                    let short = short_name(provider);
                    let label = if enabled {
                        format!("{short} ●")
                    } else {
                        short.to_owned()
                    };
                    let kind = if active {
                        Kind::Primary
                    } else {
                        Kind::Secondary
                    };
                    if btn(ui, pal, kind, Size::Sm, None, &label, true).clicked() {
                        s.direct_api_tab = provider;
                    }
                }
            });

            let provider = s.direct_api_tab;
            let ctx = ui.ctx().clone();
            // Poll any in-flight model/key probe
            if let Some((probe_prov, probe)) = s.api_probe.as_ref()
                && let Some(res) = probe.poll()
            {
                let probe_prov = *probe_prov;
                s.api_probe = None;
                match res {
                    Ok(models) => {
                        let count = models.len();
                        let cached: Vec<CachedModel> = models
                            .into_iter()
                            .map(|m| CachedModel { id: m.id, name: m.name })
                            .collect();
                        let first_id = cached.first().map(|m| m.id.clone());
                        let draft = s.direct_api.entry_mut(probe_prov);
                        if draft.model.trim().is_empty()
                            && let Some(id) = first_id
                        {
                            draft.model = id;
                        }
                        draft.cached_models = cached.clone();
                        self.settings.direct_api.entry_mut(probe_prov).cached_models = cached;
                        self.mark_dirty();
                        s.api_probe_status = Some((probe_prov, Ok(count)));
                        self.toast(format!("Connected · {count} models loaded"));
                    }
                    Err(err) => {
                        self.toast(err.message.clone());
                        s.api_probe_status = Some((probe_prov, Err(err.message)));
                    }
                }
            }
            let probing = s.api_probe.as_ref().is_some_and(|(p, _)| *p == provider);
            let probe_status = s
                .api_probe_status
                .as_ref()
                .filter(|(p, _)| *p == provider)
                .map(|(_, r)| r.clone());

            let live_ready = self.settings.direct_api.entry(provider).is_ready(provider);
            let mut action_enable = false;
            let mut action_disable = false;
            let mut action_review = false;
            let mut action_probe = false;
            let mut validation_err: Option<String> = None;

            pbox(ui, pal, |ui| {
                let status_txt = if live_ready {
                    format!(
                        "{} · Active (Direct HTTPS)",
                        provider.label()
                    )
                } else {
                    format!("{} · Off (using bridge CLI)", provider.label())
                };
                line(
                    ui,
                    ts(Family::Sans, Weight::W600, 12.5),
                    &status_txt,
                    if live_ready { pal.success } else { pal.text_secondary },
                );

                let draft = s.direct_api.entry_mut(provider);
                let id_prefix = format!("direct-api-{}", provider.id());

                field_label(
                    ui,
                    pal,
                    if provider == ApiProvider::Custom {
                        "API key (optional for local servers)"
                    } else {
                        "API key"
                    },
                );
                let _ = input(
                    ui,
                    pal,
                    s.fields_live,
                    format!("{id_prefix}-key"),
                    &mut draft.api_key,
                    if provider == ApiProvider::Custom {
                        "Optional Bearer token…"
                    } else {
                        "Paste API key…"
                    },
                    FieldKind::Secret,
                    true,
                );

                field_label(
                    ui,
                    pal,
                    if provider == ApiProvider::Custom {
                        "Model ID (required)"
                    } else {
                        "Model ID (leave blank for default)"
                    },
                );
                let model_hint = if provider.default_model().is_empty() {
                    "e.g. llama3.2 or deepseek/deepseek-chat"
                } else {
                    provider.default_model()
                };
                let _ = input(
                    ui,
                    pal,
                    s.fields_live,
                    format!("{id_prefix}-model"),
                    &mut draft.model,
                    model_hint,
                    FieldKind::Text,
                    true,
                );

                field_label(
                    ui,
                    pal,
                    if provider == ApiProvider::Custom {
                        "Base URL (OpenAI-compatible, required)"
                    } else {
                        "Base URL (optional override)"
                    },
                );
                let url_hint = if provider.default_base_url().is_empty() {
                    "https://openrouter.ai/api/v1 or http://127.0.0.1:11434/v1"
                } else {
                    provider.default_base_url()
                };
                let _ = input(
                    ui,
                    pal,
                    s.fields_live,
                    format!("{id_prefix}-url"),
                    &mut draft.base_url,
                    url_hint,
                    FieldKind::Url,
                    true,
                );

                let key_ok = provider == ApiProvider::Custom || !draft.api_key.trim().is_empty();
                let url_val = draft.effective_base_url(provider);
                let model_val = draft.effective_model(provider);
                let url_ok = !url_val.is_empty();
                let model_ok = !model_val.is_empty();
                let can_enable = key_ok && url_ok && model_ok;

                let can_probe = key_ok && url_ok && !probing;
                actions(ui, |ui| {
                    let save_label = if live_ready {
                        "Save API settings"
                    } else {
                        "Enable direct API"
                    };
                    if btn(ui, pal, Kind::Primary, Size::Sm, None, save_label, can_enable).clicked()
                    {
                        if let Err(e) = validate_api_url(&url_val) {
                            validation_err = Some(e);
                        } else {
                            action_enable = true;
                        }
                    }
                    let probe_label = if probing { "Testing…" } else { "Test & fetch models" };
                    if btn(ui, pal, Kind::Secondary, Size::Sm, Some(Icon::Refresh), probe_label, can_probe).clicked() {
                        if let Err(e) = validate_api_url(&url_val) {
                            validation_err = Some(e);
                        } else {
                            action_probe = true;
                        }
                    }
                    if live_ready
                        && btn(ui, pal, Kind::Secondary, Size::Sm, None, "Disable", true).clicked()
                    {
                        action_disable = true;
                    }
                    if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Terms", true).clicked() {
                        action_review = true;
                    }
                });

                if let Some(status) = &probe_status {
                    match status {
                        Ok(n) => line(
                            ui,
                            ts(Family::Sans, Weight::W500, 11.5),
                            &format!("Connected · {n} models available in the chat model picker"),
                            pal.success,
                        ),
                        Err(err) => line(
                            ui,
                            ts(Family::Sans, Weight::W500, 11.5),
                            err,
                            pal.danger,
                        ),
                    };
                }

                // Quick-pick pills for the first few fetched models
                if !draft.cached_models.is_empty() {
                    let picked: Vec<(String, String)> = draft
                        .cached_models
                        .iter()
                        .take(8)
                        .map(|m| (m.id.clone(), m.name.clone()))
                        .collect();
                    let cur = draft.effective_model(provider);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for (id, label) in picked {
                            let selected = cur == id;
                            let k = if selected { Kind::Primary } else { Kind::Ghost };
                            if btn(ui, pal, k, Size::Sm, None, &label, true).clicked() {
                                draft.model = id;
                            }
                        }
                    });
                }
            });

            if let Some(err) = validation_err {
                self.toast(err);
            } else if action_probe {
                let draft = s.direct_api.entry(provider);
                let key = draft.api_key.clone();
                let url = draft.effective_base_url(provider);
                let wake = ctx.clone();
                s.api_probe_status = None;
                s.api_probe = Some((provider, DirectApiProbe::start(provider, key, url, move || wake.request_repaint())));
            } else if action_enable {
                self.api_draft = Some(s.direct_api.entry(provider).clone());
                self.request_tos(TosSubject::Api(provider), TosAction::EnableApi { provider, open_chat: false });
            } else if action_disable {
                let draft = s.direct_api.entry_mut(provider);
                draft.enabled = false;
                self.settings.direct_api.entry_mut(provider).enabled = false;
                self.mark_dirty();
                self.toast(format!("Disabled {}", provider.label()));
            } else if action_review {
                self.request_tos(TosSubject::Api(provider), TosAction::ReviewOnly);
            }
        });
    }
}

pub(crate) fn short_name(provider: ApiProvider) -> &'static str {
    match provider {
        ApiProvider::Gemini => "Gemini",
        ApiProvider::Anthropic => "Anthropic",
        ApiProvider::OpenAi => "OpenAI",
        ApiProvider::Kimi => "Kimi",
        ApiProvider::Custom => "Custom",
    }
}

pub(crate) fn validate_api_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.starts_with("https://") {
        return Ok(());
    }
    if let Some(rest) = trimmed.strip_prefix("http://") {
        let host = rest.split(['/', ':']).next().unwrap_or("");
        if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]" {
            return Ok(());
        }
        return Err("Remote API URLs must use https://".into());
    }
    Err("API URL must start with https:// (or http:// for localhost)".into())
}
