//! What the keyboard adds to existing lists: a cursor row (the app's selected-line effect, so
//! no new UI and no layout change), keyboard scrolling, and folding or picking by key.

use egui::{Context, Id, Rect, Ui};

use crate::fx::{self, Fx};
use crate::style::Palette;

/// Draws a list row, lit when the keyboard is on it; `reveal` scrolls to it once.
pub(crate) fn cursor_row<R>(
    ui: &mut Ui,
    pal: &Palette,
    id: impl std::hash::Hash + std::fmt::Debug,
    on: bool,
    reveal: bool,
    row: impl FnOnce(&mut Ui) -> R,
) -> R {
    if !on {
        return row(ui);
    }
    // Painted behind the row, at the rectangle the row had last frame.
    let id = Id::unique(("keyboard-cursor", id));
    let top = ui.cursor().min;
    if let Some(size) = ui.data(|d| d.get_temp::<egui::Vec2>(id)) {
        let fx = Fx::of(ui.ctx());
        fx::selected_line::paint_selected_line(ui.painter(), Rect::from_min_size(top, size), pal, fx, None);
        fx.animate(ui.ctx());
    }
    let out = ui.scope(row);
    let size = out.response.rect.size();
    if ui.data(|d| d.get_temp::<egui::Vec2>(id)) != Some(size) {
        ui.data_mut(|d| d.insert_temp(id, size));
        ui.ctx().request_repaint();
    }
    if reveal {
        out.response.scroll_to_me(None);
    }
    out.inner
}

fn scroll_id() -> Id {
    Id::unique("keyboard-scroll")
}

/// Asks the next scroll area that calls [`scroll_here`] to move by `pages`.
pub(super) fn scroll_by(ctx: &Context, pages: f32) {
    ctx.data_mut(|d| d.insert_temp(scroll_id(), pages));
    ctx.request_repaint();
}

/// Call inside a scroll area that the keyboard scrolls.
pub(crate) fn scroll_here(ui: &mut Ui) {
    if let Some(pages) = ui.data_mut(|d| d.remove_temp::<f32>(scroll_id())) {
        let page = ui.clip_rect().height() * 0.85;
        ui.scroll_with_delta(egui::vec2(0.0, -pages * page));
    }
}

fn fold_id() -> Id {
    Id::unique("keyboard-fold")
}

/// While set, fold headers drawn take it: `Some(open)`, or `None` to toggle. `only` limits it to
/// the header with that id salt (the thinking pill); the others then ignore it.
pub(crate) fn set_fold_request(ctx: &Context, request: Option<Option<bool>>, only: Option<&'static str>) {
    ctx.data_mut(|d| match request {
        Some(r) => {
            d.insert_temp(fold_id(), (r, only));
        }
        None => {
            d.remove::<(Option<bool>, Option<&'static str>)>(fold_id());
        }
    });
}

fn requested(ctx: &Context, open: bool, id_salt: Option<&str>) -> Option<bool> {
    let (r, only) = ctx.data(|d| d.get_temp::<(Option<bool>, Option<&'static str>)>(fold_id()))?;
    (only.is_none() || only == id_salt).then(|| r.unwrap_or(!open))
}

/// The state a fold header should now have, if the keyboard asked for one of every header.
pub(crate) fn fold_request(ctx: &Context, open: bool) -> Option<bool> {
    requested(ctx, open, None)
}

/// Like [`fold_request`], for the header with this id salt (it also takes a request for it alone).
pub(crate) fn fold_request_for(ctx: &Context, open: bool, id_salt: &str) -> Option<bool> {
    requested(ctx, open, Some(id_salt))
}

/// The keyboard's row in an open menu, and whether Enter picked it this frame.
#[derive(Clone, Copy, Default)]
pub(super) struct MenuRow {
    pub row: usize,
    pub pick: bool,
}

pub(super) fn menu_id() -> Id {
    Id::unique("keyboard-menu")
}

/// A menu got new items: no row is chosen until a key moves to one.
pub(crate) fn reset_menu(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<MenuRow>(menu_id()));
}

pub(crate) fn focus_menu(ctx: &Context, row: usize) {
    ctx.data_mut(|d| d.insert_temp(menu_id(), MenuRow { row, pick: false }));
}

/// For a menu of `len` items: (the keyboard's row, picked now).
pub(crate) fn menu_row(ctx: &Context, len: usize) -> (Option<usize>, bool) {
    let Some(mut m) = ctx.data(|d| d.get_temp::<MenuRow>(menu_id())) else { return (None, false) };
    m.row = m.row.min(len.saturating_sub(1));
    let pick = std::mem::take(&mut m.pick);
    ctx.data_mut(|d| d.insert_temp(menu_id(), m));
    ((len > 0).then_some(m.row), pick && len > 0)
}
