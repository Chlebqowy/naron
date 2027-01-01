//! Search over Settings: compact field in the sheet header; while it has text, the sheet body
//! lists matching settings and picking one jumps straight to its tab. `/` or `Ctrl+F` focuses it
//! on a hardware keyboard, and Enter jumps to the first match.

use super::SettingsTab;
use crate::style::{Icon, Palette, field_box, paint_icon};
use crate::text_field::{FieldKind, TextFieldOptions, text_field};
use egui::{Key, Modifiers, Rect, Ui, UiBuilder, pos2, vec2};

/// `(tab, setting label, extra search keywords)`. Keep updated when adding settings.
const INDEX: &[(SettingsTab, &str, &str)] = &[
    (SettingsTab::Accounts, "Agent accounts (Sign in & Install)", "login auth claude codex agy antigravity kimi install update"),
    (SettingsTab::Accounts, "Direct APIs (no CLI or bridge)", "api key gemini anthropic openai kimi custom https models"),
    (SettingsTab::Agents, "Car (Enable car mode)", "drive hands-free android auto agent model effort"),
    (SettingsTab::Agents, "New sessions (Default agent & effort)", "startup default agent effort model remember last mode persist"),
    (SettingsTab::Agents, "Conversation titles", "auto generate title prompt name chat rename model"),
    (SettingsTab::Agents, "Default modes", "startup mode auto manual accept-edits plan suggest full-auto"),
    (SettingsTab::Agents, "Default models", "model agy claude codex kimi local"),
    (SettingsTab::Agents, "Local LLM (Ollama server)", "ollama url address local"),
    (SettingsTab::Bridges, "Where agents run", "phone termux pc bridge target"),
    (SettingsTab::Bridges, "Guided setup", "onboarding welcome first time start wizard connect computer phone api key"),
    (SettingsTab::Bridges, "Peers & Quick pair", "pair qr link token url workspace address hide"),
    (SettingsTab::Bridges, "Share this device (LAN)", "lan host qr forget phones revoke"),
    (SettingsTab::Bridges, "Termux controls", "restart setup battery developer options"),
    (SettingsTab::Bridges, "Claude Remote Control", "rc remote control claude.ai"),
    (SettingsTab::Editor, "Terminal editor", "micro nano nvim vim visual editor command"),
    (SettingsTab::Keys, "Hardware keyboard shortcuts", "keys bindings keymap chords remap"),
    (SettingsTab::Look, "Color theme", "colour dark black hole starlight aurora slate laptop paper custom"),
    (SettingsTab::Look, "Your themes", "custom new add rename theme fork"),
    (SettingsTab::Look, "Custom colours & Agent schemes", "hex palette background surface accent text"),
    (SettingsTab::Look, "Agent colours", "colours follow active agent"),
    (SettingsTab::Look, "Quick accent override", "gold cyan ember violet emerald rust cobalt ramp"),
    (SettingsTab::Look, "App icon", "launcher icon android claude agy codex kimi local"),
    (SettingsTab::Look, "Font", "typography naron geometric mono system space grotesk jetbrains inter"),
    (SettingsTab::Look, "Effects", "full fast none flat blur animation performance"),
    (SettingsTab::Look, "Snow", "snow snowfall winter christmas"),
    (SettingsTab::Look, "Shapes, surfaces & backdrop", "corners sharp crisp rounded soft glass solid framed borders 1px 2px 3px sky vivid subtle mesh flat scale zoom"),
    (SettingsTab::Look, "Speech bubble", "message prompt chat user bubble shape style alignment right left full colour color swatches hex"),
    (SettingsTab::Look, "Termux appearance (rice)", "starship blesh fastfetch nerd font restore backup"),
    (SettingsTab::ConversationUi, "Skills & tools used", "conversation chat tools collapsed expanded"),
    (SettingsTab::ConversationUi, "Sub-agents", "conversation chat subagent active idle finished collapsed"),
    (SettingsTab::ConversationUi, "File list", "conversation chat files changed only fold collapsed expanded"),
    (SettingsTab::ConversationUi, "Background notifications", "notify alerts android permission finished approval question"),
    (SettingsTab::Sync, "Cloud conversations", "git repo repository location branch auto push save"),
    (SettingsTab::Sync, "Config sync", "agent setup base claude gemini codex pull apply push commit merge branch"),
    (SettingsTab::Sync, "Naron config in Git", "app config settings theme palette shortcuts backup upload download branch"),
    (SettingsTab::About, "Report an issue", "github email bug tracker feedback feature request idea suggestion"),
    (SettingsTab::About, "Diagnostics & Logs", "event terminal crash log record"),
    (SettingsTab::About, "System & Versions", "version app bridge termux micro fps cli refresh"),
    (SettingsTab::About, "Acrux on desktop", "desktop pc app"),
];

pub(super) fn matches(query: &str) -> Vec<(SettingsTab, &'static str)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    INDEX
        .iter()
        .filter(|(tab, name, more)| {
            let text = format!("{} {name} {more}", tab.label()).to_lowercase();
            words.iter().all(|w| text.contains(w))
        })
        .map(|(tab, name, _)| (*tab, *name))
        .collect()
}

/// Compact search field rendered in `rect` of the Settings header. Returns `Some(tab)` if Enter
/// accepted the first match.
pub(super) fn header_field(
    ui: &mut Ui,
    rect: Rect,
    query: &mut String,
    fields_live: bool,
    pal: &Palette,
) -> Option<SettingsTab> {
    if rect.width() < 80.0 {
        return None;
    }
    let typing = ui
        .memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ui.ctx(), id).is_some());
    let ask_focus = ui.input_mut(|i| {
        i.consume_key(Modifiers::COMMAND, Key::F)
            || (!typing && i.consume_key(Modifiers::NONE, Key::Slash))
    });
    if ask_focus {
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
    }

    let mut picked = None;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        field_box(ui, !query.is_empty(), pal, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (icon_r, _) = ui.allocate_exact_size(vec2(14.0, 20.0), egui::Sense::hover());
                paint_icon(ui.painter(), Icon::Search, icon_r.center(), 14.0, pal.text_muted);
                if fields_live {
                    let opts = TextFieldOptions {
                        hint: "Search settings",
                        kind: FieldKind::Text,
                        multiline: false,
                        request_focus: ask_focus,
                        text_colour: pal.text,
                        hint_colour: pal.text_muted,
                        accent: pal.accent,
                        ..Default::default()
                    };
                    let out = text_field(ui, "settings-search", query, &opts);
                    if out.submitted
                        && let Some((first, _)) = matches(query).first()
                    {
                        picked = Some(*first);
                    }
                } else {
                    let label = if query.is_empty() { "Search settings" } else { query.as_str() };
                    let color = if query.is_empty() { pal.text_muted } else { pal.text };
                    ui.label(egui::RichText::new(label).size(13.0).color(color));
                }
                if !query.is_empty() {
                    let (cr, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::click());
                    paint_icon(ui.painter(), Icon::Close, pos2(cr.center().x, cr.center().y), 12.0, pal.text_muted);
                    if resp.clicked() {
                        query.clear();
                    }
                }
            });
        });
    });
    picked
}

/// Renders matching settings in place of the current tab body; returns `Some(tab)` when picked.
pub(super) fn results(ui: &mut Ui, query: &str, pal: &Palette) -> Option<SettingsTab> {
    let found = matches(query);
    let mut picked = None;
    super::section(ui, pal, |ui| {
        super::section_head(
            ui,
            pal,
            crate::theme::Tone::Search,
            Icon::Search,
            "Search results",
            Some("Tap a result to jump straight to its tab"),
        );
        if found.is_empty() {
            super::hint(ui, pal, "No setting matches.");
        } else {
            super::pills_row(ui, |ui| {
                for (tab, name) in found {
                    let label = format!("{} › {name}", tab.label());
                    if super::peer_pill(ui, pal, &label, None, false).clicked() {
                        picked = Some(tab);
                    }
                }
            });
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_settings_by_any_word() {
        assert_eq!(matches("speech bubble")[0].0, SettingsTab::Look);
        assert_eq!(matches("direct api")[0].0, SettingsTab::Accounts);
        assert!(matches("SUBAGENT").iter().any(|(tab, _)| *tab == SettingsTab::ConversationUi));
        assert!(matches("zzzzzz").is_empty());
    }
}
