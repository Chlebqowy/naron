//! Images attached to the composer's draft. A picked image is uploaded to the bridge right away
//! (`image:upload`); `/image <path>` attaches one that is already on its machine. Sending appends
//! them to the message as `![name](path)`, which the bridge turns into the agent's image input.

use crate::connection::Status;
use crate::icons::Icon;
use crate::style::{Chip, Palette};
use crate::{NaronApp, platform};
use egui::{Rect, Ui, pos2};
use naron_proto::{ClientEvent, ConnState, ServerEvent, request};

const MAX_IMAGES: usize = 8;
const CHIP_H: f32 = 24.0;

enum State {
    Uploading(u64),
    Ready(String),
}

struct Attachment {
    name: String,
    state: State,
}

#[derive(Default)]
pub struct Attachments {
    items: Vec<Attachment>,
    /// The bridge connection the paths belong to.
    origin: u64,
}

impl Attachments {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every image has reached the bridge.
    pub fn ready(&self) -> bool {
        self.items.iter().all(|a| matches!(a.state, State::Ready(_)))
    }

    /// The height the row adds to the composer, `gap` included.
    pub fn height(&self, gap: f32) -> f32 {
        if self.items.is_empty() { 0.0 } else { CHIP_H + gap }
    }

    /// The folded composer's line: the draft's first `line` after the number of images.
    pub fn summary(&self, line: &str) -> String {
        let count = match self.items.len() {
            0 => return line.to_owned(),
            1 => "1 image".to_owned(),
            n => format!("{n} images"),
        };
        if line.is_empty() { count } else { format!("{count} · {line}") }
    }

    /// The message to send: `text` and the images, which leave the draft.
    pub fn attach_to(&mut self, text: &str) -> String {
        let mut parts = vec![text.to_owned()];
        parts.retain(|t| !t.is_empty());
        let images: Vec<String> = self
            .items
            .drain(..)
            .filter_map(|a| match a.state {
                State::Ready(path) => Some(markdown(&a.name, &path)),
                State::Uploading(_) => None,
            })
            .collect();
        if !images.is_empty() {
            parts.push(images.join("\n"));
        }
        parts.join("\n\n")
    }

    /// The row of chips at the top of `content`; a tap removes one. Returns the rest of `content`.
    pub fn show(&mut self, ui: &mut Ui, pal: &Palette, content: Rect, gap: f32) -> Rect {
        if self.items.is_empty() {
            return content;
        }
        let row = Rect::from_min_max(content.min, pos2(content.right(), content.top() + CHIP_H));
        let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(row).id_salt("composer-attachments"));
        row_ui.set_clip_rect(ui.clip_rect().intersect(row));
        let mut removed = None;
        egui::ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .show(&mut row_ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, a) in self.items.iter().enumerate() {
                        let uploading = matches!(a.state, State::Uploading(_));
                        let text = if uploading { format!("Uploading · {}", a.name) } else { a.name.clone() };
                        let fg = if uploading { pal.text_muted } else { crate::editor::filename(&a.name, pal).unwrap_or(pal.ink) };
                        let chip = Chip { icon: Some(Icon::Close), dot: None, text: &text, fg, bg: pal.soft(), border: pal.line(), max_width: 220.0 };
                        let resp = chip.show(ui);
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {}", a.name)));
                        if resp.on_hover_text("Remove image").clicked() {
                            removed = Some(i);
                        }
                    }
                });
            });
        if let Some(i) = removed {
            self.items.remove(i);
        }
        content.with_min_y(row.bottom() + gap)
    }

    pub(crate) fn demo_add(&mut self, name: &str, uploading: bool) {
        let state = if uploading { State::Uploading(0) } else { State::Ready(format!("/demo/{name}")) };
        self.items.push(Attachment { name: name.into(), state });
    }
}

/// `imageMarkdown` of `bridge/images.mjs`.
fn markdown(name: &str, path: &str) -> String {
    let alt = name.replace(['[', ']', '\n', '\r'], " ");
    if path.contains([' ', '(', ')']) { format!("![{}](<{path}>)", alt.trim()) } else { format!("![{}]({path})", alt.trim()) }
}

impl NaronApp {
    /// Why an image can't be attached now, if so.
    fn attach_problem(&self) -> Option<&'static str> {
        if self.settings.direct_api.is_ready(self.settings.agent) {
            Some("Images need an agent on a bridge, not a Direct API chat")
        } else if self.conn.status() != Status::Connected {
            Some("Connect to a bridge to attach images")
        } else if !self.conn.has_feature("images") {
            Some("Update the bridge to attach images")
        } else if self.composer.attachments.items.len() >= MAX_IMAGES {
            Some("A message can have up to 8 images")
        } else {
            None
        }
    }

    /// The composer's image button, and `/image [path]`.
    pub(crate) fn attach_image(&mut self, path: &str) {
        if let Some(problem) = self.attach_problem() {
            self.toast(problem);
        } else if path.is_empty() {
            if !platform::pick_images() {
                self.toast("Usage: /image <path on the bridge>");
            }
        } else {
            let path = if path.starts_with(['/', '~']) || path.contains(':') {
                path.to_owned()
            } else {
                format!("{}/{path}", self.current_cwd().trim_end_matches('/'))
            };
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
            self.composer.attachments.origin = self.conn.origin;
            self.composer.attachments.items.push(Attachment { name, state: State::Ready(path) });
            self.composer.focus_draft = true;
        }
    }

    pub(crate) fn poll_attachments(&mut self, events: &[ClientEvent], picked: Vec<(String, Vec<u8>)>) {
        if !self.composer.attachments.is_empty() && !self.conn.is_demo() && self.composer.attachments.origin != self.conn.origin {
            self.composer.attachments.items.clear();
            self.toast("Attached images removed: they were on the other bridge");
        }
        for (name, bytes) in picked {
            if let Some(problem) = self.attach_problem() {
                self.toast(problem);
                break;
            }
            let Some(id) = self.conn.send(request::image_upload(&name, &naron_proto::pty::encode_base64(&bytes))) else { continue };
            self.composer.attachments.origin = self.conn.origin;
            self.composer.attachments.items.push(Attachment { name, state: State::Uploading(id) });
            self.composer.focus_draft = true;
        }
        let mut failed = None;
        let items = &mut self.composer.attachments.items;
        for event in events {
            match event {
                ClientEvent::Event { event, req_id: Some(id) } => {
                    let Some(i) = items.iter().position(|a| matches!(a.state, State::Uploading(r) if r == *id)) else { continue };
                    match event {
                        ServerEvent::Other { value, .. } if value["path"].is_string() => {
                            items[i].state = State::Ready(value["path"].as_str().unwrap_or_default().to_owned());
                        }
                        other => {
                            items.remove(i);
                            let why = match other {
                                ServerEvent::Other { value, .. } => value["error"].as_str().unwrap_or_default().to_owned(),
                                ServerEvent::Error { message } => message.clone(),
                                _ => String::new(),
                            };
                            failed = Some(format!("Couldn’t attach the image: {why}"));
                        }
                    }
                }
                ClientEvent::State(ConnState::Disconnected { .. }) if items.iter().any(|a| matches!(a.state, State::Uploading(_))) => {
                    items.retain(|a| matches!(a.state, State::Ready(_)));
                    failed = Some("The connection dropped before the image was uploaded".into());
                }
                _ => {}
            }
        }
        if let Some(message) = failed {
            self.toast(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sending_moves_the_images_into_the_message() {
        let mut a = Attachments::default();
        a.demo_add("cat.png", false);
        a.demo_add("my [old] cat.png", false);
        assert!(a.ready());
        assert_eq!(a.summary("Compare"), "2 images · Compare");
        let sent = a.attach_to("Compare");
        assert_eq!(sent, "Compare\n\n![cat.png](/demo/cat.png)\n![my  old  cat.png](</demo/my [old] cat.png>)");
        assert!(a.is_empty());
        let (text, images) = crate::images::split(&sent);
        assert_eq!(text, "Compare");
        assert_eq!(images[1].1, "/demo/my [old] cat.png");
        a.demo_add("cat.png", false);
        assert_eq!(a.attach_to(""), "![cat.png](/demo/cat.png)");
        a.demo_add("late.png", true);
        assert!(!a.ready());
    }
}
