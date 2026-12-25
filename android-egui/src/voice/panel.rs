//! The composer while the microphone is open. It keeps the composer's own place and height, so
//! nothing on screen moves: the agent's planet with the voice travelling away from it, the words
//! as they are recognised, and Cancel, Insert and Send.

use super::wave::{self, Look, Wave};
use super::{Dictation, Then};
use crate::composer::{ghost_icon_button, send_button};
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Fx};
use crate::planet;
use crate::style::{Icon, Palette, alpha};
use crate::theme::TEXT_SM;
use egui::{Id, Rect, Sense, Ui, Vec2, pos2, vec2};
use naron_proto::Backend;

const GAP: f32 = 8.0;
/// Seconds of the entrance: the wave opens from the planet to the edges.
const OPEN: f32 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelAction {
    Cancel,
    Keep(Then),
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
pub fn show(ui: &mut Ui, pal: &Palette, content: Rect, control: f32, d: &Dictation, backend: Backend) -> Option<PanelAction> {
    let fxc = Fx::of(ui.ctx());
    let parked = fxc.none() || fxc.still;
    let open = if parked { 1.0 } else { fx::Ease::STANDARD.y((((fxc.time - d.since) as f32) / OPEN).clamp(0.0, 1.0)) };
    let row = Rect::from_min_max(pos2(content.left(), content.bottom() - control), content.max);
    let tall = content.height() >= control + 24.0;

    let square = |x: f32| Rect::from_min_size(pos2(x, row.top()), Vec2::splat(control));
    let (cancel, send) = (square(row.left()), square(row.right() - control));
    let keep = square(send.left() - GAP - control);
    let middle = Rect::from_min_max(pos2(cancel.right() + GAP, content.top()), pos2(keep.left() - GAP, content.bottom()));
    // Tall: the planet in the middle of the composer, words above it. One row: words beside it.
    let planet_size = (control * 1.25).min(56.0);
    let centre = if tall { pos2(middle.center().x, row.center().y) } else { pos2(middle.left() + planet_size / 2.0, row.center().y) };
    let level = d.wave.at(fxc.time);

    let opened = Rect::from_min_max(
        pos2(centre.x + (middle.left() - centre.x) * open, middle.top()),
        pos2(centre.x + (middle.right() - centre.x) * open, middle.bottom()),
    );
    let look = Look {
        colours: pal.agent,
        light: pal.light,
        strength: open * if d.finishing() { 0.35 } else if tall { 1.0 } else { 0.5 },
        drift: if fxc.full() && !parked { fxc.time } else { 0.0 },
    };
    // The wave stays below the words, so they keep their contrast.
    let wave_rect = if tall { Rect::from_center_size(pos2(opened.center().x, centre.y), vec2(opened.width(), control + 2.0 * GAP)) } else { opened };
    wave::paint(ui.painter(), wave_rect, centre, &d.wave, fxc.time, &look);
    fx::glow_circle(ui.painter(), centre, planet_size * 0.22, 8.0 + 18.0 * level, alpha(pal.agent[1], (0.25 + 0.6 * level) * open));
    planet::paint(ui.painter(), centre, planet_size, true, backend, pal, fxc);

    let words = if tall {
        Rect::from_min_max(content.min, pos2(content.right(), row.top() - 2.0))
    } else {
        Rect::from_min_max(pos2(centre.x + planet_size / 2.0 + GAP, content.top()), middle.max)
    };
    let (text, colour) = match (d.finishing(), d.heard.trim()) {
        (_, heard) if !heard.is_empty() => (heard, pal.text),
        (true, _) => ("One moment…", pal.text_secondary),
        _ if d.ready => ("Listening…", pal.text_secondary),
        _ => ("Opening the microphone…", pal.text_secondary),
    };
    let style = TextStyle::web(Family::Sans, Weight::W400, TEXT_SM);
    let galley = tail(ui, &style, text, colour, words.size());
    let x = if tall { words.center().x - galley.size().x / 2.0 } else { words.left() };
    let at = pos2(x, words.center().y - galley.size().y / 2.0);
    ui.painter().with_clip_rect(words.intersect(ui.clip_rect())).galley(at, galley, colour);
    let live = ui.interact(words, Id::unique("voice-words"), Sense::hover());
    live.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));

    let mut action = None;
    let quiet = |ui: &mut Ui, rect: Rect, icon: Icon, label: &str, id: &str| {
        let resp = ui.interact(rect, Id::unique(("voice", id)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        fx::fill_rrect(ui.painter(), rect, control / 2.0, fx::Fill::Solid(pal.surface));
        ghost_icon_button(ui, pal, rect, icon, 18.0, &resp);
        resp.on_hover_text(label).clicked()
    };
    if quiet(ui, cancel, Icon::Close, "Cancel dictation", "cancel") {
        action = Some(PanelAction::Cancel);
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

/// The loudspeaker in the field: whether replies are read aloud, and whether one is right now.
pub fn speaker(ui: &mut Ui, pal: &Palette, rect: Rect, on: bool, speaking: bool) -> bool {
    let resp = ui.interact(rect, Id::unique("voice-speaker"), Sense::click());
    let label = if speaking { "Stop reading aloud" } else if on { "Replies are read aloud" } else { "Replies stay silent" };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    if on || speaking {
        let fxc = Fx::of(ui.ctx());
        let beat = if speaking && fxc.full() && !fxc.still { 0.5 + 0.5 * (fxc.time * 5.0).sin() as f32 } else { 0.4 };
        if speaking {
            fx::glow_circle(ui.painter(), rect.center(), 7.0, 8.0 + 8.0 * beat, alpha(pal.agent[1], 0.25 + 0.35 * beat));
        }
        crate::style::paint_icon(ui.painter(), Icon::Speaker, rect.center(), 18.0, pal.ink);
    } else {
        ghost_icon_button(ui, pal, rect, Icon::SpeakerOff, 18.0, &resp);
    }
    resp.on_hover_text(label).clicked()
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
