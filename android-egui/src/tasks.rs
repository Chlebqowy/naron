//! Build & test: the project's commands, run in a shell tab without the agent (`/task`, the
//! Shell toolbar's Tasks key, `Alt+Shift+C/R/T`). The host lists them (`tasks:list`,
//! `bridge/shell-tools.mjs`): what it detects from the project's files, under what the project's
//! `.agents/tasks.json` says, which the agent keeps up to date (the runtime note asks it to).

use std::time::{Duration, Instant};

use egui::{Rect, RichText, vec2};
use naron_proto::{ClientEvent, ServerEvent, request};
use serde::Deserialize;

use crate::changes_ui::empty;
use crate::connection::Status;
use crate::fonts::{Family, TextStyle, Weight};
use crate::style::{ButtonKind, Icon, Palette, button, card};
use crate::terminal::shell_tabs::Started;
use crate::{NaronApp, platform};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);

const SETUP_PROMPT: &str = "Set up this project's build and test commands for the Tasks panel: find out how it is built, run and tested, and write them to .agents/tasks.json in the project folder, as a JSON object of name to one-line shell command (for example \"build\", \"run\", \"test\", \"lint\"). Check that they work.";

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct Task {
    pub name: String,
    pub command: String,
    /// From the project's task file, not detected.
    #[serde(default)]
    pub own: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Project {
    pub dir: String,
    pub name: String,
    pub file: String,
    pub error: String,
    pub tasks: Vec<Task>,
}

#[derive(Default)]
pub(crate) struct TasksPanel {
    pub(crate) open: bool,
    request: Option<(u64, Instant)>,
    project: Option<Project>,
    /// The task to start once the list is here (`/task test`).
    start: Option<String>,
}

impl TasksPanel {
    /// demo: a Rust project with a task of its own.
    pub(crate) fn demo(empty: bool) -> Self {
        let task = |name: &str, command: &str, own| Task { name: name.into(), command: command.into(), own };
        Self {
            open: true,
            project: Some(Project {
                dir: "/home/user/projects/naron".into(),
                name: "naron".into(),
                file: "/home/user/projects/naron/.agents/tasks.json".into(),
                error: String::new(),
                tasks: if empty { Vec::new() } else { vec![
                    task("build", "cargo build", false),
                    task("test", "cargo test --workspace", true),
                    task("lint", "cargo clippy --all-targets -- -D warnings", true),
                ] },
            }),
            ..Default::default()
        }
    }
}

impl NaronApp {
    /// `/tasks` / `/task [name]` (`from_shell = false`), or the Shell toolbar's Tasks button
    /// (`from_shell = true`): runs that task, or shows them all.
    pub(crate) fn task_command(&mut self, name: &str, from_shell: bool) {
        if self.conn.status() != Status::Connected {
            self.toast("Connect to a bridge first");
            return;
        }
        if !self.conn.has_feature("tasks") {
            self.toast("Update the bridge to build and test from here");
            return;
        }
        let name = name.trim();
        self.dismiss_drawer();
        self.composer.close_popups();
        platform::hide_keyboard();
        self.tasks.open = name.is_empty();
        self.tasks.start = (!name.is_empty()).then(|| name.to_owned());
        self.tasks.project = None;
        let req = self.tasks_request(from_shell);
        self.tasks.request = self.conn.send(req).map(|id| (id, Instant::now()));
    }

    fn tasks_request(&self, from_shell: bool) -> serde_json::Value {
        let session_cwd = self.current_cwd();
        if from_shell && !self.show_agent_tui {
            let supports_extra = self.conn.hello.as_ref().is_some_and(|hello| hello.multiple_shells);
            if let Some((tab_cwd, shell_id)) = self.shells.active_shell_target(supports_extra) {
                let cwd = tab_cwd.unwrap_or(&session_cwd);
                return request::tasks_list(cwd, Some(shell_id), self.shell_uses_bash());
            }
        }
        request::tasks_list(&session_cwd, None, false)
    }

    pub(crate) fn ingest_tasks(&mut self, events: &[ClientEvent], ctx: &egui::Context) {
        let Some((pending, asked)) = self.tasks.request else { return };
        let mut failed = None;
        for event in events {
            match event {
                ClientEvent::Event { event: ServerEvent::Other { kind, value }, req_id } if kind == "tasks:list" && *req_id == Some(pending) => {
                    self.tasks.request = None;
                    match serde_json::from_value::<Project>(value.clone()) {
                        Ok(project) => self.show_tasks(project, ctx),
                        Err(error) => failed = Some(format!("Could not read the tasks: {error}")),
                    }
                }
                ClientEvent::Event { event: ServerEvent::Error { message }, req_id } if *req_id == Some(pending) => failed = Some(message.clone()),
                ClientEvent::SendFailed { req_id } if *req_id == pending => failed = Some("Could not reach the bridge".into()),
                _ => {}
            }
        }
        if failed.is_none() && self.tasks.request.is_some() {
            let left = REQUEST_TIMEOUT.saturating_sub(asked.elapsed());
            if left.is_zero() {
                failed = Some("The bridge didn't list the tasks in time".into());
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if let Some(message) = failed {
            self.tasks.request = None;
            self.tasks.start = None;
            self.tasks.open = false;
            self.toast(message);
        }
    }

    fn show_tasks(&mut self, mut project: Project, ctx: &egui::Context) {
        // They are typed into a shell; the host checks this too.
        project.tasks.retain(|task| !task.command.chars().any(char::is_control));
        if let Some(name) = self.tasks.start.take() {
            match project.tasks.iter().find(|task| task.name.eq_ignore_ascii_case(&name)).cloned() {
                Some(task) => self.run_task(&project.dir, &task),
                None => {
                    self.toast(format!("{} has no {name} command", project.name));
                    self.tasks.open = true;
                }
            }
        }
        self.tasks.project = Some(project);
        ctx.request_repaint();
    }

    fn run_task(&mut self, dir: &str, task: &Task) {
        self.tasks.open = false;
        let supports_extra = self.conn.hello.as_ref().is_some_and(|hello| hello.multiple_shells);
        let started = self.shells.run_task(&task.name, dir, &task.command, supports_extra);
        self.show_agent_tui = false;
        self.active_tab = crate::ViewTab::Shell;
        if started == Started::Busy {
            self.toast(format!("{} is still running", task.name));
        }
    }

    pub(crate) fn tasks_modal(&mut self, ctx: &egui::Context, screen: Rect, safe: Rect, pal: &Palette) -> bool {
        let mut open = self.tasks.open;
        let (mut run, mut edit, mut ask) = (None, false, false);
        let project = self.tasks.project.clone();
        let mounted = self.popover(ctx, [screen, safe], pal, "tasks", "Build & test", &mut open, |ui, _| {
            let Some(project) = &project else {
                task_message(ui, "Looking at the project…", pal);
                return;
            };
            egui::ScrollArea::vertical()
                .id_salt("tasks-list")
                .max_height(ui.available_height().max(100.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                            crate::style::paint_icon(ui.painter(), Icon::Folder, icon.center(), 15.0, pal.agent[0]);
                            ui.add(egui::Label::new(RichText::new(&project.name).strong().color(pal.text_secondary)).wrap());
                        });
                    });
                    if project.tasks.is_empty() {
                        task_message(ui, "No build or test command found in this folder", pal);
                    }
                    for task in &project.tasks {
                        if task_row(ui, pal, task) {
                            run = Some(task.clone());
                        }
                    }
                    if !project.error.is_empty() {
                        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                            ui.label(RichText::new(&project.error).size(12.0).color(pal.warning));
                        });
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ask = button(ui, ButtonKind::Secondary, None, "Ask the agent to set these up", pal, true).clicked();
                        if !project.error.is_empty() || project.tasks.iter().any(|task| task.own) {
                            edit = button(ui, ButtonKind::Secondary, Some(Icon::Pencil), "Edit", pal, true).clicked();
                        }
                    });
                });
        });
        self.tasks.open = open;
        if let Some(project) = project {
            if let Some(task) = run {
                self.run_task(&project.dir, &task);
            } else if edit {
                self.tasks.open = false;
                self.open_editor_tab(&project.file, crate::editor::EditorMode::Visual);
            } else if ask {
                self.tasks.open = false;
                self.active_tab = crate::ViewTab::Chat;
                self.composer.set_draft(SETUP_PROMPT);
            }
        }
        mounted
    }
}

fn task_message(ui: &mut egui::Ui, text: &str, pal: &Palette) {
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 24)).show(ui, |ui| {
        ui.vertical_centered(|ui| empty(ui, text, pal));
    });
}

/// Name, command and Run. Returns whether to run it.
fn task_row(ui: &mut egui::Ui, pal: &Palette, task: &Task) -> bool {
    ui.push_id(&task.name, |ui| {
        card(ui, pal, None, |ui| {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 36.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let run = button(ui, ButtonKind::Primary, Some(Icon::Play), "Run", pal, true).on_hover_text(&task.command).clicked();
                let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                let name = TextStyle::web(Family::Sans, Weight::W600, 14.0).galley_ellipsized(ui, &task.name, pal.text, rect.width());
                let command = TextStyle::web(Family::Mono, Weight::W400, 11.0).galley_ellipsized(ui, &task.command, pal.text_secondary, rect.width());
                let top = rect.center().y - (name.size().y + 2.0 + command.size().y) / 2.0;
                let below = top + name.size().y + 2.0;
                ui.painter().galley(egui::pos2(rect.left(), top), name, pal.text);
                ui.painter().galley(egui::pos2(rect.left(), below), command, pal.text_secondary);
                run
            })
            .inner
        })
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer(app: &mut NaronApp, start: Option<&str>) {
        app.tasks.request = Some((3, Instant::now()));
        app.tasks.start = start.map(str::to_owned);
        let value = json!({ "dir": "/p", "name": "p", "file": "/p/.agents/tasks.json", "error": "", "tasks": [
            { "name": "test", "command": "cargo test", "own": false }, { "name": "bad", "command": "a\rb", "own": true } ] });
        let event = ClientEvent::Event { event: ServerEvent::Other { kind: "tasks:list".into(), value }, req_id: Some(3) };
        app.ingest_tasks(&[event], &egui::Context::default());
    }

    #[test]
    fn a_named_task_starts_and_an_unknown_one_shows_the_list() {
        let mut app = NaronApp::for_tests();
        answer(&mut app, Some("Test"));
        assert!(!app.tasks.open && app.active_tab == crate::ViewTab::Shell);
        app.active_tab = crate::ViewTab::Chat;
        answer(&mut app, Some("bad"));
        assert!(app.tasks.open && app.active_tab == crate::ViewTab::Chat, "a command with a control character is dropped");
        assert_eq!(app.tasks.project.as_ref().unwrap().tasks.len(), 1);
    }

    #[test]
    fn a_silent_host_closes_the_panel() {
        let mut app = NaronApp::for_tests();
        app.tasks.open = true;
        app.tasks.request = Some((3, Instant::now() - REQUEST_TIMEOUT));
        app.ingest_tasks(&[], &egui::Context::default());
        assert!(!app.tasks.open && app.tasks.request.is_none() && app.toast.is_some());
    }

    #[test]
    fn shell_tab_requests_tasks_for_active_shell() {
        let mut app = NaronApp::for_tests();
        app.conn.hello = Some(naron_proto::event::Hello {
            multiple_shells: true,
            shell: "zsh".into(),
            ..Default::default()
        });
        app.settings.shell_bash = true;

        // Conversation slash commands (/tasks, /task) always use the session folder (no shellId).
        app.active_tab = crate::ViewTab::Chat;
        let chat_req = app.tasks_request(false);
        assert!(chat_req.get("shellId").is_none());

        // From the primary Shell tab, shellId is "" and bash follows settings.
        app.active_tab = crate::ViewTab::Shell;
        let primary_req = app.tasks_request(true);
        assert_eq!(primary_req["shellId"], "");
        assert_eq!(primary_req["bash"], true);

        // From an extra shell opened in another folder, its id and folder are sent.
        app.open_shell_in("/tmp/other");
        let extra_req = app.tasks_request(true);
        assert_eq!(extra_req["cwd"], "/tmp/other");
        assert_ne!(extra_req["shellId"], "");
        assert!(extra_req["shellId"].is_string());

        // Even with an extra shell open, from_shell = false stays synced to the conversation.
        let session_req = app.tasks_request(false);
        assert!(session_req.get("shellId").is_none());
        assert_ne!(session_req["cwd"], "/tmp/other");

        // Agent TUI is not a login shell, so it falls back to the session folder.
        app.show_agent_tui = true;
        let tui_req = app.tasks_request(true);
        assert!(tui_req.get("shellId").is_none());
    }
}
