//! Commit the submitted snapshot and its destination together on file:saved.
use super::{EditorEvent, EditorMode, EditorState, NaronApp, Status};
use naron_proto::{ServerEvent, pty::encode_base64, request};

enum Snapshot {
    Text(String),
    Bytes(Vec<u8>),
}

pub(super) struct PendingWrite {
    pub id: u64,
    path: String,
    snapshot: Snapshot,
    close: bool,
}

impl EditorState {
    pub(crate) fn saving(&self) -> bool {
        self.write_req.is_some()
    }

    pub(crate) fn protected(&self) -> bool {
        self.saving() || self.is_dirty()
    }

    pub(super) fn discard(&mut self) -> Option<String> {
        if self.saving() {
            return Some("Wait for the current save to finish".into());
        }
        if !self.is_dirty() {
            return Some("No unsaved changes".into());
        }
        if self.mode == EditorMode::Hex {
            self.hex.load(self.hex.saved.clone());
        } else {
            self.draft.clone_from(&self.saved_content);
            self.reset_history(&self.saved_content.clone());
        }
        self.file_error = None;
        Some("Discarded changes".into())
    }

    fn submitted(&mut self, id: u64, path: String, close: bool) {
        let snapshot = match self.mode {
            EditorMode::Hex => Snapshot::Bytes(self.hex.bytes.clone()),
            _ => Snapshot::Text(self.draft.clone()),
        };
        self.file_error = None;
        self.write_req = Some(PendingWrite {
            id,
            path,
            snapshot,
            close,
        });
    }

    pub(super) fn finish_write(&mut self, event: &ServerEvent) -> Option<EditorEvent> {
        let pending = self.write_req.take()?;
        match event {
            ServerEvent::Other { kind, value } if kind == "file:saved" => {
                let path = value["path"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or(pending.path);
                match pending.snapshot {
                    Snapshot::Text(text) => self.saved_content = text,
                    Snapshot::Bytes(bytes) => self.hex.saved = bytes,
                }
                self.file_error = None;
                let renamed = self.open_path.as_ref() != Some(&path);
                self.open_path = Some(path.clone());
                Some(EditorEvent::Saved {
                    path,
                    renamed,
                    close: pending.close && !self.is_dirty(),
                })
            }
            ServerEvent::Error { message } if !message.is_empty() => {
                self.file_error = Some(message.clone());
                None
            }
            _ => {
                self.file_error = Some("Could not confirm file save".into());
                None
            }
        }
    }

    pub(super) fn write_failed(&mut self) {
        self.write_req = None;
        self.file_error = Some("Could not save file: bridge disconnected".into());
    }
}

impl NaronApp {
    pub(crate) fn save_editor_file(&mut self) {
        self.save_editor_to(None, false);
    }

    pub(super) fn save_editor_to(&mut self, destination: Option<String>, close: bool) {
        if !self.require_editor_host() {
            return;
        }
        if self.editor.locked() || self.editor.mode == EditorMode::Terminal || self.editor.saving() {
            return;
        }
        if destination.is_none()
            && let Some(doc) = self.editor.device_file.clone()
        {
            if !doc.writable {
                self.editor.file_error = Some("This file was opened read-only by the other app.".into());
                return;
            }
            let bytes = if self.editor.mode == EditorMode::Hex {
                self.editor.hex.bytes.clone()
            } else {
                self.editor.endings.encode(&self.editor.draft).as_bytes().to_vec()
            };
            match crate::platform::write_device_file(&doc.uri, &bytes) {
                Ok(()) => {
                    if self.editor.mode == EditorMode::Hex {
                        self.editor.hex.saved = self.editor.hex.bytes.clone();
                    } else {
                        self.editor.saved_content = self.editor.draft.clone();
                    }
                    self.editor.file_error = None;
                    let name = self.editor.open_path.as_deref().map(super::leaf_name).unwrap_or("file").to_owned();
                    self.toast(format!("Saved {name}"));
                    if close && !self.editor.protected() {
                        self.close_editor();
                    }
                }
                Err(message) => {
                    self.editor.file_error = Some(message);
                }
            }
            return;
        }
        let Some(path) = destination.or_else(|| self.editor.open_path.clone()) else {
            return;
        };
        if self.conn.status() != Status::Connected {
            self.editor.write_failed();
            return;
        }
        let cwd = self.current_cwd();
        let cwd = (!cwd.is_empty()).then_some(cwd.as_str());
        let write = if self.editor.mode == EditorMode::Hex {
            request::file_write_bytes(&path, cwd, &encode_base64(&self.editor.hex.bytes))
        } else {
            request::file_write(&path, cwd, &self.editor.endings.encode(&self.editor.draft))
        };
        match self.conn.send(write) {
            Some(id) => self.editor.submitted(id, path, close),
            None => self.editor.write_failed(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use naron_proto::ClientEvent;

    #[test]
    fn line_endings_survive_edits_and_save_acknowledgement() {
        let mut ed = EditorState::default();
        for (input, expected) in [
            ("a\r\nb\r\nc", "a\r\nb\r\nc\r\nd"),
            ("a\r\nb\nc", "a\r\nb\nc\r\nd"),
            ("a\nb\nc", "a\nb\nc\nd"),
        ] {
            ed.load_text(input);
            assert_eq!(ed.draft, "a\nb\nc");
            ed.set_draft("a\nb\nc\nd".into());
            assert_eq!(ed.endings.encode(&ed.draft), expected);
            ed.submitted(1, "/new".into(), false);
            ed.open_path = Some("/new".into());
            ed.ingest(&[saved(1)]);
            assert!(!ed.saving());
            assert!(!ed.is_dirty());
        }
    }

    fn saved(id: u64) -> ClientEvent {
        ClientEvent::Event {
            req_id: Some(id),
            event: ServerEvent::Other {
                kind: "file:saved".into(),
                value: serde_json::json!({"path": "/new"}),
            },
        }
    }

    #[test]
    fn clean_save_as_blocks_launcher_restart_until_confirmation() {
        let mut app = NaronApp::for_tests();
        app.editor.demo_open("/old", EditorMode::Visual, "a");
        app.editor.submitted(1, "/new".into(), false);
        assert!(!app.editor.is_dirty());
        assert!(app.launcher_restart_blocker().is_some());
        app.editor.ingest(&[saved(1)]);
        assert!(app.launcher_restart_blocker().is_none());
    }

    #[test]
    fn wq_keeps_newer_text_and_byte_edits_open() {
        for mode in [EditorMode::Visual, EditorMode::Hex] {
            let mut ed = EditorState::default();
            ed.demo_open("/old", mode, "a");
            ed.draft.push('b');
            ed.hex.bytes.push(b'b');
            ed.submitted(1, "/new".into(), true);
            ed.draft.push('c');
            ed.hex.bytes.push(b'c');
            assert!(ed.ingest(&[saved(8)]).is_empty());
            assert!(ed.saving());
            ed.discard();
            assert!(ed.is_dirty());
            assert_eq!(ed.open_path.as_deref(), Some("/old"));
            assert!(matches!(
                ed.ingest(&[saved(1)]).as_slice(),
                [EditorEvent::Saved { close: false, .. }]
            ));
            assert!(ed.is_dirty());
            assert_eq!(ed.open_path.as_deref(), Some("/new"));
            ed.discard();
            assert!(!ed.is_dirty());
            assert!(!ed.can_undo());
            ed.submitted(2, "/new".into(), true);
            assert!(matches!(
                ed.ingest(&[saved(2)]).as_slice(),
                [EditorEvent::Saved { close: true, .. }]
            ));
            assert!(!ed.protected());
        }
    }

    #[test]
    fn failed_save_as_keeps_path_and_cancels_the_quit() {
        let mut ed = EditorState::default();
        ed.demo_open("/old", EditorMode::Visual, "a");
        ed.draft.push('b');
        ed.submitted(1, "/new".into(), true);
        ed.ingest(&[ClientEvent::SendFailed { req_id: 1 }]);
        assert_eq!(ed.open_path.as_deref(), Some("/old"));
        assert!(ed.is_dirty() && !ed.saving());
        ed.submitted(2, "/new".into(), false);
        assert!(matches!(
            ed.ingest(&[saved(2)]).as_slice(),
            [EditorEvent::Saved { close: false, .. }]
        ));
    }
}
