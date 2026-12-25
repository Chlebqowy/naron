//! `/speech`, also behind the language in the voice panel: which language is spoken, and whether
//! the phone or the linked computer recognises and speaks. A language that isn't there yet is
//! installed when it is chosen.

use egui::{Rect, Sense, vec2};
use serde::{Deserialize, Serialize};

use super::Then;
use crate::changes_ui::{empty, section};
use crate::fonts::{Family, TextStyle, Weight};
use crate::style::{Icon, Palette, paint_icon};
use crate::{NaronApp, fx, platform, widgets};

/// What recognises and speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// The linked computer when it can, else the phone.
    #[default]
    Linked,
    Phone,
}

const ENGINES: [Engine; 2] = [Engine::Linked, Engine::Phone];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub tag: String,
    pub installed: bool,
    pub name: String,
}

/// In their own words where Naron's fonts have the letters. What the computer's model knows best; it covers every one of them without a download.
const LINKED: [(&str, &str); 24] = [
    ("ar", "Arabic"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("hi", "Hindi"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sv", "Svenska"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("zh", "Chinese"),
];

/// `Voice.kt`'s list: `tag\t0 or 1\tname` per line.
pub fn parse(text: &str) -> Vec<Language> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            Some(Language { tag: parts.next()?.to_owned(), installed: parts.next()? == "1", name: parts.next()?.to_owned() })
        })
        .collect()
}

fn primary(tag: &str) -> &str {
    match tag.split('-').next().unwrap_or(tag) {
        "cmn" => "zh",
        code => code,
    }
}

/// A language's short code and its name.
pub fn label(tag: &str) -> (String, String) {
    if tag.is_empty() {
        return ("Auto".into(), "automatic".into());
    }
    let code = primary(tag);
    let name = LINKED.iter().find(|(c, _)| *c == code).map_or(tag, |(_, name)| name);
    (code.to_uppercase(), name.to_owned())
}

#[derive(Default)]
pub struct SpeechPanel {
    pub open: bool,
    pub phone: Vec<Language>,
    pub notice: String,
    /// Dictation goes on once a language is chosen.
    resume: bool,
}

impl SpeechPanel {
    /// demo: a phone with a few languages.
    pub(crate) fn demo() -> Self {
        let language = |tag: &str, name: &str, installed| Language { tag: tag.into(), installed, name: name.into() };
        Self {
            open: true,
            phone: vec![
                language("de-DE", "Deutsch (Deutschland)", false),
                language("en-GB", "English (United Kingdom)", false),
                language("en-US", "English (United States)", true),
                language("es-ES", "Español (España)", false),
                language("fr-FR", "Français (France)", false),
                language("pl-PL", "Polski (Polska)", true),
            ],
            notice: "Installing English speech… 40%".into(),
            resume: false,
        }
    }
}

impl NaronApp {
    pub(crate) fn open_speech(&mut self) {
        self.dismiss_drawer();
        self.composer.close_popups();
        platform::hide_keyboard();
        platform::speech_languages();
        self.voice.speech.open = true;
    }

    /// From the voice panel: what was said so far is kept, and listening goes on afterwards.
    pub(crate) fn choose_language_and_resume(&mut self, ctx: &egui::Context) {
        self.end_dictation(ctx, Some(Then::Insert));
        self.open_speech();
        self.voice.speech.resume = true;
    }

    pub(crate) fn speech_modal(&mut self, ctx: &egui::Context, screen: Rect, safe: Rect, pal: &Palette) -> bool {
        let mut open = self.voice.speech.open;
        let linked = self.linked_hears();
        let offered = self.conn.has_feature("hear");
        let current = self.settings.speech_language.clone();
        let languages = if linked {
            LINKED.iter().map(|(tag, name)| Language { tag: (*tag).into(), installed: true, name: (*name).into() }).collect()
        } else {
            self.voice.speech.phone.clone()
        };
        let notice = self.voice.speech.notice.clone();
        let engine = usize::from(self.settings.speech_engine == Engine::Phone);
        let ends = usize::from(!self.settings.speech_auto_send);
        let (mut chosen, mut runs, mut sends) = (None, None, None);
        let mounted = self.popover(ctx, [screen, safe], pal, "speech", "Speech", &mut open, |ui, _| {
            section(ui, "Recognise and speak on", pal);
            runs = widgets::segmented(ui, pal, "speech-engine", &["Linked computer", "This phone"], engine);
            if engine == 0 && !offered {
                empty(ui, "No linked computer offers speech right now (it needs Acrux), so the phone does it", pal);
            } else if linked {
                empty(ui, "The computer's speech model is chosen in Acrux with /speech", pal);
            }
            ui.add_space(4.0);
            section(ui, "When you stop talking", pal);
            sends = widgets::segmented(ui, pal, "speech-end", &["Send", "Let me check it"], ends);
            ui.add_space(4.0);
            section(ui, "Language", pal);
            if !notice.is_empty() {
                empty(ui, &notice, pal);
            }
            egui::ScrollArea::vertical().id_salt("speech-languages").max_height(ui.available_height().max(120.0)).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let auto = if linked { "Whatever is spoken" } else { "The phone's language" };
                if row(ui, pal, "Automatic", auto, current.is_empty()) {
                    chosen = Some(String::new());
                }
                for language in &languages {
                    let on = language.tag == current || (linked && !current.is_empty() && primary(&current) == language.tag);
                    if row(ui, pal, &language.name, if language.installed { "" } else { "Installs when chosen" }, on) {
                        chosen = Some(language.tag.clone());
                    }
                }
                if languages.is_empty() {
                    empty(ui, "This phone's speech service doesn't list its languages", pal);
                }
            });
        });
        self.voice.speech.open = open;
        if let Some(i) = runs {
            self.settings.speech_engine = ENGINES[i];
            self.mark_dirty();
        }
        if let Some(i) = sends {
            self.settings.speech_auto_send = i == 0;
            self.mark_dirty();
        }
        if let Some(tag) = chosen {
            platform::set_speech_language(&tag, !linked);
            self.settings.speech_language = tag;
            self.mark_dirty();
            if self.voice.speech.resume {
                self.voice.speech.open = false;
            }
        }
        if !self.voice.speech.open && std::mem::take(&mut self.voice.speech.resume) {
            // After the recogniser's last words went into the message.
            self.voice.speech.resume = self.voice.dictation.is_some();
            if !self.voice.speech.resume {
                self.dictate(ctx);
            } else {
                ctx.request_repaint();
            }
        }
        mounted
    }
}

/// A language, a word about it, and a tick on the one in use. Returns whether it was tapped.
fn row(ui: &mut egui::Ui, pal: &Palette, name: &str, detail: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
    if on || resp.hovered() {
        fx::fill_rrect(ui.painter(), rect, pal.corners.control, fx::Fill::Solid(if on { pal.agent_soft } else { pal.surface_hover }));
    }
    let inner = rect.shrink2(vec2(12.0, 0.0));
    let detail = TextStyle::web(Family::Sans, Weight::W400, 12.0).galley(ui, detail, pal.text_secondary);
    let right = inner.right() - if on { 26.0 } else { 0.0 };
    let style = TextStyle::web(Family::Sans, if on { Weight::W600 } else { Weight::W400 }, 14.0);
    let galley = style.galley_ellipsized(ui, name, pal.text, right - detail.size().x - 8.0 - inner.left());
    ui.painter().galley(egui::pos2(inner.left(), rect.center().y - galley.size().y / 2.0), galley, pal.text);
    ui.painter().galley(egui::pos2(right - detail.size().x, rect.center().y - detail.size().y / 2.0), detail, pal.text_secondary);
    if on {
        paint_icon(ui.painter(), Icon::Check, egui::pos2(inner.right() - 9.0, rect.center().y), 18.0, pal.agent[1]);
    }
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_phones_languages() {
        let all = parse("en-US\t1\tEnglish (United States)\npl-PL\t0\tPolski (Polska)\nbroken");
        assert_eq!(all.len(), 2);
        assert!(all[0].installed && !all[1].installed && all[1].name == "Polski (Polska)");
    }

    #[test]
    fn labels_are_short() {
        assert_eq!(label("en-GB"), ("EN".into(), "English".into()));
        assert_eq!(label("cmn-Hans-CN"), ("ZH".into(), "Chinese".into()));
        assert_eq!(label("").0, "Auto");
    }
}
