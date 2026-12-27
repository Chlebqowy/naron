//! Connects the Issues and Pull requests modes to Naron: requests over the bridge, the agent's work
//! in sessions of its own that stay in the background, and the chats those lead to.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Context, Ui};
use naron_proto::{Backend, ChatModel, ClientEvent, ConnState, Role, ServerEvent, request};

use super::kit::{Kit, Pages};
use super::state::{Act, Tag};
use super::{Forge, View, view};
use crate::connection::Status;
use crate::fx::Fx;
use crate::style::Palette;
use crate::{NaronApp, ViewTab, platform};

/// The fixed "now" of the demo's dates: 2026-12-27, noon.
const DEMO_NOW: i64 = 1_798_372_800;
const MAX_RECENT: usize = 6;

#[derive(Default)]
pub(crate) struct GitForge {
    pub forge: Forge,
    pages: RefCell<Pages>,
    requests: HashMap<u64, Tag>,
    /// The agent's conversation about an issue or request, by its key.
    chats: HashMap<String, ChatModel>,
    /// Sessions being created, with the prompt to send then.
    creating: HashMap<u64, (String, String)>,
    /// The connection everything above belongs to.
    origin: u64,
}

impl GitForge {
    fn fail(&mut self, key: &str, error: &str) {
        let run = self.forge.runs.entry(key.to_owned()).or_default();
        run.working = false;
        run.waiting = false;
        run.error = error.to_owned();
    }

    /// Copies how the agent's conversations stand into what the view shows.
    fn update_runs(&mut self) {
        for (key, chat) in &self.chats {
            let run = self.forge.runs.entry(key.clone()).or_default();
            run.working = chat.streaming;
            run.waiting = !chat.permissions.is_empty();
            if let Some(reply) = chat.messages.iter().rev().find(|m| m.role == Role::Assistant) {
                run.text.clone_from(&reply.text);
                run.error = reply.error.clone().unwrap_or_default();
            }
        }
    }
}

/// The mode in which an agent asks before it changes anything.
fn careful_mode(backend: Backend) -> &'static str {
    match backend {
        Backend::Claude => "manual",
        Backend::Agy | Backend::Kimi => "plan",
        Backend::Codex => "suggest",
        Backend::Local => "code",
    }
}

impl NaronApp {
    /// The folder of the commit chart, or why there is none.
    pub(crate) fn chart_cwd(&self) -> Result<String, &'static str> {
        Ok(self.git_forge.forge.chart_dir()?.map_or_else(|| self.current_cwd(), str::to_owned))
    }

    pub(crate) fn forge_tick(&mut self, events: &[ClientEvent], ctx: &Context) {
        if self.git_forge.forge.demo {
            self.git_forge.forge.take_acts();
            return;
        }
        if self.git_forge.origin != self.conn.origin {
            let view = self.git_forge.forge.view;
            self.git_forge = GitForge { forge: Forge { view, ..Default::default() }, origin: self.conn.origin, ..Default::default() };
        }
        for event in events {
            self.forge_event(event);
        }
        if !events.is_empty() {
            self.git_forge.update_runs();
        }
        let forge = &mut self.git_forge.forge;
        forge.supported = self.conn.status() == Status::Connected && self.conn.has_feature("forge");
        if self.active_tab == ViewTab::Git {
            let cwd = self.current_cwd();
            let chosen = self.settings.git_repos.get(&cwd).cloned().unwrap_or_default();
            let forge = &mut self.git_forge.forge;
            forge.recent.clone_from(&self.settings.recent_repos);
            forge.place(&cwd, &chosen);
        }
        for act in self.git_forge.forge.take_acts() {
            self.forge_act(act, ctx);
        }
    }

    fn forge_event(&mut self, event: &ClientEvent) {
        let git = &mut self.git_forge;
        match event {
            ClientEvent::State(ConnState::Disconnected { .. }) => {
                for (_, tag) in std::mem::take(&mut git.requests) {
                    git.forge.reply(tag, Err("The connection was lost. Refresh to load again.".into()));
                }
                for (_, (key, _)) in std::mem::take(&mut git.creating) {
                    git.fail(&key, "The connection was lost");
                }
            }
            ClientEvent::SendFailed { req_id } => {
                if let Some(tag) = git.requests.remove(req_id) {
                    git.forge.reply(tag, Err("Could not reach the bridge".into()));
                } else if let Some((key, _)) = git.creating.remove(req_id) {
                    git.fail(&key, "Could not reach the bridge");
                }
            }
            ClientEvent::Event { event, req_id } => {
                if let Some(tag) = req_id.and_then(|id| git.requests.remove(&id)) {
                    let reply = match event {
                        ServerEvent::Other { value, .. } => Ok(value.clone()),
                        ServerEvent::Error { message } => Err(message.clone()),
                        _ => Err("Unexpected reply from the bridge".into()),
                    };
                    return git.forge.reply(tag, reply);
                }
                if let Some((key, prompt)) = req_id.and_then(|id| git.creating.remove(&id)) {
                    match event {
                        ServerEvent::SessionCreated(meta) if !meta.id.is_empty() => {
                            let mut chat = ChatModel::new(&meta.id);
                            chat.backend = meta.backend();
                            git.chats.insert(key.clone(), chat);
                            self.forge_prompt(&key, &prompt);
                        }
                        ServerEvent::Error { message } => git.fail(&key, message),
                        _ => git.fail(&key, "The bridge didn't start a session"),
                    }
                    return;
                }
                match event {
                    ServerEvent::Hello(hello) => {
                        // What the agents wrote while the connection was away.
                        git.chats.retain(|_, chat| hello.sessions.iter().any(|s| s.id == chat.session_id));
                        for chat in git.chats.values() {
                            self.conn.send(request::history(&chat.session_id));
                        }
                        if !git.forge.repo_error.is_empty() {
                            git.forge.reload_repo();
                        }
                    }
                    ServerEvent::SessionsDeleted(ids) => {
                        let gone: Vec<String> = git.chats.iter().filter(|(_, c)| ids.contains(&c.session_id)).map(|(key, _)| key.clone()).collect();
                        for key in gone {
                            git.chats.remove(&key);
                            git.forge.runs.remove(&key);
                        }
                    }
                    _ => {}
                }
                for chat in git.chats.values_mut() {
                    chat.apply(event);
                }
            }
            _ => {}
        }
    }

    fn forge_act(&mut self, act: Act, ctx: &Context) {
        match act {
            Act::Send(tag, message) => match self.conn.send(message) {
                Some(id) => {
                    self.git_forge.requests.insert(id, tag);
                }
                None => self.git_forge.forge.reply(tag, Err("Could not reach the bridge".into())),
            },
            Act::Toast(text) => self.toast(text),
            Act::Url(url) => platform::open_url(ctx, &url),
            Act::Chosen(repo) => {
                let cwd = self.current_cwd();
                if repo.is_empty() {
                    self.settings.git_repos.remove(&cwd);
                } else {
                    self.settings.recent_repos.retain(|r| *r != repo);
                    self.settings.recent_repos.insert(0, repo.clone());
                    self.settings.recent_repos.truncate(MAX_RECENT);
                    self.settings.git_repos.insert(cwd, repo);
                }
                self.mark_dirty();
            }
            Act::StopAgent(key) => {
                if let Some(chat) = self.git_forge.chats.get(&key) {
                    self.conn.send(request::cancel(&chat.session_id));
                }
            }
            Act::Ask { key, title, prompt, cwd } => self.forge_ask(key, title, prompt, &cwd),
            Act::OpenChat { key, draft, cwd, .. } => {
                let known = self.git_forge.chats.get(&key).map(|chat| chat.session_id.clone());
                if let Some(id) = &known {
                    self.select_session(id);
                }
                if !draft.is_empty() {
                    if known.is_some() {
                        // From here on the agent works the way the person set it up.
                        let mode = self.settings.agents.effective_mode(self.settings.agent, &self.composer.mode_pref).to_owned();
                        self.apply_mode(&mode);
                    } else {
                        self.new_session_at(self.settings.agent, &cwd);
                    }
                    self.composer.set_draft(&draft);
                }
                self.active_tab = ViewTab::Chat;
            }
        }
    }

    fn forge_ask(&mut self, key: String, title: String, prompt: String, cwd: &str) {
        if let Some(chat) = self.git_forge.chats.get(&key) {
            if chat.streaming {
                return self.git_forge.fail(&key, "The agent is still busy in the chat about this");
            }
            self.conn.send(request::set_mode(&chat.session_id, careful_mode(chat.backend), chat.backend));
            return self.forge_prompt(&key, &prompt);
        }
        let backend = self.settings.agent;
        if self.settings.direct_api.is_ready(backend) {
            return self.git_forge.fail(&key, "This needs an agent on the bridge, which can read the code. Choose one in the chat first.");
        }
        let session = request::NewSession { mode: Some(careful_mode(backend).into()), title: Some(title), ..self.session_options(backend, cwd) };
        match self.conn.send(request::new_session(&session)) {
            Some(id) => {
                self.git_forge.forge.runs.entry(key.clone()).or_default().agent = crate::notify::agent_label(backend).into();
                self.git_forge.creating.insert(id, (key, prompt));
            }
            None => self.git_forge.fail(&key, "Could not reach the bridge"),
        }
    }

    fn forge_prompt(&mut self, key: &str, prompt: &str) {
        let Some(chat) = self.git_forge.chats.get_mut(key) else { return };
        chat.send(prompt);
        let message = crate::voice::car::prompt_request(&self.settings, &chat.session_id, chat.backend, prompt);
        if self.conn.send(message).is_none() {
            self.git_forge.chats.remove(key);
            self.git_forge.fail(key, "Could not reach the bridge");
        }
    }

    /// Draws with the Issues and Pull requests state at hand: the whole tab, or its toolbar parts in
    /// the commit chart.
    pub(crate) fn with_forge<R>(&mut self, ui: &mut Ui, pal: &Palette, live: bool, add: impl FnOnce(&mut Self, &mut Ui, &mut Forge, &Kit) -> R) -> R {
        let mut forge = std::mem::take(&mut self.git_forge.forge);
        let pages = std::mem::take(&mut self.git_forge.pages);
        pages.borrow_mut().selection.begin_frame(ui.available_rect_before_wrap());
        let kit = Kit {
            pal,
            live,
            fx: Fx::of(ui.ctx()),
            frost: self.backdrop.frost(),
            font_size: self.editor.font_size,
            now: if forge.demo { DEMO_NOW } else { std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64) },
            pages: &pages,
        };
        let out = add(self, ui, &mut forge, &kit);
        let copied = {
            let mut pages = pages.borrow_mut();
            pages.sweep();
            pages.selection.finish_frame(ui.ctx(), pal, live).copied
        };
        self.git_forge.forge = forge;
        self.git_forge.pages = pages;
        if copied {
            self.toast("Copied");
        }
        out
    }

    pub(crate) fn forge_view(&mut self, ui: &mut Ui, pal: &Palette, live: bool) {
        self.with_forge(ui, pal, live, |_, ui, forge, kit| view::show(ui, forge, kit));
    }

    /// Shows a mode of the Git tab, and one item of it if `number` names one.
    pub(crate) fn open_forge(&mut self, to: View, number: &str) {
        self.active_tab = ViewTab::Git;
        self.git_forge.forge.view = to;
        let number = number.trim().trim_start_matches(['#', '!']);
        if let (Some(kind), Ok(number)) = (to.kind(), number.parse()) {
            self.git_forge.forge.want(kind, number);
        }
    }
}
