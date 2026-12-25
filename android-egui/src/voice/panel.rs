//! The composer while the microphone is open. It keeps the composer's own place and height, so
//! nothing on screen moves: the voice as glowing silk (`wave.rs`), the words as they are recognised,
//! the language, and Cancel, Insert and Send.

use super::wave::{self, Look, Wave};
use super::{Dictation, Then};
use crate::composer::{ghost_icon_button, send_button};
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Fx};
use crate::style::{Icon, Palette, alpha};
use crate::theme::{TEXT_SM, TEXT_XS};
use egui::{Id, Rect, Sense, Ui, Vec2, pos2, vec2};

const GAP: f32 = 8.0;
const LANGUAGE: Vec2 = vec2(38.0, 28.0);
/// Seconds of the entrance: the voice opens from the middle to the edges.
const OPEN: f32 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelAction {
    Cancel,
    Keep(Then),
    /// Choose what is spoken.
    Language,
}

/// The last words of `text` that fit `width` in `rows` lines.
fn tail(ui: &Ui, style: &TextStyle, text: &str, colour: egui::Color32, size: Vec2) -> std::sync::Arc<egui::Galley> {
    let start = text.char_indices().rev().nth(180).map_or(0, |(i, _)| i);
    let mut shown = &text[start..];
    let mut cut = start > 0;
    loop {
        let line = if cut { format!("…{}", shown.trim_start()) } else { shown.to_owned() };
        let galley = style.galley_wrapped(ui, &line, colour, size.x);
        match shown.trim_start().split_once(' ') {
            Some((_, rest)) if galley.size().y > size.y => (shown, cut) = (rest, true),
            _ => return galley,
        }
    }
}

/// Paints the panel into the composer's `content`; `control` is the height of its buttons.
pub fn show(ui: &mut Ui, pal: &Palette, content: Rect, control: f32, d: &Dictation) -> Option<PanelAction> {
    let fxc = Fx::of(ui.ctx());
    let parked = fxc.none() || fxc.still;
    let open = if parked { 1.0 } else { fx::Ease::STANDARD.y((((fxc.time - d.since) as f32) / OPEN).clamp(0.0, 1.0)) };
    let row = Rect::from_min_max(pos2(content.left(), content.bottom() - control), content.max);
    let tall = content.height() >= control + 24.0;

    let square = |x: f32| Rect::from_min_size(pos2(x, row.top()), Vec2::splat(control));
    let (cancel, send) = (square(row.left()), square(row.right() - control));
    let keep = square(send.left() - GAP - control);
    let language = Rect::from_min_size(pos2(cancel.right() + GAP, row.center().y - LANGUAGE.y / 2.0), LANGUAGE);
    let middle = Rect::from_min_max(pos2(language.right() + GAP, content.top()), pos2(keep.left() - GAP, content.bottom()));
    // Tall: the words above, the voice below them. One row: the words over a dimmer voice.
    let centre = pos2(middle.center().x, if tall { row.center().y } else { middle.center().y });
    let spoken = !d.heard.trim().is_empty();
    // Tall: between the buttons, which cover it in some themes.
    let ends = if tall { middle } else { content };
    let opened = Rect::from_min_max(
        pos2(centre.x + (ends.left() - centre.x) * open, content.top()),
        pos2(centre.x + (ends.right() - centre.x) * open, content.bottom()),
    );
    let look = Look {
        colours: pal.agent,
        light: pal.light,
        strength: open * if d.finishing() { 0.35 } else if tall { 1.0 } else if spoken { 0.4 } else { 0.5 },
        drift: if fxc.full() && !parked { fxc.time } else { 0.0 },
    };
    let voice = if tall { Rect::from_min_max(pos2(opened.left(), row.top() - GAP), opened.max) } else { opened };
    wave::paint(ui.painter(), voice, pos2(centre.x, voice.center().y), &d.wave, fxc.time, &look);

    let words = if tall { Rect::from_min_max(content.min, pos2(content.right(), row.top() - 2.0)) } else { middle };
    let (text, colour) = match (d.finishing(), d.heard.trim()) {
        (_, heard) if !heard.is_empty() => (heard, pal.text),
        (true, _) => ("One moment…", pal.text_secondary),
        _ if !d.notice.is_empty() => (d.notice.as_str(), pal.text_secondary),
        _ if d.ready => ("Listening…", pal.text_secondary),
        _ => ("Opening the microphone…", pal.text_secondary),
    };
    let style = TextStyle::web(Family::Sans, Weight::W400, TEXT_SM);
    let galley = tail(ui, &style, text, colour, words.size());
    let at = pos2(words.center().x - galley.size().x / 2.0, words.center().y - galley.size().y / 2.0);
    ui.painter().with_clip_rect(words.intersect(ui.clip_rect())).galley(at, galley, colour);
    let live = ui.interact(words, Id::unique("voice-words"), Sense::hover());
    live.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));

    let mut action = None;
    let quiet = |ui: &mut Ui, rect: Rect, icon: Icon, label: &str, id: &str| {
        let resp = ui.interact(rect, Id::unique(("voice", id)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        fx::fill_rrect(ui.painter(), rect, pal.corners.pill(control), fx::Fill::Solid(pal.surface));
        ghost_icon_button(ui, pal, rect, icon, 18.0, &resp);
        resp.on_hover_text(label).clicked()
    };
    if quiet(ui, cancel, Icon::Close, "Cancel dictation", "cancel") {
        action = Some(PanelAction::Cancel);
    }
    let resp = ui.interact(language, Id::unique(("voice", "language")), Sense::click());
    let name = format!("Language: {}", d.language.1);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    fx::fill_rrect(ui.painter(), language, pal.corners.pill(LANGUAGE.y), fx::Fill::Solid(if resp.hovered() { pal.surface_hover } else { pal.surface }));
    let code = TextStyle::web(Family::Sans, Weight::W600, TEXT_XS).galley(ui, &d.language.0, pal.text_secondary);
    ui.painter().galley(language.center() - code.size() / 2.0, code, pal.text_secondary);
    if resp.on_hover_text(name).clicked() {
        action = Some(PanelAction::Language);
    }
    if quiet(ui, keep, Icon::Check, "Put the text in the message", "keep") && !d.finishing() {
        action = Some(PanelAction::Keep(Then::Insert));
    }
    if send_button(ui, pal, send, Id::unique("voice-send"), "Send what you said", false, !d.finishing()).on_hover_text("Send").clicked() {
        action = Some(PanelAction::Keep(Then::Send));
    }
    if parked { ui.ctx().request_repaint_after(std::time::Duration::from_millis(66)) } else { ui.ctx().request_repaint() }
    action
}

/// Beats behind the loudspeaker button while a reply is read.
pub fn speaking_glow(ui: &Ui, pal: &Palette, button: Rect) {
    let fxc = Fx::of(ui.ctx());
    let moving = fxc.full() && !fxc.still;
    let beat = if moving { 0.5 + 0.5 * (fxc.time * 5.0).sin() as f32 } else { 0.4 };
    fx::box_shadows(ui.painter(), button, pal.corners.pill(button.height()), &[fx::BoxShadow::new(0.0, 0.0, 6.0 + 8.0 * beat, 0.0, alpha(pal.agent[1], 0.3 + 0.4 * beat))]);
    if moving {
        ui.ctx().request_repaint();
    }
}

/// A reply being read: the wave runs quietly behind the empty field.
pub fn speaking_wave(ui: &Ui, pal: &Palette, field: Rect) {
    let fxc = Fx::of(ui.ctx());
    if !fxc.full() || fxc.still {
        return;
    }
    let look = Look { colours: pal.agent, light: pal.light, strength: 0.4, drift: fxc.time };
    wave::paint(ui.painter(), field, field.center(), &Wave::speaking(fxc.time), fxc.time, &look);
    ui.ctx().request_repaint();
}
