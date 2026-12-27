//! The Issues and Pull requests modes in Naron's look: a thin layer over the widgets the rest of the
//! app uses. Acrux has the same methods over its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use egui::{Color32, Galley, Pos2, Rect, Response, Sense, Ui, pos2, vec2};
use naron_core::git_graph::FileChange;

use super::api::{FileDiff, State};
use crate::chat_select::{ChatSelection, MessageKey};
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Fx};
use crate::markdown;
use crate::style::{self, Chip, Palette, paint_icon};
use crate::terminal::{self, KeyLook, TuiKey};
use crate::text_field::FieldKind;
use crate::theme::{self, Tone, fade};
use crate::widgets::{self, InputOut};

pub use crate::editor::diff::DiffState;
pub(crate) use crate::editor::diff::embed::DiffLook;
pub use crate::style::Icon;

#[derive(Clone, Copy)]
pub enum Type {
    Title,
    Strong,
    Body,
    Small,
    Mono,
}

impl Type {
    fn style(self) -> TextStyle {
        match self {
            Self::Title => TextStyle::web(Family::Display, Weight::W700, 18.0).line_height(1.3),
            Self::Strong => TextStyle::web(Family::Sans, Weight::W600, 13.0).line_height(1.4),
            Self::Body => TextStyle::web(Family::Sans, Weight::W400, 13.0).line_height(1.45),
            Self::Small => TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_XS).line_height(1.4),
            Self::Mono => TextStyle::web(Family::Mono, Weight::W500, theme::TEXT_XS).line_height(1.4),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Hue {
    Primary,
    Read,
    Edit,
    Search,
    Other,
}

/// Parsed Markdown and the text selection in it, kept between frames.
#[derive(Default)]
pub struct Pages {
    parsed: HashMap<u64, (bool, Vec<markdown::Block>)>,
    pub selection: ChatSelection,
}

pub(crate) struct Kit<'a> {
    pub pal: &'a Palette,
    /// Whether native text fields may show.
    pub live: bool,
    pub fx: Fx,
    pub frost: Option<fx::Frost>,
    pub font_size: f32,
    pub now: i64,
    pub pages: &'a RefCell<Pages>,
}

#[allow(clippy::misnamed_getters)] // The colour names of both apps.
impl Kit<'_> {
    pub fn primary(&self) -> Color32 {
        self.pal.text
    }
    pub fn secondary(&self) -> Color32 {
        self.pal.text_secondary
    }
    pub fn muted(&self) -> Color32 {
        self.pal.text_muted
    }
    pub fn accent(&self) -> Color32 {
        self.pal.ink
    }
    pub fn success(&self) -> Color32 {
        self.pal.success
    }
    pub fn warning(&self) -> Color32 {
        self.pal.warning
    }
    pub fn danger(&self) -> Color32 {
        self.pal.danger
    }
    pub fn border(&self) -> Color32 {
        self.pal.border
    }
    pub fn state(&self, state: State) -> Color32 {
        match state {
            State::Open => self.pal.success,
            State::Draft => self.pal.text_muted,
            State::Merged => self.pal.tone(Tone::Search),
            State::Closed => self.pal.danger,
        }
    }
    pub fn now(&self) -> i64 {
        self.now
    }

    pub fn segmented(&self, ui: &mut Ui, labels: &[&str], active: usize) -> Option<usize> {
        terminal::segmented(ui, self.pal, labels, active)
    }

    pub fn key(&self, ui: &mut Ui, label: &str, hue: Hue, icon: Option<Icon>, enabled: bool, tip: &str) -> bool {
        let look = match hue {
            Hue::Primary => KeyLook::Agent,
            Hue::Read => KeyLook::Tone(Tone::Read),
            Hue::Edit => KeyLook::Tone(Tone::Edit),
            Hue::Search => KeyLook::Tone(Tone::Search),
            Hue::Other => KeyLook::Tone(Tone::Other),
        };
        let mut key = TuiKey::new(label, look).enabled(enabled).max_width(ui.max_rect().width().min(260.0));
        if let Some(icon) = icon {
            key = key.icon(icon, 13.0);
        }
        key.show(ui, self.pal).on_hover_text(tip).clicked()
    }

    pub fn toolbar(&self, ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
        terminal::toolbar(ui, id, terminal::KEY_H, 0.0, add, |_| {});
    }

    pub fn gap(&self, ui: &mut Ui) {
        ui.add_space(terminal::toolbar_gap(ui.ctx()));
    }

    pub fn card(&self, ui: &mut Ui, tint: Option<Color32>, add: impl FnOnce(&mut Ui)) {
        style::card(ui, self.pal, tint, add);
    }

    pub fn surface(&self, ui: &Ui, rect: Rect) {
        fx::work_surface(ui.painter(), rect, self.pal, self.frost, self.fx);
    }

    pub fn empty(&self, ui: &mut Ui, text: &str) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ui.available_height().max(120.0)), Sense::hover());
        self.surface(ui, r);
        let g = Type::Body.style().galley_wrapped(ui, text, self.pal.text_muted, (r.width() - 32.0).max(80.0));
        ui.painter().galley(r.center() - g.size() * 0.5, g, self.pal.text_muted);
    }

    pub fn selected(&self, ui: &Ui, rect: Rect) {
        fx::selected_line::paint_selected_line(ui.painter(), rect, self.pal, self.fx, None);
    }

    pub fn hovered(&self, ui: &Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 6.0, fade(self.pal.agent[1], 0.08));
    }

    pub fn input(&self, ui: &mut Ui, id: &str, value: &mut String, hint: &str) -> InputOut {
        // A native field knows no clipping: only one that is fully on the page may show.
        let field = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 38.0));
        let live = self.live && ui.clip_rect().expand(1.0).contains_rect(field);
        widgets::input_h(ui, self.pal, live, id.into(), value, hint, FieldKind::Text, false, 38.0)
    }

    pub fn markdown(&self, ui: &mut Ui, source: &str, highlight: bool) {
        let mut hash = DefaultHasher::new();
        (source, highlight, self.pal.light, self.pal.text, self.pal.agent[0]).hash(&mut hash);
        let key = hash.finish();
        let pages = &mut *self.pages.borrow_mut();
        let page = pages.parsed.entry(key).or_insert_with(|| (true, markdown::parse(source, highlight, self.pal)));
        page.0 = true;
        ui.push_id(("markdown", ui.next_auto_id()), |ui| {
            ui.vertical(|ui| markdown::show(ui, self.pal, &page.1, MessageKey::Sent(key as usize), &mut pages.selection));
        });
    }

    pub fn text(&self, ui: &mut Ui, kind: Type, text: &str, colour: Color32) {
        widgets::para(ui, kind.style(), text, colour);
    }

    /// A message in the middle of the space that is left.
    pub fn centred(&self, ui: &mut Ui, text: &str) {
        let text = Type::Body.style().rich(text).color(self.pal.text_muted);
        ui.centered_and_justified(|ui| ui.add(egui::Label::new(text).wrap()));
    }

    pub fn inline(&self, ui: &mut Ui, kind: Type, text: &str, colour: Color32) {
        let g = kind.style().galley_wrapped(ui, text, colour, ui.max_rect().width());
        let (r, _) = ui.allocate_exact_size(vec2(g.size().x, g.size().y.max(terminal::KEY_H.min(24.0))), Sense::hover());
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, colour);
    }

    /// One line, cut with an ellipsis at `max`.
    pub fn galley(&self, ui: &Ui, kind: Type, text: &str, colour: Color32, max: f32) -> Arc<Galley> {
        let mut job = kind.style().job(text, colour, f32::INFINITY);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max.max(0.0));
        ui.fonts_mut(|f| f.layout_job(job))
    }

    /// A small label at `pos`; `None` when it doesn't fit before `right`. Returns its width.
    pub fn chip(&self, ui: &Ui, pos: Pos2, right: f32, text: &str, colour: Color32) -> Option<f32> {
        let g = Type::Small.style().galley(ui, text, colour);
        let size = vec2(g.size().x + 12.0, 18.0);
        if pos.x + size.x > right {
            return None;
        }
        let r = Rect::from_min_size(pos, size);
        ui.painter().rect(r, 9.0, fade(colour, 0.12), egui::Stroke::new(1.0, fade(colour, 0.35)), egui::StrokeKind::Inside);
        ui.painter().galley(r.center() - g.size() / 2.0, g, colour);
        Some(size.x)
    }

    pub fn badge(&self, ui: &mut Ui, icon: Icon, text: &str, colour: Color32) -> Response {
        let max_width = ui.max_rect().width();
        Chip { icon: Some(icon), dot: None, text, fg: colour, bg: fade(colour, 0.12), border: fade(colour, 0.35), max_width }.show(ui)
    }

    pub fn icon(&self, ui: &Ui, icon: Icon, centre: Pos2, size: f32, colour: Color32) {
        paint_icon(ui.painter(), icon, centre, size, colour);
    }

    /// A checkbox without a visible label. Returns whether it was clicked.
    pub fn tick(&self, ui: &mut Ui, on: bool, label: &str) -> bool {
        let (r, response) = ui.allocate_exact_size(vec2(28.0, terminal::KEY_H), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
        let r = Rect::from_center_size(r.center(), vec2(18.0, 18.0));
        widgets::paint_checkbox(ui.painter(), self.pal, r, on);
        response.on_hover_text("Post this finding with the review").clicked()
    }

    pub fn file(&self, ui: &Ui, rect: Rect, file: &FileDiff, open: bool) {
        let icon = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        paint_icon(ui.painter(), icon, pos2(rect.left() + 10.0, rect.center().y), 12.0, self.pal.text_muted);
        let change = FileChange {
            status: file.status.into(),
            path: file.path.clone(),
            old_path: file.old_path.clone(),
            additions: Some(file.additions as u32),
            deletions: Some(file.deletions as u32),
        };
        crate::git_chart::paint_file_row(ui, Rect::from_min_max(pos2(rect.left() + 18.0, rect.top()), rect.max), &change, false, self.pal);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn diff(&self, ui: &mut Ui, diff: &mut DiffState, path: &str, old: &str, new: &str, look: &DiffLook, card: &mut dyn FnMut(&mut Ui, u64)) -> Option<u64> {
        crate::editor::diff::embed::show(ui, diff, path, old, new, look, self.font_size, self.pal, card)
    }
}

impl Pages {
    /// Forgets the pages that weren't drawn since the last call.
    pub fn sweep(&mut self) {
        self.parsed.retain(|_, page| std::mem::take(&mut page.0));
    }
}
