use super::view::resolve_beside;
use super::{DiffState, leaf_name};
use serde_json::{Value, json};

impl DiffState {
    pub(crate) fn pair_request(&mut self, open: &str, cwd: &str, draft: &str) -> Value {
        let mut labels = [String::new(), String::new()];
        let sides = [0, 1].map(|i| {
            let path = self.paths[i].trim();
            let rev = self.revisions[i].trim();
            let full = if path.is_empty() {
                if rev.is_empty() {
                    String::new()
                } else {
                    open.to_owned()
                }
            } else {
                resolve_beside(open, path)
            };
            let name = leaf_name(&full);
            labels[i] = if full.is_empty() {
                "Draft".into()
            } else if rev.is_empty() {
                name.to_owned()
            } else {
                format!("{name} @ {rev}")
            };
            json!({"path":full,"rev":rev})
        });
        self.compare_error = None;
        self.pending_pair = Some((labels, draft.to_owned()));
        json!({"type":"file:compare","cwd":cwd,"sides":sides})
    }

    pub(crate) fn apply_pair(&mut self, reply: &Value) -> Result<(), String> {
        let Some(([left, right], draft)) = self.pending_pair.take() else {
            return Ok(());
        };
        let texts = reply["texts"]
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or("Missing comparison data")?;
        let read = |v: &Value| {
            if v.is_null() {
                Ok(draft.clone())
            } else {
                v.as_str()
                    .filter(|s| !s.contains('\0'))
                    .map(|s| s.replace("\r\n", "\n"))
                    .ok_or("Invalid comparison text")
            }
        };
        self.set_commit_diff(left, right, read(&texts[0])?, read(&texts[1])?);
        self.picker_open = false;
        Ok(())
    }
}

use crate::editor::bars;
use crate::style::{Icon, Palette, field_box};
use crate::terminal::{KeyLook, TuiKey};
use crate::text_field::{FieldKind, TextFieldOptions, text_field};
use crate::theme::Tone;
use egui::{Ui, vec2};

impl crate::NaronApp {
    pub(crate) fn diff_compare_bar(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        show_native_fields: bool,
        gap: f32,
    ) {
        let diff = &mut self.editor.diff;
        if !diff.picker_open && diff.compare_error.is_none() {
            return;
        }
        let mut submit = false;
        let mut close = false;
        bars::bar_card(ui, pal, |ui| {
            if diff.picker_open {
                for (i, label) in ["Old", "New"].into_iter().enumerate() {
                    ui.horizontal(|ui| {
                        if TuiKey::new(
                            label,
                            if diff.picker_side == i {
                                KeyLook::Agent
                            } else {
                                KeyLook::Tone(Tone::Read)
                            },
                        )
                        .show(ui, pal)
                        .clicked()
                        {
                            diff.picker_side = i;
                        }
                        let avail = (ui.available_width() - 12.).max(100.);
                        for (k, (input, hint, width)) in [
                            (&mut diff.paths[i], "File or draft", avail * 0.62),
                            (&mut diff.revisions[i], "Git rev", avail * 0.38),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if !show_native_fields {
                                ui.allocate_space(vec2(width, 30.));
                                continue;
                            }
                            let opts = TextFieldOptions {
                                hint,
                                request_focus: i == 0
                                    && k == 0
                                    && std::mem::take(&mut diff.focus_picker),
                                kind: FieldKind::Url,
                                accent: pal.agent[1],
                                text_colour: pal.text,
                                hint_colour: pal.text_muted,
                                font_size: 13.,
                                ..Default::default()
                            };
                            let out = ui
                                .allocate_ui_with_layout(
                                    vec2(width, 30.),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        field_box(ui, false, pal, |ui| {
                                            text_field(ui, ("diff-input", i, k), input, &opts)
                                        })
                                    },
                                )
                                .inner;
                            if out.focused {
                                diff.picker_side = i;
                            }
                            submit |= out.submitted;
                        }
                    });
                }
                let mut candidates = Vec::new();
                for path in self
                    .editor
                    .open_path
                    .iter()
                    .chain(&self.settings.recent_files)
                    .chain(self.editor.files.iter().map(|f| &f.path))
                {
                    if !candidates.contains(&path) {
                        candidates.push(path);
                    }
                    if candidates.len() == 10 {
                        break;
                    }
                }
                egui::ScrollArea::horizontal()
                    .id_salt("diff-files")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for path in candidates {
                                if TuiKey::new(leaf_name(path), KeyLook::Tone(Tone::Read))
                                    .max_width(180.)
                                    .show(ui, pal)
                                    .on_hover_text(path)
                                    .clicked()
                                {
                                    diff.paths[diff.picker_side].clone_from(path);
                                }
                            }
                        });
                    });
                ui.small("Blank path uses the draft, or the open file at the given Git revision.");
                ui.horizontal(|ui| {
                    submit |= TuiKey::new(
                        if diff.loading_compare() {
                            "Loading…"
                        } else {
                            "Compare"
                        },
                        KeyLook::Agent,
                    )
                    .enabled(!diff.loading_compare())
                    .show(ui, pal)
                    .clicked();
                    close = TuiKey::new("", KeyLook::Tone(Tone::Other))
                        .icon(Icon::Close, 13.)
                        .show(ui, pal)
                        .clicked();
                });
            }
            if let Some(err) = &diff.compare_error
                && ui.colored_label(pal.danger, err).clicked()
            {
                close = true;
            }
        });
        ui.add_space(gap);
        if close {
            diff.picker_open = false;
            diff.compare_error = None;
            diff.pending_pair = None;
            diff.compare_req = None;
            crate::platform::hide_keyboard();
        } else if submit && !diff.loading_compare() {
            self.compare_pair();
            crate::platform::hide_keyboard();
        }
    }
}

#[test]
fn choose_each_side_without_changing_the_open_file() {
    let mut diff = DiffState::default();
    diff.paths[0] = "old.rs".into();
    diff.revisions[0] = "HEAD~1".into();
    diff.revisions[1] = "main".into();
    let msg = diff.pair_request("/repo/new.rs", "/repo", "unsaved");
    assert_eq!(
        msg["sides"][0],
        json!({"path":"/repo/old.rs", "rev":"HEAD~1"})
    );
    assert_eq!(
        msg["sides"][1],
        json!({"path":"/repo/new.rs", "rev":"main"})
    );
    diff.apply_pair(&json!({"texts":["a\r\n","b"]})).unwrap();
    assert_eq!(diff.commit_old.as_deref(), Some("a\n"));
    assert_eq!(diff.commit_new.as_deref(), Some("b"));
    diff.revisions = Default::default();
    let msg = diff.pair_request("/repo/new.rs", "/repo", "unsaved");
    assert_eq!(msg["sides"][1]["path"], "");
    diff.apply_pair(&json!({"texts":["disk",null]})).unwrap();
    assert_eq!(diff.commit_new.as_deref(), Some("unsaved"));
}
