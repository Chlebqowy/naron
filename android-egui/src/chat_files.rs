//! File-list folding and file rows in the conversation transcript.

use super::{FileOpenMode, FileOpenRequest};
use crate::chat_fold::{self, FilesFoldMode};
use crate::fonts::{Family, TextStyle, Weight};
use crate::style::Palette;
use crate::theme::{self, TEXT_XS};
use egui::{CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};
use naron_core::files::FileTouch;

/// Collapsible files modified/touched section for an assistant message.
pub(super) fn files_block(
    ui: &mut Ui,
    pal: &Palette,
    touched: &[FileTouch],
    default_mode: FilesFoldMode,
) -> Option<FileOpenRequest> {
    let summary = chat_fold::summarize_files(touched);
    let mode = chat_fold::show_files_fold_header(ui, pal, &summary, default_mode);

    let mut open_file = None;
    if mode.is_open(default_mode, &summary) && !mode.shows_any(&summary) {
        ui.label(egui::RichText::new("No changed files").color(pal.text_muted));
    }
    if mode.shows_any(&summary) {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            for f in touched.iter().filter(|f| mode.shows_file(f)) {
                if let Some(req) = file_row(ui, pal, f) {
                    open_file = Some(req);
                }
            }
        });
    }
    open_file
}

pub(crate) fn file_row(ui: &mut Ui, pal: &Palette, file: &FileTouch) -> Option<FileOpenRequest> {
    let (badge_bg, badge_fg) = match file.action {
        "Written" => (pal.success_tint, pal.success),
        "Edited" | "Changed" => (pal.warning_tint, pal.warning),
        _ => (pal.info_tint, pal.info),
    };
    let badge = TextStyle::web(Family::Sans, Weight::W600, 11.0).galley(ui, file.action, badge_fg);
    let name = TextStyle::web(Family::Mono, Weight::W600, TEXT_XS).galley(ui, &file.name, crate::editor::filename(&file.name, pal).unwrap_or(pal.text));
    let path = TextStyle::web(Family::Mono, Weight::W400, 11.0).galley(ui, &file.path, pal.text_muted);
    let diff_style = TextStyle::web(Family::Mono, Weight::W600, 11.0);
    let counts = [
        (file.added > 0).then(|| (diff_style.galley(ui, &format!("+{}", file.added), pal.success), pal.success)),
        (file.removed > 0).then(|| (diff_style.galley(ui, &format!("-{}", file.removed), pal.danger), pal.danger)),
    ];
    let counts_width: f32 = counts.iter().flatten().map(|(galley, _)| galley.size().x + 5.0).sum();
    let edit = TextStyle::web(Family::Mono, Weight::W600, TEXT_XS).galley(ui, "Edit", pal.ink);

    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let row = outer.shrink(1.0);
    let edit_width = (edit.size().x + 16.0).max(54.0).min(row.width());
    let edit_rect = Rect::from_min_max(pos2(row.right() - edit_width, row.top()), row.max);
    let badge_width = badge.size().x + 14.0;
    let badge_height = badge.size().y + 4.0;
    let badge_rect = Rect::from_min_size(
        pos2(row.left() + 10.0, row.center().y - badge_height / 2.0),
        vec2(badge_width, badge_height),
    );
    let text_left = (badge_rect.right() + 8.0).min(edit_rect.left());
    let available = (edit_rect.left() - text_left - 8.0).max(0.0);
    let counts_width = counts_width.min(available / 2.0);
    let text_width = (available - counts_width).max(0.0);
    let text_rect = Rect::from_min_size(pos2(text_left, row.top()), vec2(text_width, row.height()));
    let left_rect = Rect::from_min_max(row.min, pos2(text_left, row.bottom()));
    let counts_rect = Rect::from_min_max(pos2(text_rect.right(), row.top()), pos2(edit_rect.left(), row.bottom()));

    let open = |rect, id| ui.interact(rect, ui.scope_id().with((id, &file.path)), Sense::click());
    let badge_resp = open(left_rect, "file-badge");
    let counts_resp = open(counts_rect, "file-counts");
    let edit_resp = open(edit_rect, "file-edit");
    edit_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Edit"));
    let paint = ui.painter();
    paint.rect(outer, pal.corners.control, pal.surface, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
    let r = (pal.corners.control - 1.0) as u8;
    let open_rect = Rect::from_min_max(row.min, pos2(edit_rect.left(), row.bottom()));
    if badge_resp.hovered() || counts_resp.hovered() || ui.rect_contains_pointer(text_rect) {
        paint.rect_filled(open_rect, CornerRadius { nw: r, sw: r, ne: 0, se: 0 }, pal.surface_raised);
    }
    let badge_paint = paint.with_clip_rect(paint.clip_rect().intersect(left_rect));
    badge_paint.rect_filled(badge_rect, badge_height / 2.0, badge_bg);
    badge_paint.galley(badge_rect.center() - badge.size() / 2.0, badge, badge_fg);

    let name_height = name.size().y;
    let top_y = row.center().y - (name_height + path.size().y + 1.0) / 2.0;
    let mut count_x = counts_rect.left() + 5.0;
    let count_paint = paint.with_clip_rect(paint.clip_rect().intersect(counts_rect));
    for (count, color) in counts.into_iter().flatten() {
        let size = count.size();
        count_paint.galley(pos2(count_x, top_y + (name_height - size.y) / 2.0), count, color);
        count_x += size.x + 5.0;
    }
    let edit_bg = if edit_resp.hovered() { pal.surface_hover } else { theme::mix(pal.agent[1], 0.14, pal.surface) };
    paint.rect_filled(edit_rect, CornerRadius { nw: 0, sw: 0, ne: r, se: r }, edit_bg);
    paint.vline(edit_rect.left(), edit_rect.y_range(), Stroke::new(1.0, pal.line()));
    paint.galley(edit_rect.center() - edit.size() / 2.0, edit, pal.ink);

    let text_clicked = text_width > 0.0 && {
        let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
        text_ui.set_clip_rect(text_ui.clip_rect().intersect(text_rect));
        egui::ScrollArea::horizontal()
            .id_salt(("file-name-scroll", &file.path))
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, true])
            .show(&mut text_ui, |ui| {
                let content = name.size().x.max(path.size().x).max(text_width);
                let (rect, response) = ui.allocate_exact_size(vec2(content, row.height()), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &file.path));
                ui.painter().galley(pos2(rect.left(), top_y), name, pal.text);
                ui.painter().galley(pos2(rect.left(), top_y + name_height + 1.0), path, pal.text_muted);
                response.clicked()
            })
            .inner
    };

    let mode = if edit_resp.clicked() {
        FileOpenMode::Visual
    } else if badge_resp.clicked() || counts_resp.clicked() || text_clicked {
        FileOpenMode::Default
    } else {
        return None;
    };
    Some(FileOpenRequest { path: file.path.clone(), mode })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{backdrop::Agent, fonts, settings::{CustomPalette, FontMode, ThemeMode}};
    use egui::{Event, Modifiers, PointerButton, RawInput, Shape};

    #[test]
    fn dragging_file_text_leaves_the_tag_counts_and_edit_button_fixed() {
        let ctx = egui::Context::default();
        fonts::install(&ctx, FontMode::Default);
        let pal = Palette::of(ThemeMode::Dark, Agent::Claude, &CustomPalette::default());
        let file = FileTouch {
            path: "/workspace/src/conversation/internal/view/file_with_a_long_name_for_scrolling.rs".into(),
            name: "file_with_a_long_name_for_scrolling.rs".into(),
            action: "Written",
            added: 12,
            removed: 0,
        };
        let frame = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320.0, 100.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    assert!(file_row(ui, &pal, &file).is_none());
                });
            });
            output.textures_delta.clear();
            output.shapes
        };
        let start = pos2(185.0, 30.0);
        let end = pos2(128.0, 30.0);
        let press = |pos, pressed| Event::PointerButton {
            pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
        };
        // Egui measures overflow on the first frame and registers the drag target on the next.
        frame(vec![]);
        let before = frame(vec![Event::PointerMoved(start)]);
        frame(vec![press(start, true)]);
        frame(vec![Event::PointerMoved(pos2(175.0, 30.0))]);
        frame(vec![Event::PointerMoved(end)]);
        let after = frame(vec![press(end, false)]);
        let position = |shapes: &[egui::epaint::ClippedShape], label: &str| {
            shapes.iter().find_map(|clipped| match &clipped.shape {
                Shape::Text(text) if text.galley.text() == label => Some(text.pos),
                _ => None,
            }).expect("file row text")
        };
        for label in [&file.name, &file.path] {
            assert!(position(&after, label).x < position(&before, label).x);
        }
        for label in ["Written", "+12", "Edit"] {
            assert_eq!(position(&before, label), position(&after, label));
        }
    }
}
