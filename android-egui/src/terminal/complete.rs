//! Completion for the terminal composer. The host knows the shell's folder and its programs
//! (`shell:complete`, `bridge/shell-tools.mjs`); this side asks a moment after the last
//! keystroke and shows the answer in the composer's own menu. Hosts without it keep the Tab key,
//! which completes in the shell itself.

use std::time::{Duration, Instant};

use naron_proto::{ClientEvent, PtyKind, ServerEvent, request};
use serde::Deserialize;

use super::TerminalSession;
use crate::NaronApp;

/// How long typing pauses before the host is asked.
const DELAY: Duration = Duration::from_millis(110);
/// More would cover the terminal.
const SHOWN: usize = 8;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct Suggestion {
    pub label: String,
    #[serde(default)]
    pub kind: String,
    /// Replaces the line from `Completion::start`.
    pub insert: String,
}

#[derive(Default)]
pub(crate) struct Completion {
    pub items: Vec<Suggestion>,
    start: usize,
    /// The draft last seen, and when to ask about it.
    line: String,
    due: Option<Instant>,
    pending: Option<u64>,
}

impl Completion {
    /// Notes the draft; returns whether to ask the host about it now.
    fn due(&mut self, line: &str, active: bool, now: Instant, ctx: &egui::Context) -> bool {
        if line != self.line {
            self.line = line.to_owned();
            self.pending = None;
            self.items.clear();
            crate::keyboard::reset_menu(ctx);
            // After a space everything would fit; only `cd` is worth a list then.
            let word = !line.ends_with(char::is_whitespace) || line.trim_start() == "cd ";
            self.due = (active && word && !line.trim().is_empty() && !line.contains('\n')).then(|| now + DELAY);
        }
        if !active {
            self.close();
        }
        match self.due {
            Some(due) if now >= due => {
                self.due = None;
                true
            }
            Some(due) => {
                ctx.request_repaint_after(due - now);
                false
            }
            None => false,
        }
    }

    pub(crate) fn close(&mut self) {
        self.items.clear();
        self.pending = None;
        self.due = None;
    }

    fn answer(&mut self, value: &serde_json::Value) {
        self.pending = None;
        let start = value["start"].as_u64().unwrap_or(0) as usize;
        let items: Vec<Suggestion> = value.get("items").cloned().and_then(|items| serde_json::from_value(items).ok()).unwrap_or_default();
        let Some(typed) = self.line.get(start..) else { return };
        self.start = start;
        self.items = items
            .into_iter()
            // The app sends the draft as it is, so a control character would act in the shell.
            .filter(|item| !item.insert.chars().any(char::is_control) && item.insert.trim_end() != typed)
            .take(SHOWN)
            .collect();
    }

    pub(super) fn demo(&mut self, line: &str, start: usize, items: &[(&str, &str)]) {
        self.line = line.to_owned();
        self.start = start;
        self.items = items.iter().map(|(label, kind)| Suggestion { label: (*label).into(), kind: (*kind).into(), insert: (*label).into() }).collect();
    }

    /// `input` with suggestion `index` in it.
    pub(crate) fn accept(&mut self, input: &mut String, index: usize) {
        if let Some(item) = self.items.get(index)
            && *input == self.line
            && input.is_char_boundary(self.start)
        {
            input.truncate(self.start);
            input.push_str(&item.insert);
        }
        self.items.clear();
    }
}

impl NaronApp {
    /// After the shell was drawn: asks for completions of its draft when it is time to.
    pub(super) fn complete_shell(&mut self, kind: &PtyKind, cwd: &str, ctx: &egui::Context) {
        let offered = kind.is_shell() && self.conn.has_feature("shellComplete");
        let supports_extra = self.conn.hello.as_ref().is_some_and(|hello| hello.multiple_shells);
        let (terminal, ..) = self.shells.active(supports_extra);
        let active = offered && terminal.input_focused && !terminal.command_running();
        if !terminal.completion.due(&terminal.input, active, Instant::now(), ctx) {
            return;
        }
        let id = match kind {
            PtyKind::ExtraShell { id } => Some(id.as_str()),
            _ => None,
        };
        let cwd = terminal.reported_cwd().unwrap_or(cwd);
        terminal.completion.pending = self.conn.send(request::shell_complete(&terminal.input, cwd, id, terminal.bash));
    }

    pub(crate) fn ingest_completions(&mut self, events: &[ClientEvent]) {
        for event in events {
            if let ClientEvent::Event { event: ServerEvent::Other { kind, value }, req_id: Some(id) } = event
                && kind == "shell:complete"
                && let Some(terminal) = self.shells.sessions().find(|t| t.completion.pending == Some(*id))
            {
                terminal.completion.answer(value);
            }
        }
    }

    /// The shell whose suggestions are on screen.
    pub(crate) fn suggesting(&mut self) -> Option<&mut TerminalSession> {
        if self.active_tab != crate::ViewTab::Shell || self.show_agent_tui {
            return None;
        }
        self.shells.sessions().find(|t| t.input_focused && !t.completion.items.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn asks_after_a_pause_and_only_for_the_draft_it_was_asked_about() {
        let ctx = egui::Context::default();
        let mut c = Completion::default();
        let t = Instant::now();
        assert!(!c.due("ca", true, t, &ctx), "waits for the next key");
        assert!(!c.due("carg", true, t + DELAY, &ctx), "typing goes on");
        assert!(c.due("carg", true, t + DELAY * 2, &ctx));
        assert!(!c.due("carg", true, t + DELAY * 9, &ctx), "once");
        c.answer(&json!({ "start": 0, "items": [{ "label": "cargo", "kind": "command", "insert": "cargo " }, { "label": "x", "insert": "a\nb" }] }));
        assert_eq!(c.items.len(), 1);
        let mut input = "carg".to_owned();
        c.accept(&mut input, 0);
        assert_eq!(input, "cargo ");
        assert!(!c.due(&input, true, t, &ctx) && c.due.is_none(), "nothing to list after a space");
        assert!(!c.due("cd ", true, t, &ctx) && c.due.is_some(), "except for cd");
    }

    #[test]
    fn a_late_or_odd_answer_changes_nothing() {
        let ctx = egui::Context::default();
        let mut c = Completion::default();
        c.due("é", true, Instant::now(), &ctx);
        c.answer(&json!({ "start": 1, "items": [{ "label": "x", "insert": "x" }] }));
        assert!(c.items.is_empty(), "start inside a character");
        c.answer(&json!({ "start": 0, "items": [{ "label": "é", "insert": "é " }] }));
        assert!(c.items.is_empty(), "already typed in full");
        c.answer(&json!({ "start": 0, "items": [{ "label": "été", "insert": "été " }] }));
        let mut input = "other".to_owned();
        c.accept(&mut input, 0);
        assert_eq!(input, "other");
        c.due("é", false, Instant::now(), &ctx);
        assert!(c.items.is_empty() && c.pending.is_none(), "the field lost the focus");
    }
}
