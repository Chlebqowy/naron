//! Session routing and tab controls for the native Shell view.

use super::{KeyLook, TerminalAction, TerminalSession, TuiKey};
use crate::style::{Icon, Palette};
use crate::theme::Tone;
use crate::{NaronApp, platform};
use egui::Ui;
use naron_proto::{Backend, PtyKind};
use std::time::{SystemTime, UNIX_EPOCH};

struct ShellTab {
    number: u64,
    id: String,
    terminal: TerminalSession,
    /// Where the Files tab opened it; else the session's folder.
    cwd: Option<String>,
    /// An announcement (`letter`) in its agent's TUI instead of a shell.
    news: Option<&'static str>,
    /// The task (`tasks.rs`) that runs here.
    task: Option<String>,
}

/// What became of a task that was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Started {
    Running,
    /// Its last run isn't over; the tab is shown.
    Busy,
}

impl ShellTab {
    fn label(&self) -> String {
        match (self.news, &self.task) {
            (Some(_), _) => "Letter".into(),
            (None, Some(task)) => task.clone(),
            (None, None) => format!("Shell {}", self.number),
        }
    }
}

pub(crate) struct ShellTabs {
    tabs: Vec<ShellTab>,
    selected: usize,
    next_number: u64,
    seed: String,
}

impl ShellTabs {
    pub(crate) fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self {
            tabs: vec![ShellTab {
                number: 1,
                id: "shell".into(),
                terminal: TerminalSession::new(),
                cwd: None,
                news: None,
                task: None,
            }],
            selected: 0,
            next_number: 2,
            seed: format!("{now:x}-{:x}", std::process::id()),
        }
    }

    /// The active shell tab's current folder (OSC 7 if reported, else its initial folder) and
    /// bridge shell id (`""` for the primary shell), or `None` when the active tab is a news TUI.
    pub(crate) fn active_shell_target(&self, supports_extra: bool) -> Option<(Option<&str>, &str)> {
        let index = if supports_extra { self.selected } else { 0 };
        let tab = &self.tabs[index];
        if tab.news.is_some() {
            return None;
        }
        let id = if index == 0 { "" } else { tab.id.as_str() };
        Some((tab.terminal.reported_cwd().or(tab.cwd.as_deref()), id))
    }

    pub(crate) fn active(&mut self, supports_extra: bool) -> (&mut TerminalSession, PtyKind, &str) {
        let index = if supports_extra { self.selected } else { 0 };
        let tab = &mut self.tabs[index];
        let kind = if let Some(id) = tab.news {
            PtyKind::News { id: id.into() }
        } else if index == 0 {
            PtyKind::Shell
        } else {
            PtyKind::ExtraShell { id: tab.id.clone() }
        };
        (&mut tab.terminal, kind, &tab.id)
    }

    fn add(&mut self, cwd: Option<String>) {
        let number = self.next_number;
        self.next_number += 1;
        self.tabs.push(ShellTab {
            number,
            id: format!("{}-{number:x}", self.seed),
            terminal: TerminalSession::new(),
            cwd,
            news: None,
            task: None,
        });
        self.selected = self.tabs.len() - 1;
    }

    /// A tab with an announcement; one that is already there starts over.
    fn add_news(&mut self, id: &'static str) {
        self.tabs.retain(|tab| tab.news != Some(id));
        self.add(None);
        self.tabs[self.selected].news = Some(id);
    }

    /// A shell in `dir`: a new tab where the host has several shells. With only one, it starts
    /// there, or gets the `cd` typed for the user to send if it is already running.
    fn open_in(&mut self, dir: &str, supports_extra: bool) {
        if supports_extra {
            self.add(Some(dir.to_owned()));
            return;
        }
        let tab = &mut self.tabs[0];
        if tab.terminal.bound.is_some() {
            tab.terminal.send(&format!("cd '{}'", dir.replace('\'', r"'\''")));
        } else {
            tab.cwd = Some(dir.to_owned());
        }
    }

    /// Types `command` for the user to send: into a new shell in `dir`, or the only one there is.
    pub(crate) fn type_command(&mut self, dir: &str, command: &str, supports_extra: bool) {
        if supports_extra || self.tabs[0].terminal.bound.is_none() {
            self.open_in(dir, supports_extra);
        }
        let (terminal, ..) = self.active(supports_extra);
        terminal.input = command.to_owned();
        terminal.focus_input = true;
    }

    /// Runs `command` in `dir`: in the task's own tab, which its next run uses again once its
    /// shell is back at the prompt. With a single shell it goes there, typed for the user to
    /// send unless the shell is known to wait for one.
    pub(crate) fn run_task(&mut self, name: &str, dir: &str, command: &str, supports_extra: bool) -> Started {
        let there = format!("cd '{}' && {command}", dir.replace('\'', r"'\''"));
        if !supports_extra {
            self.selected = 0;
            let tab = &mut self.tabs[0];
            if tab.terminal.bound.is_none() {
                tab.cwd = Some(dir.to_owned());
                tab.terminal.queued = Some(command.to_owned());
            } else if tab.terminal.at_prompt() {
                tab.terminal.send(&format!("{there}\r"));
            } else {
                tab.terminal.input = there;
                tab.terminal.focus_input = true;
            }
            return Started::Running;
        }
        let same = |tab: &ShellTab| tab.task.as_deref() == Some(name) && tab.cwd.as_deref() == Some(dir);
        if let Some(index) = self.tabs.iter().rposition(same) {
            let terminal = &mut self.tabs[index].terminal;
            if terminal.queued.is_some() || terminal.command_running() {
                self.selected = index;
                return Started::Busy;
            }
            if terminal.at_prompt() {
                terminal.send(&format!("{there}\r"));
                self.selected = index;
                return Started::Running;
            }
        }
        self.add(Some(dir.to_owned()));
        let tab = &mut self.tabs[self.selected];
        tab.task = Some(name.to_owned());
        tab.terminal.queued = Some(command.to_owned());
        Started::Running
    }

    pub(crate) fn poll(&mut self, pal: &Palette) {
        for tab in &mut self.tabs {
            tab.terminal.poll(pal);
        }
    }

    /// The latest `naron-edit` request of any shell tab. The agent TUI is not asked: only
    /// the user's shells may switch the app to the editor.
    pub(crate) fn take_open_file(&mut self) -> Option<String> {
        self.tabs.iter_mut().filter_map(|tab| tab.terminal.take_open_file()).last()
    }

    pub(super) fn sessions(&mut self) -> impl Iterator<Item = &mut TerminalSession> {
        self.tabs.iter_mut().map(|tab| &mut tab.terminal)
    }

    pub(crate) fn disconnect(&mut self) {
        for tab in &mut self.tabs {
            tab.terminal.disconnect();
        }
    }

    fn tab_labels(&self) -> Vec<String> {
        self.tabs.iter().map(ShellTab::label).collect()
    }

    fn apply(&mut self, action: ShellAction) {
        match action {
            ShellAction::Add => self.add(None),
            ShellAction::Select(index) => self.selected = index,
            ShellAction::Close => {
                self.tabs.remove(self.selected);
                self.selected -= 1;
            }
            // A setting, so the view handles it.
            ShellAction::ToggleBash | ShellAction::Tasks => {}
        }
    }
}

enum ShellAction {
    Add,
    Select(usize),
    Close,
    ToggleBash,
    Tasks,
}

fn shell_tools(
    ui: &mut Ui,
    pal: &Palette,
    labels: &[String],
    selected: usize,
    bash: Option<bool>,
    tasks: bool,
) -> Option<ShellAction> {
    let mut action = None;
    if tasks
        && TuiKey::new("Tasks", KeyLook::Tone(Tone::Exec))
            .icon(Icon::Play, 12.0)
            .show(ui, pal)
            .on_hover_text("Build, run or test this project")
            .clicked()
    {
        action = Some(ShellAction::Tasks);
    }
    if let Some(on) = bash {
        let (look, tip) = if on {
            (KeyLook::Agent, "Bash shell (tap for the default shell)")
        } else {
            (KeyLook::Tone(Tone::Read), "Use bash instead of the default shell")
        };
        if TuiKey::new("Bash", look).show(ui, pal).on_hover_text(tip).clicked() {
            action = Some(ShellAction::ToggleBash);
        }
    }
    if TuiKey::new("+ Shell", KeyLook::Tone(Tone::Read))
        .show(ui, pal)
        .on_hover_text("Open a new shell")
        .clicked()
    {
        action = Some(ShellAction::Add);
    }
    if labels.len() > 1 {
        let picker = TuiKey::new(&labels[selected], KeyLook::Tone(Tone::Read))
            .icon(Icon::ChevronDown, 12.0)
            .show(ui, pal)
            .on_hover_text("Switch shell");
        egui::Popup::menu(&picker).show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(160.0)
                .show(ui, |ui| {
                    for (index, label) in labels.iter().enumerate() {
                        if ui
                            .selectable_label(index == selected, label)
                            .clicked()
                        {
                            action = Some(ShellAction::Select(index));
                            ui.close();
                        }
                    }
                });
            if selected > 0
                && ui
                    .button("Close tab")
                    .on_hover_text("Detach this shell tab")
                    .clicked()
            {
                action = Some(ShellAction::Close);
                ui.close();
            }
        });
    }
    action
}

impl NaronApp {
    pub(crate) fn shell_uses_bash(&self) -> bool {
        self.conn.hello.as_ref().is_some_and(|hello| !hello.shell.is_empty() && hello.shell != "bash")
            && self.settings.shell_bash
    }

    pub(crate) fn open_shell_in(&mut self, dir: &str) {
        let supports_extra = self.conn.hello.as_ref().is_some_and(|hello| hello.multiple_shells);
        self.shells.open_in(dir, supports_extra);
        self.show_agent_tui = false;
        self.active_tab = crate::ViewTab::Shell;
    }

    /// `letter` in its agent's own TUI, in a shell tab of its own.
    pub(crate) fn open_news_terminal(&mut self, id: &'static str) {
        if !self.conn.hello.as_ref().is_some_and(|hello| hello.multiple_shells) {
            self.toast("The bridge needs Linux or Termux for this");
            return;
        }
        self.shells.add_news(id);
        self.show_agent_tui = false;
        self.active_tab = crate::ViewTab::Shell;
    }

    pub(crate) fn shell_view(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        connected: bool,
        show_native_fields: bool,
    ) {
        let cwd = self.current_cwd();
        let target = self.settings.active().ws_target();
        let backend = self.settings.agent;
        if backend == Backend::Local {
            self.show_agent_tui = false;
        }
        let hello = self.conn.hello.as_ref();
        let supports_extra = hello.is_some_and(|hello| hello.multiple_shells);
        // Offered only next to another default shell.
        let bash = hello
            .is_some_and(|hello| !hello.shell.is_empty() && hello.shell != "bash")
            .then_some(self.settings.shell_bash);
        let labels = supports_extra.then(|| self.shells.tab_labels());
        let selected = self.shells.selected;
        let tasks = self.conn.has_feature("tasks");
        let mut shell_action = None;
        let cwd = match &self.shells.tabs[if supports_extra { selected } else { 0 }].cwd {
            Some(dir) if !self.show_agent_tui => dir.clone(),
            _ => cwd,
        };
        let (terminal, kind, id) = if self.show_agent_tui {
            (&mut self.agent_term, PtyKind::Agent, "agent-tui")
        } else {
            self.shells.active(supports_extra)
        };
        terminal.frost = self.backdrop.frost();
        terminal.bash = bash == Some(true);
        let (action, restart) = terminal.show(
            ui,
            pal,
            &kind,
            backend,
            connected,
            show_native_fields,
            id,
            |ui| {
                if let Some(labels) = &labels
                    && (kind.is_shell() || matches!(kind, PtyKind::News { .. }))
                {
                    shell_action = shell_tools(ui, pal, labels, selected, bash.filter(|_| kind.is_shell()), tasks && kind.is_shell());
                }
            },
        );
        if let Some(ShellAction::ToggleBash) = shell_action {
            self.settings.shell_bash = !self.settings.shell_bash;
            self.mark_dirty();
            ui.ctx().request_repaint();
        } else if let Some(ShellAction::Tasks) = shell_action {
            self.task_command("", true);
            ui.ctx().request_repaint();
        } else if let Some(action) = shell_action {
            self.shells.apply(action);
            self.show_agent_tui = false;
            platform::hide_keyboard();
            ui.ctx().request_repaint();
        } else if action == Some(TerminalAction::CloseNews) {
            self.shells.apply(ShellAction::Close);
            ui.ctx().request_repaint();
        } else if action == Some(TerminalAction::SwitchShellView) {
            self.show_agent_tui = !self.show_agent_tui;
            platform::hide_keyboard();
            ui.ctx().request_repaint();
        } else if connected && !self.conn.is_demo() {
            if restart {
                terminal.restart(self.conn.origin, &target, kind.clone(), backend, &cwd, ui.ctx());
            } else {
                terminal.ensure(self.conn.origin, &target, kind.clone(), backend, &cwd, ui.ctx());
            }
            terminal.start_queued(ui.ctx());
            self.complete_shell(&kind, &cwd, ui.ctx());
        }
    }
}
