//! Applies hardware keys to the app: the shortcuts of `keyboard::shortcut`, then each mode's
//! plain keys. Runs before egui sees the input, so a key is either the app's or egui's.

use egui::{Context, Event, Key, Modifiers, RawInput};
use naron_proto::Backend;

use super::cursor::{MenuRow, menu_id, scroll_by, scroll_here};
use super::{Cmd, FieldContext, Mode, shortcut, takes_from_field};
use crate::editor::{CreateKind, EditorMode};
use crate::forge::View;
use crate::permissions::PermissionAction;
use crate::settings::TargetKind;
use crate::settings_ui::SettingsTab;
use crate::{NaronApp, ViewTab, platform};

#[derive(Default)]
pub(crate) struct KeyState {
    /// Conversation mode: the composer is left and plain keys act on the transcript.
    reading: bool,
    /// The sidebar's cursor over the session rows, while it has the keyboard.
    pub(crate) side: Option<usize>,
    /// The session ids the sidebar drew, in order.
    pub(crate) side_rows: Vec<String>,
    pub(crate) file: Option<usize>,
    /// Recalled prompt, counted back from the latest.
    history: Option<usize>,
    /// Scroll the cursor into view on the next draw.
    pub(crate) reveal: bool,
}

impl NaronApp {
    pub(crate) fn key_mode(&self) -> Mode {
        if self.sheet.is_some() {
            Mode::Settings
        } else if self.workspace.open || self.changes.open || self.tasks.open || self.voice.speech.open || self.analytics.open || self.auto_mode_prompt.is_some() {
            Mode::Overlay
        } else if self.drawer_open || self.keys.side.is_some() {
            Mode::Sidebar
        } else {
            match self.active_tab {
                ViewTab::Chat if self.keys.reading && !self.composer.is_focused() => Mode::Conversation,
                ViewTab::Chat => Mode::Composer,
                ViewTab::Files => Mode::Files,
                ViewTab::Shell => Mode::Terminal,
                ViewTab::Editor if self.editor.open_path.is_some() && self.editor.mode == EditorMode::Terminal => Mode::Terminal,
                ViewTab::Editor => Mode::Editor,
                ViewTab::Git => Mode::Git,
            }
        }
    }

    fn field_context(&mut self) -> FieldContext {
        FieldContext {
            mode: self.key_mode(),
            composer_focused: self.composer.is_focused(),
            history: self.composer.draft.is_empty() || self.recalled().is_some(),
            menu: self.composer.has_popup(),
            suggestions: self.suggesting().is_some(),
            bar: self.editor.tools.bar.as_ref().is_some_and(|bar| bar.focused),
        }
    }

    /// The prompt the draft holds, if it is still the recalled one.
    fn recalled(&self) -> Option<usize> {
        let back = self.keys.history?;
        let sent = self.chat.sent_texts();
        (sent.iter().rev().nth(back).is_some_and(|t| *t == self.composer.draft)).then_some(back)
    }

    /// Takes this frame's keys out of `raw` (and Android's queue) and acts on them.
    pub(crate) fn handle_keys(&mut self, ctx: &Context, raw: &mut RawInput) {
        // Touch or mouse takes over: the keyboard's cursors go.
        if raw.events.iter().any(|e| matches!(e, Event::PointerButton { pressed: true, .. } | Event::Touch { .. })) {
            self.keys = KeyState { side_rows: std::mem::take(&mut self.keys.side_rows), ..Default::default() };
            self.chat.cursor = None;
        }
        let typing = ctx.egui_wants_keyboard_input();
        let mut kept = Vec::new();
        let mut taken_key = false;
        for event in std::mem::take(&mut raw.events) {
            match &event {
                Event::Key { key, pressed: true, modifiers, .. } => {
                    taken_key = self.key(ctx, *key, *modifiers, typing, "");
                    if !taken_key {
                        kept.push(event);
                    }
                }
                // The text of a key the app took is not typed as well.
                Event::Text(text) => {
                    if !(taken_key || (!typing && self.text(text))) {
                        kept.push(event);
                    }
                }
                _ => kept.push(event),
            }
        }
        // Android: hardware keys that never reach egui by themselves.
        for (hard, in_field) in super::take_queued() {
            let taken = hard.key.is_some_and(|k| self.key(ctx, k, hard.modifiers, in_field, &hard.text));
            if !taken && !hard.text.is_empty() && !in_field && self.text(&hard.text) {
                continue;
            }
            if !taken {
                kept.extend(hard.events());
            }
        }
        raw.events = kept;
        super::publish(self.field_context());
    }

    /// Typed text outside a field. True if the app used it up.
    fn text(&mut self, text: &str) -> bool {
        if self.setup_covers() {
            return false;
        }
        match self.key_mode() {
            Mode::Composer => {
                // Typing goes to the prompt even when the field lost the focus.
                self.composer.draft.push_str(text);
                self.composer.focus_draft = true;
                true
            }
            Mode::Conversation | Mode::Sidebar | Mode::Files | Mode::Git => true,
            Mode::Terminal => {
                self.send_to_terminal(text);
                true
            }
            _ => false,
        }
    }

    fn key(&mut self, ctx: &Context, key: Key, m: Modifiers, in_field: bool, text: &str) -> bool {
        if self.setup_covers() {
            return false;
        }
        let mode = self.key_mode();
        if in_field && !takes_from_field(self.field_context(), key, m) {
            return false;
        }
        if let Some(cmd) = shortcut(mode, key, m) {
            self.run_key(ctx, cmd);
            return true;
        }
        if self.composer.has_popup() && self.menu_key(ctx, key) {
            return true;
        }
        match mode {
            Mode::Composer => self.composer_key(ctx, key, m, in_field),
            Mode::Conversation => self.reading_key(ctx, key, m),
            Mode::Sidebar => !in_field && self.sidebar_key(ctx, key),
            Mode::Files => !in_field && self.files_key(ctx, key, m),
            Mode::Terminal if in_field => self.suggestion_key(ctx, key),
            Mode::Terminal => self.terminal_key(key, m, text),
            Mode::Editor => self.editor_key(ctx, key),
            Mode::Git => !in_field && self.git_key(ctx, key, m),
            Mode::Settings => match key {
                Key::ArrowUp | Key::ArrowDown if !in_field => {
                    scroll_by(ctx, if key == Key::ArrowUp { -0.25 } else { 0.25 });
                    true
                }
                _ => false,
            },
            Mode::Overlay => false,
        }
    }

    pub(crate) fn leave_field(&mut self, ctx: &Context) {
        platform::hide_keyboard();
        self.composer.focus_draft = false;
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        self.composer.set_focused(false);
    }

    fn go_view(&mut self, ctx: &Context, tab: ViewTab) {
        self.dismiss_drawer();
        self.keys.side = None;
        self.keys.reading = false;
        self.chat.cursor = None;
        self.composer.close_popups();
        if self.sheet.is_some() {
            self.close_sheet(ctx);
        }
        self.leave_field(ctx);
        self.editor.cancel_trash_confirmation();
        self.active_tab = tab;
    }

    pub(crate) fn composer_mode(&mut self, ctx: &Context) {
        self.go_view(ctx, ViewTab::Chat);
        self.composer.focus_draft = true;
    }

    fn conversation_mode(&mut self, ctx: &Context) {
        self.go_view(ctx, ViewTab::Chat);
        self.keys.reading = true;
        self.chat.cursor = self.chat.message_count().checked_sub(1);
        self.keys.reveal = true;
        self.chat.reveal_cursor = true;
    }

    pub(crate) fn run_key(&mut self, ctx: &Context, cmd: Cmd) {
        let mode = self.key_mode();
        match cmd {
            Cmd::ComposerMode if mode == Mode::Composer && self.composer.is_focused() => self.conversation_mode(ctx),
            Cmd::ComposerMode => self.composer_mode(ctx),
            Cmd::ConversationMode if mode == Mode::Conversation => self.composer_mode(ctx),
            Cmd::ConversationMode => self.conversation_mode(ctx),
            Cmd::SidebarMode if mode == Mode::Sidebar => self.leave_sidebar(),
            Cmd::SidebarMode => {
                if self.sheet.is_some() {
                    self.close_sheet(ctx);
                }
                self.composer.close_popups();
                self.leave_field(ctx);
                // A wide screen has the sidebar docked; a narrow one slides it in.
                self.drawer_open = ctx.content_rect().width() < 900.0;
                let at = self.keys.side_rows.iter().position(|id| Some(id) == self.active_session.as_ref());
                self.keys.side = Some(at.unwrap_or(0));
                self.keys.reveal = true;
            }
            // Choosing the view in use again goes back to the composer.
            Cmd::FilesMode if mode == Mode::Files => self.composer_mode(ctx),
            Cmd::FilesMode => {
                self.go_view(ctx, ViewTab::Files);
                self.keys.file = Some(0);
                self.keys.reveal = true;
            }
            Cmd::TerminalMode if mode == Mode::Terminal && self.active_tab == ViewTab::Shell => self.composer_mode(ctx),
            Cmd::TerminalMode => self.go_view(ctx, ViewTab::Shell),
            Cmd::EditorMode if self.active_tab == ViewTab::Editor && self.sheet.is_none() => self.composer_mode(ctx),
            Cmd::EditorMode => {
                self.go_view(ctx, ViewTab::Editor);
                self.editor.focus_text = true;
            }
            Cmd::GitMode if mode == Mode::Git => self.composer_mode(ctx),
            Cmd::GitMode => self.go_view(ctx, ViewTab::Git),
            Cmd::GitIssues | Cmd::GitPulls => {
                let to = if cmd == Cmd::GitIssues { View::Issues } else { View::Pulls };
                if mode == Mode::Git && self.git_forge.forge.view == to {
                    self.composer_mode(ctx);
                } else {
                    self.go_view(ctx, ViewTab::Git);
                    self.git_forge.forge.view = to;
                }
            }
            Cmd::Settings if mode == Mode::Settings => self.close_sheet(ctx),
            Cmd::Settings => {
                self.leave_field(ctx);
                self.open_settings(SettingsTab::Accounts);
            }
            Cmd::Usage => {
                self.leave_field(ctx);
                if self.analytics.open {
                    self.analytics.open = false;
                } else {
                    self.open_usage(ctx);
                }
            }
            Cmd::Workspace => {
                self.go_view(ctx, ViewTab::Chat);
                self.open_workspace_picker();
            }
            Cmd::Theme(step) => {
                self.settings.cycle_theme(if step > 0 { 1 } else { -1 });
                self.mark_dirty();
            }
            Cmd::Fold => {
                let last = self.chat.message_count().checked_sub(1);
                self.chat.fold = self.chat.cursor.or(last).map(|i| (i, None));
                self.chat.fold_only = None;
            }
            Cmd::Zoom(step) => self.zoom(step),
            Cmd::Agent(Backend::Local) if self.settings.active().kind != TargetKind::Pc => {
                self.toast("Local LLM is only available when connected to a PC bridge");
            }
            Cmd::Agent(next) => {
                if next != self.settings.agent {
                    self.switch_backend(next);
                    self.active_session = None;
                }
            }
            Cmd::Model => {
                self.ensure_composer(ctx);
                self.composer.show_models = !self.composer.show_models;
                self.composer.show_slash = false;
                self.composer.show_skills = false;
                ctx.data_mut(|d| d.insert_temp(menu_id(), MenuRow::default()));
            }
            Cmd::Commands => {
                self.ensure_composer(ctx);
                self.composer.show_slash = !self.composer.show_slash;
                self.composer.show_models = false;
                self.composer.show_skills = false;
                ctx.data_mut(|d| d.insert_temp(menu_id(), MenuRow::default()));
            }
            Cmd::Skills => {
                self.ensure_composer(ctx);
                self.open_skills(ctx);
                ctx.data_mut(|d| d.insert_temp(menu_id(), MenuRow::default()));
            }
            Cmd::Mode => {
                self.ensure_composer(ctx);
                self.composer.press = Some("mode");
            }
            Cmd::Effort => {
                self.ensure_composer(ctx);
                self.composer.press = Some("effort");
            }
            Cmd::NewSession => {
                self.composer_mode(ctx);
                self.new_session();
            }
            Cmd::Resume => self.run_key(ctx, Cmd::SidebarMode),
            Cmd::CloudSave => self.cloud_slash(Some("save")),
            Cmd::CloudSync => self.cloud_slash(Some("sync")),
            Cmd::CloudNext => self.cloud_command(&["next".to_owned()]),
            Cmd::Dictate => self.dictate(ctx),
            Cmd::ReadAloud => self.set_read_aloud(!self.settings.read_aloud),
            Cmd::Stop => self.stop_turn(),
            Cmd::Pause => self.flow_toggle_pause(),
            Cmd::Resend => self.flow_resend(),
            Cmd::Allow => drop(self.answer_permission(&["allow_once", "allow_always"])),
            Cmd::Always => drop(self.answer_permission(&["allow_always", "allow_once"])),
            Cmd::Deny => drop(self.answer_permission(&["reject_once", "reject_always"])),
            // The latest thinking, as on the PC.
            Cmd::Thought => {
                let latest = self.chat.messages().iter().rposition(|m| !m.thinking.is_empty());
                self.fold_thinking(latest);
            }
            Cmd::Page(pages) => scroll_by(ctx, pages as f32),
            Cmd::ShellOrTui => {
                if self.active_tab == ViewTab::Shell && self.settings.agent != Backend::Local {
                    self.show_agent_tui = !self.show_agent_tui;
                }
            }
            Cmd::Task(name) => self.task_command(name, self.active_tab == ViewTab::Shell && !self.show_agent_tui),
            Cmd::SettingsTab(step) => {
                if let Some(sheet) = self.sheet.as_mut() {
                    let n = SettingsTab::ALL.len() as i32;
                    let at = SettingsTab::ALL.iter().position(|t| *t == sheet.tab).unwrap_or(0) as i32;
                    sheet.tab = SettingsTab::ALL[(at + step).rem_euclid(n) as usize];
                }
            }
            Cmd::Micro(action) => {
                if let Some(message) = self.micro_action(ctx, action) {
                    self.editor.tools.message = message;
                }
            }
        }
        ctx.request_repaint();
    }

    /// Toggles only the thinking of message `index`.
    fn fold_thinking(&mut self, index: Option<usize>) {
        match index {
            Some(i) if self.chat.messages().get(i).is_some_and(|m| !m.thinking.is_empty()) => {
                self.chat.fold = Some((i, None));
                self.chat.fold_only = Some(crate::chat::THINKING_FOLD);
            }
            _ => self.toast("No thinking here"),
        }
    }

    /// Composer pills and menus are only drawn on the chat view.
    fn ensure_composer(&mut self, ctx: &Context) {
        if self.active_tab != ViewTab::Chat || self.drawer_open {
            self.composer_mode(ctx);
        }
    }

    fn zoom(&mut self, step: i8) {
        let terminal = match self.key_mode() {
            Mode::Terminal => self.terminal(),
            Mode::Editor => {
                match step {
                    0 => self.editor.reset_zoom(),
                    s => self.editor.zoom_by(f32::from(s)),
                }
                return;
            }
            _ => return,
        };
        match step {
            0 => terminal.reset_zoom(),
            s => terminal.zoom_by(f32::from(s)),
        }
    }

    /// Answers the pending approval like its card's buttons; false if none is pending.
    pub(crate) fn answer_permission(&mut self, kinds: &[&str]) -> bool {
        let Some(request) = self.chat.active_permission() else { return false };
        let option = kinds.iter().find_map(|kind| request.options.iter().find(|o| o.kind == *kind));
        let Some(option) = option else { return false };
        let action = PermissionAction::Option {
            rpc_id: request.rpc_id.clone(),
            option_id: option.option_id.clone(),
            cancelled: option.kind.starts_with("reject"),
        };
        self.handle_permission_action(action);
        true
    }

    fn menu_key(&mut self, ctx: &Context, key: Key) -> bool {
        let mut row = ctx.data(|d| d.get_temp::<MenuRow>(menu_id())).unwrap_or_default();
        match key {
            Key::ArrowUp => row.row = row.row.saturating_sub(1),
            Key::ArrowDown => row.row += 1,
            Key::Enter => row.pick = true,
            _ => return false,
        }
        ctx.data_mut(|d| d.insert_temp(menu_id(), row));
        ctx.request_repaint();
        true
    }

    /// Tab takes the marked suggestion of the terminal composer, or the first one.
    fn suggestion_key(&mut self, ctx: &Context, key: Key) -> bool {
        if self.suggesting().is_none() {
            return false;
        }
        match key {
            Key::Tab => self.menu_key(ctx, Key::Enter),
            // The first press shows where the cursor is.
            Key::ArrowUp | Key::ArrowDown if ctx.data(|d| d.get_temp::<MenuRow>(menu_id())).is_none() => {
                ctx.data_mut(|d| d.insert_temp(menu_id(), MenuRow::default()));
                ctx.request_repaint();
                true
            }
            _ => self.menu_key(ctx, key),
        }
    }

    fn composer_key(&mut self, ctx: &Context, key: Key, m: Modifiers, in_field: bool) -> bool {
        let plain = !(m.ctrl || m.alt || m.command);
        match key {
            Key::Enter if plain && !m.shift => {
                let text = self.composer.draft.trim().to_owned();
                if text.is_empty() {
                    self.composer.focus_draft = true;
                } else if self.chat.is_streaming() && !self.can_queue() {
                    self.toast("Wait for the current response");
                } else {
                    self.composer.draft.clear();
                    self.composer.close_popups();
                    self.keys.history = None;
                    if text.starts_with('/') || text.starts_with('!') {
                        self.execute_command(&text, ctx);
                    } else {
                        self.send_prompt(text, None, ctx);
                    }
                }
                true
            }
            Key::ArrowUp | Key::ArrowDown if plain && (self.composer.draft.is_empty() || self.recalled().is_some()) => {
                let sent = self.chat.sent_texts();
                let next = match (self.recalled(), key) {
                    (None, Key::ArrowUp) => Some(0),
                    (Some(i), Key::ArrowUp) => Some((i + 1).min(sent.len().saturating_sub(1))),
                    (Some(i), _) => i.checked_sub(1),
                    (None, _) => None,
                };
                let text = next.and_then(|i| sent.iter().rev().nth(i)).map(|s| (*s).to_owned()).unwrap_or_default();
                self.keys.history = next.filter(|_| !text.is_empty());
                self.composer.set_draft(&text);
                true
            }
            Key::Escape if !self.composer.has_popup() && !self.topbar_renaming => {
                if self.chat.is_streaming() {
                    self.stop_turn();
                } else {
                    self.conversation_mode(ctx);
                }
                true
            }
            // Without the field's focus, editing keys bring it back.
            Key::Backspace if !in_field => {
                self.composer.draft.pop();
                self.composer.focus_draft = true;
                true
            }
            _ => false,
        }
    }

    fn reading_key(&mut self, ctx: &Context, key: Key, m: Modifiers) -> bool {
        if m.ctrl || m.alt || m.command {
            return false;
        }
        let count = self.chat.message_count();
        let at = self.chat.cursor.unwrap_or(count).min(count.saturating_sub(1));
        let to = match key {
            Key::ArrowUp | Key::K => Some(at.saturating_sub(1)),
            Key::ArrowDown | Key::J => Some((at + 1).min(count.saturating_sub(1))),
            Key::Tab => Some(if m.shift { at.saturating_sub(1) } else { (at + 1).min(count.saturating_sub(1)) }),
            Key::Home => Some(0),
            Key::End => Some(count.saturating_sub(1)),
            _ => None,
        };
        if let Some(to) = to {
            self.chat.cursor = (count > 0).then_some(to);
            self.chat.reveal_cursor = true;
            ctx.request_repaint();
            return true;
        }
        // [ and ] jump to the previous / next message with a tool call, as on the PC.
        let has_tools = |i: &usize| self.chat.messages().get(*i).is_some_and(|m| !m.tool_calls.is_empty());
        let jump = match key {
            Key::OpenBracket => (0..at).rev().find(has_tools),
            Key::CloseBracket => (at + 1..count).find(has_tools),
            _ => None,
        };
        if matches!(key, Key::OpenBracket | Key::CloseBracket) {
            if jump.is_some() {
                self.chat.cursor = jump;
                self.chat.reveal_cursor = true;
            }
            ctx.request_repaint();
            return true;
        }
        self.chat.fold_only = None;
        match key {
            Key::ArrowLeft | Key::H => self.chat.fold = Some((at, Some(false))),
            Key::ArrowRight | Key::L => self.chat.fold = Some((at, Some(true))),
            Key::Enter | Key::Space | Key::O => self.chat.fold = Some((at, None)),
            // Only the thinking of the message (the PC shows or hides its thinking).
            Key::T => self.fold_thinking(Some(at)),
            Key::C => {
                let text = if m.shift { self.chat.last_reply() } else { self.chat.message_text(at) };
                match text.map(str::to_owned).filter(|t| !t.is_empty()) {
                    Some(text) => {
                        platform::copy_to_clipboard(ctx, &text);
                        self.toast("Copied");
                    }
                    None => self.toast("Nothing to copy"),
                }
            }
            Key::Y => self.run_key(ctx, Cmd::Allow),
            Key::A => self.run_key(ctx, Cmd::Always),
            Key::N => self.run_key(ctx, Cmd::Deny),
            Key::I => self.composer_mode(ctx),
            Key::Escape if self.chat.is_streaming() => self.stop_turn(),
            Key::Escape => self.composer_mode(ctx),
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    fn leave_sidebar(&mut self) {
        self.keys.side = None;
        self.dismiss_drawer();
    }

    fn sidebar_key(&mut self, ctx: &Context, key: Key) -> bool {
        let len = self.keys.side_rows.len();
        let at = self.keys.side.unwrap_or(0).min(len.saturating_sub(1));
        let id = self.keys.side_rows.get(at).cloned();
        let step = |to: usize| Some(to.min(len.saturating_sub(1)));
        match key {
            Key::ArrowUp | Key::K => self.keys.side = step(at.saturating_sub(1)),
            Key::ArrowDown | Key::J => self.keys.side = step(at + 1),
            Key::Home => self.keys.side = Some(0),
            Key::End => self.keys.side = step(len),
            Key::Enter | Key::Space => {
                if let Some(id) = id {
                    self.select_session(&id);
                    self.composer_mode(ctx);
                }
            }
            Key::N => {
                self.composer_mode(ctx);
                self.new_session();
            }
            Key::S => self.cloud_slash(Some("sync")),
            Key::C => self.cloud_slash(Some("save")),
            Key::F2 | Key::R => {
                if let Some(id) = id {
                    self.rename_session_row(&id);
                }
            }
            Key::Delete => {
                if let Some(id) = id {
                    self.delete_session_row(&id);
                }
            }
            Key::Escape if self.drawer.renaming() => return false,
            Key::Escape => self.leave_sidebar(),
            _ => return false,
        }
        self.keys.reveal = true;
        ctx.request_repaint();
        true
    }

    fn git_key(&mut self, ctx: &Context, key: Key, m: Modifiers) -> bool {
        if m.ctrl || m.alt || m.command {
            return false;
        }
        use crate::git_chart::GitPane;
        let forge = &mut self.git_forge.forge;
        match key {
            Key::Num1 => forge.view = View::Chart,
            Key::Num2 => forge.view = View::Issues,
            Key::Num3 => forge.view = View::Pulls,
            Key::V => forge.view = forge.view.next(),
            _ if forge.view != View::Chart => return crate::forge::view::key(forge, key),
            _ => {}
        }
        if matches!(key, Key::Num1 | Key::Num2 | Key::Num3 | Key::V) {
            return true;
        }
        match key {
            Key::Tab => {
                self.git_chart.toggle_pane();
                true
            }
            Key::Escape if self.git_chart.pane == GitPane::Files => {
                self.git_chart.toggle_pane();
                true
            }
            Key::ArrowDown | Key::J => {
                match self.git_chart.pane {
                    GitPane::Files => self.git_chart.move_file_selection(1),
                    GitPane::Graph => {
                        if let Some(h) = self.git_chart.move_selection(1) {
                            self.request_commit_files(&h);
                        }
                    }
                }
                true
            }
            Key::ArrowUp | Key::K => {
                match self.git_chart.pane {
                    GitPane::Files => self.git_chart.move_file_selection(-1),
                    GitPane::Graph => {
                        if let Some(h) = self.git_chart.move_selection(-1) {
                            self.request_commit_files(&h);
                        }
                    }
                }
                true
            }
            Key::Enter => {
                match self.git_chart.pane {
                    GitPane::Files => {
                        if let Some((hash, file)) = self.git_chart.selected_file_entry() {
                            self.request_commit_file_diff(&hash, &file);
                        }
                    }
                    GitPane::Graph => self.git_chart.toggle_pane(),
                }
                true
            }
            Key::S if !m.shift => {
                self.sync_git_branch();
                true
            }
            Key::C => {
                self.checkout_selected_commit();
                true
            }
            Key::Y => {
                self.copy_selected_commit_hash(ctx);
                true
            }
            Key::R => {
                self.refresh_git_chart();
                true
            }
            _ => false,
        }
    }

    fn files_key(&mut self, ctx: &Context, key: Key, m: Modifiers) -> bool {
        if m.ctrl || m.alt || m.command {
            return false;
        }
        let dirs = self.editor.dirs.len();
        let len = dirs + self.editor.files.len();
        let at = self.keys.file.unwrap_or(0).min(len.saturating_sub(1));
        let dir = self.editor.dirs.get(at).map(|d| d.path.clone());
        let file = at.checked_sub(dirs).and_then(|i| self.editor.files.get(i)).map(|f| f.path.clone());
        let program = at.checked_sub(dirs).and_then(|i| self.editor.files.get(i)).is_some_and(|f| f.program);
        let step = |to: usize| Some(to.min(len.saturating_sub(1)));
        match key {
            Key::ArrowUp | Key::K => self.keys.file = step(at.saturating_sub(1)),
            Key::ArrowDown | Key::J => self.keys.file = step(at + 1),
            Key::Tab => self.keys.file = step(if m.shift { at.saturating_sub(1) } else { at + 1 }),
            Key::Home => self.keys.file = Some(0),
            Key::End => self.keys.file = step(len),
            Key::PageUp => self.keys.file = step(at.saturating_sub(8)),
            Key::PageDown => self.keys.file = step(at + 8),
            Key::ArrowLeft | Key::H | Key::Backspace => self.browse_parent_dir(),
            Key::ArrowRight | Key::L | Key::Enter => {
                if let Some(dir) = dir {
                    self.keys.file = Some(0);
                    self.browse_editor_dir(Some(&dir));
                } else if let Some(file) = file {
                    self.open_file_entry(&file);
                    self.editor.focus_text = true;
                }
            }
            Key::E => {
                if let Some(file) = file {
                    self.open_editor_tab(&file, EditorMode::Visual);
                    self.editor.focus_text = true;
                }
            }
            Key::X if program => {
                if let Some(file) = file {
                    self.run_program(&file, true);
                }
            }
            Key::O => {
                if let Some(file) = file {
                    self.open_external_file(&file);
                }
            }
            Key::C => {
                if let Some(file) = file {
                    self.link_to_chat(&file, None);
                    self.composer_mode(ctx);
                }
            }
            Key::Delete => {
                if let Some(file) = file {
                    if self.editor.confirm_trash.as_deref() == Some(&file) {
                        self.trash_file(file);
                    } else {
                        self.editor.confirm_trash = Some(file);
                    }
                }
            }
            Key::N => self.editor.start_creating(Some(CreateKind::File)),
            Key::M => self.editor.start_creating(Some(CreateKind::Dir)),
            Key::R => {
                let cwd = self.editor.cwd.clone();
                self.browse_editor_dir((!cwd.is_empty()).then_some(cwd.as_str()));
            }
            // Shift+T: the highlighted folder; T: the folder on show (as in Acrux).
            Key::T => {
                let cwd = self.editor.cwd.clone();
                let target = dir.filter(|_| m.shift).unwrap_or(cwd);
                if !target.is_empty() {
                    self.open_shell_in(&target);
                }
                self.go_view(ctx, ViewTab::Shell);
            }
            Key::Escape if self.editor.creating.is_some() => self.editor.creating = None,
            _ => return false,
        }
        self.keys.reveal = true;
        ctx.request_repaint();
        true
    }

    fn editor_key(&mut self, ctx: &Context, key: Key) -> bool {
        if self.bar_key(ctx, key) {
            return true;
        }
        // Esc leaves the bars or the text, never the file (it may hold unsaved changes).
        if key != Key::Escape || self.editor.open_path.is_none() {
            return false;
        }
        if self.editor.tools.dismiss() {
            platform::hide_keyboard();
            ctx.request_repaint();
            return true;
        }
        self.editor.find_open = false;
        self.leave_field(ctx);
        ctx.request_repaint();
        true
    }

    /// The terminal on screen.
    fn terminal(&mut self) -> &mut crate::terminal::TerminalSession {
        if self.active_tab == ViewTab::Editor {
            &mut self.editor.term
        } else if self.show_agent_tui {
            &mut self.agent_term
        } else {
            let extra = self.conn.hello.as_ref().is_some_and(|hello| hello.multiple_shells);
            self.shells.active(extra).0
        }
    }

    fn send_to_terminal(&mut self, data: &str) {
        self.terminal().send(data);
    }

    /// Every key that is not a mode switch goes to the program in the terminal.
    fn terminal_key(&mut self, key: Key, m: Modifiers, text: &str) -> bool {
        if m.ctrl && m.shift && key == Key::V {
            self.send_to_terminal(text);
            return true;
        }
        if m.shift && matches!(key, Key::PageUp | Key::PageDown) {
            self.terminal().scroll_page(key == Key::PageUp);
            return true;
        }
        match crate::terminal::key_bytes(key, m) {
            Some(bytes) => {
                self.send_to_terminal(&bytes);
                true
            }
            None => false,
        }
    }

    /// Keyboard scrolling inside the settings sheet's body.
    pub(crate) fn keyboard_scroll(ui: &mut egui::Ui) {
        scroll_here(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(app: &mut NaronApp, ctx: &Context, key: Key, modifiers: Modifiers) {
        let mut raw = RawInput::default();
        raw.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        app.handle_keys(ctx, &mut raw);
    }

    #[test]
    fn views_switch_and_the_same_key_goes_back() {
        let ctx = Context::default();
        let mut app = NaronApp::for_tests();
        let cs = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };
        press(&mut app, &ctx, Key::F, cs);
        assert_eq!(app.key_mode(), Mode::Files);
        press(&mut app, &ctx, Key::J, cs);
        assert_eq!(app.key_mode(), Mode::Terminal);
        press(&mut app, &ctx, Key::J, cs);
        assert_eq!(app.key_mode(), Mode::Composer);
        press(&mut app, &ctx, Key::Escape, Modifiers::NONE);
        assert_eq!(app.key_mode(), Mode::Conversation);
        press(&mut app, &ctx, Key::I, Modifiers::NONE);
        assert_eq!(app.key_mode(), Mode::Composer);
    }
}
