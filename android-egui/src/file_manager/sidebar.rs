//! The sidebar's Files side (`drawer.rs`): the Files tab's folder in the navigation, with one
//! action per file. Everything else a file can do is in the Files tab or on the keyboard.

use super::{ACTION_W, CreateKind, Mode, action_button, entry_row, fx};
use crate::NaronApp;
use crate::ViewTab;
use crate::connection::Status;
use crate::fonts::{Family, TextStyle, Weight};
use crate::style::{Icon, Palette, paint_icon};
use crate::terminal::{self, KeyLook, TuiKey};
use crate::theme::{TEXT_XS, Tone};
use egui::{Rect, Sense, Ui, UiBuilder, pos2, vec2};

enum Act {
    Browse(String),
    Open(String),
    Link(String),
    Trash(String),
    Create(CreateKind, String),
}

impl NaronApp {
    /// Draws it into `rect`. True when it opened something, so a sliding sidebar closes.
    pub(crate) fn file_sidebar(&mut self, ui: &mut Ui, rect: Rect, docked: bool, pal: &Palette) -> bool {
        self.load_first_dir();
        let mut act = None;
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(rect.expand2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if self.conn.status() != Status::Connected {
                note(ui, "Connect to a bridge to see its files.", pal);
                return;
            }
            self.file_sidebar_tools(ui, pal, &mut act);
            // Docked beside the Files tab, the tab shows this row.
            if !(docked && self.active_tab == ViewTab::Files)
                && let Some((kind, name)) = self.new_item_row(ui, true, pal)
            {
                act = Some(Act::Create(kind, name));
            }
            if !self.editor.dir_error.is_empty() {
                ui.label(egui::RichText::new(&self.editor.dir_error).size(12.0).color(pal.danger));
            }
            self.file_sidebar_rows(ui, pal, &mut act);
        });
        let Some(act) = act else { return false };
        if !matches!(act, Act::Trash(_)) {
            self.editor.confirm_trash = None;
        }
        match act {
            Act::Browse(dir) => self.browse_editor_dir(Some(&dir)),
            Act::Trash(path) => self.trash_file(path),
            Act::Create(kind, name) => self.create_entry(kind, &name),
            Act::Open(path) => {
                self.open_file_entry(&path);
                return true;
            }
            Act::Link(path) => {
                self.link_to_chat(&path, None);
                return true;
            }
        }
        false
    }

    /// Home, Up, new file and folder; then the folder's path and a refresh button.
    fn file_sidebar_tools(&mut self, ui: &mut Ui, pal: &Palette, act: &mut Option<Act>) {
        terminal::toolbar(
            ui,
            "sidebar-files",
            terminal::KEY_H,
            0.0,
            |ui| {
                if TuiKey::new("Home", KeyLook::Tone(Tone::Read)).show(ui, pal).clicked() {
                    *act = Some(Act::Browse(self.editor.home.clone().unwrap_or_else(|| "~".into())));
                }
                if let Some(parent) = &self.editor.parent
                    && TuiKey::new("Up", KeyLook::Tone(Tone::Read)).show(ui, pal).clicked()
                {
                    *act = Some(Act::Browse(parent.clone()));
                }
                for (kind, label) in [(CreateKind::File, "File"), (CreateKind::Dir, "Folder")] {
                    let on = self.editor.creating == Some(kind);
                    let look = if on { KeyLook::Agent } else { KeyLook::Tone(Tone::Edit) };
                    if TuiKey::new(label, look).icon(Icon::Plus, 12.0).show(ui, pal).clicked() {
                        self.editor.start_creating((!on).then_some(kind));
                    }
                }
            },
            |_| (),
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - ACTION_W - 4.0, 32.0), Sense::hover());
            let style = TextStyle::web(Family::Mono, Weight::W400, TEXT_XS);
            let path = crate::drawer::fit_session_path(ui, style, &self.editor.cwd, pal.text_muted, rect.width());
            ui.painter().galley(pos2(rect.left(), rect.center().y - path.size().y / 2.0), path, pal.text_muted);
            let (rect, r) = ui.allocate_exact_size(vec2(ACTION_W, 32.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Refresh files"));
            if r.hovered() {
                ui.painter().rect_filled(rect, pal.corners.control, pal.surface_hover);
            }
            paint_icon(ui.painter(), Icon::Refresh, rect.center(), 14.0, pal.text_secondary);
            if r.on_hover_text("Refresh files").clicked() && !self.editor.cwd.is_empty() {
                *act = Some(Act::Browse(self.editor.cwd.clone()));
            }
        });
    }

    fn file_sidebar_rows(&mut self, ui: &mut Ui, pal: &Palette, act: &mut Option<Act>) {
        let mine = self.key_mode() == Mode::FileSidebar;
        let cursor = self.keys.file.filter(|_| mine);
        let mut reveal = mine && std::mem::take(&mut self.keys.reveal);
        let trashing = self.editor.trash_req.is_some();
        let mut arm = None;
        let editor = &self.editor;
        egui::ScrollArea::vertical().id_salt("sidebar-file-entries").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if editor.loading_dir {
                return note(ui, "Loading…", pal);
            }
            if editor.dirs.is_empty() && editor.files.is_empty() {
                return note(ui, "Empty folder.", pal);
            }
            let entries = editor.dirs.iter().map(|d| (d, true)).chain(editor.files.iter().map(|f| (f, false)));
            for (index, (entry, is_dir)) in entries.enumerate() {
                let on = cursor == Some(index);
                let scroll = on && std::mem::take(&mut reveal);
                crate::keyboard::cursor_row(ui, pal, "sidebar-file", on, scroll, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let selected = !is_dir && editor.selected_file.as_deref() == Some(&entry.path);
                        if selected {
                            let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 44.0));
                            let fx = fx::Fx::of(ui.ctx());
                            fx::selected_line::paint_selected_line(ui.painter(), row, pal, fx, None);
                            fx.animate(ui.ctx());
                        }
                        let actions = if is_dir { 0.0 } else { ACTION_W + 2.0 };
                        let width = ui.available_width() - actions;
                        let row = ui.allocate_ui(vec2(width, 44.0), |ui| {
                            ui.set_width(width);
                            entry_row(ui, pal, entry, is_dir, selected)
                        });
                        if row.inner.clicked() {
                            let path = entry.path.clone();
                            *act = Some(if is_dir { Act::Browse(path) } else { Act::Open(path) });
                        }
                        if is_dir {
                            return;
                        }
                        // Del on a keyboard arms the row; Del again or its check moves the file.
                        if editor.confirm_trash.as_deref() == Some(&entry.path) {
                            let tip = format!("Confirm moving {} to Trash", entry.name);
                            if action_button(ui, pal, Icon::Check, &tip, pal.danger, !trashing) {
                                arm = Some(Act::Trash(entry.path.clone()));
                            }
                        } else {
                            let tip = format!("Link {} to chat", entry.name);
                            if action_button(ui, pal, Icon::Send, &tip, pal.text_secondary, true) {
                                arm = Some(Act::Link(entry.path.clone()));
                            }
                        }
                    });
                });
            }
        });
        if arm.is_some() {
            *act = arm;
        }
    }
}

fn note(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.label(egui::RichText::new(text).size(12.0).color(pal.text_muted));
}
