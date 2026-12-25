//! Files tab for browsing bridge directories, opening files and linking them in chat.

use super::{CreateKind, EditorMode, FsEntry, has_syntax_highlighting, is_previewable, leaf_name};
use crate::connection::Status;
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Fx};
use crate::keyboard::Mode;
use crate::style::{self, ButtonKind, Icon, Palette, button, field_box};
use crate::terminal::{self, KeyLook, TuiKey};
use crate::text_field::{FieldKind, TextFieldOptions, text_field};
use crate::theme::{Tone};
use crate::{NaronApp, ViewTab};
use egui::{Color32, CornerRadius, Rect, RichText, Sense, pos2, vec2};
use naron_proto::request;

#[path = "file_manager/ls_colors.rs"]
pub(crate) mod ls_colors;

impl NaronApp {
    pub(crate) fn browse_editor_dir(&mut self, target: Option<&str>) {
        if self.conn.status() != Status::Connected {
            return;
        }
        if self.conn.is_demo() {
            return; // demo
        }
        let base = self.current_cwd();
        self.editor.confirm_trash = None;
        self.editor.loading_dir = true;
        self.editor.dir_error.clear();
        self.editor.browse_req = self.conn.send(request::list_dirs(
            target,
            (!base.is_empty()).then_some(base.as_str()),
            true,
        ));
        if self.editor.browse_req.is_none() {
            self.editor.loading_dir = false;
            self.editor.dir_error = "Could not reach the bridge".into();
        }
    }

    /// Lists the session's folder the first time files are shown after connecting.
    pub(crate) fn load_first_dir(&mut self) {
        if self.conn.status() == Status::Connected && !self.editor.initialized_browser {
            self.editor.initialized_browser = true;
            let cwd = self.current_cwd();
            self.browse_editor_dir((!cwd.is_empty()).then_some(cwd.as_str()));
        }
    }

    pub(crate) fn file_manager_view(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        show_native_fields: bool,
    ) {
        self.load_first_dir();
        let mut go_dir: Option<String> = None;
        let mut open_file: Option<String> = None;
        let mut preview_file: Option<String> = None;
        let mut external_file: Option<String> = None;
        // A program, and whether to start it or only type its command.
        let mut run_file: Option<(String, bool)> = None;
        let mut link_file: Option<String> = None;
        let mut trash_file: Option<String> = None;
        let mut create_req: Option<(CreateKind, String)> = None;
        let mut shell_dir: Option<String> = None;

        terminal::toolbar(
            ui,
            "files",
            terminal::KEY_H,
            0.0,
            |ui| {
                if TuiKey::new("Home", KeyLook::Tone(Tone::Read))
                    .icon(Icon::Folder, 13.0)
                    .show(ui, pal)
                    .clicked()
                {
                    go_dir = Some(self.editor.home.clone().unwrap_or_else(|| "~".into()));
                }
                if let Some(parent) = &self.editor.parent
                    && TuiKey::new("Up", KeyLook::Tone(Tone::Read))
                        .show(ui, pal)
                        .clicked()
                {
                    go_dir = Some(parent.clone());
                }
                for (kind, label) in [(CreateKind::File, "File"), (CreateKind::Dir, "Folder")] {
                    let selected = self.editor.creating == Some(kind);
                    let look = if selected {
                        KeyLook::Agent
                    } else {
                        KeyLook::Tone(Tone::Edit)
                    };
                    if TuiKey::new(label, look)
                        .icon(Icon::Plus, 12.0)
                        .show(ui, pal)
                        .clicked()
                    {
                        self.editor.start_creating((!selected).then_some(kind));
                    }
                }
                if !self.editor.cwd.is_empty()
                    && TuiKey::new("Shell", KeyLook::Tone(Tone::Read))
                        .icon(Icon::Terminal, 13.0)
                        .show(ui, pal)
                        .on_hover_text("Open a shell in this folder")
                        .clicked()
                {
                    shell_dir = Some(self.editor.cwd.clone());
                }
                for path in self.settings.recent_files.iter().take(3) {
                    let selected = self.editor.selected_file.as_deref() == Some(path.as_str());
                    let look = if selected {
                        KeyLook::Agent
                    } else {
                        KeyLook::Tone(Tone::Read)
                    };
                    if TuiKey::new(leaf_name(path), look)
                        .filename_color((!selected).then(|| ls_colors::filename(leaf_name(path), pal)).flatten())
                        .icon(Icon::File, 12.0)
                        .max_width(145.0)
                        .show(ui, pal)
                        .on_hover_text(path)
                        .clicked()
                    {
                        if is_previewable(path) {
                            preview_file = Some(path.clone());
                        } else {
                            open_file = Some(path.clone());
                        }
                    }
                }
            },
            |_| (),
        );

        let compact = crate::layout::is_compact(ui.ctx());
        ui.add_space(terminal::toolbar_gap(ui.ctx()));

        let surface = ui.available_rect_before_wrap();
        let fx = Fx::of(ui.ctx());
        fx::work_surface(ui.painter(), surface, pal, self.backdrop.frost(), fx);
        egui::Frame::new()
            .inner_margin(if compact {
                egui::Margin::symmetric(10, 6)
            } else {
                egui::Margin::same(10)
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = if compact { vec2(8.0, 4.0) } else { vec2(8.0, 8.0) };
                // Path bar + Go
                ui.horizontal(|ui| {
                    let avail = (ui.available_width() - 56.0).max(80.0);
                    if show_native_fields {
                        let opts = TextFieldOptions {
                            hint: "~/projects",
                            kind: FieldKind::Url,
                            accent: pal.agent[1],
                            font_size: 13.0,
                            ..Default::default()
                        };
                        let out = ui
                            .allocate_ui_with_layout(
                                vec2(avail, 34.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    field_box(ui, false, pal, |ui| {
                                        text_field(
                                            ui,
                                            "files-path",
                                            &mut self.editor.path_input,
                                            &opts,
                                        )
                                    })
                                },
                            )
                            .inner;
                        if out.submitted {
                            go_dir = Some(self.editor.path_input.trim().to_owned());
                        }
                    } else {
                        let _ = ui.allocate_exact_size(vec2(avail, 34.0), Sense::hover());
                    }
                    if button(
                        ui,
                        ButtonKind::Secondary,
                        None,
                        "Go",
                        pal,
                        !self.editor.loading_dir,
                    )
                    .clicked()
                    {
                        go_dir = Some(self.editor.path_input.trim().to_owned());
                    }
                });

                create_req = self.new_item_row(ui, show_native_fields, pal);

                if !self.editor.dir_error.is_empty() {
                    ui.label(
                        RichText::new(&self.editor.dir_error)
                            .size(12.0)
                            .color(pal.danger),
                    );
                }

                egui::ScrollArea::vertical()
                    .id_salt("file-manager-entries")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if self.editor.loading_dir {
                            let g = TextStyle::web(Family::Sans, Weight::W400, 12.0).galley(
                                ui,
                                "Loading…",
                                pal.text_muted,
                            );
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 32.0),
                                Sense::hover(),
                            );
                            ui.painter().galley(
                                pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0),
                                g,
                                pal.text_muted,
                            );
                            return;
                        }
                        if self.editor.dirs.is_empty() && self.editor.files.is_empty() {
                            let g = TextStyle::web(Family::Sans, Weight::W400, 12.0).galley(
                                ui,
                                "Empty folder.",
                                pal.text_muted,
                            );
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 32.0),
                                Sense::hover(),
                            );
                            ui.painter().galley(
                                pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0),
                                g,
                                pal.text_muted,
                            );
                            return;
                        }
                        // The sidebar's files have the cursor while it has the keyboard.
                        let mine = self.key_mode() == Mode::Files;
                        let cursor = self.keys.file.filter(|_| mine);
                        let mut reveal = mine && std::mem::take(&mut self.keys.reveal);
                        for (index, d) in self.editor.dirs.iter().enumerate() {
                            let on = cursor == Some(index);
                            let scroll = on && std::mem::take(&mut reveal);
                            crate::keyboard::cursor_row(ui, pal, "file", on, scroll, |ui| ui.push_id(&d.path, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    let width = ui.available_width() - ACTION_W - ui.spacing().item_spacing.x;
                                    ui.allocate_ui(vec2(width, 44.0), |ui| {
                                        ui.set_width(width);
                                        if entry_row(ui, pal, d, true, false).clicked() {
                                            go_dir = Some(d.path.clone());
                                        }
                                    });
                                    let tip = format!("Open a shell in {}", d.name);
                                    if action_button(ui, pal, Icon::Terminal, &tip, pal.text_secondary, true) {
                                        shell_dir = Some(d.path.clone());
                                    }
                                });
                            }));
                        }
                        let dirs = self.editor.dirs.len();
                        for (index, f) in self.editor.files.iter().enumerate() {
                            let on = cursor == Some(dirs + index);
                            let scroll = on && std::mem::take(&mut reveal);
                            crate::keyboard::cursor_row(ui, pal, "file", on, scroll, |ui| ui.push_id(&f.path, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    let selected =
                                        self.editor.selected_file.as_deref() == Some(&f.path);
                                    if selected {
                                        let row = Rect::from_min_size(
                                            ui.cursor().min,
                                            vec2(ui.available_width(), 44.0),
                                        );
                                        fx::selected_line::paint_selected_line(
                                            ui.painter(),
                                            row,
                                            pal,
                                            fx,
                                            None,
                                        );
                                        fx.animate(ui.ctx());
                                    }
                                    let confirming =
                                        self.editor.confirm_trash.as_deref() == Some(&f.path);
                                    let pending = self.editor.trash_req.is_some();
                                    // Four action buttons and the gaps before each.
                                    let entry_width = ui.available_width()
                                        - 4.0 * (ACTION_W + ui.spacing().item_spacing.x);
                                    ui.allocate_ui(vec2(entry_width, 44.0), |ui| {
                                        ui.set_width(entry_width);
                                        if entry_row(ui, pal, f, false, selected)
                                            .clicked()
                                        {
                                            if is_previewable(&f.path) {
                                                preview_file = Some(f.path.clone());
                                            } else if has_syntax_highlighting(&f.path) {
                                                open_file = Some(f.path.clone());
                                            } else if f.program {
                                                run_file = Some((f.path.clone(), false));
                                            } else {
                                                external_file = Some(f.path.clone());
                                            }
                                        }
                                    });
                                    let plain = pal.text_secondary;
                                    // No app opens a program: it runs in the Shell tab instead.
                                    if f.program {
                                        let tip = format!("Run {} in the terminal", f.name);
                                        if action_button(ui, pal, Icon::Play, &tip, plain, true) {
                                            run_file = Some((f.path.clone(), true));
                                        }
                                    } else {
                                        let tip = format!("Open {} in default app", f.name);
                                        if action_button(ui, pal, Icon::External, &tip, plain, true) {
                                            external_file = Some(f.path.clone());
                                        }
                                    }
                                    let tip = format!("Link {} to chat", f.name);
                                    if action_button(ui, pal, Icon::Send, &tip, plain, true) {
                                        link_file = Some(f.path.clone());
                                    }
                                    let tip = format!("Edit {}", f.name);
                                    if action_button(ui, pal, Icon::Pencil, &tip, plain, true) {
                                        open_file = Some(f.path.clone());
                                    }
                                    // First tap arms (red check), second tap moves to Trash.
                                    let (icon, tint, tip) = if confirming {
                                        let tip = format!("Confirm moving {} to Trash", f.name);
                                        (Icon::Check, pal.danger, tip)
                                    } else {
                                        let tip = format!("Move {} to .naron-trash", f.name);
                                        (Icon::Trash, plain, tip)
                                    };
                                    if action_button(ui, pal, icon, &tip, tint, !pending) {
                                        if confirming {
                                            trash_file = Some(f.path.clone());
                                        } else {
                                            self.editor.confirm_trash = Some(f.path.clone());
                                        }
                                    }
                                });
                            }));
                        }
                    });
            });

        if let Some(dir) = shell_dir {
            self.editor.confirm_trash = None;
            self.open_shell_in(&dir);
        } else if let Some(path) = trash_file {
            self.trash_file(path);
        } else if let Some((path, start)) = run_file {
            self.editor.confirm_trash = None;
            self.run_program(&path, start);
        } else if let Some(path) = external_file {
            self.editor.confirm_trash = None;
            self.open_external_file(&path);
        } else if let Some(path) = preview_file {
            self.editor.confirm_trash = None;
            self.open_editor_tab(&path, EditorMode::Preview);
        } else if let Some(path) = link_file {
            self.editor.confirm_trash = None;
            self.link_to_chat(&path, None);
        } else if let Some(p) = open_file {
            self.editor.confirm_trash = None;
            self.open_editor_tab(&p, EditorMode::Visual);
        } else if let Some((kind, name)) = create_req {
            self.create_entry(kind, &name);
        } else if let Some(dir) = go_dir {
            self.browse_editor_dir(if dir.is_empty() {
                None
            } else {
                Some(dir.as_str())
            });
        }
    }

    /// The name field of the file or folder being created; the new item once confirmed.
    fn new_item_row(&mut self, ui: &mut egui::Ui, native_field: bool, pal: &Palette) -> Option<(CreateKind, String)> {
        let kind = self.editor.creating?;
        let mut create = None;
        ui.horizontal(|ui| {
            let avail = (ui.available_width() - 134.0).max(80.0);
            let mut submit = false;
            if native_field {
                let opts = TextFieldOptions {
                    hint: if kind == CreateKind::File { "New file name" } else { "New folder name" },
                    kind: FieldKind::Url,
                    accent: pal.agent[1],
                    font_size: 13.0,
                    request_focus: std::mem::take(&mut self.editor.focus_new_name),
                    ..Default::default()
                };
                let row = egui::Layout::left_to_right(egui::Align::Center);
                let field = ui.allocate_ui_with_layout(vec2(avail, 34.0), row, |ui| {
                    field_box(ui, false, pal, |ui| text_field(ui, "files-new-item", &mut self.editor.new_name, &opts))
                });
                submit = field.inner.submitted;
            } else {
                let _ = ui.allocate_exact_size(vec2(avail, 34.0), Sense::hover());
            }
            let name = self.editor.new_name.trim();
            let can_create = !name.is_empty();
            if (button(ui, ButtonKind::Primary, None, "Create", pal, can_create).clicked() || submit) && can_create {
                create = Some((kind, name.to_owned()));
            }
            if button(ui, ButtonKind::Ghost, None, "Cancel", pal, true).clicked() {
                self.editor.creating = None;
            }
        });
        create
    }

    fn create_entry(&mut self, kind: CreateKind, name: &str) {
        let dir = if self.editor.cwd.is_empty() { &self.editor.path_input } else { &self.editor.cwd };
        let base = self.current_cwd();
        let kind = if kind == CreateKind::File { "file" } else { "dir" };
        self.editor.create_req =
            self.conn.send(request::fs_create(dir, name, kind, (!base.is_empty()).then_some(base.as_str())));
    }

    pub(crate) fn trash_file(&mut self, path: String) {
        self.editor.confirm_trash = None;
        if self.editor.open_path.as_deref() == Some(&path) {
            self.toast("Close the file in Editor before moving it to Trash");
            return;
        }
        self.editor.trash_req = self.conn.send(request::file_trash(&path)).map(|id| (id, path));
        if self.editor.trash_req.is_none() {
            self.toast("Could not reach the bridge");
        }
    }

    /// Adds a reference to a file, or to some of its lines, to the chat draft and shows it.
    pub(crate) fn link_to_chat(&mut self, path: &str, lines: Option<(usize, usize)>) {
        let reference = file_reference(path, lines);
        let mut draft = self.composer.draft.clone();
        if !draft.lines().any(|line| line == reference) {
            if !draft.is_empty() && !draft.ends_with('\n') {
                draft.push('\n');
            }
            draft.push_str(&reference);
            draft.push('\n');
        }
        self.composer.set_draft(&draft);
        self.active_tab = ViewTab::Chat;
    }

    /// What tapping a file row does.
    pub(crate) fn open_file_entry(&mut self, path: &str) {
        if is_previewable(path) {
            self.open_editor_tab(path, EditorMode::Preview);
        } else if has_syntax_highlighting(path) {
            self.open_editor_tab(path, EditorMode::Visual);
        } else if self.editor.files.iter().any(|f| f.program && f.path == path) {
            self.run_program(path, false);
        } else {
            self.open_external_file(path);
        }
    }

    pub(crate) fn browse_parent_dir(&mut self) {
        let cwd = self.editor.cwd.trim_end_matches(['/', '\\']);
        if let Some(cut) = cwd.rfind(['/', '\\']) {
            let parent = cwd[..cut.max(1)].to_owned();
            self.keys.file = Some(0);
            self.browse_editor_dir(Some(&parent));
        }
    }
}

/// How the draft points the agent at a file: `File: "/p/a.rs" (lines 12-18)`.
fn file_reference(path: &str, lines: Option<(usize, usize)>) -> String {
    let path = serde_json::Value::String(path.to_owned());
    match lines {
        None => format!("File: {path}"),
        Some((first, last)) if first == last => format!("File: {path} (line {first})"),
        Some((first, last)) => format!("File: {path} (lines {first}-{last})"),
    }
}

/// Width of one file action (icon only, full row height as the touch target).
const ACTION_W: f32 = 34.0;

/// A bare icon action on a file row; `label` is its tooltip and accessible name.
fn action_button(
    ui: &mut egui::Ui,
    pal: &Palette,
    icon: Icon,
    label: &str,
    tint: Color32,
    enabled: bool,
) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ACTION_W, 44.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(pal.corners.control as u8), pal.surface_hover);
    }
    let tint = if enabled { tint } else { tint.gamma_multiply(0.42) };
    style::paint_icon(ui.painter(), icon, rect.center(), 17.0, tint);
    resp.on_hover_text(label).clicked()
}

fn entry_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    entry: &FsEntry,
    is_dir: bool,
    selected: bool,
) -> egui::Response {
    let name = entry.name.as_str();
    ui.push_id(&entry.path, |ui| {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if !selected && (resp.hovered() || resp.is_pointer_button_down_on()) {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(pal.corners.control as u8), pal.surface_hover);
        }
        let ls = entry.style;
        let ls_fg = ls.and_then(|s| s.foreground(pal));
        let dimmed = ls.is_some_and(|s| s.dimmed);
        // Left icon
        let icon_c = pos2(rect.left() + 17.0, rect.center().y);
        let (icon, default_tint) = if is_dir {
            (Icon::Folder, pal.agent[0])
        } else {
            (Icon::File, pal.tone(Tone::Edit))
        };
        let icon_tint = ls_fg.unwrap_or(if dimmed { default_tint.gamma_multiply(0.68) } else { default_tint });
        style::paint_icon(ui.painter(), icon, icon_c, 14.0, icon_tint);

        // Show a chevron for folders.
        let mut right_edge = rect.right() - 10.0;
        if is_dir {
            style::paint_icon(
                ui.painter(),
                Icon::ChevronRight,
                pos2(right_edge - 6.0, rect.center().y),
                12.0,
                pal.text_muted,
            );
            right_edge -= 18.0;
        }

        // Entry name (`.dir-item` = pal.text for dirs, `.dir-item-file` = pal.text_secondary for files),
        // overridden by the host's eza / LS_COLORS.
        let default_fg = if selected {
            pal.ink
        } else if is_dir {
            pal.text
        } else {
            pal.text_secondary
        };
        let fg = ls_fg.unwrap_or(if dimmed { default_fg.gamma_multiply(0.68) } else { default_fg });
        let text_left = rect.left() + 32.0;
        let text_max = (right_edge - text_left).max(24.0);
        let weight = if ls.is_some_and(|s| s.bold) { Weight::W700 } else { Weight::W400 };
        let mut job = TextStyle::web(Family::Mono, weight, 13.0).job(name, fg, text_max);
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_max);
        if let Some(s) = ls {
            let line = egui::Stroke::new(1.0, fg);
            let format = &mut job.sections[0].format;
            format.italics = s.italic;
            if s.underline {
                format.underline = line;
            }
            if s.strikethrough {
                format.strikethrough = line;
            }
        }
        let ng = ui.fonts_mut(|f| f.layout_job(job));
        let at = pos2(text_left, rect.center().y - ng.size().y / 2.0);
        if let Some(bg) = ls.and_then(|s| s.background(pal)) {
            ui.painter().rect_filled(Rect::from_min_size(at, ng.size()).expand(2.0), 3.0, bg);
        }
        ui.painter().galley(at, ng, fg);
        resp
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_name_the_file_and_its_lines() {
        assert_eq!(file_reference("/a b.rs", None), "File: \"/a b.rs\"");
        assert_eq!(file_reference("/a.rs", Some((3, 3))), "File: \"/a.rs\" (line 3)");
        assert_eq!(file_reference("/a.rs", Some((3, 9))), "File: \"/a.rs\" (lines 3-9)");
    }
}
