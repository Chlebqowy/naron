//! Settings > Agents tab: default agent, effort (global and per-model), per-agent startup modes,
//! remembered last mode toggle, default models per agent, and local Ollama server address.
//! Ported from Acrux's `src/ui/menus/settings/agents.rs`.

use super::{
    SettingsSheet, checkbox_row, field, hint, input, input_multiline, peer_pill, pills_row,
    section, section_head,
};
use crate::NaronApp;
use crate::composer::{fallback_models_for, modes_for};
use crate::style::{Icon, Palette};
use crate::text_field::FieldKind;
use crate::theme::Tone;
use egui::Ui;
use naron_proto::Backend;

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const INHERIT: &str = "Use default";

impl NaronApp {
    pub(super) fn agents_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        let live = s.fields_live;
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

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Spark,
                "New sessions",
                Some("What a new session starts with"),
            );
            field(ui, pal, &[("Default agent", false)], |ui| {
                pills_row(ui, |ui| {
                    for b in Backend::ALL {
                        let selected = s.default_agent == b;
                        if peer_pill(ui, pal, crate::agent_short(b), Some(Icon::agent(b)), selected)
                            .clicked()
                            && !selected
                        {
                            s.default_agent = b;
                        }
                    }
                });
            });
            let mut persist = s.agents.persist_mode;
            if checkbox_row(ui, pal, &mut persist, "Remember the last agent mode", true, true) {
                s.agents.persist_mode = persist;
            }
            field(ui, pal, &[("Default effort", false)], |ui| {
                pills_row(ui, |ui| {
                    for effort in EFFORTS {
                        let selected = s.agents.default_effort.eq_ignore_ascii_case(effort);
                        if peer_pill(ui, pal, effort, None, selected).clicked() && !selected {
                            s.agents.default_effort = effort.to_owned();
                        }
                    }
                });
            });
            let active_model = self.composer.selected_model(self.settings.agent, None).to_owned();
            if !active_model.is_empty() {
                let label = format!("Effort for {active_model}");
                field(ui, pal, &[(&label, false)], |ui| {
                    let cur = s
                        .agents
                        .model_efforts
                        .get(&active_model)
                        .cloned()
                        .unwrap_or_default();
                    pills_row(ui, |ui| {
                        let is_inherit = cur.is_empty();
                        if peer_pill(ui, pal, INHERIT, None, is_inherit).clicked() && !is_inherit {
                            s.agents.model_efforts.remove(&active_model);
                        }
                        for effort in EFFORTS {
                            let selected = cur.eq_ignore_ascii_case(effort);
                            if peer_pill(ui, pal, effort, None, selected).clicked() && !selected {
                                s.agents
                                    .model_efforts
                                    .insert(active_model.clone(), effort.to_owned());
                            }
                        }
                    });
                });
            }
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Read,
                Icon::Chat,
                "Prompt overlay",
                Some("Instructions for new chats"),
            );
            checkbox_row(ui, pal, &mut s.agents.runtime_note, "Include app runtime instructions", true, true);
            field(ui, pal, &[("Custom instructions", false)], |ui| {
                input_multiline(ui, pal, live, "agent-custom-instructions",
                    &mut s.agents.custom_instructions, "Optional first-turn instructions", 3);
            });
            let custom = s.agents.custom_instructions.trim();
            let runtime = if s.agents.runtime_note { "App instructions where supported" } else { "" };
            let title = if s.agents.auto_title { naron_core::title::build_instruction(&s.agents.title_prompt) } else { String::new() };
            let preview = [runtime, &title, custom, "Your message"].into_iter()
                .filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
            hint(ui, pal, &format!("Preview for a new unnamed chat\n{preview}"));
            if !s.agents.runtime_note || !s.agents.custom_instructions.is_empty() {
                pills_row(ui, |ui| {
                    if peer_pill(ui, pal, "Reset overlay", None, false).clicked() {
                        s.agents.runtime_note = true;
                        s.agents.custom_instructions.clear();
                    }
                });
            }
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Read,
                Icon::Chat,
                "Conversation titles",
                Some("Let the model name new chats on the first reply"),
            );
            let mut auto_title = s.agents.auto_title;
            if checkbox_row(ui, pal, &mut auto_title, "Generate conversation titles", true, true) {
                s.agents.auto_title = auto_title;
            }
            if s.agents.auto_title {
                field(ui, pal, &[("Title prompt", false)], |ui| {
                    input_multiline(
                        ui,
                        pal,
                        live,
                        "agent-title-prompt",
                        &mut s.agents.title_prompt,
                        naron_core::title::DEFAULT_TITLE_PROMPT,
                        3,
                    );
                    let customized = !naron_core::title::normalize_prompt_for_storage(
                        &s.agents.title_prompt,
                    )
                    .is_empty();
                    if customized {
                        pills_row(ui, |ui| {
                            if peer_pill(ui, pal, "Reset default", None, false).clicked() {
                                s.agents.title_prompt =
                                    naron_core::title::DEFAULT_TITLE_PROMPT.to_owned();
                            }
                        });
                    }
                    hint(
                        ui,
                        pal,
                        "Sent on the first turn of an unnamed chat. Leave blank or reset for a short title in your language.",
                    );
                });
            }
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Spark,
                "Default modes",
                Some("Choose how each agent starts new sessions"),
            );
            for b in Backend::ALL {
                let key = b.as_str();
                let current = s.agents.startup_modes.get(key).cloned().unwrap_or_default();
                field(ui, pal, &[(crate::agent_short(b), false)], |ui| {
                    pills_row(ui, |ui| {
                        let usual = current.is_empty();
                        if peer_pill(ui, pal, "Use usual mode", None, usual).clicked() && !usual {
                            s.agents.startup_modes.remove(key);
                        }
                        for mode in modes_for(b) {
                            let selected = current == mode.id;
                            if peer_pill(ui, pal, mode.id, None, selected).clicked() && !selected {
                                s.agents.startup_modes.insert(key.to_owned(), mode.id.to_owned());
                            }
                        }
                    });
                });
            }
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Read,
                Icon::Bolt,
                "Default models",
                Some("Blank keeps the agent's own choice"),
            );
            for b in Backend::ALL {
                let key = b.as_str().to_owned();
                let entry = s.agents.default_models.entry(key.clone()).or_default();
                let id = format!("agent-default-model-{key}");
                field(ui, pal, &[(crate::agent_short(b), false)], |ui| {
                    input(ui, pal, live, &id, entry, "Agent default", FieldKind::Code, true);
                    let live_models = self.conn.models_for(b, None);
                    let picks: Vec<String> = if !live_models.is_empty() {
                        live_models.iter().take(4).map(|m| m.id.clone()).collect()
                    } else {
                        fallback_models_for(b)
                            .iter()
                            .take(4)
                            .map(|m| m.id.to_owned())
                            .collect()
                    };
                    if !picks.is_empty() {
                        pills_row(ui, |ui| {
                            for pick in &picks {
                                let selected = entry.trim() == pick;
                                if peer_pill(ui, pal, pick, None, selected).clicked() {
                                    if selected {
                                        entry.clear();
                                    } else {
                                        *entry = pick.clone();
                                    }
                                }
                            }
                        });
                    }
                });
            }
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Search,
                Icon::Cpu,
                "Local LLM",
                Some("Ollama or a compatible server on PC"),
            );
            field(ui, pal, &[("Server address", false)], |ui| {
                input(
                    ui,
                    pal,
                    live,
                    "agent-ollama-url",
                    &mut s.agents.ollama_url,
                    "http://127.0.0.1:11434",
                    FieldKind::Url,
                    true,
                );
                hint(
                    ui,
                    pal,
                    "Saved for local LLM sessions on a PC bridge. Running sessions keep their current address.",
                );
            });
        });
        super::budgets::budgets_section(ui, pal, live, &mut s.agents);
    }
}
